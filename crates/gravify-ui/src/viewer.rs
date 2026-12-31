//! What the two viewers of short clips have in common: the Watch Feed of an album, an artist or a playlist, and the one
//! that the cards of Home open. A viewer grows out of the picture that was clicked and goes back into it.

use crate::flight::ramp;
use crate::motion::{transition, Curve, ARRIVE_MS, FLIGHT, WATCH_APART};
use crate::theme::{cover_radius, enter, radius, Region, DARK};
use crate::view::View;
use crate::widgets;
use gravify_model::RgbColor;
use rust_glass::animation::Spring;
use rust_glass::input::Key;
use rust_glass::prelude::*;

pub(crate) struct Viewer {
    /// The picture that was clicked.
    from: Rect,
    /// How far it is open.
    part: Spring,
    time: f64,
    closing: bool,
    /// Where the page below stands. Its own state is forgotten when it is not drawn for long.
    top: f32,
    covered: bool,
    wheel: f32,
    stepped: f64,
}

/// What the wheel has to turn for a step. A touchpad sends many small parts.
const TURN: f32 = 30.;

impl Viewer {
    pub fn new(ui: &mut Ui, v: &View, from: Rect) -> Self {
        // The keys belong to the viewer now.
        ui.ctx.set_focus(None);
        ui.ctx.request_repaint();
        Self {
            from,
            part: Spring::new(0.),
            time: ui.ctx.time,
            closing: false,
            top: v.app.scroll_top,
            covered: false,
            wheel: 0.,
            stepped: f64::NEG_INFINITY,
        }
    }

    pub fn close(&mut self, ctx: &mut Context) {
        self.closing = true;
        ctx.request_repaint();
    }

    /// One step further. False when it is closed.
    fn step(&mut self, ctx: &mut Context) -> bool {
        let to = if self.closing { 0. } else { 1. };
        let dt = ((ctx.time - self.time) as f32).clamp(0., 1. / 24.);
        self.time = ctx.time;
        if ctx.theme.reduce_motion {
            self.part = Spring::new(to);
        } else {
            self.part.step_within(to, FLIGHT, dt, 0.002);
        }
        if self.part.value != to {
            ctx.request_repaint();
        }
        !(self.closing && self.part.value == 0.)
    }

    /// Where the clip is that will stand at `place`.
    pub fn at(&self, place: Rect) -> Rect {
        self.from.lerp(&place, self.part.value)
    }

    /// The dark ground, with a little of the color of what is shown. It is dark in every theme, like a picture.
    pub fn ground(&self, ui: &mut Ui, area: Rect, color: Option<RgbColor>) {
        let _dark = enter(Region::Media);
        // Nothing below it is under the pointer any more, until it goes away again.
        if !self.closing {
            ui.interact(Id::new("viewer ground"), area, Sense::Hover);
        }
        let (corner, shown) = (*radius::PANEL, ramp(self.part.value, 0.6));
        ui.painter().fill(area, corner, DARK.press.fade(shown));
        let to = color.map_or(DARK.press, widgets::solid);
        let id = Id::new("viewer color");
        let mut channel = |n, x| transition(ui.ctx, id.with(n), x, ARRIVE_MS, Curve::EASE_OUT);
        let lit = Color::rgb(channel(0, to.r), channel(1, to.g), channel(2, to.b));
        ui.painter().gradient(area, corner, lit.alpha(0.32 * shown), lit.alpha(0.), vec2(0., 1.));
    }

    /// Darker towards the bottom of the clip, where words stand on it.
    pub fn shade(ui: &mut Ui, clip: Rect, height: f32) {
        let shade = rect(clip.min.x, clip.max.y - height, clip.width(), height);
        let round = cover_radius(*radius::PANEL, clip);
        let corner = Corner::Radii([0., 0., round, round]);
        ui.painter().gradient(shade, corner, DARK.press.alpha(0.), DARK.press.alpha(0.75), vec2(0., 1.));
    }

    /// How strong everything beside the clip is. Words that stand on it wait until it is nearly there.
    pub fn beside(&self) -> f32 {
        ramp(self.part.value - 0.8, 0.2)
    }

    /// Which way to go for what the wheel turned, one clip at a time.
    pub fn wheel(&mut self, ui: &mut Ui, area: Rect, more: bool) -> i32 {
        self.wheel += ui.scroll_wheel(Id::new("viewer wheel"), area, false, more).y;
        let now = ui.ctx.time;
        if now - self.stepped < WATCH_APART {
            self.wheel = 0.;
        }
        if self.wheel.abs() < TURN {
            return 0;
        }
        self.stepped = now;
        if std::mem::take(&mut self.wheel) < 0. {
            1
        } else {
            -1
        }
    }
}

/// Draws `clip` over `page`. The page is only drawn while a part of it can be seen, and only one of the two gets the
/// input. `None` when the viewer is closed.
pub(crate) fn over(
    ui: &mut Ui,
    v: &mut View,
    mut viewer: Viewer,
    page: impl FnOnce(&mut Ui, &mut View),
    clip: impl FnOnce(&mut Ui, &mut View, &mut Viewer),
) -> Option<Viewer> {
    let open = viewer.step(ui.ctx);
    if open && viewer.part.value == 1. {
        viewer.covered = true;
        v.scroll.top = viewer.top;
    } else {
        if std::mem::take(&mut viewer.covered) {
            v.local.scroll_to = Some(viewer.top);
        }
        let input = (!viewer.closing).then(|| std::mem::take(&mut ui.ctx.input));
        page(ui, v);
        if let Some(input) = input {
            ui.ctx.input = input;
        }
    }
    if !open {
        return None;
    }
    let input = viewer.closing.then(|| std::mem::take(&mut ui.ctx.input));
    clip(ui, v, &mut viewer);
    if let Some(input) = input {
        ui.ctx.input = input;
    }
    Some(viewer)
}

/// The keys of a viewer over `area`: not while something is typed, and not while a menu, a window or another panel has
/// them. One that is held down counts once unless it may `repeat`.
pub(crate) fn key(ui: &mut Ui, v: &View, area: Rect, key: Key, repeat: bool) -> bool {
    let shell = &v.local.shell;
    let taken = v.local.menu.is_some()
        || v.app.dialog.is_some()
        || shell.typing
        || shell.owns_input()
        || v.local.cinema.active();
    let m = ui.ctx.input.modifiers;
    if taken || m.ctrl || m.alt || m.command || m.shift && key != Key::Char('?') {
        return false;
    }
    let elsewhere = |id| id != Id::new("main") && !ui.ctx.area_of(id).is_some_and(|r| area.contains(r.center()));
    if ui.ctx.key_focus().is_some_and(elsewhere) {
        return false;
    }
    let held = ui.ctx.input.repeat;
    ui.ctx.input.take_key(key) && (repeat || !held)
}
