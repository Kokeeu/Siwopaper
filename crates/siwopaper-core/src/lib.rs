pub mod autostart;
pub mod config;
pub mod ipc;
pub mod library;

pub use autostart::{find_sibling_binary, is_autostart_enabled, set_autostart_enabled};
pub use config::{
    Config, FitMode, MonitorLayout, MonitorTarget, PausePolicy, ShaderPreset, WallpaperSource,
};
pub use ipc::{send_command, Command, EngineStatus, MonitorStatus, Response, PIPE_NAME};
pub use library::{Library, WallpaperItem};
