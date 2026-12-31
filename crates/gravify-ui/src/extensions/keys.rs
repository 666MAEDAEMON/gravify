//! Where the user chooses keys for the player, under the cards of the Extensions page.

use super::built_in::GAP;
use super::manage::line;
use crate::shortcuts;
use crate::theme::{Text, DARK, TINTED};
use crate::widgets::{self, Fill, Size};
use crate::words::{put, t};
use crate::View;
use gravify_state::builtin::{BuiltIn, Change, Order};
use gravify_state::{Action, Route, Setting};
use rust_glass::input::Key;
use rust_glass::prelude::*;

#[derive(Default)]
pub(super) struct Local {
    /// The next key is for this one.
    waits: Option<Order>,
    /// Keys that were refused, because they do something else everywhere.
    taken: Option<String>,
}

fn choose(v: &mut View, order: Order, keys: Option<String>) {
    v.act(Action::Set(Setting::BuiltIn(Change::Key(order, keys))));
}

/// Before all other keys. Does what the user chose, or learns the key that was pressed. `typing` is in a text field.
pub(crate) fn pressed(ctx: &mut Context, v: &mut View, typing: bool) {
    if !v.app.has(BuiltIn::OwnKeys) {
        return;
    }
    let waits = v.local.extensions.keys.waits.filter(|_| v.app.page().route == Route::Extensions && !typing);
    v.local.extensions.keys.waits = waits;
    for (key, m) in ctx.input.keys.clone() {
        if let Some(order) = waits {
            ctx.input.take_key(key);
            if ctx.input.repeat {
                continue;
            }
            let local = &mut v.local.extensions.keys;
            (local.waits, local.taken) = (None, None);
            match (key, shortcuts::written(m, key)) {
                (Key::Backspace | Key::Delete, _) => choose(v, order, None),
                (_, Some(keys)) if shortcuts::is_taken(m, key) => local.taken = Some(keys),
                (_, Some(keys)) => choose(v, order, Some(keys)),
                // Escape, and keys that move the focus.
                _ => {}
            }
            return;
        }
        // One letter is a letter in a field, and a key with Ctrl belongs to the field too.
        let Some(keys) = shortcuts::written(m, key).filter(|_| !typing) else { continue };
        if let Some(order) = v.app.settings.built_in.keys.order(&keys) {
            ctx.input.take_key(key);
            if !ctx.input.repeat {
                shortcuts::own(ctx, v, order);
            }
        }
    }
}

const ROW: f32 = 40.;

pub(super) fn choice(ui: &mut Ui, v: &mut View, x: f32, w: f32) {
    let y = ui.allocate(vec2(w, 72.)).min.y;
    line(ui, v, rect(x, y + 12., w, 24.), t("Your own keys"), Text::BodyBold, DARK.text);
    let hint = match &v.local.extensions.keys.taken {
        Some(keys) => put("{0} does something else already.", keys),
        None => t("Click on one and press the key for it. Backspace takes it away.").to_owned(),
    };
    line(ui, v, rect(x, y + 40., w, 20.), &hint, Text::Marginal, DARK.subdued);
    v.mark(ui, "own-keys-hint", rect(x, y + 40., w, 20.));
    let (columns, wide) = super::built_in::grid(w);
    let rows = Order::ALL.len().div_ceil(columns);
    let y = ui.allocate(vec2(w, rows as f32 * ROW + 16.)).min.y;
    for (i, &order) in Order::ALL.iter().enumerate() {
        let (column, row) = (i / rows, i % rows);
        let row = rect(x + column as f32 * (wide + GAP), y + row as f32 * ROW, wide, ROW - 4.);
        if !row.intersects(&ui.clip) {
            continue;
        }
        let waits = v.local.extensions.keys.waits == Some(order);
        let keys = v.app.settings.built_in.keys.of(order).map(shortcuts::told);
        let label = match (waits, &keys) {
            (true, _) => t("Press a key"),
            (_, Some(keys)) => keys,
            _ => t("Choose"),
        };
        ui.painter().fill(rect(row.min.x, row.max.y + 1., wide, 1.), 0., TINTED.base);
        let fill = if waits {
            Fill::White
        } else if keys.is_some() {
            Fill::Outline
        } else {
            Fill::Plain
        };
        let width = v.text(ui, label, Text::SmallBold).size.x + if fill == Fill::Plain { 0. } else { 32. };
        let at = vec2(row.max.x - width, row.center().y - Size::Small.height() * 0.5);
        let r = widgets::button(ui, v, ("own-key", order), at, label, fill, Size::Small);
        ui.ctx.access_label(r.id, t(order.name()));
        line(
            ui,
            v,
            rect(row.min.x, row.min.y, wide - width - 8., row.height()),
            t(order.name()),
            Text::Small,
            DARK.text,
        );
        v.mark(ui, format!("own-key:{order:?}"), r.rect);
        if r.clicked {
            let local = &mut v.local.extensions.keys;
            (local.waits, local.taken) = ((!waits).then_some(order), None);
        }
    }
}
