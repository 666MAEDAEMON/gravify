//! Frames through wgpu, for Linux and macOS, and for Windows where Direct3D 11 cannot be had.

use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

#[cfg(test)]
use super::profile;
use super::{Acquired, Backend, Filter, Format, INFO_STRIDE, MAX_PASSES, MAX_PROBES, Onto, Role, Slot, StatInfo};
use crate::paint::{GShapeInst, GlassInst, MaskInst, ShapeInst};

#[cfg(not(windows))]
pub type Output = wgpu::TextureFormat;

/// Device and queue, shared by all windows.
#[derive(Clone)]
pub struct Gpu {
    // Kept for as long as the device and its surfaces live.
    #[allow(dead_code)]
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    lost: Arc<AtomicBool>,
}

impl Gpu {
    pub fn instance() -> wgpu::Instance {
        Self::instance_for(wgpu::Backends::PRIMARY)
    }

    pub fn instance_for(backends: wgpu::Backends) -> wgpu::Instance {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = backends;
        // Direct-to-HWND swapchains can be scanned out on a hardware overlay
        // plane; some monitors flash dark horizontal bands across the window
        // while it is focused and updating. Compose through DirectComposition
        // instead. WGPU_DX12_PRESENTATION_SYSTEM can still override it.
        desc.backend_options.dx12.presentation_system = wgpu::Dx12SwapchainKind::DxgiFromVisual;
        // The DirectX debug layer ends a process with exception 0x87d when several devices live in it, as in
        // parallel tests. WGPU_DEBUG=1 and WGPU_VALIDATION=1 switch the checks on.
        desc.flags = wgpu::InstanceFlags::empty();
        wgpu::Instance::new(desc.with_env())
    }

    fn new_adapter(
        instance: wgpu::Instance,
        surface: Option<&wgpu::Surface<'_>>,
        low_power: bool,
        force_fallback_adapter: bool,
    ) -> Result<Self, String> {
        let power_preference = match std::env::var("WGPU_POWER_PREF").ok().as_deref() {
            Some("high") | Some("high_performance") => wgpu::PowerPreference::HighPerformance,
            Some("low") | Some("low_power") => wgpu::PowerPreference::LowPower,
            _ if low_power => wgpu::PowerPreference::LowPower,
            _ => wgpu::PowerPreference::None,
        };
        #[cfg(test)]
        let started = std::time::Instant::now();
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference,
            compatible_surface: surface,
            force_fallback_adapter,
            ..Default::default()
        }))
        .map_err(|e| format!("no graphics adapter: {e}"))?;
        #[cfg(test)]
        profile("adapter", started);
        #[cfg(all(test, windows))]
        if std::env::var_os("GLASS_SAMPLE").is_some() {
            crate::app::memory_probe::sample("adapter", None);
        }
        let features = adapter.features() & wgpu::Features::TIMESTAMP_QUERY;
        #[cfg(glass_dxbc)]
        let features =
            if adapter.get_info().backend == wgpu::Backend::Dx12 && std::env::var_os("RUST_GLASS_WGSL").is_none() {
                features | (adapter.features() & wgpu::Features::PASSTHROUGH_SHADERS)
            } else {
                features
            };
        // DX12 allocates the entire shader-visible view heap up front. A
        // million descriptors dwarfs even a library of thousands of covers.
        let mut limits = wgpu::Limits::default().using_resolution(adapter.limits());
        if adapter.get_info().backend == wgpu::Backend::Dx12 {
            limits.max_non_sampler_bindings = 32_768;
            #[cfg(test)]
            if std::env::var("GLASS_HINT").as_deref() == Ok("wide") {
                limits.max_non_sampler_bindings = 1_000_000;
            }
        }
        let hints = wgpu::MemoryHints::Manual { suballocated_device_memory_block_size: (1 << 20)..(4 << 20) };
        #[cfg(test)]
        let hints = match std::env::var("GLASS_HINT").as_deref() {
            Ok("usage") => wgpu::MemoryHints::MemoryUsage,
            Ok("large") => wgpu::MemoryHints::Manual { suballocated_device_memory_block_size: (4 << 20)..(16 << 20) },
            _ => hints,
        };
        #[cfg(test)]
        let started = std::time::Instant::now();
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("rust-glass"),
            required_features: features,
            required_limits: limits,
            // The preset for low usage grows its blocks to 64 MB, of which a third stayed empty.
            memory_hints: hints,
            ..Default::default()
        }))
        .map_err(|e| format!("no graphics device: {e}"))?;
        #[cfg(test)]
        profile("device", started);
        let lost = Arc::new(AtomicBool::new(false));
        let flag = lost.clone();
        device.set_device_lost_callback(move |reason, message| {
            log::warn!("the graphics device is gone ({reason:?}): {message}");
            flag.store(true, Ordering::Release);
        });
        // Everything made with a lost device fails until it is replaced. Any
        // other error is a mistake in the renderer.
        let flag = lost.clone();
        device.on_uncaptured_error(Arc::new(move |e: wgpu::Error| {
            assert!(flag.load(Ordering::Acquire), "wgpu error: {e}");
            log::debug!("on a lost device: {e}");
        }));
        Ok(Self { instance, adapter, device, queue, lost })
    }

    /// Whether the device is gone, after a driver update, a crash of the
    /// driver or an unplugged GPU. Nothing made with it works any more.
    pub fn lost(&self) -> bool {
        self.lost.load(Ordering::Acquire)
    }

    pub fn describe(&self) -> String {
        let i = self.adapter.get_info();
        format!("{} ({:?})", i.name, i.backend)
    }
}

