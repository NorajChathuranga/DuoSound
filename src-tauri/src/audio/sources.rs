//! Audio source discovery and feedback guard.
//!
//! Lists what can be shared — the system loopback source plus every process
//! that currently owns an audio session on a render endpoint — and implements
//! the hard feedback guard:
//!
//! - **System loopback** is refused when the default render endpoint is one of
//!   the two selected outputs, because capturing it would feed the output back
//!   into itself.
//! - **Process loopback** is refused when the target is DuoSound's own process
//!   tree, or when the target process tree currently renders audio to either
//!   output endpoint. The same check is repeated while sharing so that a target
//!   switched onto an output is stopped rather than looped.

use std::collections::BTreeMap;

use serde::Serialize;
use wasapi::{deinitialize, initialize_mta, DeviceEnumerator, Direction, SessionState};

use super::devices::{DeviceSnapshot, OutputSelection};
use super::process_info::{
    is_descendant_or_self, process_exists, process_name, resolve_top_level_pid, snapshot_processes,
    ProcessEntry,
};
use crate::error::AppError;
use crate::logging::now_iso8601;

/// One audio session observed on one render endpoint.
#[derive(Debug, Clone)]
pub struct SessionProbe {
    pub endpoint_id: String,
    pub endpoint_name: String,
    pub pid: u32,
    pub state: &'static str,
    pub display_name: String,
}

/// One shareable source offered to the user.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioSourceInfo {
    /// `"system"` or `"process:<pid>"`.
    pub id: String,
    /// `"system"` or `"process"`.
    pub kind: &'static str,
    pub pid: Option<u32>,
    pub process_name: String,
    pub display_name: String,
    pub endpoint_ids: Vec<String>,
    pub endpoint_names: Vec<String>,
    pub session_count: usize,
    pub active_sessions: usize,
    /// Process sources capture the target and its child processes.
    pub captures_process_tree: bool,
    /// Part of DuoSound's own process tree.
    pub is_self: bool,
    /// Non-empty when the feedback guard would refuse this source.
    pub blocked_reason: Option<String>,
    pub warnings: Vec<String>,
}

/// Result of `get_available_audio_sources`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioSourcesView {
    pub generated_at: String,
    pub selection: OutputSelection,
    pub default_render_endpoint_id: Option<String>,
    pub default_render_endpoint_name: Option<String>,
    pub sources: Vec<AudioSourceInfo>,
    pub error: Option<String>,
}

fn create_enumerator() -> Result<DeviceEnumerator, String> {
    DeviceEnumerator::new().map_err(|error| format!("DeviceEnumerator::new failed: {error}"))
}

/// Enumerate the sessions of every given render endpoint. Must be called on a
/// COM-initialized thread. Unreadable endpoints are skipped.
fn enumerate_sessions(
    enumerator: &DeviceEnumerator,
    endpoints: &[(String, String)],
) -> Vec<SessionProbe> {
    let mut probes = Vec::new();
    for (endpoint_id, endpoint_name) in endpoints {
        let Ok(device) = enumerator.get_device(endpoint_id) else {
            continue;
        };
        let Ok(manager) = device.get_iaudiosessionmanager() else {
            continue;
        };
        let Ok(sessions) = manager.get_audiosessionenumerator() else {
            continue;
        };
        let Ok(count) = sessions.get_count() else {
            continue;
        };
        for index in 0..count {
            let Ok(session) = sessions.get_session(index) else {
                continue;
            };
            let Ok(pid) = session.get_process_id() else {
                continue;
            };
            if pid == 0 {
                continue;
            }
            let state = match session.get_state() {
                Ok(SessionState::Active) => "active",
                Ok(SessionState::Inactive) => "inactive",
                Ok(SessionState::Expired) => "expired",
                Err(_) => "unknown",
            };
            let display_name = session.get_display_name().unwrap_or_default();
            probes.push(SessionProbe {
                endpoint_id: endpoint_id.clone(),
                endpoint_name: endpoint_name.clone(),
                pid,
                state,
                display_name,
            });
        }
    }
    probes
}

