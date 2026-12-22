use std::sync::Arc;

use serde::Serialize;
use tauri::{AppHandle, Emitter, State};

use crate::audio::capture::CaptureRequest;
use crate::audio::devices::{validate_selection, DeviceSnapshot, OutputSelection, SelectionError};
use crate::audio::engine::{AudioDiagnostics, AudioStatus};
use crate::audio::sources::{collect_audio_sources, AudioSourcesView};
use crate::error::AppError;
use crate::events::{BackendEvent, BACKEND_EVENT_NAME};
use crate::gate::{gate_summary, GateSummary};
use crate::logging::{now_iso8601, LogLevel};
use crate::settings::{self, AppSettingsView};
use crate::state::AppState;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogInfo {
    pub level: LogLevel,
    pub available_levels: Vec<&'static str>,
    pub log_dir: String,
    pub file_pattern: String,
    pub non_blocking: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppStatus {
    pub app_name: String,
    pub app_version: String,
    pub tauri_version: String,
    pub os: String,
    pub arch: String,
    pub milestone: &'static str,
    pub milestone_status: &'static str,
    pub gate_outcome: &'static str,
    pub gate_evidence: &'static str,
    pub audio_engine_status: &'static str,
    pub started_at: String,
    pub uptime_seconds: u64,
    pub events_emitted: u64,
    pub log: LogInfo,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EvidenceDefinition {
    pub label: &'static str,
    pub meaning: &'static str,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DocLink {
    pub label: &'static str,
    pub path: &'static str,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AboutInfo {
    pub app_name: String,
    pub app_version: String,
    pub tauri_version: String,
    pub description: &'static str,
    pub os: String,
    pub arch: String,
    pub log_dir: String,
    pub log_file_pattern: String,
    pub evidence_labels: Vec<EvidenceDefinition>,
    pub docs: Vec<DocLink>,
}

/// The live endpoint list plus the user's current output selection.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioDevicesView {
    pub snapshot: DeviceSnapshot,
    pub selection: OutputSelection,
    pub selection_warnings: Vec<String>,
}

/// Result of validating and storing a new output selection.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectionResult {
    pub selection: OutputSelection,
    pub warnings: Vec<String>,
}

fn log_info(state: &AppState) -> LogInfo {
    LogInfo {
        level: state.log().level(),
        available_levels: LogLevel::ALL.iter().map(|l| l.as_str()).collect(),
        log_dir: state.log().log_dir().display().to_string(),
        file_pattern: state.log().file_pattern().to_string(),
        non_blocking: true,
    }
}

fn os_description() -> String {
    format!("{} ({})", os_name(), std::env::consts::ARCH)
}

fn os_name() -> &'static str {
    match std::env::consts::OS {
        "windows" => "Windows",
        "macos" => "macOS",
        "linux" => "Linux",
        other => other,
    }
}

fn current_snapshot(state: &AppState) -> Result<std::sync::Arc<DeviceSnapshot>, AppError> {
    state.device_manager().snapshot().ok_or_else(|| {
        AppError::AudioUnavailable(
            state
                .device_manager()
                .last_error()
                .unwrap_or_else(|| "device enumeration has not completed yet".to_string()),
        )
    })
}

