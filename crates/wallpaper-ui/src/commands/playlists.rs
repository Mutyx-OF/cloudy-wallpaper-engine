//! Playlist commands: CRUD, membership and ordering.

use serde::Deserialize;
use tauri::{AppHandle, Emitter, State};
use wallpaper_playlists::{Playlist, RepeatMode};

use crate::commands::CommandError;
use crate::state::AppState;

const PLAYLISTS_CHANGED: &str = "playlists-changed";

fn emit_changed(app: &AppHandle) {
    if let Err(err) = app.emit(PLAYLISTS_CHANGED, ()) {
        tracing::debug!(%err, "failed to emit playlists-changed");
    }
}

#[tauri::command]
pub fn list_playlists(state: State<'_, AppState>) -> Vec<Playlist> {
    state
        .playlists
        .lock()
        .expect("playlists lock poisoned")
        .all()
        .to_vec()
}

#[tauri::command]
pub fn create_playlist(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
) -> Result<Playlist, CommandError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(CommandError::new("playlist name cannot be empty"));
    }
    let playlist = {
        let mut store = state.playlists.lock().expect("playlists lock poisoned");
        let playlist = store.create(name).clone();
        store.save()?;
        playlist
    };
    emit_changed(&app);
    Ok(playlist)
}

#[tauri::command]
pub fn rename_playlist(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    name: String,
) -> Result<(), CommandError> {
    {
        let mut store = state.playlists.lock().expect("playlists lock poisoned");
        store.rename(&id, &name)?;
        store.save()?;
    }
    emit_changed(&app);
    Ok(())
}

#[tauri::command]
pub fn delete_playlist(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<(), CommandError> {
    {
        let mut store = state.playlists.lock().expect("playlists lock poisoned");
        store.delete(&id)?;
        store.save()?;
    }
    emit_changed(&app);
    Ok(())
}

#[tauri::command]
pub fn playlist_add_wallpaper(
    app: AppHandle,
    state: State<'_, AppState>,
    playlist_id: String,
    wallpaper_id: String,
    index: Option<usize>,
) -> Result<Playlist, CommandError> {
    // Validate the wallpaper exists before it enters a playlist.
    {
        let library = state.library.lock().expect("library lock poisoned");
        if library.get(&wallpaper_id).is_none() {
            return Err(CommandError::new("wallpaper not found in library"));
        }
    }
    let playlist = {
        let mut store = state.playlists.lock().expect("playlists lock poisoned");
        let playlist = store.get_mut(&playlist_id)?;
        playlist.add(wallpaper_id, index);
        let snapshot = playlist.clone();
        store.save()?;
        snapshot
    };
    emit_changed(&app);
    Ok(playlist)
}

#[tauri::command]
pub fn playlist_remove_wallpaper(
    app: AppHandle,
    state: State<'_, AppState>,
    playlist_id: String,
    wallpaper_id: String,
) -> Result<Playlist, CommandError> {
    let playlist = {
        let mut store = state.playlists.lock().expect("playlists lock poisoned");
        let playlist = store.get_mut(&playlist_id)?;
        playlist.remove(&wallpaper_id)?;
        let snapshot = playlist.clone();
        store.save()?;
        snapshot
    };
    emit_changed(&app);
    Ok(playlist)
}

#[tauri::command]
pub fn playlist_reorder(
    app: AppHandle,
    state: State<'_, AppState>,
    playlist_id: String,
    from: usize,
    to: usize,
) -> Result<Playlist, CommandError> {
    let playlist = {
        let mut store = state.playlists.lock().expect("playlists lock poisoned");
        let playlist = store.get_mut(&playlist_id)?;
        playlist.reorder(from, to)?;
        let snapshot = playlist.clone();
        store.save()?;
        snapshot
    };
    emit_changed(&app);
    Ok(playlist)
}

/// Settings that can be edited on a playlist in one call.
#[derive(Debug, Clone, Deserialize)]
pub struct PlaylistUpdate {
    pub name: Option<String>,
    pub interval_secs: Option<u64>,
    pub shuffle: Option<bool>,
    pub repeat: Option<RepeatMode>,
}

#[tauri::command]
pub fn update_playlist(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    update: PlaylistUpdate,
) -> Result<Playlist, CommandError> {
    let playlist = {
        let mut store = state.playlists.lock().expect("playlists lock poisoned");
        let playlist = store.get_mut(&id)?;
        if let Some(name) = update.name {
            let name = name.trim();
            if name.is_empty() {
                return Err(CommandError::new("playlist name cannot be empty"));
            }
            playlist.name = name.to_string();
        }
        if let Some(interval) = update.interval_secs {
            playlist.set_interval(interval);
        }
        if let Some(shuffle) = update.shuffle {
            playlist.shuffle = shuffle;
        }
        if let Some(repeat) = update.repeat {
            playlist.repeat = repeat;
        }
        let snapshot = playlist.clone();
        store.save()?;
        snapshot
    };
    emit_changed(&app);
    Ok(playlist)
}

#[cfg(test)]
mod tests {
    use super::*;
    use wallpaper_playlists::Playlist as P;

    #[test]
    fn update_shape_deserializes_from_frontend_json() {
        let json = r#"{"interval_secs": 600, "shuffle": true, "repeat": "all"}"#;
        let update: PlaylistUpdate = serde_json::from_str(json).unwrap();
        assert_eq!(update.interval_secs, Some(600));
        assert_eq!(update.shuffle, Some(true));
        assert_eq!(update.repeat, Some(RepeatMode::All));
        assert!(update.name.is_none());
    }

    #[test]
    fn playlists_serialize_with_stable_fields() {
        let playlist = P::new("Test");
        let json = serde_json::to_value(&playlist).unwrap();
        for field in [
            "id",
            "name",
            "wallpapers",
            "interval_secs",
            "shuffle",
            "repeat",
        ] {
            assert!(json.get(field).is_some(), "missing field {field}");
        }
    }
}
