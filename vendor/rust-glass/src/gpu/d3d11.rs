//! Frames through Direct3D 11, which the driver keeps far less memory for than for Direct3D 12.
//!
//! The registers of the shaders are given out in `build.rs`: every buffer and texture has one of its own, so a frame
//! binds most of them once. There is one immediate context. Whoever uses it for more than one call holds it with
//! [`Gpu::hold`], because the video decoder and, in tests, other windows use the same device from their threads.

use std::cell::Cell;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Foundation::{CloseHandle, DXGI_STATUS_OCCLUDED, HANDLE, HMODULE, HWND, RECT, WAIT_OBJECT_0};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_UNKNOWN, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
    D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP, D3D_SRV_DIMENSION_BUFFEREX, D3D_SRV_DIMENSION_TEXTURE2D,
};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice2, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::System::Threading::WaitForSingleObject;
use windows::core::{Interface, Result as Win};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

use super::{Acquired, Backend, Filter, Format, Globals, INFO_STRIDE, MAX_PROBES, Onto, Role, Slot, StatInfo};
use crate::context::VideoSurface;
use crate::paint::{GShapeInst, GlassInst, MaskInst, ShapeInst};

/// Device and context, shared by all windows.
#[derive(Clone)]
pub struct Gpu {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    lock: ID3D11Multithread,
    factory: IDXGIFactory2,
    lost: Arc<AtomicBool>,
    /// Somebody waited for the card and nothing was drawn since.
    done: Arc<AtomicBool>,
    name: Arc<str>,
    details: Arc<str>,
}

/// The context for one thread, until this is dropped.
struct Held<'a>(&'a ID3D11Multithread);

impl Drop for Held<'_> {
    fn drop(&mut self) {
        unsafe { self.0.Leave() }
    }
}

/// What a call that makes something put into its last argument.
fn made<T>(call: impl FnOnce(Option<*mut Option<T>>) -> Win<()>) -> Win<T> {
    let mut out = None;
    call(Some(&mut out))?;
    out.ok_or_else(|| windows::Win32::Foundation::E_FAIL.into())
}

impl Gpu {
    /// Opens the device of the main display, or one that draws with the processor.
    pub fn open(software: bool, low_power: bool) -> Result<Self, String> {
        Self::make(software, low_power).map_err(|e| format!("no Direct3D 11: {e}"))
    }

    fn make(software: bool, low_power: bool) -> Win<Self> {
        unsafe {
            let factory: IDXGIFactory2 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
            let preference = match std::env::var("WGPU_POWER_PREF").ok().as_deref() {
                Some("high") | Some("high_performance") => DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE,
                Some("low") | Some("low_power") => DXGI_GPU_PREFERENCE_MINIMUM_POWER,
                _ if low_power => DXGI_GPU_PREFERENCE_MINIMUM_POWER,
                _ => DXGI_GPU_PREFERENCE_UNSPECIFIED,
            };
            let adapter: Option<IDXGIAdapter> = if software {
                None
            } else if preference == DXGI_GPU_PREFERENCE_UNSPECIFIED {
                Some(factory.EnumAdapters(0)?)
            } else {
                factory
                    .cast::<IDXGIFactory6>()
                    .and_then(|f| f.EnumAdapterByGpuPreference(0, preference))
                    .or_else(|_| factory.EnumAdapters(0))
                    .map(Some)?
            };
            let kind = if software { D3D_DRIVER_TYPE_WARP } else { D3D_DRIVER_TYPE_UNKNOWN };
            let open = |flags| {
                let (mut device, mut context) = (None, None);
                D3D11CreateDevice(
                    adapter.as_ref(),
                    kind,
                    HMODULE::default(),
                    flags,
                    Some(&[D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0]),
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    Some(&mut context),
                )?;
                Win::Ok((device.unwrap(), context.unwrap()))
            };
            // The decoder of a Canvas works on this device too, where there is one.
            let base = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
            #[cfg(test)]
            let base = if std::env::var("GLASS_HINT").as_deref() == Ok("single") {
                base | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS
            } else {
                base
            };
            let (device, context) = open(base | D3D11_CREATE_DEVICE_VIDEO_SUPPORT).or_else(|_| open(base))?;
            let lock: ID3D11Multithread = context.cast()?;
            let _ = lock.SetMultithreadProtected(true);

            let used = device.cast::<IDXGIDevice>()?.GetAdapter()?;
            let desc = used.cast::<IDXGIAdapter1>()?.GetDesc1()?;
            let len = desc.Description.iter().position(|c| *c == 0).unwrap_or(desc.Description.len());
            let name = String::from_utf16_lossy(&desc.Description[..len]);
            let cpu = software || desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0;
            let kind = if cpu {
                "Cpu"
            } else if desc.DedicatedVideoMemory > 512 << 20 {
                "DiscreteGpu"
            } else {
                "IntegratedGpu"
            };
            let driver = used.CheckInterfaceSupport(&IDXGIDevice::IID).map_or(String::new(), |v| {
                format!(", driver {}.{}.{}.{}", v >> 48, v >> 32 & 0xffff, v >> 16 & 0xffff, v & 0xffff)
            });
            Ok(Self {
                device,
                context,
                lock,
                factory,
                lost: Arc::default(),
                done: Arc::default(),
                details: format!("{name}, {kind}, Direct3D 11{driver}").into(),
                name: format!("{name} (Direct3D 11)").into(),
            })
        }
    }

