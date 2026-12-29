#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use serde::Serialize;
use siwopaper_core::{
    find_sibling_binary, is_autostart_enabled, send_command, set_autostart_enabled, Command,
    Config, EngineStatus, FitMode, Library, MonitorLayout, PausePolicy, Response, ShaderPreset,
    WallpaperItem, WallpaperSource,
};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command as ProcessCommand;
use std::thread;
use std::time::Duration;
use tauri::{DragDropEvent, Emitter, WindowEvent};
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_ALLOWMULTISELECT, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR,
    OFN_PATHMUSTEXIST, OPENFILENAMEW,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Serialize)]
struct AppSnapshot {
    daemon_running: bool,
    status: Option<EngineStatus>,
    config: Config,
    library: Vec<WallpaperItem>,
    autostart_enabled: bool,
    config_dir: String,
}

#[derive(Debug, Clone, Serialize)]
struct ImportResult {
    items: Vec<WallpaperItem>,
    added: usize,
    errors: Vec<String>,
}

fn query_status() -> Option<EngineStatus> {
    match send_command(&Command::Status) {
        Ok(Response::Status(s)) => Some(s),
        _ => None,
    }
}

fn ensure_daemon_running_sync() -> Result<EngineStatus, String> {
    if let Some(status) = query_status() {
        return Ok(status);
    }

    let engine_path = find_sibling_binary("siwopaper.exe");
    ProcessCommand::new(&engine_path)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| {
            format!(
                "No se pudo iniciar el motor '{}' ({e}). Coloca siwopaper.exe junto a siwopaper-ui.exe.",
                engine_path.display()
            )
        })?;

    for _ in 0..35 {
        thread::sleep(Duration::from_millis(100));
        if let Some(status) = query_status() {
            return Ok(status);
        }
    }

    Err("El motor Siwopaper tardó demasiado en responder por IPC.".to_string())
}

fn send_and_get_status(cmd: &Command, auto_start: bool) -> Result<EngineStatus, String> {
    if auto_start {
        let _ = ensure_daemon_running_sync()?;
    }

    match send_command(cmd)? {
        Response::Ok { .. } => query_status().ok_or_else(|| {
            "El comando se aplicó, pero no se pudo leer el estado actualizado.".to_string()
        }),
        Response::Status(s) => Ok(s),
        Response::Error { message } => Err(message),
    }
}

fn open_multi_file_dialog_native() -> Vec<PathBuf> {
    let filter_pairs = [
        (
            "Fondos Siwopaper (*.mp4;*.webm;*.mkv;*.mov;*.wmv;*.hlsl)",
            "*.mp4;*.webm;*.mkv;*.mov;*.wmv;*.m4v;*.avi;*.hlsl",
        ),
        (
            "Videos (*.mp4;*.webm;*.mkv;*.mov;*.wmv;*.m4v;*.avi)",
            "*.mp4;*.webm;*.mkv;*.mov;*.wmv;*.m4v;*.avi",
        ),
        ("Shaders HLSL (*.hlsl)", "*.hlsl"),
        ("Todos los archivos (*.*)", "*.*"),
    ];

    let mut filter: Vec<u16> = Vec::new();
    for (desc, pat) in filter_pairs {
        filter.extend(desc.encode_utf16());
        filter.push(0);
        filter.extend(pat.encode_utf16());
        filter.push(0);
    }
    filter.push(0);

    let title_w: Vec<u16> = "Añadir fondos a Siwopaper"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    let mut buf = vec![0u16; 32768];

    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: HWND::default(),
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as u32,
        lpstrTitle: PCWSTR(title_w.as_ptr()),
        Flags: OFN_ALLOWMULTISELECT
            | OFN_EXPLORER
            | OFN_FILEMUSTEXIST
            | OFN_PATHMUSTEXIST
            | OFN_NOCHANGEDIR,
        ..Default::default()
    };

    let ok = unsafe { GetOpenFileNameW(&mut ofn).as_bool() };
    if !ok {
        return Vec::new();
    }

    let mut parts: Vec<String> = Vec::new();
    let mut start = 0usize;
    while start < buf.len() {
        let end = buf[start..]
            .iter()
            .position(|&c| c == 0)
            .map(|p| start + p)
            .unwrap_or(buf.len());
        if end == start {
            break;
        }
        parts.push(String::from_utf16_lossy(&buf[start..end]));
        start = end + 1;
    }

    if parts.is_empty() {
        Vec::new()
    } else if parts.len() == 1 {
        vec![PathBuf::from(&parts[0])]
    } else {
        let dir = PathBuf::from(&parts[0]);
        parts[1..].iter().map(|name| dir.join(name)).collect()
    }
}

