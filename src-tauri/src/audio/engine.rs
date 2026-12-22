//! Audio session engine: owns running tone/sharing sessions, validates start
//! requests, applies the feedback guard, publishes live statistics and tears
//! sessions down cleanly.
//!
//! One session has at most two independent output threads (A and B) and, for
//! sharing sessions, one loopback capture thread that fans canonical frames
//! out into the two per-output SPSC rings.
//!
//! Evidence note: every counter shown here is read live from WASAPI on this
//! machine, but audible playback has not been measured — it must be confirmed
//! by ear before a claim of `VERIFIED-HW` audio is made. The engine therefore
//! labels its audio status `UNVERIFIED` until a human confirms it.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};

use super::capture::{spawn_capture, CaptureMeta, CaptureRequest, CaptureShared, CaptureStatus};
use super::devices::{validate_selection, DeviceSnapshot, OutputSelection, SelectionError};
use super::format::{ms_to_frames_at, CANONICAL_FORMAT_DESC, CHANNELS, SAMPLE_RATE};
use super::leak::{self, LeakMute};
use super::output::{
    spawn_output, OutputMeta, OutputSettings, OutputShared, OutputSource, OutputStatus,
    DRIFT_TARGET_MS,
};
use super::process_info::{process_name, snapshot_processes};
use super::ring::SpscRing;
use super::sources::{
    find_process_leak_endpoints, process_guard, runtime_guard_violation, system_guard,
};
use crate::error::AppError;
use crate::events::{BackendEvent, BACKEND_EVENT_NAME};
use crate::logging::now_iso8601;

/// Ring capacity per output (2 s worth; rounded up to a power of two frames).
pub const RING_CAPACITY_FRAMES: usize = 96_000;
/// Coordinator statistics interval (~30 events per second for the activity
/// meters; ring/underrun counters travel in the same event).
const STATS_INTERVAL: Duration = Duration::from_millis(33);
/// How often a process-loopback session re-checks the feedback guard.
const GUARD_INTERVAL: Duration = Duration::from_millis(1_000);
/// How long start waits for the rings to prime before outputs begin.
const CAPTURE_PRIME_TIMEOUT: Duration = Duration::from_millis(600);
/// Upper bound for an output/capture thread to initialize.
const INIT_TIMEOUT: Duration = Duration::from_secs(8);
/// File name under the app config directory for persisted audio controls.
const SETTINGS_FILE_NAME: &str = "audio-settings.json";
/// Evidence note attached to every audio status.
pub const AUDIBLE_EVIDENCE_NOTE: &str = "Counters are read live from WASAPI on this machine. Audible playback and ear-to-ear synchronization are not measured by the app and must be confirmed by ear before claiming VERIFIED-HW audio.";

/// A short description of what a session is playing.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceSummary {
    /// `"test_tone"`, `"system"` or `"process"`.
    pub kind: &'static str,
    pub label: String,
    pub pid: Option<u32>,
}

/// Everything the frontend needs to show about the current audio session.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioStatus {
    pub running: bool,
    pub session_id: Option<u64>,
    /// `"test_tone"` or `"sharing"`.
    pub kind: Option<&'static str>,
    pub source: Option<SourceSummary>,
    pub started_at: Option<String>,
    /// Audio time rendered/captured so far (seconds); stable after a stop.
    pub elapsed_seconds: f64,
    pub selection: OutputSelection,
    pub selection_warnings: Vec<String>,
    /// Whether non-selected outputs that would leak the shared source are
    /// muted for the duration of a sharing session.
    pub mute_leaking_outputs: bool,
    /// Names of non-selected outputs currently muted for this session.
    pub leak_muted_endpoints: Vec<String>,
    /// Linear master volume (0.0..=1.0) multiplying both listener volumes.
    pub master_volume: f32,
    pub outputs: Vec<OutputStatus>,
    pub capture: Option<CaptureStatus>,
    pub canonical_format: &'static str,
    pub sample_rate: u32,
    pub evidence: &'static str,
    pub evidence_note: &'static str,
    pub last_error: Option<String>,
}

/// Detailed diagnostics for one session or the engine as a whole.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioDiagnostics {
    pub generated_at: String,
    pub status: AudioStatus,
    pub last_session: Option<AudioStatus>,
    pub engine_error: Option<String>,
    pub ring_capacity_frames: Option<usize>,
    pub drift_target_ms: f64,
    pub canonical_format: &'static str,
    pub sample_rate: u32,
    pub channels: usize,
    pub notes: Vec<&'static str>,
    pub evidence: &'static str,
    pub evidence_note: &'static str,
}

/// Shared state of one running session. Cloned into the coordinator thread.
struct SessionCore {
    id: u64,
    kind: &'static str,
    source: SourceSummary,
    started_at: String,
    selection: OutputSelection,
    selection_warnings: Vec<String>,
    mute_leaking_outputs: bool,
    /// Endpoints muted for this session; restored once the session stops.
    leak_guard: Arc<LeakGuard>,
    master_volume: f32,
    /// Session-wide stop request (explicit stop, runtime feedback guard).
    stop: Arc<AtomicBool>,
    outputs: Vec<Arc<OutputShared>>,
    capture: Option<Arc<CaptureShared>>,
    /// Target PID when the source is process loopback (runtime guard).
    guard_pid: Option<u32>,
    guard_violation: OnceLock<String>,
}

/// Owns the leak-muting side effects of one sharing session so they are
/// restored exactly once when the session ends (and on drop as a safety net).
struct LeakGuard {
    muted: Mutex<Vec<LeakMute>>,
    record_path: Option<PathBuf>,
}

impl LeakGuard {
    fn new(muted: Vec<LeakMute>, record_path: Option<PathBuf>) -> Self {
        Self {
            muted: Mutex::new(muted),
            record_path,
        }
    }

    fn names(&self) -> Vec<String> {
        match self.muted.lock() {
            Ok(guard) => guard.iter().map(|item| item.name.clone()).collect(),
            Err(poisoned) => poisoned
                .into_inner()
                .iter()
                .map(|item| item.name.clone())
                .collect(),
        }
    }

