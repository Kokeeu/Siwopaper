use siwopaper_core::{FitMode, ShaderPreset};
use std::path::Path;
use windows::core::{s, Interface, PCSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::{
    ID3DBlob, D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL, D3D_FEATURE_LEVEL_10_0,
    D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
    D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Buffer, ID3D11Device, ID3D11DeviceContext, ID3D11Multithread,
    ID3D11PixelShader, ID3D11RenderTargetView, ID3D11SamplerState, ID3D11ShaderResourceView,
    ID3D11Texture2D, ID3D11VertexShader, D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_RENDER_TARGET,
    D3D11_BIND_SHADER_RESOURCE, D3D11_BUFFER_DESC, D3D11_COMPARISON_NEVER,
    D3D11_CPU_ACCESS_WRITE, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
    D3D11_FILTER_MIN_MAG_MIP_LINEAR, D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_WRITE_DISCARD,
    D3D11_SAMPLER_DESC, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_TEXTURE_ADDRESS_CLAMP,
    D3D11_USAGE_DEFAULT, D3D11_USAGE_DYNAMIC, D3D11_VIEWPORT,
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_UNKNOWN,
    DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGIDevice, IDXGIDevice3, IDXGIFactory2, IDXGISwapChain1, DXGI_ERROR_DEVICE_REMOVED,
    DXGI_ERROR_DEVICE_RESET, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1,
    DXGI_SWAP_EFFECT_FLIP_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT,
};

const FULLSCREEN_VS_HLSL: &str = r#"
struct PSInput {
    float4 position : SV_POSITION;
    float2 uv       : TEXCOORD0;
};

PSInput vs_main(uint id : SV_VertexID) {
    PSInput o;
    float2 uv = float2((id << 1) & 2, id & 2);
    o.uv = uv;
    o.position = float4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    return o;
}
"#;

const VIDEO_BLIT_PS_HLSL: &str = r#"
Texture2D g_video : register(t0);
SamplerState g_sampler : register(s0);

cbuffer BlitUniforms : register(b0) {
    float2 u_scale;
    float2 u_offset;
    float  u_contain;
    float3 _pad;
};

struct PSInput {
    float4 position : SV_POSITION;
    float2 uv       : TEXCOORD0;
};

float4 ps_main(PSInput input) : SV_TARGET {
    float2 suv = input.uv * u_scale + u_offset;
    if (u_contain > 0.5 && (suv.x < 0.0 || suv.x > 1.0 || suv.y < 0.0 || suv.y > 1.0)) {
        return float4(0.0, 0.0, 0.0, 1.0);
    }
    float3 rgb = g_video.Sample(g_sampler, suv).rgb;
    return float4(rgb, 1.0);
}
"#;

const SHADER_AURORA: &str = include_str!("../../../shaders/aurora.hlsl");
const SHADER_NEBULA: &str = include_str!("../../../shaders/nebula.hlsl");
const SHADER_PULSE_GRID: &str = include_str!("../../../shaders/pulse_grid.hlsl");

#[repr(C)]
#[derive(Clone, Copy)]
struct FrameUniforms {
    resolution: [f32; 2],
    time: f32,
    aspect: f32,
    mouse: [f32; 2],
    pad: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct BlitUniforms {
    scale: [f32; 2],
    offset: [f32; 2],
    contain: f32,
    pad: [f32; 3],
}

pub struct VideoSurface {
    pub texture: ID3D11Texture2D,
    pub srv: ID3D11ShaderResourceView,
    pub width: u32,
    pub height: u32,
}

impl VideoSurface {
    pub fn new(device: &ID3D11Device, width: u32, height: u32) -> Result<Self, String> {
        let width = width.max(1);
        let height = height.max(1);
        let desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };

        unsafe {
            let mut tex: Option<ID3D11Texture2D> = None;
            device
                .CreateTexture2D(&desc, None, Some(&mut tex))
                .map_err(|e| format!("CreateTexture2D (video surface) fallo: {e}"))?;
            let texture = tex.ok_or("CreateTexture2D devolvio None")?;

            let mut srv: Option<ID3D11ShaderResourceView> = None;
            device
                .CreateShaderResourceView(&texture, None, Some(&mut srv))
                .map_err(|e| format!("CreateShaderResourceView (video) fallo: {e}"))?;
            let srv = srv.ok_or("CreateShaderResourceView devolvio None")?;

            Ok(Self {
                texture,
                srv,
                width,
                height,
            })
        }
    }
}

pub enum PresentResult {
    Ok,
    DeviceLost,
}

fn compile_hlsl(source: &str, entry: PCSTR, target: PCSTR) -> Result<ID3DBlob, String> {
    unsafe {
        let mut code: Option<ID3DBlob> = None;
        let mut errors: Option<ID3DBlob> = None;
        let res = D3DCompile(
            source.as_ptr() as *const _,
            source.len(),
            None,
            None,
            None,
            entry,
            target,
            1 << 15, // D3DCOMPILE_OPTIMIZATION_LEVEL3
            0,
            &mut code,
            Some(&mut errors),
        );

        if let Err(err) = res {
            if let Some(err_blob) = errors {
                let bytes = std::slice::from_raw_parts(
                    err_blob.GetBufferPointer() as *const u8,
                    err_blob.GetBufferSize(),
                );
                let msg = String::from_utf8_lossy(bytes);
                return Err(format!("Error compilando HLSL: {msg}"));
            }
            return Err(format!("D3DCompile fallo: {err}"));
        }

        code.ok_or_else(|| "D3DCompile devolvio bytecode vacio".to_string())
    }
}

fn create_pixel_shader(device: &ID3D11Device, source: &str) -> Result<ID3D11PixelShader, String> {
    let blob = compile_hlsl(source, s!("ps_main"), s!("ps_5_0"))?;
    unsafe {
        let bytes = std::slice::from_raw_parts(
            blob.GetBufferPointer() as *const u8,
            blob.GetBufferSize(),
        );
        let mut ps: Option<ID3D11PixelShader> = None;
        device
            .CreatePixelShader(bytes, None, Some(&mut ps))
            .map_err(|e| format!("CreatePixelShader fallo: {e}"))?;
        ps.ok_or_else(|| "CreatePixelShader devolvio None".to_string())
    }
}

fn create_dynamic_cb<T>(device: &ID3D11Device) -> Result<ID3D11Buffer, String> {
    let byte_width = ((std::mem::size_of::<T>() + 15) / 16) * 16;
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: byte_width as u32,
        Usage: D3D11_USAGE_DYNAMIC,
        BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
        CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
        MiscFlags: 0,
        StructureByteStride: 0,
    };
    unsafe {
        let mut buf: Option<ID3D11Buffer> = None;
        device
            .CreateBuffer(&desc, None, Some(&mut buf))
            .map_err(|e| format!("CreateBuffer (constant buffer) fallo: {e}"))?;
        buf.ok_or_else(|| "CreateBuffer devolvio None".to_string())
    }
}

