//! Persisted application preferences and Windows start-up registration.
//!
//! Audio controls (master volume, per-listener volume, mute and delay) are
//! persisted separately by the audio engine in `audio-settings.json`. This
//! module stores the remaining UI preferences in `app-settings.json` and reads
//! or writes the per-user `Run` registry value used for "launch at startup".

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tauri::Manager;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ, REG_VALUE_TYPE,
};

use crate::audio::capture::CaptureRequest;
use crate::audio::devices::OutputSelection;
use crate::error::AppError;

pub const SETTINGS_FILE_NAME: &str = "app-settings.json";
/// Registry location of per-user start-up entries (the same value Task
/// Manager's "Startup" tab reads).
const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE_NAME: &str = "DuoSound";
/// Command-line flag written to the Run entry; the app only stays hidden when
/// the user also enabled "start minimized".
pub const MINIMIZED_FLAG: &str = "--minimized";
/// The app ships with a single high-contrast dark theme.
pub const THEME: &str = "dark";

/// Preferences persisted to `<app config>/app-settings.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StoredSettings {
    /// Hide the main window on launch when started with `--minimized`.
    pub start_minimized: bool,
    /// Re-apply the preferred outputs when an endpoint disappears and returns.
    pub auto_reconnect: bool,
    /// Mute non-selected outputs that leak the shared source while sharing
    /// (restored when the sharing session stops).
    pub mute_leaking_outputs: bool,
    /// Preferred output A (endpoint ID) for automatic reconnection.
    pub output_a: Option<String>,
    /// Preferred output B (endpoint ID) for automatic reconnection.
    pub output_b: Option<String>,
    /// Source shared most recently (used by the tray "Start sharing" item).
    pub last_source: Option<CaptureRequest>,
}

impl Default for StoredSettings {
    fn default() -> Self {
        Self {
            start_minimized: false,
            auto_reconnect: true,
            mute_leaking_outputs: true,
            output_a: None,
            output_b: None,
            last_source: None,
        }
    }
}

fn clean_id(id: Option<String>) -> Option<String> {
    id.filter(|value| !value.trim().is_empty())
}

fn sanitize(mut settings: StoredSettings) -> StoredSettings {
    settings.output_a = clean_id(settings.output_a);
    settings.output_b = clean_id(settings.output_b);
    settings
}

/// Settings returned to the frontend by the settings commands.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettingsView {
    pub start_with_windows: bool,
    pub start_minimized: bool,
    pub auto_reconnect: bool,
    pub mute_leaking_outputs: bool,
    pub theme: &'static str,
    pub preferred_selection: OutputSelection,
    pub last_source: Option<CaptureRequest>,
    pub settings_path: String,
    /// Command written to the Run registry value (empty when not registered).
    pub startup_command: String,
}

/// Path of the application settings file inside the app config directory.
pub fn settings_path(app: &tauri::AppHandle) -> Option<PathBuf> {
    app.path()
        .app_config_dir()
        .ok()
        .map(|dir| dir.join(SETTINGS_FILE_NAME))
}

/// Load stored settings. A missing or unreadable file yields defaults; the
/// reason is logged so it is never silently swallowed.
pub fn load(path: Option<&Path>) -> StoredSettings {
    let Some(path) = path else {
        return StoredSettings::default();
    };
    match std::fs::read_to_string(path) {
        Ok(text) => match serde_json::from_str::<StoredSettings>(&text) {
            Ok(settings) => sanitize(settings),
            Err(error) => {
                tracing::warn!(%error, path = %path.display(), "ignoring unreadable app settings file");
                StoredSettings::default()
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => StoredSettings::default(),
        Err(error) => {
            tracing::warn!(%error, path = %path.display(), "could not read app settings file");
            StoredSettings::default()
        }
    }
}

/// Persist app settings atomically enough for a single-writer preferences file
/// (write to a sibling temp file, then rename over the destination).
pub fn save(path: Option<&Path>, settings: &StoredSettings) -> Result<(), AppError> {
    let Some(path) = path else {
        return Ok(());
    };
    let write = || -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(settings)
            .map_err(|error| std::io::Error::other(error.to_string()))?;
        let temp = path.with_extension("json.tmp");
        std::fs::write(&temp, json)?;
        if path.exists() {
            let _ = std::fs::remove_file(path);
        }
        std::fs::rename(&temp, path)
    };
    write().map_err(AppError::Io)
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn registry_error(operation: &str, status: WIN32_ERROR) -> AppError {
    AppError::Io(std::io::Error::other(format!(
        "registry {operation} failed: {status:?} (Win32 error {})",
        status.0
    )))
}

/// True when the per-user Run value exists. Only the presence of a string value
/// is checked; stale entries pointing at a moved executable still count until
/// rewritten by `set_start_with_windows(true)`.
pub fn start_with_windows() -> Result<bool, AppError> {
    let subkey = wide(RUN_KEY);
    let value_name = wide(RUN_VALUE_NAME);
    // SAFETY: both strings are NUL-terminated UTF-16 buffers that outlive the
    // calls; the key handle is opened and closed in this scope on every path.
    unsafe {
        let mut key = HKEY::default();
        let status = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            Some(0),
            KEY_QUERY_VALUE,
            &mut key,
        );
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(false);
        }
        if status != ERROR_SUCCESS {
            return Err(registry_error("open (query)", status));
        }
        let mut value_type = REG_VALUE_TYPE::default();
        let mut size: u32 = 0;
        let query = RegQueryValueExW(
            key,
            PCWSTR(value_name.as_ptr()),
            None,
            Some(&mut value_type as *mut REG_VALUE_TYPE),
            None,
            Some(&mut size as *mut u32),
        );
        let _ = RegCloseKey(key);
        if query == ERROR_FILE_NOT_FOUND {
            return Ok(false);
        }
        if query != ERROR_SUCCESS {
            return Err(registry_error("query", query));
        }
        Ok(value_type == REG_SZ && size > 2)
    }
}

