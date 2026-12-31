//! Engine commands: applying wallpapers, playback control, volume/mute.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State};

use wallpaper_core::{ActiveWallpaper, EngineStatus, PlaybackState, WallpaperKind};
use wallpaper_renderer::ApplyRequest;

use crate::commands::CommandError;
use crate::state::AppState;

/// Playback snapshot returned to the frontend.
#[derive(Debug, Clone, Serialize)]
pub struct PlaybackSnapshot {
    pub state: PlaybackState,
    pub volume: u8,
    pub muted: bool,
    /// Video playback speed multiplier (1.0 = normal).
    pub rate: f64,
    /// Video smoothness cap in FPS; 0 = every source frame.
    pub fps: u32,
    pub wallpaper_id: Option<String>,
}

/// Apply a wallpaper to one monitor (`None` = every monitor).
///
/// Static wallpapers go through `IDesktopWallpaper`; rendered kinds (video,
/// animated) go through the renderer host. Runs on a worker thread so an
/// HEVC conversion does not block the window.
#[tauri::command]
pub async fn apply_wallpaper(
    app: AppHandle,
    id: String,
    monitor: Option<String>,
) -> Result<(), CommandError> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        apply_wallpaper_inner(&app, &state, &id, monitor.as_deref())
    })
    .await
    .map_err(|err| CommandError::new(format!("apply failed: {err}")))?
}

/// Playable path for a video: HEVC files are converted once to H.264 because
/// Windows cannot decode HEVC without the Microsoft Store extension.
fn prepare_video_path(
    app: &AppHandle,
    state: &AppState,
    path: &Path,
) -> Result<PathBuf, CommandError> {
    if !crate::transcode::needs_conversion(path) {
        return Ok(path.to_path_buf());
    }
    let resource_dir = app.path().resource_dir().ok();
    let ffmpeg = crate::transcode::find_ffmpeg(resource_dir.as_deref()).ok_or_else(|| {
        CommandError::new(
            "This video uses HEVC (H.265), which Windows cannot play. \
             The bundled converter is missing; reinstall Cloudy Wallpaper Engine.",
        )
    })?;

    let _guard = state
        .transcode_lock
        .lock()
        .expect("transcode lock poisoned");
    tracing::info!(path = %path.display(), "converting HEVC video to H.264 for playback");
    let _ = app.emit("video-converting", ());
    let cache_dir = state.paths.data_dir.join("converted");
    crate::transcode::prepare(path, &cache_dir, &ffmpeg).map_err(CommandError::new)
}

/// Shared implementation so the rotation scheduler can apply wallpapers
/// exactly like the user-facing command does.
pub(crate) fn apply_wallpaper_inner(
    app: &AppHandle,
    state: &AppState,
    id: &str,
    monitor: Option<&str>,
) -> Result<(), CommandError> {
    let (entry, settings) = {
        let library = state.library.lock().expect("library lock poisoned");
        let entry = library
            .get(id)
            .cloned()
            .ok_or_else(|| CommandError::new("wallpaper not found in library"))?;
        let settings = state
            .settings
            .lock()
            .expect("settings lock poisoned")
            .clone();
        (entry, settings)
    };

    if !entry.path.exists() {
        return Err(CommandError::new(format!(
            "wallpaper file is missing: {}",
            entry.path.display()
        )));
    }

    // Videos that Windows cannot decode are converted to H.264 first; the
    // playable file is the original for every other wallpaper.
    let play_path = if entry.kind == WallpaperKind::Video {
        prepare_video_path(app, state, &entry.path)?
    } else {
        entry.path.clone()
    };

    // Targets: the chosen monitor, or every connected monitor.
    let monitors = windows_platform::enumerate_monitors()
        .map_err(|err| CommandError::new(format!("could not detect monitors: {err}")))?;
    let targets: Vec<String> = match monitor {
        Some(id) => {
            if !monitors.iter().any(|m| m.id == id) {
                return Err(CommandError::new(format!("unknown monitor: {id}")));
            }
            vec![id.to_string()]
        }
        None => monitors.iter().map(|m| m.id.clone()).collect(),
    };

    let request_for = |monitor: &str| ApplyRequest {
        wallpaper_id: entry.id.clone(),
        kind: entry.kind,
        path: play_path.clone(),
        monitor: Some(monitor.to_string()),
        position: settings.wallpaper.default_position,
        volume: settings.wallpaper.default_volume,
        muted: false,
        loop_playback: settings.wallpaper.default_loop,
    };

    let mut host = state.host.lock().expect("host lock poisoned");
    host.set_playback_rate(settings.wallpaper.video_playback_rate)?;
    host.set_fps_cap(fps_cap_from_setting(settings.wallpaper.video_fps))?;
    for monitor in &targets {
        // Apply first: if a backend fails, earlier monitors keep their
        // wallpaper and the error reaches the user instead of vanishing.
        host.apply(&request_for(monitor))?;
        state.engine.set_active(
            monitor.clone(),
            ActiveWallpaper {
                wallpaper_id: entry.id.clone(),
                title: entry.title.clone(),
                kind: entry.kind,
            },
        );
    }
    drop(host);

    state.engine.set_status(EngineStatus::Running);
    state
        .engine
        .set_playback(entry.id.clone(), PlaybackState::Playing);
    tracing::info!(
        wallpaper = %entry.title,
        kind = entry.kind.label(),
        monitors = targets.len(),
        "wallpaper applied"
    );
    let _ = app; // room for future event emission; keeps signature stable
    Ok(())
}

