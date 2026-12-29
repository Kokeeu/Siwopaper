use crate::renderer::VideoSurface;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use windows::core::{implement, Interface, BSTR};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, S_OK, WPARAM};
use windows::Win32::Graphics::Direct3D11::ID3D11Device;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Media::MediaFoundation::{
    CLSID_MFMediaEngineClassFactory, IMFAttributes, IMFDXGIDeviceManager, IMFMediaEngine,
    IMFMediaEngineClassFactory, IMFMediaEngineNotify, IMFMediaEngineNotify_Impl,
    MFCreateAttributes, MFCreateDXGIDeviceManager, MFShutdown, MFStartup,
    MF_MEDIA_ENGINE_CALLBACK, MF_MEDIA_ENGINE_DXGI_MANAGER, MF_MEDIA_ENGINE_EVENT_CANPLAY,
    MF_MEDIA_ENGINE_EVENT_ERROR, MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA,
    MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, MF_VERSION,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

const MFSTARTUP_NOSOCKET: u32 = 1;

struct NotifyState {
    ready: AtomicBool,
    has_error: AtomicBool,
    error_code: AtomicU32,
    hwnd: isize,
    wake_msg: u32,
}

#[implement(IMFMediaEngineNotify)]
struct MediaEngineNotify {
    state: Arc<NotifyState>,
}

impl IMFMediaEngineNotify_Impl for MediaEngineNotify_Impl {
    fn EventNotify(&self, event: u32, param1: usize, _param2: u32) -> windows_core::Result<()> {
        if event == MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA.0 as u32
            || event == MF_MEDIA_ENGINE_EVENT_CANPLAY.0 as u32
        {
            self.state.ready.store(true, Ordering::Release);
            self.state.has_error.store(false, Ordering::Release);
        } else if event == MF_MEDIA_ENGINE_EVENT_ERROR.0 as u32 {
            self.state.error_code.store(param1 as u32, Ordering::Release);
            self.state.has_error.store(true, Ordering::Release);
        }

        if self.state.hwnd != 0 {
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(self.state.hwnd as *mut _)),
                    self.state.wake_msg,
                    WPARAM(event as usize),
                    LPARAM(param1 as isize),
                );
            }
        }
        Ok(())
    }
}

pub struct HardwareVideoPlayer {
    media_engine: IMFMediaEngine,
    _dxgi_manager: IMFDXGIDeviceManager,
    notify_state: Arc<NotifyState>,
    surface: Option<VideoSurface>,
    mf_started: bool,
    loaded: bool,
    paused: bool,
    has_drawn_frame: bool,
}

fn clean_windows_path(path: &Path) -> String {
    let raw = path.to_string_lossy();
    if let Some(stripped) = raw.strip_prefix(r"\\?\") {
        stripped.to_string()
    } else {
        raw.into_owned()
    }
}

impl HardwareVideoPlayer {
    pub fn new(
        d3d_device: &ID3D11Device,
        hwnd: HWND,
        wake_msg: u32,
        muted: bool,
        volume: f32,
        playback_rate: f64,
    ) -> Result<Self, String> {
        unsafe {
            MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET)
                .map_err(|e| format!("MFStartup fallo: {e}"))?;

            let mut reset_token: u32 = 0;
            let mut dxgi_manager_opt: Option<IMFDXGIDeviceManager> = None;
            MFCreateDXGIDeviceManager(&mut reset_token, &mut dxgi_manager_opt)
                .map_err(|e| format!("MFCreateDXGIDeviceManager fallo: {e}"))?;
            let dxgi_manager = dxgi_manager_opt.ok_or("IMFDXGIDeviceManager None")?;

            dxgi_manager
                .ResetDevice(d3d_device, reset_token)
                .map_err(|e| format!("IMFDXGIDeviceManager::ResetDevice fallo: {e}"))?;

            let notify_state = Arc::new(NotifyState {
                ready: AtomicBool::new(false),
                has_error: AtomicBool::new(false),
                error_code: AtomicU32::new(0),
                hwnd: hwnd.0 as isize,
                wake_msg,
            });
            let callback: IMFMediaEngineNotify = MediaEngineNotify {
                state: notify_state.clone(),
            }
            .into();

            let mut attrs_opt: Option<IMFAttributes> = None;
            MFCreateAttributes(&mut attrs_opt, 4)
                .map_err(|e| format!("MFCreateAttributes fallo: {e}"))?;
            let attrs = attrs_opt.ok_or("IMFAttributes None")?;

            attrs
                .SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &callback)
                .map_err(|e| format!("SetUnknown(CALLBACK) fallo: {e}"))?;
            attrs
                .SetUnknown(&MF_MEDIA_ENGINE_DXGI_MANAGER, &dxgi_manager)
                .map_err(|e| format!("SetUnknown(DXGI_MANAGER) fallo: {e}"))?;
            attrs
                .SetUINT32(
                    &MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT,
                    DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32,
                )
                .map_err(|e| format!("SetUINT32(VIDEO_OUTPUT_FORMAT) fallo: {e}"))?;

