//! Application configuration for Cloudy Wallpaper Engine.
//!
//! Settings are stored as TOML next to the rest of the application data
//! (by default `%APPDATA%\CloudyWallpaperEngine\settings.toml`). Loading is
//! forgiving: a missing file yields defaults, and a corrupted file is backed
//! up (`settings.toml.corrupt`) instead of crashing the application.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Errors produced while loading or saving settings.
#[derive(Debug, Error)]
pub enum SettingsError {
    #[error("failed to read settings at {path}: {source}")]
    Read {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("failed to write settings at {path}: {source}")]
    Write {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("settings file {path} is corrupted: {source}")]
    Parse {
        path: PathBuf,
        #[source]
        source: toml::de::Error,
    },
    #[error("settings file {path} could not be serialized: {source}")]
    Serialize {
        path: PathBuf,
        #[source]
        source: toml::ser::Error,
    },
}

/// Where the desktop wallpaper should sit on the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum WallpaperPosition {
    /// Keep aspect ratio, fit inside the screen.
    #[default]
    Fit,
    /// Keep aspect ratio, crop to fill the screen.
    Fill,
    /// Stretch to the exact screen size.
    Stretch,
    /// Center at native size.
    Center,
    /// Span across all monitors.
    Span,
}

/// Automatic quality selection for video wallpapers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum VideoQuality {
    /// Pick the best the machine can handle.
    #[default]
    Auto,
    High,
    Medium,
    Low,
}

/// How the engine behaves while the application window is minimized.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ResourceSaving {
    /// Keep rendering at full rate.
    #[default]
    Off,
    /// Lower the frame rate.
    Reduced,
    /// Stop rendering entirely.
    Full,
}

/// UI language. Only English ships today; the field exists so the setting
/// persists once more languages are added.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    #[default]
    En,
}

/// UI theme. Dark is the shipped theme; light is planned (see TODO.md).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    #[default]
    Dark,
    Light,
    /// Follow the Windows app mode setting.
    System,
}

/// General behaviour of the application.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralSettings {
    pub launch_on_startup: bool,
    pub start_minimized: bool,
    pub minimize_to_tray: bool,
    pub language: Language,
    pub theme: Theme,
}

impl Default for GeneralSettings {
    fn default() -> Self {
        Self {
            launch_on_startup: true,
            start_minimized: false,
            minimize_to_tray: true,
            language: Language::En,
            theme: Theme::Dark,
        }
    }
}

/// Performance and resource policy.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PerformanceSettings {
    /// Pause rendering while a fullscreen application is in the foreground.
    pub pause_on_fullscreen: bool,
    /// Pause rendering while the machine is on battery.
    pub pause_on_battery: bool,
    /// Pause rendering while the settings window is minimized.
    pub pause_when_minimized: bool,
    pub video_quality: VideoQuality,
    pub resource_saving: ResourceSaving,
}

impl Default for PerformanceSettings {
    fn default() -> Self {
        Self {
            pause_on_fullscreen: true,
            pause_on_battery: false,
            pause_when_minimized: false,
            video_quality: VideoQuality::Auto,
            resource_saving: ResourceSaving::Reduced,
        }
    }
}

/// Default behaviour for newly applied wallpapers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WallpaperSettings {
    pub default_position: WallpaperPosition,
    /// 0..=100.
    pub default_volume: u8,
    pub default_loop: bool,
    /// Start animated wallpapers in the playing state.
    pub default_autoplay: bool,
    /// Video playback speed multiplier (0.25..=4.0, 1.0 = normal).
    pub video_playback_rate: f64,
    /// Video smoothness: maximum frames per second shown on the desktop.
    /// `0` means every frame of the source (no cap); otherwise 15..=240.
    pub video_fps: u32,
}

impl Default for WallpaperSettings {
    fn default() -> Self {
        Self {
            default_position: WallpaperPosition::Fill,
            default_volume: 0,
            default_loop: true,
            default_autoplay: true,
            video_playback_rate: 1.0,
            video_fps: 0,
        }
    }
}

/// Where application data lives.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StorageSettings {
    /// Directory that holds the library metadata file.
    pub library_path: PathBuf,
    /// Directory that holds generated thumbnails.
    pub thumbnail_cache_path: PathBuf,
}

impl Default for StorageSettings {
    fn default() -> Self {
        let base = default_data_dir();
        Self {
            library_path: base.clone(),
            thumbnail_cache_path: base.join("thumbnails"),
        }
    }
}

/// The full application settings document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Settings {
    pub general: GeneralSettings,
    pub performance: PerformanceSettings,
    pub wallpaper: WallpaperSettings,
    pub storage: StorageSettings,
}

/// Default data directory: `%APPDATA%\CloudyWallpaperEngine` on Windows.
pub fn default_data_dir() -> PathBuf {
    dirs_data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("CloudyWallpaperEngine")
}

fn dirs_data_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
}