/// Stop everything and restore the original static wallpapers.
#[tauri::command]
pub fn clear_wallpapers(state: State<'_, AppState>) -> Result<(), CommandError> {
    {
        let mut host = state.host.lock().expect("host lock poisoned");
        host.stop_all()?;
    }
    for (monitor, _) in state.engine.active_wallpapers() {
        state.engine.clear_active(&monitor);
    }
    state.engine.set_status(EngineStatus::Running);
    tracing::info!("all wallpapers cleared; originals restored");
    Ok(())
}

/// Current playback snapshot.
#[tauri::command]
pub fn get_playback(state: State<'_, AppState>) -> PlaybackSnapshot {
    let (playback, wallpaper_id) = state.engine.playback();
    let host = state.host.lock().expect("host lock poisoned");
    PlaybackSnapshot {
        state: playback,
        volume: host.volume(),
        muted: host.is_muted(),
        rate: host.playback_rate(),
        fps: host.fps_cap().unwrap_or(0),
        wallpaper_id,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackAction {
    Play,
    Pause,
    Stop,
}

/// Play/pause/stop the rendered wallpaper on every monitor.
#[tauri::command]
pub fn set_playback(
    state: State<'_, AppState>,
    action: PlaybackAction,
) -> Result<PlaybackSnapshot, CommandError> {
    let wallpaper_id = state.engine.playback().1;
    {
        let mut host = state.host.lock().expect("host lock poisoned");
        match action {
            PlaybackAction::Play => host.resume_all()?,
            PlaybackAction::Pause => host.pause_all()?,
            PlaybackAction::Stop => host.stop_all()?,
        }
    }

    let playback_state = match action {
        PlaybackAction::Play => PlaybackState::Playing,
        PlaybackAction::Pause => PlaybackState::Paused,
        PlaybackAction::Stop => PlaybackState::Stopped,
    };
    if let Some(id) = wallpaper_id.clone() {
        if action != PlaybackAction::Stop {
            state.engine.set_playback(id, playback_state);
        }
    }

    Ok(get_playback(state))
}

/// Set output volume (0..=100).
#[tauri::command]
pub fn set_volume(
    state: State<'_, AppState>,
    volume: u8,
) -> Result<PlaybackSnapshot, CommandError> {
    state
        .host
        .lock()
        .expect("host lock poisoned")
        .set_volume(volume)?;
    Ok(get_playback(state))
}

/// Mute or unmute.
#[tauri::command]
pub fn set_muted(
    state: State<'_, AppState>,
    muted: bool,
) -> Result<PlaybackSnapshot, CommandError> {
    state
        .host
        .lock()
        .expect("host lock poisoned")
        .set_muted(muted)?;
    Ok(get_playback(state))
}

/// Set video playback speed (0.25..=4.0). Applies live to every renderer.
#[tauri::command]
pub fn set_playback_rate(
    state: State<'_, AppState>,
    rate: f64,
) -> Result<PlaybackSnapshot, CommandError> {
    if !rate.is_finite() || !(0.25..=4.0).contains(&rate) {
        return Err(CommandError::new(
            "playback speed must be between 0.25 and 4.0",
        ));
    }
    state
        .host
        .lock()
        .expect("host lock poisoned")
        .set_playback_rate(rate)?;
    tracing::info!(rate, "video playback speed changed");
    Ok(get_playback(state))
}

fn fps_cap_from_setting(fps: u32) -> Option<u32> {
    if fps == 0 {
        None
    } else {
        Some(fps.clamp(15, 240))
    }
}

/// Set the video smoothness cap in frames per second. `0` = show every
/// frame of the source. Applies live to every renderer.
#[tauri::command]
pub fn set_video_fps(state: State<'_, AppState>, fps: u32) -> Result<PlaybackSnapshot, CommandError> {
    if fps != 0 && !(15..=240).contains(&fps) {
        return Err(CommandError::new(
            "FPS must be 0 (source) or between 15 and 240",
        ));
    }
    state
        .host
        .lock()
        .expect("host lock poisoned")
        .set_fps_cap(fps_cap_from_setting(fps))?;
    tracing::info!(fps, "video smoothness changed");
    Ok(get_playback(state))
}

/// Helper used by tests and the tray menu: which kind is live on a monitor.
#[allow(dead_code)]
fn kind_label(kind: WallpaperKind) -> &'static str {
    kind.label()
}

#[cfg(test)]
mod tests {
    use super::*;
    use wallpaper_library::WallpaperEntry;

    #[test]
    fn playback_action_serializes_snake_case() {
        assert_eq!(
            serde_json::to_value(PlaybackAction::Pause).unwrap(),
            "pause"
        );
        assert_eq!(serde_json::to_value(PlaybackAction::Play).unwrap(), "play");
    }

    #[test]
    fn entry_defaults_serialize() {
        // WallpaperEntry is part of every command response; keep it stable.
        let json = serde_json::to_value(WallpaperEntry {
            id: "w".into(),
            title: "T".into(),
            path: std::path::PathBuf::from("x.png"),
            kind: WallpaperKind::Static,
            category: "Image".into(),
            added_at: chrono::Utc::now(),
            favorite: false,
            width: None,
            height: None,
            file_size: 0,
            thumbnail: None,
            missing: false,
        })
        .unwrap();
        assert_eq!(json["id"], "w");
        assert_eq!(json["kind"], "static");
    }
}