            let factory: IMFMediaEngineClassFactory =
                CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER)
                    .map_err(|e| format!("CoCreateInstance(MFMediaEngineClassFactory) fallo: {e}"))?;

            // Create frame-server Media Engine (flags = 0 -> hardware DXVA decode + exact PTS pacing)
            let media_engine = factory
                .CreateInstance(0, &attrs)
                .map_err(|e| format!("IMFMediaEngineClassFactory::CreateInstance fallo: {e}"))?;

            let _ = media_engine.SetLoop(true);
            let _ = media_engine.SetAutoPlay(true);
            let _ = media_engine.SetMuted(muted);
            let _ = media_engine.SetVolume(volume.clamp(0.0, 1.0) as f64);
            let _ = media_engine.SetDefaultPlaybackRate(playback_rate.clamp(0.25, 4.0));
            let _ = media_engine.SetPlaybackRate(playback_rate.clamp(0.25, 4.0));

            Ok(Self {
                media_engine,
                _dxgi_manager: dxgi_manager,
                notify_state,
                surface: None,
                mf_started: true,
                loaded: false,
                paused: false,
                has_drawn_frame: false,
            })
        }
    }

    pub fn open(&mut self, path: &Path) -> Result<(), String> {
        if !path.exists() {
            return Err(format!("El archivo de video no existe: {}", path.display()));
        }

        self.notify_state.ready.store(false, Ordering::Release);
        self.notify_state.has_error.store(false, Ordering::Release);
        self.has_drawn_frame = false;

        let cleaned = clean_windows_path(path);
        let bstr = BSTR::from(cleaned.as_str());

        unsafe {
            self.media_engine
                .SetSource(&bstr)
                .map_err(|e| format!("IMFMediaEngine::SetSource fallo: {e}"))?;
            self.media_engine
                .Load()
                .map_err(|e| format!("IMFMediaEngine::Load fallo: {e}"))?;
            if !self.paused {
                let _ = self.media_engine.Play();
            }
        }
        self.loaded = true;
        Ok(())
    }

    pub fn set_paused(&mut self, paused: bool) {
        if self.paused == paused {
            return;
        }
        self.paused = paused;
        if !self.loaded {
            return;
        }
        unsafe {
            if paused {
                let _ = self.media_engine.Pause();
            } else {
                let _ = self.media_engine.Play();
            }
        }
    }

    pub fn set_muted(&self, muted: bool) {
        unsafe {
            let _ = self.media_engine.SetMuted(muted);
        }
    }

    pub fn set_volume(&self, volume: f32) {
        unsafe {
            let _ = self.media_engine.SetVolume(volume.clamp(0.0, 1.0) as f64);
        }
    }

    pub fn set_playback_rate(&self, rate: f64) {
        let clamped = rate.clamp(0.25, 4.0);
        unsafe {
            let _ = self.media_engine.SetDefaultPlaybackRate(clamped);
            let _ = self.media_engine.SetPlaybackRate(clamped);
        }
    }

    pub fn take_error(&self) -> Option<u32> {
        if self.notify_state.has_error.swap(false, Ordering::AcqRel) {
            Some(self.notify_state.error_code.load(Ordering::Acquire))
        } else {
            None
        }
    }

    pub fn surface(&self) -> Option<&VideoSurface> {
        if self.has_drawn_frame {
            self.surface.as_ref()
        } else {
            None
        }
    }

    /// Checks for a newly decoded hardware video frame and transfers it GPU-to-GPU (zero CPU copy).
    /// Returns `Ok(true)` ONLY when a new frame actually arrived.
    pub fn poll_and_transfer(&mut self, d3d_device: &ID3D11Device) -> Result<bool, String> {
        if !self.loaded || self.paused {
            return Ok(false);
        }

        unsafe {
            // Inspect exact HRESULT so S_FALSE (no new frame yet) does not trigger redundant blits!
            let mut pts: i64 = 0;
            let hr = (Interface::vtable(&self.media_engine).OnVideoStreamTick)(
                Interface::as_raw(&self.media_engine),
                &mut pts,
            );
            if hr != S_OK {
                return Ok(false);
            }

            let mut vw: u32 = 0;
            let mut vh: u32 = 0;
            if self
                .media_engine
                .GetNativeVideoSize(Some(&mut vw), Some(&mut vh))
                .is_err()
                || vw == 0
                || vh == 0
            {
                return Ok(false);
            }

            let needs_alloc = match &self.surface {
                Some(s) => s.width != vw || s.height != vh,
                None => true,
            };
            if needs_alloc {
                self.surface = Some(VideoSurface::new(d3d_device, vw, vh)?);
            }

            let surface = self.surface.as_ref().unwrap();
            let dst_rect = RECT {
                left: 0,
                top: 0,
                right: vw as i32,
                bottom: vh as i32,
            };

            self.media_engine
                .TransferVideoFrame(&surface.texture, None, &dst_rect, None)
                .map_err(|e| format!("TransferVideoFrame fallo: {e}"))?;

            self.has_drawn_frame = true;
            Ok(true)
        }
    }
}

