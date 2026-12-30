//! Typed Tauri commands exposed to the frontend.
//!
//! Every command validates its inputs in Rust, returns serializable errors
//! and never grants the frontend raw filesystem or shell access.
//!
//! Note: `#[tauri::command]` generates a hidden `__cmd__*` macro next to each
//! function; both must be re-exported here so `generate_handler!` can resolve
//! them through this module path.

mod app;
mod engine;
mod library;
mod monitors;
mod playlists;
mod rotation;
mod settings;

use serde::Serialize;

/* --------------------------------------------------------------- types */

// Used by the tray menu.
pub use engine::PlaybackAction;

/* ---------------------------------------------------------- app: fns */

#[doc(hidden)]
pub use app::{
    __cmd__get_app_info, __cmd__get_dashboard, __tauri_command_name_get_app_info,
    __tauri_command_name_get_dashboard,
};
pub use app::{get_app_info, get_dashboard};

/* ------------------------------------------------------- settings: fns */

#[doc(hidden)]
pub use settings::{
    __cmd__get_settings, __cmd__save_settings, __tauri_command_name_get_settings,
    __tauri_command_name_save_settings,
};
pub use settings::{get_settings, save_settings};

/* ------------------------------------------------------- library: fns */

#[doc(hidden)]
pub use library::{
    __cmd__clear_thumbnail_cache, __cmd__delete_wallpaper, __cmd__get_storage_usage,
    __cmd__get_wallpaper_preview, __cmd__import_wallpapers, __cmd__list_wallpapers,
    __cmd__pick_wallpapers, __cmd__prune_missing, __cmd__refresh_thumbnails,
    __cmd__rename_wallpaper, __cmd__reveal_in_explorer, __cmd__toggle_favorite,
    __tauri_command_name_clear_thumbnail_cache, __tauri_command_name_delete_wallpaper,
    __tauri_command_name_get_storage_usage, __tauri_command_name_get_wallpaper_preview,
    __tauri_command_name_import_wallpapers, __tauri_command_name_list_wallpapers,
    __tauri_command_name_pick_wallpapers, __tauri_command_name_prune_missing,
    __tauri_command_name_refresh_thumbnails, __tauri_command_name_rename_wallpaper,
    __tauri_command_name_reveal_in_explorer, __tauri_command_name_toggle_favorite,
};
pub use library::{
    clear_thumbnail_cache, delete_wallpaper, get_storage_usage, get_wallpaper_preview,
    import_wallpapers, list_wallpapers, pick_wallpapers, prune_missing, refresh_thumbnails,
    rename_wallpaper, reveal_in_explorer, toggle_favorite,
};

/* ------------------------------------------------------ monitors: fns */

pub use monitors::list_monitors;
#[doc(hidden)]
pub use monitors::{__cmd__list_monitors, __tauri_command_name_list_monitors};

/* -------------------------------------------------------- engine: fns */

#[doc(hidden)]
pub(crate) use engine::apply_wallpaper_inner;
#[doc(hidden)]
pub use engine::{
    __cmd__apply_wallpaper, __cmd__clear_wallpapers, __cmd__get_playback, __cmd__set_muted,
    __cmd__set_playback, __cmd__set_playback_rate, __cmd__set_video_fps, __cmd__set_volume,
    __tauri_command_name_apply_wallpaper, __tauri_command_name_clear_wallpapers,
    __tauri_command_name_get_playback, __tauri_command_name_set_muted,
    __tauri_command_name_set_playback, __tauri_command_name_set_playback_rate,
    __tauri_command_name_set_video_fps, __tauri_command_name_set_volume,
};
pub use engine::{
    apply_wallpaper, clear_wallpapers, get_playback, set_muted, set_playback, set_playback_rate,
    set_video_fps, set_volume,
};

/* ----------------------------------------------------- playlists: fns */

#[doc(hidden)]
pub use playlists::{
    __cmd__create_playlist, __cmd__delete_playlist, __cmd__list_playlists,
    __cmd__playlist_add_wallpaper, __cmd__playlist_remove_wallpaper, __cmd__playlist_reorder,
    __cmd__rename_playlist, __cmd__update_playlist, __tauri_command_name_create_playlist,
    __tauri_command_name_delete_playlist, __tauri_command_name_list_playlists,
    __tauri_command_name_playlist_add_wallpaper, __tauri_command_name_playlist_remove_wallpaper,
    __tauri_command_name_playlist_reorder, __tauri_command_name_rename_playlist,
    __tauri_command_name_update_playlist,
};
pub use playlists::{
    create_playlist, delete_playlist, list_playlists, playlist_add_wallpaper,
    playlist_remove_wallpaper, playlist_reorder, rename_playlist, update_playlist,
};

/* ------------------------------------------------------ discover: fns */

pub use crate::discover::{
    discover_catalog, discover_download, discover_download_options, discover_search,
};
#[doc(hidden)]
pub use crate::discover::{
    __cmd__discover_catalog, __cmd__discover_download, __cmd__discover_download_options,
    __cmd__discover_search, __tauri_command_name_discover_catalog,
    __tauri_command_name_discover_download, __tauri_command_name_discover_download_options,
    __tauri_command_name_discover_search,
};

/* ------------------------------------------------------ rotation: fns */

#[doc(hidden)]
pub use rotation::{
    __cmd__get_rotation, __cmd__rotation_next, __cmd__start_rotation, __cmd__stop_rotation,
    __tauri_command_name_get_rotation, __tauri_command_name_rotation_next,
    __tauri_command_name_start_rotation, __tauri_command_name_stop_rotation,
};
pub use rotation::{get_rotation, rotation_next, start_rotation, stop_rotation};

/* -------------------------------------------------------------- errors */

/// Error type returned to the frontend. Serializable so `invoke` rejects with
/// a structured object instead of a string.
#[derive(Debug, Clone, Serialize)]
pub struct CommandError {
    pub message: String,
}

impl CommandError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl std::fmt::Display for CommandError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for CommandError {}

macro_rules! impl_from_error {
    ($($ty:ty),+ $(,)?) => {
        $(
            impl From<$ty> for CommandError {
                fn from(err: $ty) -> Self {
                    Self::new(err.to_string())
                }
            }
        )+
    };
}

impl_from_error!(
    wallpaper_library::LibraryError,
    wallpaper_playlists::PlaylistError,
    wallpaper_settings::SettingsError,
    wallpaper_renderer::RenderError,
    windows_platform::PlatformError,
    crate::state::SettingsSyncError,
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_serialize_with_a_message_field() {
        let err = CommandError::new("boom");
        let json = serde_json::to_value(&err).unwrap();
        assert_eq!(json["message"], "boom");
    }

    #[test]
    fn library_errors_convert_losslessly() {
        let err: CommandError = wallpaper_library::LibraryError::NotFound("x".into()).into();
        assert!(err.message.contains("x"));
    }
}
