//! Cursor-backed Your Updates inside the account menu.
use crate::{
    theme::{self, radius, Text, DARK, TINTED},
    widgets::{self, Shape},
    words::{put, t, told},
    View,
};
use gravify_model::UriKind;
use gravify_state::Action;
use rust_glass::prelude::*;

/// "Your Updates" stands on this height above the first row and scrolls with the rows.
pub(crate) const HEAD: f32 = 46.;
/// The columns of a row, their gaps, and the scroll bar.
const AROUND_TEXT: f32 = 24. + 48. + 2. * 12. + 15.;

pub(crate) fn head(ui: &mut Ui, v: &mut View, at: Vec2) {
    v.write(ui, at + vec2(12., 16.), t("Your Updates"), Text::BodyBold, DARK.text);
}

/// `area` begins below the heading, which is drawn here only for a list.
pub(crate) fn draw(ui: &mut Ui, v: &mut View, area: Rect) -> Option<bool> {
    let inbox = &v.app.updates;
    if inbox.items.is_empty() {
        if !inbox.loading {
            return None;
        }
        head(ui, v, area.min - vec2(0., HEAD));
        v.write(ui, area.min + Vec2::splat(12.), t("Loading"), Text::Small, DARK.subdued);
        v.mark(ui, "updates-loading", area);
        return Some(false);
    }
    let mut opened = false;
    let area = rect(area.min.x, area.min.y - HEAD, area.width(), area.height() + HEAD);
    ui.in_rect("updates", area, |ui| {
        ui.spacing = 0.;
        ScrollArea::new().id("feed").show(ui, |ui| {
            let top = ui.allocate(vec2(area.width(), HEAD));
            head(ui, v, top.min);
            for (i, entry) in inbox.items.iter().enumerate() {
                let item = &entry.item;
                let row = ui.allocate(vec2(area.width(), 64.));
                if !row.intersects(&ui.clip) {
                    continue;
                }
                if i + 1 == inbox.items.len() && inbox.has_more() {
                    v.act(Action::MoreUpdates);
                }
                let id = ui.make_id(i);
                ui.focusable(id);
                let r = ui.interact(id, row, Sense::Click);
                ui.focus_ring(id, row, *radius::BASE);
                v.mark(ui, "user-update", row);
                if r.hovered {
                    ui.painter().fill(row, *radius::BASE, TINTED.base);
                }
                let art = rect(row.min.x + 12., row.min.y + 8., 48., 48.);
                let ring = if r.hovered { *theme::AVATAR_RING_HOVER } else { *theme::AVATAR_RING };
                let person = |ui: &mut Ui, v: &mut View, face: Rect, image| {
                    ui.painter().fill(face.expand(2.), face.width() / 2. + 2., ring);
                    widgets::picture(ui, v, face, image, UriKind::User, Shape::Round);
                };
                if entry.avatars.len() >= 2 {
                    // The first lies on top.
                    for (n, image) in entry.avatars.iter().take(3).enumerate().rev() {
                        let at = art.min + vec2(n as f32 * 8., 8.);
                        person(ui, v, Rect::from_min_size(at, Vec2::splat(32.)), image);
                    }
                } else {
                    let cover =
                        if entry.avatars.is_empty() { art } else { Rect::from_min_size(art.min, Vec2::splat(40.)) };
                    let round = matches!(item.kind, UriKind::User | UriKind::Artist | UriKind::Author);
                    widgets::picture(
                        ui,
                        v,
                        cover,
                        &item.images,
                        item.kind,
                        if round { Shape::Round } else { Shape::Square(*radius::BASE) },
                    );
                    if let Some(avatar) = entry.avatars.first() {
                        person(ui, v, Rect::from_min_size(art.max - Vec2::splat(24.), Vec2::splat(24.)), avatar);
                    }
                }
                v.mark(ui, "user-update-picture", art);
                let mut room = row.width() - AROUND_TEXT;
                if entry.unread {
                    let dot = rect(row.max.x - 20., row.center().y - 4., 8., 8.);
                    ui.painter().fill(dot, 4., theme::UPDATE_DOT);
                    v.mark(ui, "user-update-unread", dot);
                    room -= 8.;
                }
                let since = told(&entry.age).replace(char::is_whitespace, "");
                let age = if since.is_empty() { String::new() } else { put(" • {0}", &since) };
                let words = item.title.trim();
                let title = v.wrapped(ui, words, Text::Marginal, room, 3);
                let mut size = title.size;
                // The age follows the last word and never breaks.
                let mut age = v.text(ui, &age, Text::Marginal);
                let (mut x, mut y, line) = title.caret(words.len());
                if age.size.x > 0. && x + age.size.x > room {
                    age = v.text(ui, &format!("• {since}"), Text::Marginal);
                    (x, y) = (0., y + line);
                    size.y += line;
                }
                let pos = row.min + vec2(72., (row.height() - size.y) / 2.);
                ui.painter().text(pos, &title, DARK.text);
                v.mark(ui, "user-update-text", Rect::from_min_size(pos, size));
                if !entry.age.is_empty() {
                    let at = pos + vec2(x, y);
                    ui.painter().text(at, &age, DARK.subdued);
                    v.mark(ui, "user-update-time", Rect::from_min_size(at, age.size));
                }
                if r.clicked {
                    v.act(Action::ReadUpdate(i));
                    ui.ctx.set_focus(Some(Id::new("main")));
                    opened = true;
                }
            }
        });
    });
    Some(opened)
}
