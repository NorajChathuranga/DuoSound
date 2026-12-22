//! One independent shared-mode, event-driven WASAPI render stream.
//!
//! Each output (A and B) gets its own thread, its own COM apartment, its own
//! WASAPI client, its own ring-buffer consumer, gain ramp, delay line, drift
//! controller and failure domain. One output failing never stops the other.
//!
//! Real-time rules followed by the render loop:
//! - Streams are opened with `AUDCLNT_STREAMFLAGS_EVENTCALLBACK` and
//!   `AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY`
//!   (the `wasapi` crate adds all three for `EventsShared { autoconvert: true }`).
//! - The thread registers with MMCSS ("Pro Audio"); a failure is recorded and
//!   playback continues without it.
//! - The render loop does no allocation, takes no locks and does no blocking
//!   logging. Statistics are plain atomics; every buffer is preallocated.
//! - Errors are stored in a `OnceLock` on the non-real-time exit path.

use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::Sender;
use std::sync::{Arc, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};
use wasapi::{
    deinitialize, initialize_mta, DeviceEnumerator, Direction, SampleType, StreamMode, WasapiError,
    WaveFormat,
};

use super::delay::DelayLine;
use super::format::{db_fs, format_desc, frames_to_ms_at, peak, shared_buffer_hns, CHANNELS};
use super::gain::{GainRamp, OutputControl, MAX_DELAY_MS};
use super::mmcss::{enter_pro_audio, leave_pro_audio};
use super::ring::SpscRing;
use super::synchronizer::{DriftController, LinearResampler};
use super::tone::{ClickTrack, Signal, ToneGen};
use crate::events::{BackendEvent, BACKEND_EVENT_NAME};
use crate::logging::now_iso8601;

/// Wait timeout for one render event. A healthy shared-mode stream signals
/// every engine period (~10 ms); 100 ms without an event is a stall.
const EVENT_WAIT_TIMEOUT_MS: u32 = 100;
/// Consecutive timeouts before the stream is declared dead (3 s).
const MAX_CONSECUTIVE_TIMEOUTS: u32 = 30;
/// Gaps longer than this between render events are counted as "late events".
const LATE_EVENT_GAP_MS: u32 = 25;
/// Target ring occupancy for a capture-fed output (milliseconds). Small enough
/// to keep software latency low while absorbing capture/render scheduling
/// jitter (~one 10 ms engine period at each end). 18 ms holds about two
/// capture periods of buffered frames.
pub const DRIFT_TARGET_MS: f64 = 18.0;
/// Preallocated scratch buffers: 16384 frames (341 ms at 48 kHz). WASAPI
/// shared-mode buffers are far smaller (a few hundred to a few thousand frames).
pub const SCRATCH_FRAMES: usize = 16_384;

/// AUDCLNT_E_DEVICE_INVALIDATED / AUDCLNT_E_RESOURCES_INVALIDATED.
fn is_device_invalidated(error: &WasapiError) -> bool {
    match error {
        WasapiError::Windows(inner) => matches!(inner.code().0 as u32, 0x8889_0004 | 0x8889_000A),
        _ => false,
    }
}

fn format_mix_format(fmt: &WaveFormat) -> String {
    let sub = match fmt.get_subformat() {
        Ok(SampleType::Float) => "float",
        Ok(SampleType::Int) => "int",
        Err(_) => "unknown",
    };
    format!(
        "{} Hz, {} ch, {} bits ({sub})",
        fmt.get_samplespersec(),
        fmt.get_nchannels(),
        fmt.get_bitspersample(),
    )
}

/// Reinterpret canonical `f32` samples as their little-endian byte view.
fn f32_as_bytes(samples: &[f32]) -> &[u8] {
    // SAFETY: every bit pattern of f32 is valid for u8, alignment 1 is always
    // satisfied, and the returned slice borrows `samples` so it cannot outlive it.
    unsafe { std::slice::from_raw_parts(samples.as_ptr().cast::<u8>(), samples.len() * 4) }
}

/// Persisted per-output controls. Kept by the engine even while stopped so a
/// later session starts with the same volume, mute and delay.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputSettings {
    pub volume: f32,
    pub muted: bool,
    pub delay_ms: u32,
}

