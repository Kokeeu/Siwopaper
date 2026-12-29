use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum FitMode {
    #[default]
    Cover,
    Contain,
    Stretch,
}

impl FitMode {
    pub fn from_str_loose(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "cover" | "fill" => Some(Self::Cover),
            "contain" | "fit" => Some(Self::Contain),
            "stretch" => Some(Self::Stretch),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ShaderPreset {
    #[default]
    Aurora,
    Nebula,
    PulseGrid,
}

impl ShaderPreset {
    pub fn from_str_loose(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "aurora" => Some(Self::Aurora),
            "nebula" => Some(Self::Nebula),
            "pulse_grid" | "pulse-grid" | "grid" => Some(Self::PulseGrid),
            _ => None,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Aurora => "Aurora",
            Self::Nebula => "Nebula",
            Self::PulseGrid => "Pulse Grid",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WallpaperSource {
    ShaderPreset {
        preset: ShaderPreset,
    },
    CustomShader {
        path: PathBuf,
    },
    Video {
        path: PathBuf,
        #[serde(default)]
        fit: FitMode,
    },
}

impl Default for WallpaperSource {
    fn default() -> Self {
        Self::ShaderPreset {
            preset: ShaderPreset::Aurora,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PausePolicy {
    pub pause_on_fullscreen: bool,
    pub pause_on_maximized: bool,
    pub pause_on_battery: bool,
    pub pause_on_battery_saver: bool,
    pub pause_on_session_lock: bool,
}

impl Default for PausePolicy {
    fn default() -> Self {
        Self {
            pause_on_fullscreen: true,
            pause_on_maximized: true,
            pause_on_battery: false,
            pause_on_battery_saver: true,
            pause_on_session_lock: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MonitorLayout {
    /// Each monitor runs its own independent wallpaper and independent occlusion auto-pause.
    #[default]
    PerMonitor,
    /// A single canvas spans continuously across all monitors.
    SpanAll,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MonitorTarget {
    #[default]
    Primary,
    AllSpan,
    Index(usize),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Default / primary monitor source (kept for backward compatibility).
    pub source: WallpaperSource,
    /// Per-monitor wallpaper assignments keyed by monitor index (0 = primary).
    pub monitor_sources: BTreeMap<usize, WallpaperSource>,
    pub layout: MonitorLayout,
    pub fps_cap: u32,
    pub volume: f32,
    pub muted: bool,
    pub playback_rate: f64,
    pub pause_policy: PausePolicy,
    pub monitor: MonitorTarget,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            source: WallpaperSource::default(),
            monitor_sources: BTreeMap::new(),
            layout: MonitorLayout::PerMonitor,
            fps_cap: 60,
            volume: 0.0,
            muted: true,
            playback_rate: 1.0,
            pause_policy: PausePolicy::default(),
            monitor: MonitorTarget::Primary,
        }
    }
}

impl Config {
    pub fn source_for_monitor(&self, idx: usize) -> WallpaperSource {
        self.monitor_sources
            .get(&idx)
            .cloned()
            .unwrap_or_else(|| self.source.clone())
    }

    pub fn set_source_for_monitor(&mut self, idx: usize, source: WallpaperSource) {
        if idx == 0 {
            self.source = source.clone();
        }
        self.monitor_sources.insert(idx, source);
    }

    pub fn config_dir() -> PathBuf {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            PathBuf::from(appdata).join("Siwopaper")
        } else {
            PathBuf::from(".")
        }
    }

    pub fn config_path() -> PathBuf {
        Self::config_dir().join("config.json")
    }

    pub fn load() -> Self {
        let path = Self::config_path();
        match fs::read_to_string(&path) {
            Ok(raw) => serde_json::from_str(&raw).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        let dir = Self::config_dir();
        fs::create_dir_all(&dir)?;
        let path = dir.join("config.json");
        let raw = serde_json::to_string_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        fs::write(path, raw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_roundtrip_json() {
        let mut cfg = Config {
            source: WallpaperSource::Video {
                path: PathBuf::from(r"C:\Videos\loop.mp4"),
                fit: FitMode::Cover,
            },
            fps_cap: 30,
            volume: 0.25,
            muted: false,
            playback_rate: 1.5,
            pause_policy: PausePolicy::default(),
            layout: MonitorLayout::PerMonitor,
            ..Default::default()
        };
        cfg.set_source_for_monitor(
            1,
            WallpaperSource::ShaderPreset {
                preset: ShaderPreset::Nebula,
            },
        );
        let json = serde_json::to_string(&cfg).expect("serialize");
        let parsed: Config = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(parsed.fps_cap, 30);
        assert_eq!(parsed.source, cfg.source);
        assert_eq!(
            parsed.source_for_monitor(1),
            WallpaperSource::ShaderPreset {
                preset: ShaderPreset::Nebula
            }
        );
        assert!(!parsed.muted);
    }

    #[test]
    fn parse_presets_and_fit_modes() {
        assert_eq!(ShaderPreset::from_str_loose("aurora"), Some(ShaderPreset::Aurora));
        assert_eq!(ShaderPreset::from_str_loose("grid"), Some(ShaderPreset::PulseGrid));
        assert_eq!(FitMode::from_str_loose("fill"), Some(FitMode::Cover));
        assert_eq!(FitMode::from_str_loose("fit"), Some(FitMode::Contain));
    }
}
