//! Engine lifecycle, state and events for Cloudy Wallpaper Engine.
//!
//! This crate is deliberately platform-agnostic: it defines the vocabulary the
//! rest of the workspace speaks (wallpaper kinds, playback state, engine
//! status, events) and a small coordinator that owns the shared engine state
//! and fans events out to subscribers (the Tauri backend and, through it, the
//! frontend).

use std::collections::HashMap;
use std::sync::RwLock;

use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio::sync::broadcast;

/// Windows monitor identifier, e.g. `\\.\DISPLAY1`.
pub type MonitorId = String;

/// Identifier of a wallpaper inside the library.
pub type WallpaperId = String;

/// What kind of media a wallpaper is made of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WallpaperKind {
    /// A still image applied through the Windows `IDesktopWallpaper` API.
    Static,
    /// A video file (MP4/WEBM) rendered behind the desktop icons.
    Video,
    /// An animated image (GIF/WEBP) rendered behind the desktop icons.
    Animated,
}

impl WallpaperKind {
    /// Human readable label used by the UI.
    pub fn label(&self) -> &'static str {
        match self {
            WallpaperKind::Static => "Static",
            WallpaperKind::Video => "Video",
            WallpaperKind::Animated => "Animated",
        }
    }

    /// Whether this kind needs the custom rendering host window.
    pub fn is_rendered(&self) -> bool {
        matches!(self, WallpaperKind::Video | WallpaperKind::Animated)
    }
}

/// Playback state for animated/video wallpapers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackState {
    #[default]
    Stopped,
    Playing,
    Paused,
}

/// Overall health of the wallpaper engine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum EngineStatus {
    /// The engine is coming up.
    Starting,
    /// The engine is alive and rendering/applying wallpapers.
    Running,
    /// Intentionally paused (user action or power/fullscreen policy).
    Paused,
    /// The engine has been stopped.
    Stopped,
    /// The engine is alive but something is degraded (e.g. Explorer restarted
    /// and the host window has not been re-attached yet).
    Degraded { reason: String },
}

impl Default for EngineStatus {
    fn default() -> Self {
        EngineStatus::Stopped
    }
}

/// A wallpaper currently assigned to a monitor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveWallpaper {
    pub wallpaper_id: WallpaperId,
    pub title: String,
    pub kind: WallpaperKind,
}

/// Events emitted by the engine, forwarded to the frontend over Tauri events.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "payload", rename_all = "snake_case")]
pub enum EngineEvent {
    StatusChanged {
        status: EngineStatus,
    },
    WallpaperApplied {
        monitor: MonitorId,
        wallpaper: ActiveWallpaper,
    },
    WallpaperCleared {
        monitor: MonitorId,
    },
    PlaybackChanged {
        wallpaper_id: WallpaperId,
        state: PlaybackState,
    },
    /// A monitor was connected or disconnected.
    MonitorsChanged,
    /// Explorer restarted; the desktop host window must be re-attached.
    ExplorerRestarted,
    Error {
        message: String,
    },
}

/// Snapshot of the mutable engine state.
#[derive(Debug, Clone, Default)]
pub struct EngineState {
    pub status: EngineStatus,
    /// Wallpaper currently assigned per monitor.
    pub active: HashMap<MonitorId, ActiveWallpaper>,
    pub playback: PlaybackState,
    pub playback_wallpaper: Option<WallpaperId>,
}

/// Errors produced by the coordinator.
#[derive(Debug, Error)]
pub enum CoreError {
    #[error("engine event channel is closed")]
    EventChannelClosed,
}

/// Thread-safe owner of the engine state plus an event fan-out channel.
pub struct EngineCoordinator {
    state: RwLock<EngineState>,
    events: broadcast::Sender<EngineEvent>,
}

impl Default for EngineCoordinator {
    fn default() -> Self {
        Self::new()
    }
}

impl EngineCoordinator {
    pub fn new() -> Self {
        let (events, _) = broadcast::channel(64);
        Self {
            state: RwLock::new(EngineState::default()),
            events,
        }
    }

    /// Subscribe to engine events.
    pub fn subscribe(&self) -> broadcast::Receiver<EngineEvent> {
        self.events.subscribe()
    }

    fn publish(&self, event: EngineEvent) {
        // A closed channel only means "no one is listening right now"; that is
        // not a fatal condition for the engine.
        let _ = self.events.send(event);
    }