impl Default for OutputSettings {
    fn default() -> Self {
        Self {
            volume: 1.0,
            muted: false,
            delay_ms: 0,
        }
    }
}

/// Static description of one output slot.
#[derive(Debug, Clone)]
pub struct OutputMeta {
    /// `"a"` or `"b"`.
    pub role: &'static str,
    pub endpoint_id: String,
    pub endpoint_name: String,
    pub bus_label: String,
    pub profile_label: Option<String>,
    /// Session sample rate this output renders at (the loopback source's
    /// native rate, or 48 kHz for tone sources and unknown formats).
    pub session_rate: u32,
}

/// Where an output thread gets its samples from.
pub enum OutputSource {
    /// A generated test signal (each output renders its own, independent copy).
    Tone { hz: f64, click: bool },
    /// Captured audio from this output's own SPSC ring.
    Ring(Arc<SpscRing>),
}

/// Live per-output state shared between the render thread and the engine.
pub struct OutputShared {
    meta: OutputMeta,
    control: OutputControl,
    ring: Option<Arc<SpscRing>>,
    started: AtomicBool,
    finished: AtomicBool,
    failed: AtomicBool,
    device_lost: AtomicBool,
    frames_written: AtomicU64,
    underrun_events: AtomicU64,
    zero_filled_frames: AtomicU64,
    event_timeouts: AtomicU64,
    late_events: AtomicU64,
    empty_events: AtomicU64,
    write_errors: AtomicU64,
    wait_errors: AtomicU64,
    max_gap_ms: AtomicU32,
    buffer_frames: AtomicU32,
    stream_latency_hns: AtomicI64,
    mmcss_registered: AtomicBool,
    correction_ppm_bits: AtomicU64,
    resampler_ratio_bits: AtomicU64,
    emergency_dropped_frames: AtomicU64,
    /// Peak since the coordinator last collected it (non-negative f32 bits).
    meter_peak_bits: AtomicU32,
    /// Peak of the last collected interval, shown in status views.
    last_peak_bits: AtomicU32,
    mix_format: OnceLock<String>,
    error: OnceLock<String>,
}

/// A serializable snapshot of one output's state and counters.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputStatus {
    pub role: &'static str,
    pub endpoint_id: String,
    pub endpoint_name: String,
    pub bus_label: String,
    pub profile_label: Option<String>,
    pub started: bool,
    pub finished: bool,
    pub failed: bool,
    pub active: bool,
    pub volume: f32,
    pub muted: bool,
    pub delay_ms: u32,
    pub frames_written: u64,
    pub seconds_rendered: f64,
    pub underrun_events: u64,
    pub zero_filled_frames: u64,
    pub event_timeouts: u64,
    pub late_events: u64,
    pub empty_events: u64,
    pub write_errors: u64,
    pub wait_errors: u64,
    pub max_gap_ms: u32,
    pub buffer_frames: u32,
    pub buffer_ms: Option<f64>,
    pub stream_latency_ms: Option<f64>,
    pub mmcss_registered: bool,
    pub requested_format: String,
    pub mix_format: Option<String>,
    pub ring_occupancy_frames: Option<u32>,
    pub ring_occupancy_ms: Option<f64>,
    pub ring_pushed_frames: Option<u64>,
    pub ring_popped_frames: Option<u64>,
    pub ring_overflow_frames: Option<u64>,
    pub correction_ppm: Option<f64>,
    pub resampler_ratio: Option<f64>,
    pub emergency_dropped_frames: u64,
    pub device_lost: bool,
    /// Peak sample magnitude of the last emitted meter interval (0.0..=1.0+).
    pub peak: f32,
    pub peak_db: f32,
    pub error: Option<String>,
}

