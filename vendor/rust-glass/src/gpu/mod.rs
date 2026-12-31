//! Turns a list of what to paint into work for the graphics card.
//!
//! A frame is split into passes. Before each pass that contains glass, the
//! region behind that glass is copied from the scene and blurred into a mip
//! chain, which the glass samples. Glass can therefore refract everything below
//! it, including other glass. Commands that do not overlap are free to move to
//! an earlier pass, so a window full of controls needs only a few.
//!
//! The scene texture keeps the last frame. Each frame is compared with the
//! last one on a grid of tiles, and only the part that changed is drawn
//! again, grown to cover every glass element that sees it. A frame where only
//! a small meter moves redraws the meter. Set `RUST_GLASS_FULL_REDRAW=1` to
//! draw every frame in full.
//!
//! What is drawn and in which order is decided here, by [`Engine`]. The card itself is behind [`Backend`]: `d3d11` on
//! Windows, `web` (wgpu) everywhere else. The shaders are the same files for both.

use std::collections::HashMap;
use std::ops::Range;

use bytemuck::{Pod, Zeroable};

use crate::paint::{ANY_IMAGE, Cmd, DrawData, GlassInst, ImageId, ShapeInst};
use crate::text::{ATLAS_SIZE, SPRITE_ATLAS_SIZE, TextEngine};

#[cfg(windows)]
mod choice;
#[cfg(windows)]
mod d3d11;
#[cfg(glass_wgpu)]
mod web;
#[cfg(windows)]
pub(crate) use choice::{Gpu, Offscreen, Output, Renderer, Screen, WindowCache};
#[cfg(not(windows))]
pub(crate) use web::{Gpu, Offscreen, Output, Screen};
/// What the program draws with.
#[cfg(not(windows))]
pub(crate) type Renderer = Engine<web::Web>;

/// Pixels as a texture has them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Format {
    Rgb10a2,
    Rgba8,
    /// What a video decoder on Windows makes, without opacity.
    #[cfg(windows)]
    Bgrx8,
    R8,
}

impl Format {
    fn bytes(self) -> u64 {
        if self == Format::R8 { 1 } else { 4 }
    }
}

/// What a texture is for.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Role {
    /// Filled from memory.
    Picture,
    /// Filled from memory, and its smaller levels on the card.
    Stream,
    /// Drawn on.
    Layer,
}

/// The lists that the shaders read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Slot {
    Globals,
    Masks,
    Shapes,
    Glasses,
    GShapes,
    Probes,
    /// One [`StatInfo`] for each pass, [`INFO_STRIDE`] apart.
    Infos,
}

/// Passes that cover their target with a texture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Filter {
    /// The next level of the blur chain.
    Blur,
    /// The next level of a picture.
    Video,
    /// As it is.
    Bed,
    /// The scene, for the window.
    Present,
}

/// Where a pass draws.
pub(crate) enum Onto<'a, B: Backend> {
    Level(&'a B::Texture, u32),
    Window(&'a B::Target),
}

/// What asking a window for its next picture gives.
pub(crate) enum Acquired<F> {
    Frame(F),
    /// It was set up again. The next frame has to be drawn in full.
    Again,
    /// Other windows cover all of it.
    Covered,
    /// Nothing for now.
    Later,
}

#[cfg(windows)]
impl<F> Acquired<F> {
    fn map<G>(self, f: impl FnOnce(F) -> G) -> Acquired<G> {
        match self {
            Self::Frame(frame) => Acquired::Frame(f(frame)),
            Self::Again => Acquired::Again,
            Self::Covered => Acquired::Covered,
            Self::Later => Acquired::Later,
        }
    }
}

/// A graphics card, as far as a frame needs one.
///
/// Between [`Self::begin`] and [`Self::end`] there are passes, and in a pass draws. [`Self::shapes`], [`Self::glass`] and
/// [`Self::filter`] choose what the next draws draw. A new pass starts with nothing chosen and nothing cut off.
pub(crate) trait Backend: Sized {
    type Gpu;
    /// The pixels of the window.
    type Output: Copy;
    type Target;
    type Texture;
    /// What was measured for one window and is not back yet.
    type Results;

    fn new(gpu: &Self::Gpu, output: Self::Output, scene: Format) -> Result<Self, String>;
    fn results(&self) -> Self::Results;

    fn texture(&self, label: &'static str, size: (u32, u32), levels: u32, format: Format, role: Role) -> Self::Texture;
    fn write(&self, t: &Self::Texture, level: u32, at: (u32, u32), size: (u32, u32), data: &[u8]);
    /// Copies a picture that is on the card into the first level.
    #[cfg(windows)]
    fn take(&self, t: &Self::Texture, size: (u32, u32), from: &crate::context::VideoSurface);
    /// The textures that glyphs and small pictures come from.
    fn atlases(&mut self, glyphs: &Self::Texture, sprites: &Self::Texture);
    /// Replaces a list, for the whole next frame.
    fn fill(&mut self, slot: Slot, bytes: &[u8]);

    /// Returns whether the time of this frame is measured, for which there have to be results.
    fn begin(&mut self, results: Option<&Self::Results>) -> bool;
    /// Copies a part of the first level.
    fn copy(&mut self, from: &Self::Texture, to: &Self::Texture, at: (u32, u32), size: (u32, u32));
    /// Without a color to clear it with, the target keeps what it has. The time runs from the pass that `starts` it to
    /// the end of the one that `ends` it.
    fn pass(&mut self, label: &'static str, onto: Onto<'_, Self>, clear: Option<[f64; 4]>, starts_ends: (bool, bool));
    fn cut(&mut self, x: u32, y: u32, w: u32, h: u32);
    /// Shapes, or with `clear` ones that replace what is there.
    fn shapes(&mut self, clear: bool);
    /// The picture that the next shapes show.
    fn picture(&mut self, t: &Self::Texture);
    fn glass(&mut self, half: bool, backdrop: &Self::Texture);
    fn filter(&mut self, filter: Filter, from: &Self::Texture, level: u32);
    fn draw(&mut self, vertices: u32, instances: Range<u32>);
    /// Measures the backdrop behind the glass of a pass. Ends the pass before.
    fn measure(&mut self, backdrop: &Self::Texture, pass: usize, probes: u32);
    /// Sends the frame off. `keys` are the names of what was measured.
    fn end(&mut self, results: Option<&mut Self::Results>, keys: &mut dyn ExactSizeIterator<Item = u64>, large: bool);

    /// Adds what came back since. Returns the time of a frame and whether it was `large`.
    fn poll(&mut self, results: &mut Self::Results, out: &mut Vec<(u64, f32, f32)>) -> Option<(f32, bool)>;
    fn pending(results: &Self::Results) -> bool;
    /// Gives back what was dropped.
    fn rest(&mut self);
    /// Bytes in use and bytes held, if it is known.
    fn reserved(&self) -> Option<(u64, u64)>;
    /// Another number for every texture.
    #[cfg(test)]
    fn key(t: &Self::Texture) -> u64;
}

/// A texture and what is known of it.
struct Texture<B: Backend> {
    raw: B::Texture,
    size: (u32, u32),
    levels: u32,
    format: Format,
}

impl<B: Backend> Texture<B> {
    fn new(card: &B, label: &'static str, size: (u32, u32), levels: u32, format: Format, role: Role) -> Self {
        Self { raw: card.texture(label, size, levels, format, role), size, levels, format }
    }
    fn bytes(&self) -> u64 {
        let level = |m: u32| u64::from((self.size.0 >> m).max(1)) * u64::from((self.size.1 >> m).max(1));
        (0..self.levels).map(|m| level(m) * self.format.bytes()).sum()
    }
}

/// Format of the scene. With its two bits of alpha the scene is opaque.
const SCENE_FORMAT: Format = Format::Rgb10a2;
/// Format of a see-through scene: full 8-bit alpha matching the window surface.
const CLEAR_FORMAT: Format = Format::Rgba8;
const MIPS: u32 = 6;
const PAD: u32 = 32;
const MAX_PROBES: u64 = 512;
const INFO_STRIDE: u64 = 256;
const MAX_PASSES: u64 = 64;
/// Format of the half resolution target. It needs a real alpha channel. The glass
/// shader hides with noise that it has fewer steps than the scene.
const HALF_FORMAT: Format = Format::Rgba8;
/// Glass blurred by at least this many pixels has a smooth inside, drawn at
/// half resolution.
const HALF_BLUR: f32 = 6.0;
/// The inside must be at least this large in pixels on both axes.
const HALF_MIN: f32 = 64.0;
/// Shape kind of the inside of glass drawn at half resolution.
const HALF_SHAPE: u32 = 6;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    size: [f32; 2],
    tex_size: [f32; 2],
    light: [f32; 2],
    time: f32,
    ppp: f32,
    /// The quality step: 0 full, 1 reduced, 2 low.
    quality: f32,
    /// The clear color, for glass over what is not opaque.
    behind: [f32; 3],
}

/// How far the renderer may simplify glass to keep up with the display.
///
/// Set it with [`Context::quality`](crate::Context::quality). The step in
/// effect is in [`FrameStats::quality`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Quality {
    /// Full quality, a step lower while large frames take longer than
    /// [`Quality::AUTO_BUDGET_MS`] on the GPU, and back up once there is room
    /// again. The default for windows. It needs a GPU that can time frames;
    /// elsewhere it stays at full quality.
    #[default]
    Auto,
    /// Always full quality. [`Headless`](crate::headless::Headless) starts
    /// with it, so renders are the same on every machine.
    Full,
    /// Glass casts no shadow, so it covers only its own body. This saves the
    /// most: glass costs by the pixels it covers.
    Reduced,
    /// The least work: no shadow, no rainbow edges, no light spilled onto
    /// edges, and blur read with plain filtering.
    Low,
}

impl Quality {
    /// GPU time per frame above which [`Quality::Auto`] steps down.
    pub const AUTO_BUDGET_MS: f32 = 14.0;

    fn step(self) -> u32 {
        match self {
            Quality::Auto | Quality::Full => 0,
            Quality::Reduced => 1,
            Quality::Low => 2,
        }
    }

    fn from_step(step: u32) -> Self {
        match step {
            0 => Quality::Full,
            1 => Quality::Reduced,
            _ => Quality::Low,
        }
    }
}

/// Frames in a row over the budget before [`Quality::Auto`] steps down.
const AUTO_OVER: u32 = 6;
/// Frames in a row with room to spare before it steps back up.
const AUTO_UNDER: u32 = 120;
/// Timed frames after the window was idle that do not count: the GPU is
/// still clocking up, and a frame that takes twice its time then says
/// nothing about the content. Without it, nearly every animation that
/// starts from rest would step down partway through and change the look
/// of every edge.
const AUTO_WARM: u32 = 15;
/// Time between frames after which the GPU is taken to have clocked down.
const AUTO_IDLE: std::time::Duration = std::time::Duration::from_millis(200);

/// The automatic quality step: follows the GPU time of frames that redraw a
/// large part of the window.
#[derive(Default)]
struct AutoQuality {
    step: u32,
    over: u32,
    under: u32,
    /// Timed frames still to be skipped after the window was idle.
    warm: u32,
    last: Option<std::time::Instant>,
}

impl AutoQuality {
    /// Notes that a frame is drawn at `now`. After a pause the next timed
    /// frames are left out while the GPU clocks up.
    fn frame(&mut self, now: std::time::Instant) {
        if self.last.is_none_or(|t| now.duration_since(t) > AUTO_IDLE) {
            self.warm = AUTO_WARM;
            self.over = 0;
        }
        self.last = Some(now);
    }

