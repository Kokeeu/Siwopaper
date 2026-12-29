use std::fmt;
use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, InvalidateRect, ScreenToClient, HDC, HMONITOR,
    MONITORINFO,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::RemoteDesktop::{
    WTSRegisterSessionNotification, WTSUnRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION,
};
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, EnumWindows, FindWindowExW, FindWindowW, GetClassNameW,
    GetSystemMetrics, GetWindowLongW, LoadCursorW, RegisterClassExW, RegisterWindowMessageW,
    SendMessageTimeoutW, SetParent, SetWindowLongW, SetWindowPos, ShowWindow, GWL_EXSTYLE,
    GWL_STYLE, HICON, HMENU, IDC_ARROW, SMTO_NORMAL, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
    SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_NOZORDER, SWP_SHOWWINDOW, SW_HIDE, SW_SHOW, WINDOW_EX_STYLE, WNDCLASSEXW, WNDPROC,
    WS_CHILD, WS_CLIPSIBLINGS, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW,
    WS_EX_TRANSPARENT, WS_OVERLAPPEDWINDOW, WS_POPUP, WS_VISIBLE,
};

const WINDOW_CLASS: PCWSTR = w!("SiwopaperHostWindow");
const CONTROLLER_CLASS: PCWSTR = w!("SiwopaperControllerWindow");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesktopMode {
    Win11RaisedDesktop,
    LegacyWorkerW,
    PreviewWindow,
}

impl fmt::Display for DesktopMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Win11RaisedDesktop => write!(f, "Win11 24H2+ Raised Desktop (DirectComposition)"),
            Self::LegacyWorkerW => write!(f, "Legacy WorkerW (DirectComposition)"),
            Self::PreviewWindow => write!(f, "Preview Window (DirectComposition)"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct MonitorInfo {
    pub index: usize,
    pub label: String,
    pub handle: HMONITOR,
    pub rect: RECT,
    pub is_primary: bool,
}

impl MonitorInfo {
    pub fn width(&self) -> u32 {
        (self.rect.right - self.rect.left).max(1) as u32
    }

    pub fn height(&self) -> u32 {
        (self.rect.bottom - self.rect.top).max(1) as u32
    }
}

pub fn init_dpi_awareness() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

pub fn enumerate_monitors() -> Vec<MonitorInfo> {
    let mut raw: Vec<(HMONITOR, RECT, bool)> = Vec::new();
    unsafe extern "system" fn enum_proc(
        hmonitor: HMONITOR,
        _hdc: HDC,
        _rect: *mut RECT,
        lparam: LPARAM,
    ) -> BOOL {
        let list = &mut *(lparam.0 as *mut Vec<(HMONITOR, RECT, bool)>);
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmonitor, &mut info).as_bool() {
            const MONITORINFOF_PRIMARY: u32 = 1;
            list.push((
                hmonitor,
                info.rcMonitor,
                (info.dwFlags & MONITORINFOF_PRIMARY) != 0,
            ));
        }
        BOOL(1)
    }

    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(enum_proc),
            LPARAM(&mut raw as *mut _ as isize),
        );
    }

    // Primary monitor first, then left-to-right, top-to-bottom
    raw.sort_by_key(|(_, r, primary)| (!*primary, r.left, r.top));

    raw.into_iter()
        .enumerate()
        .map(|(index, (handle, rect, is_primary))| {
            let label = if is_primary {
                format!("Monitor {} (Principal)", index + 1)
            } else {
                format!("Monitor {}", index + 1)
            };
            MonitorInfo {
                index,
                label,
                handle,
                rect,
                is_primary,
            }
        })
        .collect()
}

pub fn virtual_desktop_rect() -> RECT {
    unsafe {
        let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let w = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1);
        let h = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1);
        RECT {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        }
    }
}

