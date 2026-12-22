//! Two independent shared-mode, event-driven WASAPI render streams.
//!
//! Real-time rules followed here (Milestone 0A spike, carried into the app):
//! - Every audio thread calls `CoInitializeEx` (MTA) itself and uninitializes
//!   before exit; no COM interface is shared across apartments.
//! - Streams are opened in shared mode with `AUDCLNT_STREAMFLAGS_EVENTCALLBACK`
//!   and `AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY`
//!   (the `wasapi` crate adds both when `autoconvert: true` in `EventsShared`).
//! - Audio threads register with MMCSS ("Pro Audio"); a registration failure is
//!   recorded and playback continues without it.
//! - The render loop performs no allocation, takes no locks and does no
//!   blocking logging. All statistics are plain atomics; the output buffer and
//!   the tone generator are preallocated before the stream starts.
//! - Each output has its own thread, its own WASAPI client and its own failure
//!   domain. One output failing never stops the other.
//!
//! No capture / microphone endpoint is ever opened by this module.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use wasapi::{
    deinitialize, initialize_mta, DeviceEnumerator, DeviceEventCallbacks, DeviceEventRegistration,
    DeviceState, Direction, SampleType, StreamMode, WasapiError, WaveFormat,
};
use windows::core::w;
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, AvSetMmThreadPriority,
    AVRT_PRIORITY_HIGH,
};

use crate::tone::{ToneGen, CANONICAL_FORMAT_DESC, CHANNELS, FRAME_BYTES, SAMPLE_RATE};

/// Default requested shared-mode buffer duration. 100 ms gives the scheduler
/// ample slack on Bluetooth endpoints while keeping latency reasonable.
pub const DEFAULT_BUFFER_MS: f64 = 100.0;
/// Wait timeout for one render event. A healthy shared-mode stream signals
/// every engine period (~10 ms); 100 ms without an event is a stall.
const EVENT_WAIT_TIMEOUT_MS: u32 = 100;
/// Gaps longer than this between render events are counted as "late events".
const LATE_EVENT_GAP_MS: u32 = 25;

// ---------------------------------------------------------------------------
// Per-stream real-time-shared state (atomics only)
// ---------------------------------------------------------------------------

#[derive(Debug, Default)]
pub struct StreamShared {
    pub stop: AtomicBool,
    pub device_lost: AtomicBool,
    pub started: AtomicBool,
    pub finished: AtomicBool,
    /// Frequency requested by the control thread, as f64 bits.
    pub freq_bits: AtomicU64,
    pub frames_written: AtomicU64,
    /// Wakeups where the engine buffer was completely empty (padding == 0).
    pub underruns: AtomicU64,
    /// `wait_for_event` timeouts while the stream was supposed to be running.
    pub event_timeouts: AtomicU64,
    /// Render events where WASAPI reported zero free frames.
    pub empty_events: AtomicU64,
    /// Render events where more than half of the buffer was free, meaning
    /// several engine periods elapsed between two wakeups.
    pub coalesced_wakeups: AtomicU64,
    /// Gaps between render events longer than `LATE_EVENT_GAP_MS`.
    pub late_events: AtomicU64,
    pub write_errors: AtomicU64,
    pub wait_errors: AtomicU64,
    pub padding_sum: AtomicU64,
    pub padding_samples: AtomicU64,
    /// u64::MAX means "no sample yet".
    pub padding_min: AtomicU64,
    pub padding_max: AtomicU64,
    pub last_padding: AtomicU32,
    pub max_gap_ms: AtomicU32,
    pub stream_latency_hns: AtomicI64,
    pub buffer_frames: AtomicU32,
    pub last_error_code: AtomicI64,
    pub mmcss_ok: AtomicBool,
}

impl StreamShared {
    fn new(freq_hz: f64) -> Self {
        let s = Self::default();
        s.freq_bits.store(freq_hz.to_bits(), Relaxed);
        s.padding_min.store(u64::MAX, Relaxed);
        s.last_error_code.store(0, Relaxed);
        s
    }

    pub fn set_freq(&self, hz: f64) {
        self.freq_bits.store(hz.to_bits(), Relaxed);
    }
}