fn devices_view(state: &AppState) -> Result<AudioDevicesView, AppError> {
    let snapshot = current_snapshot(state)?;
    let selection = state.selection();
    let selection_warnings = validate_selection(&snapshot, &selection).unwrap_or_default();
    Ok(AudioDevicesView {
        snapshot: (*snapshot).clone(),
        selection,
        selection_warnings,
    })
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

/// Returns the current backend status: versions, milestone, gate summary label, uptime and log info.
#[tauri::command]
pub fn get_app_status(app: AppHandle, state: State<'_, AppState>) -> AppStatus {
    let package = app.package_info();
    AppStatus {
        app_name: package.name.clone(),
        app_version: package.version.to_string(),
        tauri_version: tauri::VERSION.to_string(),
        os: os_description(),
        arch: std::env::consts::ARCH.to_string(),
        milestone: "Milestones 2–8 — Devices, dual-output engine, sharing, tray, UI and tests",
        milestone_status: "Live endpoint enumeration, dual-output shared-mode WASAPI engine, loopback sharing, per-output controls, tray, persisted settings and live statistics are implemented; audible playback is UNVERIFIED until confirmed by ear.",
        gate_outcome: gate_summary().outcome,
        gate_evidence: gate_summary().evidence,
        audio_engine_status: "Implemented — audible playback and ear-to-ear sync are UNVERIFIED until confirmed by ear; live WASAPI counters are exposed in Diagnostics.",
        started_at: state.started_at().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        uptime_seconds: state.uptime_seconds(),
        events_emitted: state.events_emitted(),
        log: log_info(&state),
    }
}

/// Returns the recorded Milestone 0 hardware gate outcome and its conditions.
#[tauri::command]
pub fn get_gate_summary() -> GateSummary {
    gate_summary()
}

/// Returns static information for the About screen.
#[tauri::command]
pub fn get_about_info(app: AppHandle, state: State<'_, AppState>) -> AboutInfo {
    let package = app.package_info();
    AboutInfo {
        app_name: package.name.clone(),
        app_version: package.version.to_string(),
        tauri_version: tauri::VERSION.to_string(),
        description: "Share audio from one Windows PC to two listeners on independent outputs, with per-listener control and honest hardware evidence.",
        os: os_description(),
        arch: std::env::consts::ARCH.to_string(),
        log_dir: state.log().log_dir().display().to_string(),
        log_file_pattern: state.log().file_pattern().to_string(),
        evidence_labels: vec![
            EvidenceDefinition {
                label: "VERIFIED-HW",
                meaning: "Observed on this physical machine during a recorded hardware run.",
            },
            EvidenceDefinition {
                label: "AUTOMATED",
                meaning: "Passed by automated tests that need no audio hardware.",
            },
            EvidenceDefinition {
                label: "SIMULATED",
                meaning: "Passed against fake or loopback test doubles, not real devices.",
            },
            EvidenceDefinition {
                label: "UNVERIFIED",
                meaning: "Not tested yet, or only compiled — never treated as evidence that audio works.",
            },
        ],
        docs: vec![
            DocLink {
                label: "Hardware compatibility report",
                path: "docs/HARDWARE_COMPATIBILITY.md",
            },
            DocLink {
                label: "Decision log",
                path: "docs/DECISION_LOG.md",
            },
            DocLink {
                label: "Development roadmap",
                path: "docs/DEVELOPMENT_ROADMAP.md",
            },
            DocLink {
                label: "Testing and manual scenarios",
                path: "docs/TESTING.md",
            },
            DocLink {
                label: "README",
                path: "README.md",
            },
        ],
    }
}

/// Returns the live render-endpoint snapshot and the current output selection.
#[tauri::command]
pub fn get_audio_devices(state: State<'_, AppState>) -> Result<AudioDevicesView, AppError> {
    devices_view(&state)
}

/// Re-enumerates every render endpoint (manual refresh) and returns the result.
#[tauri::command]
pub async fn refresh_audio_devices(
    state: State<'_, AppState>,
) -> Result<AudioDevicesView, AppError> {
    let manager = std::sync::Arc::clone(state.device_manager());
    tauri::async_runtime::spawn_blocking(move || manager.refresh())
        .await
        .map_err(|error| AppError::AudioUnavailable(format!("refresh task failed: {error}")))?
        .map_err(AppError::AudioUnavailable)?;
    devices_view(&state)
}

/// Validates and stores the output endpoints: one endpoint (for example
/// earbuds only) or two distinct devices (two listeners). Every selected
/// endpoint must exist and be active; a second one must be a different physical
/// device. Bluetooth Hands-Free (HFP) profiles are rejected; only Stereo
/// (A2DP) is accepted for Bluetooth.
#[tauri::command]
pub fn set_output_selection(
    app: AppHandle,
    state: State<'_, AppState>,
    output_a: Option<String>,
    output_b: Option<String>,
) -> Result<SelectionResult, AppError> {
    let snapshot = current_snapshot(&state)?;
    let selection = OutputSelection {
        a: output_a,
        b: output_b,
    };
    let warnings = validate_selection(&snapshot, &selection).map_err(selection_error)?;
    state.set_selection(selection.clone());
    if let Err(error) = state.update_settings(|stored| {
        stored.output_a = selection.a.clone();
        stored.output_b = selection.b.clone();
    }) {
        tracing::warn!(%error, "output selection applied but could not be persisted");
    }

    tracing::info!(
        output_a = ?selection.a,
        output_b = ?selection.b,
        warning_count = warnings.len(),
        "output selection updated"
    );

    let event = BackendEvent::OutputSelectionChanged {
        selection: selection.clone(),
        warnings: warnings.clone(),
        changed_at: now_iso8601(),
    };
    state.record_event();
    app.emit(BACKEND_EVENT_NAME, &event)
        .map_err(|error| AppError::EventEmit(error.to_string()))?;

    Ok(SelectionResult {
        selection,
        warnings,
    })
}

/// Runs a blocking audio task off the main thread and keeps the structured
/// error shape if the task itself panics/cancels.
async fn run_blocking<T: Send + 'static>(
    task: impl FnOnce() -> Result<T, AppError> + Send + 'static,
) -> Result<T, AppError> {
    tauri::async_runtime::spawn_blocking(task)
        .await
        .map_err(|error| AppError::AudioEngine(format!("audio task failed: {error}")))?
}

