//! Listening history with date groups and a virtualized list. See docs/spec/recents.md.
use super::{music, whats_new};
use crate::{
    menus::{drag, Subject},
    motion::{fade, Curve},
    theme::{radius, Text, DARK, GREEN, OVER_MEDIA, STACK_SHADOW, TINTED},
    widgets::{self, Shape, TopBar},
    words::{put, t, told},
    Icon, View,
};
use gravify_model::{Uri, UriKind};
use gravify_state::{
    feeds::{Entry, History, Recent},
    Action, Query,
};
use rust_glass::prelude::*;

const OPEN_MS: f32 = 400.;

pub fn draw(ui: &mut Ui, v: &mut View) {
    let filter = v.local.feed_filter;
    let data = v.app.store.recents.view(&filter);
    let failed = matches!(data, gravify_state::View::Failed(_));
    let known = failed.then(|| super::home::recents(v)).flatten();
    if failed && known.is_none() {
        return widgets::loading(ui, v);
    }
    widgets::scroll_page(ui, v, TopBar::default(), |ui, v| {
        let col = whats_new::column(ui);
        let title = col.min + vec2(0., 48.);
        v.write(ui, title, t("Recents"), Text::TitleMedium, DARK.text);
        v.mark(ui, "recents-title", Rect::from_min_size(title, vec2(col.width(), 43.)));
        ui.space(99.);
        if let Some(known) = &known {
            return rows(ui, v, col, known);
        }
        if matches!(data, gravify_state::View::Ready(_)) {
            whats_new::chips(ui, v, col, true);
        }
        widgets::view(ui, v, Query::Recents(filter), data, |ui, v, list| rows(ui, v, col, list));
    });
}

fn rows(ui: &mut Ui, v: &mut View, col: Rect, list: &History) {
    let start = ui.next_pos().y;
    if list.entries.is_empty() {
        let area = rect(col.min.x, start, col.width(), 260.);
        widgets::empty(ui, v, area, widgets::Mood::Asleep, t("No recent activity."), "", None);
        ui.space(area.height());
        return;
    }
    let open = open(ui, v, list);
    let total = list.top(list.entries.len(), &open);
    v.mark(ui, "infinite-scroll-list", rect(col.min.x, start, col.width(), total));
    let first = list.first(ui.clip.min.y - start, &open);
    let end = (list.first(ui.clip.max.y - start, &open) + 1).min(list.entries.len());
    for i in first..end {
        let at = vec2(col.min.x, start + list.top(i, &open));
        match &list.entries[i] {
            Recent::Date(text) => {
                v.write(ui, at, &told(text), Text::TitleSmall, DARK.text);
                v.mark(ui, "recents-day", rect(at.x, at.y, col.width(), 29.));
            }
            Recent::Item(item) => {
                let r = rect(at.x - 8., at.y, col.width() + 8., ROW);
                let on = v.local.recents_open.iter().any(|(at, _, on)| *at == i && *on);
                if ui.in_rect(i, r, |ui| entry(ui, v, item, r, true, on)) {
                    toggle(v, i, &item.item.uri);
                    ui.ctx.request_repaint();
                }
                v.mark(ui, "recent-row", r);
                if let Some((_, height)) = open.iter().find(|(at, _)| *at == i) {
                    let below = rect(r.min.x + 8., r.max.y, r.width() - 8., *height);
                    children(ui, v, i, item, below);
                }
            }
        }
    }
    ui.space(total);
}

/// Height of a row, of the entries and of what is below them.
const ROW: f32 = 72.;

fn toggle(v: &mut View, i: usize, uri: &Uri) {
    match v.local.recents_open.iter_mut().find(|(at, _, _)| *at == i) {
        Some((_, _, on)) => *on = !*on,
        None => v.local.recents_open.push((i, uri.clone(), true)),
    }
}

