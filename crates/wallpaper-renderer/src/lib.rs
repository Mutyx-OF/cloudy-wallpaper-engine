//! Rendering abstraction for Cloudy Wallpaper Engine.
//!
//! The frontend never talks to a specific backend: it asks for a wallpaper to
//! be applied and receives events. Each [`WallpaperRenderer`] implementation
//! owns one playback strategy (static image, video, animated image) and is
//! responsible for releasing its resources on pause/stop.

mod host;
mod static_renderer;
#[cfg(windows)]
mod video_renderer;

use std::path::PathBuf;

use thiserror::Error;
use wallpaper_core::{MonitorId, PlaybackState, WallpaperKind};
use wallpaper_settings::WallpaperPosition;

pub use host::RendererHost;
pub use static_renderer::StaticRenderer;
#[cfg(windows)]
pub use video_renderer::VideoRenderer;
use windows_platform::PlatformError;

/// Everything a renderer needs in order to show one wallpaper.
#[derive(Debug, Clone)]
pub struct ApplyRequest {
    pub wallpaper_id: String,
    pub kind: WallpaperKind,
    /// Absolute path of the media file.
    pub path: PathBuf,
    /// Target monitor; `None` applies to all monitors.
    pub monitor: Option<MonitorId>,
    pub position: WallpaperPosition,
    /// 0..=100, meaningful for video/animated wallpapers only.
    pub volume: u8,
    pub muted: bool,
    pub loop_playback: bool,
}

/// Errors surfaced by renderers.
#[derive(Debug, Error)]
pub enum RenderError {
    #[error("Windows platform error: {0}")]
    Platform(#[from] PlatformError),
    #[error("unsupported media file: {0}")]
    Unsupported(String),
    #[error("playback error: {0}")]
    Playback(String),
    #[error("renderer unavailable: {0}")]
    Unavailable(&'static str),
}

/// Common control surface shared by every renderer.
pub trait WallpaperRenderer: Send + Sync {
    /// Show the wallpaper described by `request`.
    fn apply(&mut self, request: &ApplyRequest) -> Result<(), RenderError>;
    /// Pause rendering/playback, releasing GPU/CPU resources where possible.
    fn pause(&mut self) -> Result<(), RenderError>;
    /// Resume after [`WallpaperRenderer::pause`].
    fn resume(&mut self) -> Result<(), RenderError>;
    /// Stop playback and release everything.
    fn stop(&mut self) -> Result<(), RenderError>;
    /// Set output volume (0..=100).
    fn set_volume(&mut self, volume: u8) -> Result<(), RenderError>;
    /// Mute or unmute audio output.
    fn set_muted(&mut self, muted: bool) -> Result<(), RenderError>;
    /// Set the playback speed multiplier (1.0 = normal). Renderers that do
    /// not support variable speed accept and ignore it.
    fn set_playback_rate(&mut self, rate: f64) -> Result<(), RenderError> {
        let _ = rate;
        Ok(())
    }
    /// Cap the presentation rate in frames per second (`None` = show every
    /// frame of the source). Renderers that are not frame-paced ignore it.
    fn set_fps_cap(&mut self, fps: Option<u32>) -> Result<(), RenderError> {
        let _ = fps;
        Ok(())
    }
    /// Current playback state.
    fn status(&self) -> PlaybackState;
}

/// Create the renderer that matches a wallpaper kind.
pub fn create_renderer(kind: WallpaperKind) -> Result<Box<dyn WallpaperRenderer>, RenderError> {
    match kind {
        WallpaperKind::Static => Ok(Box::new(StaticRenderer::default())),
        WallpaperKind::Video => {
            #[cfg(windows)]
            {
                Ok(Box::new(VideoRenderer::default()))
            }
            #[cfg(not(windows))]
            {
                Err(RenderError::Unavailable(
                    "video rendering is only available on Windows",
                ))
            }
        }
        WallpaperKind::Animated => Err(RenderError::Unavailable(
            "animated GIF playback is not available yet",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_renderer_is_creatable() {
        let renderer = create_renderer(WallpaperKind::Static).unwrap();
        assert_eq!(renderer.status(), PlaybackState::Stopped);
    }

    #[test]
    fn video_renderer_is_creatable() {
        assert!(create_renderer(WallpaperKind::Video).is_ok());
    }

    #[test]
    fn animated_renderer_reports_unavailable() {
        assert!(matches!(
            create_renderer(WallpaperKind::Animated),
            Err(RenderError::Unavailable(_))
        ));
    }

    #[test]
    fn apply_request_clones_cleanly() {
        let request = ApplyRequest {
            wallpaper_id: "w1".into(),
            kind: WallpaperKind::Static,
            path: PathBuf::from(r"C:\wallpapers\a.png"),
            monitor: None,
            position: WallpaperPosition::Fill,
            volume: 0,
            muted: true,
            loop_playback: true,
        };
        let cloned = request.clone();
        assert_eq!(cloned.wallpaper_id, "w1");
    }
}