fn snapshot_required(
    manager: &crate::audio::device_manager::DeviceManager,
) -> Result<Arc<DeviceSnapshot>, AppError> {
    manager.snapshot().ok_or_else(|| {
        AppError::AudioUnavailable(
            manager
                .last_error()
                .unwrap_or_else(|| "device enumeration has not completed yet".to_string()),
        )
    })
}

/// Returns the live audio session status (or the idle view with the selected
/// outputs and stored controls) and the last error, if any.
#[tauri::command]
pub async fn get_audio_status(state: State<'_, AppState>) -> Result<AudioStatus, AppError> {
    let manager = Arc::clone(state.device_manager());
    let engine = Arc::clone(state.audio());
    let selection = state.selection();
    run_blocking(move || {
        let snapshot = manager.snapshot();
        Ok(engine.status(snapshot.as_deref(), &selection))
    })
    .await
}

/// Lists shareable sources: system loopback plus every process that currently
/// owns an audio session on an active render endpoint. Each entry carries the
/// feedback-guard verdict (`blockedReason`) computed against the outputs.
#[tauri::command]
pub async fn get_available_audio_sources(
    state: State<'_, AppState>,
) -> Result<AudioSourcesView, AppError> {
    let manager = Arc::clone(state.device_manager());
    let selection = state.selection();
    run_blocking(move || {
        let snapshot = snapshot_required(&manager)?;
        Ok(collect_audio_sources(&snapshot, &selection))
    })
    .await
}

/// Starts a generated test tone (or the 1 kHz click track) on all selected
/// outputs, or on one chosen output if selected. `hz` defaults to 440 Hz and
/// is validated in Rust.
#[tauri::command]
pub async fn start_test_tone(
    state: State<'_, AppState>,
    hz: Option<f64>,
    click: Option<bool>,
    target: Option<String>,
) -> Result<AudioStatus, AppError> {
    let hz = hz.unwrap_or(440.0);
    let click = click.unwrap_or(false);
    let manager = Arc::clone(state.device_manager());
    let engine = Arc::clone(state.audio());
    let selection = state.selection();
    run_blocking(move || {
        let snapshot = snapshot_required(&manager)?;
        engine.start_test_tone(&snapshot, &selection, target.as_deref(), hz, click)
    })
    .await
}

/// Stops the test tone session. If a sharing session is running it is left
/// untouched and its status is returned.
#[tauri::command]
pub async fn stop_test_tone(state: State<'_, AppState>) -> Result<AudioStatus, AppError> {
    let manager = Arc::clone(state.device_manager());
    let engine = Arc::clone(state.audio());
    let selection = state.selection();
    run_blocking(move || {
        let snapshot = manager.snapshot();
        Ok(engine.stop_kind("test_tone", snapshot.as_deref(), &selection))
    })
    .await
}

/// Starts loopback sharing of one process tree or the system default output to
/// the selected outputs (one or two). The feedback guard is enforced in Rust
/// before any endpoint is opened, and Hands-Free (HFP) profiles are rejected.
#[tauri::command]
pub async fn start_audio_sharing(
    state: State<'_, AppState>,
    request: CaptureRequest,
) -> Result<AudioStatus, AppError> {
    let manager = Arc::clone(state.device_manager());
    let engine = Arc::clone(state.audio());
    let selection = state.selection();
    let history = request.clone();
    let status = run_blocking(move || {
        let snapshot = snapshot_required(&manager)?;
        engine.start_sharing(&snapshot, &selection, request)
    })
    .await?;
    if let Err(error) = state.update_settings(|stored| {
        stored.last_source = Some(history);
    }) {
        tracing::warn!(%error, "sharing started but the source could not be remembered for the tray");
    }
    Ok(status)
}