/// Register or remove the per-user start-up entry. Returns the command string
/// written when enabling (empty when removing).
pub fn set_start_with_windows(enabled: bool, exe: &Path) -> Result<String, AppError> {
    if !enabled {
        let subkey = wide(RUN_KEY);
        let value_name = wide(RUN_VALUE_NAME);
        // SAFETY: NUL-terminated UTF-16 buffers; handle closed before returning.
        unsafe {
            let mut key = HKEY::default();
            let status = RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey.as_ptr()),
                Some(0),
                KEY_QUERY_VALUE | KEY_SET_VALUE,
                &mut key,
            );
            if status == ERROR_FILE_NOT_FOUND {
                return Ok(String::new());
            }
            if status != ERROR_SUCCESS {
                return Err(registry_error("open (delete)", status));
            }
            let delete = RegDeleteValueW(key, PCWSTR(value_name.as_ptr()));
            let _ = RegCloseKey(key);
            if delete != ERROR_SUCCESS && delete != ERROR_FILE_NOT_FOUND {
                return Err(registry_error("delete", delete));
            }
        }
        return Ok(String::new());
    }

    let command = format!("\"{}\" {MINIMIZED_FLAG}", exe.display());
    let subkey = wide(RUN_KEY);
    let value_name = wide(RUN_VALUE_NAME);
    let bytes: Vec<u8> = command
        .encode_utf16()
        .chain(std::iter::once(0))
        .flat_map(u16::to_le_bytes)
        .collect();
    // SAFETY: NUL-terminated UTF-16 buffers and a byte slice live for the call;
    // the opened handle is closed before returning.
    unsafe {
        let mut key = HKEY::default();
        let status = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            Some(0),
            KEY_SET_VALUE,
            &mut key,
        );
        if status != ERROR_SUCCESS {
            return Err(registry_error("open (write)", status));
        }
        let set = RegSetValueExW(
            key,
            PCWSTR(value_name.as_ptr()),
            Some(0),
            REG_SZ,
            Some(&bytes),
        );
        let _ = RegCloseKey(key);
        if set != ERROR_SUCCESS {
            return Err(registry_error("write", set));
        }
    }
    Ok(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_enable_auto_reconnect_and_nothing_else() {
        let settings = StoredSettings::default();
        assert!(!settings.start_minimized);
        assert!(settings.auto_reconnect);
        assert!(settings.mute_leaking_outputs);
        assert!(settings.output_a.is_none());
        assert!(settings.last_source.is_none());
    }

    #[test]
    fn load_and_save_round_trip_preserve_preferences() {
        let dir =
            std::env::temp_dir().join(format!("duosound-settings-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("nested").join(SETTINGS_FILE_NAME);
        let settings = StoredSettings {
            start_minimized: true,
            auto_reconnect: false,
            mute_leaking_outputs: false,
            output_a: Some("id-a".into()),
            output_b: Some("id-b".into()),
            last_source: Some(CaptureRequest::Process { pid: 4321 }),
        };
        save(Some(&path), &settings).expect("save");
        let loaded = load(Some(&path));
        assert!(loaded.start_minimized);
        assert!(!loaded.auto_reconnect);
        assert!(!loaded.mute_leaking_outputs);
        assert_eq!(loaded.output_a.as_deref(), Some("id-a"));
        assert_eq!(loaded.output_b.as_deref(), Some("id-b"));
        assert_eq!(
            loaded.last_source,
            Some(CaptureRequest::Process { pid: 4321 })
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unreadable_or_empty_ids_fall_back_to_defaults() {
        let dir =
            std::env::temp_dir().join(format!("duosound-settings-bad-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create dir");
        let path = dir.join(SETTINGS_FILE_NAME);
        std::fs::write(&path, "{not json").expect("write garbage");
        let loaded = load(Some(&path));
        assert!(loaded.auto_reconnect, "bad file yields defaults");
        assert!(loaded.output_a.is_none());

        std::fs::write(&path, r#"{"outputA":"  ","autoReconnect":false}"#).expect("write ids");
        let loaded = load(Some(&path));
        assert!(!loaded.auto_reconnect);
        assert!(loaded.output_a.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