impl Gpu {
    /// Opens the device that suits the window behind `surface`, or any without one.
    pub fn open(
        target: Option<&Arc<winit::window::Window>>,
        software: bool,
        low_power: bool,
    ) -> Result<(Self, Option<Screen>), String> {
        let open = |instance: wgpu::Instance, software: bool| {
            let surface = match target {
                Some(window) => Some(instance.create_surface(window.clone()).map_err(|e| e.to_string())?),
                None => None,
            };
            let gpu = Self::new_adapter(instance, surface.as_ref(), low_power, software)?;
            Ok::<_, String>((gpu, surface))
        };
        let hard = |r: &(Self, Option<wgpu::Surface<'static>>)| !r.0.is_cpu();
        let (gpu, surface) = if software && cfg!(windows) {
            open(Self::instance_for(wgpu::Backends::DX12), true)?
        } else if software {
            // Metal has nothing that draws without the card, and on Linux it may not be installed.
            open(Self::instance(), true).or_else(|_| open(Self::instance(), false))?
        } else if cfg!(windows) && std::env::var_os("WGPU_BACKEND").is_none() {
            // Prefer the native DX12 stack on Windows, then Vulkan, then WARP.
            // Some third-party Vulkan drivers crash while creating the device even
            // though DX12 works, so DX12 is the safer default.
            let dx = open(Self::instance_for(wgpu::Backends::DX12), false);
            match dx {
                Ok(dx) if hard(&dx) => dx,
                dx_soft => match open(Self::instance_for(wgpu::Backends::VULKAN), false) {
                    Ok(vk) if hard(&vk) => vk,
                    vk_soft => dx_soft
                        .or(vk_soft)
                        .or_else(|_| open(Self::instance_for(wgpu::Backends::DX12), true))
                        .or_else(|_| open(Self::instance_for(wgpu::Backends::VULKAN), true))
                        .map_err(|_| "no usable Windows graphics adapter (DX12/Vulkan/WARP failed)")?,
                },
            }
        } else {
            open(Self::instance(), false).or_else(|_| open(Self::instance(), true))?
        };
        let screen = surface.map(|surface| Screen::new(&gpu, surface)).transpose()?;
        Ok((gpu, screen))
    }

    /// For pictures without a window.
    #[cfg(not(windows))]
    pub fn bare(card: crate::headless::Card, software: bool, low_power: bool) -> Result<Self, String> {
        match card {
            crate::headless::Card::Wgpu => Self::open(None, software, low_power).map(|(gpu, _)| gpu),
            crate::headless::Card::Direct3d11 => Err("there is no Direct3D here".into()),
        }
    }

    /// Whether the processor does the work of the graphics card.
    pub fn is_cpu(&self) -> bool {
        let info = self.adapter.get_info();
        info.device_type == wgpu::DeviceType::Cpu || info.name.contains("Microsoft Basic Render")
    }

    /// For bug reports.
    pub fn details(&self) -> String {
        let i = self.adapter.get_info();
        let text = format!("{}, {:?}, {:?}, driver {} {}", i.name, i.device_type, i.backend, i.driver, i.driver_info);
        text.trim_end().trim_end_matches(", driver").into()
    }

    /// Sends off what was uploaded.
    pub fn flush(&self) {
        self.queue.submit([]);
    }

    /// Until the card is done with everything. False when it is gone.
    pub fn wait(&self) -> bool {
        self.device.poll(wgpu::PollType::wait_indefinitely()).is_ok()
    }

    /// Bytes in use and bytes held.
    #[cfg(all(test, windows))]
    pub fn reserved(&self) -> Option<(u64, u64)> {
        self.device.generate_allocator_report().map(|r| (r.total_allocated_bytes, r.total_reserved_bytes))
    }

    /// Another window for the same device.
    pub fn screen(&self, window: &Arc<winit::window::Window>) -> Result<Screen, String> {
        let surface = self.instance.create_surface(window.clone()).map_err(|e| e.to_string())?;
        if !self.adapter.is_surface_supported(&surface) {
            return Err("the surface is not supported by the adapter".into());
        }
        Screen::new(self, surface)
    }
}

/// What a window shows.
pub struct Screen {
    pub surface: wgpu::Surface<'static>,
    pub config: wgpu::SurfaceConfiguration,
}

/// A picture of a window that can be drawn now.
pub struct Frame {
    texture: wgpu::SurfaceTexture,
    target: wgpu::TextureView,
}

impl Frame {
    pub fn target(&self) -> &wgpu::TextureView {
        &self.target
    }
}

impl Screen {
    fn new(gpu: &Gpu, surface: wgpu::Surface<'static>) -> Result<Self, String> {
        let caps = surface.get_capabilities(&gpu.adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| matches!(f, wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm))
            .or(caps.formats.first().copied())
            .ok_or("the surface is not supported by the adapter")?;
        let mut config =
            surface.get_default_config(&gpu.adapter, 1, 1).ok_or("the surface is not supported by the adapter")?;
        config.format = format;
        // With a third buffer the CPU prepares the next frame while the GPU finishes the current one, so
        // high-refresh displays (120/180 Hz) do not halve to 60/90 fps on minor overlap. It shows every
        // frame one refresh later, so only the Mac, where two buffers are too few, has it.
        config.desired_maximum_frame_latency = if cfg!(target_os = "macos") { 2 } else { 1 };
        Ok(Self { surface, config })
    }