/// Stops the sharing session. If a test tone is running it is left untouched.
#[tauri::command]
pub async fn stop_audio_sharing(state: State<'_, AppState>) -> Result<AudioStatus, AppError> {
    let manager = Arc::clone(state.device_manager());
    let engine = Arc::clone(state.audio());
    let selection = state.selection();
    run_blocking(move || {
        let snapshot = manager.snapshot();
        Ok(engine.stop_kind("sharing", snapshot.as_deref(), &selection))
    })
    .await
}

fn live_status(
    manager: &crate::audio::device_manager::DeviceManager,
    engine: &crate::audio::engine::AudioEngine,
    selection: &OutputSelection,
) -> AudioStatus {
    let snapshot = manager.snapshot();
    engine.status(snapshot.as_deref(), selection)
}

/// Sets one listener output's linear volume (`"a"` or `"b"`, 0.0–1.0).
#[tauri::command]
pub async fn set_output_volume(
    state: State<'_, AppState>,
    role: String,
    volume: f64,
) -> Result<AudioStatus, AppError> {
    let manager = Arc::clone(state.device_manager());
    let engine = Arc::clone(state.audio());
    let selection = state.selection();
    run_blocking(move || {
        engine.set_output_volume(&role, volume)?;
        Ok(live_status(&manager, &engine, &selection))
    })
    .await
}

/// Mutes or unmutes one listener output.
#[tauri::command]
pub async fn set_output_mute(
    state: State<'_, AppState>,
    role: String,
    muted: bool,
) -> Result<AudioStatus, AppError> {
    let manager = Arc::clone(state.device_manager());
    let engine = Arc::clone(state.audio());
    let selection = state.selection();
    run_blocking(move || {
        engine.set_output_mute(&role, muted)?;
        Ok(live_status(&manager, &engine, &selection))
    })
    .await
}

/// Sets one listener output's manual delay in milliseconds (0–500).
#[tauri::command]
pub async fn set_output_delay(
    state: State<'_, AppState>,
    role: String,
    delay_ms: i64,
) -> Result<AudioStatus, AppError> {
    let manager = Arc::clone(state.device_manager());
    let engine = Arc::clone(state.audio());
    let selection = state.selection();
    run_blocking(move || {
        engine.set_output_delay(&role, delay_ms)?;
        Ok(live_status(&manager, &engine, &selection))
    })
    .await
}

/// Sets the master volume (0.0-1.0) applied to the selected outputs.
#[tauri::command]
pub async fn set_master_volume(
    state: State<'_, AppState>,
    volume: f64,
) -> Result<AudioStatus, AppError> {
    let manager = Arc::clone(state.device_manager());
    let engine = Arc::clone(state.audio());
    let selection = state.selection();
    run_blocking(move || {
        engine.set_master_volume(volume)?;
        Ok(live_status(&manager, &engine, &selection))
    })
    .await
}

/// Live counters for both outputs, the capture source and the last finished
/// session. Software counters only; they are not a measurement of in-ear
/// latency.
#[tauri::command]
pub async fn get_audio_diagnostics(
    state: State<'_, AppState>,
) -> Result<AudioDiagnostics, AppError> {
    let manager = Arc::clone(state.device_manager());
    let engine = Arc::clone(state.audio());
    let selection = state.selection();
    run_blocking(move || {
        let snapshot = manager.snapshot();
        Ok(engine.diagnostics(snapshot.as_deref(), &selection))
    })
    .await
}

fn app_settings_view(state: &AppState) -> Result<AppSettingsView, AppError> {
    let stored = state.settings_snapshot();
    let start_with_windows = settings::start_with_windows()?;
    let startup_command = if start_with_windows {
        std::env::current_exe()
            .map(|exe| format!("\"{}\" {}", exe.display(), settings::MINIMIZED_FLAG))
            .unwrap_or_default()
    } else {
        String::new()
    };
    Ok(AppSettingsView {
        start_with_windows,
        start_minimized: stored.start_minimized,
        auto_reconnect: stored.auto_reconnect,
        mute_leaking_outputs: stored.mute_leaking_outputs,
        theme: settings::THEME,
        preferred_selection: OutputSelection {
            a: stored.output_a,
            b: stored.output_b,
        },
        last_source: stored.last_source,
        settings_path: state
            .settings_path()
            .map(|path| path.display().to_string())
            .unwrap_or_default(),
        startup_command,
    })
}

