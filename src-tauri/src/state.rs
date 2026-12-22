use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use chrono::{DateTime, Utc};
use tauri::{AppHandle, Emitter};
use tracing_appender::non_blocking::WorkerGuard;

use crate::audio::capture::CaptureRequest;
use crate::audio::device_manager::DeviceManager;
use crate::audio::devices::{
    stereo_equivalent, validate_selection, DeviceSnapshot, OutputSelection,
};
use crate::audio::engine::AudioEngine;
use crate::events::{BackendEvent, BACKEND_EVENT_NAME};
use crate::logging::{now_iso8601, LogControl};
use crate::settings::{self, StoredSettings};

/// Process-wide backend state managed by Tauri.
pub struct AppState {
    started_at: DateTime<Utc>,
    log: LogControl,
    /// Kept alive so the non-blocking file writer flushes on shutdown.
    _log_guard: Mutex<Option<WorkerGuard>>,
    events_emitted: AtomicU64,
    device_manager: Arc<DeviceManager>,
    audio: Arc<AudioEngine>,
    selection: RwLock<OutputSelection>,
    settings_path: Option<PathBuf>,
    settings: RwLock<StoredSettings>,
}

impl AppState {
    pub fn new(
        log: LogControl,
        guard: WorkerGuard,
        device_manager: Arc<DeviceManager>,
        audio: Arc<AudioEngine>,
        settings_path: Option<PathBuf>,
    ) -> Self {
        let settings = settings::load(settings_path.as_deref());
        Self {
            started_at: Utc::now(),
            log,
            _log_guard: Mutex::new(Some(guard)),
            events_emitted: AtomicU64::new(0),
            device_manager,
            audio,
            selection: RwLock::new(OutputSelection::default()),
            settings_path,
            settings: RwLock::new(settings),
        }
    }

    pub fn log(&self) -> &LogControl {
        &self.log
    }

    pub fn started_at(&self) -> DateTime<Utc> {
        self.started_at
    }

    pub fn uptime_seconds(&self) -> u64 {
        (Utc::now() - self.started_at).num_seconds().max(0) as u64
    }

    pub fn record_event(&self) -> u64 {
        self.events_emitted.fetch_add(1, Ordering::Relaxed) + 1
    }

    pub fn events_emitted(&self) -> u64 {
        self.events_emitted.load(Ordering::Relaxed)
    }

    pub fn device_manager(&self) -> &Arc<DeviceManager> {
        &self.device_manager
    }

    pub fn audio(&self) -> &Arc<AudioEngine> {
        &self.audio
    }

    /// Effective outputs currently used for new audio sessions.
    pub fn selection(&self) -> OutputSelection {
        self.selection
            .read()
            .map(|selection| selection.clone())
            .unwrap_or_default()
    }

    pub fn set_selection(&self, selection: OutputSelection) {
        if let Ok(mut slot) = self.selection.write() {
            *slot = selection;
        }
    }

    pub fn settings_snapshot(&self) -> StoredSettings {
        self.settings
            .read()
            .map(|settings| settings.clone())
            .unwrap_or_default()
    }

    pub fn settings_path(&self) -> Option<&PathBuf> {
        self.settings_path.as_ref()
    }

    /// Source used most recently for sharing (offered again from the tray).
    pub fn last_source(&self) -> Option<CaptureRequest> {
        self.settings_snapshot().last_source
    }

    /// Modify and persist application preferences. The in-memory copy is only
    /// updated when the write succeeds so a failed save is never reported as
    /// applied.
    pub fn update_settings(
        &self,
        update: impl FnOnce(&mut StoredSettings),
    ) -> Result<StoredSettings, crate::error::AppError> {
        let mut guard = self
            .settings
            .write()
            .map_err(|_| crate::error::AppError::AudioEngine("settings lock poisoned".into()))?;
        let mut next = guard.clone();
        update(&mut next);
        settings::save(self.settings_path.as_deref(), &next)?;
        *guard = next;
        Ok(guard.clone())
    }

