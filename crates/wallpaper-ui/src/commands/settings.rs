//! Settings commands: read and persist application configuration.

use tauri::{AppHandle, Emitter, State};
use wallpaper_settings::Settings;

use crate::commands::CommandError;
use crate::state::AppState;

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> Settings {
    state
        .settings
        .lock()
        .expect("settings lock poisoned")
        .clone()
}

/// Persist settings after validation, then apply the side effects that must
/// happen immediately (startup registration).
#[tauri::command]
pub fn save_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    settings: Settings,
) -> Result<Settings, CommandError> {
    // Validate before touching disk so bad input never persists.
    let mut candidate = settings;
    candidate.validate();

    // Startup registration talks to the registry; do it before saving so a
    // registry failure is reported without half-applying the settings.
    let previous_startup = {
        let current = state.settings.lock().expect("settings lock poisoned");
        current.general.launch_on_startup
    };
    if candidate.general.launch_on_startup != previous_startup {
        if let Err(err) =
            windows_platform::set_launch_on_startup(candidate.general.launch_on_startup)
        {
            return Err(CommandError::new(format!(
                "could not update startup registration: {err}"
            )));
        }
    }

    {
        let mut current = state.settings.lock().expect("settings lock poisoned");
        *current = candidate;
    }
    state.save_settings()?;

    // Apply the video speed to whatever is playing right now.
    if let Ok(current) = state.settings.lock() {
        let rate = current.wallpaper.video_playback_rate;
        let fps = current.wallpaper.video_fps;
        drop(current);
        if let Ok(mut host) = state.host.lock() {
            if let Err(err) = host.set_playback_rate(rate) {
                tracing::warn!(%err, "could not apply video speed to live renderers");
            }
            let cap = (fps != 0).then(|| fps.clamp(15, 240));
            if let Err(err) = host.set_fps_cap(cap) {
                tracing::warn!(%err, "could not apply video smoothness to live renderers");
            }
        }
    }

    if let Err(err) = app.emit("settings-changed", ()) {
        tracing::debug!(%err, "failed to emit settings-changed");
    }
    tracing::info!("settings saved");
    Ok(state
        .settings
        .lock()
        .expect("settings lock poisoned")
        .clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_settings_are_serializable_for_the_frontend() {
        let settings = Settings::default();
        let json = serde_json::to_value(&settings).unwrap();
        assert!(json.get("general").is_some());
        assert!(json.get("performance").is_some());
        assert!(json.get("wallpaper").is_some());
        assert!(json.get("storage").is_some());
    }

    #[test]
    fn validation_corrects_bad_volume() {
        let mut settings = Settings::default();
        // 200 fits u8 but is outside the 0..=100 range; validate() must clamp.
        settings.wallpaper.default_volume = 200;
        settings.validate();
        assert_eq!(settings.wallpaper.default_volume, 100);
    }
}
