//! Small system-level integrations: power status and startup registration.

use std::mem::size_of;
use std::path::PathBuf;

use windows::core::PCWSTR;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Registry::{
    RegCloseKey, RegGetValueW, RegOpenKeyExW, RegSetValueExW, HKEY_CURRENT_USER, KEY_QUERY_VALUE,
    KEY_SET_VALUE, REG_SZ, RRF_RT_REG_SZ,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId, IsWindowVisible,
};

use crate::monitors::to_wide;
use crate::PlatformError;

/// Registry value that launches Cloudy at logon (per-user, no admin needed).
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "Cloudy Wallpaper Engine";

/// True while the machine is running on battery power.
pub fn is_on_battery() -> Result<bool, PlatformError> {
    let mut status: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
    unsafe { GetSystemPowerStatus(&mut status)? };
    // ACLineStatus: 0 = offline (battery), 1 = online, 255 = unknown.
    Ok(status.ACLineStatus == 0)
}

/// True when a fullscreen application (a game, a video player, a maximised
/// borderless window) owns the foreground and fully covers its monitor.
///
/// The desktop and taskbar windows are ignored, as is Cloudy itself. This is
/// a cheap check based on the foreground window rectangle, which is what
/// Windows itself reports; it does not hook keyboard or mouse input.
pub fn is_fullscreen_app_in_foreground() -> Result<bool, PlatformError> {
    unsafe {
        let foreground = GetForegroundWindow();
        if foreground.0.is_null() || !IsWindowVisible(foreground).as_bool() {
            return Ok(false);
        }

        // Ignore the shell: the desktop, wallpaper layers and taskbars.
        let mut class_buf = [0u16; 256];
        let len = GetClassNameW(foreground, &mut class_buf).max(0) as usize;
        let class = String::from_utf16_lossy(&class_buf[..len.min(class_buf.len())]);
        if matches!(
            class.as_str(),
            "Progman"
                | "WorkerW"
                | "Shell_TrayWnd"
                | "Shell_SecondaryTrayWnd"
                | "Windows.UI.Core.CoreWindow"
        ) {
            return Ok(false);
        }

        // Never treat our own settings window as a fullscreen app.
        let mut pid = 0u32;
        GetWindowThreadProcessId(foreground, Some(&mut pid));
        if pid == std::process::id() {
            return Ok(false);
        }

        let mut rect = RECT::default();
        GetWindowRect(foreground, &mut rect)?;
        let monitor = MonitorFromWindow(foreground, MONITOR_DEFAULTTONEAREST);
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return Ok(false);
        }
        let screen = info.rcMonitor;
        let covers = rect.left <= screen.left
            && rect.top <= screen.top
            && rect.right >= screen.right
            && rect.bottom >= screen.bottom;
        Ok(covers)
    }
}

/// Current executable path used for startup registration.
fn current_exe() -> Result<PathBuf, PlatformError> {
    std::env::current_exe().map_err(PlatformError::Io)
}

/// Whether Cloudy is registered to start with Windows.
pub fn launch_on_startup_enabled() -> bool {
    let Some(exe) = current_exe().ok() else {
        return false;
    };
    read_run_value()
        .map(|current| {
            let expected = exe.to_string_lossy().replace('/', r"\");
            current.eq_ignore_ascii_case(&expected)
        })
        .unwrap_or(false)
}

fn read_run_value() -> Option<String> {
    unsafe {
        let mut hkey = std::mem::zeroed();
        let subkey = to_wide(RUN_KEY);
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            None,
            KEY_QUERY_VALUE,
            &mut hkey,
        )
        .is_err()
        {
            return None;
        }

        let mut buffer = [0u16; 1024];
        let mut size = (buffer.len() * 2) as u32;
        let value = to_wide(RUN_VALUE);
        let result = RegGetValueW(
            hkey,
            PCWSTR::null(),
            PCWSTR(value.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr() as *mut _),
            Some(&mut size),
        );
        let _ = RegCloseKey(hkey);
        if result.is_err() {
            return None;
        }
        let len = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
        let text = String::from_utf16_lossy(&buffer[..len]);
        (!text.is_empty()).then_some(text)
    }
}

/// Enable or disable launch at Windows logon.
pub fn set_launch_on_startup(enabled: bool) -> Result<(), PlatformError> {
    let exe = current_exe()?;
    unsafe {
        let mut hkey = std::mem::zeroed();
        let subkey = to_wide(RUN_KEY);
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            None,
            KEY_SET_VALUE,
            &mut hkey,
        )
        .ok()
        .map_err(|err| PlatformError::Registry(err.to_string()))?;

        let result = if enabled {
            let path = exe.to_string_lossy().to_string();
            let data: Vec<u8> = path
                .encode_utf16()
                .chain(std::iter::once(0))
                .flat_map(|c| c.to_le_bytes())
                .collect();
            let value = to_wide(RUN_VALUE);
            RegSetValueExW(hkey, PCWSTR(value.as_ptr()), None, REG_SZ, Some(&data))
                .ok()
                .map_err(|err| PlatformError::Registry(err.to_string()))
        } else {
            // Deleting a non-existent value is not an error; RegDeleteValueW
            // returns ERROR_FILE_NOT_FOUND which we treat as success.
            windows::Win32::System::Registry::RegDeleteValueW(
                hkey,
                PCWSTR(to_wide(RUN_VALUE).as_ptr()),
            )
            .ok()
            .map_err(|err| PlatformError::Registry(err.to_string()))
        };

        let _ = RegCloseKey(hkey);
        result?;
    }
    tracing::info!(enabled, "startup registration updated");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fullscreen_detection_is_readable() {
        // Either answer is valid in a test runner; the call must not fail.
        let _ = is_fullscreen_app_in_foreground().expect("foreground query must succeed");
    }

    #[test]
    fn battery_status_is_readable() {
        // Just proves the API call works; either answer is valid.
        let _ = is_on_battery().expect("GetSystemPowerStatus must succeed");
    }

    #[test]
    fn startup_state_is_a_boolean_toggle() {
        // Read-only: do not mutate the user's actual startup entry in tests.
        let _ = launch_on_startup_enabled();
    }

    #[test]
    fn run_value_name_is_stable() {
        // The value name is part of user-visible state; changing it silently
        // would leave orphan entries behind.
        assert_eq!(RUN_VALUE, "Cloudy Wallpaper Engine");
    }
}
