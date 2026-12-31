//! The round plus that turns into a green check. Behavior: docs/spec/add-to-playlist.md.
//! It moves only for something the user did, never because an answer arrived. While nothing moves it is one icon.

use super::button::{control_painter, focus, grown, sense};
use crate::motion::{
    fade, Curve, BURST_SECONDS, BURST_START, CONTROL_MS, HALO, REST, SAVE_OFF_SECONDS, SAVE_SECONDS, TICK_START,
};
use crate::theme::{sheet, ACCENT, DARK, GREEN, VERIFIED};
use crate::{Icon, View};
use gravify_model::Uri;
use gravify_state::store::Destinations;
use gravify_state::{Action, App, Change, Query, View as State};
use rust_glass::accessibility::Role;
use rust_glass::icon::{IconPaths, IconSource, Part};
use rust_glass::prelude::*;
use std::f32::consts::{PI, TAU};
use std::sync::LazyLock;

/// Items looked at for one change. More are never on screen together.
const MOST: usize = 64;
const SPARKS: usize = 10;
/// Where a spark starts, in parts of the size of the sign.
const EDGE: f32 = 0.46;

/// Which signs are on their way, and which one was clicked last.
#[derive(Default)]
pub(crate) struct Signs {
    turns: Vec<Turn>,
    press: Option<Press>,
    /// The window that is being drawn, and the frames each has drawn.
    window: usize,
    frames: [u64; 2],
}

struct Turn {
    uri: Uri,
    to: bool,
    /// Where it was when it started, 0 for the plus and 1 for the check.
    from: f32,
    since: f64,
    /// The sign with the ring and the sparks.
    burst: Option<Id>,
}

struct Press {
    id: Id,
    uri: Uri,
    rect: Rect,
    window: usize,
    clicked: u64,
    drawn: u64,
}

impl Turn {
    fn at(&self, now: f64) -> f32 {
        let part = (now - self.since).max(0.);
        if self.to {
            (self.from + (part / SAVE_SECONDS) as f32).min(1.)
        } else {
            (self.from - (part / SAVE_OFF_SECONDS) as f32).max(0.)
        }
    }

    fn moves(&self, now: f64) -> bool {
        self.at(now) != f32::from(u8::from(self.to)) || (self.burst.is_some() && now - self.since < BURST_SECONDS)
    }
}

impl Signs {
    pub fn begin(&mut self, mini: bool, now: f64, still: bool) {
        self.window = usize::from(mini);
        self.frames[self.window] += 1;
        self.turns.retain(|t| !still && t.moves(now));
    }

    /// The sign is drawn even where it usually shows only under the pointer.
    pub fn moves(&self, uri: &Uri) -> bool {
        self.turns.iter().any(|t| t.uri == *uri)
    }

    fn turn(&self, uri: &Uri, on: bool) -> Option<&Turn> {
        self.turns.iter().find(|t| t.uri == *uri && t.to == on)
    }

    /// What `change` is about, and how the signs of it look before.
    pub fn before(app: &App, change: &Change) -> Vec<(Uri, bool)> {
        let uris: &[Uri] = match change {
            Change::Save { uris, .. } => uris,
            Change::AddToPlaylist { items, .. } => items,
            Change::Curate { item, .. } => std::slice::from_ref(item),
            Change::Hide { uri, context: None, .. } => std::slice::from_ref(uri),
            _ => &[],
        };
        uris.iter().take(MOST).map(|u| (u.clone(), app.store.is_curated(u))).collect()
    }

    pub fn before_action(app: &App, action: &Action) -> Vec<(Uri, bool)> {
        match action {
            Action::Do(change) => Self::before(app, change),
            Action::Curate(uri) => vec![(uri.clone(), app.store.is_curated(uri))],
            _ => Vec::new(),
        }
    }

