use std::path::{Path, PathBuf};
use windows::core::{w, PCWSTR};
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ, REG_VALUE_TYPE,
};

const RUN_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const VALUE_NAME: PCWSTR = w!("Siwopaper");

pub fn is_autostart_enabled() -> bool {
    unsafe {
        let mut hkey = Default::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, Some(0), KEY_QUERY_VALUE, &mut hkey)
            .is_err()
        {
            return false;
        }
        let mut val_type = REG_VALUE_TYPE(0);
        let mut size = 0u32;
        let exists = RegQueryValueExW(
            hkey,
            VALUE_NAME,
            None,
            Some(&mut val_type),
            None,
            Some(&mut size),
        )
        .is_ok()
            && size > 2;
        let _ = RegCloseKey(hkey);
        exists
    }
}

pub fn set_autostart_enabled(enabled: bool, engine_exe: &Path) -> Result<(), String> {
    unsafe {
        let mut hkey = Default::default();
        RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, Some(0), KEY_SET_VALUE, &mut hkey)
            .ok()
            .map_err(|e| format!("No se pudo abrir la clave Run del registro: {e}"))?;

        let result = if enabled {
            let resolved = resolve_engine_path(engine_exe);
            let cmd = format!("\"{}\"", resolved.display());
            let wide: Vec<u16> = cmd.encode_utf16().chain(std::iter::once(0)).collect();
            let bytes = std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2);
            RegSetValueExW(hkey, VALUE_NAME, Some(0), REG_SZ, Some(bytes))
                .ok()
                .map_err(|e| format!("No se pudo registrar el inicio automático: {e}"))
        } else {
            // Treat missing value as already disabled
            let _ = RegDeleteValueW(hkey, VALUE_NAME);
            Ok(())
        };

        let _ = RegCloseKey(hkey);
        result
    }
}

fn resolve_engine_path(path: &Path) -> PathBuf {
    let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let s = canonical.to_string_lossy();
    if let Some(stripped) = s.strip_prefix(r"\\?\") {
        PathBuf::from(stripped)
    } else {
        canonical
    }
}

pub fn find_sibling_binary(name: &str) -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join(name);
            if sibling.exists() {
                return sibling;
            }
        }
    }
    PathBuf::from(name)
}
