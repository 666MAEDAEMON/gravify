//! Pictures on the graphics card. Pages ask for one by address and size in every frame that shows it. What is missing is
//! requested once, uploads are spread over frames, those on the screen first, and what was not shown for the longest
//! time is freed first.

use gravify_model::{ImageSet, RgbColor};
use gravify_state::{Picture, PictureAnswer, PictureRequest};
use rust_glass::{Context, Id, ImageId, Vec2};
use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Allow one oversize cover. Ten 172 px covers arriving together otherwise cost
/// almost a full 240 Hz frame in mip generation and DX12 writes alone.
const UPLOAD_PER_FRAME: usize = 384 << 10;
const IMAGES_PER_FRAME: usize = 6;
/// The same for what is not on the screen yet.
const AHEAD_PER_FRAME: usize = 192 << 10;
const AHEAD_IMAGES_PER_FRAME: usize = 3;
/// Pixels that are on their way or wait for their upload and are not on the screen. More is asked for as these arrive.
const AHEAD_WAITING: usize = 6 << 20;
/// Several screens. What is dropped comes back from the disk within a few frames.
const KEEP: usize = 24 << 20;
/// A box that is being resized asks for its exact size once it stands still. Until then it shows another size.
const SETTLED: f64 = 0.1;
/// The longer side of the picture that stands in while a large one is downloaded for the first time.
const PREVIEW: u32 = 64;
/// Up to this side a picture is small enough to come without one, which would only take its place on the line.
const NO_PREVIEW: u32 = 320;
/// So many pictures keep their color, in about 100 KB.
const COLORS: usize = 4096;

/// The same for all sizes of one picture. The server puts the size into the first 16 of 40 digits.
fn motif(url: &str) -> u64 {
    let name = url.rsplit('/').next().unwrap_or(url);
    let hex = name.bytes().all(|c| c.is_ascii_hexdigit());
    let mut h = std::hash::DefaultHasher::new();
    let same = match name.len() {
        40 if hex => &name[16..],
        // Four covers in one: `mosaic.scdn.co/300/` and their names in a row.
        41.. if hex => name,
        _ => url,
    };
    same.hash(&mut h);
    h.finish()
}

/// What a picture ahead counts until it is on the graphics card. The least keeps the number of requests down, too.
fn on_the_way(r: &PictureRequest) -> usize {
    (r.px.0 as usize * r.px.1 as usize * 4).max(64 << 10)
}

/// With its smaller levels. Graphics memory is given out in pieces of 64 KiB, so a cover of 60 px, 19 KiB of pixels,
/// takes as much as one of 110 px.
fn texture_bytes(mut w: u32, mut h: u32) -> usize {
    let mut bytes = 0;
    loop {
        bytes += w as usize * h as usize * 4;
        if w == 1 && h == 1 {
            return bytes.next_multiple_of(64 << 10);
        }
        w = (w / 2).max(1);
        h = (h / 2).max(1);
    }
}

/// Seconds until a picture that could not be loaded is asked for again. Doubles with every failure.
const FAILED: f64 = 30.;
/// How often it is asked for again.
const FAILURES: u32 = 6;

struct Entry {
    image: Option<ImageId>,
    px: (u32, u32),
    bytes: usize,
    /// The last frame of each window that showed it or had it just outside.
    used: [u64; 2],
    /// The last frame of each window that showed it.
    drawn: [u64; 2],
    failed: bool,
    /// How often in a row it could not be loaded.
    failures: u32,
    motif: u64,
    ask: Ask,
}