    /// Reconcile the effective output selection with a fresh device snapshot.
    ///
    /// - A stored Hands-Free (HFP) endpoint is remapped to the Stereo (A2DP)
    ///   profile of the same physical device when one is active, so an old HFP
    ///   selection never opens the low-quality mono profile.
    /// - A selected endpoint that is still active stays selected.
    /// - A selected endpoint that disappeared is cleared and reported through
    ///   `output-selection-changed` (any running session is unaffected until it
    ///   ends; the lost output fails on its own thread and reports itself).
    /// - With automatic reconnection enabled, the preferred endpoint is
    ///   re-applied as soon as it becomes active again.
    /// - Without automatic reconnection, the effective selection becomes the
    ///   new preference so a returned endpoint is not selected silently.
    pub fn reconcile_selection(&self, app: &AppHandle, snapshot: &DeviceSnapshot) {
        let settings = self.settings_snapshot();
        let current = self.selection();
        let auto = settings.auto_reconnect;
        let preferred = OutputSelection {
            a: settings.output_a.clone(),
            b: settings.output_b.clone(),
        };
        let Some((next, warnings)) = reconcile_outputs(snapshot, &current, &preferred, auto) else {
            return;
        };
        self.set_selection(next.clone());
        if !auto {
            if let Err(error) = self.update_settings(|stored| {
                stored.output_a = next.a.clone();
                stored.output_b = next.b.clone();
            }) {
                tracing::warn!(%error, "could not persist reconciled output selection");
            }
        }
        tracing::info!(
            output_a = ?next.a,
            output_b = ?next.b,
            auto_reconnect = auto,
            "output selection reconciled with device change"
        );
        let event = BackendEvent::OutputSelectionChanged {
            selection: next,
            warnings,
            changed_at: now_iso8601(),
        };
        self.record_event();
        if let Err(error) = app.emit(BACKEND_EVENT_NAME, &event) {
            tracing::warn!(%error, "failed to emit output-selection-changed event");
        }
    }

    /// Stop the audio engine and the device manager (application shutdown).
    pub fn shutdown(&self) {
        self.audio.shutdown();
        self.device_manager.shutdown();
    }
}