    fn read(&self) -> std::sync::RwLockReadGuard<'_, EngineState> {
        self.state.read().expect("engine state lock poisoned")
    }

    fn write(&self) -> std::sync::RwLockWriteGuard<'_, EngineState> {
        self.state.write().expect("engine state lock poisoned")
    }

    /// Current engine status.
    pub fn status(&self) -> EngineStatus {
        self.read().status.clone()
    }

    /// Update the engine status, emitting [`EngineEvent::StatusChanged`] when
    /// it actually changes.
    pub fn set_status(&self, status: EngineStatus) {
        let mut state = self.write();
        if state.status == status {
            return;
        }
        tracing::info!(?status, "engine status changed");
        state.status = status.clone();
        drop(state);
        self.publish(EngineEvent::StatusChanged { status });
    }

    /// Full state snapshot.
    pub fn snapshot(&self) -> EngineState {
        self.read().clone()
    }

    /// Wallpapers currently assigned to monitors.
    pub fn active_wallpapers(&self) -> Vec<(MonitorId, ActiveWallpaper)> {
        self.read()
            .active
            .iter()
            .map(|(m, w)| (m.clone(), w.clone()))
            .collect()
    }

    /// Assign a wallpaper to a monitor.
    pub fn set_active(&self, monitor: MonitorId, wallpaper: ActiveWallpaper) {
        {
            let mut state = self.write();
            state.active.insert(monitor.clone(), wallpaper.clone());
        }
        self.publish(EngineEvent::WallpaperApplied { monitor, wallpaper });
    }

    /// Remove the wallpaper assigned to a monitor.
    pub fn clear_active(&self, monitor: &MonitorId) {
        let removed = self.write().active.remove(monitor);
        if removed.is_some() {
            self.publish(EngineEvent::WallpaperCleared {
                monitor: monitor.clone(),
            });
        }
    }

    /// Current playback state.
    pub fn playback(&self) -> (PlaybackState, Option<WallpaperId>) {
        let state = self.read();
        (state.playback, state.playback_wallpaper.clone())
    }

    /// Update playback state, emitting [`EngineEvent::PlaybackChanged`].
    pub fn set_playback(&self, wallpaper_id: WallpaperId, playback: PlaybackState) {
        {
            let mut state = self.write();
            if state.playback == playback
                && state.playback_wallpaper.as_ref() == Some(&wallpaper_id)
            {
                return;
            }
            state.playback = playback;
            state.playback_wallpaper = Some(wallpaper_id.clone());
        }
        self.publish(EngineEvent::PlaybackChanged {
            wallpaper_id,
            state: playback,
        });
    }

    /// Emit a free-form error event (used for recoverable failures).
    pub fn report_error(&self, message: impl Into<String>) {
        let message = message.into();
        tracing::warn!(%message, "engine error reported");
        self.publish(EngineEvent::Error { message });
    }

    /// Notify subscribers that the monitor topology changed.
    pub fn notify_monitors_changed(&self) {
        self.publish(EngineEvent::MonitorsChanged);
    }

    /// Notify subscribers that Explorer restarted.
    pub fn notify_explorer_restarted(&self) {
        self.publish(EngineEvent::ExplorerRestarted);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn active(id: &str) -> ActiveWallpaper {
        ActiveWallpaper {
            wallpaper_id: id.to_string(),
            title: "Test".to_string(),
            kind: WallpaperKind::Static,
        }
    }

    #[test]
    fn status_changes_emit_events_once() {
        let coord = EngineCoordinator::new();
        let mut rx = coord.subscribe();

        coord.set_status(EngineStatus::Starting);
        coord.set_status(EngineStatus::Starting); // no-op, already set
        coord.set_status(EngineStatus::Running);

        let first = rx.try_recv().unwrap();
        assert_eq!(
            first,
            EngineEvent::StatusChanged {
                status: EngineStatus::Starting
            }
        );
        let second = rx.try_recv().unwrap();
        assert_eq!(
            second,
            EngineEvent::StatusChanged {
                status: EngineStatus::Running
            }
        );
        assert!(rx.try_recv().is_err(), "duplicate status must not emit");
    }

    #[test]
    fn active_wallpapers_are_tracked_per_monitor() {
        let coord = EngineCoordinator::new();
        let mut rx = coord.subscribe();

        coord.set_active("\\\\.\\DISPLAY1".into(), active("w1"));
        coord.set_active("\\\\.\\DISPLAY2".into(), active("w2"));

        assert_eq!(coord.active_wallpapers().len(), 2);
        assert!(matches!(
            rx.try_recv().unwrap(),
            EngineEvent::WallpaperApplied { .. }
        ));
        assert!(matches!(
            rx.try_recv().unwrap(),
            EngineEvent::WallpaperApplied { .. }
        ));

        coord.clear_active(&"\\\\.\\DISPLAY1".into());
        assert_eq!(coord.active_wallpapers().len(), 1);
        assert!(matches!(
            rx.try_recv().unwrap(),
            EngineEvent::WallpaperCleared { .. }
        ));

        // Clearing an unknown monitor does not emit.
        coord.clear_active(&"\\\\.\\DISPLAY1".into());
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn playback_changes_emit_events() {
        let coord = EngineCoordinator::new();
        let mut rx = coord.subscribe();

        coord.set_playback("w1".into(), PlaybackState::Playing);
        coord.set_playback("w1".into(), PlaybackState::Playing); // no-op
        coord.set_playback("w1".into(), PlaybackState::Paused);

        let first = rx.try_recv().unwrap();
        assert_eq!(
            first,
            EngineEvent::PlaybackChanged {
                wallpaper_id: "w1".into(),
                state: PlaybackState::Playing
            }
        );
        assert!(rx.try_recv().is_ok());
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn snapshot_reflects_state() {
        let coord = EngineCoordinator::new();
        coord.set_status(EngineStatus::Running);
        coord.set_active("\\\\.\\DISPLAY1".into(), active("w1"));
        let snap = coord.snapshot();
        assert_eq!(snap.status, EngineStatus::Running);
        assert_eq!(snap.active.len(), 1);
    }
}