    /// Unmute the endpoints DuoSound muted. Idempotent: later calls do nothing.
    fn restore(&self) {
        let taken = match self.muted.lock() {
            Ok(mut guard) => std::mem::take(&mut *guard),
            Err(poisoned) => std::mem::take(&mut *poisoned.into_inner()),
        };
        if taken.is_empty() {
            return;
        }
        let (failed, errors) = leak::unmute_endpoints(&taken);
        for error in &errors {
            tracing::warn!(%error, "could not restore an output mute changed while sharing");
        }
        if let Some(path) = &self.record_path {
            // Drop the endpoints we just tried from the crash-recovery file and
            // keep the ones that could not be restored so a later launch retries.
            let mut next: Vec<LeakMute> = leak::load_record(path)
                .into_iter()
                .filter(|item| !taken.iter().any(|tried| tried.id == item.id))
                .filter(|item| !failed.iter().any(|retry| retry.id == item.id))
                .collect();
            next.extend(failed);
            leak::save_record(path, &next);
        }
        tracing::info!(
            restored = ?taken.iter().map(|item| item.name.as_str()).collect::<Vec<_>>(),
            "restored non-selected outputs muted while sharing"
        );
    }
}

impl Drop for LeakGuard {
    fn drop(&mut self) {
        self.restore();
    }
}

impl SessionCore {
    fn running(&self) -> bool {
        self.outputs.iter().any(|output| output.is_active())
            || self
                .capture
                .as_ref()
                .map(|capture| capture.is_active())
                .unwrap_or(false)
    }

    fn all_finished(&self) -> bool {
        self.outputs.iter().all(|output| output.is_finished())
            && self
                .capture
                .as_ref()
                .map(|capture| capture.is_finished())
                .unwrap_or(true)
    }

    fn status(&self) -> AudioStatus {
        let outputs: Vec<OutputStatus> = self.outputs.iter().map(|o| o.status()).collect();
        let capture = self.capture.as_ref().map(|c| c.status());
        let rendered = outputs
            .iter()
            .map(|output| output.seconds_rendered)
            .fold(0.0f64, f64::max);
        let captured = capture
            .as_ref()
            .map(|capture| capture.seconds_captured)
            .unwrap_or(0.0);
        let last_error = self
            .guard_violation
            .get()
            .cloned()
            .or_else(|| capture.as_ref().and_then(|c| c.error.clone()))
            .or_else(|| outputs.iter().find_map(|o| o.error.clone()));
        AudioStatus {
            running: self.running(),
            session_id: Some(self.id),
            kind: Some(self.kind),
            source: Some(self.source.clone()),
            started_at: Some(self.started_at.clone()),
            elapsed_seconds: rendered.max(captured),
            selection: self.selection.clone(),
            selection_warnings: self.selection_warnings.clone(),
            mute_leaking_outputs: self.mute_leaking_outputs,
            leak_muted_endpoints: self.leak_guard.names(),
            master_volume: self.master_volume,
            outputs,
            capture,
            canonical_format: CANONICAL_FORMAT_DESC,
            sample_rate: SAMPLE_RATE,
            evidence: "UNVERIFIED",
            evidence_note: AUDIBLE_EVIDENCE_NOTE,
            last_error,
        }
    }
}

struct OutputSlot {
    /// Slot index: 0 for A, 1 for B. A single-output test session has one slot.
    index: usize,
    shared: Arc<OutputShared>,
    join: Option<JoinHandle<()>>,
}

struct CaptureSlot {
    join: Option<JoinHandle<()>>,
}

struct Session {
    core: Arc<SessionCore>,
    outputs: Vec<OutputSlot>,
    capture: Option<CaptureSlot>,
    coordinator: Option<JoinHandle<()>>,
}

struct EngineInner {
    session: Option<Session>,
    last_session: Option<AudioStatus>,
    last_error: Option<String>,
    /// A and B settings, kept across sessions.
    settings: [OutputSettings; 2],
    master_volume: f32,
    /// Silence non-selected outputs that would leak the shared source while a
    /// sharing session runs (restored when the session stops).
    mute_leaking_outputs: bool,
}

fn default_true() -> bool {
    true
}

/// Persisted audio controls (`<app config>/audio-settings.json`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PersistedSettings {
    output_a: OutputSettings,
    output_b: OutputSettings,
    master_volume: f32,
    /// Older settings files predate leak muting; it defaults to enabled.
    #[serde(default = "default_true")]
    mute_leaking_outputs: bool,
}

fn sanitize_unit(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0)
    } else {
        1.0
    }
}

fn sanitize_settings(settings: OutputSettings) -> OutputSettings {
    OutputSettings {
        volume: if settings.volume.is_finite() {
            settings.volume.clamp(0.0, 1.0)
        } else {
            1.0
        },
        muted: settings.muted,
        delay_ms: settings.delay_ms.min(super::gain::MAX_DELAY_MS),
    }
}

/// Process-wide audio engine, owned by `AppState`.
pub struct AudioEngine {
    app: AppHandle,
    inner: Mutex<EngineInner>,
    next_session_id: AtomicU64,
    settings_path: Option<std::path::PathBuf>,
    leak_record_path: Option<PathBuf>,
}

impl AudioEngine {
    pub fn new(app: AppHandle) -> Self {
        let config_dir = app.path().app_config_dir().ok();
        let settings_path = config_dir.as_ref().map(|dir| dir.join(SETTINGS_FILE_NAME));
        let leak_record_path = config_dir.as_ref().map(|dir| leak::record_path(dir));
        let mut inner = EngineInner {
            session: None,
            last_session: None,
            last_error: None,
            settings: [OutputSettings::default(); 2],
            master_volume: 1.0,
            mute_leaking_outputs: true,
        };
        if let Some(path) = &settings_path {
            match std::fs::read_to_string(path) {
                Ok(text) => match serde_json::from_str::<PersistedSettings>(&text) {
                    Ok(saved) => {
                        inner.settings = [
                            sanitize_settings(saved.output_a),
                            sanitize_settings(saved.output_b),
                        ];
                        inner.master_volume = sanitize_unit(saved.master_volume);
                        inner.mute_leaking_outputs = saved.mute_leaking_outputs;
                    }
                    Err(error) => {
                        tracing::warn!(%error, path = %path.display(), "ignoring unreadable audio settings file");
                    }
                },
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => {
                    tracing::warn!(%error, path = %path.display(), "could not read audio settings file");
                }
            }
        }
        if let Some(path) = &leak_record_path {
            // A previous run that ended unexpectedly may have left a
            // non-selected output muted; restore it before starting.
            let _ = leak::recover_from_record(path);
        }
        Self {
            app,
            inner: Mutex::new(inner),
            next_session_id: AtomicU64::new(0),
            settings_path,
            leak_record_path,
        }
    }

