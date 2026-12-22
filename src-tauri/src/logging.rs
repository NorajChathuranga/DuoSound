use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tracing_appender::non_blocking::WorkerGuard;
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::filter::EnvFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::reload;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::Registry;

use crate::error::AppError;

/// Log verbosity selectable from the Settings screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Error,
    Warn,
    Info,
    Debug,
    Trace,
}

impl LogLevel {
    pub const ALL: [LogLevel; 5] = [
        LogLevel::Error,
        LogLevel::Warn,
        LogLevel::Info,
        LogLevel::Debug,
        LogLevel::Trace,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            LogLevel::Error => "error",
            LogLevel::Warn => "warn",
            LogLevel::Info => "info",
            LogLevel::Debug => "debug",
            LogLevel::Trace => "trace",
        }
    }

    /// Parses user input coming from the frontend. Validation happens here, in Rust.
    pub fn parse(input: &str) -> Result<Self, AppError> {
        match input.trim().to_ascii_lowercase().as_str() {
            "error" => Ok(LogLevel::Error),
            "warn" => Ok(LogLevel::Warn),
            "info" => Ok(LogLevel::Info),
            "debug" => Ok(LogLevel::Debug),
            "trace" => Ok(LogLevel::Trace),
            _ => Err(AppError::InvalidLogLevel(input.to_string())),
        }
    }

    /// Filter for the `duosound_lib` crate at the chosen level, with noisy dependencies
    /// kept at `warn` so the log file stays readable.
    pub fn to_filter(self) -> Result<EnvFilter, AppError> {
        let directives = format!("warn,{}={}", env!("CARGO_CRATE_NAME"), self.as_str());
        EnvFilter::try_new(&directives).map_err(|e| AppError::LogFilter(e.to_string()))
    }
}

/// Handle to the live log filter and log file location.
pub struct LogControl {
    reload_handle: reload::Handle<EnvFilter, Registry>,
    level: Mutex<LogLevel>,
    log_dir: PathBuf,
    file_pattern: String,
}

impl LogControl {
    pub fn level(&self) -> LogLevel {
        self.level.lock().map(|g| *g).unwrap_or(LogLevel::Info)
    }

    pub fn log_dir(&self) -> &Path {
        &self.log_dir
    }

    pub fn file_pattern(&self) -> &str {
        &self.file_pattern
    }

    /// Applies a new level to the live subscriber. Returns the previous level.
    pub fn set_level(&self, level: LogLevel) -> Result<LogLevel, AppError> {
        let mut current = self
            .level
            .lock()
            .map_err(|_| AppError::LogFilter("log level lock poisoned".into()))?;
        let previous = *current;
        self.reload_handle
            .reload(level.to_filter()?)
            .map_err(|e| AppError::LogFilter(e.to_string()))?;
        *current = level;
        Ok(previous)
    }
}

/// Initialises console + non-blocking daily rolling file logging.
///
/// The returned `WorkerGuard` must be kept alive for the lifetime of the process so
/// buffered log lines are flushed by the background writer thread.
pub fn init_logging(
    log_dir: &Path,
    level: LogLevel,
) -> Result<(LogControl, WorkerGuard), AppError> {
    std::fs::create_dir_all(log_dir)?;

    let file_appender = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix("duosound")
        .filename_suffix("log")
        .build(log_dir)
        .map_err(|e| AppError::LoggingInit(e.to_string()))?;
    let (non_blocking, guard) = tracing_appender::non_blocking(file_appender);

    let (filter_layer, reload_handle) = reload::Layer::new(level.to_filter()?);

    let console_layer = tracing_subscriber::fmt::layer()
        .with_writer(std::io::stderr)
        .with_ansi(true)
        .with_target(true);

    let file_layer = tracing_subscriber::fmt::layer()
        .with_writer(non_blocking)
        .with_ansi(false)
        .with_target(true)
        .with_file(false)
        .with_line_number(false);

    tracing_subscriber::registry()
        .with(filter_layer)
        .with(console_layer)
        .with(file_layer)
        .try_init()
        .map_err(|e| AppError::LoggingInit(e.to_string()))?;

    let control = LogControl {
        reload_handle,
        level: Mutex::new(level),
        log_dir: log_dir.to_path_buf(),
        // tracing-appender names daily files `<prefix>.<YYYY-MM-DD>.<suffix>`.
        file_pattern: "duosound.YYYY-MM-DD.log".to_string(),
    };
    Ok((control, guard))
}

/// UTC timestamp used in events and status payloads.
pub fn now_iso8601() -> String {
    Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_levels_case_insensitively() {
        assert_eq!(LogLevel::parse("INFO").unwrap(), LogLevel::Info);
        assert_eq!(LogLevel::parse(" debug ").unwrap(), LogLevel::Debug);
        assert_eq!(LogLevel::parse("warn").unwrap(), LogLevel::Warn);
        assert_eq!(LogLevel::parse("error").unwrap(), LogLevel::Error);
        assert_eq!(LogLevel::parse("trace").unwrap(), LogLevel::Trace);
    }

    #[test]
    fn rejects_unknown_levels_with_structured_error() {
        let err = LogLevel::parse("verbose").unwrap_err();
        assert_eq!(err.code(), "invalid_log_level");
    }

    #[test]
    fn builds_valid_filters_for_every_level() {
        for level in LogLevel::ALL {
            let filter = level.to_filter().expect("valid filter");
            let rendered = filter.to_string();
            assert!(
                rendered.contains(&format!("duosound_lib={}", level.as_str())),
                "unexpected filter: {rendered}"
            );
        }
    }
}