// ---------------------------------------------------------------------------
// Serializable results
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct StreamStats {
    pub role: String,
    pub endpoint_index: usize,
    pub endpoint_name: String,
    pub endpoint_id: String,
    pub bus: String,
    pub profile: Option<String>,
    pub initial_tone_hz: f64,
    pub ok: bool,
    pub init_error: Option<String>,
    pub mmcss_registered: bool,
    pub mmcss_error: Option<String>,
    pub mix_format: Option<String>,
    pub requested_format: String,
    pub buffer_duration_requested_ms: f64,
    pub buffer_frames: u32,
    pub buffer_ms: Option<f64>,
    pub device_default_period_ms: Option<f64>,
    pub device_min_period_ms: Option<f64>,
    pub stream_latency_ms: Option<f64>,
    pub frames_written: u64,
    pub seconds_rendered: f64,
    pub underruns: u64,
    pub event_timeouts: u64,
    pub empty_events: u64,
    pub coalesced_wakeups: u64,
    pub late_events: u64,
    pub write_errors: u64,
    pub wait_errors: u64,
    pub last_error_code: Option<String>,
    pub max_gap_ms: u32,
    pub padding_frames_min: Option<u32>,
    pub padding_frames_max: Option<u32>,
    pub padding_frames_avg: Option<f64>,
    pub padding_ms_avg: Option<f64>,
    pub device_lost: bool,
    pub started_at: Option<String>,
    pub stopped_at: Option<String>,
    pub run_seconds: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StreamSpec {
    pub role: String,
    pub endpoint_index: usize,
    pub endpoint_id: String,
    pub endpoint_name: String,
    pub bus: String,
    pub profile: Option<String>,
    pub initial_tone_hz: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PhaseRecord {
    pub name: String,
    pub started_at: String,
    pub ended_at: String,
    pub elapsed_start_s: f64,
    pub elapsed_end_s: f64,
    pub duration_s: f64,
    pub tone_a_hz: f64,
    pub tone_b_hz: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TimelineEvent {
    pub at: String,
    pub elapsed_s: f64,
    pub event: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceEventRecord {
    pub at: String,
    pub elapsed_s: f64,
    pub kind: String,
    pub device_id: Option<String>,
    pub related_to_target: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunOutcome {
    pub run_started_at: String,
    pub run_ended_at: String,
    pub planned_duration_s: f64,
    pub actual_duration_s: f64,
    pub stop_reason: String,
    pub phases: Vec<PhaseRecord>,
    pub timeline: Vec<TimelineEvent>,
    pub device_events: Vec<DeviceEventRecord>,
    pub streams: Vec<StreamStats>,
}

#[derive(Debug, Clone)]
pub struct RunConfig {
    pub duration_s: f64,
    /// Length of phase 1 (distinct tones). Phase 2 (same tone) gets the rest.
    pub distinct_phase_s: f64,
    pub tone_a: f64,
    pub tone_b: f64,
    pub buffer_ms: f64,
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn wasapi_error_code(e: &WasapiError) -> i64 {
    match e {
        WasapiError::Windows(inner) => inner.code().0 as i64,
        WasapiError::RegisterNotifications(inner) => inner.code().0 as i64,
        _ => 0,
    }
}

fn format_hresult(code: i64) -> String {
    format!("0x{:08X}", code as u32)
}

fn now_rfc3339() -> String {
    chrono::Local::now().to_rfc3339()
}

fn format_mix_format(fmt: &WaveFormat) -> String {
    let sub = match fmt.get_subformat() {
        Ok(SampleType::Float) => "float".to_string(),
        Ok(SampleType::Int) => "int".to_string(),
        Err(_) => "unknown".to_string(),
    };
    format!(
        "{} Hz, {} ch, {} bits ({}), block align {}",
        fmt.get_samplespersec(),
        fmt.get_nchannels(),
        fmt.get_bitspersample(),
        sub,
        fmt.get_blockalign()
    )
}

/// Try to enter the MMCSS "Pro Audio" class for the current thread.
/// Returns `(handle, error)`; on failure the caller continues without MMCSS.
fn register_mmcss() -> (Option<windows::Win32::Foundation::HANDLE>, Option<String>) {
    let mut task_index: u32 = 0;
    // SAFETY: `w!("Pro Audio")` is a static NUL-terminated UTF-16 literal and
    // `task_index` is a valid out pointer as required by the API.
    match unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut task_index) } {
        Ok(handle) => {
            // Best effort: raise the MMCSS priority. Failure is not fatal.
            let _ = unsafe { AvSetMmThreadPriority(handle, AVRT_PRIORITY_HIGH) };
            (Some(handle), None)
        }
        Err(e) => (None, Some(format!("{e}"))),
    }
}

// ---------------------------------------------------------------------------
// Audio thread
// ---------------------------------------------------------------------------

/// Spawn one output stream thread. The thread owns its COM apartment, its
/// WASAPI client and its tone generator for the whole lifetime of the stream.
pub fn spawn_stream(
    spec: StreamSpec,
    cfg: RunConfig,
) -> (Arc<StreamShared>, JoinHandle<StreamStats>) {
    let shared = Arc::new(StreamShared::new(spec.initial_tone_hz));
    let shared_for_thread = Arc::clone(&shared);
    let join = thread::Builder::new()
        .name(format!("duosound-out-{}", spec.role))
        .spawn(move || {
            let stats = stream_thread_main(&spec, &cfg, &shared_for_thread);
            shared_for_thread.finished.store(true, Relaxed);
            stats
        })
        .expect("failed to spawn audio thread");
    (shared, join)
}

fn stream_thread_main(spec: &StreamSpec, cfg: &RunConfig, shared: &StreamShared) -> StreamStats {
    let mut stats = StreamStats {
        role: spec.role.clone(),
        endpoint_index: spec.endpoint_index,
        endpoint_name: spec.endpoint_name.clone(),
        endpoint_id: spec.endpoint_id.clone(),
        bus: spec.bus.clone(),
        profile: spec.profile.clone(),
        initial_tone_hz: spec.initial_tone_hz,
        requested_format: CANONICAL_FORMAT_DESC.to_string(),
        buffer_duration_requested_ms: cfg.buffer_ms,
        ..Default::default()
    };

    // SAFETY: each audio thread initializes COM for itself. `initialize_mta`
    // is `CoInitializeEx(NULL, COINIT_MULTITHREADED)`.
    let hr = initialize_mta();
    if hr.is_err() {
        stats.init_error = Some(format!("CoInitializeEx(MTA) failed: 0x{:08X}", hr.0));
        return stats;
    }

    let (mmcss_handle, mmcss_err) = register_mmcss();
    stats.mmcss_registered = mmcss_handle.is_some();
    stats.mmcss_error = mmcss_err;
    shared.mmcss_ok.store(stats.mmcss_registered, Relaxed);

    let result = run_stream_inner(spec, cfg, shared, &mut stats);

    if let Err(e) = result {
        if stats.init_error.is_none() && !shared.started.load(Relaxed) {
            stats.init_error = Some(e);
        } else {
            stats.write_errors = shared.write_errors.load(Relaxed);
            if stats.last_error_code.is_none() {
                stats.last_error_code = Some(e);
            }
        }
    }

    if let Some(h) = mmcss_handle {
        // SAFETY: handle returned by AvSetMmThreadCharacteristicsW on this thread.
        let _ = unsafe { AvRevertMmThreadCharacteristics(h) };
    }
    // SAFETY: balances the initialize_mta() call above on this thread.
    unsafe { deinitialize() };
    stats.stopped_at = Some(now_rfc3339());
    stats
}

fn run_stream_inner(
    spec: &StreamSpec,
    cfg: &RunConfig,
    shared: &StreamShared,
    stats: &mut StreamStats,
) -> Result<(), String> {
    let enumerator = DeviceEnumerator::new().map_err(|e| format!("DeviceEnumerator::new: {e}"))?;
    let device = enumerator
        .get_device(&spec.endpoint_id)
        .map_err(|e| format!("get_device: {e}"))?;
    let mut client = device
        .get_iaudioclient()
        .map_err(|e| format!("get_iaudioclient: {e}"))?;

    if let Ok(fmt) = client.get_mixformat() {
        stats.mix_format = Some(format_mix_format(&fmt));
    }
    if let Ok((def_hns, min_hns)) = client.get_device_period() {
        stats.device_default_period_ms = Some(def_hns as f64 / 10_000.0);
        stats.device_min_period_ms = Some(min_hns as f64 / 10_000.0);
    }

    let desired = WaveFormat::new(
        32,
        32,
        SampleType::Float,
        SAMPLE_RATE as usize,
        CHANNELS,
        None,
    );
    let buffer_hns = (cfg.buffer_ms * 10_000.0).round() as i64;
    let mode = StreamMode::EventsShared {
        autoconvert: true,
        buffer_duration_hns: buffer_hns,
    };
    client
        .initialize_client(&desired, Direction::Render, mode, None)
        .map_err(|e| format!("initialize_client(shared, event-driven, autoconvert): {e}"))?;

    let event = client
        .set_get_eventhandle()
        .map_err(|e| format!("set_get_eventhandle: {e}"))?;
    let render = client
        .get_audiorenderclient()
        .map_err(|e| format!("get_audiorenderclient: {e}"))?;

    let buffer_frames = client
        .get_buffer_size()
        .map_err(|e| format!("get_buffer_size: {e}"))?;
    stats.buffer_frames = buffer_frames;
    shared.buffer_frames.store(buffer_frames, Relaxed);
    if buffer_frames == 0 {
        return Err("WASAPI reported a zero-frame buffer".to_string());
    }
    stats.buffer_ms = Some(buffer_frames as f64 * 1000.0 / SAMPLE_RATE as f64);
    if let Ok(lat) = client.get_stream_latency() {
        stats.stream_latency_ms = Some(lat as f64 / 10_000.0);
        shared.stream_latency_hns.store(lat, Relaxed);
    }

    // Preallocate everything the render loop touches.
    let max_bytes = buffer_frames as usize * FRAME_BYTES;
    let mut buffer: Vec<u8> = vec![0u8; max_bytes];
    let mut tone = ToneGen::new(
        spec.initial_tone_hz,
        crate::tone::DEFAULT_AMPLITUDE,
        crate::tone::DEFAULT_RAMP_FRAMES,
    );
    let mut current_freq_bits = spec.initial_tone_hz.to_bits();

    // Pre-fill the engine buffer before starting (WASAPI render requirement).
    let prefill = client
        .get_available_space_in_frames()
        .map_err(|e| format!("get_available_space_in_frames (prefill): {e}"))?
        as usize;
    if prefill > 0 {
        let n = prefill.min(buffer_frames as usize);
        tone.fill(n, &mut buffer[..n * FRAME_BYTES]);
        render
            .write_to_device(&buffer[..n * FRAME_BYTES], None)
            .map_err(|e| format!("write_to_device (prefill): {e}"))?;
        shared.frames_written.fetch_add(n as u64, Relaxed);
    }

    client
        .start_stream()
        .map_err(|e| format!("start_stream: {e}"))?;
    stats.started_at = Some(now_rfc3339());
    shared.started.store(true, Relaxed);

    // ------------------------------------------------------------------
    // Real-time render loop: atomics, preallocated buffer, no locks.
    // ------------------------------------------------------------------
    let half_buffer = buffer_frames / 2;
    let mut last_event = Instant::now();
    let mut tone_frames = prefill.min(buffer_frames as usize) as u64;
    loop {
        if shared.stop.load(Relaxed) || shared.device_lost.load(Relaxed) {
            break;
        }
        match event.wait_for_event(EVENT_WAIT_TIMEOUT_MS) {
            Ok(()) => {
                let now = Instant::now();
                let gap_ms = now
                    .duration_since(last_event)
                    .as_millis()
                    .min(u32::MAX as u128) as u32;
                last_event = now;
                let prev_max = shared.max_gap_ms.load(Relaxed);
                if gap_ms > prev_max {
                    shared.max_gap_ms.store(gap_ms, Relaxed);
                }
                if gap_ms > LATE_EVENT_GAP_MS {
                    shared.late_events.fetch_add(1, Relaxed);
                }

                let wanted_bits = shared.freq_bits.load(Relaxed);
                if wanted_bits != current_freq_bits {
                    tone.set_freq(f64::from_bits(wanted_bits));
                    current_freq_bits = wanted_bits;
                }

                match client.get_available_space_in_frames() {
                    Ok(0) => {
                        shared.empty_events.fetch_add(1, Relaxed);
                    }
                    Ok(space) => {
                        let padding = buffer_frames.saturating_sub(space);
                        if padding == 0 {
                            // The engine drained the buffer completely: underrun.
                            shared.underruns.fetch_add(1, Relaxed);
                        }
                        if space >= half_buffer && space > 0 {
                            shared.coalesced_wakeups.fetch_add(1, Relaxed);
                        }
                        shared.padding_sum.fetch_add(padding as u64, Relaxed);
                        shared.padding_samples.fetch_add(1, Relaxed);
                        let _ = shared
                            .padding_min
                            .try_update(Relaxed, Relaxed, |cur| Some(cur.min(padding as u64)));
                        let _ = shared
                            .padding_max
                            .try_update(Relaxed, Relaxed, |cur| Some(cur.max(padding as u64)));
                        shared.last_padding.store(padding, Relaxed);

                        let frames = (space as usize).min(buffer_frames as usize);
                        tone.fill(frames, &mut buffer[..frames * FRAME_BYTES]);
                        tone_frames += frames as u64;
                        match render.write_to_device(&buffer[..frames * FRAME_BYTES], None) {
                            Ok(()) => {
                                shared.frames_written.fetch_add(frames as u64, Relaxed);
                            }
                            Err(e) => {
                                shared.write_errors.fetch_add(1, Relaxed);
                                shared.last_error_code.store(wasapi_error_code(&e), Relaxed);
                            }
                        }
                    }
                    Err(e) => {
                        shared.write_errors.fetch_add(1, Relaxed);
                        shared.last_error_code.store(wasapi_error_code(&e), Relaxed);
                    }
                }
            }
            Err(WasapiError::EventTimeout) => {
                if shared.stop.load(Relaxed) || shared.device_lost.load(Relaxed) {
                    break;
                }
                shared.event_timeouts.fetch_add(1, Relaxed);
            }
            Err(e) => {
                shared.wait_errors.fetch_add(1, Relaxed);
                shared.last_error_code.store(wasapi_error_code(&e), Relaxed);
                // A non-timeout wait error means the event handle is no longer
                // usable; leave the loop rather than spinning.
                break;
            }
        }
    }

    // ------------------------------------------------------------------
    // Teardown (non-real-time path).
    // ------------------------------------------------------------------
    let stop_res = client.stop_stream();
    if let Err(e) = stop_res {
        if shared.last_error_code.load(Relaxed) == 0 {
            shared.last_error_code.store(wasapi_error_code(&e), Relaxed);
        }
    }

    stats.frames_written = shared.frames_written.load(Relaxed);
    stats.seconds_rendered = stats.frames_written as f64 / SAMPLE_RATE as f64;
    stats.underruns = shared.underruns.load(Relaxed);
    stats.event_timeouts = shared.event_timeouts.load(Relaxed);
    stats.empty_events = shared.empty_events.load(Relaxed);
    stats.coalesced_wakeups = shared.coalesced_wakeups.load(Relaxed);
    stats.late_events = shared.late_events.load(Relaxed);
    stats.write_errors = shared.write_errors.load(Relaxed);
    stats.wait_errors = shared.wait_errors.load(Relaxed);
    stats.max_gap_ms = shared.max_gap_ms.load(Relaxed);
    let samples = shared.padding_samples.load(Relaxed);
    if samples > 0 {
        let min = shared.padding_min.load(Relaxed);
        let max = shared.padding_max.load(Relaxed);
        let sum = shared.padding_sum.load(Relaxed);
        stats.padding_frames_min = Some(min as u32);
        stats.padding_frames_max = Some(max as u32);
        let avg = sum as f64 / samples as f64;
        stats.padding_frames_avg = Some(avg);
        stats.padding_ms_avg = Some(avg * 1000.0 / SAMPLE_RATE as f64);
    }
    let code = shared.last_error_code.load(Relaxed);
    if code != 0 {
        stats.last_error_code = Some(format_hresult(code));
    }
    stats.device_lost = shared.device_lost.load(Relaxed);
    let _ = tone_frames;
    stats.ok = stats.started_at.is_some();
    stats.run_seconds = stats.seconds_rendered;
    Ok(())
}

// ---------------------------------------------------------------------------
// Device-change monitor (IMMNotificationClient through the wasapi crate)
// ---------------------------------------------------------------------------

pub struct MonitorHandle {
    stop_tx: Option<Sender<()>>,
    join: Option<JoinHandle<()>>,
    pub events: Arc<Mutex<Vec<DeviceEventRecord>>>,
}

impl MonitorHandle {
    pub fn stop(&mut self) {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

impl Drop for MonitorHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

fn push_device_event(
    events: &Mutex<Vec<DeviceEventRecord>>,
    run_t0: Instant,
    kind: &str,
    device_id: Option<String>,
    related_to_target: bool,
    detail: String,
) {
    if let Ok(mut v) = events.lock() {
        v.push(DeviceEventRecord {
            at: now_rfc3339(),
            elapsed_s: run_t0.elapsed().as_secs_f64(),
            kind: kind.to_string(),
            device_id,
            related_to_target,
            detail,
        });
    }
}

/// Register an `IMMNotificationClient` on a dedicated thread. The thread owns
/// its COM apartment and the registration for the duration of the run.
pub fn spawn_device_monitor(
    watched: Vec<(String, String, Arc<StreamShared>)>,
    run_t0: Instant,
) -> MonitorHandle {
    let events: Arc<Mutex<Vec<DeviceEventRecord>>> = Arc::new(Mutex::new(Vec::new()));
    let (tx, rx) = mpsc::channel::<()>();
    let events_for_thread = Arc::clone(&events);
    let join = thread::Builder::new()
        .name("duosound-device-monitor".into())
        .spawn(move || {
            // SAFETY: this thread owns its COM apartment.
            let hr = initialize_mta();
            if hr.is_err() {
                push_device_event(
                    &events_for_thread,
                    run_t0,
                    "monitor_error",
                    None,
                    false,
                    format!("CoInitializeEx failed: 0x{:08X}", hr.0),
                );
                return;
            }
            let watched_map: HashMap<String, (String, Arc<StreamShared>)> = watched
                .into_iter()
                .map(|(id, role, shared)| (id, (role, shared)))
                .collect();

            let registration: Result<DeviceEventRegistration, WasapiError> = (|| {
                let enumerator = DeviceEnumerator::new()?;
                let mut cb = DeviceEventCallbacks::new();

                {
                    let map = watched_map.clone();
                    let ev = Arc::clone(&events_for_thread);
                    cb.set_device_state_callback(move |id, state| {
                        if let Some((role, shared)) = map.get(&id) {
                            let active = matches!(state, DeviceState::Active);
                            if !active {
                                shared.device_lost.store(true, Relaxed);
                            }
                            push_device_event(
                                &ev,
                                run_t0,
                                "device_state_changed",
                                Some(id),
                                true,
                                format!("{role}: state -> {state:?}"),
                            );
                        }
                    });
                }
                {
                    let map = watched_map.clone();
                    let ev = Arc::clone(&events_for_thread);
                    cb.set_device_removed_callback(move |id| {
                        if let Some((role, shared)) = map.get(&id) {
                            shared.device_lost.store(true, Relaxed);
                            push_device_event(
                                &ev,
                                run_t0,
                                "device_removed",
                                Some(id),
                                true,
                                format!("{role}: endpoint removed"),
                            );
                        }
                    });
                }
                {
                    let map = watched_map.clone();
                    let ev = Arc::clone(&events_for_thread);
                    cb.set_device_added_callback(move |id| {
                        if let Some((role, _)) = map.get(&id) {
                            push_device_event(
                                &ev,
                                run_t0,
                                "device_added",
                                Some(id),
                                true,
                                format!("{role}: endpoint added"),
                            );
                        }
                    });
                }
                {
                    let ev = Arc::clone(&events_for_thread);
                    cb.set_default_device_callback(move |direction, role, id| {
                        if matches!(direction, Direction::Render) {
                            push_device_event(
                                &ev,
                                run_t0,
                                "default_device_changed",
                                id,
                                false,
                                format!("render default for {role} changed"),
                            );
                        }
                    });
                }
                enumerator.register_notification_callback(cb)
            })();

            match registration {
                Ok(reg) => {
                    // Block until the control thread stops the monitor.
                    let _ = rx.recv();
                    drop(reg);
                }
                Err(e) => {
                    push_device_event(
                        &events_for_thread,
                        run_t0,
                        "monitor_error",
                        None,
                        false,
                        format!("register_notification_callback failed: {e}"),
                    );
                    let _ = rx.recv();
                }
            }
            // SAFETY: balances the initialize_mta() call at the top of this thread.
            unsafe { deinitialize() };
        })
        .expect("failed to spawn device monitor thread");

    MonitorHandle {
        stop_tx: Some(tx),
        join: Some(join),
        events,
    }
}

// ---------------------------------------------------------------------------
// Orchestration
// ---------------------------------------------------------------------------

/// Run two independent streams for `cfg.duration_s` seconds:
/// phase 1: A plays `tone_a`, B plays `tone_b`; phase 2: both play `tone_a`.
pub fn run_two_streams(
    a: StreamSpec,
    b: StreamSpec,
    cfg: RunConfig,
    interrupt: Arc<AtomicBool>,
    mut on_event: impl FnMut(&str),
) -> RunOutcome {
    let run_t0 = Instant::now();
    let run_started_at = now_rfc3339();
    let mut timeline: Vec<TimelineEvent> = Vec::new();
    let mut phases: Vec<PhaseRecord> = Vec::new();

    let (shared_a, join_a) = spawn_stream(a.clone(), cfg.clone());
    let (shared_b, join_b) = spawn_stream(b.clone(), cfg.clone());

    let mut monitor = spawn_device_monitor(
        vec![
            (
                a.endpoint_id.clone(),
                "A".to_string(),
                Arc::clone(&shared_a),
            ),
            (
                b.endpoint_id.clone(),
                "B".to_string(),
                Arc::clone(&shared_b),
            ),
        ],
        run_t0,
    );

    // Main-thread COM for periodic device-state polling. The caller has
    // already initialized COM (MTA) on this thread and keeps it alive for the
    // lifetime of the process.
    let poll_enumerator = DeviceEnumerator::new().ok();
    let mut poll_state: HashMap<String, String> = HashMap::new();

    let log_event =
        |timeline: &mut Vec<TimelineEvent>, text: String, on_event: &mut dyn FnMut(&str)| {
            timeline.push(TimelineEvent {
                at: now_rfc3339(),
                elapsed_s: run_t0.elapsed().as_secs_f64(),
                event: text.clone(),
            });
            on_event(&text);
        };

    // Wait for both streams to start (or fail) before beginning the clock.
    let init_deadline = Instant::now() + Duration::from_secs(10);
    let mut a_seen_started = false;
    let mut b_seen_started = false;
    loop {
        if !a_seen_started && shared_a.started.load(Relaxed) {
            a_seen_started = true;
            log_event(&mut timeline, "stream A started".into(), &mut on_event);
        }
        if !b_seen_started && shared_b.started.load(Relaxed) {
            b_seen_started = true;
            log_event(&mut timeline, "stream B started".into(), &mut on_event);
        }
        let a_done = shared_a.finished.load(Relaxed);
        let b_done = shared_b.finished.load(Relaxed);
        if (a_seen_started || a_done) && (b_seen_started || b_done) {
            break;
        }
        if Instant::now() >= init_deadline {
            log_event(
                &mut timeline,
                "initialization timed out after 10 s".into(),
                &mut on_event,
            );
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }

    let both_started = shared_a.started.load(Relaxed) && shared_b.started.load(Relaxed);
    let phase1_started_at = now_rfc3339();
    let mut phase1_elapsed_end: f64 = 0.0;
    let mut phase2_started_at: Option<String> = None;
    let mut phase2_elapsed_start: f64 = 0.0;
    let stop_reason: String;

    if !both_started {
        // Record which stream failed to start and stop the other cleanly.
        if !shared_a.started.load(Relaxed) {
            log_event(
                &mut timeline,
                "stream A failed to start; aborting pair".into(),
                &mut on_event,
            );
        }
        if !shared_b.started.load(Relaxed) {
            log_event(
                &mut timeline,
                "stream B failed to start; aborting pair".into(),
                &mut on_event,
            );
        }
        stop_reason = "init_failed".to_string();
    } else {
        let mut phase: u8 = 1;
        let distinct = cfg.distinct_phase_s.clamp(0.0, cfg.duration_s);
        loop {
            let elapsed = run_t0.elapsed().as_secs_f64();
            if phase == 1 && distinct > 0.0 && elapsed >= distinct && distinct < cfg.duration_s {
                phase = 2;
                shared_b.set_freq(cfg.tone_a);
                phase1_elapsed_end = elapsed;
                let at = now_rfc3339();
                phase2_started_at = Some(at.clone());
                phase2_elapsed_start = elapsed;
                log_event(
                    &mut timeline,
                    format!(
                        "phase 2 started: both streams now play {:.1} Hz (B changed from {:.1} Hz)",
                        cfg.tone_a, cfg.tone_b
                    ),
                    &mut on_event,
                );
            }
            if elapsed >= cfg.duration_s {
                stop_reason = "duration_elapsed".to_string();
                break;
            }
            if interrupt.load(Relaxed) {
                stop_reason = "interrupted_by_user".to_string();
                break;
            }
            if shared_a.finished.load(Relaxed) || shared_b.finished.load(Relaxed) {
                stop_reason = "stream_ended_early".to_string();
                break;
            }

            // Periodic device-state polling as a second line of defence next
            // to IMMNotificationClient (e.g. if a callback is missed).
            if let Some(en) = &poll_enumerator {
                for (role, spec, shared) in [("A", &a, &shared_a), ("B", &b, &shared_b)] {
                    let state_str =
                        match en.get_device(&spec.endpoint_id).and_then(|d| d.get_state()) {
                            Ok(s) => format!("{s:?}"),
                            Err(e) => format!("Error({e})"),
                        };
                    let prev = poll_state.insert(role.to_string(), state_str.clone());
                    if prev.as_deref() != Some(state_str.as_str()) && state_str != "Active" {
                        shared.device_lost.store(true, Relaxed);
                        log_event(
                            &mut timeline,
                            format!("poll: {role} endpoint state changed to {state_str}"),
                            &mut on_event,
                        );
                    }
                }
            }
            thread::sleep(Duration::from_millis(100));
        }
    }

    let end_elapsed = run_t0.elapsed().as_secs_f64();
    // Ask both threads to stop; they exit within one event wait (~10 ms) or
    // the 100 ms timeout.
    shared_a.stop.store(true, Relaxed);
    shared_b.stop.store(true, Relaxed);
    let stats_a = join_a.join().unwrap_or_default();
    let stats_b = join_b.join().unwrap_or_default();
    if stats_a.ok {
        log_event(&mut timeline, "stream A stopped".into(), &mut on_event);
    }
    if stats_b.ok {
        log_event(&mut timeline, "stream B stopped".into(), &mut on_event);
    }
    monitor.stop();
    let device_events = monitor.events.lock().map(|v| v.clone()).unwrap_or_default();
    drop(poll_enumerator);

    // Build phase records.
    let run_ended_at = now_rfc3339();
    if phase2_started_at.is_some() {
        phases.push(PhaseRecord {
            name: "phase_1_distinct_tones".into(),
            started_at: phase1_started_at.clone(),
            ended_at: phase2_started_at.clone().unwrap_or_default(),
            elapsed_start_s: 0.0,
            elapsed_end_s: phase1_elapsed_end,
            duration_s: phase1_elapsed_end,
            tone_a_hz: cfg.tone_a,
            tone_b_hz: cfg.tone_b,
        });
        phases.push(PhaseRecord {
            name: "phase_2_same_tone".into(),
            started_at: phase2_started_at.clone().unwrap_or_default(),
            ended_at: run_ended_at.clone(),
            elapsed_start_s: phase2_elapsed_start,
            elapsed_end_s: end_elapsed,
            duration_s: (end_elapsed - phase2_elapsed_start).max(0.0),
            tone_a_hz: cfg.tone_a,
            tone_b_hz: cfg.tone_a,
        });
    } else {
        phases.push(PhaseRecord {
            name: if both_started {
                "phase_1_distinct_tones"
            } else {
                "aborted_before_phase_1"
            }
            .into(),
            started_at: phase1_started_at,
            ended_at: run_ended_at.clone(),
            elapsed_start_s: 0.0,
            elapsed_end_s: end_elapsed,
            duration_s: end_elapsed,
            tone_a_hz: cfg.tone_a,
            tone_b_hz: cfg.tone_b,
        });
    }

    RunOutcome {
        run_started_at,
        run_ended_at,
        planned_duration_s: cfg.duration_s,
        actual_duration_s: end_elapsed,
        stop_reason,
        phases,
        timeline,
        device_events,
        streams: vec![stats_a, stats_b],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hresult_formatting() {
        assert_eq!(format_hresult(0x8007000E_u32 as i32 as i64), "0x8007000E");
        assert_eq!(format_hresult(0), "0x00000000");
    }

    #[test]
    fn stream_shared_starts_with_frequency_and_no_samples() {
        let s = StreamShared::new(440.0);
        assert_eq!(f64::from_bits(s.freq_bits.load(Relaxed)), 440.0);
        assert_eq!(s.padding_min.load(Relaxed), u64::MAX);
        s.set_freq(660.0);
        assert_eq!(f64::from_bits(s.freq_bits.load(Relaxed)), 660.0);
    }

    #[test]
    fn atomic_padding_stats_update_like_the_render_loop() {
        let s = StreamShared::new(440.0);
        for padding in [900u32, 950, 880, 0, 920] {
            s.padding_sum.fetch_add(padding as u64, Relaxed);
            s.padding_samples.fetch_add(1, Relaxed);
            let _ = s
                .padding_min
                .try_update(Relaxed, Relaxed, |cur| Some(cur.min(padding as u64)));
            let _ = s
                .padding_max
                .try_update(Relaxed, Relaxed, |cur| Some(cur.max(padding as u64)));
        }
        assert_eq!(s.padding_min.load(Relaxed), 0);
        assert_eq!(s.padding_max.load(Relaxed), 950);
        assert_eq!(s.padding_sum.load(Relaxed), 3650);
        assert_eq!(s.padding_samples.load(Relaxed), 5);
    }
}