    fn hold(&self) -> Held<'_> {
        unsafe { self.lock.Enter() };
        Held(&self.lock)
    }

    /// Whether the device is gone, after a driver update, a crash of the
    /// driver or an unplugged GPU. Nothing made with it works any more.
    pub fn lost(&self) -> bool {
        if !self.lost.load(Ordering::Acquire)
            && let Err(e) = unsafe { self.device.GetDeviceRemovedReason() }
        {
            log::warn!("the graphics device is gone: {e}");
            self.lost.store(true, Ordering::Release);
        }
        self.lost.load(Ordering::Acquire)
    }

    /// Notes when a call failed. Everything does on a lost device. Any other failure is a mistake in the renderer, or
    /// the card is full.
    fn check<T>(&self, result: Win<T>) -> Option<T> {
        match result {
            Ok(v) => Some(v),
            Err(e) => {
                if !self.lost() {
                    log::error!("Direct3D 11: {e}");
                    debug_assert!(false, "Direct3D 11: {e}");
                }
                None
            }
        }
    }

    /// For a video decoder that leaves its pictures on the card.
    pub fn device(&self) -> ID3D11Device {
        self.device.clone()
    }

    pub fn is_cpu(&self) -> bool {
        self.details.contains(", Cpu,")
    }

    pub fn describe(&self) -> String {
        self.name.to_string()
    }

    /// For bug reports.
    pub fn details(&self) -> String {
        self.details.to_string()
    }

    /// Sends off what was uploaded.
    pub fn flush(&self) {
        unsafe { self.context.Flush() }
    }

    /// Until the card is done with everything. False when it is gone.
    pub fn wait(&self) -> bool {
        let desc = D3D11_QUERY_DESC { Query: D3D11_QUERY_EVENT, MiscFlags: 0 };
        let Ok(done) = made(|out| unsafe { self.device.CreateQuery(&desc, out) }) else { return false };
        unsafe {
            self.context.End(&done);
            self.context.Flush();
            for n in 0.. {
                let mut there = 0u32;
                if self.context.GetData(&done, Some((&raw mut there).cast()), 4, 0).is_err() {
                    return false;
                }
                if there != 0 {
                    self.done.store(true, Ordering::Release);
                    return true;
                }
                if n > 50 {
                    std::thread::sleep(std::time::Duration::from_micros(200));
                }
                if n % 512 == 511 && self.lost() {
                    return false;
                }
            }
        }
        false
    }

    /// Bytes that this program has on the card, and what the system lets it have.
    pub fn reserved(&self) -> Option<(u64, u64)> {
        unsafe {
            let adapter: IDXGIAdapter3 = self.device.cast::<IDXGIDevice>().ok()?.GetAdapter().ok()?.cast().ok()?;
            let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
            adapter.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info).ok()?;
            Some((info.CurrentUsage, info.Budget))
        }
    }

    /// Another window for the same device.
    pub fn screen(&self, window: &winit::window::Window) -> Result<Screen, String> {
        let RawWindowHandle::Win32(handle) = window.window_handle().map_err(|e| e.to_string())?.as_raw() else {
            return Err("not a window of Windows".into());
        };
        Screen::new(self, HWND(handle.hwnd.get() as _)).map_err(|e| format!("the window cannot show frames: {e}"))
    }
}

/// Something to draw on.
pub(crate) struct Target {
    view: [Option<ID3D11RenderTargetView>; 1],
    size: (u32, u32),
}

/// What a window shows.
///
/// The frames go through DirectComposition. Swap chains right on a window can be scanned out on a hardware overlay
/// plane, and some monitors flash dark horizontal bands across the window while it is focused and updating.
pub(crate) struct Screen {
    chain: Option<IDXGISwapChain2>,
    /// Signalled when the chain takes another frame.
    ready: HANDLE,
    composition: IDCompositionDevice,
    // Holds the visual on the window.
    _target: IDCompositionTarget,
    visual: IDCompositionVisual,
    size: (u32, u32),
    vsync: bool,
    transparent: bool,
    tearing: bool,
}

// The handle belongs to this alone.
unsafe impl Send for Screen {}

/// A picture of a window that can be drawn now.
pub(crate) struct Frame {
    target: Target,
}

impl Frame {
    pub fn target(&self) -> &Target {
        &self.target
    }
}

const WINDOW: DXGI_FORMAT = DXGI_FORMAT_B8G8R8A8_UNORM;

/// A test wants windows that cannot show frames.
#[cfg(test)]
pub(super) static NO_CHAINS: AtomicBool = AtomicBool::new(false);

impl Screen {
    fn new(gpu: &Gpu, window: HWND) -> Win<Self> {
        unsafe {
            let composition: IDCompositionDevice = DCompositionCreateDevice2(None::<&windows::core::IUnknown>)?;
            let target = composition.CreateTargetForHwnd(window, false)?;
            let visual = composition.CreateVisual()?;
            target.SetRoot(&visual)?;
            let mut tearing = 0u32;
            let _ = gpu
                .factory
                .cast::<IDXGIFactory5>()
                .and_then(|f| f.CheckFeatureSupport(DXGI_FEATURE_PRESENT_ALLOW_TEARING, (&raw mut tearing).cast(), 4));
            Ok(Self {
                chain: None,
                ready: HANDLE::default(),
                composition,
                _target: target,
                visual,
                size: (0, 0),
                vsync: true,
                transparent: false,
                tearing: tearing != 0,
            })
        }
    }

    pub fn format(&self) -> Output {
        Output(WINDOW)
    }

    /// Wait for the display before each frame.
    pub fn set_vsync(&mut self, on: bool) {
        self.vsync = on;
    }

    /// Whether what is behind the window can show through. Before the first [`Self::resize`].
    pub fn set_transparent(&mut self, on: bool) -> bool {
        self.transparent = on;
        on
    }

    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    pub fn resize(&mut self, gpu: &Gpu, width: u32, height: u32) {
        self.size = (width, height);
        match self.set_up(gpu) {
            // Whoever opened the window looks at `works` and takes something else to draw with.
            Err(e) if self.chain.is_none() => log::warn!("Direct3D 11 cannot show frames in this window: {e}"),
            set => {
                gpu.check(set);
            }
        }
    }

