use siwopaper_core::{Config, FitMode, MonitorLayout, ShaderPreset, WallpaperSource};
use std::path::PathBuf;
use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::{
    CreateBitmap, CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS,
};
use windows::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, DestroyIcon, DestroyMenu, GetCursorPos,
    LoadIconW, SetForegroundWindow, TrackPopupMenu, HICON, ICONINFO, IDI_APPLICATION, MF_CHECKED,
    MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, TPM_BOTTOMALIGN, TPM_LEFTALIGN,
    TPM_RIGHTBUTTON,
};

pub const MENU_OPEN_UI: u16 = 1000;
pub const MENU_TOGGLE_PAUSE: u16 = 1001;
pub const MENU_OPEN_VIDEO: u16 = 1002;
pub const MENU_OPEN_SHADER: u16 = 1003;
pub const MENU_SHADER_AURORA: u16 = 1010;
pub const MENU_SHADER_NEBULA: u16 = 1011;
pub const MENU_SHADER_GRID: u16 = 1012;
pub const MENU_FIT_COVER: u16 = 1020;
pub const MENU_FIT_CONTAIN: u16 = 1021;
pub const MENU_FIT_STRETCH: u16 = 1022;
pub const MENU_FPS_24: u16 = 1030;
pub const MENU_FPS_30: u16 = 1031;
pub const MENU_FPS_60: u16 = 1032;
pub const MENU_FPS_120: u16 = 1033;
pub const MENU_TOGGLE_MUTE: u16 = 1040;
pub const MENU_TOGGLE_AUTOPAUSE: u16 = 1041;
pub const MENU_TOGGLE_AUTOSTART: u16 = 1042;
pub const MENU_LAYOUT_PER_MONITOR: u16 = 1043;
pub const MENU_LAYOUT_SPAN: u16 = 1044;
pub const MENU_REATTACH: u16 = 1050;
pub const MENU_EXIT: u16 = 1099;

pub struct TrayIcon {
    hwnd: HWND,
    callback_msg: u32,
    icon: HICON,
    owns_icon: bool,
    installed: bool,
}

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn write_tooltip(dst: &mut [u16; 128], text: &str) {
    dst.fill(0);
    for (i, unit) in text.encode_utf16().take(127).enumerate() {
        dst[i] = unit;
    }
}

/// Generates a crisp 32x32 aurora-gradient Siwopaper icon in memory (zero external asset files).
fn create_custom_tray_icon() -> Option<HICON> {
    const SIZE: i32 = 32;
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: SIZE,
            biHeight: -SIZE, // top-down DIB
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };

    unsafe {
        let mut bits_ptr: *mut core::ffi::c_void = std::ptr::null_mut();
        let color_bmp = CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0).ok()?;
        if bits_ptr.is_null() {
            let _ = DeleteObject(color_bmp.into());
            return None;
        }

        let pixels = std::slice::from_raw_parts_mut(bits_ptr as *mut u8, (SIZE * SIZE * 4) as usize);
        let cx = (SIZE as f32 - 1.0) * 0.5;
        let cy = (SIZE as f32 - 1.0) * 0.5;

        for y in 0..SIZE {
            for x in 0..SIZE {
                let nx = (x as f32 - cx) / 14.5;
                let ny = (y as f32 - cy) / 14.5;
                // Rounded-square SDF for a sleek modern tray badge
                let ax = nx.abs() - 0.65;
                let ay = ny.abs() - 0.65;
                let dist = ax.max(0.0).hypot(ay.max(0.0)) + ax.max(ay).min(0.0) - 0.35;
                let alpha = (0.5 - dist * 9.0).clamp(0.0, 1.0);

                let u = x as f32 / SIZE as f32;
                let v = y as f32 / SIZE as f32;
                // Deep twilight to emerald-cyan aurora wave
                let wave = ((u * 5.0 - v * 2.5).sin() * 0.5 + 0.5).powf(1.8);
                let r = ((18.0 + u * 85.0 + wave * 40.0) * alpha) as u8;
                let g = ((45.0 + (1.0 - v) * 145.0 + wave * 65.0) * alpha) as u8;
                let b = ((95.0 + (1.0 - u) * 115.0 + wave * 45.0) * alpha) as u8;
                let a = (alpha * 255.0) as u8;

                let idx = ((y * SIZE + x) * 4) as usize;
                pixels[idx] = b;
                pixels[idx + 1] = g;
                pixels[idx + 2] = r;
                pixels[idx + 3] = a;
            }
        }

        let mask_bmp = CreateBitmap(SIZE, SIZE, 1, 1, None);
        let icon_info = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask_bmp,
            hbmColor: color_bmp,
        };
        let icon = CreateIconIndirect(&icon_info).ok();
        let _ = DeleteObject(color_bmp.into());
        let _ = DeleteObject(mask_bmp.into());
        icon
    }
}

