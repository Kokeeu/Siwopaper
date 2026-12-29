#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod desktop;
mod ipc_server;
mod occlusion;
mod renderer;
mod tray;
mod video;

use desktop::{
    enumerate_monitors, virtual_desktop_rect, ControllerWindow, DesktopHost, DesktopMode,
};
use ipc_server::IpcServer;
use renderer::{GpuContext, MonitorSurface, PresentResult};
use siwopaper_core::{
    find_sibling_binary, is_autostart_enabled, set_autostart_enabled, Command, Config,
    EngineStatus, FitMode, MonitorLayout, MonitorStatus, Response, ShaderPreset, WallpaperSource,
};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use tray::{
    open_file_dialog, TrayIcon, MENU_EXIT, MENU_FIT_CONTAIN, MENU_FIT_COVER, MENU_FIT_STRETCH,
    MENU_FPS_120, MENU_FPS_24, MENU_FPS_30, MENU_FPS_60, MENU_LAYOUT_PER_MONITOR, MENU_LAYOUT_SPAN,
    MENU_OPEN_SHADER, MENU_OPEN_UI, MENU_OPEN_VIDEO, MENU_REATTACH, MENU_SHADER_AURORA,
    MENU_SHADER_GRID, MENU_SHADER_NEBULA, MENU_TOGGLE_AUTOPAUSE, MENU_TOGGLE_AUTOSTART,
    MENU_TOGGLE_MUTE, MENU_TOGGLE_PAUSE,
};
use video::HardwareVideoPlayer;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
use windows::Win32::System::Threading::{
    CreateWaitableTimerExW, SetWaitableTimer, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DispatchMessageW, GetCursorPos, MsgWaitForMultipleObjectsEx, PeekMessageW,
    TranslateMessage, MSG, MWMO_INPUTAVAILABLE, PM_REMOVE, QS_ALLINPUT, WM_APP, WM_CLOSE,
    WM_COMMAND, WM_DESTROY, WM_DISPLAYCHANGE, WM_LBUTTONDBLCLK, WM_POWERBROADCAST, WM_RBUTTONUP,
    WM_SIZE, WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK, WTS_SESSION_UNLOCK,
};

const WM_APP_TRAY: u32 = WM_APP + 1;
const WM_APP_IPC: u32 = WM_APP + 2;
const WM_APP_VIDEO_EVENT: u32 = WM_APP + 3;
const TIMER_ALL_ACCESS: u32 = 0x001F0003;

#[derive(Debug)]
enum WindowEvent {
    Resize(isize, u32, u32),
    DisplayChange,
    SessionLocked(bool),
    PowerChanged,
    TrayDoubleClick,
    TrayContextMenu,
    MenuCommand(u16),
    IpcWake,
    VideoEvent,
    TaskbarCreated,
    CloseRequested,
}

thread_local! {
    static EVENT_QUEUE: RefCell<VecDeque<WindowEvent>> = const { RefCell::new(VecDeque::new()) };
    static TASKBAR_CREATED_MSG: RefCell<u32> = const { RefCell::new(0) };
}

