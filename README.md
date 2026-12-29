```text
╔═╗╦╦ ╦╔═╗╔═╗╔═╗╔═╗╔═╗╦═╗
╚═╗║║║║║ ║╠═╝╠═╣╠═╝║╣ ╠╦╝
╚═╝╩╚╩╝╚═╝╩  ╩ ╩╩  ╚═╝╩╚═
Motor de fondos animados ultra-optimizado para Windows · Rust + D3D11 + DirectComposition + Tauri v2
```

[![CI](https://github.com/Kokeeu/Siwopaper/actions/workflows/ci.yml/badge.svg)](https://github.com/Kokeeu/Siwopaper/actions/workflows/ci.yml)
[![Release](https://github.com/Kokeeu/Siwopaper/actions/workflows/release.yml/badge.svg)](https://github.com/Kokeeu/Siwopaper/actions/workflows/release.yml)

---

## Arquitectura (2 procesos · 0% bloat en reposo)

```text
╭──────────────────────────────╮       Named Pipe IPC        ╭──────────────────────────────────────╮
│   siwopaper-ui.exe (Tauri)   │ ◄── \\.\pipe\siwopaper ───► │     siwopaper.exe (~560 KB daemon)   │
│  · Estética ASCII / Studio   │                             │  · 1 GpuContext D3D11 compartido     │
│  · Galería + Drag & Drop     │   (al cerrar la UI se       │  · DirectComposition por monitor     │
│  · Selector por monitor      │    libera 100% WebView2)    │  · Media Foundation DXVA Zero-Copy   │
│  · Inicio con Windows        │                             │  · Auto-pausa independiente (0% GPU) │
╰──────────────────────────────╯                             ╰──────────────────────────────────────╯
```

### Características clave
* **Windows 10 y Windows 11 (24H2+ Raised Desktop & Legacy `WorkerW`)** con recuperación automática si `explorer.exe` se reinicia.
* **Soporte multimonitor completo**: fondos **independientes por cada monitor** (con auto-pausa independiente por pantalla) o modo **Span** continuo compartiendo un solo `ID3D11Device`.
* **Decodificación de video 100% en GPU (*zero-copy*)** vía Media Foundation (`IMFMediaEngine` + `IMFDXGIDeviceManager`) directo a textura `ID3D11Texture2D`; solo renderiza cuando llega un frame real (`OnVideoStreamTick == S_OK`).
* **Shaders HLSL nativos** compilados con `D3DCompile` (`aurora`, `nebula`, `pulse_grid` + archivos `.hlsl` personalizados).
* **Auto-pausa inteligente**: detecta juegos/apps fullscreen, ventanas maximizadas por monitor, bloqueo de sesión (`Win + L`) y ahorro de batería, durmiendo en kernel (`MsgWaitForMultipleObjectsEx`) y ejecutando `IDXGIDevice3::Trim()`.
* **Inicio automático con Windows** (`HKCU\Software\Microsoft\Windows\CurrentVersion\Run`) activable desde la UI, la bandeja del sistema o `siwopaper-ctl`.
* **Estética ASCII Studio** en la app Tauri v2 (`siwopaper-ui.exe`), sin `node_modules`.

---

## Compilación desde código fuente

Requisitos: Rust (`x86_64-pc-windows-msvc`) y Visual Studio C++ Build Tools + Windows 10/11 SDK.

```powershell
cargo build --release --workspace
```

Binarios generados en `target\release\`:
* `siwopaper-ui.exe` — Aplicación gráfica Tauri v2 (arranca automáticamente el daemon al aplicar fondos).
* `siwopaper.exe` — Motor ligero de escritorio + ícono en bandeja.
* `siwopaper-ctl.exe` — CLI de control instantáneo por Named Pipe.

## Uso rápido

```powershell
# Abrir la aplicación gráfica (diseño ASCII Studio)
.\target\release\siwopaper-ui.exe

# Control desde terminal
.\target\release\siwopaper-ctl.exe status
.\target\release\siwopaper-ctl.exe set-video "C:\ruta\fondo.mp4" cover 0
.\target\release\siwopaper-ctl.exe set-shader nebula 1
.\target\release\siwopaper-ctl.exe layout per-monitor
.\target\release\siwopaper-ctl.exe autostart on
.\target\release\siwopaper-ctl.exe fps 30
.\target\release\siwopaper-ctl.exe stop
```

## Releases automáticos con GitHub Actions

Al crear y subir un tag de versión (por ejemplo `v0.1.0`), `.github/workflows/release.yml` compila los 3 binarios en `windows-latest`, empaqueta `Siwopaper-v0.1.0-windows-x64.zip` con `SHA256SUMS.txt` y publica el Release automáticamente en GitHub:

```powershell
git tag v0.1.0
git push origin v0.1.0
```