impl OutputShared {
    pub fn new(meta: OutputMeta, settings: &OutputSettings, ring: Option<Arc<SpscRing>>) -> Self {
        Self {
            meta,
            control: OutputControl::new(settings.volume, settings.delay_ms),
            ring,
            started: AtomicBool::new(false),
            finished: AtomicBool::new(false),
            failed: AtomicBool::new(false),
            device_lost: AtomicBool::new(false),
            frames_written: AtomicU64::new(0),
            underrun_events: AtomicU64::new(0),
            zero_filled_frames: AtomicU64::new(0),
            event_timeouts: AtomicU64::new(0),
            late_events: AtomicU64::new(0),
            empty_events: AtomicU64::new(0),
            write_errors: AtomicU64::new(0),
            wait_errors: AtomicU64::new(0),
            max_gap_ms: AtomicU32::new(0),
            buffer_frames: AtomicU32::new(0),
            stream_latency_hns: AtomicI64::new(0),
            mmcss_registered: AtomicBool::new(false),
            correction_ppm_bits: AtomicU64::new(0.0f64.to_bits()),
            resampler_ratio_bits: AtomicU64::new(1.0f64.to_bits()),
            emergency_dropped_frames: AtomicU64::new(0),
            meter_peak_bits: AtomicU32::new(0),
            last_peak_bits: AtomicU32::new(0),
            mix_format: OnceLock::new(),
            error: OnceLock::new(),
        }
        .with_settings(settings)
    }

    fn with_settings(self, settings: &OutputSettings) -> Self {
        self.control.set_mute(settings.muted);
        self
    }

    /// The live control block used by `set_output_volume` / `mute` / `delay`.
    pub fn control(&self) -> &OutputControl {
        &self.control
    }

    pub fn is_active(&self) -> bool {
        self.started.load(Relaxed) && !self.finished.load(Relaxed)
    }

    pub fn is_finished(&self) -> bool {
        self.finished.load(Relaxed)
    }

    /// Publish the highest peak seen since the previous call. Called by the
    /// (non-real-time) coordinator once per meter interval.
    pub fn collect_meter_peak(&self) -> f32 {
        let bits = self.meter_peak_bits.swap(0, Relaxed);
        let current = f32::from_bits(bits);
        // Valid peaks are non-negative, finite f32 values, so unsigned max on
        // the bit patterns orders them correctly.
        let previous = self.last_peak_bits.load(Relaxed);
        let current_bits = current.max(0.0).to_bits();
        if current_bits > previous {
            self.last_peak_bits.store(current_bits, Relaxed);
        }
        f32::from_bits(current_bits)
    }

    pub fn status(&self) -> OutputStatus {
        let started = self.started.load(Relaxed);
        let finished = self.finished.load(Relaxed);
        let last_peak = f32::from_bits(self.last_peak_bits.load(Relaxed));
        let buffer_frames = self.buffer_frames.load(Relaxed);
        let latency_hns = self.stream_latency_hns.load(Relaxed);
        let frames_written = self.frames_written.load(Relaxed);
        let ring = self.ring.as_ref();
        OutputStatus {
            role: self.meta.role,
            endpoint_id: self.meta.endpoint_id.clone(),
            endpoint_name: self.meta.endpoint_name.clone(),
            bus_label: self.meta.bus_label.clone(),
            profile_label: self.meta.profile_label.clone(),
            started,
            finished,
            failed: self.failed.load(Relaxed),
            active: started && !finished,
            volume: self.control.volume(),
            muted: self.control.muted(),
            delay_ms: self.control.delay_ms(),
            frames_written,
            seconds_rendered: frames_written as f64 / self.meta.session_rate as f64,
            underrun_events: self.underrun_events.load(Relaxed),
            zero_filled_frames: self.zero_filled_frames.load(Relaxed),
            event_timeouts: self.event_timeouts.load(Relaxed),
            late_events: self.late_events.load(Relaxed),
            empty_events: self.empty_events.load(Relaxed),
            write_errors: self.write_errors.load(Relaxed),
            wait_errors: self.wait_errors.load(Relaxed),
            max_gap_ms: self.max_gap_ms.load(Relaxed),
            buffer_frames,
            buffer_ms: (buffer_frames > 0)
                .then(|| buffer_frames as f64 * 1000.0 / self.meta.session_rate as f64),
            stream_latency_ms: (latency_hns > 0).then(|| latency_hns as f64 / 10_000.0),
            mmcss_registered: self.mmcss_registered.load(Relaxed),
            requested_format: format_desc(self.meta.session_rate),
            mix_format: self.mix_format.get().cloned(),
            ring_occupancy_frames: ring.map(|r| r.available_frames() as u32),
            ring_occupancy_ms: ring
                .map(|r| frames_to_ms_at(self.meta.session_rate, r.available_frames())),
            ring_pushed_frames: ring.map(|r| r.pushed_frames()),
            ring_popped_frames: ring.map(|r| r.popped_frames()),
            ring_overflow_frames: ring.map(|r| r.overflow_frames()),
            correction_ppm: ring.map(|_| f64::from_bits(self.correction_ppm_bits.load(Relaxed))),
            resampler_ratio: ring.map(|_| f64::from_bits(self.resampler_ratio_bits.load(Relaxed))),
            emergency_dropped_frames: self.emergency_dropped_frames.load(Relaxed),
            device_lost: self.device_lost.load(Relaxed),
            peak: last_peak,
            peak_db: db_fs(last_peak),
            error: self.error.get().cloned(),
        }
    }
}