fn push_event(ev: WindowEvent) {
    EVENT_QUEUE.with(|q| q.borrow_mut().push_back(ev));
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let tb_msg = TASKBAR_CREATED_MSG.with(|m| *m.borrow());
    if tb_msg != 0 && msg == tb_msg {
        push_event(WindowEvent::TaskbarCreated);
        return LRESULT(0);
    }

    match msg {
        WM_SIZE => {
            let w = (lparam.0 & 0xFFFF) as u32;
            let h = ((lparam.0 >> 16) & 0xFFFF) as u32;
            if w > 0 && h > 0 {
                push_event(WindowEvent::Resize(hwnd.0 as isize, w, h));
            }
            LRESULT(0)
        }
        WM_DISPLAYCHANGE => {
            push_event(WindowEvent::DisplayChange);
            LRESULT(0)
        }
        WM_WTSSESSION_CHANGE => {
            if wparam.0 as u32 == WTS_SESSION_LOCK {
                push_event(WindowEvent::SessionLocked(true));
            } else if wparam.0 as u32 == WTS_SESSION_UNLOCK {
                push_event(WindowEvent::SessionLocked(false));
            }
            LRESULT(0)
        }
        WM_POWERBROADCAST => {
            push_event(WindowEvent::PowerChanged);
            LRESULT(1)
        }
        WM_APP_TRAY => {
            let event = (lparam.0 & 0xFFFF) as u32;
            if event == WM_RBUTTONUP {
                push_event(WindowEvent::TrayContextMenu);
            } else if event == WM_LBUTTONDBLCLK {
                push_event(WindowEvent::TrayDoubleClick);
            }
            LRESULT(0)
        }
        WM_APP_IPC => {
            push_event(WindowEvent::IpcWake);
            LRESULT(0)
        }
        WM_APP_VIDEO_EVENT => {
            push_event(WindowEvent::VideoEvent);
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as u16;
            push_event(WindowEvent::MenuCommand(id));
            LRESULT(0)
        }
        WM_CLOSE | WM_DESTROY => {
            push_event(WindowEvent::CloseRequested);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

struct LaunchArgs {
    preview: bool,
    inspect_desktop: bool,
    video_override: Option<PathBuf>,
    shader_override: Option<String>,
    fps_override: Option<u32>,
    layout_override: Option<MonitorLayout>,
    monitor_override: Option<usize>,
    duration_secs: Option<u64>,
}

fn parse_launch_args() -> Result<LaunchArgs, Option<String>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut parsed = LaunchArgs {
        preview: false,
        inspect_desktop: false,
        video_override: None,
        shader_override: None,
        fps_override: None,
        layout_override: None,
        monitor_override: None,
        duration_secs: None,
    };

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--preview" => parsed.preview = true,
            "--inspect-desktop" => parsed.inspect_desktop = true,
            "--all-monitors" | "--span" => parsed.layout_override = Some(MonitorLayout::SpanAll),
            "--per-monitor" => parsed.layout_override = Some(MonitorLayout::PerMonitor),
            "--monitor" => {
                i += 1;
                let idx: usize = args
                    .get(i)
                    .ok_or_else(|| Some("Falta indice para --monitor".to_string()))?
                    .parse()
                    .map_err(|_| Some("Indice invalido para --monitor".to_string()))?;
                parsed.monitor_override = Some(idx);
            }
            "--video" => {
                i += 1;
                let p = args
                    .get(i)
                    .ok_or_else(|| Some("Falta ruta para --video".to_string()))?;
                parsed.video_override = Some(PathBuf::from(p));
            }
            "--shader" => {
                i += 1;
                let s = args
                    .get(i)
                    .ok_or_else(|| Some("Falta preset o ruta para --shader".to_string()))?;
                parsed.shader_override = Some(s.clone());
            }
            "--fps" => {
                i += 1;
                let fps: u32 = args
                    .get(i)
                    .ok_or_else(|| Some("Falta valor para --fps".to_string()))?
                    .parse()
                    .map_err(|_| Some("Valor invalido para --fps".to_string()))?;
                parsed.fps_override = Some(fps.clamp(1, 240));
            }
            "--duration" => {
                i += 1;
                let secs: u64 = args
                    .get(i)
                    .ok_or_else(|| Some("Falta valor para --duration".to_string()))?
                    .parse()
                    .map_err(|_| Some("Valor invalido para --duration".to_string()))?;
                parsed.duration_secs = Some(secs);
            }
            "-h" | "--help" => {
                eprintln!(
                    "Siwopaper — Motor de fondos animados ultra-optimizado en Rust\n\n\
                     USO:\n\
                       siwopaper.exe [OPCIONES]\n\n\
                     OPCIONES:\n\
                       --preview                  Abre en ventana normal para pruebas\n\
                       --inspect-desktop          Muestra monitores y jerarquia Progman/WorkerW\n\
                       --video <RUTA>             Reproduce un video por hardware (DXVA zero-copy)\n\
                       --shader <PRESET|HLSL>     aurora | nebula | pulse_grid | ruta.hlsl\n\
                       --fps <1..240>             Limite de FPS (default 60)\n\
                       --per-monitor              Fondos independientes por cada monitor\n\
                       --span / --all-monitors    Extiende un fondo continuo a todos los monitores\n\
                       --monitor <INDICE>         Aplica --video/--shader al monitor indicado\n\
                       --duration <SEG>           Salir automaticamente tras N segundos (pruebas)"
                );
                return Err(None);
            }
            other => {
                return Err(Some(format!("Argumento desconocido: {other}")));
            }
        }
        i += 1;
    }

    Ok(parsed)
}

struct HighResTimer {
    handle: HANDLE,
}

impl HighResTimer {
    fn new() -> Option<Self> {
        unsafe {
            let handle = CreateWaitableTimerExW(
                None,
                None,
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS,
            )
            .ok()?;
            Some(Self { handle })
        }
    }

    fn wait_or_message(&self, duration: Duration) {
        let mut due_100ns = -((duration.as_nanos() / 100).max(1) as i64);
        unsafe {
            let _ = SetWaitableTimer(self.handle, &mut due_100ns, 0, None, None, false);
            let handles = [self.handle];
            let timeout_ms = (duration.as_millis() as u32).saturating_add(20).max(1);
            let _ = MsgWaitForMultipleObjectsEx(
                Some(&handles),
                timeout_ms,
                QS_ALLINPUT,
                MWMO_INPUTAVAILABLE,
            );
        }
    }
}

impl Drop for HighResTimer {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.handle);
        }
    }
}

struct MonitorSlot {
    index: usize,
    label: String,
    is_primary: bool,
    host: DesktopHost,
    surface: MonitorSurface,
    video: Option<HardwareVideoPlayer>,
    source: WallpaperSource,
    auto_pause_reason: Option<&'static str>,
    was_paused: bool,
    needs_redraw: bool,
    start_time: Instant,
    paused_at: Option<Instant>,
    accumulated_pause: Duration,
    fps_window_start: Instant,
    fps_frames: u32,
    actual_fps: f32,
}

impl MonitorSlot {
    fn new(
        gpu: &GpuContext,
        index: usize,
        label: String,
        is_primary: bool,
        rect: RECT,
        monitor_handle: Option<HMONITOR>,
        preview: bool,
    ) -> Result<Self, String> {
        let host = DesktopHost::create_for_rect(rect, monitor_handle, preview, Some(wnd_proc))?;
        let (w, h) = host.dimensions();
        let surface = MonitorSurface::new(gpu, host.hwnd, w, h)?;
        let now = Instant::now();
        Ok(Self {
            index,
            label,
            is_primary,
            host,
            surface,
            video: None,
            source: WallpaperSource::default(),
            auto_pause_reason: None,
            was_paused: false,
            needs_redraw: true,
            start_time: now,
            paused_at: None,
            accumulated_pause: Duration::ZERO,
            fps_window_start: now,
            fps_frames: 0,
            actual_fps: 0.0,
        })
    }

