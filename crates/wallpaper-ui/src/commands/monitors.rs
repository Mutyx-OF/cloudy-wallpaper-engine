//! Monitor discovery commands.

use serde::Serialize;
use tauri::State;

use crate::commands::CommandError;
use crate::state::AppState;

/// Monitor data as the frontend sees it (mirrors `windows-platform`).
#[derive(Debug, Clone, Serialize)]
pub struct MonitorDto {
    pub id: String,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub x: i32,
    pub y: i32,
    pub primary: bool,
    /// Wallpaper currently assigned on this monitor, if any.
    pub wallpaper_id: Option<String>,
    pub wallpaper_title: Option<String>,
}

#[tauri::command]
pub fn list_monitors(state: State<'_, AppState>) -> Result<Vec<MonitorDto>, CommandError> {
    let monitors = windows_platform::enumerate_monitors()
        .map_err(|err| CommandError::new(format!("could not detect monitors: {err}")))?;

    let active = state.engine.active_wallpapers();
    Ok(monitors
        .into_iter()
        .map(|m| {
            let active = active.iter().find(|(id, _)| *id == m.id);
            MonitorDto {
                id: m.id,
                name: m.name,
                width: m.width,
                height: m.height,
                x: m.x,
                y: m.y,
                primary: m.primary,
                wallpaper_id: active.map(|(_, w)| w.wallpaper_id.clone()),
                wallpaper_title: active.map(|(_, w)| w.title.clone()),
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monitor_dto_serializes_flat_for_the_ui() {
        let dto = MonitorDto {
            id: r"\\.\DISPLAY1".into(),
            name: "Test".into(),
            width: 1920,
            height: 1080,
            x: 0,
            y: 0,
            primary: true,
            wallpaper_id: None,
            wallpaper_title: None,
        };
        let json = serde_json::to_value(dto).unwrap();
        assert_eq!(json["primary"], true);
        assert!(json["wallpaper_id"].is_null());
    }
}
