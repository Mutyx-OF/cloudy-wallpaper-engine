//! Desktop host window for animated/video wallpapers.
//!
//! Rendered wallpapers need a real HWND that sits *behind* the desktop icons.
//! Explorer owns the desktop: `Progman` is the desktop window and (after the
//! undocumented `0x052C` message is sent to it) a `WorkerW` window is created
//! behind the icon view for third-party wallpaper content. We create an
//! off-taskbar, no-activate popup window and re-parent it under that WorkerW,
//! sized to the target monitor.
//!
//! Safety of the `0x052C` trick: the message has been stable since Windows 8
//! and is what other wallpaper engines use. If no WorkerW appears we fall back
//! to parenting under `Progman`, which still renders behind the icons on the
//! builds tested (Windows 10 and 11).
//!
//! When Explorer restarts, the WorkerW (parent) is destroyed and Windows
//! destroys our child window with it. [`DesktopHost::is_alive`] reports that,
//! and the renderer re-creates the host window and re-attaches playback.

use std::mem::size_of;
use std::sync::OnceLock;

use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, EnumWindows, FindWindowExW, FindWindowW,
    GetClassNameW, GetWindowRect, IsWindow, IsWindowVisible, RegisterClassExW,
    SendMessageTimeoutW, SetParent, SetWindowPos, ShowWindow, HWND_BOTTOM, SMTO_ABORTIFHUNG,
    SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_SHOWNOACTIVATE, WNDCLASSEXW, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_POPUP, WS_VISIBLE,
};

use crate::monitors::{enumerate_monitors, to_wide};
use crate::PlatformError;

/// Window class name shared by every render host window.
fn class_name() -> &'static [u16] {
    static NAME: OnceLock<Vec<u16>> = OnceLock::new();
    NAME.get_or_init(|| to_wide("CloudyWallpaperHost"))
}

/// Default window procedure: every message goes to Windows' default handling.
unsafe extern "system" fn host_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

/// A hidden-from-the-taskbar render surface that lives behind the icons.
///
/// The raw handle is stored as `isize` so the type can move between threads;
/// Win32 window handles may be used from any thread, and all calls are made
/// through the documented APIs.
#[derive(Debug)]
pub struct DesktopHost {
    hwnd: isize,
}

impl DesktopHost {
    /// Create a host window on `monitor` (`None` = primary) and parent it
    /// behind the desktop icons.
    pub fn attach(monitor: Option<&str>) -> Result<Self, PlatformError> {
        let monitors = enumerate_monitors()?;
        let target = match monitor {
            Some(id) => monitors
                .iter()
                .find(|m| m.id == id)
                .ok_or_else(|| PlatformError::MonitorNotFound(id.to_string()))?,
            None => monitors
                .iter()
                .find(|m| m.primary)
                .or_else(|| monitors.first())
                .ok_or(PlatformError::NoMonitors)?,
        };

        let parent = find_wallpaper_parent();
        let has_parent = !parent.0.is_null();
        let name = class_name();

        unsafe {
            let instance =
                GetModuleHandleW(None).map(|m| windows::Win32::Foundation::HINSTANCE(m.0))?;

            // Registering twice is harmless: the second call fails with
            // ERROR_CLASS_ALREADY_EXISTS, which we ignore.
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(host_proc),
                hInstance: instance,
                lpszClassName: PCWSTR(name.as_ptr()),
                ..Default::default()
            };
            let _ = RegisterClassExW(&class);

            // WS_EX_NOACTIVATE + WS_EX_TOOLWINDOW: never take focus and never
            // show up in Alt+Tab or the taskbar.
            let hwnd = CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                PCWSTR(name.as_ptr()),
                PCWSTR(name.as_ptr()),
                WS_POPUP | WS_VISIBLE,
                target.x,
                target.y,
                target.width as i32,
                target.height as i32,
                None,
                None,
                Some(instance),
                None,
            )?;

            // Re-parenting makes our window a child of the desktop layer.
            // The window keeps WS_POPUP; Win32 honours the parent regardless.
            let (x, y) = if has_parent {
                SetParent(hwnd, Some(parent))?;

                // Child coordinates are relative to the parent's client area.
                // WorkerW usually covers the whole virtual desktop, whose
                // origin may not be (0, 0), so translate the monitor rect.
                let mut parent_rect = RECT::default();
                GetWindowRect(parent, &mut parent_rect)?;
                (target.x - parent_rect.left, target.y - parent_rect.top)
            } else {
                // No shell window: keep screen coordinates.
                (target.x, target.y)
            };

            // With no WorkerW layer, Progman itself hosts the desktop icon
            // view (SHELLDLL_DefView). Put our window at the bottom of the
            // z-order so it stays behind the icon view and the icons remain
            // visible above the wallpaper.
            let insert_after = if has_parent && is_progman(parent) {
                Some(HWND_BOTTOM)
            } else {
                None
            };
            SetWindowPos(
                hwnd,
                insert_after,
                x,
                y,
                target.width as i32,
                target.height as i32,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )?;
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);

            tracing::debug!(
                monitor = %target.id,
                width = target.width,
                height = target.height,
                parent_class = %window_class(parent),
                behind_icons = !is_progman(parent),
                "desktop host window attached"
            );
            Ok(Self {
                hwnd: hwnd.0 as isize,
            })
        }
    }

    /// Raw handle for APIs that take an `HWND` (Media Foundation playback).
    pub fn raw(&self) -> isize {
        self.hwnd
    }

    /// True while the host window still exists. False after Explorer restarts
    /// (the parent WorkerW died and took our child window with it).
    pub fn is_alive(&self) -> bool {
        let hwnd = HWND(self.hwnd as *mut core::ffi::c_void);
        unsafe { IsWindow(Some(hwnd)).as_bool() }
    }
}