pub fn print_desktop_diagnostics() {
    let monitors = enumerate_monitors();
    println!("Monitores detectados: {}", monitors.len());
    for m in &monitors {
        println!(
            "  [{}] {} — {}x{} en ({}, {})",
            m.index,
            m.label,
            m.width(),
            m.height(),
            m.rect.left,
            m.rect.top
        );
    }

    unsafe {
        if let Ok(progman) = FindWindowW(w!("Progman"), PCWSTR::null()) {
            let p_ex = GetWindowLongW(progman, GWL_EXSTYLE) as u32;
            let p_st = GetWindowLongW(progman, GWL_STYLE) as u32;
            println!(
                "Progman={:?} style=0x{:08X} ex_style=0x{:08X} (NOREDIR={})",
                progman.0,
                p_st,
                p_ex,
                (p_ex & WS_EX_NOREDIRECTIONBITMAP.0) != 0
            );
            let mut child = FindWindowExW(Some(progman), None, PCWSTR::null(), PCWSTR::null()).ok();
            while let Some(c) = child {
                let mut cls = [0u16; 128];
                let n = GetClassNameW(c, &mut cls);
                let cname = String::from_utf16_lossy(&cls[..n.max(0) as usize]);
                let ex = GetWindowLongW(c, GWL_EXSTYLE) as u32;
                let st = GetWindowLongW(c, GWL_STYLE) as u32;
                println!(
                    "  child {:?} class='{}' style=0x{:08X} ex=0x{:08X}",
                    c.0, cname, st, ex
                );
                child = FindWindowExW(Some(progman), Some(c), PCWSTR::null(), PCWSTR::null()).ok();
            }
        }
    }

    match discover_shell_handles() {
        Ok(h) => println!("Modo desktop detectado: {} (parent={:?})", h.mode, h.parent.0),
        Err(e) => println!("Error inspeccionando escritorio: {e}"),
    }
}

struct ShellHandles {
    mode: DesktopMode,
    parent: HWND,
    shell_def_view: Option<HWND>,
    child_worker_w: Option<HWND>,
    progman: HWND,
}

fn discover_shell_handles() -> Result<ShellHandles, String> {
    unsafe {
        let progman = FindWindowW(w!("Progman"), PCWSTR::null())
            .map_err(|e| format!("No se encontro la ventana Progman del escritorio: {e}"))?;

        let mut _result: usize = 0;
        let _ = SendMessageTimeoutW(
            progman,
            0x052C,
            WPARAM(0xD),
            LPARAM(0x1),
            SMTO_NORMAL,
            1000,
            Some(&mut _result),
        );

        let direct_def_view =
            FindWindowExW(Some(progman), None, w!("SHELLDLL_DefView"), PCWSTR::null()).ok();
        let direct_worker_w =
            FindWindowExW(Some(progman), None, w!("WorkerW"), PCWSTR::null()).ok();
        let progman_ex = GetWindowLongW(progman, GWL_EXSTYLE) as u32;
        let progman_no_redir = (progman_ex & WS_EX_NOREDIRECTIONBITMAP.0) != 0;

        if let Some(def_view) = direct_def_view {
            if direct_worker_w.is_some() || progman_no_redir {
                return Ok(ShellHandles {
                    mode: DesktopMode::Win11RaisedDesktop,
                    parent: progman,
                    shell_def_view: Some(def_view),
                    child_worker_w: direct_worker_w,
                    progman,
                });
            }
        }

        let _ = SendMessageTimeoutW(
            progman,
            0x052C,
            WPARAM(0),
            LPARAM(0),
            SMTO_NORMAL,
            1000,
            Some(&mut _result),
        );

        let mut found_worker: HWND = HWND::default();
        unsafe extern "system" fn find_worker_proc(top: HWND, lparam: LPARAM) -> BOOL {
            if FindWindowExW(Some(top), None, w!("SHELLDLL_DefView"), PCWSTR::null()).is_ok() {
                if let Ok(worker) = FindWindowExW(None, Some(top), w!("WorkerW"), PCWSTR::null()) {
                    let out = &mut *(lparam.0 as *mut HWND);
                    *out = worker;
                    return BOOL(0);
                }
            }
            BOOL(1)
        }

        let _ = EnumWindows(
            Some(find_worker_proc),
            LPARAM(&mut found_worker as *mut _ as isize),
        );

        if !found_worker.is_invalid() {
            return Ok(ShellHandles {
                mode: DesktopMode::LegacyWorkerW,
                parent: found_worker,
                shell_def_view: None,
                child_worker_w: None,
                progman,
            });
        }

        if let Some(def_view) =
            FindWindowExW(Some(progman), None, w!("SHELLDLL_DefView"), PCWSTR::null()).ok()
        {
            return Ok(ShellHandles {
                mode: DesktopMode::Win11RaisedDesktop,
                parent: progman,
                shell_def_view: Some(def_view),
                child_worker_w: FindWindowExW(Some(progman), None, w!("WorkerW"), PCWSTR::null())
                    .ok(),
                progman,
            });
        }

        Err("No se pudo localizar ni Progman Raised Desktop ni WorkerW en Windows.".to_string())
    }
}