    /// Takes the time of one frame. Returns true when the step changed.
    fn feed(&mut self, ms: f32) -> bool {
        let budget = Quality::AUTO_BUDGET_MS;
        if self.warm > 0 {
            self.warm -= 1;
            return false;
        }
        if ms > budget {
            self.under = 0;
            self.over += 1;
            if self.over >= AUTO_OVER && self.step < 2 {
                self.step += 1;
                self.over = 0;
                return true;
            }
        } else if ms * 1.8 < budget {
            // A step up costs more than this frame did; only with room to spare.
            self.over = 0;
            self.under += 1;
            if self.under >= AUTO_UNDER && self.step > 0 {
                self.step -= 1;
                self.under = 0;
                return true;
            }
        } else {
            self.over = 0;
            self.under = 0;
        }
        false
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct StatInfo {
    tex_size: [f32; 2],
    size: [f32; 2],
    first: u32,
    behind: [f32; 3],
}

#[derive(Clone, Copy, Debug)]
struct Px {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
}

impl Px {
    const NONE: Px = Px { x0: 1e9, y0: 1e9, x1: -1e9, y1: -1e9 };
    fn new(a: [f32; 4]) -> Self {
        Self { x0: a[0], y0: a[1], x1: a[2], y1: a[3] }
    }
    fn union(&self, o: &Px) -> Px {
        Px { x0: self.x0.min(o.x0), y0: self.y0.min(o.y0), x1: self.x1.max(o.x1), y1: self.y1.max(o.y1) }
    }
    fn intersect(&self, o: &Px) -> Px {
        Px { x0: self.x0.max(o.x0), y0: self.y0.max(o.y0), x1: self.x1.min(o.x1), y1: self.y1.min(o.y1) }
    }
    fn grow(&self, v: f32) -> Px {
        Px { x0: self.x0 - v, y0: self.y0 - v, x1: self.x1 + v, y1: self.y1 + v }
    }
    fn empty(&self) -> bool {
        self.x1 <= self.x0 || self.y1 <= self.y0
    }
    fn intersects(&self, o: &Px) -> bool {
        !self.intersect(o).empty()
    }
    fn area(&self) -> f32 {
        if self.empty() { 0.0 } else { (self.x1 - self.x0) * (self.y1 - self.y0) }
    }
    /// Grown outwards to multiples of `step`.
    fn align(&self, step: f32) -> Px {
        Px {
            x0: (self.x0 / step).floor() * step,
            y0: (self.y0 / step).floor() * step,
            x1: (self.x1 / step).ceil() * step,
            y1: (self.y1 / step).ceil() * step,
        }
    }
}

/// A rectangle of the scene captured for glass to read, and the first level
/// of the blur chain its glass reads. A capture that starts at level 1 skips
/// the full size copy: its first level is filtered from the scene directly.
#[derive(Clone, Copy, Debug)]
struct Capture {
    rect: Px,
    first: u32,
}

/// Adds `c` to a list of captures, merged with the ones it touches when that
/// does not pull in a large empty area between them or force a large capture
/// to copy the sharp level. Glass far apart, or meeting at a corner (such as
/// a floating bar beside a full-height sheet), keeps separate captures.
fn add_capture(list: &mut Vec<Capture>, c: Capture) {
    let mut c = c;
    while let Some(i) = list.iter().position(|o| {
        if !o.rect.grow(PAD as f32).intersects(&c.rect) {
            return false;
        }
        let joined = o.rect.union(&c.rect).area();
        let sum = o.rect.area() + c.rect.area();
        if joined > JOIN * sum {
            return false;
        }
        o.first == c.first || joined <= 262_144.0
    }) {
        let o = list.swap_remove(i);
        c = Capture { rect: c.rect.union(&o.rect), first: c.first.min(o.first) };
    }
    list.push(c);
}

/// The texels of blur level `lod` that a capture from `lo` to `hi` (full size
/// pixels, end excluded) along an axis of `size` pixels fills, end excluded.
///
/// The tent filter of a level reads one texel of the level before past each
/// side of its 2 by 2 block. A texel whose filter reaches past the capture
/// would take in what lies there: in a frame drawn in part, the finished
/// picture of the last frame, glass and all. Such texels are left as they
/// are, so every texel a capture writes depends only on what it captured and
/// comes out the same in a frame drawn in part as in one drawn in full. The
/// glass of the capture never reads them, since its reads reach four texels
/// further than it samples. At the edge of the texture the sampler clamps,
/// which is the same in both, so the level runs up to the edge there.
fn level_span(lo: u32, hi: u32, size: u32, lod: u32) -> (u32, u32) {
    let (mut lo, mut hi, mut size) = (lo, hi.min(size), size);
    for _ in 0..lod {
        let next = (size / 2).max(1);
        // Texel x reads texels 2x - 1 to 2x + 2 of the level before.
        lo = if lo == 0 { 0 } else { (lo + 1).div_ceil(2) };
        hi = if hi >= size { next } else { hi.saturating_sub(1) / 2 };
        size = next;
    }
    (lo, hi.max(lo))
}

/// The first level of the blur chain a glass element reads: 1 for glass
/// blurred by enough that the shader never reads the sharp backdrop, and 0
/// for clear glass. `probe` is the rectangle its backdrop is measured in, if
/// it is measured.
fn first_level(g: &GlassInst, probe: Option<[f32; 4]>) -> u32 {
    // Every lookup of the shader blurs by at least 0.45 of the radius, at the
    // rim, and only a blur under 4 / 3 pixels reads the sharp level.
    if g.blur * 0.45 < 1.5 {
        return 0;
    }
    // The measurement reads the sharp level for rectangles under 16 pixels.
    match probe {
        Some(r) if (r[2] - r[0]).max(r[3] - r[1]) < 16.0 => 0,
        _ => 1,
    }
}

/// The mip level a glass element reads its blur from, and how far around its
/// body it reads the backdrop.
fn glass_reach(g: &GlassInst, b: &Px, probe: bool, ppp: f32) -> (u32, f32) {
    let half = (b.x1 - b.x0).min(b.y1 - b.y0) * 0.5;
    // How far the lens moves a sample away from the pixel: the outward bend,
    // the inner bend where its side flips, and the pinch, all spread by the
    // rainbow of dispersion.
    let bend = (g.outer_amount + g.inner_amount + 1.6 * g.pinch) * (1.0 + g.dispersion.abs());
    let mut r = g.blur;
    if bend > 0.0 {
        // Where the lens bends steeply the shader blurs by up to 6 pixels
        // more, so the rim of clear glass does not alias.
        r = r.max(6.0);
    }
    if g.light_spill > 0.0 {
        r = r.max(14.0 * ppp);
    }
    if g.shadow > 0.0 && g.shadow_tint > 0.0 {
        r = r.max((half * 1.6).max(10.0 * ppp));
    }
    if g.dark_edge > 0.0 {
        r = r.max((half * 0.85).max(6.0 * ppp));
    }
    let mut lod = (1.0 + r * 0.75).log2().ceil();
    if probe {
        lod = lod.max(((b.x1 - b.x0).max(b.y1 - b.y0) / 8.0).log2().ceil().min(4.0));
    }
    let lod = lod.clamp(0.0, (MIPS - 1) as f32) as u32;
    // Four texels of the blur level: the blur chain reads a little past the
    // edge of a capture, and glass must not see what lies beyond it.
    // Glass that shrinks what it shows reads further out than its body.
    let shrink = (b.x1 - b.x0).max(b.y1 - b.y0) * 0.5 * (1.0 / g.magnify.max(0.05) - 1.0).max(0.0);
    let reach = 4.0 * (1u32 << lod) as f32 + g.inner_height * 0.8 + bend + shrink + 6.0 * ppp;
    (lod, reach)
}

/// The inside of a glass element that can be drawn at half resolution, in
/// whole pixels: the part of its body where nothing changes faster than the
/// blur. The lens, rim, edge band and dark line all live in the margin left
/// around it.
fn interior(data: &DrawData, g: &GlassInst, ppp: f32) -> Option<Px> {
    if g.shape_count != 1 || g.blur < HALF_BLUR || g.opacity <= 0.0 {
        return None;
    }
    let s = data.gshapes.get(g.shape_start as usize)?;
    let curve = g.inner_height.max(g.outer_height).max(g.pinch_width).max(2.0 * ppp);
    let inset = curve + 8.0 * g.rim_width.max(0.9) + 4.0 * ppp + 0.3 * s.radius[0].max(s.radius[1]);
    let r = Px {
        x0: (s.center[0] - s.half[0] + inset).ceil(),
        y0: (s.center[1] - s.half[1] + inset).ceil(),
        x1: (s.center[0] + s.half[0] - inset).floor(),
        y1: (s.center[1] + s.half[1] - inset).floor(),
    };
    (r.x1 - r.x0 >= HALF_MIN && r.y1 - r.y0 >= HALF_MIN).then_some(r)
}

/// The body of a glass element: the union of its shapes.
fn glass_body(data: &DrawData, g: &GlassInst) -> Px {
    let mut body = Px::NONE;
    for s in &data.gshapes[g.shape_start as usize..(g.shape_start + g.shape_count) as usize] {
        body = body.union(&Px {
            x0: s.center[0] - s.half[0],
            y0: s.center[1] - s.half[1],
            x1: s.center[0] + s.half[0],
            y1: s.center[1] + s.half[1],
        });
    }
    body
}

/// Where a shape can draw, before its clip.
fn shape_extent(s: &ShapeInst) -> Px {
    let e = s.soft * 2.5 + s.stroke + 1.0;
    Px {
        x0: s.rect[0].min(s.rect[2]) - e,
        y0: s.rect[1].min(s.rect[3]) - e,
        x1: s.rect[0].max(s.rect[2]) + e,
        y1: s.rect[1].max(s.rect[3]) + e,
    }
}

/// FNV-1a over 32 bit words.
fn hash_bytes(h: u64, bytes: &[u8]) -> u64 {
    let mut h = h;
    for w in bytes.chunks(4) {
        let mut v = [0u8; 4];
        v[..w.len()].copy_from_slice(w);
        h = (h ^ u32::from_le_bytes(v) as u64).wrapping_mul(0x0100_0000_01b3);
    }
    h
}

const DAMAGE_TILE: f32 = 32.0;
/// Most areas a frame is drawn again in.
const MAX_AREAS: usize = 4;
/// Two areas become one when that draws at most this much more than both.
const JOIN: f32 = 1.25;

/// The parts of the window to draw again, so two things that move far apart
/// do not redraw everything between them. The areas are whole capture blocks
/// and at least one block apart, so what is captured in one never reaches
/// into another.
#[derive(Clone, Copy, Debug, Default)]
struct Areas {
    list: [Option<Px>; MAX_AREAS],
}

impl Areas {
    fn one(area: Px) -> Self {
        let mut areas = Self::default();
        areas.add(area);
        areas
    }
    fn iter(&self) -> impl Iterator<Item = &Px> {
        self.list.iter().flatten()
    }
    fn is_empty(&self) -> bool {
        self.iter().next().is_none()
    }
    fn area(&self) -> f32 {
        self.iter().map(Px::area).sum()
    }
    /// The rectangle around all of them.
    fn bounds(&self) -> Px {
        self.iter().fold(Px::NONE, |a, b| a.union(b))
    }

    /// Adds `r`, which is not empty, grown to whole blocks.
    fn add(&mut self, r: Px) {
        let mut r = r.align(PAD as f32);
        loop {
            // What it touches or nearly fills up together with it.
            let near = |o: &Px| o.grow(PAD as f32).intersects(&r) || o.union(&r).area() <= JOIN * (o.area() + r.area());
            if let Some(slot) = self.list.iter_mut().find(|s| s.as_ref().is_some_and(near)) {
                r = r.union(&slot.take().unwrap());
                continue;
            }
            if let Some(free) = self.list.iter_mut().find(|s| s.is_none()) {
                *free = Some(r);
                return;
            }
            // No room: join the one that wastes the least.
            let waste = |o: &Px| o.union(&r).area() - o.area() - r.area();
            let least = (0..MAX_AREAS)
                .min_by(|&a, &b| {
                    let of = |i: usize| self.list[i].as_ref().map_or(f32::MAX, waste);
                    of(a).total_cmp(&of(b))
                })
                .unwrap_or(0);
            if let Some(o) = self.list[least].take() {
                r = r.union(&o);
            }
        }
    }

    /// Cuts the areas off at the edges of the window.
    fn within(mut self, screen: &Px) -> Self {
        for a in &mut self.list {
            *a = a.map(|a| a.intersect(screen)).filter(|a| !a.empty());
        }
        self
    }
}

/// Finds the part of the window that changed since the last frame, and the
/// glass that has to read its backdrop again.
///
/// Every tile of the window keeps a hash of what is drawn on it, in the order
/// of the passes. A glass element sees only the passes before its own, so
/// its input is the hash of the tiles it reads at that point. Glass whose
/// input and look are the same as in the last frame keeps the backdrop it
/// captured then, even when it is drawn again because something next to it
/// changed.
#[derive(Default)]
struct Damage {
    w: usize,
    h: usize,
    tiles: Vec<u64>,
    prev: Vec<u64>,
    masks: Vec<u64>,
    globals: u64,
    /// The scene texture holds the whole last frame, and the backdrops of
    /// the passes hold what their glass read.
    valid: bool,
    /// Per glass in plan order: its look, its input and its pass.
    inputs: Vec<(u64, u64, u32)>,
    prev_inputs: Vec<(u64, u64, u32)>,
    /// For each glass in plan order: it reads its backdrop again.
    dirty: Vec<bool>,
    looks: Vec<u64>,
    moved: Vec<Px>,
}

impl Damage {
    /// Tiles under `r`: first and last column and row, the last ones excluded.
    fn span(&self, r: &Px) -> (usize, usize, usize, usize) {
        let f = |v: f32, n: usize| ((v / DAMAGE_TILE).max(0.0) as usize).min(n);
        let c = |v: f32, n: usize| ((v / DAMAGE_TILE).ceil().max(0.0) as usize).min(n);
        (f(r.x0, self.w), f(r.y0, self.h), c(r.x1, self.w), c(r.y1, self.h))
    }

    fn mark(&mut self, r: &Px, item: u64) {
        let (x0, y0, x1, y1) = self.span(r);
        for y in y0..y1 {
            for t in &mut self.tiles[y * self.w + x0..y * self.w + x1] {
                *t = (t.rotate_left(7) ^ item).wrapping_mul(0x9e37_79b9_7f4a_7c15);
            }
        }
    }

    /// Hash of the tiles under `r` as they are now.
    fn read(&self, r: &Px) -> u64 {
        let (x0, y0, x1, y1) = self.span(r);
        let mut h = hash_bytes(0, bytemuck::bytes_of(&[x0 as u32, y0 as u32, x1 as u32, y1 as u32]));
        for y in y0..y1 {
            for t in &self.tiles[y * self.w + x0..y * self.w + x1] {
                h = (h ^ t).wrapping_mul(0x0100_0000_01b3);
            }
        }
        h
    }

    /// Returns what to draw again, which is empty when nothing changed. The
    /// first frame, and any after [`Self::valid`] was cleared, is drawn in full.
    /// An image that is not `there` any more shows nothing.
    fn find(&mut self, data: &DrawData, plan: &Plan, screen: Px, there: impl Fn(ImageId) -> Option<u64>) -> Areas {
        let (w, h) = ((screen.x1 / DAMAGE_TILE).ceil() as usize, (screen.y1 / DAMAGE_TILE).ceil() as usize);
        if (w, h) != (self.w, self.h) {
            (self.w, self.h) = (w, h);
            self.valid = false;
        }
        let mut gh = hash_bytes(0, bytemuck::cast_slice(&data.clear));
        gh = hash_bytes(gh, bytemuck::bytes_of(&data.ppp));
        if gh != self.globals {
            self.globals = gh;
            self.valid = false;
        }
        self.tiles.clear();
        self.tiles.resize(w * h, 0);
        self.masks.clear();
        for m in &data.masks {
            let parent = if m.parent == 0 { 0 } else { self.masks[m.parent as usize - 1] };
            self.masks.push(hash_bytes(parent ^ 0xcbf2_9ce4_8422_2325, bytemuck::bytes_of(m)));
        }
        let mask = |masks: &[u64], i: u32| if i == 0 { 0 } else { masks.get(i as usize - 1).copied().unwrap_or(1) };
        self.inputs.clear();
        let mut dirty = std::mem::take(&mut self.dirty);
        let mut looks = std::mem::take(&mut self.looks);
        // Glass that reads again may look different, which glass in later
        // passes that reads over it must see.
        let mut moved = std::mem::take(&mut self.moved);
        dirty.clear();
        moved.clear();
        for (level, pass) in plan.passes.iter().enumerate() {
            // What the glass of this pass reads: the passes before it.
            looks.clear();
            for u in &pass.glass {
                let g = &data.glasses[u.index as usize];
                let shapes = &data.gshapes[g.shape_start as usize..(g.shape_start + g.shape_count) as usize];
                let look = hash_bytes(mask(&self.masks, g.mask), bytemuck::bytes_of(g));
                let look = hash_bytes(look, bytemuck::cast_slice(shapes));
                let key = (look, self.read(&u.reads), level as u32);
                let i = self.inputs.len();
                let again = !self.valid
                    || self.prev_inputs.get(i) != Some(&key)
                    || moved.iter().any(|m| m.intersects(&u.reads));
                dirty.push(again);
                self.inputs.push(key);
                // The light wanders with the pointer. Glass draws again for it, from the backdrop it has.
                looks.push(hash_bytes(look, bytemuck::cast_slice(&data.light)));
            }
            let first = dirty.len() - pass.glass.len();
            for (k, u) in pass.glass.iter().enumerate() {
                if dirty[first + k] {
                    moved.push(u.drawn);
                }
            }
            let mut k = 0;
            for item in &pass.items {
                match *item {
                    Item::Shapes { start, end, image } => {
                        let image = there(image).unwrap_or(ANY_IMAGE.0 as u64);
                        for s in &plan.shapes[start as usize..end as usize] {
                            let r = shape_extent(s).intersect(&Px::new(s.clip)).intersect(&screen);
                            if !r.empty() {
                                let item = hash_bytes(mask(&self.masks, s.mask) ^ image, bytemuck::bytes_of(s));
                                self.mark(&r, item);
                            }
                        }
                    }
                    Item::Glass(_) => {
                        self.mark(&pass.glass[k].drawn, looks[k]);
                        k += 1;
                    }
                }
            }
        }
        std::mem::swap(&mut self.inputs, &mut self.prev_inputs);
        std::mem::swap(&mut self.tiles, &mut self.prev);
        self.looks = looks;
        self.moved = moved;
        if !self.valid {
            self.valid = true;
            self.dirty = dirty;
            return Areas::one(screen).within(&screen);
        }
        let mut areas = Areas::default();
        // Glass that reads again needs everything it reads drawn this frame,
        // in one area.
        let mut i = 0;
        for pass in &plan.passes {
            for u in &pass.glass {
                if dirty[i] {
                    areas.add(u.reads.union(&u.drawn));
                }
                i += 1;
            }
        }
        self.dirty = dirty;
        // The changed tiles, a run in a row at a time.
        for y in 0..h {
            let changed = |x: usize| self.tiles[y * w + x] != self.prev[y * w + x];
            let mut x = 0;
            while x < w {
                let start = x;
                while x < w && changed(x) {
                    x += 1;
                }
                if x > start {
                    let (y0, y1) = (y as f32 * DAMAGE_TILE, (y + 1) as f32 * DAMAGE_TILE);
                    areas.add(Px { x0: start as f32 * DAMAGE_TILE, y0, x1: x as f32 * DAMAGE_TILE, y1 });
                }
                x += 1;
            }
        }
        areas.within(&screen)
    }
}

#[derive(Clone, Copy, Debug)]
enum Item {
    Shapes { start: u32, end: u32, image: ImageId },
    Glass(u32),
}

/// A glass element in a pass.
#[derive(Clone, Copy, Debug)]
struct GlassUse {
    index: u32,
    /// Index into the probe list of the frame, or `u32::MAX`.
    probe: u32,
    /// What it draws over, its shadow included.
    drawn: Px,
    /// What it reads from the backdrop.
    reads: Px,
    lod: u32,
    /// The first level of the blur chain it reads, see [`first_level`].
    first: u32,
}
impl GlassUse {
    /// The first level of the blur chain that has to be there for it.
    fn first(&self) -> u32 {
        self.first.min(self.lod)
    }
}

#[derive(Default)]
struct Pass {
    items: Vec<Item>,
    /// The glass items of the pass, in the same order.
    glass: Vec<GlassUse>,
}
impl Pass {
    /// The first level of the blur chain that any of its glass reads.
    fn base(&self) -> u32 {
        self.glass.iter().map(GlassUse::first).min().unwrap_or(0)
    }
}

#[derive(Default)]
struct Plan {
    passes: Vec<Pass>,
    /// Shapes reordered by pass.
    shapes: Vec<ShapeInst>,
    /// The shapes of each pass while planning.
    pass_shapes: Vec<Vec<ShapeInst>>,
    /// Emptied passes of earlier frames, kept so planning allocates nothing.
    spare: Vec<Pass>,
}

const TILE: f32 = 8.0;

/// Highest pass that has drawn into each tile (plus one), and the pass whose
/// shadow covers it.
#[derive(Default)]
struct Grid {
    w: usize,
    h: usize,
    tile: f32,
    cells: Vec<[u8; 2]>,
}

impl Grid {
    fn reset(&mut self, screen: Px, ppp: f32) {
        self.tile = (TILE * ppp.max(1.0)).round();
        self.w = (screen.x1 / self.tile).ceil() as usize;
        self.h = (screen.y1 / self.tile).ceil() as usize;
        self.cells.clear();
        self.cells.resize(self.w * self.h, [0; 2]);
    }
    fn span(&self, r: &Px) -> (usize, usize, usize, usize) {
        let f = |v: f32, n: usize| ((v / self.tile).max(0.0) as usize).min(n);
        let c = |v: f32, n: usize| ((v / self.tile).ceil().max(0.0) as usize).min(n);
        (f(r.x0, self.w), f(r.y0, self.h), c(r.x1, self.w), c(r.y1, self.h))
    }
    fn query(&self, r: &Px) -> (u8, u8) {
        let (x0, y0, x1, y1) = self.span(r);
        let mut m = (0, 0);
        for y in y0..y1 {
            for c in &self.cells[y * self.w + x0..y * self.w + x1] {
                m = (m.0.max(c[0]), m.1.max(c[1]));
            }
        }
        m
    }
    fn mark(&mut self, r: &Px, v: u8) {
        self.each(r, |c| c[0] = c[0].max(v));
    }
    fn shade(&mut self, r: &Px, v: u8) {
        if !r.empty() {
            self.each(r, |c| c[1] = c[1].max(v));
        }
    }
    fn each(&mut self, r: &Px, f: impl Fn(&mut [u8; 2])) {
        let (x0, y0, x1, y1) = self.span(r);
        for y in y0..y1 {
            for c in &mut self.cells[y * self.w + x0..y * self.w + x1] {
                f(c);
            }
        }
    }
}

/// The most shapes that are looked at for the bed.
const BED_SHAPES: usize = 48;
/// The bed has to spare at least this many layers as large as the window. Drawing it is one itself.
const BED_LAYERS: f32 = 1.5;
/// Large frames in a row that begin with the same shapes before those become the bed.
const BED_STEADY: u32 = 3;

/// The first shapes of a frame, such as the picture behind everything, that stay as they are while the
/// rest moves. Kept as a picture of their own, so a page that scrolls does not paint whole layers of the
/// window again below it.
struct Bed<B: Backend> {
    /// Hashes of the first shapes of this frame and of the one before.
    now: Vec<u64>,
    last: Vec<u64>,
    /// The pixels that the first shapes of this frame cover, added up.
    cover: Vec<f32>,
    /// The shapes that `texture` shows.
    holds: Vec<u64>,
    steady: (usize, u32),
    texture: Option<Texture<B>>,
    used: Option<std::time::Instant>,
}

impl<B: Backend> Default for Bed<B> {
    fn default() -> Self {
        Self {
            now: Vec::new(),
            last: Vec::new(),
            cover: Vec::new(),
            holds: Vec::new(),
            steady: (0, 0),
            texture: None,
            used: None,
        }
    }
}

impl<B: Backend> Bed<B> {
    fn clear(&mut self) {
        self.holds.clear();
        self.steady = (0, 0);
    }
    /// Takes the hash and the area of the first shapes. Returns how many of them the bed shows, and
    /// whether it has to be drawn for that.
    fn lay(&mut self, shapes: impl Iterator<Item = (u64, f32)>, screen: f32, large: bool) -> (usize, bool) {
        std::mem::swap(&mut self.now, &mut self.last);
        self.now.clear();
        self.cover.clear();
        let mut sum = 0.0;
        for (hash, area) in shapes.take(BED_SHAPES) {
            sum += area;
            self.now.push(hash);
            self.cover.push(sum);
        }
        let cover = |n: usize| n.checked_sub(1).map_or(0.0, |i| self.cover[i]);
        let fits = !self.holds.is_empty() && self.now.starts_with(&self.holds);
        let held = if fits { self.holds.len() } else { 0 };
        // Small shapes at the end change more often than they are worth.
        let same = self.now.iter().zip(&self.last).take_while(|(a, b)| a == b).count();
        let next = (0..=same).find(|n| cover(*n) >= 0.9 * cover(same)).unwrap_or(0);
        let better = cover(next) >= BED_LAYERS * screen && cover(next) > cover(held) + 0.5 * screen;
        if !better || self.steady.0 != next {
            self.steady = (next, 0);
        }
        if better && large {
            self.steady.1 += 1;
            if self.steady.1 >= BED_STEADY {
                self.holds.clear();
                self.holds.extend_from_slice(&self.now[..next]);
                return (next, true);
            }
        }
        (held, false)
    }
}

/// GPU resource payloads in bytes, excluding alignment and driver bookkeeping.
#[derive(Debug)]
pub struct GraphicsMemory {
    /// Name and backend of the rendering device.
    pub adapter: String,
    /// Used and reserved bytes reported by the allocator, if supported.
    pub allocator: Option<(u64, u64)>,
    /// Monochrome glyph atlas.
    pub glyphs: u64,
    /// Color glyph and sprite atlas.
    pub sprites: u64,
    /// Intermediate scene texture.
    pub scene: u64,
    /// Includes mip levels and streaming images.
    pub images: u64,
}

/// What the renderer did in the last frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct FrameStats {
    /// Render passes. Glass needs a pass to read what is below it.
    pub passes: u32,
    /// Pixels copied for glass to read, in total.
    pub captured_px: u64,
    /// Shapes, glyphs and images drawn.
    pub shapes: u32,
    /// Glass elements drawn.
    pub glasses: u32,
    /// GPU time in milliseconds, smoothed. `None` where the GPU cannot
    /// measure time, such as some virtual machines.
    pub gpu_ms: Option<f32>,
    /// GPU time of the last measured frame, not smoothed.
    pub gpu_ms_last: Option<f32>,
    /// Pixels drawn again. Only the part of the window that changed is drawn.
    pub redrawn_px: u64,
    /// Shapes at the bottom that did not change for a while, and came from the picture kept of them.
    pub kept: u32,
    /// The quality step the frame was drawn with: `Full`, `Reduced` or `Low`.
    pub quality: Quality,
}

/// Lists a frame fills, kept from frame to frame.
#[derive(Default)]
struct Scratch {
    /// The captures of every pass, and where each pass's start and end.
    captures: Vec<Capture>,
    capture_ranges: Vec<std::ops::Range<usize>>,
    caps: Vec<Capture>,
    lods: Vec<u32>,
    probe_list: Vec<u32>,
    probe_ranges: Vec<std::ops::Range<u32>>,
    rects: Vec<[f32; 4]>,
    infos: Vec<u8>,
    copied: Vec<(u32, u32, u32, u32, u32)>,
}

struct Targets<B: Backend> {
    size: (u32, u32),
    tex: (u32, u32),
    scene: Texture<B>,
    /// The inside of large blurred glass, at half resolution. Glass of one
    /// pass never overlaps, and each pass draws its own before it is read, so
    /// every pass shares it. `None` while no glass needs it.
    half: Option<Texture<B>>,
    /// The backdrop of each pass with glass, by pass.
    levels: Vec<Option<Level<B>>>,
}

/// What the glass of one pass reads: the scene up to that pass, blurred into
/// a mip chain.
struct Level<B: Backend> {
    backdrop: Texture<B>,
    /// The level of the blur chain that the texture starts with: 1 where no glass reads the full size
    /// copy, which would be three quarters of the memory.
    base: u32,
}

pub struct Engine<B: Backend> {
    card: B,
    /// Format of the scene and of the backdrops made of it.
    scene_format: Format,
    atlas: Texture<B>,
    atlas_generation: u64,
    sprites: Texture<B>,
    images: HashMap<u32, Texture<B>>,
    /// The turns of the videos among them.
    streams: HashMap<u32, u64>,
    next_image: u32,
    targets: Option<Targets<B>>,
    /// Since when there are backdrops without glass.
    spare_since: Option<std::time::Instant>,
    results: B::Results,
    grid: Grid,
    damage: Damage,
    bed: Bed<B>,
    /// Goes up with every picture of a video, which keeps its number.
    video_turn: u64,
    full_redraw: bool,
    /// Draws the inside of large blurred glass at half resolution.
    half: bool,
    /// What [`Self::changed`] found for the next frame.
    found: Option<Areas>,
    /// The quality asked for, and the automatic step.
    quality: Quality,
    auto: AutoQuality,
    /// The glass of the frame with the insides chosen for half resolution.
    glass_scratch: Vec<GlassInst>,
    /// For each glass element, the shape that composites its inside, or
    /// `u32::MAX`.
    half_shapes: Vec<u32>,
    /// Lists of the last frame, kept so a frame allocates nothing.
    plan: Plan,
    scratch: Scratch,
    stats_out: Vec<(u64, f32, f32)>,
    pub frame_stats: FrameStats,
    /// Radius of the window corners in pixels. Outside them the output is
    /// transparent.
    pub corner: f32,
}

#[cfg(test)]
pub(crate) fn profile(label: &str, start: std::time::Instant) {
    if std::env::var_os("GLASS_PROFILE").is_some() {
        println!("PART {} {:.4}", label.replace(' ', "_"), start.elapsed().as_secs_f64() * 1000.);
    }
}

// Scene history and asynchronous results belong to one window. The device,
// shaders, uploads, atlases, image IDs and scratch buffers stay shared.
#[cfg(windows)]
pub(crate) struct Cache<B: Backend> {
    targets: Option<Targets<B>>,
    spare_since: Option<std::time::Instant>,
    damage: Damage,
    bed: Bed<B>,
    found: Option<Areas>,
    quality: Quality,
    auto: AutoQuality,
    results: B::Results,
    frame_stats: FrameStats,
    plan: Plan,
    generation: u64,
}

fn image_key(id: ImageId, streams: &HashMap<u32, u64>) -> u64 {
    (streams.get(&id.0).copied().unwrap_or(0) << 32) | id.0 as u64
}

#[cfg(windows)]
impl<B: Backend> Engine<B> {
    pub(crate) fn window_cache(&self) -> Cache<B> {
        Cache {
            targets: None,
            spare_since: None,
            damage: Damage::default(),
            bed: Bed::default(),
            found: None,
            quality: Quality::default(),
            auto: AutoQuality::default(),
            results: self.card.results(),
            frame_stats: FrameStats::default(),
            plan: Plan::default(),
            generation: 0,
        }
    }

