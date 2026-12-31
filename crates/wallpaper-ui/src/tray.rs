//! System tray icon and context menu.
//!
//! The tray keeps Cloudy reachable while the settings window is hidden and
//! exposes the engine controls the spec requires. The window never owns the
//! engine: hiding the window keeps the wallpaper running.

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager};

use crate::commands::{self, PlaybackAction};
use crate::state::AppState;

/// Ids used by the tray menu.
mod ids {
    pub const OPEN: &str = "open";
    pub const PAUSE: &str = "pause";
    pub const RESUME: &str = "resume";
    pub const NEXT: &str = "next";
    pub const SETTINGS: &str = "settings";
    pub const EXIT: &str = "exit";
}

/// Build and install the tray icon. Called once during setup.
pub fn setup(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, ids::OPEN, "Open Cloudy", true, None::<&str>)?;
    let pause = MenuItem::with_id(app, ids::PAUSE, "Pause wallpaper", true, None::<&str>)?;
    let resume = MenuItem::with_id(app, ids::RESUME, "Resume wallpaper", true, None::<&str>)?;
    let next = MenuItem::with_id(app, ids::NEXT, "Next wallpaper", true, None::<&str>)?;
    let settings = MenuItem::with_id(app, ids::SETTINGS, "Settings", true, None::<&str>)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let exit = MenuItem::with_id(app, ids::EXIT, "Exit", true, None::<&str>)?;

    let menu = Menu::with_items(
        app,
        &[&open, &pause, &resume, &next, &settings, &separator, &exit],
    )?;

    let icon = app
        .default_window_icon()
        .cloned()
        .expect("window icon must be bundled");

    TrayIconBuilder::with_id("cloudy-tray")
        .icon(icon)
        .tooltip("Cloudy Wallpaper Engine")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(on_menu_event)
        .on_tray_icon_event(on_tray_event)
        .build(app)?;

    tracing::debug!("system tray installed");
    Ok(())
}

fn on_menu_event(app: &AppHandle, event: tauri::menu::MenuEvent) {
    match event.id.as_ref() {
        ids::OPEN => show_main_window(app),
        ids::SETTINGS => {
            show_main_window(app);
            let _ = app.emit("navigate", "settings");
        }
        ids::PAUSE => run_playback(app, PlaybackAction::Pause),
        ids::RESUME => run_playback(app, PlaybackAction::Play),
        ids::NEXT => next_wallpaper(app),
        ids::EXIT => {
            tracing::info!("exit requested from tray");
            // Release renderers (video sessions, host windows) before exit.
            let state = app.state::<AppState>();
            if let Ok(mut host) = state.host.lock() {
                if let Err(err) = host.stop_all() {
                    tracing::warn!(%err, "renderer cleanup on exit failed");
                }
            }
            app.exit(0);
        }
        _ => {}
    }
}

/// "Next wallpaper": advance the active playlist if one is rotating,
/// otherwise step to the next entry in the library.
fn next_wallpaper(app: &AppHandle) {
    let state = app.state::<AppState>();

    let rotating = state
        .rotation
        .lock()
        .map(|r| r.is_active())
        .unwrap_or(false);
    if rotating {
        match commands::rotation_next(app.clone(), state) {
            Ok(status) => tracing::debug!(?status, "advanced rotation from tray"),
            Err(err) => tracing::warn!(%err, "tray next wallpaper failed"),
        }
        return;
    }

    // No rotation: walk the library in date order after the active one.
    let current = state.engine.playback().1;
    let next = {
        let library = state.library.lock().expect("library lock poisoned");
        let mut entries = library.recent(usize::MAX);
        entries.reverse(); // oldest → newest
        let pos = current
            .as_ref()
            .and_then(|id| entries.iter().position(|e| &e.id == id));
        match pos {
            Some(i) => entries.get(i + 1).or_else(|| entries.first()),
            None => entries.first(),
        }
        .map(|e| e.id.clone())
    };

    if let Some(id) = next {
        // Apply on a worker thread: converting an HEVC video can take a while
        // and must not block the tray message loop.
        let app = app.clone();
        std::thread::spawn(move || {
            let state = app.state::<AppState>();
            match commands::apply_wallpaper_inner(&app, &state, &id, None) {
                Ok(()) => tracing::debug!("applied next library wallpaper from tray"),
                Err(err) => tracing::warn!(%err, "tray next wallpaper failed"),
            }
        });
    }
}

fn run_playback(app: &AppHandle, action: PlaybackAction) {
    let state = app.state::<AppState>();
    match commands::set_playback(state, action) {
        Ok(snapshot) => tracing::debug!(?snapshot, "playback changed from tray"),
        Err(err) => tracing::warn!(%err, "playback change from tray failed"),
    }
}

fn on_tray_event(tray: &tauri::tray::TrayIcon, event: TrayIconEvent) {
    // Double-clicking the tray icon opens the main window, matching Windows
    // conventions for notification-area icons.
    if let TrayIconEvent::DoubleClick {
        button: tauri::tray::MouseButton::Left,
        ..
    } = event
    {
        show_main_window(tray.app_handle());
    }
}

fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}
