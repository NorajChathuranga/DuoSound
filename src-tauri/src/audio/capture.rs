//! Loopback capture for audio sharing.
//!
//! Two documented WASAPI loopback sources are supported:
//! - **Process loopback** (`ActivateAudioInterfaceAsync` on the virtual process
//!   loopback device; `AudioClient::new_application_loopback_client(pid, true)`),
//!   capturing the target process tree. Windows build 20348+ is required; the
//!   API itself reports a meaningful error on older builds.
//! - **System loopback** (capture on the default render endpoint), capturing
//!   everything the Windows audio engine mixes on the default output.
//!
//! The engine is asked for the canonical 48 kHz stereo interleaved `f32`
//! format, so packets are already canonical and are only reinterpreted from
//! bytes to `f32`. Each captured packet is pushed into every output's own ring.
//! Capture never opens a capture/microphone endpoint other than the loopback
//! stream described above — never a Bluetooth capture endpoint.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::Sender;
use std::sync::{Arc, OnceLock};
use std::thread::{self, JoinHandle};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};
use wasapi::{
    deinitialize, initialize_mta, AudioClient, DeviceEnumerator, Direction, SampleType, StreamMode,
    WasapiError, WaveFormat,
};

use super::format::{
    format_desc, frames_to_bytes, pick_session_rate, shared_buffer_hns, CHANNELS, FRAME_BYTES,
    SAMPLE_RATE,
};
use super::mmcss::{enter_pro_audio, leave_pro_audio};
use super::ring::SpscRing;
use crate::events::{BackendEvent, BACKEND_EVENT_NAME};
use crate::logging::now_iso8601;

/// Wait timeout for one capture event.
const CAPTURE_WAIT_TIMEOUT_MS: u32 = 100;
/// Consecutive timeouts before the capture stream is declared dead (5 s).
const MAX_CONSECUTIVE_TIMEOUTS: u32 = 50;
/// Preallocated packet buffer: 1 second of stereo f32.
const MAX_PACKET_FRAMES: usize = SAMPLE_RATE as usize;
/// Largest loopback buffer size reported in diagnostics (two seconds).
const MAX_PLAUSIBLE_BUFFER_FRAMES: u32 = SAMPLE_RATE * 2;

/// What the user asked DuoSound to capture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum CaptureRequest {
    /// Capture the audio of one process and its child processes.
    Process { pid: u32 },
    /// Capture everything playing on the default render endpoint.
    System,
}

impl CaptureRequest {
    pub fn kind(&self) -> &'static str {
        match self {
            CaptureRequest::Process { .. } => "process",
            CaptureRequest::System => "system",
        }
    }
}

/// Static description of the capture source.
#[derive(Debug, Clone)]
pub struct CaptureMeta {
    pub request: CaptureRequest,
    pub description: String,
    pub pid: Option<u32>,
    pub process_name: Option<String>,
    pub system_endpoint_id: Option<String>,
    pub system_endpoint_name: Option<String>,
}

impl CaptureMeta {
    pub fn system(endpoint_id: String, endpoint_name: String) -> Self {
        Self {
            request: CaptureRequest::System,
            description: format!("System loopback on \"{endpoint_name}\""),
            pid: None,
            process_name: None,
            system_endpoint_id: Some(endpoint_id),
            system_endpoint_name: Some(endpoint_name),
        }
    }

    pub fn process(pid: u32, process_name: String) -> Self {
        Self {
            request: CaptureRequest::Process { pid },
            description: format!("Process loopback: {process_name} (PID {pid})"),
            pid: Some(pid),
            process_name: Some(process_name),
            system_endpoint_id: None,
            system_endpoint_name: None,
        }
    }
}

/// Live capture state shared between the capture thread and the engine.
pub struct CaptureShared {
    meta: CaptureMeta,
    started: AtomicBool,
    finished: AtomicBool,
    failed: AtomicBool,
    /// Session sample rate: the loopback source's native mix rate when it is
    /// usable, otherwise the canonical 48 kHz.
    sample_rate: AtomicU32,
    packets: AtomicU64,
    frames_captured: AtomicU64,
    silent_packets: AtomicU64,
    discontinuity_packets: AtomicU64,
    read_errors: AtomicU64,
    wait_errors: AtomicU64,
    buffer_frames: AtomicU32,
    mmcss_registered: AtomicBool,
    error: OnceLock<String>,
}