    pub(crate) fn switch_window(&mut self, other: &mut Cache<B>) {
        use std::mem::swap;
        swap(&mut self.targets, &mut other.targets);
        swap(&mut self.spare_since, &mut other.spare_since);
        swap(&mut self.damage, &mut other.damage);
        swap(&mut self.bed, &mut other.bed);
        swap(&mut self.found, &mut other.found);
        swap(&mut self.quality, &mut other.quality);
        swap(&mut self.auto, &mut other.auto);
        swap(&mut self.results, &mut other.results);
        swap(&mut self.frame_stats, &mut other.frame_stats);
        swap(&mut self.plan, &mut other.plan);
        if other.generation != self.atlas_generation {
            self.damage.valid = false;
            self.bed.clear();
            other.generation = self.atlas_generation;
        }
    }
}

impl<B: Backend> Engine<B> {
    /// With `see_through` the clear color keeps its opacity, down to the window.
    pub fn new(gpu: &B::Gpu, output: B::Output, see_through: bool) -> Result<Self, String> {
        let scene_format = if see_through { CLEAR_FORMAT } else { SCENE_FORMAT };
        let mut card = B::new(gpu, output, scene_format)?;
        #[cfg(test)]
        let started = std::time::Instant::now();
        let glyphs = (ATLAS_SIZE, ATLAS_SIZE);
        let atlas = Texture::new(&card, "glyphs", glyphs, 1, Format::R8, Role::Picture);
        // There has to be one even before the first color glyph is seen.
        let sprites = Texture::new(&card, "sprites", (1, 1), 1, Format::Rgba8, Role::Picture);
        card.atlases(&atlas.raw, &sprites.raw);
        let mut r = Self {
            results: card.results(),
            card,
            scene_format,
            atlas,
            atlas_generation: 0,
            sprites,
            images: HashMap::new(),
            streams: HashMap::new(),
            next_image: 0,
            targets: None,
            spare_since: None,
            grid: Grid::default(),
            damage: Damage::default(),
            bed: Bed::default(),
            video_turn: 0,
            full_redraw: std::env::var_os("RUST_GLASS_FULL_REDRAW").is_some_and(|v| v != "0"),
            half: !std::env::var_os("RUST_GLASS_NO_HALF").is_some_and(|v| v != "0"),
            glass_scratch: Vec::new(),
            half_shapes: Vec::new(),
            plan: Plan::default(),
            scratch: Scratch::default(),
            stats_out: Vec::new(),
            found: None,
            quality: Quality::Auto,
            auto: AutoQuality::default(),
            frame_stats: FrameStats::default(),
            corner: 0.0,
        };
        r.add_image(1, 1, &[255; 4]);
        // Drawn in place of an image that was removed.
        let clear = r.add_image(1, 1, &[0; 4]);
        r.next_image = clear.0;
        if let Some(clear) = r.images.remove(&clear.0) {
            r.images.insert(ANY_IMAGE.0, clear);
        }
        #[cfg(test)]
        profile("atlases_buffers", started);
        Ok(r)
    }