/// How far the opened entries are open, in pixels.
fn open(ui: &mut Ui, v: &mut View, list: &History) -> Vec<(usize, f32)> {
    let mut heights = Vec::new();
    v.local.recents_open.retain(|(i, uri, on)| {
        let Some(Recent::Item(item)) = list.entries.get(*i) else { return false };
        if item.item.uri != *uri {
            return false;
        }
        let id = ui.make_id(("recent-open", *i));
        // The first frame with an opened entry begins closed.
        if ui.ctx.try_get::<bool>(id).is_none() {
            ui.ctx.set(id, true);
            fade(ui.ctx, id, false, OPEN_MS, Curve::EASE);
        }
        let part = fade(ui.ctx, id, *on, OPEN_MS, Curve::EASE);
        heights.push((*i, part * ROW * item.children.len() as f32));
        *on || part > 0.
    });
    heights
}

/// What was played of an entry, cut off while it opens and closes.
fn children(ui: &mut Ui, v: &mut View, i: usize, item: &Entry, area: Rect) {
    let clip = ui.clip;
    ui.clip = clip.intersect(area);
    let opacity = ui.opacity;
    ui.opacity *= area.height() / (ROW * item.children.len() as f32);
    for (n, child) in item.children.iter().enumerate() {
        let r = rect(area.min.x, area.min.y + n as f32 * ROW, area.width(), ROW);
        if r.intersects(&ui.clip) {
            ui.in_rect(("child", i, n), r, |ui| entry(ui, v, child, r, false, false));
            v.mark(ui, "recent-child", r);
        }
    }
    ui.opacity = opacity;
    ui.clip = clip;
}

/// Up to three covers of what is below an entry, one behind the other. What was not played has its own one in front.
fn stack(ui: &mut Ui, v: &mut View, entry: &Entry, area: Rect) {
    let count = if entry.stacked { 3 } else { entry.children.len().min(3) };
    let part = match (entry.stacked, count) {
        (false, 3..) => 0.85,
        (false, _) => 0.9,
        (true, _) => 0.77,
    };
    let own = if entry.stacked { vec2(part * 0.1, 0.) } else { vec2(0., (1. - part) / 2.) };
    let none = Default::default();
    let front = Rect::from_min_size(area.min + own * area.width(), Vec2::splat(area.width() * part));
    // They are seen from this point, 400 px away.
    let eye = vec2(area.min.x + 1.5 * area.width(), area.center().y);
    for n in (0..count).rev() {
        let away = 400. / (400. + [0., 55., 120.][n]);
        let cover = Rect::from_min_size(eye + (front.min - eye) * away, front.size() * away);
        let radius = *radius::BASE * away;
        ui.painter().shadow(cover, crate::theme::cover_radius(radius, cover), 6., *STACK_SHADOW);
        let child = entry.children.get(n).map(|c| &c.item);
        let (images, kind) = child.map_or((&none, UriKind::Playlist), |c| (&c.images, c.kind));
        ui.in_rect(("stack", n), cover, |ui| {
            widgets::picture(ui, v, cover, images, kind, Shape::Square(radius));
            v.mark(ui, "recent-stack", cover);
        });
    }
    if entry.stacked {
        let side = area.width() * 0.4;
        let own = rect(area.min.x, area.max.y - side, side, side);
        widgets::picture(ui, v, own, &entry.item.images, entry.item.kind, Shape::Square(*radius::BASE));
        v.mark(ui, "recent-stack-parent", own);
    }
}