    /// Whether frames can be shown, after the first [`Self::resize`].
    pub fn works(&self) -> bool {
        self.chain.is_some()
    }

    fn set_up(&mut self, gpu: &Gpu) -> Win<()> {
        let mut flags = DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT;
        if self.tearing {
            flags |= DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING;
        }
        let _held = gpu.hold();
        unsafe {
            if let Some(chain) = &self.chain {
                // It keeps its size as long as anything still has a picture of it.
                gpu.context.OMSetRenderTargets(None, None);
                gpu.context.Flush();
                return chain.ResizeBuffers(2, self.size.0, self.size.1, WINDOW, flags);
            }
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: self.size.0,
                Height: self.size.1,
                Format: WINDOW,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                // One is shown while the other is drawn. A third would show every frame one refresh later.
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                AlphaMode: if self.transparent { DXGI_ALPHA_MODE_PREMULTIPLIED } else { DXGI_ALPHA_MODE_IGNORE },
                Flags: flags.0 as u32,
                ..Default::default()
            };
            #[cfg(test)]
            if NO_CHAINS.load(Ordering::Relaxed) {
                return Err(DXGI_ERROR_UNSUPPORTED.into());
            }
            let chain = gpu.factory.CreateSwapChainForComposition(&gpu.device, &desc, None)?;
            self.visual.SetContent(&chain)?;
            self.composition.Commit()?;
            let chain: IDXGISwapChain2 = chain.cast()?;
            chain.SetMaximumFrameLatency(1)?;
            self.ready = chain.GetFrameLatencyWaitableObject();
            self.chain = Some(chain);
        }
        Ok(())
    }

    /// Waits until the window takes another frame.
    pub fn acquire(&mut self, gpu: &Gpu) -> Acquired<Frame> {
        let Some(chain) = &self.chain else { return Acquired::Later };
        unsafe {
            if WaitForSingleObject(self.ready, 1000) != WAIT_OBJECT_0 {
                return Acquired::Later;
            }
            let view = chain
                .GetBuffer::<ID3D11Texture2D>(0)
                .and_then(|back| made(|out| gpu.device.CreateRenderTargetView(&back, None, out)));
            match gpu.check(view) {
                Some(view) => Acquired::Frame(Frame { target: Target { view: [Some(view)], size: self.size } }),
                None => Acquired::Later,
            }
        }
    }

    pub fn present(&mut self, gpu: &Gpu, frame: Frame) {
        drop(frame);
        let Some(chain) = &self.chain else { return };
        let (interval, flags) = match (self.vsync, self.tearing) {
            (true, _) => (1, DXGI_PRESENT(0)),
            (false, true) => (0, DXGI_PRESENT_ALLOW_TEARING),
            (false, false) => (0, DXGI_PRESENT(0)),
        };
        let shown = unsafe { chain.Present(interval, flags) };
        if shown != DXGI_STATUS_OCCLUDED {
            gpu.check(shown.ok());
        }
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        if !self.ready.is_invalid() {
            let _ = unsafe { CloseHandle(self.ready) };
        }
    }
}

/// A picture without a window.
pub(crate) struct Offscreen {
    texture: ID3D11Texture2D,
    target: Target,
}

impl Offscreen {
    const FORMAT: Output = Output(DXGI_FORMAT_R8G8B8A8_UNORM);

    pub fn format(&self) -> Output {
        Self::FORMAT
    }

    pub fn target(&self) -> &Target {
        &self.target
    }

    pub fn new(gpu: &Gpu, width: u32, height: u32) -> Self {
        let desc = texture_desc((width, height), 1, Self::FORMAT.0, D3D11_BIND_RENDER_TARGET);
        let texture = made(|out| unsafe { gpu.device.CreateTexture2D(&desc, None, out) }).expect("a picture");
        let view = made(|out| unsafe { gpu.device.CreateRenderTargetView(&texture, None, out) }).expect("a view");
        Self { texture, target: Target { view: [Some(view)], size: (width, height) } }
    }

    /// Its pixels, row by row.
    pub fn read(&self, gpu: &Gpu) -> Vec<u8> {
        let (w, h) = self.target.size;
        let desc = D3D11_TEXTURE2D_DESC {
            Usage: D3D11_USAGE_STAGING,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            ..texture_desc((w, h), 1, Self::FORMAT.0, D3D11_BIND_FLAG(0))
        };
        let row = w as usize * 4;
        let mut out = vec![0; row * h as usize];
        unsafe {
            let near = made(|out| gpu.device.CreateTexture2D(&desc, None, out)).expect("a copy");
            let _held = gpu.hold();
            gpu.context.CopyResource(&near, &self.texture);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            gpu.context.Map(&near, 0, D3D11_MAP_READ, 0, Some(&mut map)).expect("the pixels");
            for (y, to) in out.chunks_exact_mut(row).enumerate() {
                let from = map.pData.cast::<u8>().add(y * map.RowPitch as usize);
                std::ptr::copy_nonoverlapping(from, to.as_mut_ptr(), row);
            }
            gpu.context.Unmap(&near, 0);
        }
        out
    }
}

/// Pixels of a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Output(DXGI_FORMAT);

fn texture_desc((w, h): (u32, u32), levels: u32, format: DXGI_FORMAT, bind: D3D11_BIND_FLAG) -> D3D11_TEXTURE2D_DESC {
    D3D11_TEXTURE2D_DESC {
        Width: w,
        Height: h,
        MipLevels: levels,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: bind.0 as u32,
        ..Default::default()
    }
}