    #[cfg(test)]
    pub(crate) fn test_texture(&self, id: ImageId) -> Option<(u64, u32)> {
        self.images.get(&id.0).map(|t| (B::key(&t.raw), t.levels))
    }

    #[cfg(not(windows))]
    pub fn stats(&mut self) -> &mut FrameStats {
        &mut self.frame_stats
    }

    #[cfg(not(windows))]
    pub fn set_corner(&mut self, pixels: f32) {
        self.corner = pixels;
    }

    pub(crate) fn memory(&self, adapter: String) -> GraphicsMemory {
        GraphicsMemory {
            adapter,
            allocator: self.card.reserved(),
            glyphs: self.atlas.bytes(),
            sprites: self.sprites.bytes(),
            scene: self.targets.as_ref().map_or(0, |t| t.scene.bytes()),
            images: self.images.values().map(Texture::bytes).sum(),
        }
    }

    pub(crate) fn upload_image(&mut self, u: crate::context::ImageUpload) {
        if !u.stream && u.nv12.is_none() {
            self.next_image = u.id.0;
            self.add_image(u.w, u.h, &u.rgba);
            return;
        }
        let (size, id) = ((u.w, u.h), u.id.0);
        let (format, bytes) = match u.nv12.as_ref() {
            Some(data) => (Format::R8, data.as_slice()),
            #[cfg(windows)]
            None if u.surface.is_some() => (Format::Bgrx8, &[][..]),
            None => (Format::Rgba8, u.rgba.as_slice()),
        };
        let same = |t: &Texture<B>| t.size == size && t.format == format;
        if !self.streams.contains_key(&id) || !self.images.get(&id).is_some_and(same) {
            let (levels, role) =
                if u.stream { (32 - u.w.max(u.h).leading_zeros(), Role::Stream) } else { (1, Role::Picture) };
            self.images.insert(id, Texture::new(&self.card, "video", size, levels, format, role));
        }
        self.video_turn += 1;
        self.streams.insert(id, self.video_turn);
        let t = &self.images[&id];
        #[cfg(windows)]
        if let Some(surface) = &u.surface {
            self.card.take(&t.raw, size, surface);
        }
        if !bytes.is_empty() {
            self.card.write(&t.raw, 0, (0, 0), size, bytes);
        }
        if t.levels > 1 {
            self.card.begin(None);
            for level in 1..t.levels {
                self.card.pass("video downsample", Onto::Level(&t.raw, level), Some([0.; 4]), (false, false));
                self.card.filter(Filter::Video, &t.raw, level - 1);
                self.card.draw(3, 0..1);
            }
            self.card.end(None, &mut std::iter::empty(), false);
        }
    }

    /// Upload an RGBA8 image (not premultiplied).
    pub fn add_image(&mut self, w: u32, h: u32, rgba: &[u8]) -> ImageId {
        assert_eq!(rgba.len(), (w * h * 4) as usize, "image data does not match its size");
        let levels = 32 - w.max(h).max(1).leading_zeros();
        let t = Texture::new(&self.card, "image", (w, h), levels, Format::Rgba8, Role::Picture);
        self.card.write(&t.raw, 0, (0, 0), (w, h), rgba);
        // Smaller versions, so scaled down images stay smooth.
        let (mut lw, mut lh) = (w, h);
        let mut level: Vec<u8> = Vec::new();
        for m in 1..levels {
            let src: &[u8] = if m == 1 { rgba } else { &level };
            let (nw, nh, next) = halve(src, lw, lh);
            self.card.write(&t.raw, m, (0, 0), (nw, nh), &next);
            (lw, lh, level) = (nw, nh, next);
        }
        let id = self.next_image;
        self.next_image += 1;
        self.images.insert(id, t);
        ImageId(id)
    }

    pub fn remove_image(&mut self, id: ImageId) {
        if id.0 != 0 {
            self.streams.remove(&id.0);
            self.images.remove(&id.0);
        }
    }

    /// Uploads new glyphs, and follows the atlas when it grew or was emptied.
    pub fn upload_atlas(&mut self, text: &mut TextEngine) {
        if std::mem::take(&mut text.atlas_reset) {
            self.atlas_generation += 1;
            self.damage.valid = false;
            self.bed.clear();
        }
        if text.atlas_size != self.atlas.size.0 {
            self.grow_atlas(text.atlas_size);
        }
        if self.sprites.size.0 == 1 && text.uploads.iter().any(|u| u.color) {
            let size = (SPRITE_ATLAS_SIZE, SPRITE_ATLAS_SIZE);
            self.sprites = Texture::new(&self.card, "sprites", size, 1, Format::Rgba8, Role::Picture);
            self.card.atlases(&self.atlas.raw, &self.sprites.raw);
        }
        for u in text.uploads.drain(..) {
            let t = if u.color { &self.sprites } else { &self.atlas };
            let mut data = u.data;
            if u.color {
                // The sampler interpolates, so store premultiplied.
                for p in data.as_chunks_mut::<4>().0 {
                    let a = p[3] as u32;
                    for c in &mut p[..3] {
                        *c = (*c as u32 * a / 255) as u8;
                    }
                }
            }
            self.card.write(&t.raw, 0, (u.x, u.y), (u.w, u.h), &data);
        }
    }

