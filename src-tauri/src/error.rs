use serde::ser::SerializeStruct;
use serde::{Serialize, Serializer};

use crate::audio::devices::EndpointState;

/// Structured application error returned by Tauri commands.
///
/// Serialized to the frontend as `{ "code": "...", "message": "..." }` so the UI can
/// show actionable messages without parsing error strings.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("invalid log level '{0}' (expected one of: error, warn, info, debug, trace)")]
    InvalidLogLevel(String),

    #[error("failed to update log filter: {0}")]
    LogFilter(String),

    #[error("failed to initialise logging: {0}")]
    LoggingInit(String),

    #[error("failed to emit backend event: {0}")]
    EventEmit(String),

    #[error("audio device enumeration is unavailable: {0}")]
    AudioUnavailable(String),

    #[error("no render endpoint with id '{0}'")]
    DeviceNotFound(String),

    #[error("endpoint '{id}' is {state:?}; choose an active endpoint")]
    DeviceNotActive { id: String, state: EndpointState },

    #[error("the same endpoint cannot be used for both outputs")]
    SameEndpointSelected,

    #[error(
        "both outputs belong to the same physical device ('{0}'); choose two different devices"
    )]
    SameDeviceProfiles(String),

    #[error(
        "endpoint '{name}' is a Bluetooth Hands-Free (HFP) profile: low-quality mono with extra delay. Choose its Stereo (A2DP) profile instead."
    )]
    HandsFreeNotSupported { id: String, name: String },

    #[error("invalid audio request: {0}")]
    InvalidAudioRequest(String),

    #[error("audio engine error: {0}")]
    AudioEngine(String),

    #[error("audio capture error: {0}")]
    Capture(String),

    #[error("feedback guard: {0}")]
    FeedbackGuard(String),

    #[error("an audio session is already running: {0}")]
    AlreadyRunning(String),

    #[error("audio source not found: {0}")]
    SourceNotFound(String),

    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
}

impl AppError {
    pub fn code(&self) -> &'static str {
        match self {
            AppError::InvalidLogLevel(_) => "invalid_log_level",
            AppError::LogFilter(_) => "log_filter",
            AppError::LoggingInit(_) => "logging_init",
            AppError::EventEmit(_) => "event_emit",
            AppError::AudioUnavailable(_) => "audio_unavailable",
            AppError::DeviceNotFound(_) => "device_not_found",
            AppError::DeviceNotActive { .. } => "device_not_active",
            AppError::SameEndpointSelected => "same_endpoint_selected",
            AppError::SameDeviceProfiles(_) => "same_device_profiles",
            AppError::HandsFreeNotSupported { .. } => "hands_free_not_supported",
            AppError::InvalidAudioRequest(_) => "invalid_audio_request",
            AppError::AudioEngine(_) => "audio_engine",
            AppError::Capture(_) => "capture",
            AppError::FeedbackGuard(_) => "feedback_guard",
            AppError::AlreadyRunning(_) => "already_running",
            AppError::SourceNotFound(_) => "source_not_found",
            AppError::Io(_) => "io",
        }
    }
}

impl Serialize for AppError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut state = serializer.serialize_struct("AppError", 2)?;
        state.serialize_field("code", self.code())?;
        state.serialize_field("message", &self.to_string())?;
        state.end()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_with_code_and_message() {
        let err = AppError::InvalidLogLevel("verbose".into());
        let json = serde_json::to_value(&err).expect("serializable");
        assert_eq!(json["code"], "invalid_log_level");
        assert!(json["message"]
            .as_str()
            .expect("message string")
            .contains("verbose"));
    }

    #[test]
    fn io_errors_keep_their_code() {
        let err = AppError::Io(std::io::Error::other("disk full"));
        assert_eq!(err.code(), "io");
        assert!(err.to_string().contains("disk full"));
    }

    #[test]
    fn audio_errors_have_stable_codes() {
        assert_eq!(
            AppError::DeviceNotFound("x".into()).code(),
            "device_not_found"
        );
        assert_eq!(
            AppError::SameEndpointSelected.code(),
            "same_endpoint_selected"
        );
        assert_eq!(
            AppError::FeedbackGuard("loopback equals output".into()).code(),
            "feedback_guard"
        );
        assert_eq!(
            AppError::HandsFreeNotSupported {
                id: "id".into(),
                name: "Headset".into()
            }
            .code(),
            "hands_free_not_supported"
        );
    }
}
