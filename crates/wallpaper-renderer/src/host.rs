//! Owns the live renderers, one per monitor target.
//!
//! The host is the single place that knows what is currently playing, so the
//! engine layer can ask for pause/resume/stop/volume without caring which
//! backend is active. Switching wallpapers stops the previous renderer for
//! that monitor before the new one takes over, which keeps resources released.

use std::collections::HashMap;

use wallpaper_core::{MonitorId, PlaybackState};

use crate::{create_renderer, ApplyRequest, RenderError, WallpaperRenderer};

/// Aggregate playback state across all live renderers.
fn combine(states: &[PlaybackState]) -> PlaybackState {
    if states.iter().any(|s| *s == PlaybackState::Playing) {
        PlaybackState::Playing
    } else if states.iter().any(|s| *s == PlaybackState::Paused) {
        PlaybackState::Paused
    } else {
        PlaybackState::Stopped
    }
}

pub struct RendererHost {
    /// Live renderers keyed by target monitor (`None` = all monitors).
    renderers: HashMap<Option<MonitorId>, Box<dyn WallpaperRenderer>>,
    /// Effective output settings. Until the user explicitly changes volume or
    /// mute, they follow the values carried by each apply request (which come
    /// from the user's default settings).
    volume: u8,
    muted: bool,
    volume_overridden: bool,
    muted_overridden: bool,
    /// Playback speed multiplier for video wallpapers (1.0 = normal).
    playback_rate: f64,
    /// Maximum presentation rate for video wallpapers (`None` = source FPS).
    fps_cap: Option<u32>,
}

impl Default for RendererHost {
    fn default() -> Self {
        Self {
            renderers: HashMap::new(),
            volume: 0,
            muted: false,
            volume_overridden: false,
            muted_overridden: false,
            playback_rate: 1.0,
            fps_cap: None,
        }
    }
}

impl RendererHost {
    pub fn new() -> Self {
        Self::default()
    }

    /// Apply `request` to one monitor target, replacing whatever was there.
    pub fn apply(&mut self, request: &ApplyRequest) -> Result<(), RenderError> {
        if !self.volume_overridden {
            self.volume = request.volume.min(100);
        }
        if !self.muted_overridden {
            self.muted = request.muted;
        }

        if let Some(mut previous) = self.renderers.remove(&request.monitor) {
            if let Err(err) = previous.stop() {
                tracing::warn!(%err, "previous renderer failed to stop cleanly");
            }
        }

        let mut renderer = create_renderer(request.kind)?;
        renderer.set_volume(self.volume)?;
        renderer.set_muted(self.muted)?;
        renderer.set_playback_rate(self.playback_rate)?;
        renderer.set_fps_cap(self.fps_cap)?;
        renderer.apply(request)?;
        self.renderers.insert(request.monitor.clone(), renderer);
        Ok(())
    }

    /// Stop and drop the renderer for one monitor target.
    pub fn stop_monitor(&mut self, monitor: &Option<MonitorId>) -> Result<(), RenderError> {
        if let Some(mut renderer) = self.renderers.remove(monitor) {
            renderer.stop()?;
        }
        Ok(())
    }

    pub fn pause_all(&mut self) -> Result<(), RenderError> {
        for renderer in self.renderers.values_mut() {
            renderer.pause()?;
        }
        Ok(())
    }

    pub fn resume_all(&mut self) -> Result<(), RenderError> {
        for renderer in self.renderers.values_mut() {
            renderer.resume()?;
        }
        Ok(())
    }