/// A list that the shaders read, as long as it has to be.
struct Buffer {
    raw: ID3D11Buffer,
    view: [Option<ID3D11ShaderResourceView>; 1],
    bytes: usize,
}

impl Buffer {
    fn new(gpu: &Gpu, bytes: usize) -> Win<Self> {
        let desc = D3D11_BUFFER_DESC {
            ByteWidth: bytes as u32,
            Usage: D3D11_USAGE_DYNAMIC,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
            MiscFlags: D3D11_RESOURCE_MISC_BUFFER_ALLOW_RAW_VIEWS.0 as u32,
            StructureByteStride: 0,
        };
        let raw = made(|out| unsafe { gpu.device.CreateBuffer(&desc, None, out) })?;
        let mut desc = D3D11_SHADER_RESOURCE_VIEW_DESC {
            Format: DXGI_FORMAT_R32_TYPELESS,
            ViewDimension: D3D_SRV_DIMENSION_BUFFEREX,
            ..Default::default()
        };
        desc.Anonymous.BufferEx = D3D11_BUFFEREX_SRV {
            FirstElement: 0,
            NumElements: bytes as u32 / 4,
            Flags: D3D11_BUFFEREX_SRV_FLAG_RAW.0 as u32,
        };
        let view = made(|out| unsafe { gpu.device.CreateShaderResourceView(&raw, Some(&desc), out) })?;
        Ok(Self { raw, view: [Some(view)], bytes })
    }

    fn write(&mut self, gpu: &Gpu, data: &[u8]) -> Win<()> {
        if data.len() > self.bytes {
            *self = Self::new(gpu, data.len().next_power_of_two())?;
        }
        let mut map = D3D11_MAPPED_SUBRESOURCE::default();
        unsafe {
            gpu.context.Map(&self.raw, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut map))?;
            std::ptr::copy_nonoverlapping(data.as_ptr(), map.pData.cast(), data.len());
            gpu.context.Unmap(&self.raw, 0);
        }
        Ok(())
    }
}

struct Readback {
    buffer: ID3D11Buffer,
    keys: Vec<u64>,
    pending: bool,
}

/// The time of one frame.
struct Clock {
    steady: ID3D11Query,
    start: ID3D11Query,
    stop: ID3D11Query,
    pending: bool,
    large: bool,
}

/// What the card measured for one window, on its way back.
pub(crate) struct Results {
    readbacks: Vec<Readback>,
    clock: Option<Clock>,
}

pub(crate) struct Texture {
    /// Nothing when the device is gone.
    raw: Option<ID3D11Texture2D>,
    /// All of it, as a picture or a backdrop.
    whole: [Option<ID3D11ShaderResourceView>; 1],
    /// Each level to draw on, and as the source of a filter.
    levels: Vec<(Target, [Option<ID3D11ShaderResourceView>; 1])>,
    texel: u32,
}

/// Vertex and pixel shader, and whether what it draws goes over what is there.
struct Pipe {
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    over: bool,
}

pub(crate) struct Dx11 {
    gpu: Gpu,
    shape: Pipe,
    clear: Pipe,
    glass: Pipe,
    half: Pipe,
    blur: Pipe,
    bed: Pipe,
    present: Pipe,
    stats: ID3D11ComputeShader,
    layout: ID3D11InputLayout,
    over: ID3D11BlendState,
    uncut: ID3D11RasterizerState,
    sampler: [Option<ID3D11SamplerState>; 1],
    globals: [Option<ID3D11Buffer>; 1],
    info: [Option<ID3D11Buffer>; 1],
    /// Counts up from zero, once for each instance.
    count: Option<ID3D11Buffer>,
    counted: usize,
    masks: Buffer,
    shapes: Buffer,
    glasses: Buffer,
    gshapes: Buffer,
    probes: Buffer,
    /// What the shader writes the measurements to.
    measured: ID3D11Buffer,
    measured_view: Option<ID3D11UnorderedAccessView>,
    infos: Vec<u8>,
    atlases: [Option<ID3D11ShaderResourceView>; 2],
    /// Queries of the frame that is being drawn.
    clock: Option<(ID3D11Query, ID3D11Query, ID3D11Query)>,
    started: Cell<bool>,
}

macro_rules! code {
    ($name:literal) => {
        include_bytes!(concat!(env!("OUT_DIR"), "/", $name, "-11.dxbc")).as_slice()
    };
}

const MASKS: u32 = 0;
const SHAPES: u32 = 1;
const ATLASES: u32 = 2;
const IMAGE: u32 = 4;
const GLASSES: u32 = 5;
const GSHAPES: u32 = 6;
const BACKDROP: u32 = 7;
const SOURCE: u32 = 8;