impl Settings {
    /// Clamp values into their valid ranges. Invalid input never crashes the
    /// application; it is corrected and logged instead.
    pub fn validate(&mut self) {
        if self.wallpaper.default_volume > 100 {
            tracing::warn!(
                volume = self.wallpaper.default_volume,
                "default volume out of range, clamping to 100"
            );
            self.wallpaper.default_volume = 100;
        }
        if !self.wallpaper.video_playback_rate.is_finite()
            || !(0.25..=4.0).contains(&self.wallpaper.video_playback_rate)
        {
            tracing::warn!(
                rate = self.wallpaper.video_playback_rate,
                "video playback rate out of range, resetting to 1.0"
            );
            self.wallpaper.video_playback_rate = 1.0;
        }
        if self.wallpaper.video_fps != 0 && !(15..=240).contains(&self.wallpaper.video_fps) {
            tracing::warn!(
                fps = self.wallpaper.video_fps,
                "video fps out of range, resetting to source (0)"
            );
            self.wallpaper.video_fps = 0;
        }
        if self.storage.library_path.as_os_str().is_empty() {
            self.storage.library_path = default_data_dir();
        }
        if self.storage.thumbnail_cache_path.as_os_str().is_empty() {
            self.storage.thumbnail_cache_path = self.storage.library_path.join("thumbnails");
        }
    }

    /// Load settings from `path`, falling back to defaults when the file is
    /// missing. A corrupted file is moved aside so the user does not lose it.
    pub fn load(path: &Path) -> Result<Self, SettingsError> {
        let raw = match fs::read_to_string(path) {
            Ok(raw) => raw,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::default());
            }
            Err(source) => {
                return Err(SettingsError::Read {
                    path: path.to_path_buf(),
                    source,
                })
            }
        };

        match toml::from_str::<Settings>(&raw) {
            Ok(mut settings) => {
                settings.validate();
                Ok(settings)
            }
            Err(source) => {
                let backup = path.with_extension("toml.corrupt");
                tracing::error!(
                    %source,
                    backup = %backup.display(),
                    "settings file corrupted; backing it up and starting from defaults"
                );
                let _ = fs::rename(path, &backup);
                Err(SettingsError::Parse {
                    path: path.to_path_buf(),
                    source,
                })
            }
        }
    }

    /// Load settings, returning defaults (and logging) if anything goes wrong.
    /// Used by the application at startup so a bad file never blocks launch.
    pub fn load_or_default(path: &Path) -> Self {
        match Self::load(path) {
            Ok(settings) => settings,
            Err(err) => {
                tracing::error!(%err, "using default settings");
                Self::default()
            }
        }
    }

    /// Persist settings to `path`, creating parent directories as needed.
    pub fn save(&self, path: &Path) -> Result<(), SettingsError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|source| SettingsError::Write {
                path: path.to_path_buf(),
                source,
            })?;
        }
        let raw = toml::to_string_pretty(self).map_err(|source| SettingsError::Serialize {
            path: path.to_path_buf(),
            source,
        })?;
        fs::write(path, raw).map_err(|source| SettingsError::Write {
            path: path.to_path_buf(),
            source,
        })
    }

    /// Standard location of the settings file.
    pub fn file_path() -> PathBuf {
        default_data_dir().join("settings.toml")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cloudy-settings-test-{name}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn missing_file_yields_defaults() {
        let dir = temp_dir("missing");
        let path = dir.join("settings.toml");
        let settings = Settings::load(&path).unwrap();
        assert_eq!(settings, Settings::default());
        assert_eq!(settings.wallpaper.default_volume, 0);
        assert!(settings.general.launch_on_startup);
    }

    #[test]
    fn save_then_load_round_trips() {
        let dir = temp_dir("roundtrip");
        let path = dir.join("nested").join("settings.toml");

        let mut settings = Settings::default();
        settings.wallpaper.default_volume = 42;
        settings.general.launch_on_startup = false;
        settings.performance.pause_on_battery = true;
        settings.save(&path).unwrap();

        let loaded = Settings::load(&path).unwrap();
        assert_eq!(loaded, settings);
    }

    #[test]
    fn volume_is_clamped_on_validate() {
        let mut settings = Settings::default();
        settings.wallpaper.default_volume = 250;
        settings.validate();
        assert_eq!(settings.wallpaper.default_volume, 100);
    }

    #[test]
    fn corrupted_file_is_backed_up_and_defaults_returned() {
        let dir = temp_dir("corrupt");
        let path = dir.join("settings.toml");
        fs::write(&path, "this is { not toml").unwrap();

        assert!(Settings::load(&path).is_err());
        assert!(!path.exists(), "corrupt file should be moved aside");
        assert!(dir.join("settings.toml.corrupt").exists());

        // load_or_default never fails.
        let settings = Settings::load_or_default(&dir.join("settings.toml"));
        assert_eq!(settings, Settings::default());
    }

    #[test]
    fn unknown_fields_are_tolerated() {
        let dir = temp_dir("unknown");
        let path = dir.join("settings.toml");
        fs::write(
            &path,
            "[general]\nlaunch_on_startup = false\nfuture_knob = 12\n",
        )
        .unwrap();
        let settings = Settings::load(&path).unwrap();
        assert!(!settings.general.launch_on_startup);
    }
}