/// Probe audio sessions on the given render endpoints using this thread's COM
/// apartment (initializes and balances MTA around the call).
pub fn probe_render_sessions(endpoints: &[(String, String)]) -> Result<Vec<SessionProbe>, String> {
    let hr = initialize_mta();
    if hr.is_err() {
        return Err(format!("CoInitializeEx(MTA) failed: 0x{:08X}", hr.0));
    }
    let result = match create_enumerator() {
        Ok(enumerator) => Ok(enumerate_sessions(&enumerator, endpoints)),
        Err(error) => Err(error),
    };
    // SAFETY: balances initialize_mta() above on this thread.
    unsafe { deinitialize() };
    result
}

/// The current Windows default render endpoint `(id, friendly name)`.
pub fn current_default_render() -> Result<(String, String), String> {
    let hr = initialize_mta();
    if hr.is_err() {
        return Err(format!("CoInitializeEx(MTA) failed: 0x{:08X}", hr.0));
    }
    let result = (|| {
        let enumerator = create_enumerator()?;
        let device = enumerator
            .get_default_device(Direction::Render)
            .map_err(|error| format!("no default render endpoint: {error}"))?;
        let id = device
            .get_id()
            .map_err(|error| format!("default endpoint id unavailable: {error}"))?;
        let name = device
            .get_friendlyname()
            .unwrap_or_else(|_| "Default output".to_string());
        Ok((id, name))
    })();
    // SAFETY: balances initialize_mta() above on this thread.
    unsafe { deinitialize() };
    result
}

fn output_role(selection: &OutputSelection, endpoint_id: &str) -> Option<&'static str> {
    if selection.a.as_deref() == Some(endpoint_id) {
        Some("A")
    } else if selection.b.as_deref() == Some(endpoint_id) {
        Some("B")
    } else {
        None
    }
}

/// `(endpoint id, role label)` for every selected output.
fn selected_outputs(selection: &OutputSelection) -> Vec<(String, &'static str)> {
    let mut outputs = Vec::new();
    if let Some(id) = &selection.a {
        outputs.push((id.clone(), "A"));
    }
    if let Some(id) = &selection.b {
        outputs.push((id.clone(), "B"));
    }
    outputs
}

/// Find whether the process tree rooted at `pid` currently renders audio to
/// one of the selected output endpoints. Returns a human-readable reason.
pub fn find_process_on_outputs(
    entries: &[ProcessEntry],
    pid: u32,
    selection: &OutputSelection,
) -> Result<Option<String>, String> {
    let outputs = selected_outputs(selection);
    if outputs.is_empty() {
        return Ok(None);
    }
    let endpoints: Vec<(String, String)> = outputs
        .iter()
        .map(|(id, _)| (id.clone(), id.clone()))
        .collect();
    let probes = probe_render_sessions(&endpoints)?;
    for probe in probes {
        if probe.state != "active" {
            continue;
        }
        if !is_descendant_or_self(entries, pid, probe.pid) {
            continue;
        }
        if let Some((_, role)) = outputs.iter().find(|(id, _)| *id == probe.endpoint_id) {
            return Ok(Some(format!(
                "process {pid} (or one of its children, PID {}) is playing to output {role}; capturing it would feed that output back into itself",
                probe.pid
            )));
        }
    }
    Ok(None)
}

/// Hard feedback guard for system loopback: the default render endpoint must
/// not be one of the selected outputs. Returns `(default id, default name)`.
pub fn system_guard(selection: &OutputSelection) -> Result<(String, String), AppError> {
    let (id, name) = current_default_render().map_err(AppError::AudioEngine)?;
    if let Some(role) = output_role(selection, &id) {
        return Err(AppError::FeedbackGuard(format!(
            "the Windows default output \"{name}\" is also output {role}; system loopback would capture that output and feed it back into itself"
        )));
    }
    Ok((id, name))
}

/// Hard feedback guard for process loopback.
pub fn process_guard(pid: u32, selection: &OutputSelection) -> Result<(), AppError> {
    let entries = snapshot_processes();
    if !process_exists(&entries, pid) {
        return Err(AppError::SourceNotFound(format!(
            "process {pid} is not running"
        )));
    }
    let me = std::process::id();
    if is_descendant_or_self(&entries, me, pid) || is_descendant_or_self(&entries, pid, me) {
        return Err(AppError::FeedbackGuard(
            "the target is part of DuoSound's own process tree; capturing it could capture DuoSound's own output".to_string(),
        ));
    }
    if let Some(reason) = find_process_on_outputs(&entries, pid, selection)
        .map_err(|error| AppError::AudioEngine(format!("feedback guard check failed: {error}")))?
    {
        return Err(AppError::FeedbackGuard(reason));
    }
    Ok(())
}

