use siwopaper_core::{
    find_sibling_binary, is_autostart_enabled, send_command, set_autostart_enabled, Command,
    FitMode, MonitorLayout, Response, ShaderPreset, WallpaperSource,
};
use std::path::PathBuf;
use std::process::ExitCode;

fn print_usage() {
    eprintln!(
        "╭─ SIWOPAPER-CTL · CLI DE CONTROL ───────────────────────────────╮\n\
         │ siwopaper-ctl status                                           │\n\
         │ siwopaper-ctl set-video <RUTA> [cover|contain|stretch] [M_IDX] │\n\
         │ siwopaper-ctl set-shader <aurora|nebula|pulse_grid|HLSL> [IDX] │\n\
         │ siwopaper-ctl layout <per-monitor|span>                        │\n\
         │ siwopaper-ctl autostart <on|off|status>                        │\n\
         │ siwopaper-ctl fps <15..240>                                    │\n\
         │ siwopaper-ctl volume <0.0..1.0> | mute | unmute                │\n\
         │ siwopaper-ctl speed <0.25..4.0>                                │\n\
         │ siwopaper-ctl pause | resume | toggle | reload | stop          │\n\
         ╰────────────────────────────────────────────────────────────────╯"
    );
}

fn format_source(src: &WallpaperSource) -> String {
    match src {
        WallpaperSource::ShaderPreset { preset } => format!("Shader [{}]", preset.display_name()),
        WallpaperSource::CustomShader { path } => format!(
            "HLSL [{}]",
            path.file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("custom.hlsl")
        ),
        WallpaperSource::Video { path, fit } => format!(
            "Video [{} · {:?}]",
            path.file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("video"),
            fit
        ),
    }
}

fn ascii_bar(value: f32, max: f32, width: usize) -> String {
    let ratio = if max > 0.0 {
        (value / max).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let filled = (ratio * width as f32).round() as usize;
    let empty = width.saturating_sub(filled);
    format!("{}{}", "▓".repeat(filled), "░".repeat(empty))
}

fn parse_args() -> Result<Option<Command>, String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        return Err(String::new());
    }

    match args[0].to_ascii_lowercase().as_str() {
        "status" => Ok(Some(Command::Status)),
        "pause" => Ok(Some(Command::Pause)),
        "resume" => Ok(Some(Command::Resume)),
        "toggle" => Ok(Some(Command::TogglePause)),
        "reload" => Ok(Some(Command::Reload)),
        "stop" | "quit" | "exit" => Ok(Some(Command::Shutdown)),
        "mute" => Ok(Some(Command::SetMuted { muted: true })),
        "unmute" => Ok(Some(Command::SetMuted { muted: false })),
        "autostart" => {
            let mode = args.get(1).map(|s| s.to_ascii_lowercase());
            match mode.as_deref() {
                Some("on" | "true" | "1" | "enable") => {
                    let engine = find_sibling_binary("siwopaper.exe");
                    set_autostart_enabled(true, &engine)?;
                    println!("✓ Inicio automático con Windows: ACTIVADO ({})", engine.display());
                    Ok(None)
                }
                Some("off" | "false" | "0" | "disable") => {
                    let engine = find_sibling_binary("siwopaper.exe");
                    set_autostart_enabled(false, &engine)?;
                    println!("✓ Inicio automático con Windows: DESACTIVADO");
                    Ok(None)
                }
                Some("status") | None => {
                    println!(
                        "Inicio automático con Windows: {}",
                        if is_autostart_enabled() {
                            "ACTIVADO"
                        } else {
                            "DESACTIVADO"
                        }
                    );
                    Ok(None)
                }
                Some(other) => Err(format!("Valor inválido para autostart: '{other}'. Usa on|off|status")),
            }
        }
        "layout" => {
            let val = args
                .get(1)
                .ok_or_else(|| "Falta el modo: per-monitor | span".to_string())?
                .to_ascii_lowercase();
            let layout = match val.as_str() {
                "per-monitor" | "per_monitor" | "independent" => MonitorLayout::PerMonitor,
                "span" | "span-all" | "span_all" | "all" => MonitorLayout::SpanAll,
                other => return Err(format!("Layout inválido '{other}'. Usa: per-monitor | span")),
            };
            Ok(Some(Command::SetLayout { layout }))
        }
        "set-video" => {
            let raw_path = args
                .get(1)
                .ok_or_else(|| "Falta la ruta del video.".to_string())?;
            let path = std::fs::canonicalize(raw_path).unwrap_or_else(|_| PathBuf::from(raw_path));
            let mut fit = None;
            let mut monitor = None;
            for arg in args.iter().skip(2) {
                if let Some(f) = FitMode::from_str_loose(arg) {
                    fit = Some(f);
                } else if let Ok(idx) = arg.parse::<usize>() {
                    monitor = Some(idx);
                } else {
                    return Err(format!("Argumento inválido '{arg}'. Usa fit (cover|contain|stretch) o índice de monitor."));
                }
            }
            Ok(Some(Command::SetVideo { path, fit, monitor }))
        }
        "set-shader" => {
            let target = args
                .get(1)
                .ok_or_else(|| "Falta preset o ruta .hlsl.".to_string())?;
            let monitor = args.get(2).and_then(|s| s.parse::<usize>().ok());
            if let Some(preset) = ShaderPreset::from_str_loose(target) {
                Ok(Some(Command::SetShaderPreset { preset, monitor }))
            } else {
                let path = std::fs::canonicalize(target).unwrap_or_else(|_| PathBuf::from(target));
                Ok(Some(Command::SetCustomShader { path, monitor }))
            }
        }
        "fps" => {
            let fps: u32 = args
                .get(1)
                .ok_or_else(|| "Falta el límite de FPS.".to_string())?
                .parse()
                .map_err(|_| "FPS debe ser un entero positivo.".to_string())?;
            Ok(Some(Command::SetFps {
                fps: fps.clamp(1, 240),
            }))
        }
        "volume" => {
            let volume: f32 = args
                .get(1)
                .ok_or_else(|| "Falta el nivel de volumen (0.0..1.0).".to_string())?
                .parse()
                .map_err(|_| "Volumen debe ser un número entre 0.0 y 1.0.".to_string())?;
            Ok(Some(Command::SetVolume {
                volume: volume.clamp(0.0, 1.0),
            }))
        }
        "speed" => {
            let rate: f64 = args
                .get(1)
                .ok_or_else(|| "Falta la velocidad (0.25..4.0).".to_string())?
                .parse()
                .map_err(|_| "Velocidad debe ser un número (ej. 1.0).".to_string())?;
            Ok(Some(Command::SetSpeed {
                rate: rate.clamp(0.25, 4.0),
            }))
        }
        "-h" | "--help" | "help" => Err(String::new()),
        other => Err(format!("Subcomando desconocido: '{other}'")),
    }
}