    /// Makes a larger glyph atlas that keeps the glyphs of the old one.
    fn grow_atlas(&mut self, size: u32) {
        let atlas = Texture::new(&self.card, "glyphs", (size, size), 1, Format::R8, Role::Picture);
        let old = self.atlas.size.0.min(size);
        self.card.begin(None);
        self.card.copy(&self.atlas.raw, &atlas.raw, (0, 0), (old, old));
        self.card.end(None, &mut std::iter::empty(), false);
        self.card.atlases(&atlas.raw, &self.sprites.raw);
        self.atlas = atlas;
        log::debug!("glyph atlas grown to {size} x {size}");
    }

    /// Gives back the textures as large as the window until the next frame, and everything that was
    /// removed before.
    pub fn rest(&mut self) {
        self.targets = None;
        self.bed = Bed::default();
        self.forget();
        self.card.rest();
    }

    fn ensure_targets(&mut self, w: u32, h: u32) {
        if self.targets.as_ref().is_some_and(|t| t.size == (w, h)) {
            return;
        }
        let tex = (w.next_multiple_of(PAD), h.next_multiple_of(PAD));
        let scene = Texture::new(&self.card, "scene", tex, 1, self.scene_format, Role::Layer);
        // New textures hold nothing yet.
        self.damage.valid = false;
        self.bed = Bed::default();
        self.targets = Some(Targets { size: (w, h), tex, scene, half: None, levels: Vec::new() });
    }

    /// Finds out which shapes the bed shows in this frame, see [`Bed::lay`].
    fn lay_bed(&mut self, plan: &Plan, screen: &Px, large: bool) -> (usize, bool) {
        const KEEP: std::time::Duration = std::time::Duration::from_secs(10);
        if self.full_redraw {
            return (0, false);
        }
        let mut bed = std::mem::take(&mut self.bed);
        let (masks, images, streams) = (&self.damage.masks, &self.images, &self.streams);
        let base = self.damage.globals;
        let first = plan.passes.first().map_or(&[][..], |p| &p.items[..]);
        let shapes = first.iter().map_while(|i| match *i {
            Item::Shapes { start, end, image } => Some((&plan.shapes[start as usize..end as usize], image)),
            Item::Glass(_) => None,
        });
        let hashes = shapes.flat_map(|(shapes, image)| {
            // As in `Damage::find`, and a video shows something else under the same number.
            let seen = match images.get(&image.0) {
                Some(_) => image_key(image, streams),
                None => ANY_IMAGE.0 as u64,
            };
            shapes.iter().map(move |s| {
                let mask = if s.mask == 0 { 0 } else { masks.get(s.mask as usize - 1).copied().unwrap_or(1) };
                let r = shape_extent(s).intersect(&Px::new(s.clip)).intersect(screen);
                (hash_bytes(base ^ mask ^ seen, bytemuck::bytes_of(s)), r.area())
            })
        });
        let laid = bed.lay(hashes, screen.area(), large);
        if laid.0 > 0 {
            bed.used = Some(std::time::Instant::now());
        } else if bed.used.is_some_and(|at| at.elapsed() > KEEP) {
            bed = Bed::default();
        }
        if laid.1 && bed.texture.is_none() {
            let tex = self.targets.as_ref().expect("targets exist").tex;
            bed.texture = Some(Texture::new(&self.card, "bed", tex, 1, self.scene_format, Role::Layer));
        }
        self.bed = bed;
        laid
    }

    fn ensure_half(&mut self) {
        let t = self.targets.as_mut().expect("targets exist");
        if t.half.is_none() {
            let size = (t.tex.0 / 2, t.tex.1 / 2);
            t.half = Some(Texture::new(&self.card, "half", size, 1, HALF_FORMAT, Role::Layer));
        }
    }

    /// Makes the backdrop of pass `pass`. Each pass with glass keeps its own,
    /// so glass that reads nothing new keeps what it captured before. `base` is the
    /// first level of the blur chain that its glass reads.
    fn ensure_level(&mut self, pass: usize, base: u32) {
        let t = self.targets.as_mut().expect("targets exist");
        if t.levels.get(pass).is_some_and(|l| l.as_ref().is_some_and(|l| l.base <= base)) {
            return;
        }
        let size = (t.tex.0 >> base, t.tex.1 >> base);
        let backdrop = Texture::new(&self.card, "backdrop", size, MIPS - base, self.scene_format, Role::Layer);
        while t.levels.len() <= pass {
            t.levels.push(None);
        }
        t.levels[pass] = Some(Level { backdrop, base });
        // The new backdrop holds nothing: its glass must capture.
        self.damage.valid = false;
    }

    /// Frees the backdrops of passes that have had no glass for a while, or none that reads the full
    /// size copy they hold. Each is as large as the window, and a menu over a dialog needs several
    /// that the window alone does not.
    fn release_levels(&mut self, plan: &Plan) {
        const KEEP: std::time::Duration = std::time::Duration::from_secs(10);
        let levels = &mut self.targets.as_mut().expect("targets exist").levels;
        let spare = |i: usize, l: &Level<B>| plan.passes.get(i).is_none_or(|p| p.glass.is_empty() || l.base < p.base());
        if !levels.iter().enumerate().any(|(i, l)| l.as_ref().is_some_and(|l| spare(i, l))) {
            self.spare_since = None;
        } else if self.spare_since.get_or_insert_with(std::time::Instant::now).elapsed() > KEEP {
            self.spare_since = None;
            for (i, l) in levels.iter_mut().enumerate() {
                if l.as_ref().is_some_and(|l| spare(i, l)) {
                    *l = None
                }
            }
            if levels.iter().all(Option::is_none) {
                self.targets.as_mut().expect("targets exist").half = None;
            }
        }
    }

    /// Split the command list into passes, see the module docs.
    ///
    /// Every command gets the earliest pass that still draws it after everything
    /// it overlaps. Glass additionally needs a pass after the content it covers,
    /// so that content is part of its capture. Overlap is tracked on a coarse
    /// tile grid, which keeps planning linear in the painted area.
    #[cfg(test)]
    fn plan(data: &DrawData, screen: Px, grid: &mut Grid) -> Plan {
        let mut plan = Plan::default();
        Self::plan_into(data, screen, grid, &mut plan);
        plan
    }

    /// Plans into `plan`, reusing what it holds from the last frame.
    fn plan_into(data: &DrawData, screen: Px, grid: &mut Grid, plan: &mut Plan) {
        grid.reset(screen, data.ppp);
        let Plan { passes, shapes, pass_shapes, spare } = plan;
        for mut p in passes.drain(..) {
            p.items.clear();
            p.glass.clear();
            spare.push(p);
        }
        shapes.clear();
        for s in pass_shapes.iter_mut() {
            s.clear();
        }
        let grow = |n: usize, passes: &mut Vec<Pass>, spare: &mut Vec<Pass>, pass_shapes: &mut Vec<Vec<ShapeInst>>| {
            while passes.len() <= n {
                passes.push(spare.pop().unwrap_or_default());
            }
            while pass_shapes.len() <= n {
                pass_shapes.push(Vec::new());
            }
        };
        grow(0, passes, spare, pass_shapes);
        for cmd in &data.cmds {
            match *cmd {
                Cmd::Shapes { start, end, image } => {
                    for s in &data.shapes[start as usize..end as usize] {
                        let r = shape_extent(s).intersect(&Px::new(s.clip)).intersect(&screen);
                        if r.empty() {
                            continue;
                        }
                        let (drawn, shade) = grid.query(&r);
                        let level = drawn.saturating_sub(1).max(shade);
                        grid.mark(&r, level + 1);
                        grow(level as usize, passes, spare, pass_shapes);
                        let list = &mut pass_shapes[level as usize];
                        let at = list.len() as u32;
                        list.push(*s);
                        let pass = &mut passes[level as usize];
                        match pass.items.last_mut() {
                            Some(Item::Shapes { end, image: im, .. }) if *im == image => *end = at + 1,
                            _ => pass.items.push(Item::Shapes { start: at, end: at + 1, image }),
                        }
                    }
                }
                Cmd::Glass { index, probe } => {
                    let g = &data.glasses[index as usize];
                    let body = glass_body(data, g);
                    let clip = Px::new(g.clip).intersect(&screen);
                    let b = body.grow(1.0).intersect(&clip);
                    let drawn = Px::new(g.bounds).intersect(&clip);
                    if b.empty() || drawn.empty() {
                        continue;
                    }
                    let (drawn_level, shade) = grid.query(&b);
                    let level = drawn_level.max(shade).max(1).min(MAX_PASSES as u8 - 1);
                    // Later shapes stay on top of the visible part of the shadow.
                    let mut sh = body.grow(g.shadow_radius * 0.55);
                    sh.y1 += g.shadow_y;
                    grid.shade(&sh.intersect(&clip), level);
                    grid.mark(&b, level + 1);
                    grow(level as usize, passes, spare, pass_shapes);
                    let pass = &mut passes[level as usize];
                    pass.items.push(Item::Glass(index));
                    let (lod, reach) = glass_reach(g, &b, probe != u32::MAX, data.ppp);
                    let reads = b.grow(reach).intersect(&screen);
                    let first = first_level(g, data.probes.get(probe as usize).map(|p| p.1));
                    pass.glass.push(GlassUse { index, probe, drawn, reads, lod, first });
                }
            }
        }
        for (pass, list) in passes.iter_mut().zip(pass_shapes.iter()) {
            let base = shapes.len() as u32;
            shapes.extend_from_slice(list);
            for i in &mut pass.items {
                if let Item::Shapes { start, end, .. } = i {
                    *start += base;
                    *end += base;
                }
            }
        }
    }

    /// Collect finished backdrop measurements: (key, mean, deviation).
    pub fn poll_stats(&mut self) -> &[(u64, f32, f32)] {
        self.stats_out.clear();
        if let Some((ms, large)) = self.card.poll(&mut self.results, &mut self.stats_out) {
            let s = &mut self.frame_stats.gpu_ms;
            *s = Some(s.map_or(ms, |old| old * 0.9 + ms * 0.1));
            self.frame_stats.gpu_ms_last = Some(ms);
            // A frame that redrew a small part says little about the rest.
            if self.quality == Quality::Auto && large && self.auto.feed(ms) {
                self.damage.valid = false;
                log::debug!("quality step {} after a frame of {ms:.1} ms", self.auto.step);
            }
        }
        &self.stats_out
    }

    /// Draws every frame in full when `on`, as `RUST_GLASS_FULL_REDRAW=1`
    /// does, so frame timings measure the whole window.
    pub fn set_full_redraw(&mut self, on: bool) {
        self.full_redraw = on;
    }

    /// Measurements are still in flight.
    /// Draws the inside of large blurred glass at half resolution when `on`,
    /// the default.
    pub fn set_half_resolution(&mut self, on: bool) {
        if self.half != on {
            self.half = on;
            self.damage.valid = false;
        }
    }

    /// Sets how far glass may be simplified to keep up.
    pub fn set_quality(&mut self, quality: Quality) {
        if self.quality != quality {
            if self.quality.step() != quality.step() || quality == Quality::Auto {
                self.damage.valid = false;
            }
            self.quality = quality;
            self.auto = AutoQuality::default();
        }
    }

    /// The quality step in use: 0 full, 1 reduced, 2 low.
    fn quality_step(&self) -> u32 {
        if self.quality == Quality::Auto { self.auto.step } else { self.quality.step() }
    }

    pub fn stats_pending(&self) -> bool {
        B::pending(&self.results)
    }