    fn is_paused(&self, manually_paused: bool) -> bool {
        manually_paused || self.auto_pause_reason.is_some()
    }

    fn pause_reason(&self, manually_paused: bool) -> Option<&'static str> {
        if manually_paused {
            Some("Manual")
        } else {
            self.auto_pause_reason
        }
    }

    fn apply_source(
        &mut self,
        gpu: &GpuContext,
        controller_hwnd: HWND,
        source: WallpaperSource,
        manually_paused: bool,
        config: &Config,
    ) -> Result<(), String> {
        match &source {
            WallpaperSource::ShaderPreset { preset } => {
                self.video = None;
                self.surface.load_shader_preset(gpu, *preset)?;
            }
            WallpaperSource::CustomShader { path } => {
                self.video = None;
                self.surface.load_custom_shader(gpu, path)?;
            }
            WallpaperSource::Video { path, .. } => {
                let paused = self.is_paused(manually_paused);
                if self.video.is_none() {
                    let player = HardwareVideoPlayer::new(
                        &gpu.device,
                        controller_hwnd,
                        WM_APP_VIDEO_EVENT,
                        config.muted,
                        config.volume,
                        config.playback_rate,
                    )?;
                    self.video = Some(player);
                }
                let player = self.video.as_mut().unwrap();
                player.set_paused(paused);
                player.open(path)?;
            }
        }
        self.source = source;
        self.needs_redraw = true;
        Ok(())
    }

    fn sync_pause(&mut self, manually_paused: bool) -> bool {
        let now_paused = self.is_paused(manually_paused);
        if now_paused == self.was_paused {
            return false;
        }
        self.was_paused = now_paused;

        if now_paused {
            self.paused_at = Some(Instant::now());
            self.actual_fps = 0.0;
            if let Some(video) = &mut self.video {
                video.set_paused(true);
            }
        } else {
            if let Some(t) = self.paused_at.take() {
                self.accumulated_pause += t.elapsed();
            }
            if let Some(video) = &mut self.video {
                video.set_paused(false);
            }
            self.fps_window_start = Instant::now();
            self.fps_frames = 0;
            self.needs_redraw = true;
        }
        true
    }

    fn normalized_mouse(&self, cursor: Option<POINT>) -> [f32; 2] {
        if let Some(pt) = cursor {
            let r = self.host.screen_rect;
            let w = (r.right - r.left).max(1) as f32;
            let h = (r.bottom - r.top).max(1) as f32;
            [
                ((pt.x - r.left) as f32 / w).clamp(0.0, 1.0),
                ((pt.y - r.top) as f32 / h).clamp(0.0, 1.0),
            ]
        } else {
            [0.5, 0.5]
        }
    }

    fn tick_render(
        &mut self,
        gpu: &GpuContext,
        manually_paused: bool,
        cursor: Option<POINT>,
    ) -> PresentResult {
        if self.is_paused(manually_paused) {
            return PresentResult::Ok;
        }

        match &self.source {
            WallpaperSource::Video { fit, .. } => {
                let fit = *fit;
                let mut drew = false;
                if let Some(video) = &mut self.video {
                    match video.poll_and_transfer(&gpu.device) {
                        Ok(true) => drew = true,
                        Ok(false) => {}
                        Err(e) => eprintln!("Error frame video [M{}]: {e}", self.index),
                    }
                    if drew || self.needs_redraw {
                        if let Some(vsurf) = video.surface() {
                            self.needs_redraw = false;
                            let res = self.surface.render_video_surface(gpu, vsurf, fit);
                            self.record_frame();
                            return res;
                        }
                    }
                }
                PresentResult::Ok
            }
            WallpaperSource::ShaderPreset { .. } | WallpaperSource::CustomShader { .. } => {
                let elapsed = self
                    .start_time
                    .elapsed()
                    .saturating_sub(self.accumulated_pause)
                    .as_secs_f32();
                let mouse = self.normalized_mouse(cursor);
                self.needs_redraw = false;
                let res = self.surface.render_shader(gpu, elapsed, mouse);
                self.record_frame();
                res
            }
        }
    }

    fn record_frame(&mut self) {
        self.fps_frames += 1;
        let elapsed = self.fps_window_start.elapsed();
        if elapsed >= Duration::from_secs(1) {
            self.actual_fps = self.fps_frames as f32 / elapsed.as_secs_f32();
            self.fps_frames = 0;
            self.fps_window_start = Instant::now();
            self.host.ensure_z_order();
        }
    }

    fn to_status(&self, manually_paused: bool) -> MonitorStatus {
        MonitorStatus {
            index: self.index,
            label: self.label.clone(),
            is_primary: self.is_primary,
            position: (self.host.screen_rect.left, self.host.screen_rect.top),
            resolution: (self.surface.width, self.surface.height),
            source: self.source.clone(),
            paused: self.is_paused(manually_paused),
            pause_reason: self
                .pause_reason(manually_paused)
                .map(|s| s.to_string()),
            actual_fps: self.actual_fps,
        }
    }
}

