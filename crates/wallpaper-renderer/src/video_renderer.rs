//! Video wallpaper playback behind the desktop icons.
//!
//! One worker thread owns the host window and the GPU video pipeline for one
//! monitor. The worker loop drives playback: every few milliseconds it calls
//! [`VideoEngine::pump`], which decodes, drops or presents frames according
//! to the configured frame-rate cap ("smoothness"). Commands (pause, volume,
//! speed, FPS cap, stop) arrive over a channel and are applied between pumps.
//!
//! Recovery: the worker checks every loop turn whether the host window still
//! exists. Explorer restarts destroy the parent WorkerW and with it our host
//! window; the worker then shuts the engine down, creates a fresh host window
//! and re-opens the video, keeping the current play/pause state.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use wallpaper_core::{MonitorId, PlaybackState};
use windows_platform::{
    enable_precise_timers, pump_thread_messages, DesktopHost, VideoEngine,
};

use crate::{ApplyRequest, RenderError, WallpaperRenderer};

/// How long `apply` waits for the worker to open the file and start playback.
const STARTUP_TIMEOUT: Duration = Duration::from_secs(10);
/// Longest worker sleep while playing. The real sleep is computed from the
/// next frame time (`VideoEngine::next_wait`) so frames are presented on time
/// even on 144/240 Hz displays. Commands wake the wait immediately through
/// the channel, so this cap only bounds the idle wake-up rate.
const POLL_PLAYING: Duration = Duration::from_millis(100);
/// How often the worker logs the measured playback frame rate (diagnostics).
const STATS_INTERVAL: Duration = Duration::from_secs(3);
/// Worker poll interval while paused (no frames to pace).
const POLL_PAUSED: Duration = Duration::from_millis(100);

enum Command {
    Pause,
    Resume,
    Stop,
    SetVolume(u8),
    SetMuted(bool),
    SetRate(f64),
    SetFps(Option<u32>),
}

struct Config {
    path: PathBuf,
    monitor: Option<MonitorId>,
    loop_playback: bool,
    autoplay: bool,
}

fn encode(state: PlaybackState) -> u8 {
    match state {
        PlaybackState::Stopped => 0,
        PlaybackState::Playing => 1,
        PlaybackState::Paused => 2,
    }
}

fn decode(value: u8) -> PlaybackState {
    match value {
        1 => PlaybackState::Playing,
        2 => PlaybackState::Paused,
        _ => PlaybackState::Stopped,
    }
}

fn normalize_fps(fps: Option<u32>) -> Option<u32> {
    match fps {
        Some(fps) if fps > 0 => Some(fps.clamp(1, 240)),
        _ => None,
    }
}

pub struct VideoRenderer {
    commands: Mutex<Option<Sender<Command>>>,
    thread: Mutex<Option<JoinHandle<()>>>,
    status: Arc<AtomicU8>,
    /// Effective settings, kept here so they survive a re-attach.
    volume: Mutex<u8>,
    muted: AtomicBool,
    rate: Mutex<f64>,
    fps_cap: Mutex<Option<u32>>,
}

impl Default for VideoRenderer {
    fn default() -> Self {
        Self {
            commands: Mutex::new(None),
            thread: Mutex::new(None),
            status: Arc::new(AtomicU8::new(encode(PlaybackState::Stopped))),
            volume: Mutex::new(0),
            muted: AtomicBool::new(false),
            rate: Mutex::new(1.0),
            fps_cap: Mutex::new(None),
        }
    }
}

impl VideoRenderer {
    fn send(&self, command: Command) {
        if let Some(tx) = self.commands.lock().expect("video command lock").as_ref() {
            let _ = tx.send(command);
        }
    }

    /// Stop the worker (if any) and wait for it to release its resources.
    fn shutdown_worker(&mut self) {
        let tx = self.commands.lock().expect("video command lock").take();
        let handle = self.thread.lock().expect("video thread lock").take();
        drop(tx);
        if let Some(handle) = handle {
            let _ = handle.join();
        }
        self.status
            .store(encode(PlaybackState::Stopped), Ordering::Relaxed);
    }
}

