//! Structured logging setup: daily rolling files plus stdout in debug builds.
//!
//! Logs land in `%APPDATA%\CloudyWallpaperEngine\logs\` so field reports can
//! be inspected without attaching a debugger.

use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::EnvFilter;

use crate::state::AppPaths;

/// Install the global tracing subscriber. Safe to call once; later calls are
/// ignored by the subscriber registry.
pub fn init() {
    let paths = AppPaths::resolve();
    let _ = std::fs::create_dir_all(&paths.log_dir);

    let env_filter = EnvFilter::try_from_default_env()
        .or_else(|_| EnvFilter::try_new("info,wallpaper_ui=debug,wallpaper_renderer=debug"))
        .unwrap_or_else(|_| EnvFilter::new("info"));

    let file_appender = tracing_appender::rolling::daily(&paths.log_dir, "cloudy.log");
    let (file_writer, _guard) = tracing_appender::non_blocking(file_appender);
    // The guard must live as long as the process; dropping it would stop file
    // writes. `mem::forget` keeps the worker thread alive until exit.
    std::mem::forget(_guard);

    let stdout_layer = tracing_subscriber::fmt::layer()
        .with_writer(std::io::stdout)
        .with_ansi(cfg!(debug_assertions));
    let file_layer = tracing_subscriber::fmt::layer()
        .with_writer(file_writer)
        .with_ansi(false);

    let _ = tracing_subscriber::registry()
        .with(env_filter)
        .with(stdout_layer)
        .with(file_layer)
        .try_init();
}