/// Persistent invisible top-level controller window that permanently owns TrayIcon,
/// WTS session notifications, TaskbarCreated, WM_DISPLAYCHANGE, and IPC wakeups.
pub struct ControllerWindow {
    pub hwnd: HWND,
    pub taskbar_created_msg: u32,
}

impl ControllerWindow {
    pub fn create(wnd_proc: WNDPROC) -> Result<Self, String> {
        unsafe {
            let hinstance =
                GetModuleHandleW(None).map_err(|e| format!("GetModuleHandleW fallo: {e}"))?;
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: wnd_proc,
                hInstance: hinstance.into(),
                lpszClassName: CONTROLLER_CLASS,
                ..Default::default()
            };
            let _ = RegisterClassExW(&wc);

            let taskbar_created_msg = RegisterWindowMessageW(w!("TaskbarCreated"));
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                CONTROLLER_CLASS,
                w!("SiwopaperController"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                Some(HMENU::default()),
                Some(hinstance.into()),
                None,
            )
            .map_err(|e| format!("CreateWindowExW (controller) fallo: {e}"))?;

            let _ = WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION);

            Ok(Self {
                hwnd,
                taskbar_created_msg,
            })
        }
    }
}

impl Drop for ControllerWindow {
    fn drop(&mut self) {
        unsafe {
            let _ = WTSUnRegisterSessionNotification(self.hwnd);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

pub struct DesktopHost {
    pub hwnd: HWND,
    pub mode: DesktopMode,
    pub screen_rect: RECT,
    pub target_monitor: Option<HMONITOR>,
    progman: Option<HWND>,
    shell_def_view: Option<HWND>,
    child_worker_w: Option<HWND>,
}

impl DesktopHost {
    pub fn create_for_rect(
        screen_rect: RECT,
        target_monitor: Option<HMONITOR>,
        preview: bool,
        wnd_proc: WNDPROC,
    ) -> Result<Self, String> {
        unsafe {
            let hinstance =
                GetModuleHandleW(None).map_err(|e| format!("GetModuleHandleW fallo: {e}"))?;

            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: wnd_proc,
                hInstance: hinstance.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                hIcon: HICON::default(),
                lpszClassName: WINDOW_CLASS,
                ..Default::default()
            };
            let _ = RegisterClassExW(&wc);

            if preview {
                let width = 1280i32;
                let height = 720i32;
                let hwnd = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    WINDOW_CLASS,
                    w!("Siwopaper — Preview"),
                    WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                    120,
                    120,
                    width,
                    height,
                    None,
                    Some(HMENU::default()),
                    Some(hinstance.into()),
                    None,
                )
                .map_err(|e| format!("CreateWindowExW (preview) fallo: {e}"))?;

                let _ = ShowWindow(hwnd, SW_SHOW);

                return Ok(Self {
                    hwnd,
                    mode: DesktopMode::PreviewWindow,
                    screen_rect: RECT {
                        left: 120,
                        top: 120,
                        right: 120 + width,
                        bottom: 120 + height,
                    },
                    target_monitor: None,
                    progman: None,
                    shell_def_view: None,
                    child_worker_w: None,
                });
            }

            let width = (screen_rect.right - screen_rect.left).max(1);
            let height = (screen_rect.bottom - screen_rect.top).max(1);

            let ex_style = WS_EX_NOREDIRECTIONBITMAP
                | WS_EX_NOACTIVATE
                | WS_EX_TRANSPARENT
                | WS_EX_TOOLWINDOW;

            let hwnd = CreateWindowExW(
                ex_style,
                WINDOW_CLASS,
                w!("Siwopaper"),
                WS_POPUP | WS_CLIPSIBLINGS,
                screen_rect.left,
                screen_rect.top,
                width,
                height,
                None,
                Some(HMENU::default()),
                Some(hinstance.into()),
                None,
            )
            .map_err(|e| format!("CreateWindowExW (desktop) fallo: {e}"))?;

            let mut host = Self {
                hwnd,
                mode: DesktopMode::Win11RaisedDesktop,
                screen_rect,
                target_monitor,
                progman: None,
                shell_def_view: None,
                child_worker_w: None,
            };

            host.reattach_to_desktop()?;
            Ok(host)
        }
    }

    pub fn reattach_to_desktop(&mut self) -> Result<(), String> {
        if self.mode == DesktopMode::PreviewWindow {
            return Ok(());
        }

        let width = (self.screen_rect.right - self.screen_rect.left).max(1);
        let height = (self.screen_rect.bottom - self.screen_rect.top).max(1);

        let handles = discover_shell_handles()?;
        self.mode = handles.mode;
        self.progman = Some(handles.progman);
        self.shell_def_view = handles.shell_def_view;
        self.child_worker_w = handles.child_worker_w;

        unsafe {
            let mut origin = POINT {
                x: self.screen_rect.left,
                y: self.screen_rect.top,
            };
            let _ = ScreenToClient(handles.parent, &mut origin);

            let style = (GetWindowLongW(self.hwnd, GWL_STYLE) as u32)
                & !WS_POPUP.0
                | WS_CHILD.0
                | WS_CLIPSIBLINGS.0
                | WS_VISIBLE.0;
            SetWindowLongW(self.hwnd, GWL_STYLE, style as i32);

            let _ = SetParent(self.hwnd, Some(handles.parent));

            match handles.mode {
                DesktopMode::Win11RaisedDesktop => {
                    let _ = SetWindowPos(
                        self.hwnd,
                        handles.shell_def_view,
                        origin.x,
                        origin.y,
                        width,
                        height,
                        SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_FRAMECHANGED,
                    );

                    if let Some(worker_w) = handles.child_worker_w {
                        let _ = SetWindowPos(
                            worker_w,
                            Some(self.hwnd),
                            0,
                            0,
                            0,
                            0,
                            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                        );
                    }
                }
                DesktopMode::LegacyWorkerW => {
                    let _ = SetWindowPos(
                        self.hwnd,
                        None,
                        origin.x,
                        origin.y,
                        width,
                        height,
                        SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_FRAMECHANGED,
                    );
                }
                DesktopMode::PreviewWindow => {}
            }

            let _ = ShowWindow(self.hwnd, SW_SHOW);
        }

        Ok(())
    }

    pub fn ensure_z_order(&self) {
        if self.mode != DesktopMode::Win11RaisedDesktop {
            return;
        }
        unsafe {
            if let Some(def_view) = self.shell_def_view {
                let _ = SetWindowPos(
                    self.hwnd,
                    Some(def_view),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
            if let Some(worker_w) = self.child_worker_w {
                let _ = SetWindowPos(
                    worker_w,
                    Some(self.hwnd),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
    }

    pub fn dimensions(&self) -> (u32, u32) {
        (
            (self.screen_rect.right - self.screen_rect.left).max(1) as u32,
            (self.screen_rect.bottom - self.screen_rect.top).max(1) as u32,
        )
    }
}

impl Drop for DesktopHost {
    fn drop(&mut self) {
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
            if self.mode != DesktopMode::PreviewWindow {
                let _ = SetParent(self.hwnd, None);
            }
            let _ = DestroyWindow(self.hwnd);
            if let Some(progman) = self.progman {
                let _ = InvalidateRect(Some(progman), None, true);
            }
        }
    }
}