    /// Starts the signs that look different now. `asked` when the user did it, not when the server refused it.
    pub fn after(&mut self, before: Vec<(Uri, bool)>, app: &App, now: f64, asked: bool) {
        for (uri, was) in before {
            let to = app.store.is_curated(&uri);
            if to == was {
                continue;
            }
            let from = self.turns.iter().find(|t| t.uri == uri).map_or(f32::from(u8::from(was)), |t| t.at(now));
            let press = self.press.as_ref().filter(|p| asked && to && p.uri == uri);
            let burst = press.filter(|p| p.clicked == self.frames[p.window]).map(|p| p.id);
            self.turns.retain(|t| t.uri != uri);
            self.turns.push(Turn { uri, to, from, since: now, burst });
        }
    }

    /// The place of the sign that was clicked for `uri`, while it is on screen in this window.
    pub fn place(&self, uri: &Uri) -> Option<Rect> {
        let press = self.press.as_ref().filter(|p| p.uri == *uri && p.window == self.window)?;
        (press.drawn + 1 >= self.frames[self.window]).then_some(press.rect)
    }

    /// Whether the last click on a sign was in the small window.
    pub fn clicked_in_miniplayer(&self) -> bool {
        self.press.as_ref().is_some_and(|p| p.window == 1)
    }

    /// The sheet opens in the main window next.
    pub fn leave_miniplayer(&mut self) {
        self.press.take_if(|p| p.window == 1);
    }
}

/// How the sign looks on its way, from 0 for the plus to 1 for the check.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Look {
    size: f32,
    plus: f32,
    /// How much of the ring is filled in from its line.
    full: f32,
    tick: f32,
}

fn look(at: f32) -> Look {
    let first = (at / TICK_START).clamp(0., 1.);
    let second = ((at - TICK_START) / (1. - TICK_START)).clamp(0., 1.);
    Look {
        // It gives way under the press and comes back a little larger.
        size: 1. - 0.12 * (PI * first).sin() + 0.14 * (PI * second).sin(),
        plus: 1. - Curve::EASE_IN.at(first),
        full: first,
        tick: second,
    }
}

/// The check while it grows. The disk has a hole in its shape, so the frames are drawings of their own.
const TICKS: usize = 14;

struct Tick(f32);

impl IconSource for Tick {
    fn paths(self, size: f32) -> &'static IconPaths {
        static SMALL: LazyLock<Vec<IconPaths>> = LazyLock::new(|| {
            ticks(
                16,
                "M8 0A8 8 0 1 1 8 16A8 8 0 1 1 8 0Z",
                [(3.2, 8.5), (4.3, 7.4), (6.5, 9.6), (11.6, 4.5), (12.7, 5.6), (6.5, 11.8)],
            )
        });
        static LARGE: LazyLock<Vec<IconPaths>> = LazyLock::new(|| {
            ticks(
                24,
                "M12 1A11 11 0 1 1 12 23A11 11 0 1 1 12 1Z",
                [(5.5, 12.3), (7., 10.8), (10.25, 14.05), (17., 7.3), (18.5, 8.8), (10.25, 17.)],
            )
        });
        let step = ((self.0 * TICKS as f32) as usize).min(TICKS - 1);
        let all: &'static Vec<IconPaths> = if size >= 20. { &LARGE } else { &SMALL };
        &all[step]
    }
}

fn ticks(grid: u16, disk: &'static str, points: [(f32, f32); 6]) -> Vec<IconPaths> {
    let middle = f32::from(grid) / 2.;
    let frame = |step: usize| {
        let part = step as f32 / TICKS as f32;
        let size = Curve::SPRING.at(part).max(0.01);
        let (sin, cos) = (-0.6 * (1. - part)).sin_cos();
        let mut path = String::new();
        for (i, (x, y)) in points.into_iter().enumerate() {
            let (x, y) = ((x - middle) * size, (y - middle) * size);
            let (x, y) = (middle + x * cos - y * sin, middle + x * sin + y * cos);
            let letter = if i == 0 { 'M' } else { 'L' };
            path += &format!("{letter}{x:.2} {y:.2}");
        }
        path.push('Z');
        // Fourteen drawings for each size, made once.
        let parts = Box::leak(Box::new([Part::Fill(disk), Part::Cut(path.leak())]));
        IconPaths { name: "CheckCircle", grid, parts }
    };
    (0..TICKS).map(frame).collect()
}