/// The per-output ring consumer state (only allocated for sharing outputs).
struct RingState {
    ring: Arc<SpscRing>,
    in_buf: Vec<f32>,
    resampler: LinearResampler,
    drift: DriftController,
}

/// Spawn the dedicated render thread for one output.
///
/// `init_tx` receives exactly one message: `Ok(())` once the stream is running
/// (or `Err(message)` if initialization failed before that).
pub fn spawn_output(
    app: AppHandle,
    shared: Arc<OutputShared>,
    source: OutputSource,
    stop: Arc<AtomicBool>,
    init_tx: Sender<Result<(), String>>,
) -> JoinHandle<()> {
    let role = shared.meta.role;
    thread::Builder::new()
        .name(format!("duosound-out-{role}"))
        .spawn(move || output_thread(app, shared, source, stop, init_tx))
        .expect("failed to spawn output thread")
}

fn output_thread(
    app: AppHandle,
    shared: Arc<OutputShared>,
    source: OutputSource,
    stop: Arc<AtomicBool>,
    init_tx: Sender<Result<(), String>>,
) {
    // SAFETY: this thread owns its COM apartment for its whole lifetime.
    let hr = initialize_mta();
    if hr.is_err() {
        let message = format!("CoInitializeEx(MTA) failed: 0x{:08X}", hr.0);
        let _ = shared.error.set(message.clone());
        shared.failed.store(true, Relaxed);
        shared.finished.store(true, Relaxed);
        let _ = init_tx.send(Err(message));
        return;
    }

    let (mmcss_handle, _mmcss_error) = enter_pro_audio();
    shared
        .mmcss_registered
        .store(mmcss_handle.is_some(), Relaxed);

    let result = run_stream(&shared, source, &stop, &init_tx);
    let started = shared.started.load(Relaxed);

    if let Err(error) = result {
        let _ = shared.error.set(error.clone());
        shared.failed.store(true, Relaxed);
        if !started {
            let _ = init_tx.send(Err(error));
        } else if !stop.load(Relaxed) {
            tracing::error!(
                role = shared.meta.role,
                endpoint = %shared.meta.endpoint_name,
                %error,
                "output stream failed"
            );
            let event = BackendEvent::OutputFailed {
                output: shared.meta.role.to_string(),
                endpoint_id: shared.meta.endpoint_id.clone(),
                endpoint_name: shared.meta.endpoint_name.clone(),
                reason: error,
                failed_at: now_iso8601(),
            };
            if let Err(emit_error) = app.emit(BACKEND_EVENT_NAME, &event) {
                tracing::warn!(%emit_error, "failed to emit output-failed event");
            }
        }
    }

    if let Some(handle) = mmcss_handle {
        // SAFETY: handle came from `enter_pro_audio` on this thread.
        unsafe { leave_pro_audio(handle) };
    }
    // SAFETY: balances the initialize_mta() call above on this thread.
    unsafe { deinitialize() };
    shared.finished.store(true, Relaxed);
}

