//! System tray icon and its menu.
//!
//! Menu items: **Open DuoSound**, **Start sharing**, **Stop sharing**, **Exit**.
//! "Start sharing" re-uses the source shared most recently (stored in the app
//! settings). When no source has been chosen yet, or the source can no longer
//! start, the main window is shown so the user sees the real state/error.

use std::sync::Arc;

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};

use crate::state::AppState;

pub const TRAY_ID: &str = "duosound-tray";

/// Show, unminimize and focus the main window.
pub fn show_main_window(app: &AppHandle) {
    match app.get_webview_window("main") {
        Some(window) => {
            let _ = window.show();
            let _ = window.unminimize();
            let _ = window.set_focus();
        }
        None => tracing::warn!("main window is not available"),
    }
}

/// Start sharing the most recently used source from the tray.
pub fn start_sharing_from_tray(app: &AppHandle) {
    let state = app.state::<AppState>();
    let Some(request) = state.last_source() else {
        tracing::info!(
            "tray: start sharing requested before any source was chosen; opening the window"
        );
        show_main_window(app);
        return;
    };
    let manager = Arc::clone(state.device_manager());
    let engine = Arc::clone(state.audio());
    let selection = state.selection();
    let app_for_task = app.clone();
    let spawned = std::thread::Builder::new()
        .name("duosound-tray-start".into())
        .spawn(move || {
            let Some(snapshot) = manager.snapshot() else {
                tracing::warn!("tray: start sharing requested before device enumeration finished");
                show_main_window(&app_for_task);
                return;
            };
            match engine.start_sharing(&snapshot, &selection, request) {
                Ok(_) => tracing::info!("tray: sharing started"),
                Err(error) => {
                    tracing::warn!(%error, "tray: sharing could not start");
                    show_main_window(&app_for_task);
                }
            }
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "tray: could not spawn the start-sharing task");
        show_main_window(app);
    }
}

/// Stop a running sharing session from the tray (leaves a test tone alone).
pub fn stop_sharing_from_tray(app: &AppHandle) {
    let state = app.state::<AppState>();
    let manager = Arc::clone(state.device_manager());
    let engine = Arc::clone(state.audio());
    let selection = state.selection();
    let spawned = std::thread::Builder::new()
        .name("duosound-tray-stop".into())
        .spawn(move || {
            let snapshot = manager.snapshot();
            let status = engine.stop_kind("sharing", snapshot.as_deref(), &selection);
            tracing::info!(running = status.running, "tray: stop sharing requested");
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "tray: could not spawn the stop-sharing task");
    }
}

/// Create the tray icon and its menu. Called once from `setup`.
pub fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open DuoSound", true, None::<&str>)?;
    let start = MenuItem::with_id(app, "start-sharing", "Start sharing", true, None::<&str>)?;
    let stop = MenuItem::with_id(app, "stop-sharing", "Stop sharing", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Exit", true, None::<&str>)?;
    let separator_one = PredefinedMenuItem::separator(app)?;
    let separator_two = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(
        app,
        &[&open, &separator_one, &start, &stop, &separator_two, &quit],
    )?;

    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip("DuoSound — audio sharing")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => show_main_window(app),
            "start-sharing" => start_sharing_from_tray(app),
            "stop-sharing" => stop_sharing_from_tray(app),
            "quit" => {
                tracing::info!("tray: exit requested");
                app.exit(0);
            }
            other => tracing::debug!(id = other, "tray: unhandled menu id"),
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    } else {
        tracing::warn!("tray: no default window icon is configured");
    }
    builder.build(app)?;
    tracing::info!("system tray icon created");
    Ok(())
}
