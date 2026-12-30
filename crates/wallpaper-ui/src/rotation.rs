//! Playlist rotation scheduler.
//!
//! One background tick loop advances the active playlist on its interval,
//! applying each wallpaper through the exact same code path as the
//! user-facing `apply_wallpaper` command. The scheduler never holds a lock
//! across an apply, and a broken entry is skipped (and reported) instead of
//! stopping the rotation.

use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::commands::{self, CommandError};
use crate::state::AppState;

/// How often the scheduler checks whether a rotation is due. Sub-second so
/// intervals feel accurate without spinning the CPU.
const TICK: Duration = Duration::from_millis(500);

/// Mutable scheduler state shared with commands and the tray.
#[derive(Debug, Default)]
pub struct RotationState {
    pub playlist_id: Option<String>,
    pub monitor: Option<String>,
    pub current: Option<String>,
    pub interval_secs: u64,
    pub next_due: Option<Instant>,
}

impl RotationState {
    pub fn is_active(&self) -> bool {
        self.playlist_id.is_some()
    }

    fn stop(&mut self) {
        *self = Self::default();
    }
}

/// Rotation snapshot returned to the frontend.
#[derive(Debug, Clone, Serialize)]
pub struct RotationStatus {
    pub active: bool,
    pub playlist_id: Option<String>,
    pub playlist_name: Option<String>,
    pub monitor: Option<String>,
    pub current_wallpaper_id: Option<String>,
    pub current_title: Option<String>,
    /// Seconds until the next automatic swap (0 when inactive or due now).
    pub next_in_secs: u64,
    pub interval_secs: u64,
}

/// Spawn the background tick loop. Called once during app setup.
pub fn spawn(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(TICK).await;
            if let Err(err) = tick(&app) {
                tracing::warn!(%err, "rotation tick failed");
            }
        }
    });
    tracing::debug!("rotation scheduler started");
}

/// One scheduler pass: advance if the active playlist is due.
fn tick(app: &AppHandle) -> Result<(), CommandError> {
    let state = app.state::<AppState>();

    let (playlist_id, monitor, next_due) = {
        let rot = state.rotation.lock().expect("rotation lock poisoned");
        (rot.playlist_id.clone(), rot.monitor.clone(), rot.next_due)
    };
    let Some(playlist_id) = playlist_id else {
        return Ok(()); // nothing rotating
    };
    let Some(next_due) = next_due else {
        return Ok(());
    };
    if Instant::now() < next_due {
        return Ok(());
    }

    advance_due(app, &state, &playlist_id, monitor.as_deref())
}

/// Compute and apply the next wallpaper of `playlist_id`.
///
/// `force` skips the deadline check (used by "Next wallpaper").
pub fn advance_due(
    app: &AppHandle,
    state: &AppState,
    playlist_id: &str,
    monitor: Option<&str>,
) -> Result<(), CommandError> {
    // Snapshot what we need, then release the locks before applying.
    let (current, interval_secs) = {
        let rot = state.rotation.lock().expect("rotation lock poisoned");
        (rot.current.clone(), rot.interval_secs)
    };

    let next_id = {
        let store = state.playlists.lock().expect("playlists lock poisoned");
        let Some(playlist) = store.get(playlist_id) else {
            // Playlist was deleted while rotating: stop cleanly.
            state
                .rotation
                .lock()
                .expect("rotation lock poisoned")
                .stop();
            emit_status(app);
            tracing::info!("rotation stopped: playlist deleted");
            return Ok(());
        };
        let mut rng = rand::rng();
        playlist.next_after(current.as_deref(), &mut rng)
    };

    let Some(next_id) = next_id else {
        // Sequence finished (repeat = off).
        state
            .rotation
            .lock()
            .expect("rotation lock poisoned")
            .stop();
        emit_status(app);
        tracing::info!("rotation finished: repeat is off");
        return Ok(());
    };

    // Apply first, then advance the cursor: a failed apply still moves the
    // sequence forward so one broken file cannot wedge the rotation.
    let apply_result = commands::apply_wallpaper_inner(app, state, &next_id, monitor);

    {
        let mut rot = state.rotation.lock().expect("rotation lock poisoned");
        rot.current = Some(next_id.clone());
        rot.next_due = Some(Instant::now() + Duration::from_secs(interval_secs.max(1)));
    }

    match apply_result {
        Ok(()) => {
            tracing::debug!(wallpaper = %next_id, "rotation advanced");
        }
        Err(err) => {
            state
                .engine
                .report_error(format!("Playlist rotation skipped a wallpaper: {err}"));
            tracing::warn!(%err, wallpaper = %next_id, "rotation apply failed; skipping");
        }
    }
    emit_status(app);
    Ok(())
}