impl Entry {
    fn new(motif: u64, ask: Ask) -> Self {
        Self { image: None, px: (0, 0), bytes: 0, used: [0; 2], drawn: [0; 2], failed: false, failures: 0, motif, ask }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Ask {
    /// At this time, when it is still wanted then.
    At(f64),
    /// It is just outside the view.
    Ahead,
    Done,
}

/// In the last frame of one of the windows. The other one still shows what it drew last.
fn current(frames: &[u64; 2], shown: &[u64; 2]) -> bool {
    (0..2).any(|i| shown[i] != 0 && frames[i] == shown[i])
}

#[derive(Clone, Copy, Default)]
struct ScrollTrack {
    pos: f32,
    time: f64,
    velocity: f32,
}

#[derive(Default)]
pub struct Pictures {
    pub(crate) icon_previews: [Option<ImageId>; 2],
    pub(crate) header_grain: Option<ImageId>,
    entries: HashMap<PictureRequest, Entry>,
    arrived: VecDeque<PictureAnswer>,
    wanted: Vec<PictureRequest>,
    previews: HashMap<PictureRequest, PictureRequest>,
    ahead: Vec<PictureRequest>,
    /// The same, when everything else ahead has been asked for.
    aside: Vec<PictureRequest>,
    /// Of the page that the pointer rests on.
    hovered: Option<PictureRequest>,
    prefetch_urls: Vec<Arc<str>>,
    prefetch_seen: HashSet<Arc<str>>,
    keep: Option<Vec<PictureRequest>>,
    scrolls: HashMap<Id, ScrollTrack>,
    /// Of what was on the graphics card once. It stays when the picture has gone.
    colors: HashMap<u64, RgbColor>,
    bytes: usize,
    /// Of what was asked for ahead and is not on the graphics card yet.
    coming: usize,
    frame: u64,
    /// The last frame of the main window, and of the miniplayer while it is open.
    shown: [u64; 2],
    /// The one before that of the window that is being drawn.
    before: u64,
    window: usize,
    /// Asked for by [`Self::pixels`].
    raw: Option<(PictureRequest, Option<Option<Picture>>)>,
    /// While a painted copy of a page is on the screen: the last frame before that.
    held: Option<u64>,
    scale: f32,
    asleep: bool,
}

impl Pictures {
    /// Call after [`Self::begin`] with the window that is being drawn.
    pub(crate) fn drawing(&mut self, mini: bool) {
        self.window = usize::from(mini);
        self.before = self.shown[self.window];
        self.shown[self.window] = self.frame;
        let coming = self.entries.iter().filter(|(_, e)| e.image.is_none() && !e.failed && e.ask == Ask::Ahead);
        self.coming = coming.map(|(r, _)| on_the_way(r)).sum();
    }

    /// Call after [`Self::drawing`]. A page that was left is still painted, from a copy that asks for no pictures.
    pub(crate) fn hold(&mut self, on: bool) {
        self.held = on.then(|| self.held.unwrap_or(self.before));
    }

    pub fn miniplayer_closed(&mut self) {
        self.shown[1] = 0;
    }

    /// Uploaded covers including mip levels and RGBA bytes waiting for upload, respectively.
    pub fn memory_bytes(&self) -> (usize, usize) {
        (self.bytes, self.arrived.iter().filter_map(|a| a.picture.as_ref()).map(|p| p.rgba.capacity()).sum())
    }

    /// What the last frame showed, and whether it stood there in its own size.
    pub fn on_screen(&self) -> impl Iterator<Item = (&PictureRequest, bool)> {
        let shown = self.entries.iter().filter(|(_, e)| current(&e.drawn, &self.shown) && !e.failed);
        shown.map(|(request, e)| (request, e.image.is_some()))
    }

    fn seen(&self, request: &PictureRequest) -> bool {
        self.entries.get(request).is_some_and(|e| current(&e.drawn, &self.shown))
    }

    /// The runtime delivers.
    pub fn deliver(&mut self, answer: PictureAnswer) {
        if self.asleep {
            return;
        }
        let ahead = |r: &PictureRequest| self.entries.contains_key(r) && !self.seen(r);
        let bytes = |a: &PictureAnswer| a.picture.as_ref().map_or(0, |p| p.rgba.len());
        if bytes(&answer) > 0 && ahead(&answer.request) {
            let waiting: usize = self.arrived.iter().filter(|a| ahead(&a.request)).map(bytes).sum();
            if waiting >= AHEAD_WAITING {
                // Asked for again when there is room.
                self.entries.remove(&answer.request);
                return;
            }
        }
        self.arrived.push_back(answer);
    }

    /// Call before drawing.
    pub fn begin(&mut self, ctx: &mut Context) {
        self.frame += 1;
        self.scale = ctx.pixels_per_point;
        self.asleep = false;
        if self.arrived.is_empty() {
            return;
        }
        // Boxes on the screen with nothing in them. Any size of their picture is welcome.
        let bare = |e: &&Entry| e.image.is_none() && current(&e.drawn, &self.shown);
        let bare: HashSet<u64> = self.entries.values().filter(bare).map(|e| e.motif).collect();
        let mut arrived = std::mem::take(&mut self.arrived);
        let raw = self.raw.as_ref().map(|(r, _)| r);
        let urgent = |a: &PictureAnswer| {
            self.seen(&a.request) || raw == Some(&a.request) || bare.contains(&motif(&a.request.url))
        };
        let first = arrived.iter().filter(|a| urgent(a)).count();
        if first < arrived.len() {
            arrived.make_contiguous().sort_by_cached_key(|a| !urgent(a));
        }
        let (mut left, mut slots, mut spent) = (UPLOAD_PER_FRAME, IMAGES_PER_FRAME, false);
        let mut number = 0;
        while let Some(size) = arrived.front().map(|a| a.picture.as_ref().map_or(0, |p| p.rgba.len())) {
            if number == first {
                (left, slots) = (left.min(AHEAD_PER_FRAME), slots.min(AHEAD_IMAGES_PER_FRAME));
            }
            if slots == 0 || (size > left && spent) {
                ctx.request_repaint();
                break;
            }
            let Some(answer) = arrived.pop_front() else { break };
            number += 1;
            if let Some((_, raw)) = self.raw.as_mut().filter(|(r, _)| *r == answer.request) {
                *raw = Some(answer.picture);
                continue;
            }
            if self.upload(ctx, answer, &bare) {
                (left, slots, spent) = (left.saturating_sub(size), slots - 1, true);
            }
        }
        self.arrived = arrived;
    }

    /// False when nothing had to be done.
    fn upload(&mut self, ctx: &mut Context, answer: PictureAnswer, bare: &HashSet<u64>) -> bool {
        let PictureAnswer { request, picture } = answer;
        let whole = |p: &Picture| p.rgba.len() == p.width as usize * p.height as usize * 4 && !p.rgba.is_empty();
        let picture = picture.filter(whole);
        let motif = motif(&request.url);
        if !self.entries.contains_key(&request) {
            if picture.is_none() || !bare.contains(&motif) {
                return false;
            }
            let mut entry = Entry::new(motif, Ask::Done);
            entry.used[self.window] = self.frame;
            self.entries.insert(request.clone(), entry);
        }
        if let Some(color) = picture.as_ref().and_then(|p| p.color) {
            if self.colors.len() >= COLORS {
                let shown: HashSet<u64> = self.entries.values().map(|e| e.motif).collect();
                self.colors.retain(|motif, _| shown.contains(motif));
            }
            // The first size decides, so that the color does not change when another one arrives.
            self.colors.entry(motif).or_insert(color);
        }
        let Some(entry) = self.entries.get_mut(&request) else { return false };
        let Some(p) = picture else {
            // The server may have had a bad minute. A picture that is really gone is given up after a few times.
            entry.failures += 1;
            entry.failed = true;
            // One that nobody has seen yet is asked for as soon as it comes into view.
            if entry.failures <= FAILURES && entry.ask != Ask::Ahead {
                entry.ask = Ask::At(ctx.time + FAILED * f64::from(1u32 << (entry.failures - 1)));
            }
            return false;
        };
        if let Some(old) = entry.image.replace(ctx.add_image(p.width, p.height, p.rgba)) {
            ctx.remove_image(old);
            self.bytes -= entry.bytes;
        }
        (entry.failed, entry.failures, entry.px) = (false, 0, (p.width, p.height));
        entry.bytes = texture_bytes(p.width, p.height);
        self.bytes += entry.bytes;
        true
    }

    /// The color of a picture that was shown before, in whichever size.
    pub fn color(&self, images: &ImageSet) -> Option<RgbColor> {
        // The sizes of a picture from elsewhere may have nothing in common in their addresses.
        [64, 300, 640].iter().find_map(|px| self.colors.get(&motif(images.pick(*px)?))).copied()
    }

    /// The picture at `url` for a box of `size` points. Another size of it stands in until that has arrived.
    pub fn get(&mut self, ctx: &mut Context, url: &Arc<str>, size: Vec2) -> Option<ImageId> {
        self.part(ctx, url, size, false, None)
    }

    /// The upper part of a picture, as the header of a page shows it.
    pub fn header(&mut self, ctx: &mut Context, images: &ImageSet, size: Vec2) -> (Option<Arc<str>>, Option<ImageId>) {
        self.best(ctx, images, size, true)
    }

    /// The first time a large one is needed, the small one comes first and stands in for it.
    fn best(
        &mut self,
        ctx: &mut Context,
        images: &ImageSet,
        size: Vec2,
        high: bool,
    ) -> (Option<Arc<str>>, Option<ImageId>) {
        let px = (size.x.max(size.y) * ctx.pixels_per_point).ceil() as u32;
        let Some(url) = images.pick(px).map(Arc::<str>::from) else { return (None, None) };
        let small = images.smallest().filter(|&small| px > NO_PREVIEW && small != &*url && !small.is_empty());
        let image = self.part(ctx, &url, size, high, small);
        (Some(url), image)
    }

    fn part(
        &mut self,
        ctx: &mut Context,
        url: &Arc<str>,
        size: Vec2,
        high: bool,
        small: Option<&str>,
    ) -> Option<ImageId> {
        if url.is_empty() {
            return None;
        }
        let px = |v: f32| (v * ctx.pixels_per_point).round().max(1.0) as u32;
        let request = PictureRequest { url: url.clone(), px: (px(size.x), px(size.y)), high };
        let (frame, window) = (self.frame, self.window);
        let mut ask = None;
        if let Some(entry) = self.entries.get_mut(&request) {
            (entry.used[window], entry.drawn[window]) = (frame, frame);
            if entry.image.is_some() {
                return entry.image;
            }
            ask = Some(entry.ask);
        }
        let motif = motif(url);
        // Pictures are cut to the shape of their box, and a stretched one is worse than none.
        let shape = |r: &PictureRequest| r.px.0 as f32 / r.px.1 as f32;
        let fits = |r: &PictureRequest| r.high == high && (shape(r) / shape(&request) - 1.).abs() < 0.05;
        // The same box was a little smaller or larger a moment ago.
        let similar = |r: &PictureRequest| (r.px.0 as f32 / request.px.0 as f32 - 1.).abs() < 0.2;
        let mut resized = false;
        let mut other: Option<(u32, &mut Entry)> = None;
        for (r, e) in self.entries.iter_mut().filter(|(r, e)| e.motif == motif && **r != request && fits(r)) {
            resized |= similar(r) && self.before != 0 && e.drawn[window] == self.before;
            if e.image.is_some() && other.as_ref().is_none_or(|(width, _)| r.px.0 > *width) {
                other = Some((r.px.0, e));
            }
        }
        let other = other.and_then(|(_, e)| {
            e.used[window] = frame;
            e.image
        });
        let next = match ask {
            Some(Ask::Done) => Ask::Done,
            Some(Ask::At(time)) if ctx.time < time => Ask::At(time),
            None if other.is_some() && resized => Ask::At(ctx.time + SETTLED),
            _ => Ask::Done,
        };
        if let Ask::At(time) = next {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(time - ctx.time));
        } else if ask != Some(Ask::Done) && !self.arrived.iter().any(|a| a.request == request) {
            self.wanted.push(request.clone());
            if let Some(small) = small.filter(|_| other.is_none()) {
                let side = |v: u32| (v * PREVIEW / request.px.0.max(request.px.1)).max(1);
                let px = (side(request.px.0), side(request.px.1));
                self.previews.insert(request.clone(), PictureRequest { url: small.into(), px, high });
            }
        }
        let entry = self.entries.entry(request).or_insert_with(|| Entry::new(motif, next));
        if next == Ask::Done && ask != Some(Ask::Done) {
            entry.failed = false;
        }
        entry.ask = next;
        (entry.used[window], entry.drawn[window]) = (frame, frame);
        other
    }

    /// It is close to the view, so it is loaded after everything that is in it.
    pub fn ahead(&mut self, ctx: &Context, images: &ImageSet, size: Vec2) {
        if let Some(request) = Self::wish(ctx, images, size) {
            self.ask_ahead(request, AHEAD_WAITING);
        }
    }

    /// It is at the end of a shelf or in the library. What comes from below goes first.
    pub fn aside(&mut self, ctx: &Context, images: &ImageSet, size: Vec2) {
        self.aside.extend(Self::wish(ctx, images, size));
    }

    /// The cover of the page that a click would open now.
    pub fn hover(&mut self, ctx: &Context, images: &ImageSet, size: Vec2) {
        self.hovered = Self::wish(ctx, images, size);
        if let Some(request) = self.hovered.clone() {
            self.ask_ahead(request, usize::MAX);
        }
    }

    fn wish(ctx: &Context, images: &ImageSet, size: Vec2) -> Option<PictureRequest> {
        let px = |v: f32| (v * ctx.pixels_per_point).round().max(1.0) as u32;
        let url =
            images.pick((size.x.max(size.y) * ctx.pixels_per_point).ceil() as u32).filter(|url| !url.is_empty())?;
        Some(PictureRequest { url: url.into(), px: (px(size.x), px(size.y)), high: false })
    }

    fn ask_ahead(&mut self, request: PictureRequest, room: usize) {
        if self.coming >= room && !self.entries.contains_key(&request) {
            return;
        }
        let entry = self.entries.entry(request.clone()).or_insert_with(|| {
            self.ahead.push(request.clone());
            self.coming += on_the_way(&request);
            Entry::new(motif(&request.url), Ask::Ahead)
        });
        entry.used[self.window] = self.frame;
    }

    /// It goes to the disk when nothing else is on its way, and is not taken apart.
    pub fn prefetch_url(&mut self, url: &str) {
        if url.is_empty() || !(url.starts_with("http://") || url.starts_with("https://")) {
            return;
        }
        if self.prefetch_seen.len() > 4096 {
            self.prefetch_seen.clear();
        }
        let url: Arc<str> = url.into();
        if self.prefetch_seen.insert(url.clone()) {
            self.prefetch_urls.push(url);
        }
    }

    /// The size that a box of `side` points will ask for.
    pub fn prefetch_set(&mut self, images: &ImageSet, side: f32) {
        if let Some(url) = images.pick((side * self.scale.max(1.)).ceil() as u32) {
            self.prefetch_url(url);
        }
    }

    /// Computes velocity-aware `(before_px, after_px)` look-ahead margins in the scroll direction.
    pub fn scroll_ahead(&mut self, id: Id, pos: f32, view: f32, time: f64) -> (f32, f32) {
        let view = view.max(100.0);
        let entry = self.scrolls.entry(id).or_insert(ScrollTrack { pos, time, velocity: 0.0 });
        let dt = (time - entry.time).max(0.0);
        if (pos - entry.pos).abs() > view {
            // Another page, or a jump in this one.
            entry.velocity = 0.0;
        } else if dt > 0.0005 && dt < 0.5 {
            let inst = (pos - entry.pos) / dt as f32;
            entry.velocity = entry.velocity * 0.65 + inst * 0.35;
        } else if dt >= 0.5 {
            entry.velocity = 0.0;
        }
        entry.pos = pos;
        entry.time = time;
        let v = entry.velocity;
        if v > 40.0 {
            let boost = (v / 1000.0).min(2.25);
            (view * 0.25, view * (1.25 + boost))
        } else if v < -40.0 {
            let boost = (-v / 1000.0).min(2.25);
            (view * (1.25 + boost), view * 0.25)
        } else {
            (view * 0.5, view * 1.25)
        }
    }

    /// The pixels themselves, for one picture at a time that is worked on before it is shown. `None` until they are there,
    /// and `Some(None)` when they cannot be had.
    pub(crate) fn pixels(&mut self, request: &PictureRequest) -> Option<Option<Picture>> {
        match &mut self.raw {
            Some((asked, answer)) if asked == request => {
                let answer = answer.take()?;
                self.raw = None;
                Some(answer)
            }
            _ => {
                self.raw = Some((request.clone(), None));
                self.wanted.push(request.clone());
                None
            }
        }
    }

    /// Keep the cover visible until a supplied Canvas thumbnail actually has pixels.
    pub(crate) fn artwork(
        &mut self,
        ctx: &mut Context,
        size: Vec2,
        cover: &ImageSet,
        poster: Option<&ImageSet>,
    ) -> (Option<Arc<str>>, Option<ImageId>) {
        let px = (size.x.max(size.y) * ctx.pixels_per_point).ceil() as u32;
        if let Some(url) = poster.and_then(|p| p.pick(px)).map(Arc::from) {
            if let Some(image) = self.get(ctx, &url, size) {
                return (Some(url), Some(image));
            }
        }
        let (url, image) = self.best(ctx, cover, size, false);
        (url, image.or_else(|| self.other_size(cover, size)))
    }

    /// The largest of the other sizes of a cover that is there, for those whose names have nothing in common.
    fn other_size(&mut self, cover: &ImageSet, size: Vec2) -> Option<ImageId> {
        let (window, frame) = (self.window, self.frame);
        let shape = size.x / size.y;
        let fits = |r: &PictureRequest| {
            !r.high
                && (r.px.0 as f32 / r.px.1 as f32 / shape - 1.).abs() < 0.05
                && cover.sources.iter().any(|s| s.url == r.url)
        };
        let others = self.entries.iter_mut().filter(|(r, e)| e.image.is_some() && fits(r));
        let (_, e) = others.max_by_key(|(r, _)| r.px.0)?;
        e.used[window] = frame;
        e.image
    }

    /// The pixels that the file at `url` really has, when it turned out smaller than the box it was asked for.
    pub(crate) fn real_size(&self, ctx: &Context, url: &Arc<str>, size: Vec2) -> Option<(u32, u32)> {
        let px = |v: f32| (v * ctx.pixels_per_point).round().max(1.0) as u32;
        let request = PictureRequest { url: url.clone(), px: (px(size.x), px(size.y)), high: false };
        let entry = self.entries.get(&request).filter(|e| e.image.is_some())?;
        (entry.px.0 < request.px.0 && entry.px.1 < request.px.1).then_some(entry.px)
    }

    pub fn has_failed(&self, ctx: &Context, url: &Arc<str>, size: Vec2) -> bool {
        let px = |v: f32| (v * ctx.pixels_per_point).round().max(1.0) as u32;
        let request = PictureRequest { url: url.clone(), px: (px(size.x), px(size.y)), high: false };
        // Also while it is asked for again, so that the sign in its place does not blink.
        self.entries.get(&request).is_some_and(|e| e.failures > 0)
    }

    /// Call after drawing. Returns what has to be fetched.
    pub fn end(&mut self, ctx: &mut Context) -> Vec<PictureRequest> {
        let shown = self.shown;
        for request in std::mem::take(&mut self.aside) {
            self.ask_ahead(request, AHEAD_WAITING);
        }
        if let Some(entry) = self.hovered.as_ref().and_then(|r| self.entries.get_mut(r)) {
            entry.used[self.window] = self.frame;
        }
        if self.bytes > KEEP {
            let mut old: Vec<(u64, PictureRequest)> = self
                .entries
                .iter()
                .filter(|(_, e)| e.image.is_some() && !current(&e.used, &shown))
                .filter(|(_, e)| self.held.is_none_or(|from| e.used[0].max(e.used[1]) < from))
                .map(|(r, e)| (e.used[0].max(e.used[1]), r.clone()))
                .collect();
            old.sort_unstable_by_key(|(used, _)| *used);
            for (_, request) in old {
                if self.bytes <= KEEP * 3 / 4 {
                    break;
                }
                if let Some(e) = self.entries.remove(&request) {
                    self.bytes -= e.bytes;
                    if let Some(image) = e.image {
                        ctx.remove_image(image);
                    }
                }
            }
        }
        let before = self.entries.len();
        self.entries.retain(|_, e| e.image.is_some() || e.failed || current(&e.used, &shown));
        let mut less = self.entries.len() < before;
        for e in self.entries.values_mut() {
            // Still close, but no longer more urgent than what is on the screen.
            if e.image.is_none() && !e.failed && e.ask == Ask::Done && !current(&e.drawn, &shown) {
                (e.ask, less) = (Ask::Ahead, true);
            }
        }
        if less {
            self.keep = Some(
                self.entries
                    .iter()
                    .filter(|(_, e)| e.image.is_none() && !e.failed && e.ask == Ask::Done)
                    .map(|(r, _)| r)
                    .chain(self.raw.iter().map(|(r, _)| r))
                    .cloned()
                    .collect(),
            );
        }
        std::mem::take(&mut self.wanted)
    }

    /// Call after `end`. The small pictures that may stand in for some of those from `end`.
    pub fn take_previews(&mut self) -> HashMap<PictureRequest, PictureRequest> {
        std::mem::take(&mut self.previews)
    }

    /// Call after `end`. What will probably be wanted next.
    pub fn take_ahead(&mut self) -> Vec<PictureRequest> {
        std::mem::take(&mut self.ahead)
    }

    /// Call after `end`. For the disk only.
    pub fn take_prefetch(&mut self) -> Vec<Arc<str>> {
        std::mem::take(&mut self.prefetch_urls)
    }

    /// Pending pictures that are still on screen, set when older pending requests scrolled away.
    pub fn take_keep(&mut self) -> Option<Vec<PictureRequest>> {
        self.keep.take()
    }

    /// The connection is back: ask again at once for what could not be loaded.
    pub fn retry(&mut self) {
        self.entries.retain(|_, e| !e.failed);
    }

    /// The window went to the tray and the graphics card has been emptied. What arrives now is on the disk for later.
    pub fn forget_all(&mut self) {
        *self = Self { frame: self.frame, scale: self.scale, asleep: true, ..Self::default() };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gravify_state::Picture;
    use rust_glass::vec2;

    fn frame(p: &mut Pictures, ctx: &mut Context, urls: &[&str]) -> (Vec<bool>, Vec<PictureRequest>) {
        ctx.begin_frame(vec2(100.0, 100.0), 1.0, 0.0, &[]);
        p.begin(ctx);
        p.drawing(false);
        let seen = urls.iter().map(|u| p.get(ctx, &Arc::from(*u), vec2(1000.0, 1000.0)).is_some()).collect();
        let wanted = p.end(ctx);
        ctx.end_frame();
        (seen, wanted)
    }

    #[test]
    fn another_size_stands_in_until_a_resized_box_stands_still() {
        let (mut p, mut ctx) = (Pictures::default(), Context::new());
        let small: Arc<str> = "https://i.scdn.co/image/ab67616d00001e020123456789abcdef01234567".into();
        let large: Arc<str> = "https://i.scdn.co/image/ab67616d0000b2730123456789abcdef01234567".into();
        let mut at = |p: &mut Pictures, time: f64, url: &Arc<str>, size: Vec2| {
            ctx.begin_frame(vec2(100.0, 100.0), 1.0, time, &[]);
            p.begin(&mut ctx);
            p.drawing(false);
            let seen = p.get(&mut ctx, url, size).is_some();
            let wanted = p.end(&mut ctx);
            ctx.end_frame();
            (seen, wanted)
        };
        let (seen, wanted) = at(&mut p, 0.0, &small, vec2(48., 48.));
        assert!(!seen && wanted.len() == 1);
        let picture = Picture::new(48, 48, vec![0; 48 * 48 * 4]);
        p.deliver(PictureAnswer { request: wanted[0].clone(), picture: Some(picture) });
        assert!(at(&mut p, 0.01, &small, vec2(48., 48.)).0);
        // A large box is new. The small picture stands in, and the sharp one is asked for at once.
        let (seen, wanted) = at(&mut p, 0.015, &large, Vec2::splat(200.));
        assert!(seen && wanted.len() == 1);
        // The divider is dragged: every frame has another size, and none of them is loaded.
        for i in 0..20 {
            let (seen, wanted) = at(&mut p, 0.02 + f64::from(i) * 0.016, &large, Vec2::splat(201. + i as f32));
            assert!(seen && wanted.is_empty(), "frame {i}");
        }
        assert!(at(&mut p, 0.35, &large, Vec2::splat(220.)).1.is_empty());
        let (seen, wanted) = at(&mut p, 0.48, &large, Vec2::splat(220.));
        assert!(seen);
        assert_eq!(wanted.iter().map(|w| w.px).collect::<Vec<_>>(), [(220, 220)]);
        assert!(at(&mut p, 0.5, &large, Vec2::splat(220.)).1.is_empty(), "asked for once");
        assert!(!at(&mut p, 0.51, &large, vec2(300., 100.)).0, "a square is not stretched");
    }

    #[test]
    fn visible_uploads_jump_ahead_of_queued_ahead_uploads() {
        let (mut p, mut ctx) = (Pictures::default(), Context::new());
        let images = |u: &str| ImageSet::from_vec(vec![gravify_model::Image::new(u, Some(300), Some(300))]);
        ctx.begin_frame(vec2(100.0, 100.0), 1.0, 0.0, &[]);
        p.begin(&mut ctx);
        p.drawing(false);
        for i in 0..8 {
            p.ahead(&ctx, &images(&format!("ahead-{i}")), vec2(200., 200.));
        }
        assert!(p.get(&mut ctx, &"vis".into(), vec2(200., 200.)).is_none());
        let vis_req = p.end(&mut ctx).pop().unwrap();
        let ahead_reqs = p.take_ahead();
        ctx.end_frame();

        let pic = Picture::new(200, 200, vec![1; 200 * 200 * 4]);
        // Ahead answers arrive first, visible arrives last.
        for r in ahead_reqs {
            p.deliver(PictureAnswer { request: r, picture: Some(pic.clone()) });
        }
        p.deliver(PictureAnswer { request: vis_req, picture: Some(pic) });

        ctx.begin_frame(vec2(100.0, 100.0), 1.0, 0.016, &[]);
        p.begin(&mut ctx);
        p.drawing(false);
        assert!(p.get(&mut ctx, &"vis".into(), vec2(200., 200.)).is_some(), "visible cover uploaded first");
        p.end(&mut ctx);
        ctx.end_frame();
    }

    #[test]
    fn what_comes_into_view_is_asked_for_again_with_priority() {
        let images = ImageSet::from_vec(vec![gravify_model::Image::new("a", None, None)]);
        let (mut p, mut ctx) = (Pictures::default(), Context::new());
        let begin = |p: &mut Pictures, ctx: &mut Context| {
            p.begin(ctx);
            p.drawing(false);
        };
        begin(&mut p, &mut ctx);
        p.ahead(&ctx, &images, vec2(9., 9.));
        assert!(p.end(&mut ctx).is_empty() && p.take_ahead().len() == 1);
        begin(&mut p, &mut ctx);
        p.ahead(&ctx, &images, vec2(9., 9.));
        assert!(p.end(&mut ctx).is_empty() && p.take_ahead().is_empty());
        begin(&mut p, &mut ctx);
        assert!(p.get(&mut ctx, &"a".into(), vec2(9., 9.)).is_none());
        assert_eq!(p.end(&mut ctx).len(), 1);
    }

    #[test]
    fn a_cover_ahead_in_one_window_stays_in_use_by_the_other() {
        let images = ImageSet::from_vec(vec![gravify_model::Image::new("a", None, None)]);
        let (mut p, mut ctx) = (Pictures::default(), Context::new());
        p.begin(&mut ctx);
        p.drawing(true);
        p.get(&mut ctx, &"a".into(), vec2(9., 9.));
        p.end(&mut ctx);
        p.begin(&mut ctx);
        p.drawing(false);
        p.ahead(&ctx, &images, vec2(9., 9.));
        p.end(&mut ctx);
        // It is out of the main window again, and the miniplayer still shows it.
        p.begin(&mut ctx);
        p.drawing(false);
        p.end(&mut ctx);
        assert_eq!(p.entries.len(), 1);
    }

    fn answer(request: PictureRequest) -> PictureAnswer {
        let picture = Picture::new(1000, 1000, vec![0; 4_000_000]);
        PictureAnswer { request, picture: Some(picture) }
    }

    #[test]
    fn canvas_uses_the_cover_while_a_still_is_pending_and_after_failure() {
        let images = |url| ImageSet::from_vec(vec![gravify_model::Image::new(url, None, None)]);
        let cover = images("cover");
        let poster = images("still");
        let (mut p, mut ctx) = (Pictures::default(), Context::new());
        for size in [vec2(248., 248.), vec2(450., 800.)] {
            p.begin(&mut ctx);
            p.drawing(false);
            assert_eq!(p.artwork(&mut ctx, size, &cover, None).0.as_deref(), Some("cover"));
            let request = p.end(&mut ctx).pop().unwrap();
            p.deliver(answer(request));
            p.begin(&mut ctx);
            p.drawing(false);
            let cover_id = p.artwork(&mut ctx, size, &cover, None).1.unwrap();
            assert_eq!(p.artwork(&mut ctx, size, &cover, Some(&poster)).1, Some(cover_id));
            let failed = p.end(&mut ctx).pop().unwrap();
            assert_eq!(&*failed.url, "still");
            p.deliver(PictureAnswer { request: failed, picture: None });
            p.begin(&mut ctx);
            p.drawing(false);
            assert_eq!(p.artwork(&mut ctx, size, &cover, Some(&poster)).1, Some(cover_id));
            assert!(p.end(&mut ctx).is_empty());
            p.retry();
            p.begin(&mut ctx);
            p.drawing(false);
            p.artwork(&mut ctx, size, &cover, Some(&poster));
            let retry = p.end(&mut ctx).pop().unwrap();
            p.deliver(answer(retry));
            p.begin(&mut ctx);
            p.drawing(false);
            let (url, image) = p.artwork(&mut ctx, size, &cover, Some(&poster));
            assert_eq!(url.as_deref(), Some("still"));
            assert_ne!(image.unwrap(), cover_id);
            assert!(p.end(&mut ctx).is_empty());
        }
    }

    #[test]
    fn a_shelf_upload_is_spread_over_frames_and_mips_count_towards_the_limit() {
        assert_eq!(
            texture_bytes(256, 256),
            384 << 10,
            "a third more than the 256 KiB of the full size, in whole pieces"
        );
        let (mut p, mut ctx) = (Pictures::default(), Context::new());
        let names = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j"];
        for request in frame(&mut p, &mut ctx, &names).1 {
            let picture = Picture::new(172, 172, vec![0; 172 * 172 * 4]);
            p.deliver(PictureAnswer { request, picture: Some(picture) });
        }
        for count in [3, 6, 9, 10] {
            let (seen, wanted) = frame(&mut p, &mut ctx, &names);
            assert_eq!(seen.into_iter().filter(|&v| v).count(), count);
            assert!(wanted.is_empty());
            assert_eq!(p.bytes, count * texture_bytes(172, 172));
        }
    }

    #[test]
    fn asks_once_and_uploads_a_few_per_frame() {
        let (mut p, mut ctx) = (Pictures::default(), Context::new());
        let (seen, wanted) = frame(&mut p, &mut ctx, &["a", "b", ""]);
        assert_eq!((seen, wanted.len()), (vec![false; 3], 2));
        assert!(frame(&mut p, &mut ctx, &["a", "b"]).1.is_empty());
        wanted.into_iter().for_each(|w| p.deliver(answer(w)));
        assert_eq!(frame(&mut p, &mut ctx, &["a", "b"]).0, [true, false]);
        assert_eq!(frame(&mut p, &mut ctx, &["a", "b"]).0, [true, true]);
    }

    #[test]
    fn frees_the_oldest_and_never_what_is_on_screen() {
        let (mut p, mut ctx) = (Pictures::default(), Context::new());
        let names: Vec<String> = (0..30).map(|i| i.to_string()).collect();
        for n in &names {
            for w in frame(&mut p, &mut ctx, &["0", n]).1 {
                p.deliver(answer(w));
            }
        }
        frame(&mut p, &mut ctx, &["0"]);
        assert!(p.bytes <= KEEP);
        let (seen, wanted) = frame(&mut p, &mut ctx, &["0", "1", "28"]);
        assert_eq!((seen, wanted.len()), (vec![true, false, true], 1));
    }

    #[test]
    fn small_covers_of_a_long_list_count_with_the_memory_they_take() {
        let (mut p, mut ctx) = (Pictures::default(), Context::new());
        for page in 0..700 {
            let names: Vec<String> = (0..3).map(|i| format!("{page} {i}")).collect();
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            for request in frame(&mut p, &mut ctx, &names).1 {
                p.deliver(PictureAnswer { request, picture: Some(Picture::new(60, 60, vec![0; 60 * 60 * 4])) });
            }
            frame(&mut p, &mut ctx, &names);
        }
        let kept = p.entries.values().filter(|e| e.image.is_some()).count();
        let most = KEEP / (64 << 10);
        assert!((most / 2..=most).contains(&kept), "{kept} covers of 64 KiB each");
    }

    #[test]
    fn the_pictures_of_a_page_that_flies_away_stay_until_it_is_gone() {
        let (mut p, mut ctx) = (Pictures::default(), Context::new());
        let show = |p: &mut Pictures, ctx: &mut Context, name: &str, held: bool| {
            ctx.begin_frame(vec2(100., 100.), 1., 0., &[]);
            p.begin(ctx);
            p.drawing(false);
            p.hold(held);
            let seen = p.get(ctx, &name.into(), vec2(1800., 1800.));
            let wanted = p.end(ctx);
            ctx.end_frame();
            for request in wanted {
                let rgba = vec![0; 1800 * 1800 * 4];
                p.deliver(PictureAnswer { request, picture: Some(Picture::new(1800, 1800, rgba)) });
            }
            seen
        };
        let there = |p: &Pictures, name: &str| p.entries.iter().any(|(r, e)| &*r.url == name && e.image.is_some());
        show(&mut p, &mut ctx, "left", false);
        assert!(show(&mut p, &mut ctx, "left", false).is_some());
        for _ in 0..5 {
            show(&mut p, &mut ctx, "opened", true);
        }
        assert!(there(&p, "left") && there(&p, "opened") && p.bytes > KEEP);
        show(&mut p, &mut ctx, "opened", false);
        assert!(!there(&p, "left") && there(&p, "opened"));
    }

    #[test]
    fn the_miniplayer_does_not_free_what_the_main_window_shows() {
        let (mut p, mut ctx) = (Pictures::default(), Context::new());
        for w in frame(&mut p, &mut ctx, &["main"]).1 {
            p.deliver(answer(w));
        }
        frame(&mut p, &mut ctx, &["main"]);
        for i in 0..30 {
            ctx.begin_frame(vec2(100.0, 100.0), 1.0, 0.0, &[]);
            p.begin(&mut ctx);
            p.drawing(true);
            p.get(&mut ctx, &i.to_string().into(), vec2(1000.0, 1000.0));
            for w in p.end(&mut ctx) {
                p.deliver(answer(w));
            }
            ctx.end_frame();
        }
        assert!(p.bytes <= KEEP, "idle main window must not pin every mini frame");
        assert_eq!(frame(&mut p, &mut ctx, &["main"]).0, [true]);
        p.miniplayer_closed();
        frame(&mut p, &mut ctx, &["main"]);
        assert!(p.bytes <= KEEP);
    }

    #[test]
    fn a_failure_is_not_asked_for_again_until_the_connection_is_back() {
        let (mut p, mut ctx) = (Pictures::default(), Context::new());
        let request = frame(&mut p, &mut ctx, &["a"]).1.remove(0);
        p.deliver(PictureAnswer { request, picture: None });
        assert!(frame(&mut p, &mut ctx, &["a"]).1.is_empty());
        assert!(p.has_failed(&ctx, &"a".into(), vec2(1000.0, 1000.0)));
        p.retry();
        assert_eq!(frame(&mut p, &mut ctx, &["a"]).1.len(), 1);
    }

    #[test]
    fn a_picture_that_failed_is_asked_for_again_later_and_given_up_after_a_while() {
        let (mut p, mut ctx) = (Pictures::default(), Context::new());
        let mut at = |p: &mut Pictures, time: f64| {
            ctx.begin_frame(vec2(100., 100.), 1., time, &[]);
            p.begin(&mut ctx);
            p.drawing(false);
            let seen = p.get(&mut ctx, &"a".into(), vec2(40., 40.)).is_some();
            let wanted = p.end(&mut ctx);
            ctx.end_frame();
            (seen, wanted)
        };
        let fail = |p: &mut Pictures, request| p.deliver(PictureAnswer { request, picture: None });
        let request = at(&mut p, 0.).1.remove(0);
        fail(&mut p, request);
        assert!(at(&mut p, 1.).1.is_empty() && at(&mut p, 30.).1.is_empty());
        let request = at(&mut p, 31.5).1.remove(0);
        assert!(at(&mut p, 32.).1.is_empty(), "asked for once");
        p.deliver(PictureAnswer { request, picture: Some(Picture::new(40, 40, vec![1; 6400])) });
        assert!(at(&mut p, 33.).0);

        let (mut p, mut time, mut asked) = (Pictures::default(), 100., 0);
        while time < 86_400. {
            for request in at(&mut p, time).1 {
                asked += 1;
                fail(&mut p, request);
            }
            time += 10.;
        }
        assert_eq!(asked, 1 + FAILURES);
    }

    #[test]
    fn a_picture_that_failed_before_it_was_seen_is_asked_for_when_it_comes_into_view() {
        let (mut p, mut ctx) = (Pictures::default(), Context::new());
        let images = ImageSet::from_vec(vec![gravify_model::Image::new("a", Some(40), Some(40))]);
        let mut at = |p: &mut Pictures, time: f64, seen: bool| {
            ctx.begin_frame(vec2(100., 100.), 1., time, &[]);
            p.begin(&mut ctx);
            p.drawing(false);
            if seen {
                p.get(&mut ctx, &"a".into(), vec2(40., 40.));
            } else {
                p.ahead(&ctx, &images, vec2(40., 40.));
            }
            let wanted = [p.end(&mut ctx), p.take_ahead()].concat();
            let sign = p.has_failed(&ctx, &"a".into(), vec2(40., 40.));
            ctx.end_frame();
            (wanted, sign)
        };
        let request = at(&mut p, 0., false).0.remove(0);
        p.deliver(PictureAnswer { request, picture: None });
        assert!(at(&mut p, 1., false).0.is_empty());
        let (mut wanted, _) = at(&mut p, 2., true);
        assert_eq!(wanted.len(), 1);
        // The sign in its place stays while it is asked for again.
        p.deliver(PictureAnswer { request: wanted.remove(0), picture: None });
        assert!(at(&mut p, 3., true).1);
        let (wanted, sign) = at(&mut p, 200., true);
        assert!(wanted.len() == 1 && sign);
    }

    #[test]
    fn pending_picture_scrolled_off_screen_is_pruned_and_re_requested_if_returned() {
        let (mut p, mut ctx) = (Pictures::default(), Context::new());
        let (_, wanted1) = frame(&mut p, &mut ctx, &["a", "b"]);
        assert_eq!(wanted1.len(), 2);
        assert!(p.take_keep().is_none());
        // Frame 2: "a" scrolled off screen while still pending, "b" stays, "c" enters.
        let (_, wanted2) = frame(&mut p, &mut ctx, &["b", "c"]);
        assert_eq!(wanted2.len(), 1);
        assert_eq!(&*wanted2[0].url, "c");
        let mut kept: Vec<_> = p
            .take_keep()
            .expect("must report remaining wanted pictures")
            .into_iter()
            .map(|r| r.url.to_string())
            .collect();
        kept.sort();
        assert_eq!(kept, ["b", "c"]);
        assert!(p.take_keep().is_none());
        // Frame 3: user scrolls back to "a" (still never delivered). Must be re-requested.
        let (_, wanted3) = frame(&mut p, &mut ctx, &["a", "b"]);
        assert_eq!(wanted3.len(), 1, "pruned off-screen pending picture must be re-requested when visible again");
        assert_eq!(&*wanted3[0].url, "a");
    }

    /// One frame at `scale`. `seen` is shown, `ahead` is just outside. Returns what is asked for: now, later.
    fn both(
        (p, ctx): (&mut Pictures, &mut Context),
        scale: f32,
        seen: &[&ImageSet],
        ahead: &[&ImageSet],
        size: Vec2,
    ) -> (Vec<PictureRequest>, Vec<PictureRequest>) {
        ctx.begin_frame(vec2(100., 100.), scale, 0., &[]);
        p.begin(ctx);
        p.drawing(false);
        for images in seen {
            p.artwork(ctx, size, images, None);
        }
        for images in ahead {
            p.ahead(ctx, images, size);
        }
        let now = p.end(ctx);
        ctx.end_frame();
        (now, p.take_ahead())
    }

    fn cover(url: &str) -> ImageSet {
        ImageSet::from_vec(vec![gravify_model::Image::new(url, Some(300), Some(300))])
    }

    fn cover_in(urls: &[&str; 2]) -> ImageSet {
        let image = |url: &str, side| gravify_model::Image::new(url, Some(side), Some(side));
        ImageSet::from_vec(vec![image(urls[0], 64), image(urls[1], 300)])
    }

    fn done(request: PictureRequest) -> PictureAnswer {
        let (width, height) = request.px;
        let rgba = vec![1; width as usize * height as usize * 4];
        PictureAnswer { request, picture: Some(Picture::new(width, height, rgba)) }
    }

    #[test]
    fn covers_ahead_are_uploaded_at_every_scale() {
        for scale in [1., 1.25, 1.5, 2., 3.] {
            let (mut p, mut ctx) = (Pictures::default(), Context::new());
            let images: Vec<_> = (0..5).map(|i| cover(&format!("ahead-{i}"))).collect();
            let images: Vec<_> = images.iter().collect();
            let asked = both((&mut p, &mut ctx), scale, &[], &images, vec2(172., 172.)).1;
            assert_eq!(asked.len(), 5);
            asked.into_iter().for_each(|r| p.deliver(done(r)));
            for _ in 0..5 {
                both((&mut p, &mut ctx), scale, &[], &images, vec2(172., 172.));
            }
            assert_eq!(p.memory_bytes().1, 0, "scale {scale}: one of them held up all others");
            assert!(p.entries.values().all(|e| e.image.is_some()));
        }
    }

    #[test]
    fn a_cover_that_waits_for_its_upload_goes_first_once_it_is_seen_and_is_not_asked_for_twice() {
        let (mut p, mut ctx) = (Pictures::default(), Context::new());
        let images: Vec<_> = (0..12).map(|i| cover(&i.to_string())).collect();
        let all: Vec<_> = images.iter().collect();
        let size = vec2(200., 200.);
        let asked = both((&mut p, &mut ctx), 1., &[], &all, size).1;
        asked.into_iter().for_each(|r| p.deliver(done(r)));
        // The last one comes into view while eleven others wait in front of it.
        let (now, later) = both((&mut p, &mut ctx), 1., &all[11..], &all[..11], size);
        assert!(now.is_empty() && later.is_empty(), "it is here already");
        both((&mut p, &mut ctx), 1., &all[11..], &all[..11], size);
        assert!(p.on_screen().all(|(r, sharp)| &*r.url == "11" && sharp));
    }

    #[test]
    fn what_left_the_view_and_stays_close_waits_behind_what_is_in_it() {
        let (mut p, mut ctx) = (Pictures::default(), Context::new());
        let (a, b) = (cover("a"), cover("b"));
        let size = vec2(200., 200.);
        assert_eq!(both((&mut p, &mut ctx), 1., &[&a], &[], size).0.len(), 1);
        assert_eq!(both((&mut p, &mut ctx), 1., &[&b], &[&a], size).0.len(), 1);
        let urls: Vec<_> = p.take_keep().unwrap().iter().map(|r| r.url.to_string()).collect();
        assert_eq!(urls, ["b"]);
        assert_eq!(both((&mut p, &mut ctx), 1., &[&a], &[&b], size).0.len(), 1, "and is urgent again when it is back");
    }

    #[test]
    fn what_comes_from_below_goes_before_the_end_of_a_shelf() {
        let (mut p, mut ctx) = (Pictures::default(), Context::new());
        ctx.begin_frame(vec2(100., 100.), 1., 0., &[]);
        p.begin(&mut ctx);
        p.drawing(false);
        p.aside(&ctx, &cover("end of the first shelf"), vec2(200., 200.));
        p.ahead(&ctx, &cover("next shelf"), vec2(200., 200.));
        p.end(&mut ctx);
        ctx.end_frame();
        let asked: Vec<_> = p.take_ahead().into_iter().map(|r| r.url.to_string()).collect();
        assert_eq!(asked, ["next shelf", "end of the first shelf"]);
    }

    #[test]
    fn nothing_is_kept_for_a_window_in_the_tray() {
        let (mut p, mut ctx) = (Pictures::default(), Context::new());
        let a = cover("a");
        let asked = both((&mut p, &mut ctx), 1., &[&a], &[], vec2(200., 200.)).0;
        p.forget_all();
        asked.into_iter().for_each(|r| p.deliver(done(r)));
        assert_eq!(p.memory_bytes(), (0, 0));
        assert_eq!(both((&mut p, &mut ctx), 1., &[&a], &[], vec2(200., 200.)).0.len(), 1);
    }

    #[test]
    fn what_comes_ahead_is_bounded_and_all_of_it_comes() {
        let (mut p, mut ctx) = (Pictures::default(), Context::new());
        let images: Vec<_> = (0..60).map(|i| cover(&i.to_string())).collect();
        let all: Vec<_> = images.iter().collect();
        let size = vec2(300., 300.);
        let mut asked = 0;
        for _ in 0..200 {
            let (now, later) = both((&mut p, &mut ctx), 1., &all[50..], &all[..50], size);
            asked += now.len() + later.len();
            now.into_iter().chain(later).for_each(|r| p.deliver(done(r)));
            assert!(p.memory_bytes().1 < AHEAD_WAITING + 11 * 300 * 300 * 4, "besides the ten on the screen");
        }
        assert_eq!(asked, 60, "none is decoded twice");
        assert!(p.entries.len() == 60 && p.entries.values().all(|e| e.image.is_some()), "nor left out");
    }

    #[test]
    fn a_small_picture_stands_in_for_a_wide_header_in_its_shape() {
        let small = "https://i.scdn.co/image/ab67616d000048510123456789abcdef01234567";
        let large = "https://i.scdn.co/image/ab67616d0000b2730123456789abcdef01234567";
        let image = |url, side| gravify_model::Image::new(url, Some(side), Some(side));
        let images = ImageSet::from_vec(vec![image(small, 64), image(large, 640)]);
        let (mut p, mut ctx) = (Pictures::default(), Context::new());
        let mut draw = |p: &mut Pictures| {
            ctx.begin_frame(vec2(100., 100.), 1.5, 0., &[]);
            p.begin(&mut ctx);
            p.drawing(false);
            let there = p.header(&mut ctx, &images, vec2(400., 200.)).1.is_some();
            let asked = p.end(&mut ctx);
            ctx.end_frame();
            (there, asked, p.take_previews())
        };
        let (there, asked, previews) = draw(&mut p);
        let preview = previews[&asked[0]].clone();
        assert_eq!((there, preview.px, &*preview.url), (false, (64, 32), small));
        p.deliver(done(preview));
        let (there, asked, previews) = draw(&mut p);
        assert!(there && asked.is_empty() && previews.is_empty());
        assert!(p.on_screen().all(|(_, sharp)| !sharp));
        // For the cover of a card it would only be one more in front of the others.
        let (now, _) = both((&mut p, &mut ctx), 1.5, &[&cover_in(&["card-64", "card-300"])], &[], vec2(180., 180.));
        assert!(now.len() == 1 && p.take_previews().is_empty());
    }

    #[test]
    fn the_cover_of_a_hovered_page_stays_until_another_one_is_hovered() {
        let (mut p, mut ctx) = (Pictures::default(), Context::new());
        let (a, b) = (cover("a"), cover("b"));
        let size = vec2(232., 232.);
        p.begin(&mut ctx);
        p.drawing(false);
        p.hover(&ctx, &a, size);
        p.end(&mut ctx);
        let asked = p.take_ahead();
        both((&mut p, &mut ctx), 1., &[], &[], size);
        asked.into_iter().for_each(|r| p.deliver(done(r)));
        both((&mut p, &mut ctx), 1., &[], &[], size);
        assert!(both((&mut p, &mut ctx), 1., &[&a], &[], size).0.is_empty());
        assert!(p.on_screen().all(|(_, sharp)| sharp));
        p.hover(&ctx, &b, size);
        both((&mut p, &mut ctx), 1., &[], &[], size);
        assert_eq!(p.hovered.as_ref().map(|r| &*r.url), Some("b"));
    }

    #[test]
    fn velocity_scroll_ahead_extends_in_scroll_direction() {
        let mut p = Pictures::default();
        let id = Id::new("list");
        let (b0, a0) = p.scroll_ahead(id, 0.0, 500.0, 0.0);
        assert!(a0 > b0);
        // Fast scroll down (1500 px/s): after-margin grows strongly in scroll direction.
        let (b1, a1) = p.scroll_ahead(id, 300.0, 500.0, 0.2);
        assert!(a1 > a0 && a1 > b1 * 4.0, "before={b1} after={a1}");
        // Fast scroll back up: before-margin grows strongly upward.
        let (b2, _a2) = p.scroll_ahead(id, 0.0, 500.0, 0.3);
        let (b3, a3) = p.scroll_ahead(id, -300.0, 500.0, 0.4);
        assert!(b3 > a3 && b3 > b2, "before={b3} after={a3}");
    }
}
