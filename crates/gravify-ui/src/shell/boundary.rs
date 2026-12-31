//! The divider follows the pointer even across a gap between allowed panel widths.
use crate::{
    motion::{self, Curve},
    theme::DARK,
    words::t,
    View,
};
use gravify_state::{
    panels::{LEFT_COLLAPSED, SIDE_MAX, SIDE_MIN},
    Action,
};
use rust_glass::{accessibility::Role, context::Cursor, input::Key, prelude::*};

pub(super) fn skip(ui: &mut Ui, v: &mut View) {
    let id = Id::new("skip-to-content");
    ui.focusable(id);
    // A press takes the ring away before the link is drawn again, but it may have been a press on the link.
    if ui.ctx.take::<bool>(id) && ui.ctx.input.pressed {
        let to = (ui.ctx.under_pointer() == Some(id)).then(|| Id::new("main"));
        if to.is_some() || ui.ctx.has_focus(id) {
            ui.ctx.set_focus(to);
        }
    }
    if !ui.ctx.input.focused && ui.ctx.has_focus(id) {
        ui.ctx.set_focus(None);
    }
    if !ui.ctx.shows_focus(id) {
        return;
    }
    ui.ctx.set(id, true);
    let layer = ui.ctx.layer(id, Order::Popover);
    let area = rect(8., 8., 188., 48.);
    ui.ctx.client_area(area);
    let ui = &mut Ui::new(ui.ctx, layer, id, area);
    let r = ui.interact(id, area, Sense::Click);
    let label = v.text(ui, t("Skip to content"), crate::theme::Text::BodyBold);
    ui.painter().fill(area, 24., DARK.text);
    ui.painter().text_centered(area, &label, DARK.base, 1.);
    v.mark(ui, "skip-to-content", area);
    if r.clicked {
        ui.ctx.focus_with_keys(Id::new("main"));
    }
}

fn current(v: &View, left: bool) -> i32 {
    if left {
        v.app.panels.left_width()
    } else {
        v.app.panels.right_width()
    }
}

fn change(v: &mut View, left: bool, to: i32) {
    if current(v, left) != to {
        v.act(if left { Action::DragLeft(to) } else { Action::DragRight(to) });
    }
}

pub(crate) fn step(v: &mut View, left: bool, increase: bool) {
    if !left && v.app.panels.right_panel.open().is_none() {
        return;
    }
    let w = current(v, left);
    let target = match (left, w, increase) {
        (true, LEFT_COLLAPSED, true) => SIDE_MIN,
        (true, SIDE_MIN, false) => LEFT_COLLAPSED,
        (_, _, true) => (w / 10 + 1) * 10,
        _ => (w - 1) / 10 * 10,
    };
    change(v, left, target);
}

pub(super) fn divider(ctx: &mut Context, v: &mut View, area: Rect, left: bool) {
    let name = if left { "left-resizer" } else { "right-resizer" };
    let id = Id::new(name);
    let layer = ctx.layer(id, Order::Content);
    let ui = &mut Ui::new(ctx, layer, id, area);
    ui.focusable(id);
    let r = ui.interact(id, area, Sense::Drag);
    let w = current(v, left);
    let (min, max) = if left {
        (LEFT_COLLAPSED, SIDE_MAX.min(v.app.panels.window() - 448 - 4 * v.app.panels.gap()))
    } else {
        v.app.panels.right_range()
    };
    if let Some(n) = ui.access(id, Role::Slider, area) {
        n.label(t("Resize sidebar")).numeric(w.into(), min.into(), max.into(), Some(10.));
    }
    if r.hovered || r.held {
        ui.ctx.cursor = Cursor::ResizeHorizontal;
    }
    if r.double_clicked && left {
        ui.ctx.set(id, 0_i32);
        v.act(Action::DoubleClickLeft);
    } else if r.pressed {
        ui.ctx.set(id, w);
    } else if (r.held || r.released) && !ui.ctx.input.canceled {
        if let Some(p) = r.pointer {
            let dx = (p.x - ui.ctx.input.press_origin.x).round() as i32;
            if ui.ctx.get::<i32>(id) > 0 {
                let start = ui.ctx.get::<i32>(id);
                change(v, left, if left { start + dx } else { start - dx });
            }
        }
    } else if let Some(value) = ui.ctx.take_access_number(id) {
        change(v, left, value.round() as i32);
    } else if r.focused && !ui.ctx.input.modifiers.alt {
        let input = &mut ui.ctx.input;
        if input.take_key(Key::Left) || input.take_key(Key::Down) {
            step(v, left, false)
        }
        if input.take_key(Key::Right) || input.take_key(Key::Up) {
            step(v, left, true)
        }
        if input.take_key(Key::Home) {
            change(v, left, min)
        }
        if input.take_key(Key::End) {
            change(v, left, max)
        }
    }
    let on = r.hovered || r.held || ui.ctx.shows_focus(id);
    let fade = motion::fade(ui.ctx, id.with("line"), on, motion::TOGGLE_MS, Curve::EASE_OUT);
    if fade > 0. {
        let line = rect(area.center().x - 0.5, area.min.y + 8., 1., (area.height() - 16.).max(0.));
        ui.painter().fill(line, 0., DARK.icon_subdued.alpha(fade));
        v.mark(ui, "resize-hairline", line);
    }
    v.mark(ui, "LayoutResizer__resize-bar", area);
    v.mark(ui, name, area);
}