    pub fn format(&self) -> wgpu::TextureFormat {
        self.config.format
    }

    /// Wait for the display before each frame.
    pub fn set_vsync(&mut self, on: bool) {
        self.config.present_mode = if on { wgpu::PresentMode::AutoVsync } else { wgpu::PresentMode::AutoNoVsync };
    }

    /// Whether what is behind the window can show through. Applies with the next [`Self::resize`].
    pub fn set_transparent(&mut self, gpu: &Gpu, on: bool) -> bool {
        // A Metal layer always takes premultiplied colors, although wgpu gives that mode another name.
        let mode = if cfg!(target_os = "macos") {
            wgpu::CompositeAlphaMode::PostMultiplied
        } else {
            wgpu::CompositeAlphaMode::PreMultiplied
        };
        let can = on && self.surface.get_capabilities(&gpu.adapter).alpha_modes.contains(&mode);
        self.config.alpha_mode = if can { mode } else { wgpu::CompositeAlphaMode::Auto };
        can
    }

    pub fn size(&self) -> (u32, u32) {
        (self.config.width, self.config.height)
    }

    /// For the trace.
    #[cfg(not(windows))]
    pub fn describe(&self) -> String {
        let c = &self.config;
        format!("{}x{} {:?} {:?} {:?}", c.width, c.height, c.format, c.alpha_mode, c.present_mode)
    }

    pub fn resize(&mut self, gpu: &Gpu, width: u32, height: u32) {
        (self.config.width, self.config.height) = (width, height);
        self.surface.configure(&gpu.device, &self.config);
    }

    /// Waits until the window takes another frame.
    pub fn acquire(&mut self, gpu: &Gpu) -> Acquired<Frame> {
        use wgpu::CurrentSurfaceTexture as C;
        let texture = match self.surface.get_current_texture() {
            C::Success(t) => t,
            C::Suboptimal(t) => {
                // Use it now, reconfigure on the next frame.
                self.config.width = 0;
                t
            }
            C::Outdated | C::Lost => {
                self.surface.configure(&gpu.device, &self.config);
                return Acquired::Again;
            }
            C::Occluded => return Acquired::Covered,
            _ => return Acquired::Later,
        };
        Acquired::Frame(Frame { target: texture.texture.create_view(&Default::default()), texture })
    }

    pub fn present(&mut self, gpu: &Gpu, frame: Frame) {
        gpu.queue.present(frame.texture);
    }
}

/// A picture without a window.
pub struct Offscreen {
    texture: wgpu::Texture,
    target: wgpu::TextureView,
}

impl Offscreen {
    const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

    pub fn format(&self) -> wgpu::TextureFormat {
        Self::FORMAT
    }

    pub fn target(&self) -> &wgpu::TextureView {
        &self.target
    }

    pub fn new(gpu: &Gpu, width: u32, height: u32) -> Self {
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("headless"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: Self::FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        Self { target: texture.create_view(&Default::default()), texture }
    }

    /// Its pixels, row by row.
    pub fn read(&self, gpu: &Gpu) -> Vec<u8> {
        let (w, h) = (self.texture.width(), self.texture.height());
        let row = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let buf = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("pixels"),
            size: (row * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            self.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(h) },
            },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        gpu.queue.submit([enc.finish()]);
        buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        gpu.wait();
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        if let Ok(view) = buf.slice(..).get_mapped_range() {
            for y in 0..h {
                let a = (y * row) as usize;
                out.extend_from_slice(&view[a..a + (w * 4) as usize]);
            }
        }
        out
    }
}

impl From<Format> for wgpu::TextureFormat {
    fn from(f: Format) -> Self {
        match f {
            Format::Rgb10a2 => Self::Rgb10a2Unorm,
            Format::Rgba8 => Self::Rgba8Unorm,
            #[cfg(windows)]
            Format::Bgrx8 => Self::Bgra8Unorm,
            Format::R8 => Self::R8Unorm,
        }
    }
}

struct Growable {
    buffer: wgpu::Buffer,
    label: &'static str,
}

impl Growable {
    fn new(device: &wgpu::Device, label: &'static str, size: u64) -> Self {
        Self { buffer: Self::make(device, label, size), label }
    }
    fn make(device: &wgpu::Device, label: &str, size: u64) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }
    /// Returns true when the buffer was reallocated.
    fn write(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, bytes: &[u8]) -> bool {
        let grown = bytes.len() as u64 > self.buffer.size();
        if grown {
            self.buffer = Self::make(device, self.label, (bytes.len() as u64).next_power_of_two());
        }
        queue.write_buffer(&self.buffer, 0, bytes);
        grown
    }
}

struct Readback {
    buffer: wgpu::Buffer,
    keys: Vec<u64>,
    /// 0 free, 1 pending, 2 ready, 3 failed
    state: Arc<AtomicU8>,
}

struct Timing {
    set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    read: wgpu::Buffer,
    state: Arc<AtomicU8>,
    period: f32,
    large: bool,
}

/// What the card measured for one window, on its way back.
pub(crate) struct Results {
    readbacks: Vec<Readback>,
    timing: Option<Timing>,
}

