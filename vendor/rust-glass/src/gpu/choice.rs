//! What draws on Windows: Direct3D 11, or wgpu where that cannot be had, or nothing and the processor paints.
//!
//! wgpu is opened only when Direct3D 11 failed. `RUST_GLASS_BACKEND=wgpu` asks for it from the start, to compare them.

use std::sync::Arc;

use winit::window::Window;

#[cfg(glass_wgpu)]
use super::web;
use super::{Acquired, Cache, Engine, FrameStats, GraphicsMemory, d3d11};
use crate::context::ImageUpload;
use crate::headless::Card;
use crate::paint::{DrawData, ImageId};
use crate::text::TextEngine;

#[derive(Clone)]
pub enum Gpu {
    D3d11(d3d11::Gpu),
    #[cfg(glass_wgpu)]
    Web(web::Gpu),
    Cpu,
}

/// The same expression for either card, and another without one.
macro_rules! on {
    ($self:expr, $of:ident, $g:ident => $e:expr, _ => $cpu:expr) => {
        match $self {
            $of::D3d11($g) => $e,
            #[cfg(glass_wgpu)]
            $of::Web($g) => $e,
            $of::Cpu { .. } => $cpu,
        }
    };
    ($self:expr, $of:ident, $g:ident => $e:expr) => {
        match $self {
            $of::D3d11($g) => $e,
            #[cfg(glass_wgpu)]
            $of::Web($g) => $e,
        }
    };
}

impl Gpu {
    /// Opens the graphics card, and what `window` shows. Without a card that does the work itself the processor paints,
    /// for which nothing is opened.
    pub fn open(
        window: Option<&Arc<Window>>,
        software: bool,
        low_power: bool,
    ) -> Result<(Self, Option<Screen>), String> {
        Self::open_with(window, software, low_power, true)
    }

    /// The same, and without `direct3d11` as if that could not be had.
    pub fn open_with(
        window: Option<&Arc<Window>>,
        software: bool,
        low_power: bool,
        direct3d11: bool,
    ) -> Result<(Self, Option<Screen>), String> {
        let asked = std::env::var("RUST_GLASS_BACKEND").unwrap_or_default();
        if direct3d11 && !software && !(cfg!(glass_wgpu) && asked == "wgpu") {
            let opened = d3d11::Gpu::open(false, low_power).and_then(|gpu| {
                if gpu.is_cpu() {
                    return Err(format!("{} is no graphics card", gpu.describe()));
                }
                let screen = window.map(|w| gpu.screen(w)).transpose()?;
                Ok((Self::D3d11(gpu), screen.map(Screen::D3d11)))
            });
            match opened {
                Ok(opened) => return Ok(opened),
                Err(e) => log::warn!("{e}"),
            }
        }
        #[cfg(glass_wgpu)]
        if !software {
            match web::Gpu::open(window, false, low_power) {
                Ok((gpu, screen)) if !gpu.is_cpu() => return Ok((Self::Web(gpu), screen.map(Screen::Web))),
                Ok(_) => {}
                Err(e) => log::warn!("{e}"),
            }
        }
        Ok((Self::Cpu, window.map(|_| Screen::Cpu { size: (0, 0) })))
    }

    /// For pictures without a window. With `software` the driver uses the processor.
    pub fn bare(card: Card, software: bool, low_power: bool) -> Result<Self, String> {
        match card {
            #[cfg(glass_wgpu)]
            Card::Wgpu => web::Gpu::open(None, software, low_power).map(|(gpu, _)| Self::Web(gpu)),
            #[cfg(not(glass_wgpu))]
            Card::Wgpu => Err("built without wgpu".into()),
            Card::Direct3d11 => d3d11::Gpu::open(software, low_power).map(Self::D3d11),
        }
    }

    pub fn device(&self) -> Option<windows::Win32::Graphics::Direct3D11::ID3D11Device> {
        match self {
            Self::D3d11(g) => Some(g.device()),
            _ => None,
        }
    }

