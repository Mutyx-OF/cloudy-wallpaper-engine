//! Static wallpaper rendering through `IDesktopWallpaper`.
//!
//! The shell owns the pixels for still images, so a "renderer" here is mostly
//! bookkeeping: remember what was on the desktop before Cloudy touched it so
//! it can be restored on stop.

use std::collections::HashMap;

use wallpaper_core::{MonitorId, PlaybackState};

use windows_platform::{get_wallpaper_for_monitor, set_wallpaper_for_monitor};

use crate::{ApplyRequest, RenderError, WallpaperRenderer};

#[derive(Debug, Default)]
pub struct StaticRenderer {
    /// Wallpaper path captured before the first apply, keyed by monitor
    /// (`None` = all monitors). This is what `stop` restores.
    original: HashMap<Option<MonitorId>, String>,
    applied: bool,
    status: PlaybackState,
}

impl StaticRenderer {
    /// Remember the current wallpaper for `monitor` unless we already did.
    fn remember_original(&mut self, monitor: &Option<MonitorId>) {
        if self.original.contains_key(monitor) {
            return;
        }
        match get_wallpaper_for_monitor(monitor.as_deref()) {
            Ok(Some(path)) => {
                self.original.insert(monitor.clone(), path);
            }
            Ok(None) => {
                tracing::debug!(?monitor, "no wallpaper set before apply");
            }
            Err(err) => {
                // Not fatal: we just lose the ability to restore this monitor.
                tracing::warn!(%err, ?monitor, "could not read current wallpaper");
            }
        }
    }
}

impl WallpaperRenderer for StaticRenderer {
    fn apply(&mut self, request: &ApplyRequest) -> Result<(), RenderError> {
        if !request.path.exists() {
            return Err(RenderError::Unsupported(format!(
                "file does not exist: {}",
                request.path.display()
            )));
        }
        self.remember_original(&request.monitor);
        set_wallpaper_for_monitor(request.monitor.as_deref(), &request.path, request.position)?;
        self.applied = true;
        self.status = PlaybackState::Playing;
        Ok(())
    }

    fn pause(&mut self) -> Result<(), RenderError> {
        // Still images cost nothing to display; the shell keeps showing them.
        // Pausing is meaningful only for rendered wallpapers, so this is a
        // successful no-op rather than an error.
        tracing::debug!("pause requested for a static wallpaper (no-op)");
        Ok(())
    }

    fn resume(&mut self) -> Result<(), RenderError> {
        Ok(())
    }

    fn stop(&mut self) -> Result<(), RenderError> {
        // Restore every monitor we changed back to its original wallpaper.
        for (monitor, path) in self.original.drain() {
            let path = std::path::PathBuf::from(path);
            if !path.exists() {
                continue;
            }
            if let Err(err) = set_wallpaper_for_monitor(
                monitor.as_deref(),
                &path,
                wallpaper_settings::WallpaperPosition::Fill,
            ) {
                tracing::warn!(%err, ?monitor, "failed to restore original wallpaper");
            }
        }
        self.applied = false;
        self.status = PlaybackState::Stopped;
        Ok(())
    }

    fn set_volume(&mut self, _volume: u8) -> Result<(), RenderError> {
        Ok(()) // still images have no audio
    }

    fn set_muted(&mut self, _muted: bool) -> Result<(), RenderError> {
        Ok(())
    }

    fn status(&self) -> PlaybackState {
        self.status
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn request(path: PathBuf) -> ApplyRequest {
        ApplyRequest {
            wallpaper_id: "w1".into(),
            kind: wallpaper_core::WallpaperKind::Static,
            path,
            monitor: None,
            position: wallpaper_settings::WallpaperPosition::Fill,
            volume: 0,
            muted: false,
            loop_playback: true,
        }
    }

    #[test]
    fn starts_stopped() {
        let renderer = StaticRenderer::default();
        assert_eq!(renderer.status(), PlaybackState::Stopped);
    }

    #[test]
    fn apply_rejects_missing_files_without_touching_the_desktop() {
        let mut renderer = StaticRenderer::default();
        let err = renderer
            .apply(&request(PathBuf::from(r"C:\definitely\not\here.png")))
            .unwrap_err();
        assert!(matches!(err, RenderError::Unsupported(_)));
        assert_eq!(renderer.status(), PlaybackState::Stopped);
    }

    #[test]
    fn stop_without_apply_is_safe() {
        let mut renderer = StaticRenderer::default();
        renderer.stop().unwrap();
        assert_eq!(renderer.status(), PlaybackState::Stopped);
    }

    #[test]
    fn volume_and_mute_are_accepted() {
        let mut renderer = StaticRenderer::default();
        renderer.set_volume(50).unwrap();
        renderer.set_muted(true).unwrap();
        renderer.pause().unwrap();
        renderer.resume().unwrap();
    }

    #[test]
    fn original_is_only_remembered_once() {
        let mut renderer = StaticRenderer::default();
        let key: Option<MonitorId> = None;
        renderer.original.insert(key.clone(), "C:\\a.png".into());
        renderer.remember_original(&key);
        assert_eq!(renderer.original.len(), 1);
    }
}