/// Start rotating `playlist_id`: validates it, applies the first wallpaper
/// immediately and arms the deadline.
pub fn start(
    app: &AppHandle,
    playlist_id: &str,
    monitor: Option<String>,
) -> Result<RotationStatus, CommandError> {
    let state = app.state::<AppState>();

    let (first_id, interval_secs) = {
        let store = state.playlists.lock().expect("playlists lock poisoned");
        let playlist = store
            .get(playlist_id)
            .ok_or_else(|| CommandError::new(format!("playlist not found: {playlist_id}")))?;
        if playlist.wallpapers.is_empty() {
            return Err(CommandError::new(
                "playlist is empty — add at least one wallpaper",
            ));
        }
        let mut rng = rand::rng();
        let first = playlist
            .next_after(None, &mut rng)
            .ok_or_else(|| CommandError::new("playlist has no playable wallpaper"))?;
        (first, playlist.interval_secs)
    };

    commands::apply_wallpaper_inner(app, &state, &first_id, monitor.as_deref())?;

    {
        let mut rot = state.rotation.lock().expect("rotation lock poisoned");
        rot.playlist_id = Some(playlist_id.to_string());
        rot.monitor = monitor;
        rot.current = Some(first_id);
        rot.interval_secs = interval_secs;
        rot.next_due = Some(Instant::now() + Duration::from_secs(interval_secs.max(1)));
    }
    emit_status(app);
    tracing::info!(playlist = %playlist_id, interval_secs, "rotation started");
    Ok(status(&state))
}

/// Stop rotating; the current wallpaper stays applied.
pub fn stop(app: &AppHandle) -> RotationStatus {
    let state = app.state::<AppState>();
    let was_active = {
        let mut rot = state.rotation.lock().expect("rotation lock poisoned");
        let active = rot.is_active();
        rot.stop();
        active
    };
    if was_active {
        tracing::info!("rotation stopped");
    }
    emit_status(app);
    status(&state)
}

/// Current rotation snapshot.
pub fn status(state: &AppState) -> RotationStatus {
    let (playlist_id, monitor, current, interval_secs, next_in_secs) = {
        let rot = state.rotation.lock().expect("rotation lock poisoned");
        let next_in = rot
            .next_due
            .map(|due| due.saturating_duration_since(Instant::now()).as_secs())
            .unwrap_or(0);
        (
            rot.playlist_id.clone(),
            rot.monitor.clone(),
            rot.current.clone(),
            rot.interval_secs,
            next_in,
        )
    };

    let playlist_name = playlist_id.as_ref().and_then(|id| {
        state
            .playlists
            .lock()
            .expect("playlists lock poisoned")
            .get(id)
            .map(|p| p.name.clone())
    });

    let current_title = current.as_ref().and_then(|id| {
        state
            .library
            .lock()
            .expect("library lock poisoned")
            .get(id)
            .map(|e| e.title.clone())
    });

    RotationStatus {
        active: playlist_id.is_some(),
        playlist_id,
        playlist_name,
        monitor,
        current_wallpaper_id: current,
        current_title,
        next_in_secs,
        interval_secs,
    }
}

/// Push the current status to the frontend.
fn emit_status(app: &AppHandle) {
    let state = app.state::<AppState>();
    let snapshot = status(&state);
    if let Err(err) = app.emit("rotation-changed", &snapshot) {
        tracing::debug!(%err, "rotation event dropped");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_state_is_inactive() {
        let rot = RotationState::default();
        assert!(!rot.is_active());
        assert!(rot.next_due.is_none());
    }

    #[test]
    fn stop_clears_every_field() {
        let mut rot = RotationState {
            playlist_id: Some("p".into()),
            monitor: Some("\\\\.\\DISPLAY1".into()),
            current: Some("w".into()),
            interval_secs: 60,
            next_due: Some(Instant::now()),
        };
        assert!(rot.is_active());
        rot.stop();
        assert!(!rot.is_active());
        assert!(rot.monitor.is_none());
        assert_eq!(rot.interval_secs, 0);
    }

    #[test]
    fn status_of_loaded_state_is_inactive() {
        // AppState::load() reads the real (harmless) data dir; a fresh process
        // never has a rotation armed, so status must report inactive.
        let state = AppState::load();
        let s = status(&state);
        assert!(!s.active);
        assert!(s.playlist_id.is_none());
        assert_eq!(s.next_in_secs, 0);
    }

    #[test]
    fn status_serializes_for_the_frontend() {
        let state = AppState::load();
        let json = serde_json::to_value(status(&state)).unwrap();
        assert!(json.get("active").is_some());
        assert!(json.get("next_in_secs").is_some());
        assert!(json.get("interval_secs").is_some());
    }
}
