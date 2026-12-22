use serde::Serialize;

use crate::audio::devices::{DeviceSnapshot, OutputSelection};
use crate::audio::engine::AudioStatus;
use crate::logging::LogLevel;

/// Name of the single typed event channel emitted by the backend.
///
/// The frontend listens with `listen<BackendEvent>(BACKEND_EVENT_NAME, ...)` and
/// switches on the `type` field.
pub const BACKEND_EVENT_NAME: &str = "backend-event";

/// Events emitted from Rust to the React frontend.
///
/// Serialized as `{ "type": "kebab-case-name", "payload": { ...camelCase fields } }`.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", content = "payload", rename_all = "kebab-case")]
#[allow(clippy::large_enum_variant)]
pub enum BackendEvent {
    /// Emitted once after logging is initialised and state is managed.
    #[serde(rename_all = "camelCase")]
    BackendReady {
        started_at: String,
        version: String,
        log_dir: String,
        log_file_pattern: String,
    },

    /// Emitted after the Settings screen changes the log verbosity.
    #[serde(rename_all = "camelCase")]
    LogLevelChanged {
        previous: LogLevel,
        current: LogLevel,
        changed_at: String,
    },

    /// Emitted whenever the render endpoint list is re-enumerated.
    #[serde(rename_all = "camelCase")]
    DevicesChanged {
        /// `initial`, `notification` or `manual`.
        reason: &'static str,
        changed_at: String,
        snapshot: DeviceSnapshot,
    },

    /// Emitted when the user's output selection changes or is cleared because
    /// an endpoint disappeared.
    #[serde(rename_all = "camelCase")]
    OutputSelectionChanged {
        selection: OutputSelection,
        warnings: Vec<String>,
        changed_at: String,
    },

    /// Throttled live statistics for the audio engine (around 30 per second).
    #[serde(rename_all = "camelCase")]
    AudioStats { status: AudioStatus },

    /// One output stream failed while the session was running. The other
    /// output keeps rendering.
    #[serde(rename_all = "camelCase")]
    OutputFailed {
        /// `"a"` or `"b"`.
        output: String,
        endpoint_id: String,
        endpoint_name: String,
        reason: String,
        failed_at: String,
    },

    /// The capture source of a sharing session ended (or was stopped by the
    /// runtime feedback guard).
    #[serde(rename_all = "camelCase")]
    SourceEnded {
        source: String,
        reason: String,
        ended_at: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_with_type_and_payload() {
        let evt = BackendEvent::LogLevelChanged {
            previous: LogLevel::Info,
            current: LogLevel::Debug,
            changed_at: "2026-12-20T19:00:00Z".into(),
        };
        let json = serde_json::to_value(&evt).expect("serializable");
        assert_eq!(json["type"], "log-level-changed");
        assert_eq!(json["payload"]["previous"], "info");
        assert_eq!(json["payload"]["current"], "debug");
        assert_eq!(json["payload"]["changedAt"], "2026-12-20T19:00:00Z");
    }

    #[test]
    fn backend_ready_uses_camel_case_fields() {
        let evt = BackendEvent::BackendReady {
            started_at: "2026-12-20T19:00:00Z".into(),
            version: "0.1.0".into(),
            log_dir: "C:\\logs".into(),
            log_file_pattern: "duosound.YYYY-MM-DD.log".into(),
        };
        let json = serde_json::to_value(&evt).expect("serializable");
        assert_eq!(json["type"], "backend-ready");
        assert_eq!(json["payload"]["logFilePattern"], "duosound.YYYY-MM-DD.log");
    }
}
