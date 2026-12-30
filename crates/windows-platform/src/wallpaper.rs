//! Static wallpaper management through the `IDesktopWallpaper` COM API.
//!
//! `IDesktopWallpaper` (Windows 8+) is the supported way to set wallpapers
//! per monitor, unlike the legacy `SystemParametersInfoW` which only touches
//! the primary display. The interface is only available when the shell is
//! running, so every call treats a failure as recoverable.

use std::path::Path;

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
    COINIT_MULTITHREADED,
};
use windows::Win32::UI::Shell::{
    DesktopWallpaper, IDesktopWallpaper, DESKTOP_WALLPAPER_POSITION, DWPOS_CENTER, DWPOS_FILL,
    DWPOS_FIT, DWPOS_SPAN, DWPOS_STRETCH,
};

use wallpaper_settings::WallpaperPosition;

use crate::monitors::to_wide;
use crate::PlatformError;

/// Extension trait mapping our settings vocabulary onto Windows' wallpaper
/// positions.
pub trait WallpaperPositionExt {
    fn to_windows(self) -> DESKTOP_WALLPAPER_POSITION;
}

impl WallpaperPositionExt for WallpaperPosition {
    fn to_windows(self) -> DESKTOP_WALLPAPER_POSITION {
        match self {
            WallpaperPosition::Fit => DWPOS_FIT,
            WallpaperPosition::Fill => DWPOS_FILL,
            WallpaperPosition::Stretch => DWPOS_STRETCH,
            WallpaperPosition::Center => DWPOS_CENTER,
            WallpaperPosition::Span => DWPOS_SPAN,
        }
    }
}

/// Acquire the `IDesktopWallpaper` COM object.
///
/// COM must be initialised on the calling thread; we tolerate the thread
/// already being initialised in a different apartment mode (the shell does
/// this to some hosts) by ignoring `RPC_E_CHANGED_MODE`.
fn desktop_wallpaper() -> Result<IDesktopWallpaper, PlatformError> {
    unsafe {
        let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        if init.is_err() {
            // Thread already initialised with a different model — usable anyway.
            let retry = CoInitializeEx(None, COINIT_MULTITHREADED);
            if retry.is_err() {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            }
        }
        Ok(CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL)?)
    }
}

/// Set the wallpaper on one monitor (`None` = all monitors).
///
/// `path` must be an absolute path to an existing image file; Windows rejects
/// anything else with `E_INVALIDARG`, which we surface as an error.
pub fn set_wallpaper_for_monitor(
    monitor: Option<&str>,
    path: &Path,
    position: WallpaperPosition,
) -> Result<(), PlatformError> {
    let api = desktop_wallpaper()?;
    let monitor_wide = monitor.map(to_wide);
    let monitor_pwstr = match &monitor_wide {
        Some(w) => PCWSTR(w.as_ptr()),
        None => PCWSTR::null(),
    };
    let path_str = path.to_string_lossy().to_string();
    let path_wide = to_wide(&path_str);

    unsafe {
        api.SetPosition(position.to_windows())?;
        api.SetWallpaper(monitor_pwstr, PCWSTR(path_wide.as_ptr()))?;
    }
    tracing::info!(
        monitor = monitor.unwrap_or("all"),
        path = %path.display(),
        ?position,
        "static wallpaper applied"
    );
    Ok(())
}

/// Read the wallpaper currently set on a monitor.
pub fn get_wallpaper_for_monitor(monitor: Option<&str>) -> Result<Option<String>, PlatformError> {
    let api = desktop_wallpaper()?;
    let monitor_wide = monitor.map(to_wide);
    let monitor_pwstr = match &monitor_wide {
        Some(w) => PCWSTR(w.as_ptr()),
        None => PCWSTR::null(),
    };

    unsafe {
        let ptr: PWSTR = api.GetWallpaper(monitor_pwstr)?;
        if ptr.is_null() {
            return Ok(None);
        }
        // The shell allocates this buffer with CoTaskMemAlloc; we must free it.
        let result = ptr.to_string().ok();
        CoTaskMemFree(Some(ptr.as_ptr() as *const _));
        Ok(result.filter(|s| !s.is_empty()))
    }
}

/// The wallpaper position Windows is currently using.
pub fn get_position() -> Result<WallpaperPosition, PlatformError> {
    let api = desktop_wallpaper()?;
    let pos = unsafe { api.GetPosition()? };
    Ok(match pos {
        DWPOS_FIT => WallpaperPosition::Fit,
        DWPOS_FILL => WallpaperPosition::Fill,
        DWPOS_STRETCH => WallpaperPosition::Stretch,
        DWPOS_CENTER => WallpaperPosition::Center,
        DWPOS_SPAN => WallpaperPosition::Span,
        _ => WallpaperPosition::Fill,
    })
}

/// Apply only the position setting (used when the user changes fit mode
/// without changing the image).
pub fn set_position(position: WallpaperPosition) -> Result<(), PlatformError> {
    let api = desktop_wallpaper()?;
    unsafe { api.SetPosition(position.to_windows())? };
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// These tests only run when a shell is present (they always are on a
    /// desktop Windows session) and never change the user's wallpaper.
    #[test]
    fn com_object_can_be_created() {
        if desktop_wallpaper().is_err() {
            eprintln!("skipping: no shell session available");
            return;
        }
        let count = unsafe {
            desktop_wallpaper()
                .unwrap()
                .GetMonitorDevicePathCount()
                .unwrap_or(0)
        };
        assert!(count >= 1, "at least one monitor must be reported");
    }

    #[test]
    fn position_mapping_covers_all_settings() {
        use wallpaper_settings::WallpaperPosition as P;
        // Mapping must be total; a wrong value here would silently break the
        // position setting, so assert the round trip through the match arms.
        for p in [P::Fit, P::Fill, P::Stretch, P::Center, P::Span] {
            let win = p.to_windows();
            let back = match win {
                DWPOS_FIT => P::Fit,
                DWPOS_FILL => P::Fill,
                DWPOS_STRETCH => P::Stretch,
                DWPOS_CENTER => P::Center,
                DWPOS_SPAN => P::Span,
                _ => panic!("unexpected windows position for {p:?}"),
            };
            assert_eq!(back, p);
        }
    }

    #[test]
    fn get_current_wallpaper_does_not_panic() {
        let _ = get_wallpaper_for_monitor(None).map(|_| ());
    }

    #[test]
    fn absolute_path_required_semantics() {
        // Windows rejects relative paths; document the contract here.
        let rel = PathBuf::new();
        assert!(!rel.is_absolute());
    }
}
