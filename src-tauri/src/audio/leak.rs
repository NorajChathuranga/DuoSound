//! Temporary muting of non-selected outputs that would leak the shared
//! source's audio (for example the PC speakers while sharing to Bluetooth
//! earbuds only).
//!
//! Uses only the documented `IAudioEndpointVolume` interface
//! (`GetMute`/`SetMute`) through each render endpoint's `IMMDevice`. The
//! endpoint volume is never changed for selected outputs, and an endpoint that
//! was already muted by the user is left alone.
//!
//! Hardware probe evidence on the development machine: muting the default
//! Realtek render endpoint with `IAudioEndpointVolume::SetMute(true)` did not
//! stop WASAPI loopback capture of that endpoint (non-silent frames continued
//! to arrive while muted). That probe covered system loopback only; process
//! loopback under endpoint mute is `UNVERIFIED` on hardware.
//!
//! To survive a crash, the endpoints this module actually muted are recorded
//! in `<app config>/leak-mutes.json` and unmuted on the next start.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use wasapi::{deinitialize, initialize_mta, DeviceEnumerator};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::System::Com::CLSCTX_ALL;

/// File that lists endpoints DuoSound muted and still has to restore.
pub const LEAK_MUTE_FILE_NAME: &str = "leak-mutes.json";

/// An endpoint that DuoSound changed from unmuted to muted, so it knows to
/// restore it when the sharing session ends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LeakMute {
    pub id: String,
    pub name: String,
}

/// Path of the crash-recovery record inside the app config directory.
pub fn record_path(config_dir: &Path) -> PathBuf {
    config_dir.join(LEAK_MUTE_FILE_NAME)
}

/// Persist the endpoints that were muted for the running sharing session.
pub fn save_record(path: &Path, muted: &[LeakMute]) {
    if muted.is_empty() {
        clear_record(path);
        return;
    }
    let result = (|| -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("create {}: {error}", parent.display()))?;
        }
        let json = serde_json::to_string_pretty(muted)
            .map_err(|error| format!("serialize leak mute record: {error}"))?;
        std::fs::write(path, json).map_err(|error| format!("write {}: {error}", path.display()))
    })();
    if let Err(error) = result {
        tracing::warn!(%error, "could not persist leak-mute recovery record");
    }
}

/// Remove the crash-recovery record once nothing is muted any more.
pub fn clear_record(path: &Path) {
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            tracing::warn!(%error, path = %path.display(), "could not remove leak-mute recovery record");
        }
    }
}

