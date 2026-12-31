//! Cloudy Wallpaper Engine — Tauri application entry.
//!
//! The frontend (React) only ever sees typed commands and events; everything
//! engine-, library- or platform-specific lives behind them.

mod commands;
mod discover;
mod logging;
mod policy;
mod rotation;
mod state;
mod transcode;
mod tray;

use tauri::{Emitter, Manager};
use wallpaper_core::EngineStatus;

pub use state::{AppPaths, AppState};

pub fn run() {
    logging::init();
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "Cloudy is starting");

    tauri::Builder::default()
        .setup(|app| {
            let state = AppState::load();
            state.engine.set_status(EngineStatus::Starting);

            // Forward engine events to the webview until the process ends.
            let event_forwarder = app.handle().clone();
            let mut rx = state.engine.subscribe();
            std::thread::spawn(move || {
                while let Ok(event) = rx.blocking_recv() {
                    if let Err(err) = event_forwarder.emit("engine-event", &event) {
                        tracing::debug!(%err, "engine event dropped");
                    }
                }
            });

            // Monitor topology watcher. Windows only signals display changes
            // through the message queue, so we poll the cheap display API
            // instead of running a hidden message loop (see TODO.md for the
            // WM_DISPLAYCHANGE follow-up).
            let monitor_watcher = app.handle().clone();
            std::thread::spawn(move || {
                let mut last: Vec<String> = Vec::new();
                loop {
                    let now: Vec<String> = windows_platform::enumerate_monitors()
                        .map(|list| list.iter().map(|m| m.id.clone()).collect())
                        .unwrap_or_default();
                    if !now.is_empty() && now != last {
                        if !last.is_empty() {
                            if let Some(state) = monitor_watcher.try_state::<AppState>() {
                                state.engine.notify_monitors_changed();
                            }
                        }
                        last = now;
                    }
                    std::thread::sleep(std::time::Duration::from_secs(3));
                }
            });

            app.manage(state);

            // Playlist rotation tick loop (Phase 4).
            rotation::spawn(app.handle().clone());

            // Resource policy loop: pause on fullscreen/battery/minimized.
            policy::spawn(app.handle().clone());

            tray::setup(app.handle())?;

            // Honour "start minimized" (used with launch-on-startup).
            let start_minimized = app
                .state::<AppState>()
                .settings
                .lock()
                .map(|s| s.general.start_minimized)
                .unwrap_or(false);
            if start_minimized {
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.hide();
                }
            }

            app.state::<AppState>()
                .engine
                .set_status(EngineStatus::Running);
            tracing::info!("Cloudy is running");
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() != "main" {
                return;
            }
            match event {
                tauri::WindowEvent::CloseRequested { api, .. } => {
                    // Closing the window must not stop the engine: park in the
                    // tray unless the user disabled that behaviour.
                    let to_tray = window
                        .state::<AppState>()
                        .settings
                        .lock()
                        .map(|s| s.general.minimize_to_tray)
                        .unwrap_or(true);
                    if to_tray {
                        api.prevent_close();
                        let _ = window.hide();
                        tracing::debug!("window hidden to tray; engine keeps running");
                    }
                }
                _ => {}
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_app_info,
            commands::get_dashboard,
            commands::get_settings,
            commands::save_settings,
            commands::list_wallpapers,
            commands::import_wallpapers,
            commands::pick_wallpapers,
            commands::delete_wallpaper,
            commands::toggle_favorite,
            commands::rename_wallpaper,
            commands::get_wallpaper_preview,
            commands::reveal_in_explorer,
            commands::prune_missing,
            commands::refresh_thumbnails,
            commands::get_storage_usage,
            commands::clear_thumbnail_cache,
            commands::list_monitors,
            commands::apply_wallpaper,
            commands::clear_wallpapers,
            commands::get_playback,
            commands::set_playback,
            commands::set_volume,
            commands::set_muted,
            commands::set_playback_rate,
            commands::set_video_fps,
            commands::list_playlists,
            commands::create_playlist,
            commands::rename_playlist,
            commands::delete_playlist,
            commands::playlist_add_wallpaper,
            commands::playlist_remove_wallpaper,
            commands::playlist_reorder,
            commands::update_playlist,
            commands::start_rotation,
            commands::stop_rotation,
            commands::get_rotation,
            commands::rotation_next,
            commands::discover_catalog,
            commands::discover_download,
            commands::discover_download_options,
            commands::discover_search,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Cloudy Wallpaper Engine");
}