impl Drop for HardwareVideoPlayer {
    fn drop(&mut self) {
        unsafe {
            let _ = self.media_engine.Shutdown();
            if self.mf_started {
                let _ = MFShutdown();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Direct3D::{
        D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_0,
        D3D_FEATURE_LEVEL_11_1,
    };
    use windows::Win32::Graphics::Direct3D11::{
        D3D11CreateDevice, ID3D11Multithread, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
        D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_SDK_VERSION,
    };
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};

    #[test]
    fn media_foundation_dxgi_engine_initializes_cleanly() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];
            let mut device_opt = None;
            let hw = D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                Default::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                Some(&levels),
                D3D11_SDK_VERSION,
                Some(&mut device_opt),
                None,
                None,
            );
            if hw.is_err() {
                // Headless CI runners (e.g. GitHub Actions) use WARP software adapter
                D3D11CreateDevice(
                    None,
                    D3D_DRIVER_TYPE_WARP,
                    Default::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    Some(&levels),
                    D3D11_SDK_VERSION,
                    Some(&mut device_opt),
                    None,
                    None,
                )
                .expect("D3D11 WARP fallback device creation");
            }
            let device = device_opt.unwrap();
            if let Ok(mt) = device.cast::<ID3D11Multithread>() {
                let _ = mt.SetMultithreadProtected(true);
            }

            let mut player =
                HardwareVideoPlayer::new(&device, HWND::default(), 0, true, 0.0, 1.0)
                    .expect("HardwareVideoPlayer::new should initialize DXGI Media Engine");
            player.set_muted(false);
            player.set_volume(0.5);
            player.set_playback_rate(1.25);
            player.set_paused(true);
            assert!(player.surface().is_none());
            drop(player);
            CoUninitialize();
        }
    }
}