fn main() -> ExitCode {
    let cmd = match parse_args() {
        Ok(Some(c)) => c,
        Ok(None) => return ExitCode::SUCCESS,
        Err(msg) => {
            if !msg.is_empty() {
                eprintln!("Error: {msg}\n");
            }
            print_usage();
            return if msg.is_empty() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            };
        }
    };

    match send_command(&cmd) {
        Ok(Response::Ok { message }) => {
            println!("✓ {message}");
            ExitCode::SUCCESS
        }
        Ok(Response::Status(s)) => {
            let state = if s.paused {
                match s.pause_reason.as_deref() {
                    Some(reason) => format!("◐ PAUSADO ({reason})"),
                    None => "◐ PAUSADO".to_string(),
                }
            } else {
                "● ACTIVO".to_string()
            };
            let fps_bar = ascii_bar(s.actual_fps, s.fps_cap as f32, 12);
            println!("╭─ SIWOPAPER · ENGINE TELEMETRY ─────────────────────────────────╮");
            println!("│ Estado       : {state}");
            println!("│ Desktop      : {}", s.desktop_mode);
            println!("│ Multimonitor : {:?} ({} activos)", s.layout, s.monitors.len());
            println!("│ FPS          : [{fps_bar}] {:.1} / {}", s.actual_fps, s.fps_cap);
            println!(
                "│ Audio        : {} ({:.0}%)",
                if s.muted { "Silenciado" } else { "Activo" },
                s.volume * 100.0
            );
            println!(
                "│ Inicio Win   : {}",
                if s.autostart_enabled { "ACTIVADO" } else { "DESACTIVADO" }
            );
            println!("├─ MONITORES ────────────────────────────────────────────────────┤");
            for m in &s.monitors {
                let icon = if m.paused { "◐" } else { "●" };
                let pause_tag = m
                    .pause_reason
                    .as_deref()
                    .map(|r| format!(" [{r}]"))
                    .unwrap_or_default();
                println!(
                    "│ [M{}] {icon} {} ({}x{}) → {} ({:.0} FPS){}",
                    m.index,
                    m.label,
                    m.resolution.0,
                    m.resolution.1,
                    format_source(&m.source),
                    m.actual_fps,
                    pause_tag
                );
            }
            println!("╰────────────────────────────────────────────────────────────────╯");
            ExitCode::SUCCESS
        }
        Ok(Response::Error { message }) => {
            eprintln!("✕ Error del daemon: {message}");
            ExitCode::FAILURE
        }
        Err(e) => {
            eprintln!("✕ {e}");
            ExitCode::FAILURE
        }
    }
}