/// Paints the sign of `uri`. `rest` is the color of the plus.
pub(crate) fn sign(ui: &mut Ui, v: &mut View, id: Id, area: Rect, px: f32, (uri, on): (&Uri, bool), rest: Color) {
    let now = ui.ctx.time;
    let center = area.center();
    let signs = &mut v.local.signs;
    let (window, frame) = (signs.window, signs.frames[signs.window]);
    if let Some(p) = signs.press.as_mut().filter(|p| p.id == id && p.uri == *uri && p.window == window) {
        (p.rect, p.drawn) = (area, frame);
    }
    let turn = signs.turn(uri, on).filter(|t| !ui.ctx.theme.reduce_motion && t.moves(now));
    let (at, burst) = turn.map_or((f32::from(u8::from(on)), None), |t| {
        (t.at(now), (t.burst == Some(id)).then_some((now - t.since) as f32))
    });
    if turn.is_some() {
        ui.ctx.request_repaint();
    }
    if at <= 0. {
        ui.painter().icon(center, px, Icon::PlusCircle, rest);
    } else if at >= 1. {
        ui.painter().icon(center, px, Icon::CheckCircle, *GREEN);
    } else {
        turning(&mut ui.painter(), center, px, look(at), rest);
    }
    // The sheet behind the check is asked for before the click, so that it is complete when it opens.
    if on && ui.pointer_in(area) && uri.kind().can_be_curated() {
        let since = ui.ctx.try_get::<(Id, f64)>(Id::new("save rest")).filter(|(last, _)| *last == id);
        let since = since.map_or(now, |(_, since)| since);
        ui.ctx.set(Id::new("save rest"), (id, since));
        if now - since < REST {
            ui.ctx.request_repaint_after(std::time::Duration::from_secs_f64(REST - (now - since)));
        } else {
            let order = v.app.settings.save_order;
            let view = Destinations { item: Some(uri.clone()), order, ..Destinations::default() };
            if let State::Ready(list) = v.app.store.destinations.view(&view) {
                for (_, place) in list.rows.loaded().take(sheet::LOADING) {
                    v.pictures.ahead(ui.ctx, &place.images, Vec2::splat(sheet::COVER));
                }
            }
            v.act(Action::Want(Query::Destinations(view, 0)));
        }
    }
    if let Some(time) = burst {
        // Above the edges of the list or the bar the sign stands in.
        let layer = ui.ctx.layer(id.with("burst"), Order::Popover);
        let screen = ui.ctx.screen;
        let mut over = Ui::new(ui.ctx, layer, id.with("burst"), screen);
        sparks(&mut over.painter(), center, px, time);
    }
}

/// The round box of a list with several choices: a thin ring that fills and gets the check.
pub(crate) fn check(p: &mut rust_glass::Painter, center: Vec2, at: f32) {
    if at >= 1. {
        p.icon(center, 16., Icon::CheckCircle, *GREEN);
    } else if at >= TICK_START {
        p.icon(center, 16. * look(at).size, Tick(look(at).tick), *GREEN);
    } else {
        let full = look(at).full;
        let ring = Rect::from_center_size(center, Vec2::splat(16.));
        p.stroke(ring, Corner::Circular(8.), 1. + 7. * full, DARK.icon_subdued.lerp(*GREEN, full));
    }
}