/// A serializable snapshot of the capture state and counters.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureStatus {
    pub kind: &'static str,
    pub description: String,
    pub pid: Option<u32>,
    pub process_name: Option<String>,
    pub system_endpoint_id: Option<String>,
    pub system_endpoint_name: Option<String>,
    pub started: bool,
    pub finished: bool,
    pub failed: bool,
    pub active: bool,
    pub packets: u64,
    pub frames_captured: u64,
    pub seconds_captured: f64,
    pub silent_packets: u64,
    pub discontinuity_packets: u64,
    pub read_errors: u64,
    pub wait_errors: u64,
    pub buffer_frames: u32,
    pub mmcss_registered: bool,
    pub requested_format: String,
    pub sample_rate: u32,
    pub error: Option<String>,
}

impl CaptureShared {
    pub fn new(meta: CaptureMeta) -> Self {
        Self {
            meta,
            started: AtomicBool::new(false),
            finished: AtomicBool::new(false),
            failed: AtomicBool::new(false),
            sample_rate: AtomicU32::new(SAMPLE_RATE),
            packets: AtomicU64::new(0),
            frames_captured: AtomicU64::new(0),
            silent_packets: AtomicU64::new(0),
            discontinuity_packets: AtomicU64::new(0),
            read_errors: AtomicU64::new(0),
            wait_errors: AtomicU64::new(0),
            buffer_frames: AtomicU32::new(0),
            mmcss_registered: AtomicBool::new(false),
            error: OnceLock::new(),
        }
    }

    /// The sample rate the capture stream is delivering (set once the capture
    /// thread has opened the loopback client).
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate.load(Relaxed)
    }

    fn set_sample_rate(&self, rate: u32) {
        self.sample_rate.store(rate, Relaxed);
    }

    pub fn is_active(&self) -> bool {
        self.started.load(Relaxed) && !self.finished.load(Relaxed)
    }

    pub fn is_finished(&self) -> bool {
        self.finished.load(Relaxed)
    }

    pub fn status(&self) -> CaptureStatus {
        let started = self.started.load(Relaxed);
        let finished = self.finished.load(Relaxed);
        let frames_captured = self.frames_captured.load(Relaxed);
        let sample_rate = self.sample_rate();
        CaptureStatus {
            kind: self.meta.request.kind(),
            description: self.meta.description.clone(),
            pid: self.meta.pid,
            process_name: self.meta.process_name.clone(),
            system_endpoint_id: self.meta.system_endpoint_id.clone(),
            system_endpoint_name: self.meta.system_endpoint_name.clone(),
            started,
            finished,
            failed: self.failed.load(Relaxed),
            active: started && !finished,
            packets: self.packets.load(Relaxed),
            frames_captured,
            seconds_captured: frames_captured as f64 / sample_rate as f64,
            silent_packets: self.silent_packets.load(Relaxed),
            discontinuity_packets: self.discontinuity_packets.load(Relaxed),
            read_errors: self.read_errors.load(Relaxed),
            wait_errors: self.wait_errors.load(Relaxed),
            buffer_frames: self.buffer_frames.load(Relaxed),
            mmcss_registered: self.mmcss_registered.load(Relaxed),
            requested_format: format_desc(sample_rate),
            sample_rate,
            error: self.error.get().cloned(),
        }
    }
}

/// Spawn the capture thread. `init_tx` receives exactly one message: `Ok(())`
/// once capture is running, or `Err(message)` if it failed to start.
pub fn spawn_capture(
    app: AppHandle,
    shared: Arc<CaptureShared>,
    rings: Vec<Arc<SpscRing>>,
    stop: Arc<AtomicBool>,
    init_tx: Sender<Result<(), String>>,
) -> JoinHandle<()> {
    thread::Builder::new()
        .name("duosound-capture".into())
        .spawn(move || capture_thread(app, shared, rings, stop, init_tx))
        .expect("failed to spawn capture thread")
}