    /// Compares `data` with the last frame. Returns `false` when it looks the same, so that the
    /// window can keep what it shows without a [`Self::render`].
    pub fn changed(&mut self, data: &DrawData, w: u32, h: u32) -> bool {
        self.set_quality(data.quality);
        self.ensure_targets(w, h);
        let tex = self.targets.as_ref().unwrap().tex;
        let screen = Px { x0: 0.0, y0: 0.0, x1: tex.0 as f32, y1: tex.1 as f32 };
        let mut grid = std::mem::take(&mut self.grid);
        let mut plan = std::mem::take(&mut self.plan);
        Self::plan_into(data, screen, &mut grid, &mut plan);
        self.grid = grid;
        self.release_levels(&plan);
        // Backdrops for the passes with glass. A new one makes the frame full.
        for (pi, pass) in plan.passes.iter().enumerate() {
            if !pass.glass.is_empty() {
                self.ensure_level(pi, pass.base());
            }
        }
        // What was found the last time and never drawn, as in a window that is not on the screen yet, would be missing
        // for good.
        if self.full_redraw || self.found.is_some_and(|a| !a.is_empty()) {
            self.damage.valid = false;
        }
        let areas = self
            .damage
            .find(data, &plan, screen, |i| self.images.contains_key(&i.0).then(|| image_key(i, &self.streams)));
        self.plan = plan;
        self.found = Some(areas);
        if areas.is_empty() {
            let last = self.frame_stats;
            self.frame_stats = FrameStats {
                gpu_ms: last.gpu_ms,
                gpu_ms_last: last.gpu_ms_last,
                quality: last.quality,
                glasses: last.glasses,
                ..Default::default()
            };
        }
        !areas.is_empty()
    }

    /// The frame that [`Self::changed`] looked at was not drawn, so the next one is drawn in full.
    pub fn forget(&mut self) {
        self.found = None;
        self.damage.valid = false;
    }

    /// Whether the damaged regions found by [`Self::changed`] intersect the left
    /// (`0..side_px`) and right (`side_px..`) halves of a split window.
    #[cfg(target_os = "macos")]
    pub fn dirty_split(&self, side_px: u32) -> (bool, bool) {
        let Some(areas) = self.found else {
            return (true, true);
        };
        let sx = side_px as f32;
        let side = side_px > 0 && areas.iter().any(|a| a.x0 < sx);
        let main = areas.iter().any(|a| a.x1 > sx);
        (side, main)
    }

    pub fn render(&mut self, data: &DrawData, target: &B::Target, w: u32, h: u32) {
        self.render_split(data, Some(target), None, 0, w, h);
    }

    /// Renders the scene and presents to an opaque right slice (`target`, starting at
    /// `side_w` physical pixels) and/or a transparent left slice (`side_target`, `0..side_w`)
    /// in a single command buffer.
    pub fn render_split(
        &mut self,
        data: &DrawData,
        target: Option<&B::Target>,
        side_target: Option<&B::Target>,
        side_w: u32,
        w: u32,
        h: u32,
    ) {
        if self.found.is_none() {
            self.changed(data, w, h);
        }
        let step = self.quality_step();
        // Everything drawn is cut to each area in turn.
        let areas = self.found.take().unwrap_or_default();
        let area = areas.bounds();
        self.auto.frame(std::time::Instant::now());
        let mut plan = std::mem::take(&mut self.plan);
        let tex = self.targets.as_ref().unwrap().tex;
        let screen = Px { x0: 0.0, y0: 0.0, x1: tex.0 as f32, y1: tex.1 as f32 };
        let dirty = std::mem::take(&mut self.damage.dirty);
        let mut sc = std::mem::take(&mut self.scratch);
        let nothing = areas.is_empty();
        let whole = areas.iter().any(|a| a.x0 <= 0.0 && a.y0 <= 0.0 && a.x1 >= screen.x1 && a.y1 >= screen.y1);
        let large = areas.area() >= screen.area() * 0.25;
        let (bedded, lay) = if nothing { (0, false) } else { self.lay_bed(&plan, &screen, large) };
        // A part of the window is cleared by a rectangle in the clear color,
        // drawn first in the first pass.
        let mut backing = data.clear;
        if self.scene_format == SCENE_FORMAT {
            backing[3] = 1.0;
        }
        let clear = (!whole && !nothing).then(|| {
            let c = backing;
            let r = area.grow(4.0);
            plan.shapes.push(ShapeInst {
                rect: [r.x0, r.y0, r.x1, r.y1],
                uv: [0.0; 4],
                color: c,
                color2: c,
                radius: [0.0; 2],
                stroke: 0.0,
                soft: 0.0,
                clip: [r.x0, r.y0, r.x1, r.y1],
                kind: 0,
                mask: 0,
                power: 2.0,
                corners: [0.; 4],
                turn: 0.0,
            });
            plan.shapes.len() as u32 - 1
        });

        // The insides drawn at half resolution, each composited by a shape.
        let mut glasses = std::mem::take(&mut self.glass_scratch);
        glasses.clear();
        glasses.extend_from_slice(&data.glasses);
        let mut half_shapes = std::mem::take(&mut self.half_shapes);
        half_shapes.clear();
        half_shapes.resize(glasses.len(), u32::MAX);
        // Below full quality glass casts no shadow, so each element covers
        // only its body. On integrated GPUs glass costs by the pixels it
        // covers more than by its math.
        if step >= 1 {
            for g in glasses.iter_mut() {
                if g.shadow > 0.0 {
                    let body = glass_body(data, g).grow(2.0 + g.fuse * 0.3);
                    let b = Px::new(g.bounds).intersect(&body);
                    g.bounds = [b.x0, b.y0, b.x1, b.y1];
                    g.shadow = 0.0;
                }
            }
        }
        for p in &plan.passes {
            for u in &p.glass {
                let g = &mut glasses[u.index as usize];
                let Some(r) = self.half.then(|| interior(data, g, data.ppp)).flatten() else { continue };
                g.interior = [r.x0, r.y0, r.x1, r.y1];
                half_shapes[u.index as usize] = plan.shapes.len() as u32;
                plan.shapes.push(ShapeInst {
                    rect: [r.x0, r.y0, r.x1, r.y1],
                    uv: [r.x0 / screen.x1, r.y0 / screen.y1, r.x1 / screen.x1, r.y1 / screen.y1],
                    color: [1.0; 4],
                    color2: [1.0; 4],
                    radius: [0.0; 2],
                    stroke: 0.0,
                    soft: 0.0,
                    clip: g.clip,
                    kind: HALF_SHAPE,
                    mask: g.mask,
                    power: 2.0,
                    corners: [0.; 4],
                    turn: 0.0,
                });
            }
        }

        if half_shapes.iter().any(|i| *i != u32::MAX) {
            self.ensure_half();
        }
        // What each pass captures: the reads of its glass that reads again,
        // with the measurements of that glass.
        sc.captures.clear();
        sc.capture_ranges.clear();
        sc.lods.clear();
        sc.probe_list.clear();
        sc.probe_ranges.clear();
        let Scratch { captures, capture_ranges, caps, lods, probe_list, probe_ranges, rects, infos, copied } = &mut sc;
        let mut gi = 0;
        for p in &plan.passes {
            caps.clear();
            let mut lod = 0;
            let first = probe_list.len() as u32;
            for u in &p.glass {
                let again = dirty.get(gi).copied().unwrap_or(false);
                gi += 1;
                if !again || nothing {
                    continue;
                }
                // All it reads is in one of the areas.
                add_capture(caps, Capture { rect: u.reads, first: u.first() });
                lod = lod.max(u.lod);
                if u.probe != u32::MAX && probe_list.len() < MAX_PROBES as usize {
                    probe_list.push(u.probe);
                }
            }
            let start = captures.len();
            captures.extend_from_slice(caps);
            capture_ranges.push(start..captures.len());
            lods.push(lod);
            probe_ranges.push(first..probe_list.len() as u32);
        }

        let card = &mut self.card;
        card.fill(Slot::Masks, bytemuck::cast_slice(&data.masks));
        card.fill(Slot::Shapes, bytemuck::cast_slice(&plan.shapes));
        card.fill(Slot::Glasses, bytemuck::cast_slice(&glasses));
        card.fill(Slot::GShapes, bytemuck::cast_slice(&data.gshapes));
        let t = self.targets.as_ref().unwrap();
        let size = [w as f32, h as f32];
        let tex_size = [t.tex.0 as f32, t.tex.1 as f32];
        let behind = [data.clear[0], data.clear[1], data.clear[2]];
        let globals =
            Globals { size, tex_size, light: data.light, time: data.time, ppp: data.ppp, quality: step as f32, behind };
        card.fill(Slot::Globals, bytemuck::bytes_of(&globals));
        let n_probes = probe_list.len();
        if n_probes > 0 {
            rects.clear();
            rects.extend(probe_list.iter().map(|p| data.probes[*p as usize].1));
            card.fill(Slot::Probes, bytemuck::cast_slice(rects));
        }

        let passes = if nothing { &[][..] } else { &plan.passes[..] };
        infos.clear();
        infos.resize(passes.len().min(MAX_PASSES as usize) * INFO_STRIDE as usize, 0);
        for (i, r) in probe_ranges.iter().take(passes.len().min(MAX_PASSES as usize)).enumerate() {
            let info = StatInfo { tex_size, size, first: r.start, behind };
            let at = i * INFO_STRIDE as usize;
            infos[at..at + std::mem::size_of::<StatInfo>()].copy_from_slice(bytemuck::bytes_of(&info));
        }
        if n_probes > 0 {
            card.fill(Slot::Infos, infos);
        }

        card.begin(Some(&self.results));
        let mut fs = FrameStats {
            passes: passes.len() as u32,
            shapes: if nothing { 0 } else { plan.shapes.len() as u32 },
            glasses: data.glasses.len() as u32,
            gpu_ms: self.frame_stats.gpu_ms,
            gpu_ms_last: self.frame_stats.gpu_ms_last,
            captured_px: 0,
            redrawn_px: areas.area() as u64,
            kept: bedded as u32,
            quality: Quality::from_step(step),
        };
        // Everything is drawn inside the changed areas only.
        let scissor = |a: &Px| {
            let x0 = (a.x0.max(0.0) as u32).min(t.tex.0);
            let y0 = (a.y0.max(0.0) as u32).min(t.tex.1);
            let x1 = (a.x1.max(0.0).ceil() as u32).min(t.tex.0);
            let y1 = (a.y1.max(0.0).ceil() as u32).min(t.tex.1);
            (x0, y0, x1.saturating_sub(x0).max(1), y1.saturating_sub(y0).max(1))
        };

        let color = {
            let c = backing.map(f64::from);
            [c[0] * c[3], c[1] * c[3], c[2] * c[3], c[3]]
        };
        let bed = self.bed.texture.as_ref().filter(|_| bedded > 0);
        if let Some(bed) = bed.filter(|_| lay) {
            card.pass("bed", Onto::Level(&bed.raw, 0), Some(color), (false, false));
            card.shapes(false);
            for item in &plan.passes[0].items {
                let Item::Shapes { start, end, image } = *item else { break };
                let end = end.min(bedded as u32);
                let img = self.images.get(&image.0).or_else(|| self.images.get(&ANY_IMAGE.0));
                if let (true, Some(t)) = (start < end, img) {
                    card.picture(&t.raw);
                    card.draw(4, start..end);
                }
            }
        }

        for (pi, p) in passes.iter().enumerate() {
            let level = t.levels.get(pi).and_then(Option::as_ref);
            copied.clear();
            if let Some(lv) = level {
                for cap in &captures[capture_ranges[pi].clone()] {
                    let c = cap.rect;
                    let align = |v: f32| (v.max(0.0) as u32) / PAD * PAD;
                    let x0 = align(c.x0).min(t.tex.0);
                    let y0 = align(c.y0).min(t.tex.1);
                    let x1 = (c.x1.max(0.0).ceil() as u32).next_multiple_of(PAD).min(t.tex.0);
                    let y1 = (c.y1.max(0.0).ceil() as u32).next_multiple_of(PAD).min(t.tex.1);
                    if x1 > x0 && y1 > y0 && cap.first > 0 {
                        // Filtered from the scene in the first blur step.
                        fs.captured_px += ((x1 - x0) as u64 * (y1 - y0) as u64) >> (2 * cap.first);
                        copied.push((x0, y0, x1, y1, cap.first));
                    } else if x1 > x0 && y1 > y0 {
                        fs.captured_px += (x1 - x0) as u64 * (y1 - y0) as u64;
                        card.copy(&t.scene.raw, &lv.backdrop.raw, (x0, y0), (x1 - x0, y1 - y0));
                        copied.push((x0, y0, x1, y1, 0));
                    }
                }
                if !copied.is_empty() {
                    for lod in 1..=lods[pi] {
                        card.pass("blur", Onto::Level(&lv.backdrop.raw, lod - lv.base), None, (false, false));
                        let mut from_scene = None;
                        for &(x0, y0, x1, y1, first) in copied.iter() {
                            // A capture without the full size copy reads the
                            // scene for its first level.
                            let scene = lod == 1 && first == 1;
                            if from_scene != Some(scene) {
                                from_scene = Some(scene);
                                let (from, level) =
                                    if scene { (&t.scene, 0) } else { (&lv.backdrop, lod - 1 - lv.base) };
                                card.filter(Filter::Blur, &from.raw, level);
                            }
                            let (sx0, sx1) = level_span(x0, x1, t.tex.0, lod);
                            let (sy0, sy1) = level_span(y0, y1, t.tex.1, lod);
                            if sx1 > sx0 && sy1 > sy0 {
                                card.cut(sx0, sy0, sx1 - sx0, sy1 - sy0);
                                card.draw(3, 0..1);
                            }
                        }
                    }
                    let probes = probe_ranges[pi].clone();
                    if !probes.is_empty() && pi < MAX_PASSES as usize {
                        card.measure(&lv.backdrop.raw, pi, probes.len() as u32);
                    }
                }
            }
            // The insides of this pass at half resolution, inside the changed
            // area grown by the reach of the filter that scales them up.
            let halves = p.glass.iter().any(|u| half_shapes[u.index as usize] != u32::MAX);
            let (hw, hh) = (t.tex.0 / 2, t.tex.1 / 2);
            if let (Some(lv), true) = (level, halves && hw > 0 && hh > 0) {
                let half = t.half.as_ref().expect("made for this frame");
                card.pass("half", Onto::Level(&half.raw, 0), None, (false, false));
                card.glass(true, &lv.backdrop.raw);
                for a in areas.iter() {
                    let x0 = ((a.x0 - 6.0).max(0.0) as u32 / 2).min(hw);
                    let y0 = ((a.y0 - 6.0).max(0.0) as u32 / 2).min(hh);
                    let x1 = ((a.x1 + 6.0).max(0.0) as u32).div_ceil(2).min(hw);
                    let y1 = ((a.y1 + 6.0).max(0.0) as u32).div_ceil(2).min(hh);
                    if x1 <= x0 || y1 <= y0 {
                        continue;
                    }
                    card.cut(x0, y0, x1 - x0, y1 - y0);
                    for u in &p.glass {
                        if half_shapes[u.index as usize] != u32::MAX && u.drawn.intersects(a) {
                            card.draw(4, u.index..u.index + 1);
                        }
                    }
                }
            }
            card.pass("scene", Onto::Level(&t.scene.raw, 0), (pi == 0 && whole).then_some(color), (pi == 0, false));
            let mut mode = 0;
            for area in areas.iter() {
                let (sx, sy, sw, sh) = scissor(area);
                card.cut(sx, sy, sw, sh);
                let bed = bed.filter(|_| pi == 0);
                if let Some(bed) = bed {
                    mode = 0;
                    card.filter(Filter::Bed, &bed.raw, 0);
                    card.draw(3, 0..1);
                } else if let (0, Some(c)) = (pi, clear)
                    && let Some(plain) = self.images.get(&0)
                {
                    mode = 0;
                    card.shapes(true);
                    card.picture(&plain.raw);
                    card.draw(4, c..c + 1);
                }
                for item in &p.items {
                    match *item {
                        Item::Shapes { start, end, image } => {
                            // What the bed shows is there.
                            let start = if bed.is_some() { start.max(bedded as u32) } else { start };
                            if start >= end {
                                continue;
                            }
                            if mode != 1 {
                                mode = 1;
                                card.shapes(false);
                            }
                            let img = self.images.get(&image.0).or_else(|| self.images.get(&ANY_IMAGE.0));
                            if let Some(t) = img {
                                card.picture(&t.raw);
                                card.draw(4, start..end);
                            }
                        }
                        Item::Glass(index) => {
                            let g = &data.glasses[index as usize];
                            let vis = Px::new(g.bounds).intersect(&Px::new(g.clip)).intersect(area);
                            let Some(lv) = level else { continue };
                            if vis.empty() {
                                continue;
                            }
                            let half = half_shapes[index as usize];
                            if half != u32::MAX {
                                if mode != 1 {
                                    card.shapes(false);
                                }
                                card.picture(&t.half.as_ref().expect("made for this frame").raw);
                                card.draw(4, half..half + 1);
                                mode = 1;
                            }
                            if mode != 2 {
                                mode = 2;
                                card.glass(false, &lv.backdrop.raw);
                            }
                            card.draw(10, index..index + 1);
                        }
                    }
                }
            }
        }

        // Low 16 bits carry the corner radius; high 16 bits carry the x offset in pixels.
        let corner = (self.corner.max(0.0).round() as u32).min(0xFFFF);
        if let Some(target) = target {
            // Without scene passes the frame starts here.
            let time = (passes.is_empty(), side_target.is_none());
            card.pass("present", Onto::Window(target), Some([0., 0., 0., 1.]), time);
            card.filter(Filter::Present, &t.scene.raw, 0);
            let inst = ((side_w.min(0xFFFF)) << 16) | corner;
            card.draw(3, inst..inst + 1);
        }
        if let Some(side_view) = side_target {
            card.pass(
                "present_side",
                Onto::Window(side_view),
                Some([0.; 4]),
                (passes.is_empty() && target.is_none(), true),
            );
            card.filter(Filter::Present, &t.scene.raw, 0);
            card.draw(3, corner..corner + 1);
        }
        let mut keys = probe_list.iter().map(|p| data.probes[*p as usize].0);
        card.end(Some(&mut self.results), &mut keys, large);
        self.frame_stats = fs;
        self.glass_scratch = glasses;
        self.half_shapes = half_shapes;
        self.plan = plan;
        self.scratch = sc;
        self.damage.dirty = dirty;
    }
}

#[cfg(target_os = "macos")]
impl Engine<web::Web> {
    /// Switches the internal scene texture format between 8-bit RGBA (when a
    /// transparent slice needs alpha) and 10-bit RGB (when opaque), keeping all
    /// uploaded images and glyph atlases intact.
    pub fn set_scene_alpha(&mut self, alpha: bool) {
        let format = if alpha { CLEAR_FORMAT } else { SCENE_FORMAT };
        if self.scene_format == format {
            return;
        }
        self.scene_format = format;
        self.card.set_scene_format(format);
        self.targets = None;
        self.bed = Bed::default();
        self.damage.valid = false;
    }

