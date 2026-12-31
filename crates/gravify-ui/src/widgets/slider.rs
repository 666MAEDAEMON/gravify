//! Shared progress rail. Callers decide when a preview becomes a command.
use super::eye::{rail, Line, Rail};
use crate::{
    theme::{shell::TRACK, Text, DARK, DISABLED, GREEN, TINTED},
    View,
};
use rust_glass::{input::Key, prelude::*};

pub struct Slider<'a> {
    pub label: &'a str,
    pub value: f64,
    pub max: f64,
    pub step: f64,
    pub enabled: bool,
    /// Highlight while the adjacent control is hovered.
    pub highlight: bool,
}

pub struct Slide {
    pub response: Response,
    pub preview: Option<f64>,
    pub keyboard: Option<f64>,
}

impl Slider<'_> {
    pub fn draw(self, ui: &mut Ui, v: &mut View, id: Id, area: Rect) -> Slide {
        self.draw_line(ui, v, id, area, Line::Value)
    }

    pub(crate) fn draw_line(self, ui: &mut Ui, v: &mut View, id: Id, area: Rect, line: Line) -> Slide {
        let max = self.max.max(0.);
        let enabled = ui.enabled && self.enabled && max > 0.;
        let r = slider(ui, area, id, enabled, self.label);
        let value = self.value.clamp(0., max);
        let keyboard = if enabled { keyboard(ui, &r, value, self.step, max) } else { None };
        let preview =
            (enabled && (r.held || r.released) && !ui.ctx.input.canceled).then(|| f64::from(pointer(ui, area)) * max);
        let shown = preview.or(keyboard).unwrap_or(value);
        let ratio = if max > 0. { (shown / max) as f32 } else { 0. };
        let active = self.highlight || r.hovered || r.held || ui.ctx.shows_focus(id);
        track(ui, v, &r, ratio, active, enabled, line);
        if enabled && ui.ctx.shows_focus(id) {
            let ring = area.expand(2.);
            ui.painter().stroke(ring, Corner::Circular(ring.height() * 0.5), 2., DARK.text);
            v.mark(ui, "slider-focus", ring);
        }
        if let Some(node) = ui.ctx.access_edit(id) {
            node.numeric =
                Some(rust_glass::accessibility::Numeric { value: shown, min: 0., max, step: Some(self.step) });
        }
        Slide { response: r, preview, keyboard }
    }
}

/// A slider with a few places its handle stops at. What it stands on is written above the handle.
pub(crate) struct Stops<'a> {
    pub label: &'a str,
    pub at: usize,
    pub count: usize,
    pub name: &'a dyn Fn(usize) -> String,
}

impl Stops<'_> {
    /// Returns where the handle was moved to.
    pub fn draw(self, ui: &mut Ui, v: &mut View, id: Id, area: Rect) -> (Response, Option<usize>) {
        let last = self.count.saturating_sub(1).max(1) as f64;
        let r = slider(ui, area, id, ui.enabled, self.label);
        let to = keyboard(ui, &r, self.at as f64, 1., last)
            .or((r.held && !ui.ctx.input.canceled).then(|| f64::from(pointer(ui, area)) * last))
            .map(|to| to.round() as usize);
        let at = to.unwrap_or(self.at);
        let name = (self.name)(at);
        if let Some(node) = ui.ctx.access_edit(id) {
            node.numeric =
                Some(rust_glass::accessibility::Numeric { value: at as f64, min: 0., max: last, step: Some(1.) });
        }
        let place = |i: usize| area.min.x + area.width() * (i as f64 / last) as f32;
        let (x, y) = (place(at), area.min.y + 13.);
        ui.painter().fill(rect(area.min.x, y, area.width(), 4.), 2., TINTED.highlight);
        ui.painter().fill(rect(area.min.x, y, x - area.min.x, 4.), 2., *GREEN);
        for i in 0..self.count {
            ui.painter().fill(rect(place(i), y, 4., 4.), 2., DARK.text);
        }
        let handle = Rect::from_center_size(vec2(x, area.center().y), Vec2::splat(24.));
        if crate::theme::eyes() {
            super::eye::eye(&mut ui.painter(), handle.center(), vec2(7., 22.), DARK.text);
        } else {
            ui.painter().fill(handle, 12., DARK.text);
        }
        ui.focus_ring(id, handle.expand(2.), 14.);
        let name = v.text(ui, &name, Text::Small);
        ui.painter().text(vec2(x - name.size.x / 2., handle.min.y - 24.), &name, DARK.subdued);
        v.mark(ui, "stops", area);
        v.mark(ui, "stops-handle", handle);
        (r, to.filter(|to| *to != self.at))
    }
}

fn track(ui: &mut Ui, v: &mut View, r: &Response, value: f32, active: bool, enabled: bool, line: Line) {
    let area = r.rect;
    let back = rect(area.min.x, area.center().y - 2.0, area.width(), 4.0);
    v.mark(ui, "progress-bar", area);
    v.mark(ui, "progress-bar-background", back);
    if rail(ui, v, Rail { area, value, line, active, enabled, right_to_left: false }) {
        return;
    }
    let x = back.min.x + value * back.width();
    let color = if active && enabled {
        *GREEN
    } else if enabled {
        DARK.text
    } else {
        DARK.text.alpha(DISABLED)
    };
    ui.painter().fill(back, Corner::Circular(2.0), *TRACK);
    if value > 0.0 {
        ui.painter().fill(rect(back.min.x, back.min.y, x - back.min.x, 4.0), Corner::Circular(2.0), color);
    }
    if enabled && active {
        v.mark(ui, "progress-bar-knob", Rect::from_center_size(vec2(x, area.center().y), Vec2::splat(12.)));
        ui.painter().fill(rect(x - 6.0, area.center().y - 6.0, 12.0, 12.0), Corner::Circular(6.0), DARK.text);
    }
}

fn slider(ui: &mut Ui, area: Rect, id: Id, enabled: bool, label: &str) -> Response {
    if enabled {
        ui.focusable(id);
    }
    let r = ui.interact(id, area, if enabled { Sense::Drag } else { Sense::Hover });
    if enabled && r.pressed {
        ui.ctx.set_focus(Some(id));
    }
    if r.hovered {
        ui.ctx.cursor =
            if enabled { rust_glass::context::Cursor::Pointer } else { rust_glass::context::Cursor::NotAllowed };
    }
    if let Some(node) = ui.access(id, rust_glass::accessibility::Role::Slider, area) {
        node.disabled = !enabled;
        node.label = label.into();
    }
    r
}

fn keyboard(ui: &mut Ui, r: &Response, value: f64, step: f64, max: f64) -> Option<f64> {
    if let Some(n) = ui.ctx.take_access_number(r.id) {
        return Some(n.clamp(0.0, max));
    }
    let m = ui.ctx.input.modifiers;
    if !r.focused || m.ctrl || m.command || m.alt || m.shift {
        return None;
    }
    let i = &mut ui.ctx.input;
    let to = if i.take_key(Key::Home) {
        0.0
    } else if i.take_key(Key::End) {
        max
    } else if i.take_key(Key::Left) || i.take_key(Key::Down) {
        value - step
    } else if i.take_key(Key::Right) || i.take_key(Key::Up) {
        value + step
    } else {
        return None;
    };
    Some(to.clamp(0.0, max))
}

fn pointer(ui: &Ui, area: Rect) -> f32 {
    ui.ctx.input.pointer.map_or(0.0, |p| ((p.x - area.min.x) / area.width().max(1.)).clamp(0.0, 1.0))
}