    pub fn stop_all(&mut self) -> Result<(), RenderError> {
        let mut first_error = None;
        for (_, mut renderer) in self.renderers.drain() {
            if let Err(err) = renderer.stop() {
                tracing::warn!(%err, "renderer failed to stop");
                if first_error.is_none() {
                    first_error = Some(err);
                }
            }
        }
        match first_error {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }

    pub fn set_volume(&mut self, volume: u8) -> Result<(), RenderError> {
        self.volume = volume.min(100);
        self.volume_overridden = true;
        for renderer in self.renderers.values_mut() {
            renderer.set_volume(self.volume)?;
        }
        Ok(())
    }

    pub fn set_muted(&mut self, muted: bool) -> Result<(), RenderError> {
        self.muted = muted;
        self.muted_overridden = true;
        for renderer in self.renderers.values_mut() {
            renderer.set_muted(muted)?;
        }
        Ok(())
    }

    /// Set playback speed for every live renderer; clamped to 0.25..=4.0.
    pub fn set_playback_rate(&mut self, rate: f64) -> Result<(), RenderError> {
        let rate = if rate.is_finite() {
            rate.clamp(0.25, 4.0)
        } else {
            1.0
        };
        self.playback_rate = rate;
        for renderer in self.renderers.values_mut() {
            renderer.set_playback_rate(rate)?;
        }
        Ok(())
    }

    pub fn playback_rate(&self) -> f64 {
        self.playback_rate
    }

    /// Cap the video presentation rate; `None` shows every source frame.
    pub fn set_fps_cap(&mut self, fps: Option<u32>) -> Result<(), RenderError> {
        let fps = fps.map(|f| f.clamp(1, 240));
        self.fps_cap = fps;
        for renderer in self.renderers.values_mut() {
            renderer.set_fps_cap(fps)?;
        }
        Ok(())
    }

    pub fn fps_cap(&self) -> Option<u32> {
        self.fps_cap
    }

    pub fn volume(&self) -> u8 {
        self.volume
    }

    pub fn is_muted(&self) -> bool {
        self.muted
    }

    /// Aggregate state of every live renderer.
    pub fn status(&self) -> PlaybackState {
        let states: Vec<PlaybackState> = self.renderers.values().map(|r| r.status()).collect();
        combine(&states)
    }

    /// Monitor targets that currently have a live renderer.
    pub fn active_monitors(&self) -> Vec<Option<MonitorId>> {
        self.renderers.keys().cloned().collect()
    }

    pub fn has_renderer(&self, monitor: &Option<MonitorId>) -> bool {
        self.renderers.contains_key(monitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use wallpaper_core::WallpaperKind;
    use wallpaper_settings::WallpaperPosition;

    fn video_request(monitor: Option<MonitorId>) -> ApplyRequest {
        ApplyRequest {
            wallpaper_id: "v1".into(),
            kind: WallpaperKind::Video,
            path: PathBuf::from(r"C:\wallpapers\clip.mp4"),
            monitor,
            position: WallpaperPosition::Fill,
            volume: 50,
            muted: false,
            loop_playback: true,
        }
    }

    #[test]
    fn empty_host_is_stopped() {
        let host = RendererHost::new();
        assert_eq!(host.status(), PlaybackState::Stopped);
        assert!(host.active_monitors().is_empty());
    }

    #[test]
    fn unavailable_backend_surfaces_an_error_without_state() {
        let mut host = RendererHost::new();
        // Video playback is not implemented yet: the failure must be explicit
        // and must not leave a half-initialized renderer behind.
        assert!(host.apply(&video_request(None)).is_err());
        assert!(host.active_monitors().is_empty());
        assert_eq!(host.status(), PlaybackState::Stopped);
    }

    #[test]
    fn stop_and_controls_are_safe_when_empty() {
        let mut host = RendererHost::new();
        host.stop_all().unwrap();
        host.pause_all().unwrap();
        host.resume_all().unwrap();
        host.set_volume(80).unwrap();
        host.set_muted(true).unwrap();
        assert_eq!(host.volume(), 80);
        assert!(host.is_muted());
    }

    #[test]
    fn volume_is_clamped() {
        let mut host = RendererHost::new();
        host.set_volume(250).unwrap();
        assert_eq!(host.volume(), 100);
    }

    #[test]
    fn combine_prefers_playing() {
        assert_eq!(
            combine(&[PlaybackState::Stopped, PlaybackState::Playing]),
            PlaybackState::Playing
        );
        assert_eq!(
            combine(&[PlaybackState::Paused, PlaybackState::Stopped]),
            PlaybackState::Paused
        );
        assert_eq!(combine(&[]), PlaybackState::Stopped);
    }
}