/// One row. Entries with something below them have a large cover and an arrow. Returns whether that was pressed.
fn entry(ui: &mut Ui, v: &mut View, entry: &Entry, area: Rect, top: bool, on: bool) -> bool {
    let item = &entry.item;
    let group = top && !entry.children.is_empty();
    let id = ui.make_id("recent");
    ui.focusable(id);
    let r = ui.interact(id, area, Sense::Drag);
    ui.hand(&r);
    drag(ui, &r, || Subject::one(&item.uri, &item.title, None));
    ui.focus_ring(id, area, *radius::BASE);
    let area = if group { area } else { Rect { min: area.min + vec2(4., 0.), max: area.max } };
    let over = ui.pointer_in(area);
    if over {
        ui.painter().fill(area, *radius::BASE, TINTED.base);
    }
    let (side, left) = if group { (64., 8.) } else { (48., 12.) };
    let art = rect(area.min.x + left, area.min.y + (ROW - side) / 2., side, side);
    let round = matches!(item.kind, UriKind::Artist | UriKind::User);
    let shape = if round { Shape::Round } else { Shape::Square(*radius::BASE) };
    let stacked = group && (entry.stacked || entry.unnamed && entry.children.len() > 1);
    if stacked {
        stack(ui, v, entry, art);
    } else {
        let images = entry.children.first().filter(|_| item.images.is_empty()).map_or(&item.images, |c| &c.item.images);
        widgets::picture(ui, v, art, images, widgets::Blank::of(&item.uri, item.kind), shape);
    }
    v.mark(ui, "entity-image", art);
    if over && !entry.unnamed && !stacked {
        let (playing, action) = music::play(v, &item.uri);
        ui.painter().fill(
            art,
            if round { side / 2. } else { crate::theme::cover_radius(*radius::BASE, art) },
            OVER_MEDIA.base,
        );
        let (icon, tip) = if playing { (Icon::Pause, t("Pause")) } else { (Icon::Play, t("Play")) };
        let play = widgets::art_play(ui, v, "play", art.center(), icon, 16., true, tip);
        v.mark(ui, "play-button", play.rect);
        if play.clicked {
            v.act(action);
        }
    }

    let end = area.max.x - if group { 48. } else { 44. };
    let room = (end - art.max.x - 12.).max(1.);
    let single = entry.line.iter().all(|(text, _)| text.is_empty());
    let at = vec2(art.max.x + 12., area.min.y + if single { 25. } else { 14. });
    // One without a name says how much was played.
    let title = if entry.unnamed { told(&item.title) } else { (&*item.title).into() };
    let title = v.fit(ui, &title, Text::Body, room);
    ui.painter().text(at, &title, DARK.text);
    let mut at = at + vec2(0., 24.);
    if entry.saved {
        ui.painter().icon(at + Vec2::splat(8.) + vec2(0., 2.), 16., Icon::CheckCircle, *GREEN);
        at.x += 20.;
    }
    for (n, (text, to)) in entry.line.iter().filter(|(text, _)| !text.is_empty()).enumerate() {
        if n > 0 {
            at.x += v.write(ui, at, " • ", Text::Small, DARK.subdued).x;
        }
        let room = (end - at.x).max(0.);
        at.x += match to {
            Some(to) => widgets::link(ui, v, ("part", n), at, text, Text::Small, DARK.subdued, room, to).x,
            None => {
                let text = v.fit(ui, &told(text), Text::Small, room.max(1.));
                ui.painter().text(at, &text, DARK.subdued);
                text.size.x
            }
        };
    }

    let mut pressed = false;
    let center = vec2(area.max.x - if group { 24. } else { 20. }, area.center().y);
    if group {
        let (icon, label) = if on { (Icon::ChevronUp, "Collapse {0}") } else { (Icon::ChevronDown, "Expand {0}") };
        let arrow = widgets::icon_button(ui, v, "expand", center, icon, 16., false, true, &put(label, &item.title));
        v.mark(ui, "recent-expand", arrow.rect);
        pressed = arrow.clicked;
    } else if item.kind != UriKind::Episode {
        let label = put("More options for {0}", &item.title);
        let more = widgets::icon_button(ui, v, "more", center, Icon::More, 16., false, true, &label);
        v.mark(ui, "more-button", more.rect);
        if more.clicked {
            v.open_menu(ui, Subject::one(&item.uri, &item.title, None));
        }
    }
    if r.secondary_clicked && !entry.unnamed {
        v.open_menu(ui, Subject::one(&item.uri, &item.title, None));
    }
    if (r.clicked || r.middle_clicked) && !pressed && ui.ctx.dragged_id() != Some(id) {
        if entry.unnamed {
            pressed = true;
        } else {
            v.act(Action::Open(item.uri.clone()));
        }
    }
    pressed
}
