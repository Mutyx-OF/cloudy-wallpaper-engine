//! Shared application state managed by Tauri.

use std::path::PathBuf;
use std::sync::Mutex;

use wallpaper_core::EngineCoordinator;
use wallpaper_library::Library;
use wallpaper_playlists::PlaylistStore;
use wallpaper_renderer::RendererHost;
use wallpaper_settings::Settings;

/// All filesystem locations Cloudy uses, derived from the settings store base
/// directory (`%APPDATA%\CloudyWallpaperEngine` by default).
#[derive(Debug, Clone)]
pub struct AppPaths {
    pub data_dir: PathBuf,
    pub settings_file: PathBuf,
    pub library_file: PathBuf,
    pub playlists_file: PathBuf,
    pub thumbnail_dir: PathBuf,
    pub log_dir: PathBuf,
}

impl AppPaths {
    pub fn resolve() -> Self {
        let data_dir = wallpaper_settings::default_data_dir();
        Self {
            thumbnail_dir: data_dir.join("thumbnails"),
            log_dir: data_dir.join("logs"),
            settings_file: data_dir.join("settings.toml"),
            library_file: data_dir.join("library.json"),
            playlists_file: data_dir.join("playlists.json"),
            data_dir,
        }
    }
}

/// Everything the commands need. One instance, managed by Tauri.
pub struct AppState {
    pub paths: AppPaths,
    pub settings: Mutex<Settings>,
    pub library: Mutex<Library>,
    pub playlists: Mutex<PlaylistStore>,
    /// Engine state + event fan-out.
    pub engine: EngineCoordinator,
    /// Live renderers, one per monitor target.
    pub host: Mutex<RendererHost>,
    /// Playlist rotation scheduler cursor.
    pub rotation: Mutex<crate::rotation::RotationState>,
    /// Runs HEVC to H.264 conversions one at a time.
    pub transcode_lock: Mutex<()>,
}

impl AppState {
    /// Load (or create) every persistent store.
    pub fn load() -> Self {
        let paths = AppPaths::resolve();
        let _ = std::fs::create_dir_all(&paths.data_dir);
        let _ = std::fs::create_dir_all(&paths.thumbnail_dir);

        let settings = Settings::load_or_default(&paths.settings_file);
        let library = Library::open_or_empty(&paths.library_file, &paths.thumbnail_dir);
        let playlists = PlaylistStore::open_or_empty(&paths.playlists_file);

        tracing::info!(
            data_dir = %paths.data_dir.display(),
            wallpapers = library.len(),
            playlists = playlists.all().len(),
            "application state loaded"
        );

        Self {
            paths,
            settings: Mutex::new(settings),
            library: Mutex::new(library),
            playlists: Mutex::new(playlists),
            engine: EngineCoordinator::new(),
            host: Mutex::new(RendererHost::new()),
            rotation: Mutex::new(crate::rotation::RotationState::default()),
            transcode_lock: Mutex::new(()),
        }
    }

    /// Persist the settings file (validating first).
    pub fn save_settings(&self) -> Result<(), SettingsSyncError> {
        let mut guard = self.settings.lock().expect("settings lock poisoned");
        guard.validate();
        guard.save(&self.paths.settings_file)?;
        Ok(())
    }

    /// Persist the library file.
    pub fn save_library(&self) -> Result<(), wallpaper_library::LibraryError> {
        self.library.lock().expect("library lock poisoned").save()
    }

    /// Persist the playlist file.
    pub fn save_playlists(&self) -> Result<(), wallpaper_playlists::PlaylistError> {
        self.playlists
            .lock()
            .expect("playlists lock poisoned")
            .save()
    }
}

/// Settings persistence failure surfaced to commands.
#[derive(Debug, thiserror::Error)]
pub enum SettingsSyncError {
    #[error("failed to save settings: {0}")]
    Save(#[from] wallpaper_settings::SettingsError),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_derived_from_one_base_dir() {
        let paths = AppPaths::resolve();
        assert!(paths.settings_file.starts_with(&paths.data_dir));
        assert!(paths.library_file.starts_with(&paths.data_dir));
        assert!(paths.playlists_file.starts_with(&paths.data_dir));
        assert!(paths.thumbnail_dir.starts_with(&paths.data_dir));
        assert_eq!(paths.settings_file.file_name().unwrap(), "settings.toml");
    }

    #[test]
    fn state_loads_without_touching_the_real_store() {
        // AppState::load() reads the user's real data directory; loading it in
        // a test must never fail, whatever state it is in.
        let state = AppState::load();
        assert!(state.settings.lock().unwrap().general.minimize_to_tray);
        assert!(state.host.lock().unwrap().active_monitors().is_empty());
        assert_eq!(state.engine.snapshot().active.len(), 0);
    }
}