    fn persist_settings(&self, inner: &EngineInner) {
        let Some(path) = &self.settings_path else {
            return;
        };
        let persisted = PersistedSettings {
            output_a: inner.settings[0],
            output_b: inner.settings[1],
            master_volume: inner.master_volume,
            mute_leaking_outputs: inner.mute_leaking_outputs,
        };
        let result = (|| -> Result<(), String> {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|error| format!("create {}: {error}", parent.display()))?;
            }
            let json = serde_json::to_string_pretty(&persisted)
                .map_err(|error| format!("serialize settings: {error}"))?;
            std::fs::write(path, json).map_err(|error| format!("write {}: {error}", path.display()))
        })();
        if let Err(error) = result {
            tracing::warn!(%error, "failed to persist audio settings");
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, EngineInner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Build a fresh `OutputShared` for one slot, applying the stored settings
    /// and the current master volume.
    fn output_shared(
        inner: &EngineInner,
        index: usize,
        meta: OutputMeta,
        ring: Option<Arc<SpscRing>>,
    ) -> Arc<OutputShared> {
        let shared = Arc::new(OutputShared::new(meta, &inner.settings[index], ring));
        shared.control().set_master_volume(inner.master_volume);
        shared
    }

    // ------------------------------------------------------------------
    // Queries
    // ------------------------------------------------------------------

    /// Current status: live session if one exists, otherwise an idle view with
    /// the selected endpoints and stored controls.
    pub fn status(
        &self,
        snapshot: Option<&DeviceSnapshot>,
        selection: &OutputSelection,
    ) -> AudioStatus {
        let inner = self.lock();
        match &inner.session {
            Some(session) => session.core.status(),
            None => idle_status(&inner, snapshot, selection),
        }
    }

    /// Diagnostics: live (or idle) status plus the last finished session.
    pub fn diagnostics(
        &self,
        snapshot: Option<&DeviceSnapshot>,
        selection: &OutputSelection,
    ) -> AudioDiagnostics {
        let inner = self.lock();
        let status = match &inner.session {
            Some(session) => session.core.status(),
            None => idle_status(&inner, snapshot, selection),
        };
        AudioDiagnostics {
            generated_at: now_iso8601(),
            status,
            last_session: inner.last_session.clone(),
            engine_error: inner.last_error.clone(),
            ring_capacity_frames: Some(SpscRing::new(RING_CAPACITY_FRAMES).capacity_frames()),
            drift_target_ms: DRIFT_TARGET_MS,
            canonical_format: CANONICAL_FORMAT_DESC,
            sample_rate: SAMPLE_RATE,
            channels: CHANNELS,
            notes: vec![
                "Streams are shared-mode, event-driven WASAPI (AUDCLNT_STREAMFLAGS_EVENTCALLBACK + AUTOCONVERTPCM + SRC_DEFAULT_QUALITY).",
                "Loopback sharing runs at the source's native sample rate (fallback 48 kHz); outputs matched to that rate need no rate conversion, so only endpoints with a different mix rate are resampled (by Windows, once, at the last hop).",
                "WASAPI buffer/latency values are software values and are not the true ear-to-ear delay (Bluetooth transport and earbud latency are invisible to WASAPI).",
                "Bluetooth Hands-Free (HFP) endpoints are never opened; only active Stereo (A2DP) endpoints are accepted for Bluetooth.",
                "Bluetooth capture/microphone endpoints are never opened; only documented loopback streams are used.",
                "While sharing, non-selected outputs holding the source's audio can be muted with the documented IAudioEndpointVolume interface and are restored when the session stops.",
            ],
            evidence: "UNVERIFIED",
            evidence_note: AUDIBLE_EVIDENCE_NOTE,
        }
    }

    // ------------------------------------------------------------------
    // Start / stop
    // ------------------------------------------------------------------

    /// Start a generated test tone (or the click-track calibration signal).
    /// `target` is `None`/`"both"`, `"a"` or `"b"`; a single-output test lets
    /// the user audition one endpoint from the Devices screen.
    pub fn start_test_tone(
        &self,
        snapshot: &DeviceSnapshot,
        selection: &OutputSelection,
        target: Option<&str>,
        hz: f64,
        click: bool,
    ) -> Result<AudioStatus, AppError> {
        if !hz.is_finite() || !(20.0..=20_000.0).contains(&hz) {
            return Err(AppError::InvalidAudioRequest(format!(
                "test tone frequency must be between 20 and 20000 Hz (got {hz})"
            )));
        }
        // One or both selected outputs, in A-then-B order.
        let targets: Vec<(usize, &'static str)> = match target {
            None | Some("both") => selected_roles(selection),
            Some("a") => vec![(0, "a")],
            Some("b") => vec![(1, "b")],
            Some(other) => {
                return Err(AppError::InvalidAudioRequest(format!(
                    "test tone target must be 'both', 'a' or 'b' (got '{other}')"
                )));
            }
        };
        let explicit_single = matches!(target, Some("a") | Some("b"));
        let mut inner = self.lock();
        self.ensure_idle_locked(&mut inner)?;
        let single = targets.len() == 1;
        let selection_warnings = if explicit_single {
            // A single-output test only needs the chosen endpoint to be valid;
            // report warnings for it when it is active.
            let (_, role) = targets[0];
            let endpoint = selected_endpoint(snapshot, selection, role)?;
            if !endpoint.is_available {
                return Err(AppError::DeviceNotActive {
                    id: endpoint.id.clone(),
                    state: endpoint.state,
                });
            }
            let mut warnings = endpoint.warnings.clone();
            warnings.sort();
            warnings.dedup();
            warnings
        } else {
            prepare_selection(snapshot, selection)?
        };

        let stop = Arc::new(AtomicBool::new(false));
        let mut outputs_shared: Vec<Arc<OutputShared>> = Vec::new();
        for &(index, role) in &targets {
            let endpoint = selected_endpoint(snapshot, selection, role)?;
            let meta = meta_for(
                role,
                &endpoint.id,
                &endpoint.name,
                &endpoint.bus_label,
                endpoint.profile_label.as_deref(),
                SAMPLE_RATE,
            );
            outputs_shared.push(Self::output_shared(&inner, index, meta, None));
        }

        let mut joins: Vec<JoinHandle<()>> = Vec::new();
        let mut receivers: Vec<(&'static str, Receiver<Result<(), String>>)> = Vec::new();
        for (&(_, role), shared) in targets.iter().zip(outputs_shared.iter().cloned()) {
            let (tx, rx) = mpsc::channel();
            let join = spawn_output(
                self.app.clone(),
                shared,
                OutputSource::Tone { hz, click },
                Arc::clone(&stop),
                tx,
            );
            joins.push(join);
            receivers.push((role, rx));
        }

        if let Err(error) = wait_all_initialized(receivers) {
            stop_threads(&stop, joins, None);
            inner.last_error = Some(error.clone());
            return Err(AppError::AudioEngine(error));
        }

        let source = if single {
            let role = targets[0].1;
            SourceSummary {
                kind: "test_tone",
                label: if click {
                    format!(
                        "Click track (1 kHz, 20 ms burst once per second) on output {}",
                        role.to_uppercase()
                    )
                } else {
                    format!(
                        "Sine test tone {hz:.1} Hz on output {}",
                        role.to_uppercase()
                    )
                },
                pid: None,
            }
        } else {
            SourceSummary {
                kind: "test_tone",
                label: if click {
                    "Click track: 1 kHz, 20 ms burst once per second".to_string()
                } else {
                    format!("Sine test tone: {hz:.1} Hz (20 ms fade-in)")
                },
                pid: None,
            }
        };
        let core = Arc::new(SessionCore {
            id: self.next_session_id.fetch_add(1, Relaxed) + 1,
            kind: "test_tone",
            source,
            started_at: now_iso8601(),
            selection: selection.clone(),
            selection_warnings,
            mute_leaking_outputs: inner.mute_leaking_outputs,
            leak_guard: Arc::new(LeakGuard::new(Vec::new(), None)),
            master_volume: inner.master_volume,
            stop,
            outputs: outputs_shared,
            capture: None,
            guard_pid: None,
            guard_violation: OnceLock::new(),
        });
        let coordinator = spawn_coordinator(self.app.clone(), Arc::clone(&core));
        let slots = targets
            .iter()
            .map(|&(index, _)| index)
            .zip(joins)
            .zip(core.outputs.iter().cloned())
            .map(|((index, join), shared)| OutputSlot {
                index,
                shared,
                join: Some(join),
            })
            .collect();
        inner.last_error = None;
        inner.session = Some(Session {
            core,
            outputs: slots,
            capture: None,
            coordinator: Some(coordinator),
        });
        tracing::info!(
            session = inner.session.as_ref().map(|s| s.core.id).unwrap_or(0),
            hz,
            click,
            single_output = single,
            "test tone session started"
        );
        Ok(inner
            .session
            .as_ref()
            .map(|session| session.core.status())
            .unwrap_or_else(|| idle_status(&inner, Some(snapshot), selection)))
    }

    /// Start sharing a loopback source (process or system) to the selected outputs.
    pub fn start_sharing(
        &self,
        snapshot: &DeviceSnapshot,
        selection: &OutputSelection,
        request: CaptureRequest,
    ) -> Result<AudioStatus, AppError> {
        let mut inner = self.lock();
        self.ensure_idle_locked(&mut inner)?;
        let mut selection_warnings = prepare_selection(snapshot, selection)?;

        // Feedback guard before touching any endpoint, plus the endpoints that
        // would keep leaking the source to non-selected outputs.
        let (capture_meta, guard_pid, leaks): (CaptureMeta, Option<u32>, Vec<(String, String)>) =
            match &request {
                CaptureRequest::System => {
                    let (id, name) = system_guard(selection)?;
                    // The guard rejected the default output when it is one of
                    // the selected outputs, so it is a leak endpoint here.
                    let leaks = vec![(id.clone(), name.clone())];
                    (CaptureMeta::system(id, name), None, leaks)
                }
                CaptureRequest::Process { pid } => {
                    process_guard(*pid, selection)?;
                    let entries = snapshot_processes();
                    let name = process_name(&entries, *pid).unwrap_or_else(|| format!("PID {pid}"));
                    let leaks = match find_process_leak_endpoints(snapshot, *pid, selection) {
                        Ok(leaks) => leaks,
                        Err(error) => {
                            tracing::warn!(
                                %error,
                                pid,
                                "could not probe non-selected outputs for source leakage; continuing without muting"
                            );
                            Vec::new()
                        }
                    };
                    (CaptureMeta::process(*pid, name), Some(*pid), leaks)
                }
            };

        // Silence non-selected leaky outputs (for example the PC speakers while
        // sharing to Bluetooth earbuds only) for the duration of the session.
        // The previous mute state is restored when the session ends.
        let leak_guard = if inner.mute_leaking_outputs && !leaks.is_empty() {
            let endpoints = leak::dedupe_endpoints(leaks);
            let (muted, errors) = leak::mute_endpoints(&endpoints);
            for error in &errors {
                tracing::warn!(%error, "leak mute failed");
            }
            selection_warnings.extend(errors);
            if let Some(path) = &self.leak_record_path {
                leak::record_muted(path, &muted);
            }
            if !muted.is_empty() {
                tracing::info!(
                    muted = ?muted.iter().map(|item| item.name.as_str()).collect::<Vec<_>>(),
                    "muted non-selected outputs leaking the shared source"
                );
            }
            Arc::new(LeakGuard::new(muted, self.leak_record_path.clone()))
        } else {
            Arc::new(LeakGuard::new(Vec::new(), self.leak_record_path.clone()))
        };

        let stop = Arc::new(AtomicBool::new(false));
        let roles = selected_roles(selection);
        // Resolve the selected endpoints first so selection errors surface
        // before any thread starts. The rings must exist before the capture
        // thread pushes frames, and the output threads are created only after
        // the capture thread reports its native loopback sample rate.
        let mut endpoints: Vec<(String, String, String, Option<String>)> = Vec::new();
        let mut rings: Vec<Arc<SpscRing>> = Vec::new();
        for (_, role) in roles.iter().copied() {
            let endpoint = selected_endpoint(snapshot, selection, role)?;
            endpoints.push((
                endpoint.id.clone(),
                endpoint.name.clone(),
                endpoint.bus_label.clone(),
                endpoint.profile_label.clone(),
            ));
            rings.push(Arc::new(SpscRing::new(RING_CAPACITY_FRAMES)));
        }

        // 1. Capture thread.
        let capture_shared = Arc::new(CaptureShared::new(capture_meta.clone()));
        let (capture_tx, capture_rx) = mpsc::channel();
        let capture_join = spawn_capture(
            self.app.clone(),
            Arc::clone(&capture_shared),
            rings.clone(),
            Arc::clone(&stop),
            capture_tx,
        );
        if let Err(error) = wait_initialized("capture", &capture_rx, INIT_TIMEOUT) {
            stop_threads(&stop, vec![capture_join], None);
            leak_guard.restore();
            inner.last_error = Some(error.clone());
            return Err(AppError::Capture(error));
        }

        // The capture thread set the native loopback sample rate before
        // starting; matched outputs render at that rate with no Windows
        // resampling. Unusable rates fell back to the canonical 48 kHz.
        let session_rate = capture_shared.sample_rate();

        // 2. Prime the rings so the outputs do not start into an empty buffer.
        let target_frames = ms_to_frames_at(session_rate, DRIFT_TARGET_MS);
        let deadline = Instant::now() + CAPTURE_PRIME_TIMEOUT;
        while Instant::now() < deadline
            && !capture_shared.is_finished()
            && rings
                .iter()
                .any(|ring| ring.available_frames() < target_frames)
        {
            thread::sleep(Duration::from_millis(5));
        }

        // 3. Output threads. Outputs are opened at the session rate; endpoints
        // whose own mix rate matches then need no rate conversion at all.
        let mut outputs_shared: Vec<Arc<OutputShared>> = Vec::new();
        for (((index, role), (id, name, bus, profile)), ring) in
            roles.iter().copied().zip(endpoints).zip(rings.iter())
        {
            let meta = meta_for(role, &id, &name, &bus, profile.as_deref(), session_rate);
            outputs_shared.push(Self::output_shared(
                &inner,
                index,
                meta,
                Some(Arc::clone(ring)),
            ));
        }

        let mut joins: Vec<JoinHandle<()>> = Vec::new();
        let mut receivers: Vec<(&'static str, Receiver<Result<(), String>>)> = Vec::new();
        for (((_, role), shared), ring) in roles
            .iter()
            .copied()
            .zip(outputs_shared.iter().cloned())
            .zip(rings)
        {
            let (tx, rx) = mpsc::channel();
            let join = spawn_output(
                self.app.clone(),
                shared,
                OutputSource::Ring(ring),
                Arc::clone(&stop),
                tx,
            );
            joins.push(join);
            receivers.push((role, rx));
        }

        if let Err(error) = wait_all_initialized(receivers) {
            stop_threads(&stop, joins, Some(capture_join));
            leak_guard.restore();
            inner.last_error = Some(error.clone());
            return Err(AppError::AudioEngine(error));
        }

        let source = SourceSummary {
            kind: capture_meta.request.kind(),
            label: capture_meta.description.clone(),
            pid: capture_meta.pid,
        };
        let core = Arc::new(SessionCore {
            id: self.next_session_id.fetch_add(1, Relaxed) + 1,
            kind: "sharing",
            source,
            started_at: now_iso8601(),
            selection: selection.clone(),
            selection_warnings,
            mute_leaking_outputs: inner.mute_leaking_outputs,
            leak_guard: Arc::clone(&leak_guard),
            master_volume: inner.master_volume,
            stop,
            outputs: outputs_shared,
            capture: Some(Arc::clone(&capture_shared)),
            guard_pid,
            guard_violation: OnceLock::new(),
        });
        let coordinator = spawn_coordinator(self.app.clone(), Arc::clone(&core));
        let slots = roles
            .iter()
            .map(|(index, _)| *index)
            .zip(joins)
            .zip(core.outputs.iter().cloned())
            .map(|((index, join), shared)| OutputSlot {
                index,
                shared,
                join: Some(join),
            })
            .collect();
        inner.last_error = None;
        inner.session = Some(Session {
            core,
            outputs: slots,
            capture: Some(CaptureSlot {
                join: Some(capture_join),
            }),
            coordinator: Some(coordinator),
        });
        tracing::info!(
            session = inner.session.as_ref().map(|s| s.core.id).unwrap_or(0),
            source = %capture_meta.description,
            "sharing session started"
        );
        Ok(inner
            .session
            .as_ref()
            .map(|session| session.core.status())
            .unwrap_or_else(|| idle_status(&inner, Some(snapshot), selection)))
    }

    /// Stop the running session (or clean up a finished one) and return the
    /// idle status.
    pub fn stop_kind(
        &self,
        kind: &str,
        snapshot: Option<&DeviceSnapshot>,
        selection: &OutputSelection,
    ) -> AudioStatus {
        let mut inner = self.lock();
        let matches = inner
            .session
            .as_ref()
            .map(|session| session.core.kind == kind)
            .unwrap_or(true);
        if !matches {
            return inner
                .session
                .as_ref()
                .map(|session| session.core.status())
                .unwrap_or_else(|| idle_status(&inner, snapshot, selection));
        }
        stop_locked(&self.app, &mut inner, snapshot, selection)
    }

    /// Stop any session without emitting events (application shutdown).
    pub fn shutdown(&self) {
        let mut inner = self.lock();
        if let Some(session) = inner.session.take() {
            let final_status = stop_and_join(session);
            inner.last_session = Some(final_status);
            tracing::info!("audio engine stopped for shutdown");
        }
    }

    /// Reject a new start while a session is still active; clean up any
    /// finished session.
    fn ensure_idle_locked(&self, inner: &mut EngineInner) -> Result<(), AppError> {
        if let Some(session) = &inner.session {
            if session.core.running() {
                return Err(AppError::AlreadyRunning(
                    "stop the current audio session before starting another".to_string(),
                ));
            }
        }
        if let Some(session) = inner.session.take() {
            let final_status = stop_and_join(session);
            inner.last_error = final_status.last_error.clone();
            inner.last_session = Some(final_status);
        }
        Ok(())
    }

    // ------------------------------------------------------------------
    // Per-output controls
    // ------------------------------------------------------------------

    pub fn set_output_volume(&self, role: &str, volume: f64) -> Result<(), AppError> {
        let index = role_index(role)?;
        if !volume.is_finite() || !(0.0..=1.0).contains(&volume) {
            return Err(AppError::InvalidAudioRequest(format!(
                "volume must be a number between 0.0 and 1.0 (got {volume})"
            )));
        }
        let volume = volume as f32;
        let mut inner = self.lock();
        inner.settings[index].volume = volume;
        self.apply_control(&inner, index, |control| control.set_volume(volume));
        self.persist_settings(&inner);
        Ok(())
    }

    pub fn set_output_mute(&self, role: &str, muted: bool) -> Result<(), AppError> {
        let index = role_index(role)?;
        let mut inner = self.lock();
        inner.settings[index].muted = muted;
        self.apply_control(&inner, index, |control| control.set_mute(muted));
        self.persist_settings(&inner);
        Ok(())
    }

    pub fn set_output_delay(&self, role: &str, delay_ms: i64) -> Result<(), AppError> {
        let index = role_index(role)?;
        if !(0..=super::gain::MAX_DELAY_MS as i64).contains(&delay_ms) {
            return Err(AppError::InvalidAudioRequest(format!(
                "delay must be between 0 and {} ms (got {delay_ms})",
                super::gain::MAX_DELAY_MS
            )));
        }
        let delay_ms = delay_ms as u32;
        let mut inner = self.lock();
        inner.settings[index].delay_ms = delay_ms;
        self.apply_control(&inner, index, |control| control.set_delay_ms(delay_ms));
        self.persist_settings(&inner);
        Ok(())
    }

    /// Enable or disable muting non-selected outputs that leak the shared
    /// source. Persisted; applies to the next sharing session.
    pub fn set_mute_leaking_outputs(&self, enabled: bool) -> Result<(), AppError> {
        let mut inner = self.lock();
        inner.mute_leaking_outputs = enabled;
        self.persist_settings(&inner);
        Ok(())
    }

    /// Set the master volume applied to the selected outputs.
    pub fn set_master_volume(&self, volume: f64) -> Result<(), AppError> {
        if !volume.is_finite() || !(0.0..=1.0).contains(&volume) {
            return Err(AppError::InvalidAudioRequest(format!(
                "master volume must be a number between 0.0 and 1.0 (got {volume})"
            )));
        }
        let volume = volume as f32;
        let mut inner = self.lock();
        inner.master_volume = volume;
        for index in 0..2 {
            self.apply_control(&inner, index, |control| control.set_master_volume(volume));
        }
        self.persist_settings(&inner);
        Ok(())
    }

    fn apply_control(
        &self,
        inner: &EngineInner,
        index: usize,
        apply: impl FnOnce(&super::gain::OutputControl),
    ) {
        if let Some(session) = &inner.session {
            if let Some(slot) = session.outputs.iter().find(|slot| slot.index == index) {
                apply(slot.shared.control());
            }
        }
    }
}

/// Stop the running session (if any), remember its final status and emit the
/// idle status so every screen leaves the running state.
fn stop_locked(
    app: &AppHandle,
    inner: &mut EngineInner,
    snapshot: Option<&DeviceSnapshot>,
    selection: &OutputSelection,
) -> AudioStatus {
    let stopped = inner.session.take();
    let was_stopped = stopped.is_some();
    if let Some(session) = stopped {
        let status = stop_and_join(session);
        inner.last_error = status.last_error.clone();
        inner.last_session = Some(status);
    }
    let idle = idle_status(inner, snapshot, selection);
    if was_stopped {
        let event = BackendEvent::AudioStats {
            status: idle.clone(),
        };
        if let Err(error) = app.emit(BACKEND_EVENT_NAME, &event) {
            tracing::warn!(%error, "failed to emit audio-stats event");
        }
    }
    idle
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn role_index(role: &str) -> Result<usize, AppError> {
    match role {
        "a" => Ok(0),
        "b" => Ok(1),
        other => Err(AppError::InvalidAudioRequest(format!(
            "output must be 'a' or 'b' (got '{other}')"
        ))),
    }
}

fn meta_for(
    role: &'static str,
    endpoint_id: &str,
    endpoint_name: &str,
    bus_label: &str,
    profile_label: Option<&str>,
    session_rate: u32,
) -> OutputMeta {
    OutputMeta {
        role,
        endpoint_id: endpoint_id.to_string(),
        endpoint_name: endpoint_name.to_string(),
        bus_label: bus_label.to_string(),
        profile_label: profile_label.map(str::to_string),
        session_rate,
    }
}

fn selection_error(error: SelectionError) -> AppError {
    match error {
        SelectionError::NotFound { id } => AppError::DeviceNotFound(id),
        SelectionError::NotActive { id, state } => AppError::DeviceNotActive { id, state },
        SelectionError::SameEndpoint => AppError::SameEndpointSelected,
        SelectionError::SameContainer { name } => AppError::SameDeviceProfiles(name),
        SelectionError::HandsFree { id, name } => AppError::HandsFreeNotSupported { id, name },
    }
}

/// One selected output is enough for a session (for example earbuds-only
/// listening). Two selected outputs fan the same audio to both listeners.
fn prepare_selection(
    snapshot: &DeviceSnapshot,
    selection: &OutputSelection,
) -> Result<Vec<String>, AppError> {
    if !selection.has_any() {
        return Err(AppError::InvalidAudioRequest(
            "select at least one output device on the Audio Devices screen before starting"
                .to_string(),
        ));
    }
    validate_selection(snapshot, selection).map_err(selection_error)
}

/// `(slot index, role)` for every selected output, in A-then-B order.
fn selected_roles(selection: &OutputSelection) -> Vec<(usize, &'static str)> {
    let mut roles = Vec::with_capacity(2);
    if selection.a.is_some() {
        roles.push((0, "a"));
    }
    if selection.b.is_some() {
        roles.push((1, "b"));
    }
    roles
}

fn selected_endpoint<'a>(
    snapshot: &'a DeviceSnapshot,
    selection: &OutputSelection,
    role: &str,
) -> Result<&'a super::devices::AudioDevice, AppError> {
    let (slot, label) = match role {
        "a" => (selection.a.as_deref(), "A"),
        "b" => (selection.b.as_deref(), "B"),
        other => {
            return Err(AppError::InvalidAudioRequest(format!(
                "output must be 'a' or 'b' (got '{other}')"
            )));
        }
    };
    let id = slot.ok_or_else(|| {
        AppError::InvalidAudioRequest(format!(
            "output {label} is not selected; choose an output on the Audio Devices screen"
        ))
    })?;
    snapshot
        .endpoint(id)
        .ok_or_else(|| AppError::DeviceNotFound(id.to_string()))
}

fn idle_status(
    inner: &EngineInner,
    snapshot: Option<&DeviceSnapshot>,
    selection: &OutputSelection,
) -> AudioStatus {
    let selection_warnings = snapshot
        .and_then(|snapshot| validate_selection(snapshot, selection).ok())
        .unwrap_or_default();
    let mut outputs = Vec::with_capacity(2);
    for (index, role) in ["a", "b"].into_iter().enumerate() {
        let id = match role {
            "a" => selection.a.as_deref(),
            _ => selection.b.as_deref(),
        };
        // Unselected slots are not reported as outputs; the UI shows its own
        // "not selected" placeholder so a single-output session only lists one.
        let Some(id) = id else {
            continue;
        };
        let meta = match snapshot {
            Some(snapshot) => match snapshot.endpoint(id) {
                Some(endpoint) => meta_for(
                    role,
                    &endpoint.id,
                    &endpoint.name,
                    &endpoint.bus_label,
                    endpoint.profile_label.as_deref(),
                    SAMPLE_RATE,
                ),
                None => meta_for(role, id, "Unavailable endpoint", "", None, SAMPLE_RATE),
            },
            None => meta_for(role, id, "Selected endpoint", "", None, SAMPLE_RATE),
        };
        let shared = AudioEngine::output_shared(inner, index, meta, None);
        outputs.push(shared.status());
    }
    AudioStatus {
        running: false,
        session_id: None,
        kind: None,
        source: None,
        started_at: None,
        elapsed_seconds: 0.0,
        selection: selection.clone(),
        selection_warnings,
        mute_leaking_outputs: inner.mute_leaking_outputs,
        leak_muted_endpoints: Vec::new(),
        master_volume: inner.master_volume,
        outputs,
        capture: None,
        canonical_format: CANONICAL_FORMAT_DESC,
        sample_rate: SAMPLE_RATE,
        evidence: "UNVERIFIED",
        evidence_note: AUDIBLE_EVIDENCE_NOTE,
        last_error: inner.last_error.clone(),
    }
}

fn wait_initialized(
    role: &'static str,
    rx: &Receiver<Result<(), String>>,
    timeout: Duration,
) -> Result<(), String> {
    match rx.recv_timeout(timeout) {
        Ok(Ok(())) => Ok(()),
        Ok(Err(error)) => Err(format!("output {role} failed to start: {error}")),
        Err(_) => Err(format!(
            "output {role} did not finish initializing within {} s",
            timeout.as_secs()
        )),
    }
}

fn wait_all_initialized(
    receivers: Vec<(&'static str, Receiver<Result<(), String>>)>,
) -> Result<(), String> {
    let deadline = Instant::now() + INIT_TIMEOUT;
    for (role, rx) in receivers {
        let remaining = deadline.saturating_duration_since(Instant::now());
        wait_initialized(role, &rx, remaining)?;
    }
    Ok(())
}

/// Ask every thread to stop and join. `capture_join` is optional because tone
/// sessions have no capture thread.
fn stop_threads(
    stop: &AtomicBool,
    joins: Vec<JoinHandle<()>>,
    capture_join: Option<JoinHandle<()>>,
) {
    stop.store(true, Relaxed);
    for join in joins {
        let _ = join.join();
    }
    if let Some(join) = capture_join {
        let _ = join.join();
    }
}

/// Stop and join a session; returns the final status snapshot.
fn stop_and_join(mut session: Session) -> AudioStatus {
    session.core.stop.store(true, Relaxed);
    if let Some(coordinator) = &session.coordinator {
        coordinator.thread().unpark();
    }
    // Restoring muted outputs must not wait on a coordinator that is stuck.
    session.core.leak_guard.restore();
    if let Some(coordinator) = session.coordinator.take() {
        let _ = coordinator.join();
    }
    for slot in &mut session.outputs {
        if let Some(join) = slot.join.take() {
            let _ = join.join();
        }
    }
    if let Some(capture) = &mut session.capture {
        if let Some(join) = capture.join.take() {
            let _ = join.join();
        }
    }
    session.core.status()
}

/// Publish stats on the typed event channel and, for process sources, re-check
/// the feedback guard once a second.
fn spawn_coordinator(app: AppHandle, core: Arc<SessionCore>) -> JoinHandle<()> {
    thread::Builder::new()
        .name("duosound-audio-stats".into())
        .spawn(move || {
            let mut last_guard_check = Instant::now();
            loop {
                for output in &core.outputs {
                    output.collect_meter_peak();
                }
                let status = core.status();
                let event = BackendEvent::AudioStats { status };
                if let Err(error) = app.emit(BACKEND_EVENT_NAME, &event) {
                    tracing::warn!(%error, "failed to emit audio-stats event");
                }
                if core.stop.load(Relaxed) || core.all_finished() {
                    break;
                }
                // Both outputs are gone: stop capture as well so the session
                // does not linger with nothing rendering.
                if core.outputs.iter().all(|output| output.is_finished()) {
                    core.stop.store(true, Relaxed);
                    break;
                }
                // The capture source ended (the application closed, the
                // endpoint vanished or the runtime guard intervened): stop the
                // outputs instead of letting them play silence forever. The
                // capture thread / guard has already emitted `source-ended`.
                if let Some(capture) = &core.capture {
                    if capture.is_finished() {
                        core.stop.store(true, Relaxed);
                        break;
                    }
                }
                if let Some(pid) = core.guard_pid {
                    if last_guard_check.elapsed() >= GUARD_INTERVAL {
                        last_guard_check = Instant::now();
                        match runtime_guard_violation(pid, &core.selection) {
                            Ok(None) => {}
                            Ok(Some(reason)) => {
                                let reason = format!("feedback guard: {reason}");
                                let _ = core.guard_violation.set(reason.clone());
                                core.stop.store(true, Relaxed);
                                let event = BackendEvent::SourceEnded {
                                    source: core.source.label.clone(),
                                    reason,
                                    ended_at: now_iso8601(),
                                };
                                if let Err(error) = app.emit(BACKEND_EVENT_NAME, &event) {
                                    tracing::warn!(%error, "failed to emit source-ended event");
                                }
                                break;
                            }
                            Err(error) => {
                                tracing::warn!(%error, "runtime feedback guard check failed");
                            }
                        }
                    }
                }
                thread::park_timeout(STATS_INTERVAL);
            }
            // Restore any non-selected outputs muted for leak suppression as
            // soon as the session loop ends, even before threads are joined.
            core.leak_guard.restore();
        })
        .expect("failed to spawn audio stats coordinator")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::devices::{build_device, Defaults};
    use crate::audio::format::{frames_to_ms, ms_to_frames};

    fn snapshot() -> DeviceSnapshot {
        let defaults = Defaults::default();
        let a = build_device(
            "id-a".into(),
            "Speakers".into(),
            "Adapter A".into(),
            "Speakers".into(),
            1,
            "HDAUDIO".into(),
            1,
            Some("c-a".into()),
            None,
            &defaults,
        );
        let b = build_device(
            "id-b".into(),
            "Headphones".into(),
            "Adapter B".into(),
            "Headphones".into(),
            1,
            "BTHENUM".into(),
            3,
            Some("c-b".into()),
            None,
            &defaults,
        );
        DeviceSnapshot::finalize(vec![a, b], defaults)
    }

    fn selection() -> OutputSelection {
        OutputSelection {
            a: Some("id-a".into()),
            b: Some("id-b".into()),
        }
    }

    #[test]
    fn role_parsing_is_strict() {
        assert_eq!(role_index("a").expect("a"), 0);
        assert_eq!(role_index("b").expect("b"), 1);
        let error = role_index("c").expect_err("rejected");
        assert_eq!(error.code(), "invalid_audio_request");
    }

    #[test]
    fn empty_or_invalid_selection_is_rejected_and_single_is_accepted() {
        let snapshot = snapshot();
        let error =
            prepare_selection(&snapshot, &OutputSelection::default()).expect_err("empty selection");
        assert_eq!(error.code(), "invalid_audio_request");

        // A single active output is a complete session target (earbuds only).
        assert!(prepare_selection(
            &snapshot,
            &OutputSelection {
                a: Some("id-a".into()),
                b: None,
            }
        )
        .is_ok());
        assert!(prepare_selection(
            &snapshot,
            &OutputSelection {
                a: None,
                b: Some("id-b".into()),
            }
        )
        .is_ok());

        let missing = prepare_selection(
            &snapshot,
            &OutputSelection {
                a: Some("id-a".into()),
                b: Some("missing".into()),
            },
        )
        .expect_err("missing endpoint");
        assert_eq!(missing.code(), "device_not_found");

        let same = prepare_selection(
            &snapshot,
            &OutputSelection {
                a: Some("id-a".into()),
                b: Some("id-a".into()),
            },
        )
        .expect_err("same endpoint");
        assert_eq!(same.code(), "same_endpoint_selected");
    }

    #[test]
    fn selected_roles_follow_the_selection() {
        assert!(selected_roles(&OutputSelection::default()).is_empty());
        assert_eq!(
            selected_roles(&OutputSelection {
                a: Some("id-a".into()),
                b: None,
            }),
            vec![(0, "a")]
        );
        assert_eq!(
            selected_roles(&OutputSelection {
                a: None,
                b: Some("id-b".into()),
            }),
            vec![(1, "b")]
        );
        assert_eq!(selected_roles(&selection()), vec![(0, "a"), (1, "b")]);
    }

    #[test]
    fn idle_status_shows_both_slots_and_settings() {
        let snapshot = snapshot();
        let inner = EngineInner {
            session: None,
            last_session: None,
            last_error: None,
            master_volume: 1.0,
            mute_leaking_outputs: true,
            settings: [
                OutputSettings {
                    volume: 0.4,
                    muted: false,
                    delay_ms: 10,
                },
                OutputSettings {
                    volume: 0.8,
                    muted: true,
                    delay_ms: 20,
                },
            ],
        };
        let status = idle_status(&inner, Some(&snapshot), &selection());
        assert!(!status.running);
        assert_eq!(status.outputs.len(), 2);
        assert_eq!(status.outputs[0].role, "a");
        assert_eq!(status.outputs[0].endpoint_name, "Speakers");
        assert_eq!(status.outputs[0].volume, 0.4);
        assert_eq!(status.outputs[0].delay_ms, 10);
        assert!(status.outputs[1].muted);
        assert_eq!(status.outputs[1].endpoint_name, "Headphones");
        assert_eq!(status.evidence, "UNVERIFIED");
        // Bluetooth + non-Bluetooth pair warns about dual playback.
        assert_eq!(status.selection_warnings.len(), 1);
        assert!(status.selection_warnings[0].contains("Bluetooth"));
    }

    #[test]
    fn idle_status_handles_missing_snapshot_and_empty_selection() {
        let inner = EngineInner {
            session: None,
            last_session: None,
            last_error: Some("previous failure".into()),
            master_volume: 0.5,
            mute_leaking_outputs: true,
            settings: [OutputSettings::default(); 2],
        };
        let status = idle_status(&inner, None, &OutputSelection::default());
        assert_eq!(status.master_volume, 0.5);
        assert!(status.outputs.is_empty());
        assert_eq!(status.last_error.as_deref(), Some("previous failure"));
        assert!(!status.selection.has_any());
    }

    #[test]
    fn idle_status_with_a_single_selected_output_lists_only_that_output() {
        let snapshot = snapshot();
        let inner = EngineInner {
            session: None,
            last_session: None,
            last_error: None,
            master_volume: 1.0,
            mute_leaking_outputs: true,
            settings: [OutputSettings::default(); 2],
        };
        let status = idle_status(
            &inner,
            Some(&snapshot),
            &OutputSelection {
                a: None,
                b: Some("id-b".into()),
            },
        );
        assert_eq!(status.outputs.len(), 1);
        // Slot index 1 keeps the stored B controls (role "b").
        assert_eq!(status.outputs[0].role, "b");
        assert_eq!(status.outputs[0].endpoint_name, "Headphones");
        assert!(status.selection.has_any());

        // The same endpoint stored in slot A is listed as role "a".
        let status_a = idle_status(
            &inner,
            Some(&snapshot),
            &OutputSelection {
                a: Some("id-b".into()),
                b: None,
            },
        );
        assert_eq!(status_a.outputs.len(), 1);
        assert_eq!(status_a.outputs[0].role, "a");
    }

    #[test]
    fn ring_capacity_and_drift_target_are_sane() {
        let ring = SpscRing::new(RING_CAPACITY_FRAMES);
        assert!(ring.capacity_frames() >= RING_CAPACITY_FRAMES);
        assert_eq!(ring.capacity_frames().count_ones(), 1);
        let target_ms = frames_to_ms(ms_to_frames(DRIFT_TARGET_MS));
        assert!((target_ms - DRIFT_TARGET_MS).abs() < 0.05);
    }
}