impl WallpaperRenderer for VideoRenderer {
    fn apply(&mut self, request: &ApplyRequest) -> Result<(), RenderError> {
        self.shutdown_worker();

        if !request.path.exists() {
            return Err(RenderError::Unsupported(format!(
                "file does not exist: {}",
                request.path.display()
            )));
        }

        let config = Config {
            path: request.path.clone(),
            monitor: request.monitor.clone(),
            loop_playback: request.loop_playback,
            autoplay: true,
        };
        let volume = *self.volume.lock().expect("video volume lock");
        let muted = self.muted.load(Ordering::Relaxed);
        let rate = *self.rate.lock().expect("video rate lock");
        let fps_cap = *self.fps_cap.lock().expect("video fps lock");

        let (tx, rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();
        let status = self.status.clone();
        let worker_status = status.clone();

        let handle = thread::Builder::new()
            .name("cloudy-video".into())
            .spawn(move || {
                worker(
                    config,
                    rx,
                    ready_tx,
                    worker_status,
                    Settings {
                        volume,
                        muted,
                        rate,
                        fps_cap,
                    },
                )
            })
            .map_err(|err| RenderError::Playback(format!("could not start video thread: {err}")))?;

        match ready_rx.recv_timeout(STARTUP_TIMEOUT) {
            Ok(Ok(())) => {
                status.store(encode(PlaybackState::Playing), Ordering::Relaxed);
                *self.commands.lock().expect("video command lock") = Some(tx);
                *self.thread.lock().expect("video thread lock") = Some(handle);
                Ok(())
            }
            Ok(Err(message)) => {
                let _ = handle.join();
                Err(RenderError::Playback(message))
            }
            Err(_) => {
                // Worker never reported: ask it to stop and reap it.
                let _ = tx.send(Command::Stop);
                let _ = handle.join();
                Err(RenderError::Playback(
                    "video playback did not start in time".into(),
                ))
            }
        }
    }

    fn pause(&mut self) -> Result<(), RenderError> {
        self.send(Command::Pause);
        self.status
            .store(encode(PlaybackState::Paused), Ordering::Relaxed);
        Ok(())
    }

    fn resume(&mut self) -> Result<(), RenderError> {
        self.send(Command::Resume);
        self.status
            .store(encode(PlaybackState::Playing), Ordering::Relaxed);
        Ok(())
    }

    fn stop(&mut self) -> Result<(), RenderError> {
        self.shutdown_worker();
        Ok(())
    }

    fn set_volume(&mut self, volume: u8) -> Result<(), RenderError> {
        let volume = volume.min(100);
        *self.volume.lock().expect("video volume lock") = volume;
        self.send(Command::SetVolume(volume));
        Ok(())
    }

    fn set_muted(&mut self, muted: bool) -> Result<(), RenderError> {
        self.muted.store(muted, Ordering::Relaxed);
        self.send(Command::SetMuted(muted));
        Ok(())
    }

    fn set_playback_rate(&mut self, rate: f64) -> Result<(), RenderError> {
        let rate = if rate.is_finite() {
            rate.clamp(0.25, 4.0)
        } else {
            1.0
        };
        *self.rate.lock().expect("video rate lock") = rate;
        self.send(Command::SetRate(rate));
        Ok(())
    }

    fn set_fps_cap(&mut self, fps: Option<u32>) -> Result<(), RenderError> {
        let fps = normalize_fps(fps);
        *self.fps_cap.lock().expect("video fps lock") = fps;
        self.send(Command::SetFps(fps));
        Ok(())
    }

    fn status(&self) -> PlaybackState {
        decode(self.status.load(Ordering::Relaxed))
    }
}

impl Drop for VideoRenderer {
    fn drop(&mut self) {
        self.shutdown_worker();
    }
}

/// Mutable output settings shared between the renderer and its worker.
struct Settings {
    volume: u8,
    muted: bool,
    rate: f64,
    fps_cap: Option<u32>,
}

/// Open the host window and the engine, and return a live session.
fn open_session(
    config: &Config,
    settings: &Settings,
    paused: bool,
) -> Result<(DesktopHost, VideoEngine), String> {
    let host = DesktopHost::attach(config.monitor.as_deref()).map_err(|err| err.to_string())?;
    let mut engine = VideoEngine::new(host.raw()).map_err(|err| err.to_string())?;
    engine.open(&config.path).map_err(|err| err.to_string())?;
    engine
        .set_loop(config.loop_playback)
        .map_err(|err| err.to_string())?;
    engine
        .set_volume(settings.volume)
        .map_err(|err| err.to_string())?;
    engine
        .set_muted(settings.muted)
        .map_err(|err| err.to_string())?;
    engine.set_fps(settings.fps_cap);
    if (settings.rate - 1.0).abs() > f64::EPSILON {
        if let Err(err) = engine.set_playback_rate(settings.rate) {
            tracing::warn!(%err, rate = settings.rate, "playback speed not supported by this video");
        }
    }
    if paused {
        engine.pause().map_err(|err| err.to_string())?;
    } else {
        engine.play().map_err(|err| err.to_string())?;
    }
    Ok((host, engine))
}

/// Wait up to `wait` for a command. The wake-up time is a fixed deadline:
/// the thread blocks until 1.5 ms before it, then spins to the deadline.
/// Windows' default sleep step is ~15.6 ms (longer than one frame at 60+
/// fps), and even with 1 ms timers a sleep can return a little late. A
/// deadline-based spin keeps the wake-up within a fraction of a millisecond.
fn wait_for_command(rx: &Receiver<Command>, wait: Duration) -> Result<Command, RecvTimeoutError> {
    let deadline = Instant::now() + wait;
    let spin = Duration::from_micros(1500).min(wait);
    let block = wait.saturating_sub(spin);
    if block > Duration::from_millis(1) {
        match rx.recv_timeout(block) {
            Ok(command) => return Ok(command),
            Err(RecvTimeoutError::Disconnected) => return Err(RecvTimeoutError::Disconnected),
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
    loop {
        match rx.try_recv() {
            Ok(command) => return Ok(command),
            Err(mpsc::TryRecvError::Disconnected) => return Err(RecvTimeoutError::Disconnected),
            Err(mpsc::TryRecvError::Empty) => {}
        }
        if Instant::now() >= deadline {
            return Err(RecvTimeoutError::Timeout);
        }
        std::hint::spin_loop();
    }
}

/// Playback timing sample sent to a separate logger thread, so formatting
/// and writing the log line never stall the frame pace.
struct StatsLog {
    monitor: String,
    fps: f64,
    decoded_fps: f64,
    decode_ms: f64,
    present_ms: f64,
    gap_max_ms: f64,
    late_max_ms: f64,
    present_hr: i32,
}

/// Start the thread that writes the playback frame-rate log lines.
fn start_stats_logger() -> Sender<StatsLog> {
    let (tx, rx) = mpsc::channel::<StatsLog>();
    let _ = thread::Builder::new()
        .name("cloudy-video-log".into())
        .spawn(move || {
            while let Ok(sample) = rx.recv() {
                tracing::info!(
                    fps = format!("{:.1}", sample.fps),
                    decoded_fps = format!("{:.1}", sample.decoded_fps),
                    decode_ms = format!("{:.1}", sample.decode_ms),
                    present_ms = format!("{:.1}", sample.present_ms),
                    gap_max_ms = format!("{:.1}", sample.gap_max_ms),
                    late_max_ms = format!("{:.1}", sample.late_max_ms),
                    present_hr = format!("0x{:08X}", sample.present_hr as u32),
                    monitor = %sample.monitor,
                    "video playback frame rate"
                );
            }
        });
    tx
}

/// Worker thread: owns the session for one monitor target.
fn worker(
    config: Config,
    rx: Receiver<Command>,
    ready: Sender<Result<(), String>>,
    status: Arc<AtomicU8>,
    mut settings: Settings,
) {
    enable_precise_timers();
    let mut paused = !config.autoplay;
    let mut ready_sent = false;
    let mut error_logged = false;
    let mut session: Option<(DesktopHost, VideoEngine)> = None;
    let mut stats_at = Instant::now();
    let stats_log = start_stats_logger();

    loop {
        // (Re)create the session when there is none yet, or when the host
        // window vanished (Explorer restart).
        let needs_session = match session.as_ref() {
            Some((host, _)) => !host.is_alive(),
            None => true,
        };
        if needs_session {
            if let Some((host, engine)) = session.take() {
                engine.shutdown();
                drop(host);
            }
            if ready_sent {
                tracing::warn!("desktop host lost; re-attaching video wallpaper");
                // Give Explorer a moment to settle before retrying.
                thread::sleep(Duration::from_millis(500));
            }
            match open_session(&config, &settings, paused) {
                Ok(new_session) => {
                    tracing::info!(
                        path = %config.path.display(),
                        monitor = config.monitor.as_deref().unwrap_or("primary"),
                        paused,
                        fps_cap = ?settings.fps_cap,
                        "video wallpaper playing"
                    );
                    if !ready_sent {
                        ready_sent = true;
                        let _ = ready.send(Ok(()));
                    }
                    status.store(
                        encode(if paused {
                            PlaybackState::Paused
                        } else {
                            PlaybackState::Playing
                        }),
                        Ordering::Relaxed,
                    );
                    session = Some(new_session);
                    error_logged = false;
                }
                Err(message) => {
                    if !ready_sent {
                        let _ = ready.send(Err(message));
                        return;
                    }
                    tracing::warn!(%message, "could not re-attach video wallpaper; will retry");
                }
            }
        }

        // Pace frames while playing; cheap no-op when paused.
        if let Some((_, engine)) = session.as_mut() {
            engine.pump();
            if engine.is_playing() && stats_at.elapsed() >= STATS_INTERVAL {
                let secs = stats_at.elapsed().as_secs_f64();
                let (frames, decoded, read_time, present_time, present_hr, max_gap, max_late) =
                    engine.take_stats();
                if secs > 0.0 {
                    let _ = stats_log.send(StatsLog {
                        monitor: config.monitor.as_deref().unwrap_or("primary").to_string(),
                        fps: frames as f64 / secs,
                        decoded_fps: decoded as f64 / secs,
                        decode_ms: read_time.as_secs_f64() * 1000.0 / secs,
                        present_ms: present_time.as_secs_f64() * 1000.0 / secs,
                        gap_max_ms: max_gap.as_secs_f64() * 1000.0,
                        late_max_ms: max_late.as_secs_f64() * 1000.0,
                        present_hr,
                    });
                }
                stats_at = Instant::now();
            }
            if let Some(err) = engine.last_error() {
                if !error_logged {
                    error_logged = true;
                    tracing::error!(%err, path = %config.path.display(), "video playback error");
                }
            }
            if let Some(code) = engine.error_code() {
                if !error_logged {
                    error_logged = true;
                    tracing::error!(error_code = code, "audio engine reported an error");
                }
            }
        }

        // Keep the host window responsive (paint, shell notifications, ...).
        pump_thread_messages();

        let wait = match session.as_ref() {
            Some((_, engine)) if engine.is_playing() => engine
                .next_wait()
                .clamp(Duration::from_micros(200), POLL_PLAYING),
            Some(_) => POLL_PAUSED,
            None => Duration::from_secs(1),
        };
        match wait_for_command(&rx, wait) {
            Ok(Command::Stop) | Err(RecvTimeoutError::Disconnected) => {
                if let Some((host, engine)) = session.take() {
                    engine.shutdown();
                    drop(host);
                }
                status.store(encode(PlaybackState::Stopped), Ordering::Relaxed);
                tracing::debug!("video wallpaper stopped");
                return;
            }
            Ok(Command::Pause) => {
                paused = true;
                if let Some((_, engine)) = session.as_mut() {
                    if let Err(err) = engine.pause() {
                        tracing::warn!(%err, "pause failed");
                    }
                }
                status.store(encode(PlaybackState::Paused), Ordering::Relaxed);
            }
            Ok(Command::Resume) => {
                paused = false;
                if let Some((_, engine)) = session.as_mut() {
                    if let Err(err) = engine.play() {
                        tracing::warn!(%err, "resume failed");
                    }
                }
                status.store(encode(PlaybackState::Playing), Ordering::Relaxed);
            }
            Ok(Command::SetVolume(next)) => {
                settings.volume = next.min(100);
                if let Some((_, engine)) = session.as_mut() {
                    if let Err(err) = engine.set_volume(settings.volume) {
                        tracing::warn!(%err, "volume change failed");
                    }
                }
            }
            Ok(Command::SetMuted(next)) => {
                settings.muted = next;
                if let Some((_, engine)) = session.as_mut() {
                    if let Err(err) = engine.set_muted(settings.muted) {
                        tracing::warn!(%err, "mute change failed");
                    }
                }
            }
            Ok(Command::SetRate(next)) => {
                settings.rate = next;
                if let Some((_, engine)) = session.as_mut() {
                    if let Err(err) = engine.set_playback_rate(settings.rate) {
                        tracing::warn!(%err, rate = settings.rate, "playback speed change failed");
                    }
                }
            }
            Ok(Command::SetFps(next)) => {
                settings.fps_cap = next;
                if let Some((_, engine)) = session.as_mut() {
                    engine.set_fps(settings.fps_cap);
                }
                tracing::info!(fps_cap = ?settings.fps_cap, "video smoothness changed");
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wallpaper_core::WallpaperKind;
    use wallpaper_settings::WallpaperPosition;

    fn request(path: PathBuf) -> ApplyRequest {
        ApplyRequest {
            wallpaper_id: "v1".into(),
            kind: WallpaperKind::Video,
            path,
            monitor: None,
            position: WallpaperPosition::Fill,
            volume: 0,
            muted: true,
            loop_playback: true,
        }
    }

    #[test]
    fn starts_stopped() {
        let renderer = VideoRenderer::default();
        assert_eq!(renderer.status(), PlaybackState::Stopped);
    }

    #[test]
    fn apply_rejects_missing_files() {
        let mut renderer = VideoRenderer::default();
        let err = renderer
            .apply(&request(PathBuf::from(r"C:\definitely\not\here.mp4")))
            .unwrap_err();
        assert!(matches!(err, RenderError::Unsupported(_)));
        assert_eq!(renderer.status(), PlaybackState::Stopped);
    }

    #[test]
    fn controls_without_a_session_are_safe() {
        let mut renderer = VideoRenderer::default();
        renderer.pause().unwrap();
        renderer.resume().unwrap();
        renderer.set_volume(250).unwrap();
        renderer.set_muted(true).unwrap();
        renderer.set_playback_rate(99.0).unwrap();
        renderer.set_fps_cap(Some(30)).unwrap();
        renderer.stop().unwrap();
        assert_eq!(renderer.status(), PlaybackState::Stopped);
        assert_eq!(*renderer.volume.lock().unwrap(), 100);
        assert!(renderer.muted.load(Ordering::Relaxed));
        assert_eq!(*renderer.rate.lock().unwrap(), 4.0);
        assert_eq!(*renderer.fps_cap.lock().unwrap(), Some(30));
    }

    #[test]
    fn fps_normalization() {
        assert_eq!(normalize_fps(Some(0)), None);
        assert_eq!(normalize_fps(None), None);
        assert_eq!(normalize_fps(Some(24)), Some(24));
        assert_eq!(normalize_fps(Some(1000)), Some(240));
    }

    #[test]
    fn state_encoding_round_trips() {
        for state in [
            PlaybackState::Stopped,
            PlaybackState::Playing,
            PlaybackState::Paused,
        ] {
            assert_eq!(decode(encode(state)), state);
        }
    }
}