impl Drop for DesktopHost {
    fn drop(&mut self) {
        let hwnd = HWND(self.hwnd as *mut core::ffi::c_void);
        unsafe {
            if IsWindow(Some(hwnd)).as_bool() {
                let _ = DestroyWindow(hwnd);
            }
        }
    }
}

/// Find the window that sits behind the desktop icons.
///
/// Order of preference:
/// 1. The `WorkerW` sibling that follows the window hosting `SHELLDLL_DefView`
///    (the classic Windows 10 wallpaper layer).
/// 2. `Progman` itself (fallback on builds where no WorkerW is spawned).
/// Class name of a window (empty string when it has none).
fn window_class(hwnd: HWND) -> String {
    let mut buffer = [0u16; 256];
    // SAFETY: `buffer` is a valid writable slice for the duration of the call.
    let len = unsafe { GetClassNameW(hwnd, &mut buffer) };
    String::from_utf16_lossy(&buffer[..len.max(0) as usize])
}

fn is_progman(hwnd: HWND) -> bool {
    window_class(hwnd) == "Progman"
}

fn find_wallpaper_parent() -> HWND {
    unsafe {
        // Ask Explorer to create the WorkerW layer. Both documented-in-the-wild
        // argument forms are sent; failure is fine on builds that already
        // have one or do not need it.
        let progman = FindWindowW(w!("Progman"), PCWSTR::null()).ok();
        if let Some(progman) = progman {
            let mut result = 0usize;
            let _ = SendMessageTimeoutW(
                progman,
                0x052C,
                WPARAM(0xD),
                LPARAM(0x1),
                SMTO_ABORTIFHUNG,
                1000,
                Some(&mut result),
            );
            let _ = SendMessageTimeoutW(
                progman,
                0x052C,
                WPARAM(0),
                LPARAM(0),
                SMTO_ABORTIFHUNG,
                1000,
                Some(&mut result),
            );
        }

        // Layout 1 (classic): a top-level WorkerW that follows the window
        // hosting SHELLDLL_DefView in the z-order.
        unsafe extern "system" fn find_worker(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let found = &mut *(lparam.0 as *mut Option<HWND>);
            if FindWindowExW(Some(hwnd), None, w!("SHELLDLL_DefView"), PCWSTR::null()).is_ok() {
                if let Ok(worker) = FindWindowExW(None, Some(hwnd), w!("WorkerW"), PCWSTR::null()) {
                    *found = Some(worker);
                    return BOOL(0);
                }
            }
            BOOL(1)
        }
        let mut data: Option<HWND> = None;
        let _ = EnumWindows(Some(find_worker), LPARAM(&mut data as *mut _ as isize));
        if let Some(worker) = data {
            return worker;
        }

        // Layout 2 (recent Windows 11): the wallpaper WorkerW is a child of
        // Progman, placed below SHELLDLL_DefView. Parent the host there so it
        // renders behind the desktop icons.
        if let Some(progman) = progman {
            let mut next = FindWindowExW(Some(progman), None, w!("WorkerW"), PCWSTR::null());
            while let Ok(worker) = next {
                // Skip the WorkerW that hosts the icon view itself.
                let hosts_icons =
                    FindWindowExW(Some(worker), None, w!("SHELLDLL_DefView"), PCWSTR::null())
                        .is_ok();
                if !hosts_icons && IsWindowVisible(worker).as_bool() {
                    return worker;
                }
                next = FindWindowExW(Some(progman), Some(worker), w!("WorkerW"), PCWSTR::null());
            }
            // Last resort: Progman itself; attach() then puts the host window
            // at the bottom of the z-order, below the icon view.
            return progman;
        }

        // No shell window at all (rare): a top-level hidden window still works
        // as a render target, it just is not visible behind the icons.
        tracing::warn!("no Progman/WorkerW window found; using an unparented host window");
        HWND(std::ptr::null_mut())
    }
}

/// Process any messages queued for windows owned by the calling thread.
///
/// The video thread calls this once per loop turn. Playback itself happens on
/// Media Foundation threads; this keeps the host window responsive to the
/// shell (move/size/paint) and prevents Explorer from treating it as hung.
pub fn pump_thread_messages() {
    use windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE,
    };
    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

/// Bounds of the monitor that currently contains `window`, used by tests and
/// diagnostics.
#[allow(dead_code)]
pub fn monitor_rect_of(window: &DesktopHost) -> Option<(i32, i32, i32, i32)> {
    let hwnd = HWND(window.hwnd as *mut core::ffi::c_void);
    unsafe {
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return None;
        }
        Some((
            info.rcMonitor.left,
            info.rcMonitor.top,
            info.rcMonitor.right,
            info.rcMonitor.bottom,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attach_and_destroy_round_trip() {
        let host = match DesktopHost::attach(None) {
            Ok(host) => host,
            Err(err) => {
                eprintln!("skipping: no interactive desktop ({err})");
                return;
            }
        };
        assert!(host.is_alive(), "freshly attached host must be alive");
        let raw = host.raw();
        assert_ne!(raw, 0);
        drop(host);
    }

    #[test]
    fn class_name_is_nul_terminated() {
        let name = class_name();
        assert_eq!(*name.last().unwrap(), 0);
    }
}