impl Dx11 {
    fn make(gpu: &Gpu) -> Win<Self> {
        let d = &gpu.device;
        unsafe {
            let vertex = |code: &[u8]| made(|out| d.CreateVertexShader(code, None, out));
            let pixel = |code: &[u8]| made(|out| d.CreatePixelShader(code, None, out));
            let pipe =
                |vs: &ID3D11VertexShader, ps: &ID3D11PixelShader, over| Pipe { vs: vs.clone(), ps: ps.clone(), over };
            let (shape_vs, shape_ps) = (vertex(code!("shape-vs"))?, pixel(code!("shape-fs"))?);
            let blur_vs = vertex(code!("blur-vs"))?;
            let element = D3D11_INPUT_ELEMENT_DESC {
                SemanticName: windows::core::s!("LOC"),
                SemanticIndex: 0,
                Format: DXGI_FORMAT_R32_UINT,
                InputSlot: 0,
                AlignedByteOffset: 0,
                InputSlotClass: D3D11_INPUT_PER_INSTANCE_DATA,
                InstanceDataStepRate: 1,
            };
            let layout = made(|out| d.CreateInputLayout(&[element], code!("shape-vs"), out))?;

            let mut blend = D3D11_BLEND_DESC::default();
            blend.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: D3D11_BLEND_ONE,
                DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D11_BLEND_OP_ADD,
                SrcBlendAlpha: D3D11_BLEND_ONE,
                DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOpAlpha: D3D11_BLEND_OP_ADD,
                RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
            };
            let over = made(|out| d.CreateBlendState(&blend, out))?;
            let raster = D3D11_RASTERIZER_DESC {
                FillMode: D3D11_FILL_SOLID,
                CullMode: D3D11_CULL_NONE,
                DepthClipEnable: true.into(),
                ScissorEnable: true.into(),
                ..Default::default()
            };
            let uncut = made(|out| d.CreateRasterizerState(&raster, out))?;
            let sampler = D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                MaxAnisotropy: 1,
                ComparisonFunc: D3D11_COMPARISON_ALWAYS,
                MaxLOD: f32::MAX,
                ..Default::default()
            };
            let sampler = made(|out| d.CreateSamplerState(&sampler, out))?;
            let constants = |bytes: usize| {
                let desc = D3D11_BUFFER_DESC {
                    ByteWidth: bytes.next_multiple_of(16) as u32,
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
                    ..Default::default()
                };
                made(|out| d.CreateBuffer(&desc, None, out))
            };
            let bytes = MAX_PROBES as u32 * 8;
            let desc = D3D11_BUFFER_DESC {
                ByteWidth: bytes,
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_UNORDERED_ACCESS.0 as u32,
                MiscFlags: D3D11_RESOURCE_MISC_BUFFER_ALLOW_RAW_VIEWS.0 as u32,
                ..Default::default()
            };
            let measured = made(|out| d.CreateBuffer(&desc, None, out))?;
            let mut desc = D3D11_UNORDERED_ACCESS_VIEW_DESC {
                Format: DXGI_FORMAT_R32_TYPELESS,
                ViewDimension: D3D11_UAV_DIMENSION_BUFFER,
                ..Default::default()
            };
            desc.Anonymous.Buffer =
                D3D11_BUFFER_UAV { FirstElement: 0, NumElements: bytes / 4, Flags: D3D11_BUFFER_UAV_FLAG_RAW.0 as u32 };
            let measured_view = made(|out| d.CreateUnorderedAccessView(&measured, Some(&desc), out))?;
            let list = |n: usize, one: usize| Buffer::new(gpu, n * one);
            let mut new = Self {
                shape: pipe(&shape_vs, &shape_ps, true),
                clear: pipe(&shape_vs, &shape_ps, false),
                glass: Pipe { vs: vertex(code!("glass-vs"))?, ps: pixel(code!("glass-fs"))?, over: true },
                half: Pipe { vs: vertex(code!("glass-vs_half"))?, ps: pixel(code!("glass-fs_half"))?, over: false },
                blur: pipe(&blur_vs, &pixel(code!("blur-fs"))?, false),
                bed: pipe(&blur_vs, &pixel(code!("blur-copy"))?, false),
                present: pipe(&blur_vs, &pixel(code!("blur-present"))?, false),
                stats: made(|out| d.CreateComputeShader(code!("stats-main"), None, out))?,
                layout,
                over,
                uncut,
                sampler: [Some(sampler)],
                globals: [Some(constants(size_of::<Globals>())?)],
                info: [Some(constants(size_of::<StatInfo>())?)],
                count: None,
                counted: 0,
                masks: list(64, size_of::<MaskInst>())?,
                shapes: list(2048, size_of::<ShapeInst>())?,
                glasses: list(128, size_of::<GlassInst>())?,
                gshapes: list(256, size_of::<GShapeInst>())?,
                probes: list(MAX_PROBES as usize, 16)?,
                measured,
                measured_view: Some(measured_view),
                infos: Vec::new(),
                atlases: [None, None],
                clock: None,
                started: Cell::new(false),
                gpu: gpu.clone(),
            };
            new.count_to(2048)?;
            Ok(new)
        }
    }

    /// Makes room for `n` instances.
    fn count_to(&mut self, n: usize) -> Win<()> {
        if n <= self.counted {
            return Ok(());
        }
        let n = n.next_power_of_two();
        let numbers: Vec<u32> = (0..n as u32).collect();
        let desc = D3D11_BUFFER_DESC {
            ByteWidth: n as u32 * 4,
            Usage: D3D11_USAGE_IMMUTABLE,
            BindFlags: D3D11_BIND_VERTEX_BUFFER.0 as u32,
            ..Default::default()
        };
        let data = D3D11_SUBRESOURCE_DATA { pSysMem: numbers.as_ptr().cast(), ..Default::default() };
        self.count = Some(made(|out| unsafe { self.gpu.device.CreateBuffer(&desc, Some(&data), out) })?);
        self.counted = n;
        Ok(())
    }

    fn choose(&self, pipe: &Pipe) {
        let c = &self.gpu.context;
        unsafe {
            c.VSSetShader(&pipe.vs, None);
            c.PSSetShader(&pipe.ps, None);
            c.OMSetBlendState(if pipe.over { Some(&self.over) } else { None }, None, u32::MAX);
        }
    }

    fn try_texture(&self, size: (u32, u32), levels: u32, format: Format, role: Role) -> Win<Texture> {
        let d = &self.gpu.device;
        let dxgi = match format {
            Format::Rgb10a2 => DXGI_FORMAT_R10G10B10A2_UNORM,
            Format::Rgba8 => DXGI_FORMAT_R8G8B8A8_UNORM,
            Format::Bgrx8 => DXGI_FORMAT_B8G8R8X8_UNORM,
            Format::R8 => DXGI_FORMAT_R8_UNORM,
        };
        let drawn = role != Role::Picture;
        let bind =
            if drawn { D3D11_BIND_SHADER_RESOURCE | D3D11_BIND_RENDER_TARGET } else { D3D11_BIND_SHADER_RESOURCE };
        let raw = made(|out| unsafe { d.CreateTexture2D(&texture_desc(size, levels, dxgi, bind), None, out) })?;
        let view = |first, count| {
            let mut desc = D3D11_SHADER_RESOURCE_VIEW_DESC {
                Format: dxgi,
                ViewDimension: D3D_SRV_DIMENSION_TEXTURE2D,
                ..Default::default()
            };
            desc.Anonymous.Texture2D = D3D11_TEX2D_SRV { MostDetailedMip: first, MipLevels: count };
            made(|out| unsafe { d.CreateShaderResourceView(&raw, Some(&desc), out) }).map(|v| [Some(v)])
        };
        let level = |i| {
            let mut desc = D3D11_RENDER_TARGET_VIEW_DESC {
                Format: dxgi,
                ViewDimension: D3D11_RTV_DIMENSION_TEXTURE2D,
                ..Default::default()
            };
            desc.Anonymous.Texture2D = D3D11_TEX2D_RTV { MipSlice: i };
            let target = made(|out| unsafe { d.CreateRenderTargetView(&raw, Some(&desc), out) })?;
            // Memory that was used before keeps what it had.
            unsafe { self.gpu.context.ClearRenderTargetView(&target, &[0.; 4]) };
            let size = ((size.0 >> i).max(1), (size.1 >> i).max(1));
            Win::Ok((Target { view: [Some(target)], size }, view(i, 1)?))
        };
        let whole = view(0, levels)?;
        let levels = if drawn { (0..levels).map(level).collect::<Win<_>>()? } else { Vec::new() };
        Ok(Texture { raw: Some(raw), whole, levels, texel: format.bytes() as u32 })
    }
}