struct App {
    controller: ControllerWindow,
    gpu: GpuContext,
    slots: Vec<MonitorSlot>,
    tray: TrayIcon,
    ipc: IpcServer,
    config: Config,
    preview: bool,
    manually_paused: bool,
    session_locked: bool,
    all_were_paused: bool,
    running: bool,
    last_occlusion_check: Instant,
    last_tooltip_update: Instant,
}

impl App {
    fn new(launch: LaunchArgs) -> Result<Self, String> {
        let mut config = Config::load();
        if let Some(layout) = launch.layout_override {
            config.layout = layout;
        }
        if let Some(fps) = launch.fps_override {
            config.fps_cap = fps;
        }

        let target_idx = launch.monitor_override.unwrap_or(0);
        if let Some(video_path) = launch.video_override {
            let fit = match config.source_for_monitor(target_idx) {
                WallpaperSource::Video { fit, .. } => fit,
                _ => FitMode::Cover,
            };
            config.set_source_for_monitor(
                target_idx,
                WallpaperSource::Video {
                    path: video_path,
                    fit,
                },
            );
        } else if let Some(shader_arg) = launch.shader_override {
            let src = if let Some(preset) = ShaderPreset::from_str_loose(&shader_arg) {
                WallpaperSource::ShaderPreset { preset }
            } else {
                WallpaperSource::CustomShader {
                    path: PathBuf::from(shader_arg),
                }
            };
            config.set_source_for_monitor(target_idx, src);
        }

        let controller = ControllerWindow::create(Some(wnd_proc))?;
        TASKBAR_CREATED_MSG.with(|m| *m.borrow_mut() = controller.taskbar_created_msg);

        let gpu = GpuContext::new()?;
        let tray = TrayIcon::new(controller.hwnd, WM_APP_TRAY)?;
        let ipc = IpcServer::start(controller.hwnd, WM_APP_IPC);

        let now = Instant::now();
        let mut app = Self {
            controller,
            gpu,
            slots: Vec::new(),
            tray,
            ipc,
            config,
            preview: launch.preview,
            manually_paused: false,
            session_locked: false,
            all_were_paused: false,
            running: true,
            last_occlusion_check: now - Duration::from_secs(1),
            last_tooltip_update: now - Duration::from_secs(2),
        };

        app.rebuild_slots()?;
        app.update_tray_tooltip();

        if let Some(first) = app.slots.first() {
            eprintln!(
                "Siwopaper iniciado | modo={} | monitores={} | layout={:?} | fps_cap={}",
                first.host.mode,
                app.slots.len(),
                app.config.layout,
                app.config.fps_cap
            );
        }

        Ok(app)
    }

    fn rebuild_slots(&mut self) -> Result<(), String> {
        self.slots.clear();

        if self.preview {
            let rect = RECT {
                left: 120,
                top: 120,
                right: 1400,
                bottom: 840,
            };
            let mut slot = MonitorSlot::new(
                &self.gpu,
                0,
                "Preview Window".to_string(),
                true,
                rect,
                None,
                true,
            )?;
            let src = self.config.source_for_monitor(0);
            if let Err(e) = slot.apply_source(
                &self.gpu,
                self.controller.hwnd,
                src,
                self.manually_paused,
                &self.config,
            ) {
                eprintln!("Aviso al cargar fuente inicial ({e}); volviendo a Aurora.");
                let _ = slot.apply_source(
                    &self.gpu,
                    self.controller.hwnd,
                    WallpaperSource::default(),
                    self.manually_paused,
                    &self.config,
                );
            }
            self.slots.push(slot);
            return Ok(());
        }

        match self.config.layout {
            MonitorLayout::SpanAll => {
                let rect = virtual_desktop_rect();
                let mut slot = MonitorSlot::new(
                    &self.gpu,
                    0,
                    "Todos los monitores (Span)".to_string(),
                    true,
                    rect,
                    None,
                    false,
                )?;
                let src = self.config.source_for_monitor(0);
                if let Err(e) = slot.apply_source(
                    &self.gpu,
                    self.controller.hwnd,
                    src,
                    self.manually_paused,
                    &self.config,
                ) {
                    eprintln!("Aviso al cargar fuente Span ({e}); volviendo a Aurora.");
                    let _ = slot.apply_source(
                        &self.gpu,
                        self.controller.hwnd,
                        WallpaperSource::default(),
                        self.manually_paused,
                        &self.config,
                    );
                }
                self.slots.push(slot);
            }
            MonitorLayout::PerMonitor => {
                let monitors = enumerate_monitors();
                let monitors = if monitors.is_empty() {
                    vec![desktop::MonitorInfo {
                        index: 0,
                        label: "Monitor 1 (Principal)".to_string(),
                        handle: HMONITOR::default(),
                        rect: RECT {
                            left: 0,
                            top: 0,
                            right: 1920,
                            bottom: 1080,
                        },
                        is_primary: true,
                    }]
                } else {
                    monitors
                };

                for mon in monitors {
                    let handle_opt = if mon.handle.is_invalid() {
                        None
                    } else {
                        Some(mon.handle)
                    };
                    let mut slot = MonitorSlot::new(
                        &self.gpu,
                        mon.index,
                        mon.label,
                        mon.is_primary,
                        mon.rect,
                        handle_opt,
                        false,
                    )?;
                    let src = self.config.source_for_monitor(mon.index);
                    if let Err(e) = slot.apply_source(
                        &self.gpu,
                        self.controller.hwnd,
                        src,
                        self.manually_paused,
                        &self.config,
                    ) {
                        eprintln!(
                            "Aviso cargando fuente en M{} ({e}); volviendo a Aurora.",
                            mon.index
                        );
                        let _ = slot.apply_source(
                            &self.gpu,
                            self.controller.hwnd,
                            WallpaperSource::default(),
                            self.manually_paused,
                            &self.config,
                        );
                    }
                    self.slots.push(slot);
                }
            }
        }

        Ok(())
    }