/// Pure reconciliation of the current and preferred outputs against a live
/// snapshot. Returns the new selection (and its warnings) when it differs from
/// `current`.
pub fn reconcile_outputs(
    snapshot: &DeviceSnapshot,
    current: &OutputSelection,
    preferred: &OutputSelection,
    auto_reconnect: bool,
) -> Option<(OutputSelection, Vec<String>)> {
    let active = |id: &Option<String>| -> Option<String> {
        id.as_ref()
            .filter(|id| {
                snapshot
                    .endpoint(id)
                    .map(|endpoint| endpoint.is_available)
                    .unwrap_or(false)
            })
            .cloned()
    };
    let raw_current = current.clone();
    // Never restore or keep a Hands-Free (HFP) profile: if its Stereo (A2DP)
    // sibling is active, use that instead.
    let remap = |id: &Option<String>| -> Option<String> {
        id.as_ref()
            .map(|id| stereo_equivalent(snapshot, id).unwrap_or_else(|| id.clone()))
    };
    let current = OutputSelection {
        a: remap(&current.a),
        b: remap(&current.b),
    };
    let preferred = OutputSelection {
        a: remap(&preferred.a),
        b: remap(&preferred.b),
    };
    let pick = |current_id: &Option<String>, preferred_id: &Option<String>| -> Option<String> {
        active(current_id).or_else(|| {
            if auto_reconnect {
                active(preferred_id)
            } else {
                None
            }
        })
    };
    let mut next = OutputSelection {
        a: pick(&current.a, &preferred.a),
        b: pick(&current.b, &preferred.b),
    };
    let warnings = loop {
        match validate_selection(snapshot, &next) {
            Ok(warnings) => break warnings,
            Err(_) => {
                // A conflict can only arise when a restored endpoint clashes
                // with the other slot. Drop B first, then A, until valid.
                if next.b.is_some() {
                    next.b = None;
                } else if next.a.is_some() {
                    next.a = None;
                } else {
                    break Vec::new();
                }
            }
        }
    };
    // Compare against the stored IDs: a Hands-Free ID replaced by its Stereo
    // twin must report a change so the engine selection is updated.
    let changed = next != raw_current;
    if changed {
        Some((next, warnings))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::devices::{build_device, Defaults};

    fn snapshot_with(present_b: bool) -> DeviceSnapshot {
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
        let mut endpoints = vec![a];
        if present_b {
            endpoints.push(build_device(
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
            ));
        }
        DeviceSnapshot::finalize(endpoints, defaults)
    }

    fn selection(a: Option<&str>, b: Option<&str>) -> OutputSelection {
        OutputSelection {
            a: a.map(str::to_string),
            b: b.map(str::to_string),
        }
    }

    #[test]
    fn valid_selection_is_unchanged() {
        let snapshot = snapshot_with(true);
        let current = selection(Some("id-a"), Some("id-b"));
        assert!(reconcile_outputs(&snapshot, &current, &current, true).is_none());
    }

    #[test]
    fn lost_endpoint_is_cleared_and_kept_as_preference_when_auto_is_on() {
        let snapshot = snapshot_with(false);
        let current = selection(Some("id-a"), Some("id-b"));
        let preferred = current.clone();
        let (next, _) = reconcile_outputs(&snapshot, &current, &preferred, true).expect("changed");
        assert_eq!(next, selection(Some("id-a"), None));
    }

    #[test]
    fn preferred_endpoint_is_restored_only_with_auto_reconnect() {
        let snapshot = snapshot_with(true);
        let current = OutputSelection::default();
        let preferred = selection(Some("id-a"), Some("id-b"));
        let (next, _) = reconcile_outputs(&snapshot, &current, &preferred, true).expect("restored");
        assert_eq!(next, preferred);
        assert!(reconcile_outputs(&snapshot, &current, &preferred, false).is_none());
    }

    #[test]
    fn conflicting_restore_drops_the_second_slot_instead_of_failing() {
        let snapshot = snapshot_with(true);
        let current = selection(None, Some("id-b"));
        let preferred = selection(Some("id-b"), None);
        let (next, _) = reconcile_outputs(&snapshot, &current, &preferred, true).expect("changed");
        assert_eq!(next, selection(Some("id-b"), None));
    }

    fn bluetooth_snapshot() -> DeviceSnapshot {
        let defaults = Defaults::default();
        let stereo = build_device(
            "bt-stereo".into(),
            "Earbuds".into(),
            "Adapter BT".into(),
            "Headphones".into(),
            1,
            "BTHENUM".into(),
            3,
            Some("c-bt".into()),
            None,
            &defaults,
        );
        let hfp = build_device(
            "bt-hfp".into(),
            "Headset".into(),
            "Adapter BT".into(),
            "Headset".into(),
            1,
            "BTHHFENUM".into(),
            5,
            Some("c-bt".into()),
            None,
            &defaults,
        );
        DeviceSnapshot::finalize(vec![stereo, hfp], defaults)
    }

    #[test]
    fn current_hfp_selection_is_remapped_to_its_stereo_profile() {
        let snapshot = bluetooth_snapshot();
        let current = selection(Some("bt-hfp"), None);
        let preferred = current.clone();
        let (next, _) = reconcile_outputs(&snapshot, &current, &preferred, true).expect("remapped");
        assert_eq!(next, selection(Some("bt-stereo"), None));
    }

    #[test]
    fn preferred_hfp_restores_the_stereo_profile_not_hfp() {
        let snapshot = bluetooth_snapshot();
        let current = OutputSelection::default();
        let preferred = selection(None, Some("bt-hfp"));
        let (next, _) = reconcile_outputs(&snapshot, &current, &preferred, true).expect("restored");
        assert_eq!(next, selection(None, Some("bt-stereo")));
    }
}