impl Backend for Dx11 {
    type Gpu = Gpu;
    type Output = Output;
    type Target = Target;
    type Texture = Texture;
    type Results = Results;

    fn new(gpu: &Gpu, _: Output, _: Format) -> Result<Self, String> {
        Self::make(gpu).map_err(|e| format!("no renderer on Direct3D 11: {e}"))
    }

    fn results(&self) -> Results {
        let d = &self.gpu.device;
        let query = |kind| made(|out| unsafe { d.CreateQuery(&D3D11_QUERY_DESC { Query: kind, MiscFlags: 0 }, out) });
        let clock = || {
            Win::Ok(Clock {
                steady: query(D3D11_QUERY_TIMESTAMP_DISJOINT)?,
                start: query(D3D11_QUERY_TIMESTAMP)?,
                stop: query(D3D11_QUERY_TIMESTAMP)?,
                pending: false,
                large: false,
            })
        };
        let desc = D3D11_BUFFER_DESC {
            ByteWidth: MAX_PROBES as u32 * 8,
            Usage: D3D11_USAGE_STAGING,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            ..Default::default()
        };
        let readback = |_| {
            let buffer = made(|out| unsafe { d.CreateBuffer(&desc, None, out) }).ok()?;
            Some(Readback { buffer, keys: Vec::new(), pending: false })
        };
        Results { readbacks: (0..3).filter_map(readback).collect(), clock: clock().ok() }
    }

    fn texture(&self, label: &'static str, size: (u32, u32), levels: u32, format: Format, role: Role) -> Texture {
        let made = self.try_texture(size, levels, format, role);
        self.gpu.check(made).unwrap_or_else(|| {
            log::warn!("no texture for {label}");
            let level = |i: u32| (Target { view: [None], size: ((size.0 >> i).max(1), (size.1 >> i).max(1)) }, [None]);
            Texture { raw: None, whole: [None], levels: (0..levels).map(level).collect(), texel: format.bytes() as u32 }
        })
    }

    fn write(&self, t: &Texture, level: u32, (x, y): (u32, u32), (w, h): (u32, u32), data: &[u8]) {
        assert!(data.len() >= (w * h * t.texel) as usize);
        let place = D3D11_BOX { left: x, top: y, front: 0, right: x + w, bottom: y + h, back: 1 };
        let Some(raw) = &t.raw else { return };
        unsafe {
            self.gpu.context.UpdateSubresource(raw, level, Some(&place), data.as_ptr().cast(), w * t.texel, 0);
        }
    }

    fn take(&self, t: &Texture, (w, h): (u32, u32), from: &VideoSurface) {
        let Some(raw) = &t.raw else { return };
        let place = D3D11_BOX { left: 0, top: 0, front: 0, right: w, bottom: h, back: 1 };
        unsafe {
            // One from before the device was replaced.
            if from.texture.GetDevice().is_ok_and(|d| d == self.gpu.device) {
                self.gpu.context.CopySubresourceRegion(raw, 0, 0, 0, 0, &from.texture, from.slice, Some(&place));
            }
        }
    }

    fn atlases(&mut self, glyphs: &Texture, sprites: &Texture) {
        self.atlases = [glyphs.whole[0].clone(), sprites.whole[0].clone()];
    }