fn import_paths_into_library(paths: &[PathBuf]) -> ImportResult {
    let mut lib = Library::load();
    let before = lib.items.len();
    let mut errors = Vec::new();

    for path in paths {
        if let Err(e) = lib.add_path(path) {
            errors.push(e);
        }
    }

    let added = lib.items.len().saturating_sub(before);
    let _ = lib.save();
    ImportResult {
        items: lib.items,
        added,
        errors,
    }
}

#[tauri::command]
fn get_state() -> AppSnapshot {
    let status = query_status();
    let config = Config::load();
    let library = Library::load().items;
    let autostart_enabled = is_autostart_enabled();
    let config_dir = Config::config_dir().to_string_lossy().into_owned();
    AppSnapshot {
        daemon_running: status.is_some(),
        status,
        config,
        library,
        autostart_enabled,
        config_dir,
    }
}

#[tauri::command]
async fn start_daemon() -> Result<EngineStatus, String> {
    tauri::async_runtime::spawn_blocking(ensure_daemon_running_sync)
        .await
        .map_err(|e| format!("Error de tarea interna: {e}"))?
}

#[tauri::command]
fn stop_daemon() -> Result<String, String> {
    match send_command(&Command::Shutdown) {
        Ok(Response::Ok { message }) => Ok(message),
        Ok(Response::Error { message }) => Err(message),
        Ok(Response::Status(_)) => Ok("Motor detenido".to_string()),
        Err(_) => Ok("El motor ya estaba detenido".to_string()),
    }
}

#[tauri::command]
async fn apply_shader_preset(
    preset: ShaderPreset,
    monitor: Option<usize>,
) -> Result<EngineStatus, String> {
    tauri::async_runtime::spawn_blocking(move || {
        send_and_get_status(&Command::SetShaderPreset { preset, monitor }, true)
    })
    .await
    .map_err(|e| format!("Error interno: {e}"))?
}

#[tauri::command]
async fn apply_custom_shader(
    path: String,
    monitor: Option<usize>,
) -> Result<EngineStatus, String> {
    tauri::async_runtime::spawn_blocking(move || {
        send_and_get_status(
            &Command::SetCustomShader {
                path: PathBuf::from(path),
                monitor,
            },
            true,
        )
    })
    .await
    .map_err(|e| format!("Error interno: {e}"))?
}

#[tauri::command]
async fn apply_video(
    path: String,
    fit: Option<FitMode>,
    monitor: Option<usize>,
) -> Result<EngineStatus, String> {
    tauri::async_runtime::spawn_blocking(move || {
        send_and_get_status(
            &Command::SetVideo {
                path: PathBuf::from(path),
                fit,
                monitor,
            },
            true,
        )
    })
    .await
    .map_err(|e| format!("Error interno: {e}"))?
}

#[tauri::command]
async fn set_layout(layout: MonitorLayout) -> Result<EngineStatus, String> {
    let mut cfg = Config::load();
    cfg.layout = layout;
    let _ = cfg.save();
    tauri::async_runtime::spawn_blocking(move || {
        send_and_get_status(&Command::SetLayout { layout }, true)
    })
    .await
    .map_err(|e| format!("Error interno: {e}"))?
}

#[tauri::command]
fn set_autostart(enabled: bool) -> Result<bool, String> {
    let engine_path = find_sibling_binary("siwopaper.exe");
    set_autostart_enabled(enabled, &engine_path)?;
    Ok(is_autostart_enabled())
}

#[tauri::command]
fn toggle_pause() -> Result<EngineStatus, String> {
    send_and_get_status(&Command::TogglePause, false)
}

#[tauri::command]
fn set_fps(fps: u32) -> Result<EngineStatus, String> {
    let mut cfg = Config::load();
    cfg.fps_cap = fps.clamp(1, 240);
    let _ = cfg.save();
    send_and_get_status(&Command::SetFps { fps: cfg.fps_cap }, false)
}

