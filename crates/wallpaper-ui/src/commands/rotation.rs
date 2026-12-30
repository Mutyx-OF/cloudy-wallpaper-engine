//! Rotation commands: start/stop/advance the playlist scheduler.

use tauri::{AppHandle, State};

use crate::commands::CommandError;
use crate::rotation::{self, RotationStatus};
use crate::state::AppState;

/// Start rotating a playlist (applies its first wallpaper immediately).
///
/// `monitor = None` rotates every connected display together.
#[tauri::command]
pub fn start_rotation(
    app: AppHandle,
    playlist_id: String,
    monitor: Option<String>,
) -> Result<RotationStatus, CommandError> {
    rotation::start(&app, &playlist_id, monitor)
}

/// Stop rotating. The current wallpaper stays applied.
#[tauri::command]
pub fn stop_rotation(app: AppHandle) -> RotationStatus {
    rotation::stop(&app)
}

/// Current scheduler snapshot (countdown, active playlist, current item).
#[tauri::command]
pub fn get_rotation(state: State<'_, AppState>) -> RotationStatus {
    rotation::status(&state)
}

/// Jump to the next wallpaper now, keeping the schedule armed. Used by the
/// "Next wallpaper" tray item and the UI's skip button.
#[tauri::command]
pub fn rotation_next(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<RotationStatus, CommandError> {
    let (playlist_id, monitor) = {
        let rot = state.rotation.lock().expect("rotation lock poisoned");
        (
            rot.playlist_id
                .clone()
                .ok_or_else(|| CommandError::new("no playlist is currently rotating"))?,
            rot.monitor.clone(),
        )
    };
    rotation::advance_due(&app, &state, &playlist_id, monitor.as_deref())?;
    Ok(rotation::status(&state))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotation_status_shape_is_stable() {
        let state = AppState::load();
        let json = serde_json::to_value(rotation::status(&state)).unwrap();
        for key in [
            "active",
            "playlist_id",
            "current_title",
            "next_in_secs",
            "interval_secs",
        ] {
            assert!(json.get(key).is_some(), "missing field: {key}");
        }
    }

    #[test]
    fn get_rotation_works_without_state_managed_by_tauri() {
        // `rotation::status` only borrows AppState, so it works standalone.
        let state = AppState::load();
        assert!(!rotation::status(&state).active);
    }
}