fn run_stream(
    shared: &OutputShared,
    source: OutputSource,
    stop: &AtomicBool,
    init_tx: &Sender<Result<(), String>>,
) -> Result<(), String> {
    let role = shared.meta.role;
    let enumerator = DeviceEnumerator::new()
        .map_err(|error| format!("DeviceEnumerator::new failed: {error}"))?;
    let device = enumerator
        .get_device(&shared.meta.endpoint_id)
        .map_err(|error| {
            format!(
                "cannot open endpoint '{}': {error}",
                shared.meta.endpoint_name
            )
        })?;
    let mut client = device.get_iaudioclient().map_err(|error| {
        format!(
            "IAudioClient activation failed on '{}': {error}",
            shared.meta.endpoint_name
        )
    })?;

    if let Ok(fmt) = client.get_mixformat() {
        let _ = shared.mix_format.set(format_mix_format(&fmt));
    }

    let desired = WaveFormat::new(
        32,
        32,
        SampleType::Float,
        shared.meta.session_rate as usize,
        CHANNELS,
        None,
    );
    // Use the endpoint's engine period (typically 10 ms) instead of a large
    // fixed buffer. Shared-mode event-driven streams are paced by Windows'
    // audio engine anyway; requesting the default period keeps software
    // latency bounded without risking buffer underruns.
    let buffer_hns = shared_buffer_hns(client.get_device_period().ok());
    let mode = StreamMode::EventsShared {
        autoconvert: true,
        buffer_duration_hns: buffer_hns,
    };
    client
        .initialize_client(&desired, Direction::Render, mode, None)
        .map_err(|error| {
            format!(
                "shared event-driven Initialize failed on '{}': {error}",
                shared.meta.endpoint_name
            )
        })?;

    let event = client
        .set_get_eventhandle()
        .map_err(|error| format!("set_get_eventhandle failed: {error}"))?;
    let render = client
        .get_audiorenderclient()
        .map_err(|error| format!("get_audiorenderclient failed: {error}"))?;
    let buffer_frames = client
        .get_buffer_size()
        .map_err(|error| format!("get_buffer_size failed: {error}"))?
        as usize;
    if buffer_frames == 0 {
        return Err("WASAPI reported a zero-frame buffer".to_string());
    }
    if buffer_frames > SCRATCH_FRAMES {
        return Err(format!(
            "WASAPI buffer of {buffer_frames} frames exceeds the preallocated scratch of {SCRATCH_FRAMES} frames"
        ));
    }
    shared.buffer_frames.store(buffer_frames as u32, Relaxed);
    if let Ok(latency) = client.get_stream_latency() {
        shared.stream_latency_hns.store(latency, Relaxed);
    }

    // Preallocate everything the render loop touches.
    let mut out_buf: Vec<f32> = vec![0.0; SCRATCH_FRAMES * CHANNELS];
    let (mut signal, mut ring_state) = match source {
        OutputSource::Tone { hz, click } => {
            let signal = if click {
                Signal::Click(ClickTrack::new())
            } else {
                Signal::Tone(ToneGen::new(hz as f32))
            };
            (Some(signal), None)
        }
        OutputSource::Ring(ring) => (
            None,
            Some(RingState {
                ring,
                in_buf: vec![0.0; SCRATCH_FRAMES * CHANNELS],
                resampler: LinearResampler::new(SCRATCH_FRAMES),
                drift: DriftController::new(DRIFT_TARGET_MS, shared.meta.session_rate),
            }),
        ),
    };
    let mut gain_ramp = GainRamp::new(shared.control.effective_gain());
    let mut delay_line = DelayLine::new(MAX_DELAY_MS);

    // Pre-fill the engine buffer before Start (render clients are expected to
    // have data available at Start). Tone outputs pre-render signal; sharing
    // outputs start with silence while the ring primes.
    let prefill = client
        .get_available_space_in_frames()
        .map(|space| space as usize)
        .unwrap_or(buffer_frames)
        .min(buffer_frames)
        .min(SCRATCH_FRAMES);
    if prefill > 0 {
        let slice = &mut out_buf[..prefill * CHANNELS];
        slice.fill(0.0);
        if let Some(signal) = &mut signal {
            signal.fill(prefill, slice);
        }
        render
            .write_to_device(f32_as_bytes(slice), None)
            .map_err(|error| format!("prefill write failed: {error}"))?;
    }

    client
        .start_stream()
        .map_err(|error| format!("start_stream failed: {error}"))?;
    shared.started.store(true, Relaxed);
    let _ = init_tx.send(Ok(()));
    tracing::info!(
        role,
        endpoint = %shared.meta.endpoint_name,
        buffer_frames,
        mmcss = shared.mmcss_registered.load(Relaxed),
        "output stream started"
    );

    let mut last_event = Instant::now();
    let mut consecutive_timeouts: u32 = 0;

    let loop_result: Result<(), String> = loop {
        if stop.load(Relaxed) {
            break Ok(());
        }
        match event.wait_for_event(EVENT_WAIT_TIMEOUT_MS) {
            Ok(()) => {
                consecutive_timeouts = 0;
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

                let space = match client.get_available_space_in_frames() {
                    Ok(0) => {
                        shared.empty_events.fetch_add(1, Relaxed);
                        continue;
                    }
                    Ok(space) => (space as usize).min(buffer_frames),
                    Err(error) => {
                        shared.write_errors.fetch_add(1, Relaxed);
                        break Err(format!("get_available_space_in_frames failed: {error}"));
                    }
                };
                if space == 0 {
                    continue;
                }

                if let Some(signal) = &mut signal {
                    signal.fill(space, &mut out_buf[..space * CHANNELS]);
                } else if let Some(state) = &mut ring_state {
                    // Bounded drift control: observe occupancy, apply the
                    // bounded ratio, and drop excess frames if the ring ran
                    // past the high-water mark despite resampling.
                    let occupancy = state.ring.available_frames();
                    let ratio = state.drift.observe(occupancy);
                    let emergency_drop = state.drift.take_emergency_drop();
                    if emergency_drop > 0 {
                        let dropped = state.ring.drop_frames(emergency_drop);
                        shared
                            .emergency_dropped_frames
                            .fetch_add(dropped as u64, Relaxed);
                    }
                    let want_in =
                        (((space as f64) * ratio).ceil() as usize + 4).min(SCRATCH_FRAMES);
                    let got = state
                        .ring
                        .pop_frames(&mut state.in_buf[..want_in * CHANNELS]);
                    let produced = state.resampler.process(
                        &state.in_buf[..got * CHANNELS],
                        got,
                        &mut out_buf,
                        space,
                        ratio,
                    );
                    if produced < space {
                        out_buf[produced * CHANNELS..space * CHANNELS].fill(0.0);
                        shared.underrun_events.fetch_add(1, Relaxed);
                        shared
                            .zero_filled_frames
                            .fetch_add((space - produced) as u64, Relaxed);
                    }
                    shared
                        .correction_ppm_bits
                        .store(state.drift.correction_ppm().to_bits(), Relaxed);
                    shared.resampler_ratio_bits.store(ratio.to_bits(), Relaxed);
                }

                // Click-free gain ramp, then the per-output delay line.
                let target_gain = shared.control.effective_gain();
                let block = &mut out_buf[..space * CHANNELS];
                gain_ramp.process(block, target_gain);
                delay_line.set_delay_frames(shared.control.delay_frames());
                delay_line.process(block);

                // Activity meter: highest |sample| in this block. The block is
                // already bounded to [0, 1] by the gain stage and clamp below.
                let block_peak = peak(block).clamp(0.0, 1.0);
                if block_peak > 0.0 {
                    shared
                        .meter_peak_bits
                        .fetch_max(block_peak.to_bits(), Relaxed);
                }

                match render.write_to_device(f32_as_bytes(block), None) {
                    Ok(()) => {
                        let total = shared.frames_written.load(Relaxed) + space as u64;
                        shared.frames_written.store(total, Relaxed);
                    }
                    Err(error) => {
                        shared.write_errors.fetch_add(1, Relaxed);
                        if is_device_invalidated(&error) {
                            shared.device_lost.store(true, Relaxed);
                        }
                        break Err(format!("write_to_device failed: {error}"));
                    }
                }
            }
            Err(WasapiError::EventTimeout) => {
                shared.event_timeouts.fetch_add(1, Relaxed);
                consecutive_timeouts += 1;
                if consecutive_timeouts > MAX_CONSECUTIVE_TIMEOUTS {
                    shared.device_lost.store(true, Relaxed);
                    break Err(format!(
                        "no render events for {} ms; the endpoint may have been removed",
                        MAX_CONSECUTIVE_TIMEOUTS as u64 * EVENT_WAIT_TIMEOUT_MS as u64
                    ));
                }
            }
            Err(error) => {
                shared.wait_errors.fetch_add(1, Relaxed);
                break Err(format!("wait_for_event failed: {error}"));
            }
        }
    };

    if let Err(error) = client.stop_stream() {
        tracing::warn!(role, %error, "stop_stream returned an error during teardown");
    }
    loop_result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::format::{CANONICAL_FORMAT_DESC, FRAME_BYTES, SAMPLE_RATE};

    fn meta() -> OutputMeta {
        OutputMeta {
            role: "a",
            endpoint_id: "id-a".into(),
            endpoint_name: "Speakers".into(),
            bus_label: "Wired".into(),
            profile_label: None,
            session_rate: SAMPLE_RATE,
        }
    }

    #[test]
    fn settings_default_to_unity_unmuted_no_delay() {
        let settings = OutputSettings::default();
        assert_eq!(settings.volume, 1.0);
        assert!(!settings.muted);
        assert_eq!(settings.delay_ms, 0);
    }

    #[test]
    fn idle_status_reflects_settings_and_static_metadata() {
        let settings = OutputSettings {
            volume: 0.5,
            muted: true,
            delay_ms: 25,
        };
        let shared = OutputShared::new(meta(), &settings, None);
        let status = shared.status();
        assert_eq!(status.role, "a");
        assert!(!status.started);
        assert!(!status.active);
        assert!(!status.finished);
        assert_eq!(status.volume, 0.5);
        assert!(status.muted);
        assert_eq!(status.delay_ms, 25);
        assert_eq!(status.frames_written, 0);
        assert_eq!(status.requested_format, CANONICAL_FORMAT_DESC);
        assert!(status.ring_occupancy_frames.is_none());
        assert_eq!(status.mix_format, None);
    }

    #[test]
    fn control_changes_are_visible_in_status() {
        let shared = OutputShared::new(meta(), &OutputSettings::default(), None);
        shared.control().set_volume(0.25);
        shared.control().set_mute(true);
        shared.control().set_delay_ms(40);
        let status = shared.status();
        assert_eq!(status.volume, 0.25);
        assert!(status.muted);
        assert_eq!(status.delay_ms, 40);
    }

    #[test]
    fn invalidated_hresults_are_recognised() {
        let invalidated = WasapiError::Windows(windows::core::Error::from_hresult(
            windows::core::HRESULT(0x8889_0004u32 as i32),
        ));
        assert!(is_device_invalidated(&invalidated));
        let resources = WasapiError::Windows(windows::core::Error::from_hresult(
            windows::core::HRESULT(0x8889_000Au32 as i32),
        ));
        assert!(is_device_invalidated(&resources));
        let other = WasapiError::Windows(windows::core::Error::from_hresult(
            windows::core::HRESULT(0x8007_000Eu32 as i32),
        ));
        assert!(!is_device_invalidated(&other));
        assert!(!is_device_invalidated(&WasapiError::EventTimeout));
    }

    #[test]
    fn f32_byte_view_is_little_endian_and_sized() {
        let samples = [1.0f32, -0.5];
        let bytes = f32_as_bytes(&samples);
        assert_eq!(bytes.len(), 8);
        assert_eq!(f32::from_le_bytes(bytes[0..4].try_into().unwrap()), 1.0);
        assert_eq!(f32::from_le_bytes(bytes[4..8].try_into().unwrap()), -0.5);
    }

    #[test]
    fn scratch_buffer_byte_size_matches_its_frame_budget() {
        let bytes = SCRATCH_FRAMES * FRAME_BYTES;
        assert_eq!(bytes / CHANNELS, SCRATCH_FRAMES * 4);
    }
}