#[tauri::command]
fn set_volume(volume: f32) -> Result<EngineStatus, String> {
    let mut cfg = Config::load();
    cfg.volume = volume.clamp(0.0, 1.0);
    if cfg.volume > 0.0 {
        cfg.muted = false;
    }
    let _ = cfg.save();
    send_and_get_status(&Command::SetVolume { volume: cfg.volume }, false)
}

#[tauri::command]
fn set_muted(muted: bool) -> Result<EngineStatus, String> {
    let mut cfg = Config::load();
    cfg.muted = muted;
    let _ = cfg.save();
    send_and_get_status(&Command::SetMuted { muted }, false)
}

#[tauri::command]
fn set_speed(rate: f64) -> Result<EngineStatus, String> {
    let mut cfg = Config::load();
    cfg.playback_rate = rate.clamp(0.25, 4.0);
    let _ = cfg.save();
    send_and_get_status(
        &Command::SetSpeed {
            rate: cfg.playback_rate,
        },
        false,
    )
}

#[tauri::command]
fn set_fit_mode(fit: FitMode, monitor: Option<usize>) -> Result<EngineStatus, String> {
    let status = query_status().ok_or_else(|| "El motor no está ejecutándose.".to_string())?;
    let idx = monitor.unwrap_or(0);
    let src = status
        .monitors
        .iter()
        .find(|m| m.index == idx)
        .map(|m| m.source.clone())
        .unwrap_or_else(|| status.source.clone());

    match src {
        WallpaperSource::Video { path, .. } => send_and_get_status(
            &Command::SetVideo {
                path,
                fit: Some(fit),
                monitor: Some(idx),
            },
            false,
        ),
        _ => Ok(status),
    }
}

#[tauri::command]
fn set_pause_policy(policy: PausePolicy) -> Result<EngineStatus, String> {
    let mut cfg = Config::load();
    cfg.pause_policy = policy;
    let _ = cfg.save();
    send_and_get_status(&Command::SetPausePolicy { policy }, false)
}

#[tauri::command]
async fn pick_wallpapers_dialog() -> Result<ImportResult, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let paths = open_multi_file_dialog_native();
        if paths.is_empty() {
            let lib = Library::load();
            return ImportResult {
                items: lib.items,
                added: 0,
                errors: Vec::new(),
            };
        }
        import_paths_into_library(&paths)
    })
    .await
    .map_err(|e| format!("Error abriendo selector de archivos: {e}"))
}

#[tauri::command]
fn remove_wallpaper(id: String) -> Vec<WallpaperItem> {
    let mut lib = Library::load();
    if lib.remove(&id) {
        let _ = lib.save();
    }
    lib.items
}

#[tauri::command]
fn toggle_favorite(id: String) -> Vec<WallpaperItem> {
    let mut lib = Library::load();
    if lib.toggle_favorite(&id).is_some() {
        let _ = lib.save();
    }
    lib.items
}

#[tauri::command]
fn open_config_folder() -> Result<(), String> {
    let dir = Config::config_dir();
    let _ = std::fs::create_dir_all(&dir);
    ProcessCommand::new("explorer.exe")
        .arg(dir)
        .spawn()
        .map_err(|e| format!("No se pudo abrir la carpeta: {e}"))?;
    Ok(())
}

fn main() {
    tauri::Builder::default()
        .on_window_event(|window, event| {
            if let WindowEvent::DragDrop(dd) = event {
                match dd {
                    DragDropEvent::Enter { .. } => {
                        let _ = window.emit("siwopaper://drag-hover", true);
                    }
                    DragDropEvent::Leave => {
                        let _ = window.emit("siwopaper://drag-hover", false);
                    }
                    DragDropEvent::Drop { paths, .. } => {
                        let _ = window.emit("siwopaper://drag-hover", false);
                        let result = import_paths_into_library(paths);
                        let _ = window.emit("siwopaper://library-updated", result);
                    }
                    _ => {}
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_state,
            start_daemon,
            stop_daemon,
            apply_shader_preset,
            apply_custom_shader,
            apply_video,
            set_layout,
            set_autostart,
            toggle_pause,
            set_fps,
            set_volume,
            set_muted,
            set_speed,
            set_fit_mode,
            set_pause_policy,
            pick_wallpapers_dialog,
            remove_wallpaper,
            toggle_favorite,
            open_config_folder,
        ])
        .run(tauri::generate_context!())
        .expect("Error ejecutando Siwopaper UI");
}