    fn fill(&mut self, slot: Slot, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        let gpu = &self.gpu;
        let done = match slot {
            Slot::Globals => {
                let buffer = self.globals[0].as_ref().expect("made with the rest");
                unsafe { gpu.context.UpdateSubresource(buffer, 0, None, bytes.as_ptr().cast(), 0, 0) };
                Ok(())
            }
            Slot::Infos => {
                self.infos.clear();
                self.infos.extend_from_slice(bytes);
                Ok(())
            }
            Slot::Masks => self.masks.write(gpu, bytes),
            Slot::Shapes => self.shapes.write(gpu, bytes),
            Slot::Glasses => self.glasses.write(gpu, bytes),
            Slot::GShapes => self.gshapes.write(gpu, bytes),
            Slot::Probes => self.probes.write(gpu, bytes),
        };
        let counted = match slot {
            Slot::Shapes => self.count_to(bytes.len() / size_of::<ShapeInst>()),
            Slot::Glasses => self.count_to(bytes.len() / size_of::<GlassInst>()),
            _ => Ok(()),
        };
        self.gpu.check(done.and(counted));
    }

    fn begin(&mut self, results: Option<&Results>) -> bool {
        let c = &self.gpu.context;
        self.clock = results
            .and_then(|r| r.clock.as_ref())
            .filter(|c| !c.pending)
            .map(|c| (c.steady.clone(), c.start.clone(), c.stop.clone()));
        self.started.set(false);
        self.gpu.done.store(false, Ordering::Release);
        unsafe {
            // Until `end`.
            self.gpu.lock.Enter();
            // Others leave their own state behind.
            c.ClearState();
            if let Some((steady, ..)) = &self.clock {
                c.Begin(steady);
            }
            c.IASetInputLayout(&self.layout);
            c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            c.IASetVertexBuffers(0, 1, Some(&self.count), Some(&4), Some(&0));
            c.RSSetState(&self.uncut);
            c.PSSetSamplers(0, Some(&self.sampler));
            c.VSSetConstantBuffers(0, Some(&self.globals));
            c.PSSetConstantBuffers(0, Some(&self.globals));
            for (slot, list) in
                [(MASKS, &self.masks), (SHAPES, &self.shapes), (GLASSES, &self.glasses), (GSHAPES, &self.gshapes)]
            {
                c.VSSetShaderResources(slot, Some(&list.view));
                c.PSSetShaderResources(slot, Some(&list.view));
            }
            c.PSSetShaderResources(ATLASES, Some(&self.atlases));
        }
        self.clock.is_some()
    }

    fn copy(&mut self, from: &Texture, to: &Texture, (x, y): (u32, u32), (w, h): (u32, u32)) {
        let place = D3D11_BOX { left: x, top: y, front: 0, right: x + w, bottom: y + h, back: 1 };
        let (Some(from), Some(to)) = (&from.raw, &to.raw) else { return };
        unsafe { self.gpu.context.CopySubresourceRegion(to, 0, x, y, 0, from, 0, Some(&place)) }
    }

    fn pass(&mut self, _: &'static str, onto: Onto<'_, Self>, clear: Option<[f64; 4]>, (starts, _): (bool, bool)) {
        let target = match onto {
            Onto::Level(t, level) => &t.levels[level as usize].0,
            Onto::Window(target) => target,
        };
        let (w, h) = target.size;
        let c = &self.gpu.context;
        unsafe {
            if let Some((_, start, _)) = self.clock.as_ref().filter(|_| starts && !self.started.replace(true)) {
                c.End(start);
            }
            // What is still bound as a source is let go of by this. The other way round it would be left out.
            c.OMSetRenderTargets(Some(&target.view), None);
            let view = D3D11_VIEWPORT { Width: w as f32, Height: h as f32, MaxDepth: 1., ..Default::default() };
            c.RSSetViewports(Some(&[view]));
            if let (Some(color), Some(view)) = (clear, &target.view[0]) {
                c.ClearRenderTargetView(view, &color.map(|v| v as f32));
            }
        }
        self.cut(0, 0, w, h);
    }

    fn cut(&mut self, x: u32, y: u32, w: u32, h: u32) {
        let place = RECT { left: x as i32, top: y as i32, right: (x + w) as i32, bottom: (y + h) as i32 };
        unsafe { self.gpu.context.RSSetScissorRects(Some(&[place])) }
    }

    fn shapes(&mut self, clear: bool) {
        self.choose(if clear { &self.clear } else { &self.shape });
    }

    fn picture(&mut self, t: &Texture) {
        unsafe { self.gpu.context.PSSetShaderResources(IMAGE, Some(&t.whole)) }
    }

    fn glass(&mut self, half: bool, backdrop: &Texture) {
        self.choose(if half { &self.half } else { &self.glass });
        unsafe { self.gpu.context.PSSetShaderResources(BACKDROP, Some(&backdrop.whole)) }
    }

    fn filter(&mut self, filter: Filter, from: &Texture, level: u32) {
        self.choose(match filter {
            Filter::Blur | Filter::Video => &self.blur,
            Filter::Bed => &self.bed,
            Filter::Present => &self.present,
        });
        unsafe { self.gpu.context.PSSetShaderResources(SOURCE, Some(&from.levels[level as usize].1)) }
    }

    fn draw(&mut self, vertices: u32, instances: Range<u32>) {
        unsafe { self.gpu.context.DrawInstanced(vertices, instances.len() as u32, 0, instances.start) }
    }

    fn measure(&mut self, backdrop: &Texture, pass: usize, probes: u32) {
        let c = &self.gpu.context;
        let info = &self.infos[pass * INFO_STRIDE as usize..][..size_of::<StatInfo>()];
        unsafe {
            c.OMSetRenderTargets(None, None);
            c.UpdateSubresource(
                self.info[0].as_ref().expect("made with the rest"),
                0,
                None,
                info.as_ptr().cast(),
                0,
                0,
            );
            c.CSSetShader(&self.stats, None);
            c.CSSetConstantBuffers(0, Some(&self.info));
            c.CSSetSamplers(0, Some(&self.sampler));
            c.CSSetShaderResources(0, Some(&self.probes.view));
            c.CSSetShaderResources(1, Some(&backdrop.whole));
            c.CSSetUnorderedAccessViews(0, 1, Some(&self.measured_view), None);
            c.Dispatch(probes, 1, 1);
            c.CSSetShaderResources(1, Some(&[None]));
            c.CSSetUnorderedAccessViews(0, 1, Some(&None), None);
        }
    }

