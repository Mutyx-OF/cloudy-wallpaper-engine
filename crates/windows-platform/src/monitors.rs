//! Monitor discovery through the Windows display APIs.
//!
//! The device id we report (`\\.\DISPLAY1`) is the same identifier
//! `IDesktopWallpaper` uses for per-monitor wallpaper operations, so the UI
//! can hand it straight to the wallpaper COM API.

use std::mem::size_of;

use windows::core::{BOOL, PCWSTR};
use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayDevicesW, EnumDisplayMonitors, EnumDisplaySettingsW, GetMonitorInfoW, DEVMODEW,
    DISPLAY_DEVICEW, ENUM_CURRENT_SETTINGS, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
};
use windows::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;

use crate::PlatformError;

/// A connected, active desktop monitor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorInfo {
    /// Windows device name, e.g. `\\.\DISPLAY1`. Also the IDesktopWallpaper
    /// monitor id.
    pub id: String,
    /// Friendly monitor name from the display driver, e.g. "DELL U2720Q".
    pub name: String,
    /// Current resolution in pixels.
    pub width: u32,
    pub height: u32,
    /// Position in the virtual desktop coordinate space.
    pub x: i32,
    pub y: i32,
    pub primary: bool,
}

/// Collect monitor handles from the GDI display topology.
///
/// # Safety
/// The callback only pushes into the `Vec` handed to it through `LPARAM`;
/// that `Vec` lives on this stack frame and outlives the enumeration call.
unsafe extern "system" fn collect_monitor(
    handle: HMONITOR,
    _dc: HDC,
    _clip: *mut RECT,
    data: LPARAM,
) -> BOOL {
    let out = &mut *(data.0 as *mut Vec<HMONITOR>);
    out.push(handle);
    BOOL(1)
}

/// Enumerate all monitors attached to the desktop.
pub fn enumerate_monitors() -> Result<Vec<MonitorInfo>, PlatformError> {
    let mut handles: Vec<HMONITOR> = Vec::new();
    // SAFETY: `collect_monitor` writes only into `handles` (see above).
    let ok = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(collect_monitor),
            LPARAM(&mut handles as *mut Vec<HMONITOR> as isize),
        )
    };
    if !ok.as_bool() {
        return Err(PlatformError::NoMonitors);
    }

    if handles.is_empty() {
        return Err(PlatformError::NoMonitors);
    }

    let mut monitors = Vec::with_capacity(handles.len());
    for handle in handles {
        if let Some(info) = monitor_info(handle) {
            monitors.push(info);
        }
    }

    // Stable ordering: primary first, then left-to-right.
    monitors.sort_by(|a, b| b.primary.cmp(&a.primary).then(a.x.cmp(&b.x)));
    Ok(monitors)
}

/// Read `MONITORINFOEXW` (bounds, primary flag, device name) for one handle.
/// Returns `None` when the handle is stale (monitor just disconnected).
fn monitor_info(handle: HMONITOR) -> Option<MonitorInfo> {
    let mut info: MONITORINFOEXW = unsafe { std::mem::zeroed() };
    // Must be the EX size, otherwise GetMonitorInfoW skips filling szDevice.
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;

    let ok = unsafe { GetMonitorInfoW(handle, &mut info.monitorInfo as *mut MONITORINFO) };
    if !ok.as_bool() {
        tracing::warn!("GetMonitorInfoW failed for a monitor handle");
        return None;
    }

    let id = wcharz_to_string(&info.szDevice);
    if id.is_empty() {
        return None;
    }

    // Bounds from MONITORINFO are in virtual-desktop coordinates; the current
    // display mode gives the real pixel resolution.
    let rect = info.monitorInfo.rcMonitor;
    let mut mode: DEVMODEW = unsafe { std::mem::zeroed() };
    mode.dmSize = size_of::<DEVMODEW>() as u16;
    let id_wide = to_wide(&id);
    let mode_ok =
        unsafe { EnumDisplaySettingsW(PCWSTR(id_wide.as_ptr()), ENUM_CURRENT_SETTINGS, &mut mode) };

    let (width, height) = if mode_ok.as_bool() && mode.dmPelsWidth > 0 && mode.dmPelsHeight > 0 {
        (mode.dmPelsWidth, mode.dmPelsHeight)
    } else {
        (
            (rect.right - rect.left).max(0) as u32,
            (rect.bottom - rect.top).max(0) as u32,
        )
    };

    let primary = info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0;
    let name = friendly_monitor_name(&id).unwrap_or_else(|| id.clone());

    Some(MonitorInfo {
        id,
        name,
        width,
        height,
        x: rect.left,
        y: rect.top,
        primary,
    })
}

/// Ask the display driver for the monitor's friendly name by enumerating the
/// device attached to `\\.\DISPLAYn`.
fn friendly_monitor_name(device: &str) -> Option<String> {
    let mut display_device = DISPLAY_DEVICEW::default();
    display_device.cb = size_of::<DISPLAY_DEVICEW>() as u32;

    let id_wide = to_wide(device);
    let ok = unsafe { EnumDisplayDevicesW(PCWSTR(id_wide.as_ptr()), 0, &mut display_device, 0) };
    if !ok.as_bool() {
        return None;
    }
    let name = wcharz_to_string(&display_device.DeviceString);
    (!name.is_empty()).then_some(name)
}

/// Convert a fixed-size wide-char buffer into a Rust `String`, stopping at the
/// first NUL.
fn wcharz_to_string(buffer: &[u16]) -> String {
    let len = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..len])
}

/// NUL-terminated UTF-16 copy of `s`.
pub(crate) fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_round_trip() {
        let wide = to_wide("hello");
        assert_eq!(wide, vec![104, 101, 108, 108, 111, 0]);
        assert_eq!(wcharz_to_string(&wide), "hello");
    }

    #[test]
    fn enumerate_finds_at_least_one_monitor_on_windows() {
        let monitors = enumerate_monitors().expect("a desktop always has a monitor");
        assert!(!monitors.is_empty());
        assert!(
            monitors.iter().any(|m| m.primary),
            "exactly one monitor must be primary"
        );
        for m in &monitors {
            assert!(m.width > 0 && m.height > 0);
            assert!(m.id.starts_with(r"\\.\DISPLAY"));
        }
    }

    #[test]
    fn primary_sorts_first() {
        let monitors = enumerate_monitors().unwrap();
        assert!(monitors[0].primary, "primary monitor must be first");
    }
}