/// A texture with every way it is bound.
pub(crate) struct Texture {
    raw: wgpu::Texture,
    /// All of it, as a picture or a backdrop.
    whole: wgpu::BindGroup,
    /// Each level to draw on, and as the source of a filter.
    levels: Vec<(wgpu::TextureView, wgpu::BindGroup)>,
    stats: std::cell::OnceCell<wgpu::BindGroup>,
}

enum Module {
    Wgsl(wgpu::ShaderModule),
    #[cfg(glass_dxbc)]
    Native(Vec<(&'static str, wgpu::ShaderModule)>),
}

impl Module {
    fn entry(&self, name: &str) -> &wgpu::ShaderModule {
        match self {
            Self::Wgsl(m) => m,
            #[cfg(glass_dxbc)]
            Self::Native(stages) => &stages.iter().find(|(key, _)| *key == name).unwrap().1,
        }
    }

    #[cfg(glass_dxbc)]
    fn binary(device: &wgpu::Device, name: &'static str, bytes: &'static [u8]) -> wgpu::ShaderModule {
        let entry = wgpu::PassthroughShaderEntryPoint { name: name.into(), workgroup_size: (1, 1, 1) };
        // SAFETY: only build.rs output from our validated WGSL. The pinned
        // DX12 HAL consumes a single stage's DXBC container in its dxil slot.
        // Register allocation must stay in sync with Renderer::new.
        unsafe {
            device.create_shader_module_passthrough(wgpu::ShaderModuleDescriptorPassthrough {
                label: Some(name),
                entry_points: vec![entry].into(),
                dxil: Some(bytes.into()),
                ..Default::default()
            })
        }
    }
}

macro_rules! shader {
    ($device:expr, $label:literal, $src:expr, $($name:literal),+) => {{
        #[cfg(test)]
        let start = std::time::Instant::now();
        let wgsl = || Module::Wgsl($device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some($label), source: wgpu::ShaderSource::Wgsl($src.into()),
        }));
        #[cfg(glass_dxbc)]
        let module = if $device.features().contains(wgpu::Features::PASSTHROUGH_SHADERS) {
            Module::Native(vec![$(($name, Module::binary($device, $name,
                include_bytes!(concat!(env!("OUT_DIR"), "/", $label, "-", $name, ".dxbc"))))),+])
        } else { wgsl() };
        #[cfg(not(glass_dxbc))]
        let module = wgsl();
        #[cfg(test)]
        profile(concat!("module_", $label), start);
        module
    }};
}

struct Shaders {
    shape: Module,
    glass: Module,
    blur: Module,
}

impl Shaders {
    fn new(device: &wgpu::Device) -> Self {
        let common = include_str!("common.wgsl");
        Self {
            shape: shader!(device, "shape", format!("{common}\n{}", include_str!("shape.wgsl")), "vs", "fs"),
            glass: shader!(
                device,
                "glass",
                format!("{common}\n{}", include_str!("glass.wgsl")),
                "vs",
                "fs",
                "vs_half",
                "fs_half"
            ),
            blur: shader!(device, "blur", include_str!("blur.wgsl"), "vs", "fs", "copy", "present"),
        }
    }
}

fn pipe_layout(device: &wgpu::Device, groups: &[&wgpu::BindGroupLayout]) -> wgpu::PipelineLayout {
    device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &groups.iter().map(|g| Some(*g)).collect::<Vec<_>>(),
        immediate_size: 0,
    })
}

#[allow(clippy::too_many_arguments)]
fn pipe(
    device: &wgpu::Device,
    label: &str,
    layout: &wgpu::PipelineLayout,
    m: &Module,
    (vs, fs): (&str, &str),
    topology: wgpu::PrimitiveTopology,
    format: wgpu::TextureFormat,
    blend: Option<wgpu::BlendState>,
) -> wgpu::RenderPipeline {
    #[cfg(test)]
    let start = std::time::Instant::now();
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: m.entry(vs),
            entry_point: Some(vs),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState { topology, ..Default::default() },
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: m.entry(fs),
            entry_point: Some(fs),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend,
                // What is opaque stays so when more is painted on it.
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    });
    #[cfg(test)]
    profile(label, start);
    pipeline
}

/// The pipelines that draw into the scene, whose format they have: shapes, the clear color, glass, blur
/// and the copy of what lies still. `layouts` are those of shapes, glass and blur.
fn scene_pipes(
    device: &wgpu::Device,
    s: &Shaders,
    [shape, glass, blur]: &[wgpu::PipelineLayout; 3],
    format: wgpu::TextureFormat,
) -> [wgpu::RenderPipeline; 5] {
    use wgpu::PrimitiveTopology::{TriangleList, TriangleStrip};
    let over = Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);
    let solids = || {
        [
            pipe(device, "shape", shape, &s.shape, ("vs", "fs"), TriangleStrip, format, over),
            pipe(device, "clear", shape, &s.shape, ("vs", "fs"), TriangleStrip, format, None),
        ]
    };
    let lens = || pipe(device, "glass", glass, &s.glass, ("vs", "fs"), TriangleStrip, format, over);
    let filters = || {
        [
            pipe(device, "blur", blur, &s.blur, ("vs", "fs"), TriangleList, format, None),
            pipe(device, "bed", blur, &s.blur, ("vs", "copy"), TriangleList, format, None),
        ]
    };
    #[cfg(windows)]
    if std::env::var_os("GLASS_SERIAL").is_none() {
        return std::thread::scope(|scope| {
            let a = scope.spawn(solids);
            let b = scope.spawn(lens);
            let [blur, bed] = filters();
            let [shape, clear] = a.join().unwrap();
            [shape, clear, b.join().unwrap(), blur, bed]
        });
    }
    let [a, b] = solids();
    let c = lens();
    let [d, e] = filters();
    [a, b, c, d, e]
}

