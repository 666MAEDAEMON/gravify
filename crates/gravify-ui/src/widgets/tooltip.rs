//! One non-interactive tooltip. A trigger has to be offered again each frame.

use crate::motion::{Curve, TOOLTIP_FADE};
use crate::theme::{radius, Text, DARK, MENU_SHADOW, SHADOW, TOOLTIP};
use crate::View;
use rust_glass::prelude::*;
use std::time::Duration;

struct Trigger {
    id: Id,
    rect: Rect,
    label: String,
    delay: f64,
    pointer: bool,
    clicked: bool,
    right: bool,
}

#[derive(Clone, Copy)]
struct Hover {
    id: Id,
    since: f64,
    dismissed: bool,
    menu: bool,
}

fn key() -> Id {
    Id::new("hover-or-focus-tooltip")
}

pub(crate) fn offer(ui: &mut Ui, r: &Response, text: &str, delay: f64) {
    offer_at(ui, r, text, delay, false);
}

pub(crate) fn offer_at(ui: &mut Ui, r: &Response, text: &str, delay: f64, right: bool) {
    if !ui.enabled || text.is_empty() || !(r.hovered || ui.ctx.shows_focus(r.id)) || !r.rect.intersects(&ui.clip) {
        return;
    }
    let mut candidate: Option<Trigger> = ui.ctx.take(key());
    if r.hovered || candidate.as_ref().is_none_or(|c| !c.pointer) {
        candidate = Some(Trigger {
            id: r.id,
            rect: r.rect,
            label: text.to_owned(),
            delay,
            right,
            pointer: r.hovered,
            clicked: r.clicked || r.pressed || r.secondary_clicked,
        });
    }
    ui.ctx.set(key(), candidate);
}

/// From the control to the tooltip.
pub(crate) const GAP: f32 = 9.;

pub(crate) fn place(anchor: Rect, size: Vec2, screen: Rect, scale: f32) -> Rect {
    let bounds = screen.shrink(10.);
    let above = anchor.min.y - size.y - GAP;
    let y = if above < bounds.min.y { anchor.max.y + GAP } else { above };
    let x = anchor.center().x - size.x / 2.;
    let snapped = |x: f32| (x * scale).round() / scale;
    Rect::from_min_size(vec2(snapped(x), snapped(y)), size).clamp_inside(bounds)
}

pub(crate) fn surface(ui: &mut Ui, area: Rect) {
    let corner = Corner::Circular(*radius::BASE);
    let mut p = ui.painter();
    p.shadow(area.translate(vec2(0., 16.)), corner, 24., *SHADOW);
    p.shadow(area.translate(vec2(0., 6.)), corner, 8., *MENU_SHADOW);
    p.fill(area, corner, *TOOLTIP);
}

pub(crate) fn draw(ctx: &mut Context, v: &mut View) {
    let key = key();
    let previous: Option<Hover> = ctx.take(key);
    let candidate: Option<Trigger> = ctx.take(key);
    // The button of a menu keeps its state below the menu, and in the frame that closes it.
    let menu = v.local.menu.is_some();
    let Some(trigger) = candidate.filter(|_| !menu) else {
        ctx.set(key, previous.filter(|h| menu || h.menu).map(|h| Hover { menu, ..h }));
        return;
    };
    let new = Hover { id: trigger.id, since: ctx.time, dismissed: false, menu: false };
    let mut hover = previous.filter(|h| h.id == trigger.id).unwrap_or(new);
    hover.dismissed |= trigger.clicked || ctx.input.pressed || ctx.input.secondary_clicked;
    ctx.set(key, Some(hover));
    if hover.dismissed {
        return;
    }
    let elapsed = ctx.time - hover.since - trigger.delay;
    if elapsed < 0. {
        ctx.request_repaint_after(Duration::from_secs_f64(-elapsed));
        return;
    }
    let opacity = if ctx.theme.reduce_motion || elapsed >= TOOLTIP_FADE {
        1.
    } else {
        ctx.request_repaint();
        Curve::EASE_IN_OUT.at((elapsed / TOOLTIP_FADE) as f32)
    };
    let screen = ctx.screen;
    let layer = ctx.layer(key, Order::Tooltip);
    let mut ui = Ui::new(ctx, layer, key, screen);
    let width = (screen.width() - 24.).clamp(1., 334.);
    let text = v.wrapped(&mut ui, &trigger.label, Text::Small, width, 4);
    let size = text.size + vec2(16., 8.);
    let area = if trigger.right {
        Rect::from_min_size(vec2(trigger.rect.max.x + 8., trigger.rect.center().y - size.y / 2.), size)
            .clamp_inside(screen.shrink(8.))
    } else {
        place(trigger.rect, size, screen, ui.ctx.pixels_per_point)
    };
    ui.opacity = opacity;
    surface(&mut ui, area);
    ui.painter().text(area.min + vec2(8., 4.), &text, DARK.text);
    v.mark(&ui, "hover-or-focus-tooltip", area);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn player_and_navigation_tips_flip_and_stay_on_screen() {
        let screen = rect(0., 0., 1440., 900.);
        let tip = |anchor| place(anchor, vec2(43., 28.), screen, 1.);
        assert_eq!(tip(rect(704., 828., 32., 32.)), rect(699., 791., 43., 28.));
        assert_eq!(tip(rect(455., 8., 48., 48.)).min.y, 65.);
        assert_eq!(tip(rect(1416., 840., 24., 24.)).max.x, 1430.);
    }
}