/// Active render endpoints (other than the selected outputs) that currently
/// carry audio from the process tree rooted at `pid`.
///
/// Used at start-up to silence leaking outputs (for example the PC speakers)
/// while a process-loopback session is running. Must be called off the RT
/// threads; COM initialization is balanced inside `probe_render_sessions`.
pub fn find_process_leak_endpoints(
    snapshot: &DeviceSnapshot,
    pid: u32,
    selection: &OutputSelection,
) -> Result<Vec<(String, String)>, String> {
    let entries = snapshot_processes();
    let endpoints: Vec<(String, String)> = snapshot
        .active()
        .filter(|endpoint| output_role(selection, &endpoint.id).is_none())
        .map(|endpoint| (endpoint.id.clone(), endpoint.name.clone()))
        .collect();
    if endpoints.is_empty() {
        return Ok(Vec::new());
    }
    let probes = probe_render_sessions(&endpoints)?;
    let mut leaks: Vec<(String, String)> = Vec::new();
    for probe in probes {
        if probe.state != "active" || !is_descendant_or_self(&entries, pid, probe.pid) {
            continue;
        }
        if !leaks.iter().any(|(id, _)| id == &probe.endpoint_id) {
            leaks.push((probe.endpoint_id.clone(), probe.endpoint_name.clone()));
        }
    }
    Ok(leaks)
}

/// Runtime companion of [`process_guard`] used while sharing: returns a reason
/// when the target tree started playing to an output. Process exit is not an
/// error here (the capture thread reports it as a source end).
pub fn runtime_guard_violation(
    pid: u32,
    selection: &OutputSelection,
) -> Result<Option<String>, AppError> {
    let entries = snapshot_processes();
    if !process_exists(&entries, pid) {
        return Ok(None);
    }
    if let Some(reason) = find_process_on_outputs(&entries, pid, selection)
        .map_err(|error| AppError::AudioEngine(format!("feedback guard check failed: {error}")))?
    {
        return Ok(Some(reason));
    }
    Ok(None)
}

/// Explain that the default output keeps sounding when it is not a selected
/// output (the loopback source still plays audibly on that device).
pub fn system_leakage_warning(default_name: &str) -> String {
    format!(
        "The Windows default output \"{default_name}\" is not one of your selected outputs, so it also keeps sounding while shared. Mute it in Windows, or leave \"Mute other outputs while sharing\" enabled in Settings so DuoSound silences it for the sharing session."
    )
}

/// Explain that a shared app is also audible on devices that are not selected
/// outputs, with documented Windows fixes.
pub fn process_leakage_warning(leaking_names: &[String]) -> Option<String> {
    if leaking_names.is_empty() {
        return None;
    }
    Some(format!(
        "This app is also playing on {} (not a selected output), so that device will keep sounding. Mute it in Windows, or set the app's output device in Settings > System > Sound > Volume mixer. DuoSound can silence non-selected outputs while sharing when \"Mute other outputs while sharing\" is enabled in Settings.",
        leaking_names.join(", ")
    ))
}