fn create_rtv(
    device: &ID3D11Device,
    swap_chain: &IDXGISwapChain1,
) -> Result<ID3D11RenderTargetView, String> {
    unsafe {
        let back_buffer: ID3D11Texture2D = swap_chain
            .GetBuffer(0)
            .map_err(|e| format!("SwapChain::GetBuffer(0) fallo: {e}"))?;
        let mut rtv: Option<ID3D11RenderTargetView> = None;
        device
            .CreateRenderTargetView(&back_buffer, None, Some(&mut rtv))
            .map_err(|e| format!("CreateRenderTargetView fallo: {e}"))?;
        rtv.ok_or_else(|| "CreateRenderTargetView devolvio None".to_string())
    }
}

/// Shared Direct3D 11 + DirectComposition context reused across ALL monitors.
/// Keeping one GPU device avoids duplicating driver memory on multi-monitor setups.
pub struct GpuContext {
    pub device: ID3D11Device,
    context: ID3D11DeviceContext,
    dxgi_device: IDXGIDevice,
    factory: IDXGIFactory2,
    dcomp_device: IDCompositionDevice,
    fullscreen_vs: ID3D11VertexShader,
    video_blit_ps: ID3D11PixelShader,
    frame_cb: ID3D11Buffer,
    blit_cb: ID3D11Buffer,
    linear_sampler: ID3D11SamplerState,
}

