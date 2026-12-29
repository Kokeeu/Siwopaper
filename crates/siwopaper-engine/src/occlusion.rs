use siwopaper_core::PausePolicy;
use windows::core::BOOL;
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, HMONITOR, MONITORINFO, MONITOR_DEFAULTTONULL,
};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::UI::Shell::{
    SHQueryUserNotificationState, QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetForegroundWindow, GetWindowLongW, GetWindowRect, IsIconic,
    IsWindowVisible, IsZoomed, GWL_EXSTYLE, WS_EX_TOOLWINDOW,
};

fn get_class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) };
    if len <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..len as usize])
}

fn is_shell_or_ignored_class(class: &str) -> bool {
    matches!(
        class,
        "Progman"
            | "WorkerW"
            | "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "Shell_InputSwitchTopLevelWindow"
            | "NotifyIconOverflowWindow"
            | "TopLevelWindowForOverflowXamlIsland"
            | "Windows.UI.Core.CoreWindow"
            | "SiwopaperHostWindow"
    )
}

fn is_window_cloaked(hwnd: HWND) -> bool {
    let mut cloaked: u32 = 0;
    let res = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut u32 as *mut _,
            std::mem::size_of::<u32>() as u32,
        )
    };
    res.is_ok() && cloaked != 0
}

fn effective_window_rect(hwnd: HWND) -> Option<RECT> {
    let mut rect = RECT::default();
    let dwm_res = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut rect as *mut RECT as *mut _,
            std::mem::size_of::<RECT>() as u32,
        )
    };
    if dwm_res.is_ok() {
        return Some(rect);
    }
    unsafe {
        if GetWindowRect(hwnd, &mut rect).is_ok() {
            Some(rect)
        } else {
            None
        }
    }
}

fn intersection_coverage(window: RECT, target: RECT) -> f32 {
    let target_w = (target.right - target.left).max(0) as i64;
    let target_h = (target.bottom - target.top).max(0) as i64;
    let target_area = target_w * target_h;
    if target_area <= 0 {
        return 0.0;
    }

    let ix0 = window.left.max(target.left);
    let iy0 = window.top.max(target.top);
    let ix1 = window.right.min(target.right);
    let iy1 = window.bottom.min(target.bottom);
    let iw = (ix1 - ix0).max(0) as i64;
    let ih = (iy1 - iy0).max(0) as i64;

    (iw * ih) as f32 / (target_area as f32)
}

fn target_work_rect(target_rect: RECT, target_monitor: Option<HMONITOR>) -> RECT {
    if let Some(mon) = target_monitor {
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if unsafe { GetMonitorInfoW(mon, &mut info).as_bool() } {
            return info.rcWork;
        }
    }
    target_rect
}

/// Evaluates whether Siwopaper should auto-pause right now.
/// Returns `Some(reason)` if it should pause, or `None` if it should keep rendering.
pub fn check_auto_pause(
    policy: PausePolicy,
    session_locked: bool,
    host_hwnd: HWND,
    target_rect: RECT,
    target_monitor: Option<HMONITOR>,
) -> Option<&'static str> {
    if policy.pause_on_session_lock && session_locked {
        return Some("Sesion bloqueada");
    }

    if policy.pause_on_battery || policy.pause_on_battery_saver {
        let mut power = SYSTEM_POWER_STATUS::default();
        if unsafe { GetSystemPowerStatus(&mut power).is_ok() } {
            if policy.pause_on_battery_saver && power.SystemStatusFlag == 1 {
                return Some("Ahorro de bateria");
            }
            if policy.pause_on_battery && power.ACLineStatus == 0 {
                return Some("Modo bateria");
            }
        }
    }

    if !policy.pause_on_fullscreen && !policy.pause_on_maximized {
        return None;
    }

    // Fast path for exclusive fullscreen games (D3D fullscreen / presentation mode)
    if policy.pause_on_fullscreen {
        if let Ok(state) = unsafe { SHQueryUserNotificationState() } {
            if state == QUNS_RUNNING_D3D_FULL_SCREEN
                || state == QUNS_PRESENTATION_MODE
                || state == QUNS_BUSY
            {
                let fg = unsafe { GetForegroundWindow() };
                if !fg.is_invalid() && fg != host_hwnd {
                    let fg_class = get_class_name(fg);
                    if !is_shell_or_ignored_class(&fg_class) {
                        let on_target_monitor = match target_monitor {
                            Some(mon) => unsafe {
                                MonitorFromWindow(fg, MONITOR_DEFAULTTONULL) == mon
                            },
                            None => true,
                        };
                        if on_target_monitor {
                            return Some("App en pantalla completa");
                        }
                    }
                }
            }
        }
    }

    // Per-monitor window occlusion scan (detects fullscreen borderless & maximized windows)
    let work_rect = target_work_rect(target_rect, target_monitor);

    struct ScanCtx {
        policy: PausePolicy,
        host_hwnd: HWND,
        target_rect: RECT,
        work_rect: RECT,
        reason: Option<&'static str>,
    }

    let mut ctx = ScanCtx {
        policy,
        host_hwnd,
        target_rect,
        work_rect,
        reason: None,
    };

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut ScanCtx);
        if hwnd == ctx.host_hwnd {
            return BOOL(1);
        }
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return BOOL(1);
        }
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if (ex & WS_EX_TOOLWINDOW.0) != 0 {
            return BOOL(1);
        }
        if is_window_cloaked(hwnd) {
            return BOOL(1);
        }
        let class = get_class_name(hwnd);
        if is_shell_or_ignored_class(&class) {
            return BOOL(1);
        }
        let Some(rect) = effective_window_rect(hwnd) else {
            return BOOL(1);
        };
        if rect.right <= rect.left || rect.bottom <= rect.top {
            return BOOL(1);
        }

        // Borderless fullscreen check (covers >= 98% of full monitor rect including taskbar)
        if ctx.policy.pause_on_fullscreen
            && intersection_coverage(rect, ctx.target_rect) >= 0.98
        {
            ctx.reason = Some("App en pantalla completa");
            return BOOL(0);
        }

        // Maximized window covering >= 90% of the monitor's usable work area
        if ctx.policy.pause_on_maximized
            && IsZoomed(hwnd).as_bool()
            && intersection_coverage(rect, ctx.work_rect) >= 0.90
        {
            ctx.reason = Some("Ventana maximizada");
            return BOOL(0);
        }

        BOOL(1)
    }

    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM(&mut ctx as *mut _ as isize));
    }

    ctx.reason
}
