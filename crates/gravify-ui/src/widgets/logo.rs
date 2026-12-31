use super::grave::{blink, Grave};
use crate::motion::{Curve, RISE_OVER, RISE_SECONDS, RISE_TOP};
use crate::{
    theme::{self, GREEN},
    View,
};
use rust_glass::prelude::*;

pub(crate) fn logo(ui: &mut Ui, v: &mut View, center: Vec2, size: f32) {
    let a = Rect::from_center_size(center, Vec2::splat(size));
    ui.painter().fill(a, Corner::Circular(size / 2.), *GREEN);
    ui.painter().icon(center, size, Grave::Icon, theme::ACCENT.text);
    v.mark(ui, "gravify-logo", a);
}

/// How far Grave is out of his lines, and his face, `time` seconds after he set out.
pub(super) fn rise(time: f64) -> (f32, Grave) {
    let part = (time / RISE_SECONDS) as f32;
    let high = match part / RISE_TOP {
        up if up < 1. => (1. + RISE_OVER) * Curve::EASE_OUT.at(up),
        _ => 1. + RISE_OVER * (1. - Curve::EASE_IN_OUT.at((part - RISE_TOP) / (1. - RISE_TOP))),
    };
    let face = match part {
        p if p < 0.35 => Grave::Shut,
        p if p < 0.8 => Grave::Looks(0),
        _ => Grave::Winks,
    };
    (high, face)
}

/// Grave without his disc. The first time that he is seen he rises from behind his lines, and nothing waits for that.
/// While the program `waits` for somebody his eyes close in turn.
pub(crate) fn rising(ui: &mut Ui, v: &mut View, center: Vec2, size: f32, waits: bool) {
    let id = Id::new("grave rises");
    let now = ui.ctx.time;
    let since = ui.ctx.try_get(id).unwrap_or(now);
    ui.ctx.set::<f64>(id, since);
    let moves = !ui.ctx.theme.reduce_motion && ui.ctx.input.focused;
    let time = if moves { now - since } else { RISE_SECONDS };
    let (high, face) = match time {
        time if time < RISE_SECONDS => {
            ui.ctx.request_repaint();
            rise(time)
        }
        _ if waits && moves => {
            let (step, rest) = blink(time - RISE_SECONDS);
            match rest {
                Some(rest) => ui.ctx.request_repaint_after(std::time::Duration::from_secs_f64(rest)),
                None => ui.ctx.request_repaint(),
            }
            (1., Grave::Looks(step))
        }
        _ => (1., if waits { Grave::Looks(0) } else { Grave::Winks }),
    };
    // The drawing has 64 units, and he fills 52 of them.
    let whole = (size * 64. / 52. / 2.).round() * 2.;
    let icon = Rect::from_center_size(center, Vec2::splat(whole));
    crate::update_window::grave(&mut ui.painter(), icon, high, 0., face, *GREEN);
    v.mark(ui, "gravify-logo", Rect::from_center_size(center, Vec2::splat(size)));
}
