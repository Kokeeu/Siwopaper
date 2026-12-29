use crate::config::{FitMode, MonitorLayout, PausePolicy, ShaderPreset, WallpaperSource};
use serde::{Deserialize, Serialize};
use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;

pub const PIPE_NAME: &str = r"\\.\pipe\siwopaper-ipc";

pub fn send_command(cmd: &Command) -> Result<Response, String> {
    let mut pipe = OpenOptions::new()
        .read(true)
        .write(true)
        .open(PIPE_NAME)
        .map_err(|e| format!("No se pudo conectar al daemon ({PIPE_NAME}): {e}"))?;

    let mut payload =
        serde_json::to_string(cmd).map_err(|e| format!("Error serializando comando: {e}"))?;
    payload.push('\n');
    pipe.write_all(payload.as_bytes())
        .map_err(|e| format!("Error enviando comando: {e}"))?;
    pipe.flush()
        .map_err(|e| format!("Error vaciando buffer: {e}"))?;

    let mut reader = BufReader::new(pipe);
    let mut line = String::new();
    reader
        .read_line(&mut line)
        .map_err(|e| format!("Error leyendo respuesta: {e}"))?;

    serde_json::from_str(line.trim())
        .map_err(|e| format!("Respuesta invalida del daemon ({e}): {line}"))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Command {
    SetVideo {
        path: PathBuf,
        #[serde(default)]
        fit: Option<FitMode>,
        #[serde(default)]
        monitor: Option<usize>,
    },
    SetShaderPreset {
        preset: ShaderPreset,
        #[serde(default)]
        monitor: Option<usize>,
    },
    SetCustomShader {
        path: PathBuf,
        #[serde(default)]
        monitor: Option<usize>,
    },
    SetLayout {
        layout: MonitorLayout,
    },
    SetAutostart {
        enabled: bool,
    },
    SetFps {
        fps: u32,
    },
    SetVolume {
        volume: f32,
    },
    SetMuted {
        muted: bool,
    },
    SetSpeed {
        rate: f64,
    },
    SetPausePolicy {
        policy: PausePolicy,
    },
    Pause,
    Resume,
    TogglePause,
    Reload,
    Status,
    Shutdown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MonitorStatus {
    pub index: usize,
    pub label: String,
    pub is_primary: bool,
    pub position: (i32, i32),
    pub resolution: (u32, u32),
    pub source: WallpaperSource,
    pub paused: bool,
    pub pause_reason: Option<String>,
    pub actual_fps: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngineStatus {
    pub running: bool,
    pub paused: bool,
    pub manually_paused: bool,
    pub pause_reason: Option<String>,
    pub source: WallpaperSource,
    pub layout: MonitorLayout,
    pub monitors: Vec<MonitorStatus>,
    pub autostart_enabled: bool,
    pub fps_cap: u32,
    pub actual_fps: f32,
    pub volume: f32,
    pub muted: bool,
    pub desktop_mode: String,
    pub resolution: (u32, u32),
    pub pause_policy: PausePolicy,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Response {
    Ok { message: String },
    Status(EngineStatus),
    Error { message: String },
}