/// Load a crash-recovery record, if one exists and is readable.
pub fn load_record(path: &Path) -> Vec<LeakMute> {
    match std::fs::read_to_string(path) {
        Ok(text) => match serde_json::from_str::<Vec<LeakMute>>(&text) {
            Ok(muted) => muted,
            Err(error) => {
                tracing::warn!(%error, path = %path.display(), "ignoring unreadable leak-mute recovery record");
                Vec::new()
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(error) => {
            tracing::warn!(%error, path = %path.display(), "could not read leak-mute recovery record");
            Vec::new()
        }
    }
}

/// Unmute anything left muted by a previous run that ended unexpectedly.
/// Returns the names that were restored. Endpoints that still cannot be
/// opened stay in the recovery file so a later launch can retry them.
pub fn recover_from_record(path: &Path) -> Vec<String> {
    let muted = load_record(path);
    if muted.is_empty() {
        clear_record(path);
        return Vec::new();
    }
    let (failed, errors) = unmute_endpoints(&muted);
    for error in &errors {
        tracing::warn!(%error, "crash-recovery unmute failed");
    }
    if failed.is_empty() {
        clear_record(path);
    } else {
        save_record(path, &failed);
    }
    let restored: Vec<String> = muted
        .iter()
        .filter(|item| !failed.iter().any(|pending| pending.id == item.id))
        .map(|item| item.name.clone())
        .collect();
    if !restored.is_empty() {
        tracing::info!(restored = ?restored, "restored outputs muted by a previous run");
    }
    restored
}

/// Add newly muted endpoints to the recovery record, keeping any earlier
/// entries that could not be restored yet (they still need a retry).
pub fn record_muted(path: &Path, muted: &[LeakMute]) {
    if muted.is_empty() {
        return;
    }
    let mut entries = load_record(path);
    for item in muted {
        if !entries.iter().any(|existing| existing.id == item.id) {
            entries.push(item.clone());
        }
    }
    save_record(path, &entries);
}

fn open_endpoint_volume(
    enumerator: &DeviceEnumerator,
    id: &str,
) -> Result<IAudioEndpointVolume, String> {
    let device = enumerator
        .get_device(id)
        .map_err(|error| format!("open endpoint: {error}"))?;
    let endpoint_volume: IAudioEndpointVolume = unsafe {
        device
            .as_immdevice()
            .Activate(CLSCTX_ALL, None)
            .map_err(|error| format!("activate IAudioEndpointVolume: {error}"))?
    };
    Ok(endpoint_volume)
}

enum MuteOutcome {
    /// Was unmuted and is now muted by us.
    MutedNow,
    /// The user already had this endpoint muted; left untouched.
    AlreadyMuted,
}

fn mute_one(enumerator: &DeviceEnumerator, id: &str) -> Result<MuteOutcome, String> {
    let endpoint = open_endpoint_volume(enumerator, id)?;
    let was_muted = unsafe { endpoint.GetMute() }
        .map(|value| value.as_bool())
        .map_err(|error| format!("GetMute: {error}"))?;
    if was_muted {
        return Ok(MuteOutcome::AlreadyMuted);
    }
    unsafe { endpoint.SetMute(true, std::ptr::null()) }
        .map_err(|error| format!("SetMute(true): {error}"))?;
    Ok(MuteOutcome::MutedNow)
}

/// Mute every endpoint in `endpoints` that is currently unmuted.
///
/// Returns the endpoints actually muted (to restore later) and failure notes.
/// Balances its own COM MTA initialization, so call it from a non-RT thread.
pub fn mute_endpoints(endpoints: &[(String, String)]) -> (Vec<LeakMute>, Vec<String>) {
    if endpoints.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let mut muted = Vec::new();
    let mut errors = Vec::new();
    let hr = initialize_mta();
    if hr.is_err() {
        return (
            muted,
            vec![format!("CoInitializeEx(MTA) failed: 0x{:08X}", hr.0)],
        );
    }
    match DeviceEnumerator::new() {
        Ok(enumerator) => {
            for (id, name) in endpoints {
                match mute_one(&enumerator, id) {
                    Ok(MuteOutcome::MutedNow) => muted.push(LeakMute {
                        id: id.clone(),
                        name: name.clone(),
                    }),
                    Ok(MuteOutcome::AlreadyMuted) => {}
                    Err(error) => errors.push(format!("could not mute \"{name}\": {error}")),
                }
            }
        }
        Err(error) => errors.push(format!("DeviceEnumerator::new failed: {error}")),
    }
    // SAFETY: balances initialize_mta() above on this thread.
    unsafe { deinitialize() };
    (muted, errors)
}

/// Restore unmuted state for endpoints DuoSound muted earlier. Returns the
/// endpoints that could not be restored (for example a disconnected endpoint
/// that must be retried later) and human-readable failure notes.
pub fn unmute_endpoints(muted: &[LeakMute]) -> (Vec<LeakMute>, Vec<String>) {
    if muted.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let mut failed = Vec::new();
    let mut errors = Vec::new();
    let hr = initialize_mta();
    if hr.is_err() {
        return (
            muted.to_vec(),
            vec![format!("CoInitializeEx(MTA) failed: 0x{:08X}", hr.0)],
        );
    }
    match DeviceEnumerator::new() {
        Ok(enumerator) => {
            for item in muted {
                let result = (|| -> Result<(), String> {
                    let endpoint = open_endpoint_volume(&enumerator, &item.id)?;
                    unsafe { endpoint.SetMute(false, std::ptr::null()) }
                        .map_err(|error| format!("SetMute(false): {error}"))
                })();
                if let Err(error) = result {
                    failed.push(item.clone());
                    errors.push(format!("could not unmute \"{}\": {error}", item.name));
                }
            }
        }
        Err(error) => {
            failed = muted.to_vec();
            errors.push(format!("DeviceEnumerator::new failed: {error}"));
        }
    }
    // SAFETY: balances initialize_mta() above on this thread.
    unsafe { deinitialize() };
    (failed, errors)
}

/// Deduplicate `(id, name)` leak endpoints while keeping first-seen order.
pub fn dedupe_endpoints(endpoints: Vec<(String, String)>) -> Vec<(String, String)> {
    let mut unique: Vec<(String, String)> = Vec::new();
    for (id, name) in endpoints {
        if !unique.iter().any(|(existing, _)| existing == &id) {
            unique.push((id, name));
        }
    }
    unique
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "duosound-leak-test-{}-{tag}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join(LEAK_MUTE_FILE_NAME)
    }

    #[test]
    fn record_round_trips_and_clears() {
        let path = temp_path("roundtrip");
        let muted = vec![LeakMute {
            id: "endpoint-1".into(),
            name: "Speakers".into(),
        }];
        save_record(&path, &muted);
        assert_eq!(load_record(&path), muted);
        clear_record(&path);
        assert!(load_record(&path).is_empty());
        // Clearing twice and saving an empty list are harmless.
        clear_record(&path);
        save_record(&path, &[]);
        assert!(!path.exists());
    }

    #[test]
    fn unreadable_record_is_ignored() {
        let path = temp_path("bad");
        std::fs::create_dir_all(path.parent().expect("parent")).expect("create dir");
        std::fs::write(&path, "not json").expect("write garbage");
        assert!(load_record(&path).is_empty());
        let _ = std::fs::remove_dir_all(path.parent().expect("parent"));
    }

    #[test]
    fn record_muted_merges_with_existing_entries() {
        let path = temp_path("merge");
        let first = LeakMute {
            id: "endpoint-1".into(),
            name: "Speakers".into(),
        };
        let second = LeakMute {
            id: "endpoint-2".into(),
            name: "HDMI".into(),
        };
        record_muted(&path, std::slice::from_ref(&first));
        record_muted(&path, &[first.clone(), second.clone()]);
        assert_eq!(load_record(&path), vec![first, second]);
        let _ = std::fs::remove_dir_all(path.parent().expect("parent"));
    }

    #[test]
    fn endpoint_dedupe_keeps_first_occurrence() {
        let unique = dedupe_endpoints(vec![
            ("id-1".into(), "Speakers".into()),
            ("id-2".into(), "HDMI".into()),
            ("id-1".into(), "Speakers".into()),
        ]);
        assert_eq!(
            unique,
            vec![
                ("id-1".into(), "Speakers".into()),
                ("id-2".into(), "HDMI".into())
            ]
        );
    }

    #[test]
    fn empty_mute_list_changes_nothing() {
        let (muted, errors) = mute_endpoints(&[]);
        assert!(muted.is_empty());
        assert!(errors.is_empty());
        let (failed, unmute_errors) = unmute_endpoints(&[]);
        assert!(failed.is_empty());
        assert!(unmute_errors.is_empty());
    }
}