fn window_queries(device: &wgpu::Device, queue: &wgpu::Queue) -> (Vec<Readback>, Option<Timing>) {
    use wgpu::BufferUsages as U;
    let window_buffer = |label, size, usage| {
        device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false })
    };
    let readbacks = (0..3)
        .map(|_| Readback {
            buffer: window_buffer("stats readback", MAX_PROBES * 8, U::COPY_DST | U::MAP_READ),
            keys: Vec::new(),
            state: Arc::new(AtomicU8::new(0)),
        })
        .collect();

    let timing = device.features().contains(wgpu::Features::TIMESTAMP_QUERY).then(|| Timing {
        set: device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("timing"),
            ty: wgpu::QueryType::Timestamp,
            count: 2,
        }),
        resolve: window_buffer("timing", 16, U::QUERY_RESOLVE | U::COPY_SRC),
        read: window_buffer("timing read", 16, U::COPY_DST | U::MAP_READ),
        state: Arc::new(AtomicU8::new(0)),
        period: queue.get_timestamp_period(),
        large: false,
    });

    (readbacks, timing)
}

pub(crate) struct Web {
    device: wgpu::Device,
    queue: wgpu::Queue,
    shape_pipe: wgpu::RenderPipeline,
    clear_pipe: wgpu::RenderPipeline,
    glass_pipe: wgpu::RenderPipeline,
    half_pipe: wgpu::RenderPipeline,
    blur_pipe: wgpu::RenderPipeline,
    bed_pipe: wgpu::RenderPipeline,
    video_pipe: wgpu::RenderPipeline,
    present_pipe: wgpu::RenderPipeline,
    stats_pipe: wgpu::ComputePipeline,
    shape_layout: wgpu::BindGroupLayout,
    glass_layout: wgpu::BindGroupLayout,
    atlas_layout: wgpu::BindGroupLayout,
    image_layout: wgpu::BindGroupLayout,
    blur_layout: wgpu::BindGroupLayout,
    stats_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    globals: wgpu::Buffer,
    masks: Growable,
    shapes: Growable,
    glasses: Growable,
    gshapes: Growable,
    probes: wgpu::Buffer,
    stats: wgpu::Buffer,
    infos: wgpu::Buffer,
    shape_group: wgpu::BindGroup,
    glass_group: wgpu::BindGroup,
    atlas_group: Option<wgpu::BindGroup>,
    /// Buffers that moved since the groups were made.
    stale: bool,
    enc: Option<wgpu::CommandEncoder>,
    pass: Option<wgpu::RenderPass<'static>>,
    clock: Option<wgpu::QuerySet>,
}

impl Web {
    fn group4(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        globals: &wgpu::Buffer,
        masks: &Growable,
        sampler: &wgpu::Sampler,
        rest: &[&Growable],
    ) -> wgpu::BindGroup {
        let mut entries = vec![
            wgpu::BindGroupEntry { binding: 0, resource: globals.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: masks.buffer.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(sampler) },
        ];
        for (i, b) in rest.iter().enumerate() {
            entries.push(wgpu::BindGroupEntry { binding: 3 + i as u32, resource: b.buffer.as_entire_binding() });
        }
        device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout, entries: &entries })
    }

    fn encoder(&mut self) -> &mut wgpu::CommandEncoder {
        self.pass = None;
        self.enc.as_mut().expect("inside a frame")
    }

    fn drawing(&mut self) -> &mut wgpu::RenderPass<'static> {
        self.pass.as_mut().expect("inside a pass")
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn set_scene_format(&mut self, format: Format) {
        let layouts = [
            pipe_layout(&self.device, &[&self.shape_layout, &self.atlas_layout, &self.image_layout]),
            pipe_layout(&self.device, &[&self.glass_layout, &self.image_layout]),
            pipe_layout(&self.device, &[&self.blur_layout]),
        ];
        [self.shape_pipe, self.clear_pipe, self.glass_pipe, self.blur_pipe, self.bed_pipe] =
            scene_pipes(&self.device, &Shaders::new(&self.device), &layouts, format.into());
    }
}

impl Backend for Web {
    type Gpu = Gpu;
    type Output = wgpu::TextureFormat;
    type Target = wgpu::TextureView;
    type Texture = Texture;
    type Results = Results;

