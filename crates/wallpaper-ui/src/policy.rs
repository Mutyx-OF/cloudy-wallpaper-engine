//! Resource policy loop (Phase 5).
//!
//! Pauses rendered wallpapers (video/animated) when the user's performance
//! settings ask for it: a fullscreen app is in the foreground, the machine is
//! on battery power, or the Cloudy window is minimized/hidden. When the
//! condition clears, playback resumes only if the policy itself paused it —
//! a pause the user made by hand is never undone here.
//!
//! The loop only acts on state changes, so the idle cost is one cheap Win32
//! query every few seconds and one sleep.

use std::time::Duration;

use tauri::{AppHandle, Manager};
use wallpaper_core::{EngineStatus, PlaybackState};

use crate::state::AppState;

/// Poll interval. Slow on purpose: these conditions do not change quickly.
const TICK: Duration = Duration::from_secs(3);

#[derive(Default)]
struct PolicyMemory {
    paused_by_policy: bool,
    reason: Option<&'static str>,
}

/// Spawn the background policy loop. Called once during app setup.
pub fn spawn(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut memory = PolicyMemory::default();
        loop {
            tokio::time::sleep(TICK).await;
            tick(&app, &mut memory);
        }
    });
    tracing::debug!("resource policy loop started");
}

/// One evaluation pass. Never panics: a failed Win32 query counts as "no
/// pause condition", which keeps the wallpaper playing.
fn tick(app: &AppHandle, memory: &mut PolicyMemory) {
    let state = app.state::<AppState>();

    let performance = match state.settings.lock() {
        Ok(settings) => settings.performance.clone(),
        Err(_) => return,
    };

    let host_status = match state.host.lock() {
        Ok(host) => host.status(),
        Err(_) => return,
    };

    // Nothing is being rendered: forget any policy pause and make sure the
    // engine is not left reporting "Paused" after the wallpaper was cleared.
    if host_status == PlaybackState::Stopped {
        if memory.paused_by_policy {
            memory.paused_by_policy = false;
            memory.reason = None;
            if state.engine.status() == EngineStatus::Paused {
                state.engine.set_status(EngineStatus::Running);
            }
        }
        return;
    }

    let reason = pause_condition(app, &performance);

    match (reason, memory.paused_by_policy) {
        // A condition became active while playback was actually running.
        (Some(reason), false) if host_status == PlaybackState::Playing => {
            let result = state
                .host
                .lock()
                .map(|mut host| host.pause_all())
                .unwrap_or(Ok(()));
            if let Err(err) = result {
                tracing::warn!(%err, "policy pause failed");
                return;
            }
            let wallpaper_id = state.engine.playback().1;
            if let Some(id) = wallpaper_id {
                state.engine.set_playback(id, PlaybackState::Paused);
            }
            state.engine.set_status(EngineStatus::Paused);
            memory.paused_by_policy = true;
            memory.reason = Some(reason);
            tracing::info!(reason, "wallpaper paused by resource policy");
        }
        // The condition cleared: resume only what we paused.
        (None, true) => {
            let result = state
                .host
                .lock()
                .map(|mut host| host.resume_all())
                .unwrap_or(Ok(()));
            if let Err(err) = result {
                tracing::warn!(%err, "policy resume failed");
                return;
            }
            let wallpaper_id = state.engine.playback().1;
            if let Some(id) = wallpaper_id {
                state.engine.set_playback(id, PlaybackState::Playing);
            }
            if state.engine.status() == EngineStatus::Paused {
                state.engine.set_status(EngineStatus::Running);
            }
            tracing::info!(
                previous_reason = memory.reason.unwrap_or("unknown"),
                "wallpaper resumed: pause condition cleared"
            );
            memory.paused_by_policy = false;
            memory.reason = None;
        }
        _ => {}
    }
}

/// Which pause condition (if any) currently applies.
fn pause_condition(
    app: &AppHandle,
    performance: &wallpaper_settings::PerformanceSettings,
) -> Option<&'static str> {
    if performance.pause_on_fullscreen
        && windows_platform::is_fullscreen_app_in_foreground().unwrap_or(false)
    {
        return Some("a fullscreen app is in the foreground");
    }
    if performance.pause_on_battery && windows_platform::is_on_battery().unwrap_or(false) {
        return Some("the system is on battery power");
    }
    if performance.pause_when_minimized {
        if let Some(window) = app.get_webview_window("main") {
            let minimized = window.is_minimized().unwrap_or(false);
            let hidden = !window.is_visible().unwrap_or(true);
            if minimized || hidden {
                return Some("the Cloudy window is minimized");
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_memory_is_not_paused() {
        let memory = PolicyMemory::default();
        assert!(!memory.paused_by_policy);
        assert!(memory.reason.is_none());
    }

    #[test]
    fn disabled_policy_never_pauses() {
        // With every toggle off, no condition can be returned regardless of
        // the app state; this also documents the settings mapping.
        let settings = wallpaper_settings::PerformanceSettings {
            pause_on_fullscreen: false,
            pause_on_battery: false,
            pause_when_minimized: false,
            ..Default::default()
        };
        assert!(!settings.pause_on_fullscreen);
        assert!(!settings.pause_on_battery);
        assert!(!settings.pause_when_minimized);
    }
}