impl GpuContext {
    pub fn new() -> Result<Self, String> {
        let feature_levels: [D3D_FEATURE_LEVEL; 4] = [
            D3D_FEATURE_LEVEL_11_1,
            D3D_FEATURE_LEVEL_11_0,
            D3D_FEATURE_LEVEL_10_1,
            D3D_FEATURE_LEVEL_10_0,
        ];

        unsafe {
            let mut device_opt: Option<ID3D11Device> = None;
            let mut context_opt: Option<ID3D11DeviceContext> = None;

            let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT;
            let create_res = D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                Default::default(),
                flags,
                Some(&feature_levels),
                D3D11_SDK_VERSION,
                Some(&mut device_opt),
                None,
                Some(&mut context_opt),
            );

            if create_res.is_err() {
                D3D11CreateDevice(
                    None,
                    D3D_DRIVER_TYPE_HARDWARE,
                    Default::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    Some(&feature_levels),
                    D3D11_SDK_VERSION,
                    Some(&mut device_opt),
                    None,
                    Some(&mut context_opt),
                )
                .map_err(|e| format!("D3D11CreateDevice fallo: {e}"))?;
            }

            let device = device_opt.ok_or("D3D11CreateDevice devolvio device None")?;
            let context = context_opt.ok_or("D3D11CreateDevice devolvio context None")?;

            if let Ok(mt) = device.cast::<ID3D11Multithread>() {
                let _ = mt.SetMultithreadProtected(true);
            }

            let dxgi_device: IDXGIDevice = device
                .cast()
                .map_err(|e| format!("Cast a IDXGIDevice fallo: {e}"))?;
            let adapter = dxgi_device
                .GetAdapter()
                .map_err(|e| format!("GetAdapter fallo: {e}"))?;
            let factory: IDXGIFactory2 = adapter
                .GetParent()
                .map_err(|e| format!("GetParent(IDXGIFactory2) fallo: {e}"))?;

            let dcomp_device: IDCompositionDevice = DCompositionCreateDevice(&dxgi_device)
                .map_err(|e| format!("DCompositionCreateDevice fallo: {e}"))?;

            let vs_blob = compile_hlsl(FULLSCREEN_VS_HLSL, s!("vs_main"), s!("vs_5_0"))?;
            let vs_bytes = std::slice::from_raw_parts(
                vs_blob.GetBufferPointer() as *const u8,
                vs_blob.GetBufferSize(),
            );
            let mut vs_opt: Option<ID3D11VertexShader> = None;
            device
                .CreateVertexShader(vs_bytes, None, Some(&mut vs_opt))
                .map_err(|e| format!("CreateVertexShader fallo: {e}"))?;
            let fullscreen_vs = vs_opt.ok_or("CreateVertexShader devolvio None")?;

            let video_blit_ps = create_pixel_shader(&device, VIDEO_BLIT_PS_HLSL)?;
            let frame_cb = create_dynamic_cb::<FrameUniforms>(&device)?;
            let blit_cb = create_dynamic_cb::<BlitUniforms>(&device)?;

            let sampler_desc = D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                MipLODBias: 0.0,
                MaxAnisotropy: 1,
                ComparisonFunc: D3D11_COMPARISON_NEVER,
                BorderColor: [0.0; 4],
                MinLOD: 0.0,
                MaxLOD: f32::MAX,
            };
            let mut sampler_opt: Option<ID3D11SamplerState> = None;
            device
                .CreateSamplerState(&sampler_desc, Some(&mut sampler_opt))
                .map_err(|e| format!("CreateSamplerState fallo: {e}"))?;
            let linear_sampler = sampler_opt.ok_or("CreateSamplerState devolvio None")?;

            Ok(Self {
                device,
                context,
                dxgi_device,
                factory,
                dcomp_device,
                fullscreen_vs,
                video_blit_ps,
                frame_cb,
                blit_cb,
                linear_sampler,
            })
        }
    }

    pub fn trim_gpu_memory(&self) {
        unsafe {
            self.context.ClearState();
            self.context.Flush();
            if let Ok(dxgi3) = self.device.cast::<IDXGIDevice3>() {
                dxgi3.Trim();
            }
        }
    }

    unsafe fn write_cb<T: Copy>(&self, buf: &ID3D11Buffer, data: &T) {
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        if self
            .context
            .Map(buf, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped))
            .is_ok()
        {
            std::ptr::copy_nonoverlapping(data as *const T, mapped.pData as *mut T, 1);
            self.context.Unmap(buf, 0);
        }
    }

    unsafe fn bind_fullscreen_target(&self, rtv: &ID3D11RenderTargetView, width: u32, height: u32) {
        let viewport = D3D11_VIEWPORT {
            TopLeftX: 0.0,
            TopLeftY: 0.0,
            Width: width as f32,
            Height: height as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        };
        let rtvs = [Some(rtv.clone())];
        self.context.OMSetRenderTargets(Some(&rtvs), None);
        self.context.RSSetViewports(Some(&[viewport]));
        self.context
            .IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        self.context.IASetInputLayout(None);
        self.context.VSSetShader(&self.fullscreen_vs, None);
    }
}