/// Current application preferences, including whether Windows is registered to
/// launch DuoSound at sign-in.
#[tauri::command]
pub fn get_app_settings(state: State<'_, AppState>) -> Result<AppSettingsView, AppError> {
    app_settings_view(&state)
}

/// Register or remove the per-user Windows start-up entry
/// (`HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run\\DuoSound`).
#[tauri::command]
pub fn set_start_with_windows(
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<AppSettingsView, AppError> {
    let exe = std::env::current_exe().map_err(|error| {
        AppError::Io(std::io::Error::other(format!(
            "current executable path unavailable: {error}"
        )))
    })?;
    let command = settings::set_start_with_windows(enabled, &exe)?;
    tracing::info!(
        enabled,
        has_command = !command.is_empty(),
        "Windows start-up registration updated"
    );
    app_settings_view(&state)
}

/// Persist whether DuoSound keeps its window hidden when launched with
/// `--minimized` (the flag the start-up entry passes).
#[tauri::command]
pub fn set_start_minimized(
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<AppSettingsView, AppError> {
    state.update_settings(|stored| stored.start_minimized = enabled)?;
    tracing::info!(enabled, "start-minimized preference updated");
    app_settings_view(&state)
}

/// Persist automatic device reconnection and reconcile the current selection
/// immediately (so enabling it can restore a preferred endpoint that is back).
#[tauri::command]
pub fn set_auto_reconnect(
    app: AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<AppSettingsView, AppError> {
    state.update_settings(|stored| stored.auto_reconnect = enabled)?;
    if let Some(snapshot) = state.device_manager().snapshot() {
        state.reconcile_selection(&app, snapshot.as_ref());
    }
    tracing::info!(enabled, "automatic device reconnection preference updated");
    app_settings_view(&state)
}

/// Persist whether DuoSound mutes non-selected outputs that would keep leaking
/// the shared source (for example the PC speakers while sharing to earbuds
/// only). The engine's audio settings keep the authoritative copy because the
/// running session reads it; this updates both and returns the live status.
#[tauri::command]
pub async fn set_mute_leaking_outputs(
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<AudioStatus, AppError> {
    state.update_settings(|stored| stored.mute_leaking_outputs = enabled)?;
    let engine = Arc::clone(state.audio());
    let manager = Arc::clone(state.device_manager());
    let selection = state.selection();
    run_blocking(move || {
        engine.set_mute_leaking_outputs(enabled)?;
        Ok(live_status(&manager, &engine, &selection))
    })
    .await
}

/// Validates and applies a new log verbosity, then notifies the frontend.
#[tauri::command]
pub fn set_log_level(
    app: AppHandle,
    state: State<'_, AppState>,
    level: String,
) -> Result<LogInfo, AppError> {
    let requested = LogLevel::parse(&level)?;
    let previous = state.log().set_level(requested)?;
    let changed_at = now_iso8601();

    tracing::info!(
        previous = previous.as_str(),
        current = requested.as_str(),
        "log level changed from Settings"
    );

    let event = BackendEvent::LogLevelChanged {
        previous,
        current: requested,
        changed_at,
    };
    state.record_event();
    app.emit(BACKEND_EVENT_NAME, &event)
        .map_err(|e| AppError::EventEmit(e.to_string()))?;

    Ok(log_info(&state))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn os_description_starts_with_os_name() {
        let desc = os_description();
        if cfg!(target_os = "windows") {
            assert!(desc.starts_with("Windows"));
            assert!(desc.contains(std::env::consts::ARCH));
        }
    }

    #[test]
    fn selection_errors_map_to_stable_codes() {
        assert_eq!(
            selection_error(SelectionError::NotFound { id: "x".into() }).code(),
            "device_not_found"
        );
        assert_eq!(
            selection_error(SelectionError::SameEndpoint).code(),
            "same_endpoint_selected"
        );
    }
}