impl TrayIcon {
    pub fn new(hwnd: HWND, callback_msg: u32) -> Result<Self, String> {
        let (icon, owns_icon) = match create_custom_tray_icon() {
            Some(custom) => (custom, true),
            None => unsafe {
                let fallback = LoadIconW(None, IDI_APPLICATION)
                    .map_err(|e| format!("LoadIconW fallo: {e}"))?;
                (fallback, false)
            },
        };

        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: callback_msg,
            hIcon: icon,
            ..Default::default()
        };
        write_tooltip(&mut nid.szTip, "Siwopaper — Motor de fondos ultra-ligero");

        let ok = unsafe { Shell_NotifyIconW(NIM_ADD, &nid).as_bool() };
        Ok(Self {
            hwnd,
            callback_msg,
            icon,
            owns_icon,
            installed: ok,
        })
    }

    pub fn reinstall(&mut self) {
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: self.callback_msg,
            hIcon: self.icon,
            ..Default::default()
        };
        write_tooltip(&mut nid.szTip, "Siwopaper — Motor de fondos ultra-ligero");
        self.installed = unsafe { Shell_NotifyIconW(NIM_ADD, &nid).as_bool() };
    }

    pub fn set_tooltip(&self, text: &str) {
        if !self.installed {
            return;
        }
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: 1,
            uFlags: NIF_TIP,
            ..Default::default()
        };
        write_tooltip(&mut nid.szTip, text);
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    pub fn show_context_menu(
        &self,
        config: &Config,
        paused: bool,
        pause_reason: Option<&str>,
        actual_fps: f32,
        autostart_enabled: bool,
    ) {
        unsafe {
            let Ok(menu) = CreatePopupMenu() else {
                return;
            };

            let status_label = if paused {
                match pause_reason {
                    Some(reason) => format!("Siwopaper — Pausado ({reason})"),
                    None => "Siwopaper — Pausado".to_string(),
                }
            } else {
                format!("Siwopaper — Activo ({:.0} FPS)", actual_fps)
            };
            let status_w = to_wide_null(&status_label);
            let _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, PCWSTR(status_w.as_ptr()));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                MENU_OPEN_UI as usize,
                w!("Abrir Siwopaper (Galería y ajustes)..."),
            );
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());

            let pause_text = if paused {
                w!("Reanudar fondo")
            } else {
                w!("Pausar fondo")
            };
            let _ = AppendMenuW(menu, MF_STRING, MENU_TOGGLE_PAUSE as usize, pause_text);
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                MENU_OPEN_VIDEO as usize,
                w!("Abrir video (MP4 / WEBM / MKV)..."),
            );
            let _ = AppendMenuW(
                menu,
                MF_STRING,
                MENU_OPEN_SHADER as usize,
                w!("Abrir shader HLSL personalizado..."),
            );

            // Shaders submenu
            if let Ok(shader_menu) = CreatePopupMenu() {
                let cur_preset = match &config.source {
                    WallpaperSource::ShaderPreset { preset } => Some(*preset),
                    _ => None,
                };
                let chk = |p: ShaderPreset| {
                    MF_STRING
                        | if cur_preset == Some(p) {
                            MF_CHECKED
                        } else {
                            MF_UNCHECKED
                        }
                };
                let _ = AppendMenuW(
                    shader_menu,
                    chk(ShaderPreset::Aurora),
                    MENU_SHADER_AURORA as usize,
                    w!("Aurora"),
                );
                let _ = AppendMenuW(
                    shader_menu,
                    chk(ShaderPreset::Nebula),
                    MENU_SHADER_NEBULA as usize,
                    w!("Nebula"),
                );
                let _ = AppendMenuW(
                    shader_menu,
                    chk(ShaderPreset::PulseGrid),
                    MENU_SHADER_GRID as usize,
                    w!("Pulse Grid"),
                );
                let _ = AppendMenuW(
                    menu,
                    MF_POPUP,
                    shader_menu.0 as usize,
                    w!("Shaders integrados"),
                );
            }

            // Video Fit submenu
            if let Ok(fit_menu) = CreatePopupMenu() {
                let cur_fit = match &config.source {
                    WallpaperSource::Video { fit, .. } => Some(*fit),
                    _ => None,
                };
                let chk = |f: FitMode| {
                    MF_STRING
                        | if cur_fit == Some(f) {
                            MF_CHECKED
                        } else {
                            MF_UNCHECKED
                        }
                };
                let _ = AppendMenuW(
                    fit_menu,
                    chk(FitMode::Cover),
                    MENU_FIT_COVER as usize,
                    w!("Cover (llenar pantalla)"),
                );
                let _ = AppendMenuW(
                    fit_menu,
                    chk(FitMode::Contain),
                    MENU_FIT_CONTAIN as usize,
                    w!("Contain (mantener completo)"),
                );
                let _ = AppendMenuW(
                    fit_menu,
                    chk(FitMode::Stretch),
                    MENU_FIT_STRETCH as usize,
                    w!("Stretch (estirar)"),
                );
                let _ = AppendMenuW(
                    menu,
                    MF_POPUP,
                    fit_menu.0 as usize,
                    w!("Ajuste de video"),
                );
            }

            // FPS Cap submenu
            if let Ok(fps_menu) = CreatePopupMenu() {
                for (id, fps, label) in [
                    (MENU_FPS_24, 24u32, w!("24 FPS (ultra ahorro)")),
                    (MENU_FPS_30, 30u32, w!("30 FPS (equilibrado)")),
                    (MENU_FPS_60, 60u32, w!("60 FPS (fluido)")),
                    (MENU_FPS_120, 120u32, w!("120 FPS")),
                ] {
                    let flags = MF_STRING
                        | if config.fps_cap == fps {
                            MF_CHECKED
                        } else {
                            MF_UNCHECKED
                        };
                    let _ = AppendMenuW(fps_menu, flags, id as usize, label);
                }
                let _ = AppendMenuW(menu, MF_POPUP, fps_menu.0 as usize, w!("Limite de FPS"));
            }

            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());

            let mute_flags = MF_STRING | if config.muted { MF_CHECKED } else { MF_UNCHECKED };
            let _ = AppendMenuW(menu, mute_flags, MENU_TOGGLE_MUTE as usize, w!("Silenciar audio"));

            let auto_enabled =
                config.pause_policy.pause_on_fullscreen || config.pause_policy.pause_on_maximized;
            let auto_flags = MF_STRING | if auto_enabled { MF_CHECKED } else { MF_UNCHECKED };
            let _ = AppendMenuW(
                menu,
                auto_flags,
                MENU_TOGGLE_AUTOPAUSE as usize,
                w!("Auto-pausa inteligente"),
            );

            let start_flags = MF_STRING
                | if autostart_enabled {
                    MF_CHECKED
                } else {
                    MF_UNCHECKED
                };
            let _ = AppendMenuW(
                menu,
                start_flags,
                MENU_TOGGLE_AUTOSTART as usize,
                w!("Iniciar con Windows"),
            );

            if let Ok(layout_menu) = CreatePopupMenu() {
                let pm_flags = MF_STRING
                    | if config.layout == MonitorLayout::PerMonitor {
                        MF_CHECKED
                    } else {
                        MF_UNCHECKED
                    };
                let span_flags = MF_STRING
                    | if config.layout == MonitorLayout::SpanAll {
                        MF_CHECKED
                    } else {
                        MF_UNCHECKED
                    };
                let _ = AppendMenuW(
                    layout_menu,
                    pm_flags,
                    MENU_LAYOUT_PER_MONITOR as usize,
                    w!("Independiente por monitor"),
                );
                let _ = AppendMenuW(
                    layout_menu,
                    span_flags,
                    MENU_LAYOUT_SPAN as usize,
                    w!("Extender en todos (Span)"),
                );
                let _ = AppendMenuW(
                    menu,
                    MF_POPUP,
                    layout_menu.0 as usize,
                    w!("Modo multimonitor"),
                );
            }

            let _ = AppendMenuW(
                menu,
                MF_STRING,
                MENU_REATTACH as usize,
                w!("Re-acoplar al escritorio"),
            );
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(menu, MF_STRING, MENU_EXIT as usize, w!("Salir de Siwopaper"));

            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(self.hwnd);
            let _ = TrackPopupMenu(
                menu,
                TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON,
                pt.x,
                pt.y,
                None,
                self.hwnd,
                None,
            );
            let _ = DestroyMenu(menu);
        }
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        unsafe {
            if self.installed {
                let nid = NOTIFYICONDATAW {
                    cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                    hWnd: self.hwnd,
                    uID: 1,
                    ..Default::default()
                };
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            }
            if self.owns_icon {
                let _ = DestroyIcon(self.icon);
            }
        }
    }
}

pub fn open_file_dialog(hwnd: HWND, title: &str, filter_pairs: &[(&str, &str)]) -> Option<PathBuf> {
    let mut filter: Vec<u16> = Vec::new();
    for (desc, pat) in filter_pairs {
        filter.extend(desc.encode_utf16());
        filter.push(0);
        filter.extend(pat.encode_utf16());
        filter.push(0);
    }
    filter.push(0);

    let title_w = to_wide_null(title);
    let mut file_buf = vec![0u16; 1024];

    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(file_buf.as_mut_ptr()),
        nMaxFile: file_buf.len() as u32,
        lpstrTitle: PCWSTR(title_w.as_ptr()),
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };

    let ok = unsafe { GetOpenFileNameW(&mut ofn).as_bool() };
    if !ok {
        return None;
    }

    let len = file_buf.iter().position(|&c| c == 0).unwrap_or(0);
    if len == 0 {
        return None;
    }
    Some(PathBuf::from(String::from_utf16_lossy(&file_buf[..len])))
}