/// Per-monitor swap chain & DirectComposition visual tree sharing `GpuContext`.
pub struct MonitorSurface {
    swap_chain: IDXGISwapChain1,
    rtv: ID3D11RenderTargetView,
    _dcomp_target: IDCompositionTarget,
    _dcomp_visual: IDCompositionVisual,
    active_shader_ps: ID3D11PixelShader,
    pub width: u32,
    pub height: u32,
}

impl MonitorSurface {
    pub fn new(gpu: &GpuContext, hwnd: HWND, width: u32, height: u32) -> Result<Self, String> {
        let width = width.max(1);
        let height = height.max(1);

        let swap_desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: width,
            Height: height,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            Stereo: false.into(),
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
            Flags: 0,
        };

        unsafe {
            let swap_chain = gpu
                .factory
                .CreateSwapChainForComposition(&gpu.dxgi_device, &swap_desc, None)
                .map_err(|e| format!("CreateSwapChainForComposition fallo: {e}"))?;

            let dcomp_target = gpu
                .dcomp_device
                .CreateTargetForHwnd(hwnd, true)
                .map_err(|e| format!("CreateTargetForHwnd fallo: {e}"))?;
            let dcomp_visual = gpu
                .dcomp_device
                .CreateVisual()
                .map_err(|e| format!("CreateVisual fallo: {e}"))?;
            dcomp_visual
                .SetContent(&swap_chain)
                .map_err(|e| format!("Visual::SetContent fallo: {e}"))?;
            dcomp_target
                .SetRoot(&dcomp_visual)
                .map_err(|e| format!("Target::SetRoot fallo: {e}"))?;
            gpu.dcomp_device
                .Commit()
                .map_err(|e| format!("DComposition::Commit fallo: {e}"))?;

            let rtv = create_rtv(&gpu.device, &swap_chain)?;
            let active_shader_ps = create_pixel_shader(&gpu.device, SHADER_AURORA)?;

            Ok(Self {
                swap_chain,
                rtv,
                _dcomp_target: dcomp_target,
                _dcomp_visual: dcomp_visual,
                active_shader_ps,
                width,
                height,
            })
        }
    }

    pub fn load_shader_preset(&mut self, gpu: &GpuContext, preset: ShaderPreset) -> Result<(), String> {
        let src = match preset {
            ShaderPreset::Aurora => SHADER_AURORA,
            ShaderPreset::Nebula => SHADER_NEBULA,
            ShaderPreset::PulseGrid => SHADER_PULSE_GRID,
        };
        self.active_shader_ps = create_pixel_shader(&gpu.device, src)?;
        Ok(())
    }

    pub fn load_custom_shader(&mut self, gpu: &GpuContext, path: &Path) -> Result<(), String> {
        let src = std::fs::read_to_string(path)
            .map_err(|e| format!("No se pudo leer el shader '{}': {e}", path.display()))?;
        self.active_shader_ps = create_pixel_shader(&gpu.device, &src)?;
        Ok(())
    }

    pub fn resize(&mut self, gpu: &GpuContext, width: u32, height: u32) -> Result<(), String> {
        let width = width.max(1);
        let height = height.max(1);
        if width == self.width && height == self.height {
            return Ok(());
        }

        unsafe {
            gpu.context.OMSetRenderTargets(None, None);
            gpu.context.Flush();
        }

        let placeholder = VideoSurface::new(&gpu.device, 1, 1)?;
        unsafe {
            let mut tmp_rtv: Option<ID3D11RenderTargetView> = None;
            gpu.device
                .CreateRenderTargetView(&placeholder.texture, None, Some(&mut tmp_rtv))
                .map_err(|e| format!("CreateRenderTargetView (tmp) fallo: {e}"))?;
            self.rtv = tmp_rtv.ok_or("tmp_rtv None")?;

            self.swap_chain
                .ResizeBuffers(0, width, height, DXGI_FORMAT_UNKNOWN, Default::default())
                .map_err(|e| format!("SwapChain::ResizeBuffers fallo: {e}"))?;

            self.rtv = create_rtv(&gpu.device, &self.swap_chain)?;
            let _ = gpu.dcomp_device.Commit();
        }

        self.width = width;
        self.height = height;
        Ok(())
    }

    pub fn render_shader(
        &self,
        gpu: &GpuContext,
        elapsed_secs: f32,
        mouse_norm: [f32; 2],
    ) -> PresentResult {
        let uniforms = FrameUniforms {
            resolution: [self.width as f32, self.height as f32],
            time: elapsed_secs,
            aspect: self.width as f32 / (self.height.max(1) as f32),
            mouse: mouse_norm,
            pad: [0.0; 2],
        };

        unsafe {
            gpu.write_cb(&gpu.frame_cb, &uniforms);
            gpu.bind_fullscreen_target(&self.rtv, self.width, self.height);

            let cbs = [Some(gpu.frame_cb.clone())];
            gpu.context.PSSetShader(&self.active_shader_ps, None);
            gpu.context.PSSetConstantBuffers(0, Some(&cbs));
            gpu.context.Draw(3, 0);

            self.present()
        }
    }

    pub fn render_video_surface(
        &self,
        gpu: &GpuContext,
        surface: &VideoSurface,
        fit: FitMode,
    ) -> PresentResult {
        let screen_aspect = self.width as f32 / self.height.max(1) as f32;
        let video_aspect = surface.width as f32 / surface.height.max(1) as f32;

        let (scale, contain) = match fit {
            FitMode::Stretch => ([1.0, 1.0], 0.0),
            FitMode::Cover => {
                if screen_aspect > video_aspect {
                    ([1.0, video_aspect / screen_aspect], 0.0)
                } else {
                    ([screen_aspect / video_aspect, 1.0], 0.0)
                }
            }
            FitMode::Contain => {
                if screen_aspect > video_aspect {
                    ([screen_aspect / video_aspect, 1.0], 1.0)
                } else {
                    ([1.0, video_aspect / screen_aspect], 1.0)
                }
            }
        };

        let uniforms = BlitUniforms {
            scale,
            offset: [(1.0 - scale[0]) * 0.5, (1.0 - scale[1]) * 0.5],
            contain,
            pad: [0.0; 3],
        };

        unsafe {
            gpu.write_cb(&gpu.blit_cb, &uniforms);
            gpu.bind_fullscreen_target(&self.rtv, self.width, self.height);

            let srvs = [Some(surface.srv.clone())];
            let samplers = [Some(gpu.linear_sampler.clone())];
            let cbs = [Some(gpu.blit_cb.clone())];

            gpu.context.PSSetShader(&gpu.video_blit_ps, None);
            gpu.context.PSSetConstantBuffers(0, Some(&cbs));
            gpu.context.PSSetShaderResources(0, Some(&srvs));
            gpu.context.PSSetSamplers(0, Some(&samplers));
            gpu.context.Draw(3, 0);

            let empty_srv: [Option<ID3D11ShaderResourceView>; 1] = [None];
            gpu.context.PSSetShaderResources(0, Some(&empty_srv));

            self.present()
        }
    }

    unsafe fn present(&self) -> PresentResult {
        let hr = self.swap_chain.Present(1, Default::default());
        if hr == DXGI_ERROR_DEVICE_REMOVED || hr == DXGI_ERROR_DEVICE_RESET {
            PresentResult::DeviceLost
        } else {
            PresentResult::Ok
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compile_all_builtin_hlsl_shaders() {
        compile_hlsl(FULLSCREEN_VS_HLSL, s!("vs_main"), s!("vs_5_0"))
            .expect("fullscreen vertex shader must compile");
        compile_hlsl(VIDEO_BLIT_PS_HLSL, s!("ps_main"), s!("ps_5_0"))
            .expect("video blit pixel shader must compile");
        compile_hlsl(SHADER_AURORA, s!("ps_main"), s!("ps_5_0"))
            .expect("aurora shader must compile");
        compile_hlsl(SHADER_NEBULA, s!("ps_main"), s!("ps_5_0"))
            .expect("nebula shader must compile");
        compile_hlsl(SHADER_PULSE_GRID, s!("ps_main"), s!("ps_5_0"))
            .expect("pulse_grid shader must compile");
    }
}