    /// Whether the scene texture preserves full 8-bit alpha for transparent presentation.
    pub fn has_scene_alpha(&self) -> bool {
        self.scene_format == CLEAR_FORMAT
    }
}

/// Box filtered half size image.
fn halve(src: &[u8], w: u32, h: u32) -> (u32, u32, Vec<u8>) {
    let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
    let mut out = Vec::with_capacity((nw * nh * 4) as usize);
    if w % 2 == 0 && h % 2 == 0 {
        let stride = w as usize * 4;
        for pair in src.chunks_exact(stride * 2) {
            let (top, bottom) = pair.split_at(stride);
            for (a, b) in top.as_chunks::<8>().0.iter().zip(bottom.as_chunks::<8>().0) {
                let pixel = [0, 1, 2, 3].map(|c| {
                    let sum = u16::from(a[c]) + u16::from(a[c + 4]) + u16::from(b[c]) + u16::from(b[c + 4]);
                    ((sum + 2) / 4) as u8
                });
                out.extend_from_slice(&pixel);
            }
        }
        return (nw, nh, out);
    }
    // A pixel of an odd size covers parts of three.
    let parts = |n: u32, half: u32| -> Vec<[(u32, u64); 3]> {
        let part = |x: u32, k: u32| {
            let i = (x * n / half + k).min(n - 1);
            let from = (x * n).max(i * half);
            (i, ((x + 1) * n).min((i + 1) * half).saturating_sub(from) as u64)
        };
        (0..half).map(|x| [0, 1, 2].map(|k| if x * n / half + k < n { part(x, k) } else { (0, 0) })).collect()
    };
    let (columns, rows) = (parts(w, nw), parts(h, nh));
    let all = w as u64 * h as u64;
    for row in &rows {
        for column in &columns {
            // Share footprint and index calculations across all four channels.
            let mut sums = [all / 2; 4];
            for (y, a) in row.iter().filter(|p| p.1 > 0) {
                for (x, b) in column.iter().filter(|p| p.1 > 0) {
                    let i = ((y * w + x) * 4) as usize;
                    for (sum, &v) in sums.iter_mut().zip(&src[i..i + 4]) {
                        *sum += a * b * u64::from(v);
                    }
                }
            }
            out.extend_from_slice(&sums.map(|sum| (sum / all) as u8));
        }
    }
    (nw, nh, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(glass_wgpu))]
    use super::d3d11::Dx11 as Any;
    #[cfg(glass_wgpu)]
    use super::web::Web as Any;
    use crate::paint::GShapeInst;

    fn glass_at(data: &mut DrawData, x: f32, probe: bool) {
        let mut g: GlassInst = Zeroable::zeroed();
        g.clip = [-1e6, -1e6, 1e6, 1e6];
        g.magnify = 1.0;
        g.shape_start = data.gshapes.len() as u32;
        g.shape_count = 1;
        let mut s: GShapeInst = Zeroable::zeroed();
        s.center = [x, 50.0];
        s.half = [20.0, 20.0];
        g.bounds = [x - 20.0, 30.0, x + 20.0, 70.0];
        data.gshapes.push(s);
        let p = if probe {
            data.probes.push((1, [0.0; 4]));
            data.probes.len() as u32 - 1
        } else {
            u32::MAX
        };
        data.cmds.push(Cmd::Glass { index: data.glasses.len() as u32, probe: p });
        data.glasses.push(g);
    }

    const SCREEN: Px = Px { x0: 0.0, y0: 0.0, x1: 400.0, y1: 400.0 };

    #[test]
    fn only_large_blurred_glass_has_an_inside_at_half_resolution() {
        let mut d = DrawData { ppp: 1.0, ..Default::default() };
        glass_at(&mut d, 200.0, false);
        let sized = |d: &mut DrawData, half: f32, blur: f32| {
            d.gshapes[0].half = [half, half];
            d.gshapes[0].radius = [12.0, 12.0];
            d.glasses[0].blur = blur;
            d.glasses[0].opacity = 1.0;
            d.glasses[0].inner_height = 10.0;
            d.glasses[0].rim_width = 1.0;
        };
        sized(&mut d, 150.0, 10.0);
        let r = interior(&d, &d.glasses[0], 1.0).expect("a large blurred panel has an inside");
        // Whole pixels, inside the body by the curved edge and the rim.
        assert_eq!(r.x0, r.x0.round());
        assert!(r.x0 >= 50.0 + 10.0 + 8.0 && r.x1 <= 350.0 - 18.0, "{r:?}");
        // Clear glass shows sharp content through its middle.
        sized(&mut d, 150.0, 1.0);
        assert!(interior(&d, &d.glasses[0], 1.0).is_none());
        // A button is too small to gain from it.
        sized(&mut d, 30.0, 10.0);
        assert!(interior(&d, &d.glasses[0], 1.0).is_none());
    }

    #[test]
    fn automatic_quality_steps_down_on_slow_frames_and_back_up_with_room() {
        let mut q = AutoQuality::default();
        let over = Quality::AUTO_BUDGET_MS + 4.0;
        // A few slow frames are not enough.
        for _ in 1..AUTO_OVER {
            assert!(!q.feed(over));
        }
        assert!(q.feed(over));
        assert_eq!(q.step, 1);
        // A frame within the budget restarts the count.
        for _ in 1..AUTO_OVER {
            q.feed(over);
        }
        q.feed(Quality::AUTO_BUDGET_MS - 1.0);
        assert!(!q.feed(over));
        // Frames with little room keep the step; plenty of room brings it back.
        for _ in 0..500 {
            q.feed(Quality::AUTO_BUDGET_MS * 0.8);
        }
        assert_eq!(q.step, 1);
        let fast = Quality::AUTO_BUDGET_MS * 0.3;
        let ups = (0..AUTO_UNDER).filter(|_| q.feed(fast)).count();
        assert_eq!((ups, q.step), (1, 0));
    }

    #[test]
    fn slow_frames_while_the_gpu_wakes_up_keep_full_quality() {
        // The first frames after a pause take twice as long while the GPU
        // clocks up. They must not step down, but slow frames after them do.
        let mut q = AutoQuality::default();
        let start = std::time::Instant::now();
        let slow = Quality::AUTO_BUDGET_MS * 1.8;
        for i in 0..AUTO_WARM {
            q.frame(start + std::time::Duration::from_millis(16 * i as u64));
            assert!(!q.feed(slow));
        }
        assert_eq!(q.step, 0);
        let changed = (0..AUTO_OVER).filter(|_| q.feed(slow)).count();
        assert_eq!((changed, q.step), (1, 1));
        // A pause starts the warm up again.
        q.frame(start + std::time::Duration::from_secs(5));
        assert!(!(0..AUTO_WARM).any(|_| q.feed(slow)));
    }

    fn plan(d: &DrawData) -> Plan {
        Engine::<Any>::plan(d, SCREEN, &mut Grid::default())
    }

    fn probes(p: &Pass) -> Vec<u32> {
        p.glass.iter().filter(|u| u.probe != u32::MAX).map(|u| u.probe).collect()
    }

