use crate::config::{Config, FitMode, WallpaperSource};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WallpaperItem {
    pub id: String,
    pub name: String,
    pub source: WallpaperSource,
    pub added_at: u64,
    #[serde(default)]
    pub file_size_bytes: Option<u64>,
    #[serde(default)]
    pub favorite: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Library {
    pub items: Vec<WallpaperItem>,
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn clean_path(path: &Path) -> PathBuf {
    let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let raw = canonical.to_string_lossy();
    if let Some(stripped) = raw.strip_prefix(r"\\?\") {
        PathBuf::from(stripped)
    } else {
        canonical
    }
}

fn nice_title_from_path(path: &Path) -> String {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Fondo sin titulo");
    let cleaned = stem.replace(['_', '-'], " ");
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "Fondo sin titulo".to_string()
    } else {
        trimmed.to_string()
    }
}

fn make_item_id(path: &Path) -> String {
    // Stable FNV-1a 64-bit hash of lowercased normalized path
    let normalized = path.to_string_lossy().to_ascii_lowercase();
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in normalized.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("wp-{hash:016x}")
}

pub fn is_supported_video_ext(ext: &str) -> bool {
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "mp4" | "webm" | "mkv" | "mov" | "wmv" | "m4v" | "avi"
    )
}

pub fn is_supported_shader_ext(ext: &str) -> bool {
    ext.eq_ignore_ascii_case("hlsl")
}

impl Library {
    pub fn library_path() -> PathBuf {
        Config::config_dir().join("library.json")
    }

    pub fn load() -> Self {
        let path = Self::library_path();
        match fs::read_to_string(&path) {
            Ok(raw) => serde_json::from_str(&raw).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        let dir = Config::config_dir();
        fs::create_dir_all(&dir)?;
        let raw = serde_json::to_string_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        fs::write(Self::library_path(), raw)
    }

    pub fn add_path(&mut self, raw_path: &Path) -> Result<WallpaperItem, String> {
        if !raw_path.exists() {
            return Err(format!("El archivo no existe: {}", raw_path.display()));
        }

        let path = clean_path(raw_path);
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default();

        let source = if is_supported_video_ext(ext) {
            WallpaperSource::Video {
                path: path.clone(),
                fit: FitMode::Cover,
            }
        } else if is_supported_shader_ext(ext) {
            WallpaperSource::CustomShader { path: path.clone() }
        } else {
            return Err(format!(
                "Formato no soportado (.{ext}). Usa videos (MP4, WEBM, MKV, MOV, WMV) o shaders (.hlsl)."
            ));
        };

        let id = make_item_id(&path);
        if let Some(existing) = self.items.iter().find(|i| i.id == id) {
            return Ok(existing.clone());
        }

        let file_size_bytes = fs::metadata(&path).ok().map(|m| m.len());
        let item = WallpaperItem {
            id,
            name: nice_title_from_path(&path),
            source,
            added_at: now_unix_secs(),
            file_size_bytes,
            favorite: false,
        };
        self.items.insert(0, item.clone());
        Ok(item)
    }

    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.items.len();
        self.items.retain(|item| item.id != id);
        self.items.len() != before
    }

    pub fn toggle_favorite(&mut self, id: &str) -> Option<bool> {
        let item = self.items.iter_mut().find(|i| i.id == id)?;
        item.favorite = !item.favorite;
        Some(item.favorite)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supported_extensions() {
        assert!(is_supported_video_ext("mp4"));
        assert!(is_supported_video_ext("MKV"));
        assert!(is_supported_shader_ext("hlsl"));
        assert!(!is_supported_video_ext("txt"));
    }

    #[test]
    fn stable_item_id_case_insensitive() {
        let a = make_item_id(Path::new(r"C:\Videos\Loop.MP4"));
        let b = make_item_id(Path::new(r"c:\videos\loop.mp4"));
        assert_eq!(a, b);
    }
}