fn turning(p: &mut rust_glass::Painter, center: Vec2, px: f32, look: Look, rest: Color) {
    let px_now = px * look.size;
    if look.tick > 0. {
        p.icon(center, px_now, Tick(look.tick), *GREEN);
        return;
    }
    // The measures of the plus and its ring in the drawings of the icons.
    let (disk, line, arm) = if px >= 20. { (22. / 24., 2. / 24., 11. / 24.) } else { (1., 1.5 / 16., 0.5) };
    let arms = vec2(arm, line) * (px_now * look.plus);
    p.fill(Rect::from_center_size(center, arms), 0., rest);
    p.fill(Rect::from_center_size(center, vec2(arms.y, arms.x)), 0., rest);
    let circle = Rect::from_center_size(center, Vec2::splat(px_now * disk));
    let half = circle.width() / 2.;
    let width = line * px_now + (half - line * px_now) * look.full;
    p.stroke(circle, Corner::Circular(half), width, rest.lerp(*GREEN, look.full));
}

/// Where one spark is after `time` seconds: its place, side, angle and opacity.
fn spark(i: usize, px: f32, time: f32) -> (Vec2, f32, f32, f32) {
    // Uneven, but the same every time.
    let odd = |n: f32| (i as f32 * n + 0.37).fract();
    let part = ((time - BURST_START) / (BURST_SECONDS as f32 - BURST_START)).clamp(0., 1.);
    let way = 1. - (1. - part).powi(4);
    let angle = TAU * (i as f32 + 0.5 * odd(0.618)) / SPARKS as f32 - PI / 2.;
    // They leave the edge of the disk, never its face.
    let far = px * (EDGE + (0.95 - EDGE + 0.4 * odd(0.754)) * way);
    // More goes up than down, and at the end it begins to fall.
    let lift = px * (0.22 * way - 0.3 * part * part);
    let place = vec2(angle.cos() * far, angle.sin() * far - lift);
    let alpha = if part <= 0. { 0. } else { 1. - ((part - 0.4) / 0.6).clamp(0., 1.) };
    (place, px * (0.12 + 0.08 * odd(0.271)) * (1. - 0.45 * part), angle + 3. * way, alpha)
}

fn sparks(p: &mut rust_glass::Painter, center: Vec2, px: f32, time: f32) {
    let part = ((time - HALO.0) / (HALO.1 - HALO.0)).clamp(0., 1.);
    if part > 0. && part < 1. {
        let radius = px * (0.4 + 0.72 * Curve::ENTER.at(part));
        let ring = Rect::from_center_size(center, Vec2::splat(radius * 2.));
        p.stroke(ring, Corner::Circular(radius), px * 0.13 * (1. - part), GREEN.alpha(0.8 * (1. - part)));
    }
    for i in 0..SPARKS {
        let (place, side, angle, alpha) = spark(i, px, time);
        if alpha > 0. {
            let color = [ACCENT.highlight, VERIFIED, *GREEN][i % 3].alpha(alpha);
            let area = Rect::from_center_size(center + place, Vec2::splat(side));
            let corner = Corner::Circular(if i % 2 == 0 { side / 2. } else { side * 0.2 });
            p.turned(angle, |p| p.fill(area, corner, color));
        }
    }
}

/// Remembers that this sign was clicked. The sheet opens at it, and it has the sparks.
pub(crate) fn pressed(v: &mut View, id: Id, uri: &Uri, rect: Rect) {
    let signs = &mut v.local.signs;
    let (window, frame) = (signs.window, signs.frames[signs.window]);
    signs.press = Some(Press { id, uri: uri.clone(), rect, window, clicked: frame, drawn: frame });
}