fn capture_thread(
    app: AppHandle,
    shared: Arc<CaptureShared>,
    rings: Vec<Arc<SpscRing>>,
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

    let result = run_capture(&shared, &rings, &stop, &init_tx);
    let started = shared.started.load(Relaxed);

    if let Err(error) = result {
        let _ = shared.error.set(error.clone());
        shared.failed.store(true, Relaxed);
        if !started {
            let _ = init_tx.send(Err(error));
        } else if !stop.load(Relaxed) {
            tracing::warn!(
                source = %shared.meta.description,
                %error,
                "capture source ended unexpectedly"
            );
            let event = BackendEvent::SourceEnded {
                source: shared.meta.description.clone(),
                reason: error,
                ended_at: now_iso8601(),
            };
            if let Err(emit_error) = app.emit(BACKEND_EVENT_NAME, &event) {
                tracing::warn!(%emit_error, "failed to emit source-ended event");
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

/// Build the capture request format for the loopback stream.
///
/// The session runs at the source's native mix rate when it is usable (the
/// default for CD-quality 44.1 kHz sources and typical 48 kHz system mixes),
/// so Windows does **not** resample the capture; only the sample format is
/// converted to the canonical stereo `f32`. The chosen rate is also published
/// on `shared` before the stream starts so the engine can open matched
/// outputs with it.
fn session_desired_waveformat(mix_rate: Option<u32>) -> WaveFormat {
    let session_rate = pick_session_rate(mix_rate);
    WaveFormat::new(
        32,
        32,
        SampleType::Float,
        session_rate as usize,
        CHANNELS,
        None,
    )
}

fn run_capture(
    shared: &CaptureShared,
    rings: &[Arc<SpscRing>],
    stop: &AtomicBool,
    init_tx: &Sender<Result<(), String>>,
) -> Result<(), String> {
    let mut client = match shared.meta.request {
        CaptureRequest::Process { pid } => AudioClient::new_application_loopback_client(pid, true)
            .map_err(|error| {
                format!("process loopback activation failed for PID {pid}: {error} (Windows 10 build 20348 or later is required)")
            })?,
        CaptureRequest::System => {
            let enumerator = DeviceEnumerator::new()
                .map_err(|error| format!("DeviceEnumerator::new failed: {error}"))?;
            let device = enumerator
                .get_default_device(Direction::Render)
                .map_err(|error| format!("default render endpoint unavailable: {error}"))?;
            device
                .get_iaudioclient()
                .map_err(|error| format!("loopback IAudioClient activation failed: {error}"))?
        }
    };

    let mix_rate = client
        .get_mixformat()
        .ok()
        .map(|wave| wave.get_samplespersec());
    let desired = session_desired_waveformat(mix_rate);
    shared.set_sample_rate(pick_session_rate(mix_rate));
    // System loopback uses the default render endpoint's engine period
    // (typically 10 ms). Process loopback reports no device period; the period
    // is documented as irrelevant there, so the helper's 10 ms fallback is used.
    let buffer_hns = shared_buffer_hns(client.get_device_period().ok());
    let mode = StreamMode::EventsShared {
        autoconvert: true,
        buffer_duration_hns: buffer_hns,
    };
    // The wasapi crate adds AUDCLNT_STREAMFLAGS_LOOPBACK because the underlying
    // client was created for render and is now initialized for capture.
    client
        .initialize_client(&desired, Direction::Capture, mode, None)
        .map_err(|error| format!("loopback Initialize failed: {error}"))?;

    let event = client
        .set_get_eventhandle()
        .map_err(|error| format!("loopback set_get_eventhandle failed: {error}"))?;
    let capture = client
        .get_audiocaptureclient()
        .map_err(|error| format!("loopback get_audiocaptureclient failed: {error}"))?;
    // `GetBufferSize` on the loopback client: some drivers return an
    // implausible frame count for the virtual loopback client, so only publish
    // values that fit within two seconds of canonical audio.
    if let Ok(buffer_frames) = client.get_buffer_size() {
        if buffer_frames > 0 && buffer_frames <= MAX_PLAUSIBLE_BUFFER_FRAMES {
            shared.buffer_frames.store(buffer_frames, Relaxed);
        }
    }

    let mut byte_buf = vec![0u8; frames_to_bytes(MAX_PACKET_FRAMES)];
    let mut converted = vec![0.0f32; MAX_PACKET_FRAMES * CHANNELS];

    client
        .start_stream()
        .map_err(|error| format!("loopback start_stream failed: {error}"))?;
    shared.started.store(true, Relaxed);
    let _ = init_tx.send(Ok(()));
    tracing::info!(
        source = %shared.meta.description,
        mmcss = shared.mmcss_registered.load(Relaxed),
        "loopback capture started"
    );

    let mut consecutive_timeouts: u32 = 0;

    let loop_result: Result<(), String> = 'session: loop {
        if stop.load(Relaxed) {
            break Ok(());
        }
        match event.wait_for_event(CAPTURE_WAIT_TIMEOUT_MS) {
            Ok(()) => {
                consecutive_timeouts = 0;
                loop {
                    match capture.get_next_packet_size() {
                        Ok(Some(0)) => break,
                        Ok(Some(_)) | Ok(None) => {}
                        Err(_) => {
                            shared.read_errors.fetch_add(1, Relaxed);
                            break;
                        }
                    }
                    match capture.read_from_device(&mut byte_buf) {
                        Ok((frames, info)) => {
                            let frames = frames as usize;
                            if frames == 0 {
                                break;
                            }
                            if frames > MAX_PACKET_FRAMES {
                                // Cannot happen with the preallocated buffer size,
                                // but never index out of bounds.
                                shared.read_errors.fetch_add(1, Relaxed);
                                break;
                            }
                            shared.packets.fetch_add(1, Relaxed);
                            if info.flags.silent {
                                shared.silent_packets.fetch_add(1, Relaxed);
                            }
                            if info.flags.data_discontinuity {
                                shared.discontinuity_packets.fetch_add(1, Relaxed);
                            }
                            // Reinterpret the canonical little-endian f32 payload.
                            let bytes = &byte_buf[..frames * FRAME_BYTES];
                            for (dst, chunk) in converted[..frames * CHANNELS]
                                .chunks_exact_mut(CHANNELS)
                                .zip(bytes.chunks_exact(FRAME_BYTES))
                            {
                                dst[0] =
                                    f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                                dst[1] =
                                    f32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
                            }
                            let canonical = &converted[..frames * CHANNELS];
                            for ring in rings {
                                ring.push_frames(canonical);
                            }
                            shared.frames_captured.fetch_add(frames as u64, Relaxed);
                        }
                        Err(WasapiError::DataLengthTooShort { .. }) => {
                            shared.read_errors.fetch_add(1, Relaxed);
                            break;
                        }
                        Err(error) => {
                            shared.read_errors.fetch_add(1, Relaxed);
                            break 'session Err(format!("loopback read failed: {error}"));
                        }
                    }
                }
            }
            Err(WasapiError::EventTimeout) => {
                shared.wait_errors.fetch_add(1, Relaxed);
                consecutive_timeouts += 1;
                if consecutive_timeouts > MAX_CONSECUTIVE_TIMEOUTS {
                    break Err(format!(
                        "no loopback packets for {} ms; the source may have stopped",
                        MAX_CONSECUTIVE_TIMEOUTS as u64 * CAPTURE_WAIT_TIMEOUT_MS as u64
                    ));
                }
            }
            Err(error) => {
                shared.wait_errors.fetch_add(1, Relaxed);
                break Err(format!("loopback event wait failed: {error}"));
            }
        }
    };

    if let Err(error) = client.stop_stream() {
        tracing::warn!(%error, "loopback stop_stream returned an error during teardown");
    }
    loop_result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::format::CANONICAL_FORMAT_DESC;

    #[test]
    fn request_serializes_with_a_type_tag() {
        let system = serde_json::to_value(CaptureRequest::System).expect("serializable");
        assert_eq!(system["type"], "system");
        let process =
            serde_json::to_value(CaptureRequest::Process { pid: 4242 }).expect("serializable");
        assert_eq!(process["type"], "process");
        assert_eq!(process["pid"], 4242);

        let parsed: CaptureRequest = serde_json::from_value(process).expect("deserializable");
        assert_eq!(parsed, CaptureRequest::Process { pid: 4242 });
    }

    #[test]
    fn capture_meta_describes_both_source_kinds() {
        let system = CaptureMeta::system("id".into(), "Speakers".into());
        assert_eq!(system.request.kind(), "system");
        assert!(system.description.contains("Speakers"));
        let process = CaptureMeta::process(1234, "chrome.exe".into());
        assert_eq!(process.request.kind(), "process");
        assert!(process.description.contains("chrome.exe"));
        assert!(process.description.contains("1234"));
    }

    #[test]
    fn fresh_capture_status_is_idle_and_canonical() {
        let shared = CaptureShared::new(CaptureMeta::process(1, "app.exe".into()));
        let status = shared.status();
        assert!(!status.started);
        assert!(!status.active);
        assert!(!status.finished);
        assert_eq!(status.packets, 0);
        assert_eq!(status.requested_format, CANONICAL_FORMAT_DESC);
        assert_eq!(status.sample_rate, SAMPLE_RATE);
        assert_eq!(status.seconds_captured, 0.0);
        assert!(!shared.is_active());
        assert!(!shared.is_finished());
    }

    #[test]
    fn session_format_uses_the_native_rate_when_usable() {
        let fmt = session_desired_waveformat(None);
        assert_eq!(fmt.get_samplespersec(), SAMPLE_RATE);
        assert_eq!(fmt.get_nchannels(), 2);

        let fmt = session_desired_waveformat(Some(44_100));
        assert_eq!(fmt.get_samplespersec(), 44_100);
    }

    #[test]
    fn capture_status_reports_the_session_rate_after_it_is_set() {
        let shared = CaptureShared::new(CaptureMeta::system("id".into(), "Speakers".into()));
        shared.set_sample_rate(96_000);
        let status = shared.status();
        assert_eq!(status.sample_rate, 96_000);
        assert_eq!(status.requested_format, format_desc(96_000));
    }
}
