//! Application-level commands: identity info and the Home dashboard.

use serde::Serialize;
use tauri::State;

use wallpaper_library::LibraryStats;

use crate::commands::CommandError;
use crate::state::AppState;

/// Static identity information shown on the About page.
#[derive(Debug, Clone, Serialize)]
pub struct AppInfo {
    pub name: String,
    pub version: String,
    pub developer: String,
    pub license: String,
    pub mission: String,
}

#[tauri::command]
pub fn get_app_info() -> AppInfo {
    AppInfo {
        name: "Cloudy Wallpaper Engine".into(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        developer: "MutyX".into(),
        license: "MIT".into(),
        mission: "A beautiful, extremely lightweight, free and open-source wallpaper engine."
            .into(),
    }
}

/// One monitor's current assignment, ready for the dashboard.
#[derive(Debug, Clone, Serialize)]
pub struct ActiveOnMonitor {
    pub monitor: String,
    pub monitor_name: Option<String>,
    pub wallpaper_id: String,
    pub title: String,
    pub kind: &'static str,
}

/// Everything the Home dashboard renders. All values come from real backend
/// state — there is no placeholder data anywhere in this struct.
#[derive(Debug, Clone, Serialize)]
pub struct Dashboard {
    pub info: AppInfo,
    pub stats: LibraryStats,
    pub monitor_count: usize,
    pub monitors: Vec<ActiveOnMonitor>,
    pub engine_status: wallpaper_core::EngineStatus,
    pub playback: wallpaper_core::PlaybackState,
    pub playback_wallpaper: Option<String>,
    pub recent: Vec<wallpaper_library::WallpaperEntry>,
    pub has_wallpapers: bool,
}

#[tauri::command]
pub fn get_dashboard(state: State<'_, AppState>) -> Result<Dashboard, CommandError> {
    let (stats, recent) = {
        let library = state.library.lock().expect("library lock poisoned");
        (library.stats(), library.recent(10))
    };
    let has_wallpapers = stats.total > 0;

    let monitors = windows_platform::enumerate_monitors().unwrap_or_default();
    let monitor_names: Vec<(String, String)> = monitors
        .iter()
        .map(|m| (m.id.clone(), m.name.clone()))
        .collect();

    let active = state.engine.active_wallpapers();
    let active = active
        .into_iter()
        .map(|(monitor, wallpaper)| {
            let monitor_name = monitor_names
                .iter()
                .find(|(id, _)| *id == monitor)
                .map(|(_, name)| name.clone());
            ActiveOnMonitor {
                monitor,
                monitor_name,
                wallpaper_id: wallpaper.wallpaper_id,
                title: wallpaper.title,
                kind: wallpaper.kind.label(),
            }
        })
        .collect();

    let (playback, playback_wallpaper) = state.engine.playback();

    Ok(Dashboard {
        info: get_app_info(),
        stats,
        monitor_count: monitors.len(),
        monitors: active,
        engine_status: state.engine.status(),
        playback,
        playback_wallpaper,
        recent,
        has_wallpapers,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_info_matches_project_identity() {
        let info = get_app_info();
        assert_eq!(info.name, "Cloudy Wallpaper Engine");
        assert_eq!(info.developer, "MutyX");
        assert_eq!(info.license, "MIT");
        assert_eq!(info.version, env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn dashboard_serializes_for_the_frontend() {
        // Shape check without touching real state.
        let dashboard = Dashboard {
            info: get_app_info(),
            stats: LibraryStats::default(),
            monitor_count: 0,
            monitors: vec![],
            engine_status: wallpaper_core::EngineStatus::Stopped,
            playback: wallpaper_core::PlaybackState::Stopped,
            playback_wallpaper: None,
            recent: vec![],
            has_wallpapers: false,
        };
        let json = serde_json::to_value(&dashboard).unwrap();
        assert_eq!(json["monitor_count"], 0);
        assert!(json.get("stats").is_some());
    }
}