/// The sign as a button. The caller decides what a click does.
#[allow(clippy::too_many_arguments)]
pub(crate) fn save_button(
    ui: &mut Ui,
    v: &mut View,
    id: impl std::hash::Hash,
    center: Vec2,
    px: f32,
    of: (&Uri, bool),
    enabled: bool,
    tip: &str,
) -> Response {
    save_button_in(ui, v, id, center, px, of, enabled, tip, DARK.subdued)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn save_button_in(
    ui: &mut Ui,
    v: &mut View,
    id: impl std::hash::Hash,
    center: Vec2,
    px: f32,
    of: (&Uri, bool),
    enabled: bool,
    tip: &str,
    rest: Color,
) -> Response {
    let area = Rect::from_center_size(center, Vec2::splat((px + 16.).max(32.)));
    ui.add_enabled(enabled, |ui| {
        let r = sense(ui, id, area, Role::Button, tip);
        let shown = grown(ui, &r, area);
        let hover = fade(ui.ctx, r.id.with("ink"), r.hovered, CONTROL_MS, Curve::PRODUCTIVE);
        let opacity = control_painter(ui, &r).opacity;
        let before = std::mem::replace(&mut ui.opacity, opacity);
        let rest = if ui.enabled { rest.lerp(DARK.text, hover) } else { DARK.subdued };
        sign(ui, v, r.id, area, px * shown.width() / area.width(), of, rest);
        ui.opacity = before;
        focus(ui, &r, area, area.width() / 2.);
        if ui.enabled {
            // The button of a 24 px icon is higher than it is wide. Its tooltip keeps clear of that height.
            let height = if px == 24. { 48. } else { area.height() };
            v.tip(ui, &Response { rect: Rect::from_center_size(center, vec2(area.width(), height)), ..r }, tip);
        }
        if r.clicked {
            pressed(v, r.id, of.0, area);
        }
        r
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sign_goes_from_the_plus_over_the_disk_to_the_check() {
        assert_eq!(look(0.), Look { size: 1., plus: 1., full: 0., tick: 0. });
        let disk = look(TICK_START);
        assert!(disk.plus == 0. && disk.full == 1. && disk.tick == 0. && (disk.size - 1.).abs() < 1e-3, "{disk:?}");
        let end = look(1.);
        assert!(end.tick == 1. && (end.size - 1.).abs() < 1e-3, "{end:?}");
        assert!(look(TICK_START / 2.).size < 0.9 && look((1. + TICK_START) / 2.).size > 1.1);
    }

    #[test]
    fn sparks_start_in_the_sign_and_are_gone_at_the_end() {
        for i in 0..SPARKS {
            let (start, _, _, alpha) = spark(i, 16., BURST_START);
            assert!((start.length() - 16. * EDGE).abs() < 1e-3 && alpha == 0.);
            let (middle, .., alpha) = spark(i, 16., 0.35);
            assert!(middle.length() > 8. && alpha > 0.9, "{middle:?} {alpha}");
            let (end, .., alpha) = spark(i, 16., BURST_SECONDS as f32);
            assert!(end.length() < 16. * 1.6 && alpha < 1e-3, "{end:?} {alpha}");
        }
    }

    #[test]
    fn a_change_of_mind_goes_on_from_where_the_sign_is() {
        let mut turn = Turn { uri: Uri::track("a"), to: true, from: 0., since: 1., burst: None };
        assert_eq!((turn.at(1.), turn.at(2.)), (0., 1.));
        let half = 1. + SAVE_SECONDS / 2.;
        let there = turn.at(half);
        turn = Turn { to: false, from: there, since: half, ..turn };
        assert!((turn.at(half) - 0.5).abs() < 1e-3 && turn.moves(half));
        assert!(turn.at(half + SAVE_OFF_SECONDS / 2. + 1e-6) == 0. && !turn.moves(half + SAVE_OFF_SECONDS));
    }

    #[test]
    fn the_last_drawing_of_the_growing_check_is_almost_the_icon() {
        let holes = |(pixels, ..): (Vec<u8>, u32, u32)| pixels.iter().filter(|p| **p < 128).count() as i32;
        let last = holes(Tick(0.999).paths(16.).rasterize(64));
        let icon = holes(Icon::CheckCircle.paths(16.).rasterize(64));
        let first = holes(Tick(0.).paths(16.).rasterize(64));
        assert!((last - icon).abs() < 40 && first < icon - 200, "{first} {last} {icon}");
    }
}