    fn end(&mut self, results: Option<&mut Results>, keys: &mut dyn ExactSizeIterator<Item = u64>, large: bool) {
        let c = &self.gpu.context;
        unsafe {
            if let Some((steady, _, stop)) = &self.clock {
                c.End(stop);
                c.End(steady);
            }
            // The picture of the window goes back to its chain.
            c.OMSetRenderTargets(None, None);
        }
        if let Some(results) = results {
            if let Some(clock) = results.clock.as_mut().filter(|_| self.clock.is_some()) {
                clock.pending = self.started.get();
                clock.large = large;
            }
            let probes = keys.len() as u32;
            if let Some(r) = results.readbacks.iter_mut().find(|r| !r.pending).filter(|_| probes > 0) {
                let part = D3D11_BOX { left: 0, top: 0, front: 0, right: probes * 8, bottom: 1, back: 1 };
                unsafe { c.CopySubresourceRegion(&r.buffer, 0, 0, 0, 0, &self.measured, 0, Some(&part)) };
                r.keys.clear();
                r.keys.extend(keys);
                r.pending = true;
            }
        }
        self.clock = None;
        unsafe { self.gpu.lock.Leave() };
    }

    fn poll(&mut self, results: &mut Results, out: &mut Vec<(u64, f32, f32)>) -> Option<(f32, bool)> {
        let c = &self.gpu.context;
        for r in results.readbacks.iter_mut().filter(|r| r.pending) {
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            // Drivers of AMD say that they still draw for a while after they were done.
            let wait = if self.gpu.done.load(Ordering::Acquire) { 0 } else { D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32 };
            match unsafe { c.Map(&r.buffer, 0, D3D11_MAP_READ, wait, Some(&mut map)) } {
                Ok(()) => {
                    r.pending = false;
                    let v = unsafe { std::slice::from_raw_parts(map.pData.cast::<[f32; 2]>(), r.keys.len()) };
                    out.extend(r.keys.iter().zip(v).map(|(k, s)| (*k, s[0], s[1])));
                    unsafe { c.Unmap(&r.buffer, 0) };
                }
                Err(e) if e.code() == DXGI_ERROR_WAS_STILL_DRAWING => {}
                Err(_) => r.pending = false,
            }
        }
        let clock = results.clock.as_mut().filter(|c| c.pending)?;
        let ask = D3D11_ASYNC_GETDATA_DONOTFLUSH.0 as u32;
        // A query that is not done yet succeeds as well, and leaves the zeros.
        let mut steady = D3D11_QUERY_DATA_TIMESTAMP_DISJOINT::default();
        let (mut start, mut stop) = (0u64, 0u64);
        let got = unsafe {
            c.GetData(&clock.steady, Some((&raw mut steady).cast()), size_of_val(&steady) as u32, ask)
                .and_then(|()| c.GetData(&clock.start, Some((&raw mut start).cast()), 8, ask))
                .and_then(|()| c.GetData(&clock.stop, Some((&raw mut stop).cast()), 8, ask))
        };
        if got.is_ok() && (steady.Frequency == 0 || start == 0 || stop == 0) {
            return None;
        }
        clock.pending = false;
        let steps = stop.saturating_sub(start) as f64;
        (got.is_ok() && !steady.Disjoint.as_bool())
            .then(|| ((steps * 1000. / steady.Frequency as f64) as f32, clock.large))
    }

    fn pending(results: &Results) -> bool {
        results.readbacks.iter().any(|r| r.pending)
    }

    fn rest(&mut self) {
        let _held = self.gpu.hold();
        unsafe {
            self.gpu.context.ClearState();
            self.gpu.context.Flush();
            if let Ok(device) = self.gpu.device.cast::<IDXGIDevice3>() {
                device.Trim();
            }
        }
    }

    fn reserved(&self) -> Option<(u64, u64)> {
        self.gpu.reserved()
    }

    #[cfg(test)]
    fn key(t: &Texture) -> u64 {
        t.raw.as_ref().map_or(0, |t| t.as_raw() as u64)
    }
}

impl Drop for Dx11 {
    /// The context would keep what was bound last.
    fn drop(&mut self) {
        let _held = self.gpu.hold();
        unsafe {
            self.gpu.context.ClearState();
            self.gpu.context.Flush();
        }
    }
}

/// Between the loss of the device and the next look at it a frame still goes on.
#[test]
#[ignore = "requires a graphics adapter"]
fn a_gone_device_draws_nothing_and_breaks_nothing() {
    let gpu = Gpu::open(false, false).unwrap();
    assert!(!gpu.lost() && gpu.wait());
    let mut card = Dx11::new(&gpu, Offscreen::FORMAT, Format::Rgba8).unwrap();
    let mut results = card.results();
    gpu.lost.store(true, Ordering::Release);
    assert!(gpu.lost());
    // Larger than any texture may be: this fails as everything does then.
    let t = card.texture("test", (100_000, 4), 3, Format::Rgba8, Role::Layer);
    assert!(t.raw.is_none() && t.levels.len() == 3);
    card.write(&t, 0, (0, 0), (1, 1), &[0; 4]);
    card.begin(Some(&results));
    card.pass("test", Onto::Level(&t, 1), Some([0.; 4]), (true, true));
    card.filter(Filter::Blur, &t, 0);
    card.draw(3, 0..1);
    card.copy(&t, &t, (0, 0), (1, 1));
    card.end(Some(&mut results), &mut std::iter::empty(), false);
}
