//! The Watch row and its viewer, which plays the clips without sound. See docs/spec/watch-feed.md.
use super::*;
use crate::motion::WATCH_SLIDE;
use crate::panel::VideoSource;
use crate::theme::{enter, Region};
use crate::viewer::{self, Viewer};
use rust_glass::input::Key;

pub(super) struct Open {
    uri: gravify_model::Uri,
    down: bool,
}

fn portrait(ui: &mut Ui, v: &mut View, art: Rect, card: &EntityCard, active: bool) {
    let mut images = &card.images;
    let mut clip = None;
    if active && v.app.plays_clips() && v.app.online && !ui.ctx.theme.reduce_motion && ui.ctx.input.focused {
        v.act(Action::Want(Query::Canvas(card.uri.clone())));
        if let Some(Some(canvas)) = v.app.store.canvases.view(&card.uri).ready() {
            if !canvas.poster.sources.is_empty() {
                images = &canvas.poster;
            }
            if !canvas.url.is_empty() {
                let source = VideoSource::Canvas(canvas.url.clone());
                v.local.video.animate_while_paused = true;
                if v.local.video.covers(ui.ctx, &source) {
                    v.local.video.draw_portrait(ui, art, source);
                    v.mark(ui, "watch-canvas", art);
                    return;
                }
                clip = Some(source);
            }
        }
    }
    widgets::picture(ui, v, art, images, card.kind, Shape::Square(*radius::PANEL));
    if let Some(source) = clip {
        v.local.video.draw_portrait(ui, art, source);
    }
    v.mark(ui, "watch-poster", art);
}

pub(super) fn card(ui: &mut Ui, v: &mut View, place: Rect, item: &EntityCard) {
    let id = ui.make_id(("watch", &item.uri));
    ui.focusable(id);
    let r = ui.interact(id, place, Sense::Click);
    if let Some(node) = ui.access(id, rust_glass::accessibility::Role::Button, place) {
        node.label(&*item.title);
    }
    if r.hovered {
        ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
    }
    let art = rect(place.min.x, place.min.y, place.width(), place.height() - 56.);
    let give = crate::touch::give(ui.ctx, id, if r.held { theme::PRESS_COVER } else { 1. });
    portrait(ui, v, art.scale_from_center(give, give), item, r.hovered || ui.ctx.shows_focus(id));
    let title = v.pretty(ui, &item.title, Text::Body, place.width(), 2);
    ui.painter().text(vec2(place.min.x, art.max.y + 8.), &title, DARK.text);
    ui.focus_ring(id, place, *radius::PANEL);
    v.mark(ui, "watch-card", place);
    if r.clicked {
        v.local.home.watch = Some((Viewer::new(ui, v, art), Open { uri: item.uri.clone(), down: true }));
    }
}

/// Draws `page`, and over it the clip that is open.
pub(super) fn over(ui: &mut Ui, v: &mut View, home: &HomePage, page: impl FnOnce(&mut Ui, &mut View)) {
    let Some((viewer, mut open)) = v.local.home.watch.take() else { return page(ui, v) };
    let clips = home.sections.iter().filter(|s| &*s.section_type == "HomeWatchFeedSectionData");
    let found = clips.map(|s| &s.items[..]).find_map(|all| Some((all, all.iter().position(|c| c.uri == open.uri)?)));
    let Some((items, i)) = found else { return page(ui, v) };
    let viewer = viewer::over(ui, v, viewer, page, |ui, v, viewer| open.draw(ui, v, viewer, items, i));
    if let Some(viewer) = viewer {
        v.local.home.watch.get_or_insert((viewer, open));
    }
}

impl Open {
    fn draw(&mut self, ui: &mut Ui, v: &mut View, viewer: &mut Viewer, items: &[EntityCard], i: usize) {
        let area = ui.available();
        let _dark = enter(Region::Media);
        let h = (area.height() - 48.).min((area.width() - 104.) * 533. / 300.);
        let art = Rect::from_center_size(area.center(), vec2(h * 300. / 533., h));
        let item = &items[i];
        viewer.ground(ui, area, item.color);
        let by = vec2(0., if self.down { WATCH_SLIDE } else { -WATCH_SLIDE });
        crate::touch::swap(ui, Id::new("home clip"), Id::new(("clip", i)), by, |ui| {
            portrait(ui, v, viewer.at(art), item, true);
        });
        let old = ui.opacity;
        ui.opacity *= viewer.beside();
        Viewer::shade(ui, art, 220.);
        let title = v.wrapped(ui, &item.title, Text::TitleSmall, art.width() - 32., 2);
        ui.painter().text(vec2(art.min.x + 16., art.max.y - title.size.y - 76.), &title, DARK.text);
        discover::actions(ui, v, Id::new("home-watch"), item, art.max - vec2(76., 40.));
        if discover::playable(item) {
            let playing = discover::current(v, item) && v.app.player.is_playing.get();
            if widgets::play_button(ui, v, "watch-play", art.max - Vec2::splat(40.), 48., playing).clicked {
                discover::play(v, item);
            }
        }
        let at = vec2(area.max.x - 28., area.min.y + 28.);
        let r = widgets::icon_button(ui, v, "watch-close", at, Icon::Close, 20., false, true, t("Close"));
        v.mark(ui, "watch-close", r.rect);
        if r.clicked || viewer::key(ui, v, area, Key::Escape, false) {
            viewer.close(ui.ctx);
        }
        let uris: Arc<[gravify_model::Uri]> = [item.uri.clone()].into();
        // The row with the buttons asks whether it is saved. Before the answer is there a press means nothing.
        if viewer::key(ui, v, area, Key::Left, false) {
            if let Some(on) = v.app.store.saved.get(&item.uri) {
                v.act(Action::Do(gravify_state::Change::Save { uris: uris.clone(), to: !on }));
            }
        }
        if viewer::key(ui, v, area, Key::Right, false) {
            v.act(Action::Player(gravify_state::Command::AddToQueue(uris)));
        }
        let turned = viewer.wheel(ui, area, items.len() > 1);
        for (mark, icon, y, by, key, tip) in [
            ("watch-previous", Icon::ChevronUp, -24., -1, Key::Up, t("Previous")),
            ("watch-next", Icon::ChevronDown, 24., 1, Key::Down, t("Next")),
        ] {
            let next = i.checked_add_signed(by).filter(|n| *n < items.len());
            let at = vec2(art.max.x + 26., art.center().y + y);
            let r = widgets::icon_button(ui, v, mark, at, icon, 20., false, next.is_some(), tip);
            v.mark(ui, mark, r.rect);
            let step = r.clicked || viewer::key(ui, v, area, key, true) || turned as isize == by;
            if let Some(n) = next.filter(|_| step) {
                self.uri = items[n].uri.clone();
                self.down = by > 0;
                ui.ctx.request_repaint();
            }
        }
        ui.opacity = old;
        v.mark(ui, "watch-overlay", area);
    }
}
