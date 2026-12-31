//! The small window that is there while a start waits for a newer version. The icon is the progress: Grave rises out of
//! his lines, and when he stands on them the icon opens into the window that comes next.

use crate::motion::{self, transition, Curve};
use crate::theme::{update::*, Text, DARK, ELEVATED, GREEN};
use crate::widgets::{Grave, AROUND, LINES};
use rust_glass::accessibility::Role;
use rust_glass::input::Key;
use rust_glass::paint::{Feather, Painter};
use rust_glass::prelude::*;

/// What the window shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown<'a> {
    pub text: &'a str,
    /// From 0 to 1.
    pub part: f32,
    /// The new version starts. Nothing can be skipped any more.
    pub opening: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wish {
    /// Open this version instead.
    Skip,
    Drag,
}

/// Fills the whole screen of `ctx`.
pub fn draw(ctx: &mut Context, shown: &Shown) -> Option<Wish> {
    crate::theme::write_in(ctx, crate::words::language());
    let screen = ctx.screen;
    ctx.theme.dark = true;
    ctx.clear_color = DARK.base;
    let id = Id::new("update-window");
    // A version that is loaded already is all there in the first frame, and he still has to come out of his lines.
    let first = ctx.try_get::<bool>(id).is_none();
    ctx.set(id, true);
    let target = if first { 0. } else { shown.part };
    let part = transition(ctx, id.with("part"), target, motion::UPDATE_RISE_MS, Curve::EASE_OUT);
    if first {
        ctx.request_repaint();
    }
    let opening = shown.opening && part >= 1.;
    let open = motion::fade(ctx, id.with("open"), opening, motion::UPDATE_OPEN_MS, Curve::PRODUCTIVE);
    let layer = ctx.layer(id, Order::Content);
    let ui = &mut Ui::new(ctx, layer, id, screen);
    let icon = Rect::from_center_size(vec2(screen.center().x, ICON_TOP + ICON / 2.), Vec2::splat(ICON));
    if open > 0. {
        opens(ui, icon, open);
    } else {
        ui.painter().fill(icon, ICON / 2., *GREEN);
    }
    if open < 0.25 {
        let moves = !ui.ctx.theme.reduce_motion && part < 1.;
        // The higher he is, the calmer the lines.
        let sway = if moves { (ui.ctx.time as f32 * SWAY_SPEED).sin() * SWAY * (1. - part) } else { 0. };
        if moves {
            ui.ctx.request_repaint();
        }
        let mut p = ui.painter();
        p.opacity *= 1. - open * 4.;
        grave(&mut p, icon, part, sway, Grave::Winks, DARK.press);
    }
    let text = ui.layout_text(shown.text, &Text::Small.style(false).clamp_lines(screen.width() - 32., 1));
    let line = Rect::from_min_size(vec2(screen.min.x, TEXT_TOP), vec2(screen.width(), text.size.y));
    ui.painter().text_centered(line, &text, DARK.subdued, 1.);
    if let Some(node) = ui.access(id.with("progress"), Role::ProgressIndicator, icon) {
        node.label(shown.text);
        node.numeric(f64::from(shown.part) * 100., 0., 100., None);
    }
    ui.painter().stroke(screen, CORNER, 1., DARK.line);
    if shown.opening {
        return None;
    }
    let close = Rect::from_min_size(vec2(screen.max.x - 40., 8.), Vec2::splat(32.));
    let r = ui.interact(id.with("skip"), close, Sense::Click);
    ui.ctx.access_label(r.id, crate::words::t("Not now"));
    let color = if r.hovered || r.focused { DARK.text } else { DARK.icon_subdued };
    for (a, b) in [(-CROSS, CROSS), (CROSS, -CROSS)] {
        ui.painter().line(close.center() + vec2(-CROSS, a), close.center() + vec2(CROSS, b), 1.5, color);
    }
    if r.clicked || ui.ctx.input.key(Key::Escape) {
        return Some(Wish::Skip);
    }
    (ui.ctx.input.pressed && !ui.pointer_in(close)).then_some(Wish::Drag)
}

/// Grave on his way out of the lines. At 1 this is the icon.
pub(crate) fn grave(p: &mut Painter, icon: Rect, part: f32, sway: f32, head: Grave, ink: Color) {
    let unit = icon.width() / 64.;
    let around = icon.min + AROUND * unit;
    // Nothing of him is seen below the upper line.
    let edge = (LINES[0].radius + sway + LINES[0].width / 2. + GAP) * unit;
    let mask = p.add_mask(Rect::from_center_size(around, Vec2::splat(edge * 2.)), edge, true, Feather::default());
    let below = vec2(-0.1, 1.) * (DEPTH * unit * (1. - part));
    p.with_mask(mask, |p| p.icon(icon.center() + below, icon.width(), head, ink));
    for (line, sway) in LINES.iter().zip([sway, -sway]) {
        let [from, to] = [line.from, line.to].map(|p| (p.y - AROUND.y).atan2(p.x - AROUND.x));
        p.arc(around, (line.radius + sway) * unit, line.width * unit, from, to - from, ink, ink);
    }
}

/// The disc turns into a window, and the head and the two lines into what is in it.
fn opens(ui: &mut Ui, icon: Rect, open: f32) {
    let window = Rect::from_center_size(icon.center(), WINDOW);
    let unit = icon.width() / 64.;
    let between = |a: Rect, b: Rect| Rect { min: a.min + (b.min - a.min) * open, max: a.max + (b.max - a.max) * open };
    let mix = |a: f32, b: f32| a + (b - a) * open;
    let mut p = ui.painter();
    let frame = between(icon, window);
    p.fill(frame, mix(icon.width() / 2., 10.), GREEN.lerp(DARK.press, open));
    // They take over from the head and the lines, which fade at the same time.
    let whole = p.opacity;
    p.opacity = whole * (open * 4.).min(1.);
    let mut player = frame;
    for (from, to) in PANELS {
        let from = Rect::from_min_size(icon.min + from.min * unit, from.size() * unit);
        let to = Rect::from_min_size(window.min + to.min, to.size());
        let round = mix(from.height().min(from.width()) / 2.5, 5.);
        player = between(from, to);
        p.fill(player, round, DARK.press.lerp(ELEVATED.base, open));
    }
    let bar = Rect::from_min_size(player.min + BAR.min, vec2(BAR.width() * open, BAR.height()));
    p.opacity = whole * (open * 2. - 1.).max(0.);
    p.fill(bar, BAR.height() / 2., *GREEN);
}