    fn all_paused(&self) -> bool {
        !self.slots.is_empty() && self.slots.iter().all(|s| s.is_paused(self.manually_paused))
    }

    fn summary_pause_reason(&self) -> Option<&'static str> {
        if self.manually_paused {
            return Some("Manual");
        }
        self.slots
            .first()
            .and_then(|s| s.pause_reason(self.manually_paused))
    }

    fn summary_fps(&self) -> f32 {
        self.slots
            .iter()
            .map(|s| s.actual_fps)
            .fold(0.0f32, f32::max)
    }

    fn apply_source_to_monitor(
        &mut self,
        monitor: Option<usize>,
        source: WallpaperSource,
    ) -> Result<(), String> {
        let target_idx = match self.config.layout {
            MonitorLayout::SpanAll => 0,
            MonitorLayout::PerMonitor => monitor.unwrap_or(0),
        };

        let pos = self
            .slots
            .iter()
            .position(|s| s.index == target_idx)
            .unwrap_or(0);
        let slot = self
            .slots
            .get_mut(pos)
            .ok_or_else(|| "No hay monitores activos.".to_string())?;

        let actual_idx = slot.index;
        slot.apply_source(
            &self.gpu,
            self.controller.hwnd,
            source.clone(),
            self.manually_paused,
            &self.config,
        )?;
        self.config.set_source_for_monitor(actual_idx, source);
        let _ = self.config.save();
        self.update_tray_tooltip();
        Ok(())
    }

    fn update_tray_tooltip(&self) {
        let tip = if self.all_paused() {
            match self.summary_pause_reason() {
                Some(r) => format!("Siwopaper — Pausado ({r})"),
                None => "Siwopaper — Pausado".to_string(),
            }
        } else {
            let active_count = self
                .slots
                .iter()
                .filter(|s| !s.is_paused(self.manually_paused))
                .count();
            format!(
                "Siwopaper — {active_count}/{} monitores ({:.0} FPS)",
                self.slots.len(),
                self.summary_fps()
            )
        };
        self.tray.set_tooltip(&tip);
    }

    fn sync_all_pause_transitions(&mut self) {
        let mut any_changed = false;
        for slot in &mut self.slots {
            if slot.sync_pause(self.manually_paused) {
                any_changed = true;
            }
        }

        let all_now_paused = self.all_paused();
        if all_now_paused && !self.all_were_paused {
            self.gpu.trim_gpu_memory();
        }
        self.all_were_paused = all_now_paused;

        if any_changed {
            self.update_tray_tooltip();
        }
    }

    fn refresh_occlusion(&mut self, force: bool) {
        if !force && self.last_occlusion_check.elapsed() < Duration::from_millis(250) {
            return;
        }
        self.last_occlusion_check = Instant::now();

        for slot in &mut self.slots {
            if slot.host.mode == DesktopMode::PreviewWindow {
                slot.auto_pause_reason = if self.config.pause_policy.pause_on_session_lock
                    && self.session_locked
                {
                    Some("Sesion bloqueada")
                } else {
                    None
                };
            } else {
                slot.auto_pause_reason = occlusion::check_auto_pause(
                    self.config.pause_policy,
                    self.session_locked,
                    slot.host.hwnd,
                    slot.host.screen_rect,
                    slot.host.target_monitor,
                );
            }
        }
        self.sync_all_pause_transitions();
    }

    fn handle_ipc_requests(&mut self) {
        while let Some(req) = self.ipc.try_recv() {
            let response = self.execute_command(req.command);
            let _ = req.reply.send(response);
        }
    }

    fn execute_command(&mut self, cmd: Command) -> Response {
        match cmd {
            Command::SetVideo { path, fit, monitor } => {
                let target_idx = monitor.unwrap_or(0);
                let chosen_fit = fit.unwrap_or(match self.config.source_for_monitor(target_idx) {
                    WallpaperSource::Video { fit, .. } => fit,
                    _ => FitMode::Cover,
                });
                match self.apply_source_to_monitor(
                    monitor,
                    WallpaperSource::Video {
                        path: path.clone(),
                        fit: chosen_fit,
                    },
                ) {
                    Ok(()) => Response::Ok {
                        message: format!(
                            "Video cargado en M{}: {}",
                            target_idx + 1,
                            path.display()
                        ),
                    },
                    Err(e) => Response::Error { message: e },
                }
            }
            Command::SetShaderPreset { preset, monitor } => {
                match self.apply_source_to_monitor(
                    monitor,
                    WallpaperSource::ShaderPreset { preset },
                ) {
                    Ok(()) => Response::Ok {
                        message: format!("Shader activo: {}", preset.display_name()),
                    },
                    Err(e) => Response::Error { message: e },
                }
            }
            Command::SetCustomShader { path, monitor } => {
                match self.apply_source_to_monitor(
                    monitor,
                    WallpaperSource::CustomShader { path: path.clone() },
                ) {
                    Ok(()) => Response::Ok {
                        message: format!("Shader HLSL compilado: {}", path.display()),
                    },
                    Err(e) => Response::Error { message: e },
                }
            }
            Command::SetLayout { layout } => {
                if self.config.layout != layout {
                    self.config.layout = layout;
                    let _ = self.config.save();
                    if let Err(e) = self.rebuild_slots() {
                        return Response::Error { message: e };
                    }
                    self.refresh_occlusion(true);
                }
                Response::Ok {
                    message: format!("Modo multimonitor actualizado: {layout:?}"),
                }
            }
            Command::SetAutostart { enabled } => {
                let exe = std::env::current_exe()
                    .unwrap_or_else(|_| find_sibling_binary("siwopaper.exe"));
                match set_autostart_enabled(enabled, &exe) {
                    Ok(()) => Response::Ok {
                        message: if enabled {
                            "Inicio automatico con Windows activado".to_string()
                        } else {
                            "Inicio automatico con Windows desactivado".to_string()
                        },
                    },
                    Err(e) => Response::Error { message: e },
                }
            }
            Command::SetFps { fps } => {
                self.config.fps_cap = fps.clamp(1, 240);
                let _ = self.config.save();
                Response::Ok {
                    message: format!("Limite de FPS actualizado a {}", self.config.fps_cap),
                }
            }
            Command::SetVolume { volume } => {
                self.config.volume = volume.clamp(0.0, 1.0);
                if self.config.volume > 0.0 {
                    self.config.muted = false;
                }
                for slot in &self.slots {
                    if let Some(v) = &slot.video {
                        v.set_muted(self.config.muted);
                        v.set_volume(self.config.volume);
                    }
                }
                let _ = self.config.save();
                Response::Ok {
                    message: format!("Volumen: {:.0}%", self.config.volume * 100.0),
                }
            }
            Command::SetMuted { muted } => {
                self.config.muted = muted;
                for slot in &self.slots {
                    if let Some(v) = &slot.video {
                        v.set_muted(muted);
                    }
                }
                let _ = self.config.save();
                Response::Ok {
                    message: if muted {
                        "Audio silenciado".to_string()
                    } else {
                        "Audio activado".to_string()
                    },
                }
            }
            Command::SetSpeed { rate } => {
                self.config.playback_rate = rate.clamp(0.25, 4.0);
                for slot in &self.slots {
                    if let Some(v) = &slot.video {
                        v.set_playback_rate(self.config.playback_rate);
                    }
                }
                let _ = self.config.save();
                Response::Ok {
                    message: format!("Velocidad: {:.2}x", self.config.playback_rate),
                }
            }
            Command::SetPausePolicy { policy } => {
                self.config.pause_policy = policy;
                let _ = self.config.save();
                self.refresh_occlusion(true);
                Response::Ok {
                    message: "Politica de auto-pausa actualizada".to_string(),
                }
            }
            Command::Pause => {
                self.manually_paused = true;
                self.sync_all_pause_transitions();
                Response::Ok {
                    message: "Fondo pausado".to_string(),
                }
            }
            Command::Resume => {
                self.manually_paused = false;
                self.sync_all_pause_transitions();
                Response::Ok {
                    message: "Fondo reanudado".to_string(),
                }
            }
            Command::TogglePause => {
                self.manually_paused = !self.manually_paused;
                self.sync_all_pause_transitions();
                Response::Ok {
                    message: if self.manually_paused {
                        "Fondo pausado".to_string()
                    } else {
                        "Fondo reanudado".to_string()
                    },
                }
            }
            Command::Reload => match self.rebuild_slots() {
                Ok(()) => Response::Ok {
                    message: "Monitores y fuentes recargados".to_string(),
                },
                Err(e) => Response::Error { message: e },
            },
            Command::Status => {
                let monitors: Vec<MonitorStatus> = self
                    .slots
                    .iter()
                    .map(|s| s.to_status(self.manually_paused))
                    .collect();
                let primary_res = self
                    .slots
                    .first()
                    .map(|s| (s.surface.width, s.surface.height))
                    .unwrap_or((0, 0));
                let desktop_mode = self
                    .slots
                    .first()
                    .map(|s| s.host.mode.to_string())
                    .unwrap_or_else(|| "Desconectado".to_string());
                let primary_source = self
                    .slots
                    .first()
                    .map(|s| s.source.clone())
                    .unwrap_or_else(|| self.config.source.clone());

                Response::Status(EngineStatus {
                    running: self.running,
                    paused: self.all_paused(),
                    manually_paused: self.manually_paused,
                    pause_reason: self.summary_pause_reason().map(|s| s.to_string()),
                    source: primary_source,
                    layout: self.config.layout,
                    monitors,
                    autostart_enabled: is_autostart_enabled(),
                    fps_cap: self.config.fps_cap,
                    actual_fps: self.summary_fps(),
                    volume: self.config.volume,
                    muted: self.config.muted,
                    desktop_mode,
                    resolution: primary_res,
                    pause_policy: self.config.pause_policy,
                })
            }
            Command::Shutdown => {
                self.running = false;
                Response::Ok {
                    message: "Deteniendo Siwopaper...".to_string(),
                }
            }
        }
    }

    fn launch_ui_app() -> bool {
        let ui_exe = find_sibling_binary("siwopaper-ui.exe");
        if ui_exe.exists() {
            return std::process::Command::new(ui_exe).spawn().is_ok();
        }
        false
    }

    fn handle_menu_command(&mut self, id: u16) {
        match id {
            MENU_OPEN_UI => {
                if !Self::launch_ui_app() {
                    eprintln!("No se encontro siwopaper-ui.exe junto a siwopaper.exe");
                }
            }
            MENU_TOGGLE_PAUSE => {
                self.manually_paused = !self.manually_paused;
                self.sync_all_pause_transitions();
            }
            MENU_OPEN_VIDEO => {
                let filters = [
                    (
                        "Videos soportados (*.mp4;*.webm;*.mkv;*.mov;*.wmv)",
                        "*.mp4;*.webm;*.mkv;*.mov;*.wmv",
                    ),
                    ("Todos los archivos (*.*)", "*.*"),
                ];
                if let Some(path) = open_file_dialog(
                    self.controller.hwnd,
                    "Seleccionar video para Siwopaper",
                    &filters,
                ) {
                    let fit = match self.config.source_for_monitor(0) {
                        WallpaperSource::Video { fit, .. } => fit,
                        _ => FitMode::Cover,
                    };
                    if let Err(e) =
                        self.apply_source_to_monitor(Some(0), WallpaperSource::Video { path, fit })
                    {
                        eprintln!("Error abriendo video: {e}");
                    }
                }
            }
            MENU_OPEN_SHADER => {
                let filters = [
                    ("Shaders HLSL (*.hlsl)", "*.hlsl"),
                    ("Todos los archivos (*.*)", "*.*"),
                ];
                if let Some(path) =
                    open_file_dialog(self.controller.hwnd, "Seleccionar shader HLSL", &filters)
                {
                    if let Err(e) =
                        self.apply_source_to_monitor(Some(0), WallpaperSource::CustomShader { path })
                    {
                        eprintln!("Error compilando shader: {e}");
                    }
                }
            }
            MENU_SHADER_AURORA => {
                let _ = self.apply_source_to_monitor(
                    Some(0),
                    WallpaperSource::ShaderPreset {
                        preset: ShaderPreset::Aurora,
                    },
                );
            }
            MENU_SHADER_NEBULA => {
                let _ = self.apply_source_to_monitor(
                    Some(0),
                    WallpaperSource::ShaderPreset {
                        preset: ShaderPreset::Nebula,
                    },
                );
            }
            MENU_SHADER_GRID => {
                let _ = self.apply_source_to_monitor(
                    Some(0),
                    WallpaperSource::ShaderPreset {
                        preset: ShaderPreset::PulseGrid,
                    },
                );
            }
            MENU_FIT_COVER | MENU_FIT_CONTAIN | MENU_FIT_STRETCH => {
                let new_fit = match id {
                    MENU_FIT_CONTAIN => FitMode::Contain,
                    MENU_FIT_STRETCH => FitMode::Stretch,
                    _ => FitMode::Cover,
                };
                for slot in &mut self.slots {
                    if let WallpaperSource::Video { fit, .. } = &mut slot.source {
                        *fit = new_fit;
                        slot.needs_redraw = true;
                        self.config
                            .set_source_for_monitor(slot.index, slot.source.clone());
                    }
                }
                let _ = self.config.save();
            }
            MENU_FPS_24 | MENU_FPS_30 | MENU_FPS_60 | MENU_FPS_120 => {
                self.config.fps_cap = match id {
                    MENU_FPS_24 => 24,
                    MENU_FPS_30 => 30,
                    MENU_FPS_120 => 120,
                    _ => 60,
                };
                let _ = self.config.save();
            }
            MENU_TOGGLE_MUTE => {
                self.config.muted = !self.config.muted;
                for slot in &self.slots {
                    if let Some(v) = &slot.video {
                        v.set_muted(self.config.muted);
                    }
                }
                let _ = self.config.save();
            }
            MENU_TOGGLE_AUTOPAUSE => {
                let enable = !(self.config.pause_policy.pause_on_fullscreen
                    || self.config.pause_policy.pause_on_maximized);
                self.config.pause_policy.pause_on_fullscreen = enable;
                self.config.pause_policy.pause_on_maximized = enable;
                let _ = self.config.save();
                self.refresh_occlusion(true);
            }
            MENU_TOGGLE_AUTOSTART => {
                let next = !is_autostart_enabled();
                let exe = std::env::current_exe()
                    .unwrap_or_else(|_| find_sibling_binary("siwopaper.exe"));
                if let Err(e) = set_autostart_enabled(next, &exe) {
                    eprintln!("Error actualizando inicio automatico: {e}");
                }
            }
            MENU_LAYOUT_PER_MONITOR => {
                let _ = self.execute_command(Command::SetLayout {
                    layout: MonitorLayout::PerMonitor,
                });
            }
            MENU_LAYOUT_SPAN => {
                let _ = self.execute_command(Command::SetLayout {
                    layout: MonitorLayout::SpanAll,
                });
            }
            MENU_REATTACH => {
                if let Err(e) = self.rebuild_slots() {
                    eprintln!("Error re-acoplando monitores: {e}");
                }
            }
            MENU_EXIT => {
                self.running = false;
            }
            _ => {}
        }
    }

    fn process_window_events(&mut self) {
        let drained: Vec<WindowEvent> = EVENT_QUEUE.with(|q| q.borrow_mut().drain(..).collect());
        for ev in drained {
            match ev {
                WindowEvent::Resize(hwnd_raw, w, h) => {
                    if let Some(slot) = self
                        .slots
                        .iter_mut()
                        .find(|s| s.host.hwnd.0 as isize == hwnd_raw)
                    {
                        if slot.surface.resize(&self.gpu, w, h).is_ok() {
                            slot.needs_redraw = true;
                        }
                    }
                }
                WindowEvent::DisplayChange => {
                    let _ = self.rebuild_slots();
                    self.refresh_occlusion(true);
                }
                WindowEvent::TaskbarCreated => {
                    self.tray.reinstall();
                    let _ = self.rebuild_slots();
                }
                WindowEvent::SessionLocked(locked) => {
                    self.session_locked = locked;
                    self.refresh_occlusion(true);
                }
                WindowEvent::PowerChanged => {
                    self.refresh_occlusion(true);
                }
                WindowEvent::TrayDoubleClick => {
                    if !Self::launch_ui_app() {
                        self.manually_paused = !self.manually_paused;
                        self.sync_all_pause_transitions();
                    }
                }
                WindowEvent::TrayContextMenu => {
                    self.tray.show_context_menu(
                        &self.config,
                        self.all_paused(),
                        self.summary_pause_reason(),
                        self.summary_fps(),
                        is_autostart_enabled(),
                    );
                }
                WindowEvent::MenuCommand(id) => {
                    self.handle_menu_command(id);
                }
                WindowEvent::IpcWake => {
                    self.handle_ipc_requests();
                }
                WindowEvent::VideoEvent => {
                    for slot in &self.slots {
                        if let Some(video) = &slot.video {
                            if let Some(err_code) = video.take_error() {
                                eprintln!(
                                    "Error en Media Foundation [M{}] (codigo {err_code})",
                                    slot.index
                                );
                            }
                        }
                    }
                }
                WindowEvent::CloseRequested => {
                    self.running = false;
                }
            }
        }
        self.handle_ipc_requests();
    }

    fn recover_device_lost(&mut self) {
        eprintln!("Dispositivo D3D11 perdido; recreando GpuContext y superficies...");
        self.slots.clear();
        if let Ok(new_gpu) = GpuContext::new() {
            self.gpu = new_gpu;
            let _ = self.rebuild_slots();
        }
    }

    fn tick_render(&mut self) {
        let mut pt = POINT::default();
        let cursor = if unsafe { GetCursorPos(&mut pt).is_ok() } {
            Some(pt)
        } else {
            None
        };

        let mut device_lost = false;
        for slot in &mut self.slots {
            if matches!(
                slot.tick_render(&self.gpu, self.manually_paused, cursor),
                PresentResult::DeviceLost
            ) {
                device_lost = true;
                break;
            }
        }

        if device_lost {
            self.recover_device_lost();
        } else if self.last_tooltip_update.elapsed() >= Duration::from_secs(2) {
            self.last_tooltip_update = Instant::now();
            self.update_tray_tooltip();
        }
    }
}