    pub fn is_cpu(&self) -> bool {
        on!(self, Gpu, g => g.is_cpu(), _ => true)
    }

    /// Whether a device that was given back is there again in a fraction of a second. wgpu takes a whole one.
    pub fn returns_quickly(&self) -> bool {
        matches!(self, Self::D3d11(_))
    }

    pub fn lost(&self) -> bool {
        on!(self, Gpu, g => g.lost(), _ => false)
    }

    pub fn describe(&self) -> String {
        on!(self, Gpu, g => g.describe(), _ => "the processor".into())
    }

    pub fn details(&self) -> String {
        on!(self, Gpu, g => g.details(), _ => "the processor, without a graphics card".into())
    }

    pub fn flush(&self) {
        on!(self, Gpu, g => g.flush(), _ => {})
    }

    pub fn wait(&self) -> bool {
        on!(self, Gpu, g => g.wait(), _ => true)
    }

    #[cfg(test)]
    pub fn reserved(&self) -> Option<(u64, u64)> {
        on!(self, Gpu, g => g.reserved(), _ => None)
    }

    pub fn screen(&self, window: &Arc<Window>) -> Result<Screen, String> {
        match self {
            Self::D3d11(g) => g.screen(window).map(Screen::D3d11),
            #[cfg(glass_wgpu)]
            Self::Web(g) => g.screen(window).map(Screen::Web),
            Self::Cpu => Ok(Screen::Cpu { size: (0, 0) }),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Output {
    D3d11(d3d11::Output),
    #[cfg(glass_wgpu)]
    Web(wgpu::TextureFormat),
    Cpu,
}

pub enum Screen {
    D3d11(d3d11::Screen),
    #[cfg(glass_wgpu)]
    Web(web::Screen),
    Cpu {
        size: (u32, u32),
    },
}

pub enum Frame {
    D3d11(d3d11::Frame),
    #[cfg(glass_wgpu)]
    Web(web::Frame),
}

pub enum Target<'a> {
    D3d11(&'a d3d11::Target),
    #[cfg(glass_wgpu)]
    Web(&'a wgpu::TextureView),
}

impl Frame {
    pub fn target(&self) -> Target<'_> {
        match self {
            Self::D3d11(f) => Target::D3d11(f.target()),
            #[cfg(glass_wgpu)]
            Self::Web(f) => Target::Web(f.target()),
        }
    }
}

/// Windows, frames and renderers are made by one card and stay with it.
const MIXED: &str = "parts of two cards";

impl Screen {
    pub fn format(&self) -> Output {
        match self {
            Self::D3d11(s) => Output::D3d11(s.format()),
            #[cfg(glass_wgpu)]
            Self::Web(s) => Output::Web(s.format()),
            Self::Cpu { .. } => Output::Cpu,
        }
    }

    /// Whether frames can be shown, after the first [`Self::resize`].
    pub fn works(&self) -> bool {
        match self {
            Self::D3d11(s) => s.works(),
            _ => true,
        }
    }

    pub fn set_vsync(&mut self, on: bool) {
        on!(self, Screen, s => s.set_vsync(on), _ => {})
    }

    pub fn set_transparent(&mut self, gpu: &Gpu, on: bool) -> bool {
        match (self, gpu) {
            (Self::D3d11(s), _) => s.set_transparent(on),
            #[cfg(glass_wgpu)]
            (Self::Web(s), Gpu::Web(g)) => s.set_transparent(g, on),
            _ => false,
        }
    }

    pub fn size(&self) -> (u32, u32) {
        match self {
            Self::Cpu { size } => *size,
            Self::D3d11(s) => s.size(),
            #[cfg(glass_wgpu)]
            Self::Web(s) => s.size(),
        }
    }

    pub fn resize(&mut self, gpu: &Gpu, width: u32, height: u32) {
        match (self, gpu) {
            (Self::D3d11(s), Gpu::D3d11(g)) => s.resize(g, width, height),
            #[cfg(glass_wgpu)]
            (Self::Web(s), Gpu::Web(g)) => s.resize(g, width, height),
            (Self::Cpu { size }, _) => *size = (width, height),
            #[allow(unreachable_patterns)]
            _ => unreachable!("{MIXED}"),
        }
    }

    pub fn acquire(&mut self, gpu: &Gpu) -> Acquired<Frame> {
        match (self, gpu) {
            (Self::D3d11(s), Gpu::D3d11(g)) => s.acquire(g).map(Frame::D3d11),
            #[cfg(glass_wgpu)]
            (Self::Web(s), Gpu::Web(g)) => s.acquire(g).map(Frame::Web),
            _ => Acquired::Later,
        }
    }

    pub fn present(&mut self, gpu: &Gpu, frame: Frame) {
        match (self, gpu, frame) {
            (Self::D3d11(s), Gpu::D3d11(g), Frame::D3d11(f)) => s.present(g, f),
            #[cfg(glass_wgpu)]
            (Self::Web(s), Gpu::Web(g), Frame::Web(f)) => s.present(g, f),
            _ => unreachable!("{MIXED}"),
        }
    }
}

/// A picture without a window.
pub enum Offscreen {
    D3d11(d3d11::Offscreen),
    #[cfg(glass_wgpu)]
    Web(web::Offscreen),
}

impl Offscreen {
    pub fn new(gpu: &Gpu, width: u32, height: u32) -> Self {
        match gpu {
            Gpu::D3d11(g) => Self::D3d11(d3d11::Offscreen::new(g, width, height)),
            #[cfg(glass_wgpu)]
            Gpu::Web(g) => Self::Web(web::Offscreen::new(g, width, height)),
            Gpu::Cpu => unreachable!("{MIXED}"),
        }
    }

    pub fn format(&self) -> Output {
        match self {
            Self::D3d11(o) => Output::D3d11(o.format()),
            #[cfg(glass_wgpu)]
            Self::Web(o) => Output::Web(o.format()),
        }
    }

    pub fn target(&self) -> Target<'_> {
        match self {
            Self::D3d11(o) => Target::D3d11(o.target()),
            #[cfg(glass_wgpu)]
            Self::Web(o) => Target::Web(o.target()),
        }
    }

    pub fn read(&self, gpu: &Gpu) -> Vec<u8> {
        match (self, gpu) {
            (Self::D3d11(o), Gpu::D3d11(g)) => o.read(g),
            #[cfg(glass_wgpu)]
            (Self::Web(o), Gpu::Web(g)) => o.read(g),
            _ => unreachable!("{MIXED}"),
        }
    }
}

/// What the program draws with.
pub enum Renderer {
    D3d11(Box<Engine<d3d11::Dx11>>),
    #[cfg(glass_wgpu)]
    Web(Box<Engine<web::Web>>),
}

/// What belongs to one of several windows.
pub enum WindowCache {
    D3d11(Box<Cache<d3d11::Dx11>>),
    #[cfg(glass_wgpu)]
    Web(Box<Cache<web::Web>>),
}

impl Renderer {
    pub fn new(gpu: &Gpu, output: Output, see_through: bool) -> Result<Self, String> {
        match (gpu, output) {
            (Gpu::D3d11(g), Output::D3d11(o)) => Ok(Self::D3d11(Box::new(Engine::new(g, o, see_through)?))),
            #[cfg(glass_wgpu)]
            (Gpu::Web(g), Output::Web(o)) => Ok(Self::Web(Box::new(Engine::new(g, o, see_through)?))),
            _ => Err(MIXED.into()),
        }
    }

    pub fn window_cache(&self) -> WindowCache {
        match self {
            Self::D3d11(r) => WindowCache::D3d11(Box::new(r.window_cache())),
            #[cfg(glass_wgpu)]
            Self::Web(r) => WindowCache::Web(Box::new(r.window_cache())),
        }
    }

    pub fn switch_window(&mut self, other: &mut WindowCache) {
        match (self, other) {
            (Self::D3d11(r), WindowCache::D3d11(c)) => r.switch_window(c),
            #[cfg(glass_wgpu)]
            (Self::Web(r), WindowCache::Web(c)) => r.switch_window(c),
            #[cfg(glass_wgpu)]
            _ => unreachable!("{MIXED}"),
        }
    }

    pub fn render(&mut self, data: &DrawData, target: Target<'_>, w: u32, h: u32) {
        match (self, target) {
            (Self::D3d11(r), Target::D3d11(t)) => r.render(data, t, w, h),
            #[cfg(glass_wgpu)]
            (Self::Web(r), Target::Web(t)) => r.render(data, t, w, h),
            #[cfg(glass_wgpu)]
            _ => unreachable!("{MIXED}"),
        }
    }

    pub fn stats(&mut self) -> &mut FrameStats {
        on!(self, Renderer, r => &mut r.frame_stats)
    }

    pub fn set_corner(&mut self, pixels: f32) {
        on!(self, Renderer, r => r.corner = pixels)
    }

    pub fn memory(&self, adapter: String) -> GraphicsMemory {
        on!(self, Renderer, r => r.memory(adapter))
    }

    pub fn upload_image(&mut self, u: ImageUpload) {
        on!(self, Renderer, r => r.upload_image(u))
    }

    pub fn remove_image(&mut self, id: ImageId) {
        on!(self, Renderer, r => r.remove_image(id))
    }

    pub fn upload_atlas(&mut self, text: &mut TextEngine) {
        on!(self, Renderer, r => r.upload_atlas(text))
    }

    pub fn rest(&mut self) {
        on!(self, Renderer, r => r.rest())
    }

    pub fn poll_stats(&mut self) -> &[(u64, f32, f32)] {
        on!(self, Renderer, r => r.poll_stats())
    }

    pub fn stats_pending(&self) -> bool {
        on!(self, Renderer, r => r.stats_pending())
    }

    pub fn set_full_redraw(&mut self, on: bool) {
        on!(self, Renderer, r => r.set_full_redraw(on))
    }

    pub fn set_half_resolution(&mut self, on: bool) {
        on!(self, Renderer, r => r.set_half_resolution(on))
    }

    pub fn changed(&mut self, data: &DrawData, w: u32, h: u32) -> bool {
        on!(self, Renderer, r => r.changed(data, w, h))
    }

    pub fn forget(&mut self) {
        on!(self, Renderer, r => r.forget())
    }

    #[cfg(test)]
    pub fn test_texture(&self, id: ImageId) -> Option<(u64, u32)> {
        on!(self, Renderer, r => r.test_texture(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{self, App, FrameInfo, Options};
    use crate::context::{Context, HostCommand};
    use std::sync::atomic::Ordering;
    use std::sync::mpsc::Sender;

    struct Once(Sender<String>);

    impl App for Once {
        fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
            let _ = self.0.send(ctx.graphics.clone());
            ctx.window_command(HostCommand::Close);
        }
    }

    /// The device opens and the window takes no frames from it. That used to leave the window empty for good.
    #[test]
    #[ignore = "opens a window on a desktop of its own"]
    fn a_window_that_direct3d11_cannot_fill_is_drawn_by_something_else() {
        d3d11::NO_CHAINS.store(true, Ordering::Relaxed);
        let (tx, rx) = std::sync::mpsc::channel();
        let done = app::run_isolated(Options::default(), move || Once(tx));
        d3d11::NO_CHAINS.store(false, Ordering::Relaxed);
        done.unwrap();
        let drew = rx.try_iter().last().unwrap();
        assert!(!drew.is_empty() && !drew.contains("Direct3D 11"), "{drew}");
    }

    #[test]
    fn only_direct3d11_comes_back_quickly() {
        assert!(!Gpu::Cpu.returns_quickly());
        let Ok(gpu) = d3d11::Gpu::open(true, false) else { return };
        assert!(Gpu::D3d11(gpu).returns_quickly());
    }
}