    fn new(gpu: &Gpu, output: wgpu::TextureFormat, scene: Format) -> Result<Self, String> {
        let device = gpu.device.clone();
        let queue = gpu.queue.clone();

        let shaders = Shaders::new(&device);
        let stats_mod = shader!(&device, "stats", include_str!("stats.wgsl"), "main");

        let vf = wgpu::ShaderStages::VERTEX_FRAGMENT;
        let fr = wgpu::ShaderStages::FRAGMENT;
        let cs = wgpu::ShaderStages::COMPUTE;
        let uniform = |binding, vis, dynamic| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: vis,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: dynamic,
                min_binding_size: None,
            },
            count: None,
        };
        let storage = |binding, vis, read_only| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: vis,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let texture = |binding, vis| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: vis,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let sampler_entry = |binding, vis| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: vis,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        };
        let layout = |label: &str, entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(label), entries })
        };
        let shape_layout =
            layout("shape", &[uniform(0, vf, false), storage(1, vf, true), sampler_entry(2, fr), storage(3, vf, true)]);
        let glass_layout = layout(
            "glass",
            &[
                uniform(0, vf, false),
                storage(1, vf, true),
                sampler_entry(2, fr),
                storage(3, vf, true),
                storage(4, vf, true),
            ],
        );
        let atlas_layout = layout("atlas", &[texture(0, fr), texture(1, fr)]);
        let image_layout = layout("image", &[texture(0, fr)]);
        let blur_layout = layout("blur", &[texture(0, fr), sampler_entry(1, fr)]);
        let stats_layout = layout(
            "stats",
            &[storage(0, cs, true), storage(1, cs, false), texture(2, cs), sampler_entry(3, cs), uniform(4, cs, true)],
        );

        let layouts = [
            pipe_layout(&device, &[&shape_layout, &atlas_layout, &image_layout]),
            pipe_layout(&device, &[&glass_layout, &image_layout]),
            pipe_layout(&device, &[&blur_layout]),
        ];
        let [shape_pipe, clear_pipe, glass_pipe, blur_pipe, bed_pipe] =
            scene_pipes(&device, &shaders, &layouts, scene.into());
        use wgpu::PrimitiveTopology::{TriangleList, TriangleStrip};
        let half_pipe = pipe(
            &device,
            "glass half",
            &layouts[1],
            &shaders.glass,
            ("vs_half", "fs_half"),
            TriangleStrip,
            super::HALF_FORMAT.into(),
            None,
        );
        let video_pipe = pipe(
            &device,
            "video mips",
            &layouts[2],
            &shaders.blur,
            ("vs", "fs"),
            TriangleList,
            wgpu::TextureFormat::Rgba8Unorm,
            None,
        );
        let present_pipe =
            pipe(&device, "present", &layouts[2], &shaders.blur, ("vs", "present"), TriangleList, output, None);
        #[cfg(test)]
        let started = std::time::Instant::now();
        let stats_pipe = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("stats"),
            layout: Some(&pipe_layout(&device, &[&stats_layout])),
            module: stats_mod.entry("main"),
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        #[cfg(test)]
        profile("stats", started);
        #[cfg(all(test, windows))]
        if std::env::var_os("GLASS_SAMPLE").is_some() {
            gpu.wait();
            crate::app::memory_probe::sample("pipelines", gpu.reserved());
        }
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("linear"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });

        let buffer = |label, size, usage| {
            device.create_buffer(&wgpu::BufferDescriptor { label: Some(label), size, usage, mapped_at_creation: false })
        };
        use wgpu::BufferUsages as U;
        let globals = buffer("globals", std::mem::size_of::<super::Globals>() as u64, U::UNIFORM | U::COPY_DST);
        let shapes = Growable::new(&device, "shapes", 2048 * std::mem::size_of::<ShapeInst>() as u64);
        let glasses = Growable::new(&device, "glasses", 128 * std::mem::size_of::<GlassInst>() as u64);
        let gshapes = Growable::new(&device, "gshapes", 256 * std::mem::size_of::<GShapeInst>() as u64);
        let masks = Growable::new(&device, "masks", 64 * std::mem::size_of::<MaskInst>() as u64);
        let probes = buffer("probes", MAX_PROBES * 16, U::STORAGE | U::COPY_DST);
        let stats = buffer("stats", MAX_PROBES * 8, U::STORAGE | U::COPY_SRC);
        let infos = buffer("infos", MAX_PASSES * INFO_STRIDE, U::UNIFORM | U::COPY_DST);
        let shape_group = Self::group4(&device, &shape_layout, &globals, &masks, &sampler, &[&shapes]);
        let glass_group = Self::group4(&device, &glass_layout, &globals, &masks, &sampler, &[&glasses, &gshapes]);

        Ok(Self {
            device,
            queue,
            shape_pipe,
            clear_pipe,
            glass_pipe,
            half_pipe,
            blur_pipe,
            bed_pipe,
            video_pipe,
            present_pipe,
            stats_pipe,
            shape_layout,
            glass_layout,
            atlas_layout,
            image_layout,
            blur_layout,
            stats_layout,
            sampler,
            globals,
            masks,
            shapes,
            glasses,
            gshapes,
            probes,
            stats,
            infos,
            shape_group,
            glass_group,
            atlas_group: None,
            stale: false,
            enc: None,
            pass: None,
            clock: None,
        })
    }

    fn results(&self) -> Results {
        let (readbacks, timing) = window_queries(&self.device, &self.queue);
        Results { readbacks, timing }
    }

    fn texture(
        &self,
        label: &'static str,
        (width, height): (u32, u32),
        levels: u32,
        format: Format,
        role: Role,
    ) -> Texture {
        use wgpu::TextureUsages as U;
        let usage = match role {
            Role::Picture => U::TEXTURE_BINDING | U::COPY_DST | U::COPY_SRC,
            Role::Stream | Role::Layer => U::TEXTURE_BINDING | U::COPY_DST | U::COPY_SRC | U::RENDER_ATTACHMENT,
        };
        let raw = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: format.into(),
            usage,
            view_formats: &[],
        });
        let whole = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(label),
            layout: &self.image_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&raw.create_view(&Default::default())),
            }],
        });
        let level = |i| {
            let view = raw.create_view(&wgpu::TextureViewDescriptor {
                base_mip_level: i,
                mip_level_count: Some(1),
                ..Default::default()
            });
            let source = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &self.blur_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                ],
            });
            (view, source)
        };
        let levels = if role == Role::Picture { Vec::new() } else { (0..levels).map(level).collect() };
        Texture { raw, whole, levels, stats: Default::default() }
    }

    fn write(&self, t: &Texture, level: u32, (x, y): (u32, u32), (width, height): (u32, u32), data: &[u8]) {
        let texel = t.raw.format().block_copy_size(None).unwrap_or(4);
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &t.raw,
                mip_level: level,
                origin: wgpu::Origin3d { x, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            data,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(width * texel), rows_per_image: Some(height) },
            wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        );
    }

    /// There is no device to decode with, see [`crate::Context::graphics_device`].
    #[cfg(windows)]
    fn take(&self, _: &Texture, _: (u32, u32), _: &crate::context::VideoSurface) {}

    fn atlases(&mut self, glyphs: &Texture, sprites: &Texture) {
        let view = |t: &Texture| t.raw.create_view(&Default::default());
        self.atlas_group = Some(self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("atlas"),
            layout: &self.atlas_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view(glyphs)) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&view(sprites)) },
            ],
        }));
    }

    fn fill(&mut self, slot: Slot, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        let (d, q) = (&self.device, &self.queue);
        self.stale |= match slot {
            Slot::Masks => self.masks.write(d, q, bytes),
            Slot::Shapes => self.shapes.write(d, q, bytes),
            Slot::Glasses => self.glasses.write(d, q, bytes),
            Slot::GShapes => self.gshapes.write(d, q, bytes),
            Slot::Globals | Slot::Probes | Slot::Infos => {
                let buffer = match slot {
                    Slot::Globals => &self.globals,
                    Slot::Probes => &self.probes,
                    _ => &self.infos,
                };
                q.write_buffer(buffer, 0, bytes);
                false
            }
        };
    }

    fn begin(&mut self, results: Option<&Results>) -> bool {
        if std::mem::take(&mut self.stale) {
            let make = |layout, rest: &[&Growable]| {
                Self::group4(&self.device, layout, &self.globals, &self.masks, &self.sampler, rest)
            };
            (self.shape_group, self.glass_group) =
                (make(&self.shape_layout, &[&self.shapes]), make(&self.glass_layout, &[&self.glasses, &self.gshapes]));
        }
        let timing = results.and_then(|r| r.timing.as_ref());
        self.clock = timing.filter(|t| t.state.load(Ordering::Acquire) == 0).map(|t| t.set.clone());
        self.enc = Some(self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame") }));
        self.clock.is_some()
    }

    fn copy(&mut self, from: &Texture, to: &Texture, (x, y): (u32, u32), (width, height): (u32, u32)) {
        let origin = wgpu::Origin3d { x, y, z: 0 };
        let at =
            |texture| wgpu::TexelCopyTextureInfo { texture, mip_level: 0, origin, aspect: wgpu::TextureAspect::All };
        self.encoder().copy_texture_to_texture(
            at(&from.raw),
            at(&to.raw),
            wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        );
    }

    fn pass(
        &mut self,
        label: &'static str,
        onto: Onto<'_, Self>,
        clear: Option<[f64; 4]>,
        (starts, ends): (bool, bool),
    ) {
        let clock = self.clock.clone().filter(|_| starts || ends);
        let view = match onto {
            Onto::Level(t, level) => &t.levels[level as usize].0,
            Onto::Window(view) => view,
        };
        let load = clear.map_or(wgpu::LoadOp::Load, |[r, g, b, a]| wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a }));
        let pass = self
            .encoder()
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(label),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
                })],
                timestamp_writes: clock.as_ref().map(|query_set| wgpu::RenderPassTimestampWrites {
                    query_set,
                    beginning_of_pass_write_index: starts.then_some(0),
                    end_of_pass_write_index: ends.then_some(1),
                }),
                ..Default::default()
            })
            .forget_lifetime();
        self.pass = Some(pass);
    }

    fn cut(&mut self, x: u32, y: u32, w: u32, h: u32) {
        self.drawing().set_scissor_rect(x, y, w, h);
    }

    fn shapes(&mut self, clear: bool) {
        let pass = self.pass.as_mut().expect("inside a pass");
        pass.set_pipeline(if clear { &self.clear_pipe } else { &self.shape_pipe });
        pass.set_bind_group(0, &self.shape_group, &[]);
        pass.set_bind_group(1, &self.atlas_group, &[]);
    }

    fn picture(&mut self, t: &Texture) {
        self.drawing().set_bind_group(2, &t.whole, &[]);
    }

    fn glass(&mut self, half: bool, backdrop: &Texture) {
        let pass = self.pass.as_mut().expect("inside a pass");
        pass.set_pipeline(if half { &self.half_pipe } else { &self.glass_pipe });
        pass.set_bind_group(0, &self.glass_group, &[]);
        pass.set_bind_group(1, &backdrop.whole, &[]);
    }

    fn filter(&mut self, filter: Filter, from: &Texture, level: u32) {
        let pass = self.pass.as_mut().expect("inside a pass");
        pass.set_pipeline(match filter {
            Filter::Blur => &self.blur_pipe,
            Filter::Video => &self.video_pipe,
            Filter::Bed => &self.bed_pipe,
            Filter::Present => &self.present_pipe,
        });
        pass.set_bind_group(0, &from.levels[level as usize].1, &[]);
    }

    fn draw(&mut self, vertices: u32, instances: Range<u32>) {
        self.drawing().draw(0..vertices, instances);
    }

    fn measure(&mut self, backdrop: &Texture, pass: usize, probes: u32) {
        let group = backdrop.stats.get_or_init(|| {
            let full = backdrop.raw.create_view(&Default::default());
            self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("stats"),
                layout: &self.stats_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: self.probes.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: self.stats.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&full) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer: &self.infos,
                            offset: 0,
                            size: std::num::NonZeroU64::new(std::mem::size_of::<StatInfo>() as u64),
                        }),
                    },
                ],
            })
        });
        self.pass = None;
        let mut cp = self.enc.as_mut().expect("inside a frame").begin_compute_pass(&Default::default());
        cp.set_pipeline(&self.stats_pipe);
        cp.set_bind_group(0, group, &[(pass as u64 * INFO_STRIDE) as u32]);
        cp.dispatch_workgroups(probes, 1, 1);
    }

    fn end(&mut self, results: Option<&mut Results>, keys: &mut dyn ExactSizeIterator<Item = u64>, large: bool) {
        self.pass = None;
        let mut enc = self.enc.take().expect("inside a frame");
        let Some(results) = results else {
            self.queue.submit([enc.finish()]);
            return;
        };
        let timed = self.clock.take().is_some();
        if let Some(tm) = results.timing.as_ref().filter(|_| timed) {
            enc.resolve_query_set(&tm.set, 0..2, &tm.resolve, 0);
            enc.copy_buffer_to_buffer(&tm.resolve, 0, &tm.read, 0, 16);
        }
        let probes = keys.len();
        let free = |r: &&mut Readback| r.state.load(Ordering::Acquire) == 0;
        let slot = results.readbacks.iter_mut().find(free).filter(|_| probes > 0);
        if let Some(r) = &slot {
            enc.copy_buffer_to_buffer(&self.stats, 0, &r.buffer, 0, probes as u64 * 8);
        }
        self.queue.submit([enc.finish()]);

        let arm = |buffer: &wgpu::Buffer, state: &Arc<AtomicU8>| {
            state.store(1, Ordering::Release);
            let s = state.clone();
            buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
                s.store(if r.is_ok() { 2 } else { 3 }, Ordering::Release);
            });
        };
        if let Some(r) = slot {
            r.keys.clear();
            r.keys.extend(keys);
            arm(&r.buffer, &r.state);
        }
        if let Some(tm) = results.timing.as_mut().filter(|_| timed) {
            tm.large = large;
            arm(&tm.read, &tm.state);
        }
    }

    fn poll(&mut self, results: &mut Results, out: &mut Vec<(u64, f32, f32)>) -> Option<(f32, bool)> {
        let _ = self.device.poll(wgpu::PollType::Poll);
        for r in &mut results.readbacks {
            match r.state.load(Ordering::Acquire) {
                2 => {
                    if let Ok(view) = r.buffer.slice(..).get_mapped_range() {
                        let v: &[[f32; 2]] = bytemuck::cast_slice(&view);
                        out.extend(r.keys.iter().zip(v).map(|(k, s)| (*k, s[0], s[1])));
                    }
                    r.buffer.unmap();
                    r.state.store(0, Ordering::Release);
                }
                3 => r.state.store(0, Ordering::Release),
                _ => {}
            }
        }
        let t = results.timing.as_ref().filter(|t| t.state.load(Ordering::Acquire) == 2)?;
        let mut ms = None;
        if let Ok(view) = t.read.slice(..).get_mapped_range() {
            let v: &[u64] = bytemuck::cast_slice(&view);
            ms = Some(v[1].saturating_sub(v[0]) as f32 * t.period / 1e6);
        }
        t.read.unmap();
        t.state.store(0, Ordering::Release);
        ms.map(|ms| (ms, t.large))
    }

    fn pending(results: &Results) -> bool {
        results.readbacks.iter().any(|r| r.state.load(Ordering::Acquire) != 0)
    }

    fn rest(&mut self) {
        // Textures go once the card is done with them, which is looked up here.
        self.queue.submit([]);
        let _ = self.device.poll(wgpu::PollType::Poll);
    }

    fn reserved(&self) -> Option<(u64, u64)> {
        self.device.generate_allocator_report().map(|r| (r.total_allocated_bytes, r.total_reserved_bytes))
    }

    #[cfg(test)]
    fn key(t: &Texture) -> u64 {
        use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
        BuildHasherDefault::<DefaultHasher>::default().hash_one(&t.raw)
    }
}

#[test]
#[ignore = "requires a graphics adapter"]
fn a_gone_device_is_noticed() {
    let (gpu, _) = Gpu::open(None, false, false).expect("a GPU");
    assert!(!gpu.lost());
    gpu.device.destroy();
    let _ = gpu.device.poll(wgpu::PollType::Poll);
    assert!(gpu.lost());
}