    fn shape_at(data: &mut DrawData, x: f32, w: f32) {
        let mut s: ShapeInst = Zeroable::zeroed();
        s.rect = [x, 45.0, x + w, 55.0];
        s.clip = [-1e6, -1e6, 1e6, 1e6];
        let at = data.shapes.len() as u32;
        data.shapes.push(s);
        data.cmds.push(Cmd::Shapes { start: at, end: at + 1, image: ImageId(0) });
    }

    #[test]
    fn halving_averages_and_stops_at_one_pixel() {
        let (w, h, px) = halve(&[0, 0, 0, 255, 200, 100, 50, 255], 2, 1);
        assert_eq!((w, h), (1, 1));
        assert_eq!(px, [100, 50, 25, 255]);
    }

    #[test]
    fn even_mips_average_each_channel_with_rounding() {
        let src = [
            0, 1, 2, 255, 1, 2, 3, 255, 4, 5, 6, 7, 8, 9, 10, 11, 0, 0, 0, 255, 0, 0, 0, 255, 12, 13, 14, 15, 16, 17,
            18, 19,
        ];
        assert_eq!(halve(&src, 4, 2), (2, 1, vec![0, 1, 1, 255, 10, 11, 12, 13]));
    }

    #[test]
    fn halving_an_odd_size_keeps_the_far_edge() {
        let gray = |v: &[u8]| v.iter().flat_map(|v| [*v, *v, *v, 255]).collect::<Vec<u8>>();
        let line = gray(&[0, 0, 255]);
        assert_eq!(halve(&line, 3, 1), (1, 1, gray(&[85])));
        assert_eq!(halve(&line, 1, 3), (1, 1, gray(&[85])));
        // Two and a half pixels each.
        assert_eq!(halve(&gray(&[0, 0, 100, 200, 250]), 5, 1), (2, 1, gray(&[20, 200])));
        // One color stays that color, whatever the size.
        for (w, h) in [(7, 5), (640, 3), (1, 1), (2, 9)] {
            let (nw, nh, px) = halve(&gray(&vec![99; w * h]), w as u32, h as u32);
            assert_eq!(px, gray(&vec![99; (nw * nh) as usize]), "{w}x{h}");
        }
    }

    #[test]
    fn an_image_that_is_removed_is_drawn_over() {
        let mut d = DrawData { ppp: 1.0, ..Default::default() };
        shape_at(&mut d, 100.0, 50.0);
        d.cmds = vec![Cmd::Shapes { start: 0, end: 1, image: ImageId(7) }];
        let mut damage = Damage::default();
        let mut found = |there: bool| !damage.find(&d, &plan(&d), SCREEN, |i| there.then_some(i.0 as u64)).is_empty();
        assert_eq!([true, true, false, false].map(&mut found), [true, false, true, false]);
    }

    #[test]
    fn separate_glass_shares_one_capture() {
        let mut d = DrawData { ppp: 1.0, ..Default::default() };
        glass_at(&mut d, 50.0, true);
        glass_at(&mut d, 150.0, true);
        let p = plan(&d);
        assert_eq!(p.passes.len(), 2);
        assert_eq!(probes(&p.passes[1]), [0, 1]);
    }

    #[test]
    fn stacked_glass_gets_its_own_capture() {
        let mut d = DrawData { ppp: 1.0, ..Default::default() };
        glass_at(&mut d, 50.0, true);
        glass_at(&mut d, 55.0, true);
        let p = plan(&d);
        assert_eq!(p.passes.len(), 3);
        assert_eq!(probes(&p.passes[1]), [0]);
        assert_eq!(probes(&p.passes[2]), [1]);
    }

    #[test]
    fn offscreen_glass_costs_nothing() {
        let mut d = DrawData { ppp: 1.0, ..Default::default() };
        glass_at(&mut d, -500.0, true);
        glass_at(&mut d, 50.0, true);
        let p = plan(&d);
        assert_eq!(p.passes.len(), 2);
        assert_eq!(probes(&p.passes[1]), [1]);
    }

    #[test]
    fn track_and_thumb_pairs_do_not_chain() {
        // Track, thumb, track, thumb: later tracks move before all thumbs.
        let mut d = DrawData { ppp: 1.0, ..Default::default() };
        for x in [60.0, 200.0, 340.0] {
            shape_at(&mut d, x - 40.0, 80.0);
            glass_at(&mut d, x, true);
        }
        assert_eq!(plan(&d).passes.len(), 2);
    }

    #[test]
    fn label_stays_above_its_glass() {
        let mut d = DrawData { ppp: 1.0, ..Default::default() };
        glass_at(&mut d, 50.0, true);
        shape_at(&mut d, 45.0, 10.0);
        let p = plan(&d);
        assert!(matches!(p.passes[1].items[..], [Item::Glass(0), Item::Shapes { .. }]));
    }

    #[test]
    fn far_apart_glass_gets_separate_captures() {
        let mut d = DrawData { ppp: 1.0, ..Default::default() };
        glass_at(&mut d, 50.0, true);
        glass_at(&mut d, 350.0, true);
        let p = plan(&d);
        let mut caps = Vec::new();
        for u in &p.passes[1].glass {
            add_capture(&mut caps, Capture { rect: u.reads, first: u.first });
        }
        assert_eq!(caps.len(), 2);
    }

    #[test]
    fn l_shaped_glass_does_not_capture_the_empty_middle() {
        let mut caps = Vec::new();
        // Bottom floating bar + full-height right sheet meeting at the bottom-right corner.
        let bar = Px { x0: 400.0, y0: 1950.0, x1: 3250.0, y1: 2272.0 };
        let sheet = Px { x0: 3200.0, y0: 0.0, x1: 4096.0, y1: 2272.0 };
        let clear = Px { x0: 3220.0, y0: 20.0, x1: 3320.0, y1: 120.0 };
        add_capture(&mut caps, Capture { rect: bar, first: 1 });
        add_capture(&mut caps, Capture { rect: sheet, first: 1 });
        add_capture(&mut caps, Capture { rect: clear, first: 0 });
        assert_eq!(caps.len(), 3, "bar, sheet and clear button must stay separate: {caps:?}");
        let total_px: f32 = caps.iter().map(|c| c.rect.area() / (1u32 << (2 * c.first)) as f32).sum();
        assert!(total_px < 1_000_000.0, "captured {total_px:.0} px instead of skipping the empty middle");
    }

    /// What [`Damage::find`] found, with the glass that reads again.
    struct Seen {
        area: Px,
        dirty: Vec<bool>,
    }

    #[test]
    fn damage_covers_what_changed_and_the_glass_that_sees_it() {
        let screen = Px { x0: 0.0, y0: 0.0, x1: 1024.0, y1: 512.0 };
        let frame = |x: f32| {
            let mut d = DrawData { ppp: 1.0, ..Default::default() };
            shape_at(&mut d, x, 10.0);
            glass_at(&mut d, 600.0, true);
            d
        };
        let mut damage = Damage::default();
        let mut find = |d: &DrawData| {
            let found =
                damage.find(d, &Engine::<Any>::plan(d, screen, &mut Grid::default()), screen, |i| Some(i.0 as u64));
            (!found.is_empty()).then(|| Seen { area: found.bounds(), dirty: damage.dirty.clone() })
        };
        // The first frame is drawn in full.
        let first = find(&frame(100.0)).unwrap();
        assert_eq!(first.area.area(), screen.area());
        assert_eq!(first.dirty, [true]);
        // Nothing changed.
        assert!(find(&frame(100.0)).is_none());
        // The shape moved, far from the glass: only its tiles, and the glass
        // keeps its backdrop.
        let far = find(&frame(110.0)).unwrap();
        assert!(far.area.x0 <= 100.0 && far.area.x1 >= 121.0 && far.area.x1 < 400.0, "{:?}", far.area);
        assert_eq!(far.dirty, [false]);
        // It moved under what the glass reads: the glass reads again, and all
        // it reads is drawn again.
        let near = find(&frame(570.0)).unwrap();
        assert_eq!(near.dirty, [true]);
        assert!(near.area.x0 <= 570.0 && near.area.x1 >= 620.0, "{:?}", near.area);
    }

    #[test]
    fn changes_far_apart_are_drawn_on_their_own() {
        let screen = Px { x0: 0.0, y0: 0.0, x1: 2048.0, y1: 512.0 };
        let frame = |by: f32| {
            let mut d = DrawData { ppp: 1.0, ..Default::default() };
            shape_at(&mut d, 100.0 + by, 10.0);
            shape_at(&mut d, 1800.0 + by, 10.0);
            d
        };
        let mut damage = Damage::default();
        let mut find = |d: &DrawData| {
            damage.find(d, &Engine::<Any>::plan(d, screen, &mut Grid::default()), screen, |i| Some(i.0 as u64))
        };
        find(&frame(0.0));
        let areas = find(&frame(5.0));
        assert_eq!(areas.iter().count(), 2, "{areas:?}");
        assert!(areas.area() < areas.bounds().area() * 0.2);
    }

    #[test]
    fn areas_stay_apart_and_cover_everything() {
        // A fixed run of numbers that looks random.
        let mut seed = 7u32;
        let mut next = |n: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            ((seed >> 16) % n) as f32
        };
        let screen = Px { x0: 0.0, y0: 0.0, x1: 1984.0, y1: 1216.0 };
        for _ in 0..300 {
            let mut areas = Areas::default();
            let mut added = Vec::new();
            for _ in 0..12 {
                let (x0, y0) = (next(1900), next(1100));
                let r = Px { x0, y0, x1: x0 + 1.0 + next(300), y1: y0 + 1.0 + next(200) }.intersect(&screen);
                areas.add(r);
                added.push(r);
            }
            let areas = areas.within(&screen);
            for r in &added {
                let holds = |a: &Px| a.union(r).area() == a.area();
                assert!(areas.iter().any(holds), "{r:?} is in none of {areas:?}");
            }
            let list: Vec<&Px> = areas.iter().collect();
            for (i, a) in list.iter().enumerate() {
                assert!(list[i + 1..].iter().all(|b| !a.grow(PAD as f32).intersects(b)), "{areas:?}");
            }
        }
    }

    #[test]
    fn a_label_on_glass_does_not_make_it_read_again() {
        let screen = Px { x0: 0.0, y0: 0.0, x1: 1024.0, y1: 512.0 };
        // Glass with a label drawn over it, in a later pass.
        let frame = |shade: f32| {
            let mut d = DrawData { ppp: 1.0, ..Default::default() };
            glass_at(&mut d, 600.0, true);
            shape_at(&mut d, 595.0, 10.0);
            d.shapes.last_mut().unwrap().color = [shade, 0.0, 0.0, 1.0];
            d
        };
        let mut damage = Damage::default();
        let mut find = |d: &DrawData| {
            let found =
                damage.find(d, &Engine::<Any>::plan(d, screen, &mut Grid::default()), screen, |i| Some(i.0 as u64));
            (!found.is_empty()).then(|| Seen { area: found.bounds(), dirty: damage.dirty.clone() })
        };
        find(&frame(0.0));
        let changed = find(&frame(1.0)).unwrap();
        assert_eq!(changed.dirty, [false]);
    }

    #[test]
    fn blurred_glass_skips_the_sharp_copy() {
        let mut g: GlassInst = Zeroable::zeroed();
        // Clear glass reads the sharp backdrop.
        g.blur = 1.0;
        assert_eq!(first_level(&g, None), 0);
        // Blurred glass does not, even with a lens.
        g.blur = 6.0;
        g.inner_amount = 4.0;
        assert_eq!(first_level(&g, None), 1);
        assert_eq!(first_level(&g, Some([0.0, 0.0, 40.0, 40.0])), 1);
        // A small measured rectangle reads the sharp level.
        assert_eq!(first_level(&g, Some([0.0, 0.0, 10.0, 10.0])), 0);
        // A capture shared with clear glass keeps the copy.
        let mut caps = Vec::new();
        add_capture(&mut caps, Capture { rect: Px::new([0.0, 0.0, 100.0, 100.0]), first: 1 });
        add_capture(&mut caps, Capture { rect: Px::new([90.0, 0.0, 200.0, 100.0]), first: 0 });
        assert_eq!(caps.len(), 1);
        assert_eq!(caps[0].first, 0);
    }

    #[test]
    fn shape_between_two_glasses_is_refracted() {
        let mut d = DrawData { ppp: 1.0, ..Default::default() };
        glass_at(&mut d, 50.0, true);
        shape_at(&mut d, 45.0, 10.0);
        glass_at(&mut d, 50.0, true);
        let p = plan(&d);
        assert_eq!(p.passes.len(), 3);
        assert!(matches!(p.passes[2].items[..], [Item::Glass(1)]));
    }
}