/// Collect the shareable sources view. Must be called from a non-UI blocking
/// thread; it balances its own COM MTA initialization.
pub fn collect_audio_sources(
    snapshot: &DeviceSnapshot,
    selection: &OutputSelection,
) -> AudioSourcesView {
    let mut view = AudioSourcesView {
        generated_at: now_iso8601(),
        selection: selection.clone(),
        default_render_endpoint_id: None,
        default_render_endpoint_name: None,
        sources: Vec::new(),
        error: None,
    };

    let entries = snapshot_processes();
    let active_endpoints: Vec<(String, String)> = snapshot
        .active()
        .map(|endpoint| (endpoint.id.clone(), endpoint.name.clone()))
        .collect();

    let hr = initialize_mta();
    if hr.is_err() {
        view.error = Some(format!("CoInitializeEx(MTA) failed: 0x{:08X}", hr.0));
        return view;
    }

    let mut probes: Vec<SessionProbe> = Vec::new();
    let mut default_render: Option<(String, String)> = None;
    match create_enumerator() {
        Ok(enumerator) => {
            match enumerator.get_default_device(Direction::Render) {
                Ok(device) => {
                    let id = device.get_id().ok();
                    let name = device.get_friendlyname().ok();
                    if let Some(id) = id {
                        default_render = Some((
                            id,
                            name.clone().unwrap_or_else(|| "Default output".to_string()),
                        ));
                    }
                }
                Err(error) => {
                    view.error = Some(format!("default render endpoint unavailable: {error}"));
                }
            }
            probes = enumerate_sessions(&enumerator, &active_endpoints);
        }
        Err(error) => view.error = Some(error),
    }
    // SAFETY: balances initialize_mta() above on this thread.
    unsafe { deinitialize() };

    // --- System loopback source -------------------------------------------
    let system_blocked = match &default_render {
        Some((id, _)) => output_role(selection, id).map(|role| {
            format!(
                "Feedback guard: the Windows default output is also output {role}. System loopback would capture that output and feed it back into itself — choose outputs that do not include the default, or share one specific app instead."
            )
        }),
        None => Some("No default render endpoint is available to capture.".to_string()),
    };
    let system_display = match &default_render {
        Some((_, name)) => format!("Everything playing on the default output (\"{name}\")"),
        None => "Everything playing on the default output".to_string(),
    };
    let system_warnings = match (&default_render, &system_blocked) {
        (Some((_, name)), None) => vec![system_leakage_warning(name)],
        _ => Vec::new(),
    };
    view.sources.push(AudioSourceInfo {
        id: "system".into(),
        kind: "system",
        pid: None,
        process_name: "System audio".into(),
        display_name: system_display,
        endpoint_ids: default_render.iter().map(|(id, _)| id.clone()).collect(),
        endpoint_names: default_render
            .iter()
            .map(|(_, name)| name.clone())
            .collect(),
        session_count: 0,
        active_sessions: 0,
        captures_process_tree: false,
        is_self: false,
        blocked_reason: system_blocked,
        warnings: system_warnings,
    });
    if let Some((id, name)) = &default_render {
        view.default_render_endpoint_id = Some(id.clone());
        view.default_render_endpoint_name = Some(name.clone());
    }

    // --- Process sources ---------------------------------------------------
    let me = std::process::id();
    let mut by_pid: BTreeMap<u32, Vec<&SessionProbe>> = BTreeMap::new();
    for probe in &probes {
        // Browser/helper processes play audio from child processes of the
        // same image; attribute their sessions to the top-level process so
        // tree capture includes them.
        let resolved = resolve_top_level_pid(&entries, probe.pid);
        by_pid.entry(resolved).or_default().push(probe);
    }

    for (pid, group) in by_pid {
        let mut endpoint_ids: Vec<String> = Vec::new();
        let mut endpoint_names: Vec<String> = Vec::new();
        let mut active_sessions = 0usize;
        let mut display_name = String::new();
        for probe in &group {
            if !endpoint_ids.contains(&probe.endpoint_id) {
                endpoint_ids.push(probe.endpoint_id.clone());
                endpoint_names.push(probe.endpoint_name.clone());
            }
            if probe.state == "active" {
                active_sessions += 1;
            }
            if display_name.is_empty() && !probe.display_name.is_empty() {
                display_name = probe.display_name.clone();
            }
        }
        let exe_name = process_name(&entries, pid).unwrap_or_else(|| format!("Process {pid}"));
        if display_name.is_empty() {
            display_name = exe_name.clone();
        }
        let in_our_tree =
            is_descendant_or_self(&entries, me, pid) || is_descendant_or_self(&entries, pid, me);

        let mut blocked_reason: Option<String> = None;
        let mut warnings: Vec<String> = Vec::new();

        if in_our_tree {
            blocked_reason = Some(
                "Feedback guard: this process is part of DuoSound's own process tree and cannot be captured."
                    .to_string(),
            );
        } else if let Some(role) = endpoint_ids
            .iter()
            .find_map(|endpoint_id| output_role(selection, endpoint_id))
        {
            blocked_reason = Some(format!(
                "Feedback guard: this app is playing to output {role}. Capturing it would feed that output back into itself — stop its playback, pick another app, or choose different outputs."
            ));
        }

        // Leakage: the app also has active sessions on endpoints that are not
        // selected outputs (for example the PC speakers). Those devices keep
        // sounding unless muted or the app is routed elsewhere.
        if blocked_reason.is_none() {
            let mut leak_names: Vec<String> = Vec::new();
            for probe in &group {
                if probe.state == "active"
                    && output_role(selection, &probe.endpoint_id).is_none()
                    && !leak_names.contains(&probe.endpoint_name)
                {
                    leak_names.push(probe.endpoint_name.clone());
                }
            }
            if let Some(warning) = process_leakage_warning(&leak_names) {
                warnings.push(warning);
            }
        }

        view.sources.push(AudioSourceInfo {
            id: format!("process:{pid}"),
            kind: "process",
            pid: Some(pid),
            process_name: exe_name,
            display_name,
            endpoint_ids,
            endpoint_names,
            session_count: group.len(),
            active_sessions,
            captures_process_tree: true,
            is_self: in_our_tree,
            blocked_reason,
            warnings,
        });
    }

    // System first, then processes by executable name.
    let (system_sources, mut process_sources): (Vec<_>, Vec<_>) = view
        .sources
        .into_iter()
        .partition(|source| source.kind == "system");
    process_sources.sort_by(|left, right| {
        left.process_name
            .to_lowercase()
            .cmp(&right.process_name.to_lowercase())
            .then(left.pid.cmp(&right.pid))
    });
    view.sources = system_sources;
    view.sources.extend(process_sources);
    view
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_roles_follow_the_selection() {
        let selection = OutputSelection {
            a: Some("id-a".into()),
            b: Some("id-b".into()),
        };
        assert_eq!(output_role(&selection, "id-a"), Some("A"));
        assert_eq!(output_role(&selection, "id-b"), Some("B"));
        assert_eq!(output_role(&selection, "id-c"), None);
        assert_eq!(selected_outputs(&selection).len(), 2);
        assert!(selected_outputs(&OutputSelection::default()).is_empty());
    }

    #[test]
    fn process_tree_check_blocks_self_and_ancestors() {
        let entries = vec![
            ProcessEntry {
                pid: 10,
                parent_pid: 0,
                name: "explorer.exe".into(),
            },
            ProcessEntry {
                pid: 20,
                parent_pid: 10,
                name: "duosound.exe".into(),
            },
            ProcessEntry {
                pid: 30,
                parent_pid: 20,
                name: "msedgewebview2.exe".into(),
            },
            ProcessEntry {
                pid: 40,
                parent_pid: 10,
                name: "chrome.exe".into(),
            },
        ];
        let me = 20;
        // Target is us, a child, or an ancestor → capture would include us.
        assert!(is_descendant_or_self(&entries, me, 20));
        assert!(is_descendant_or_self(&entries, me, 30));
        assert!(is_descendant_or_self(&entries, 10, me) || is_descendant_or_self(&entries, me, 10));
        // Unrelated app is not in our tree.
        assert!(!is_descendant_or_self(&entries, me, 40));
        assert!(!is_descendant_or_self(&entries, 40, me));
    }

    #[test]
    fn probes_on_an_empty_endpoint_list_are_empty() {
        // Even if COM is unavailable this must not panic; with COM available an
        // empty endpoint list performs no device calls.
        let probes = probe_render_sessions(&[]);
        match probes {
            Ok(list) => assert!(list.is_empty()),
            Err(_) => { /* no COM in this test host: acceptable */ }
        }
    }

    #[test]
    fn leakage_warnings_name_the_device_and_documented_fixes() {
        let system = system_leakage_warning("Speakers");
        assert!(system.contains("\"Speakers\""));
        assert!(system.contains("Mute"));

        assert_eq!(process_leakage_warning(&[]), None);
        let warning = process_leakage_warning(&["Speakers (Realtek)".into(), "HDMI".into()])
            .expect("warning");
        assert!(warning.contains("Speakers (Realtek), HDMI"));
        assert!(warning.contains("Volume mixer"));
        assert!(warning.contains("Mute"));
    }

    #[test]
    fn runtime_guard_ignores_missing_processes() {
        // PID 0 does not exist in the process snapshot; the runtime guard must
        // treat that as "source ended" rather than a guard error.
        let selection = OutputSelection {
            a: Some("id-a".into()),
            b: Some("id-b".into()),
        };
        match runtime_guard_violation(0, &selection) {
            Ok(None) => {}
            Err(_) => { /* process snapshot unavailable in this environment */ }
            Ok(Some(reason)) => panic!("unexpected violation: {reason}"),
        }
    }
}