fn pump_win32_messages() {
    unsafe {
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn main() {
    if std::env::args().any(|a| a == "--help" || a == "-h" || a == "--inspect-desktop") {
        unsafe {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }

    desktop::init_dpi_awareness();

    let launch = match parse_launch_args() {
        Ok(args) => args,
        Err(Some(msg)) => {
            eprintln!("Error: {msg}");
            std::process::exit(1);
        }
        Err(None) => return,
    };

    if launch.inspect_desktop {
        desktop::print_desktop_diagnostics();
        return;
    }

    let max_duration = launch.duration_secs.map(Duration::from_secs);

    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }

    let timer = HighResTimer::new();
    let run_started = Instant::now();

    match App::new(launch) {
        Ok(mut app) => {
            while app.running {
                if let Some(limit) = max_duration {
                    if run_started.elapsed() >= limit {
                        break;
                    }
                }

                let frame_start = Instant::now();
                pump_win32_messages();
                app.process_window_events();
                app.refresh_occlusion(false);

                if !app.running {
                    break;
                }

                if app.all_paused() {
                    unsafe {
                        let _ = MsgWaitForMultipleObjectsEx(
                            None,
                            250,
                            QS_ALLINPUT,
                            MWMO_INPUTAVAILABLE,
                        );
                    }
                    continue;
                }

                app.tick_render();

                let frame_budget =
                    Duration::from_secs_f64(1.0 / (app.config.fps_cap.max(1) as f64));
                let spent = frame_start.elapsed();
                if let Some(remaining) = frame_budget.checked_sub(spent) {
                    if remaining >= Duration::from_millis(1) {
                        if let Some(t) = &timer {
                            t.wait_or_message(remaining);
                        } else {
                            unsafe {
                                let _ = MsgWaitForMultipleObjectsEx(
                                    None,
                                    remaining.as_millis().max(1) as u32,
                                    QS_ALLINPUT,
                                    MWMO_INPUTAVAILABLE,
                                );
                            }
                        }
                    }
                }
            }
        }
        Err(e) => {
            eprintln!("Error fatal iniciando Siwopaper: {e}");
            unsafe {
                CoUninitialize();
            }
            std::process::exit(1);
        }
    }

    unsafe {
        CoUninitialize();
    }
}
