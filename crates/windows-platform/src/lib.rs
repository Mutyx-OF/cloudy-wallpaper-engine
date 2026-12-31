//! Windows platform integration for Cloudy Wallpaper Engine.
//!
//! Everything that talks to the Win32/COM world lives here so the rest of the
//! workspace stays platform-agnostic. Unsafe code is confined to this crate
//! and each use is documented with the invariant it relies on.

#![cfg_attr(not(windows), allow(dead_code, unused_variables))]

use thiserror::Error;

#[cfg(windows)]
mod desktop;
#[cfg(windows)]
mod media;
#[cfg(windows)]
mod monitors;
#[cfg(windows)]
mod system;
#[cfg(windows)]
mod wallpaper;

#[cfg(windows)]
pub use desktop::{monitor_rect_of, pump_thread_messages, DesktopHost};
#[cfg(windows)]
pub use media::{
    capture_video_frame, detect_video_codec, enable_precise_timers, file_url, VideoEngine,
    VideoFrame,
};
#[cfg(windows)]
pub use monitors::{enumerate_monitors, MonitorInfo};
#[cfg(windows)]
pub use system::{
    is_fullscreen_app_in_foreground, is_on_battery, launch_on_startup_enabled,
    set_launch_on_startup,
};
#[cfg(windows)]
pub use wallpaper::{
    get_position, get_wallpaper_for_monitor, set_position, set_wallpaper_for_monitor,
    WallpaperPositionExt,
};

/// Errors surfaced by the Windows integration layer.
#[derive(Debug, Error)]
pub enum PlatformError {
    #[error("Windows API call failed: {0}")]
    Win32(#[from] windows::core::Error),
    #[error("monitor not found: {0}")]
    MonitorNotFound(String),
    #[error("no monitor is attached to the desktop")]
    NoMonitors,
    #[error("failed to access the registry: {0}")]
    Registry(String),
    #[error("Media Foundation error: {0}")]
    Media(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("unsupported on this platform")]
    Unsupported,
}

#[cfg(not(windows))]
pub use stubs::*;

#[cfg(not(windows))]
mod stubs {
    use crate::PlatformError;

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct MonitorInfo {
        pub id: String,
        pub name: String,
        pub width: u32,
        pub height: u32,
        pub x: i32,
        pub y: i32,
        pub primary: bool,
    }

    pub fn enumerate_monitors() -> Result<Vec<MonitorInfo>, PlatformError> {
        Err(PlatformError::Unsupported)
    }

    pub fn is_on_battery() -> Result<bool, PlatformError> {
        Err(PlatformError::Unsupported)
    }

    pub fn is_fullscreen_app_in_foreground() -> Result<bool, PlatformError> {
        Err(PlatformError::Unsupported)
    }

    pub fn launch_on_startup_enabled() -> bool {
        false
    }

    pub fn set_launch_on_startup(_enabled: bool) -> Result<(), PlatformError> {
        Err(PlatformError::Unsupported)
    }

    pub struct VideoFrame {
        pub width: u32,
        pub height: u32,
        pub rgba: Vec<u8>,
    }

    pub fn capture_video_frame(
        _path: &std::path::Path,
        _at_ms: u64,
    ) -> Result<VideoFrame, PlatformError> {
        Err(PlatformError::Unsupported)
    }

    pub fn detect_video_codec(_path: &std::path::Path) -> Option<&'static str> {
        None
    }
}
