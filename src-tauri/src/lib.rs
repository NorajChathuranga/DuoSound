//! DuoSound Tauri backend library.
//!
//! Milestones 2–7 scope: typed commands/events, non-blocking file logging,
//! structured errors, live Windows render-endpoint management, the dual-output
//! shared-mode WASAPI engine with loopback sharing, per-output controls, tray
//! and persisted preferences.
//! Hardware evidence is tracked separately: every audio status is labelled
//! `UNVERIFIED` until a listener confirms playback by ear.

mod audio;
mod bluetooth;
mod commands;
mod error;
mod events;
mod gate;
mod logging;
mod settings;
mod state;
mod tray;

use std::sync::Arc;

use tauri::{Emitter, Manager};

use crate::audio::device_manager::DeviceManager;
use crate::audio::engine::AudioEngine;
use crate::events::{BackendEvent, BACKEND_EVENT_NAME};
use crate::logging::{init_logging, now_iso8601, LogLevel};
use crate::state::AppState;

pub fn run() {
    let app = tauri::Builder::default()
        .setup(|app| {
            let log_dir = app
                .path()
                .app_log_dir()
                .unwrap_or_else(|_| std::env::temp_dir().join("duosound-logs"));

            let (log_control, guard) = init_logging(&log_dir, LogLevel::Info)?;
            let log_dir_display = log_control.log_dir().display().to_string();
            let log_file_pattern = log_control.file_pattern().to_string();

            tracing::info!(
                version = env!("CARGO_PKG_VERSION"),
                log_dir = %log_dir_display,
                log_file_pattern = %log_file_pattern,
                "DuoSound backend starting (devices, audio engine, sharing, tray)"
            );

            let device_manager = Arc::new(DeviceManager::spawn(app.handle().clone()));
            let audio = Arc::new(AudioEngine::new(app.handle().clone()));
            let settings_path = settings::settings_path(app.handle());
            let state = AppState::new(
                log_control,
                guard,
                Arc::clone(&device_manager),
                audio,
                settings_path,
            );
            app.manage(state);

            // Reconcile the persisted output selection with the initial
            // snapshot and with every later device change.
            {
                let handle = app.handle().clone();
                device_manager.set_change_hook(move |snapshot| {
                    let state = handle.state::<AppState>();
                    state.reconcile_selection(&handle, snapshot);
                });
                if let Some(snapshot) = device_manager.snapshot() {
                    let state = app.state::<AppState>();
                    state.reconcile_selection(app.handle(), snapshot.as_ref());
                }
            }

            tray::build_tray(app.handle())?;

            // The main window is created hidden (`visible: false`) so a
            // minimized start never flashes on screen. Show it unless the
            // launch passes `--minimized` while the preference is enabled.
            let minimized_arg = std::env::args().any(|arg| arg == settings::MINIMIZED_FLAG);
            let start_minimized =
                minimized_arg && app.state::<AppState>().settings_snapshot().start_minimized;
            if let Some(window) = app.get_webview_window("main") {
                if start_minimized {
                    tracing::info!("started minimized to the system tray");
                } else {
                    if let Err(error) = window.show() {
                        tracing::warn!(%error, "could not show the main window on start");
                    }
                    let _ = window.set_focus();
                }
            }

            let ready = BackendEvent::BackendReady {
                started_at: now_iso8601(),
                version: env!("CARGO_PKG_VERSION").to_string(),
                log_dir: log_dir_display,
                log_file_pattern,
            };
            let state = app.state::<AppState>();
            state.record_event();
            app.emit(BACKEND_EVENT_NAME, &ready)?;
            tracing::info!(
                event = "backend-ready",
                events_emitted = state.events_emitted(),
                "backend ready event emitted"
            );

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_app_status,
            commands::get_gate_summary,
            commands::get_about_info,
            commands::get_audio_devices,
            commands::refresh_audio_devices,
            commands::set_output_selection,
            commands::get_audio_status,
            commands::get_available_audio_sources,
            commands::start_test_tone,
            commands::stop_test_tone,
            commands::start_audio_sharing,
            commands::stop_audio_sharing,
            commands::set_output_volume,
            commands::set_output_mute,
            commands::set_output_delay,
            commands::set_master_volume,
            commands::get_audio_diagnostics,
            commands::get_app_settings,
            commands::set_start_with_windows,
            commands::set_start_minimized,
            commands::set_auto_reconnect,
            commands::set_mute_leaking_outputs,
            commands::set_log_level,
        ])
        .build(tauri::generate_context!())
        .expect("error while building DuoSound");

    app.run(|handle, event| {
        if let tauri::RunEvent::Exit = event {
            handle.state::<AppState>().shutdown();
        }
    });
}
