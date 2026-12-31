//! The short clips of an album, an artist or a playlist, one at a time (`watchFeedEntity`, module `80752`). They have no
//! sound here. See docs/spec/watch-feed.md.

use crate::menus::Subject;
use crate::motion::WATCH_SLIDE;
use crate::panel::VideoSource;
use crate::theme::{cover_radius, enter, radius, Region, Text, DARK, ELEVATED, OVER_MEDIA, TINTED};
use crate::view::View;
use crate::viewer::{self, Viewer};
use crate::widgets::{self, Shape};
use crate::words::t;
use crate::Icon;
use gravify_model::{ArtistRef, ImageSet, Uri, UriKind, WatchFeedItem};
use gravify_state::{Action, Change, Command, Query};
use rust_glass::input::Key;
use rust_glass::prelude::*;
use std::sync::Arc;

/// How far ahead the list is read.
const AHEAD: usize = 5;
/// The words beside the clip, and the least room they need.
const BESIDE: f32 = 296.;
const BESIDE_LEAST: f32 = 220.;

pub(crate) struct Feed {
    uri: Uri,
    title: Arc<str>,
    /// The picture that was clicked. It stands there until the first clip is known.
    known: ImageSet,
    index: usize,
    /// Whether the last step went down.
    down: bool,
    help: bool,
}

/// Opens the clips of `uri` out of the picture `known` at `from`.
pub(crate) fn open(ui: &mut Ui, v: &mut View, uri: &Uri, title: &str, known: &ImageSet, from: Rect) {
    let feed = Feed { uri: uri.clone(), title: title.into(), known: known.clone(), index: 0, down: true, help: false };
    v.local.watch_feed = Some((Viewer::new(ui, v, from), feed));
}

/// Draws `page`, and over it the clips when they are open.
pub(crate) fn over(ui: &mut Ui, v: &mut View, page: impl FnOnce(&mut Ui, &mut View)) {
    let Some((viewer, mut feed)) = v.local.watch_feed.take() else { return page(ui, v) };
    let viewer = viewer::over(ui, v, viewer, page, |ui, v, viewer| feed.draw(ui, v, viewer));
    if let Some(viewer) = viewer {
        // The page may have opened another one meanwhile.
        v.local.watch_feed.get_or_insert((viewer, feed));
    }
}

/// Where the clip stands: as high as there is room, and narrow enough for the buttons beside it.
fn place(area: Rect) -> Rect {
    let h = (area.height() - 64.).clamp(240., 680.);
    let w = (h * 9. / 16.).min((area.width() - 160.).max(180.));
    Rect::from_center_size(area.center(), vec2(w, h.min(w * 16. / 9.)))
}

impl Feed {
    fn draw(&mut self, ui: &mut Ui, v: &mut View, viewer: &mut Viewer) {
        let area = ui.available();
        let app = v.app;
        v.act(Action::WantRows(Query::WatchFeed(self.uri.clone(), 0), self.index..self.index + AHEAD));
        let rows = match app.store.watch_feeds.view(&self.uri) {
            gravify_state::View::Ready(list) => Some(&list.rows),
            gravify_state::View::Waiting => None,
            gravify_state::View::Failed(_) => {
                viewer.ground(ui, area, None);
                self.failed(ui, v, area);
                return self.top(ui, v, area, viewer);
            }
        };
        let total = rows.map_or(0, |rows| rows.len());
        self.index = self.index.min(total.saturating_sub(1));
        let item = rows.and_then(|rows| rows.get(self.index));
        viewer.ground(ui, area, item.and_then(|it| it.color));
        // It is dark in every theme, like a picture.
        let _dark = enter(Region::Media);
        if rows.is_some_and(|rows| rows.has_failed(self.index)) {
            self.failed(ui, v, area);
        } else if rows.is_some() && total == 0 {
            let words = v.text(ui, t("Nothing to show here yet"), Text::Body);
            ui.painter().text(area.center() - words.size / 2., &words, DARK.subdued);
        } else {
            let card = place(area);
            self.clip(ui, v, viewer.at(card), item);
            v.mark(ui, "watch-feed-card", card);
            let before = v.actions.len();
            let old = ui.opacity;
            ui.opacity *= viewer.beside();
            let wide = card.min.x - area.min.x >= BESIDE_LEAST;
            if wide {
                self.words(ui, v, area, card, item);
            }
            if let Some(item) = item {
                if !wide {
                    self.caption(ui, v, card, item);
                }
                self.buttons(ui, v, area, card, item);
            }
            self.steps(ui, v, viewer, area, card, total);
            ui.opacity = old;
            // Where the page of a link is the one below, nothing else would close it.
            if v.actions[before..].iter().any(|a| matches!(a, Action::Open(_))) {
                viewer.close(ui.ctx);
            }
        }
        self.top(ui, v, area, viewer);
    }

    fn failed(&self, ui: &mut Ui, v: &mut View, area: Rect) {
        let _dark = enter(Region::Media);
        let words = v.text(ui, t("Something went wrong"), Text::TitleSmall);
        ui.painter().text(area.center() - vec2(words.size.x / 2., 36.), &words, DARK.text);
        let label = t("Try again");
        let width = v.text(ui, label, Text::SmallBold).size.x + 32.;
        let at = area.center() - vec2(width / 2., 0.);
        let (fill, size) = (widgets::Fill::White, widgets::Size::Small);
        if widgets::button(ui, v, "watch-feed-retry", at, label, fill, size).clicked {
            v.act(Action::TryAgain);
        }
    }

    /// The moving picture, or the still one until it is there.
    fn clip(&self, ui: &mut Ui, v: &mut View, area: Rect, item: Option<&WatchFeedItem>) {
        let by = vec2(0., if self.down { WATCH_SLIDE } else { -WATCH_SLIDE });
        let key = Id::new(("clip", self.index));
        let corner = cover_radius(*radius::PANEL, area);
        crate::touch::swap(ui, Id::new("watch feed clip"), key, by, |ui| {
            if self.index == 0 {
                widgets::picture(ui, v, area, &self.known, UriKind::Track, Shape::Square(*radius::PANEL));
            } else {
                ui.painter().fill(area, corner, ELEVATED.base);
            }
            let Some(item) = item else { return };
            let still = if item.canvas_thumbnail.is_empty() { &item.album_cover } else { &item.canvas_thumbnail };
            widgets::picture_plain(ui, v, area, still, corner);
            v.mark(ui, "watch-feed-poster", area);
            let moves = v.app.plays_clips() && v.app.online && !ui.ctx.theme.reduce_motion && ui.ctx.input.focused;
            if let Some(url) = item.canvas_url.as_ref().filter(|url| moves && !url.is_empty()) {
                v.local.video.animate_while_paused = true;
                v.local.video.draw_portrait(ui, area, VideoSource::Canvas(url.clone()));
                v.mark(ui, "watch-feed-canvas", area);
            }
        });
    }

    /// What the clip belongs to, and the song in it.
    fn words(&self, ui: &mut Ui, v: &mut View, area: Rect, card: Rect, item: Option<&WatchFeedItem>) {
        let x = (card.min.x - 24. - BESIDE).max(area.min.x + 28.);
        let room = card.min.x - x - 24.;
        let mut y = card.min.y + 8.;
        let heading = v.fit(ui, &self.title, Text::SmallBold, room);
        ui.painter().text(vec2(x, y), &heading, DARK.subdued);
        v.mark(ui, "watch-feed-title", Rect::from_min_size(vec2(x, y), heading.size));
        y += heading.size.y + 20.;
        let Some(item) = item else { return };

        let to = item.album_uri.as_ref().unwrap_or(&item.uri);
        let cover = rect(x, y, 64., 64.);
        let name = if item.album_name.is_empty() { &item.name } else { &item.album_name };
        let r = crate::pages::music::entity(ui, v, cover, "watch-feed-cover", to, name, true);
        widgets::picture(ui, v, cover, &item.album_cover, UriKind::Album, Shape::Square(*radius::BASE));
        if r.hovered {
            ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
        }
        if r.clicked {
            v.act(Action::Open(to.clone()));
        }
        y += 76.;

        y += self.song(ui, v, vec2(x, y), room, Text::TitleSmall, item) + 8.;
        if !item.album_name.is_empty() {
            let album = v.fit(ui, &item.album_name, Text::Small, room);
            ui.painter().text(vec2(x, y), &album, DARK.subdued);
            y += album.size.y + 12.;
        }
        let mut at = x;
        for tag in item.hashtags.iter().take(4) {
            let label = v.fit(ui, &tag.title, Text::Tiny, room - 16.);
            let width = label.size.x + 16.;
            if at + width > x + room && at > x {
                (at, y) = (x, y + 28.);
            }
            let pill = rect(at, y, width, 22.);
            ui.painter().fill(pill, 11., TINTED.base);
            ui.painter().text_centered(pill, &label, DARK.text, 1.);
            at += width + 6.;
        }
    }

    /// The name of the song over its artists. Returns how high they are.
    fn song(&self, ui: &mut Ui, v: &mut View, at: Vec2, room: f32, style: Text, item: &WatchFeedItem) -> f32 {
        let to = item.album_uri.as_ref().unwrap_or(&item.uri);
        let title = v.wrapped(ui, &item.name, style, room, 2);
        let id = ("watch feed song", &item.uri);
        let size = widgets::linked_text(ui, v, id, at, &item.name, style, DARK.text, &title, to);
        v.mark(ui, "watch-feed-track-link", Rect::from_min_size(at, size));
        let mut line = at + vec2(0., size.y + 8.);
        if item.explicit {
            widgets::explicit_badge(ui, v, line + vec2(0., 2.));
            line.x += 20.;
        }
        let artists: Vec<_> =
            item.artists.iter().map(|a| ArtistRef { uri: a.uri.clone(), name: a.name.clone() }).collect();
        let mut byline = widgets::Byline::new(line, (at.x + room - line.x).max(1.), Text::Small, DARK.subdued);
        byline.links(ui, v, &artists, |i| ("watch feed artist", i), Some("watch-feed-artist-link"));
        let high = if artists.is_empty() && !item.explicit { 0. } else { Text::Small.size(v.narrow) * 1.5 };
        size.y + 8. + high
    }

    /// The same on the clip, where there is no room beside it.
    fn caption(&self, ui: &mut Ui, v: &mut View, card: Rect, item: &WatchFeedItem) {
        Viewer::shade(ui, card, 120.);
        let room = card.width() - 32.;
        let title = v.wrapped(ui, &item.name, Text::BodyBold, room, 2);
        self.song(ui, v, vec2(card.min.x + 16., card.max.y - title.size.y - 44.), room, Text::BodyBold, item);
    }

    fn buttons(&mut self, ui: &mut Ui, v: &mut View, area: Rect, card: Rect, item: &WatchFeedItem) {
        let x = beside(area, card);
        let middle = card.center().y;
        let uris: Arc<[Uri]> = [item.uri.clone()].into();
        let known = v.app.store.saved.get(&item.uri);
        if known.is_none() {
            v.act(Action::Want(Query::Saved(uris.clone())));
        }
        let saved = known == Some(true);
        let icon = if saved { Icon::CheckCircle } else { Icon::PlusCircle };
        let tip = if saved { t("Remove from Your Library") } else { t("Save to Your Library") };
        let r = widgets::icon_button(ui, v, "watch-feed-save", vec2(x, middle - 96.), icon, 20., saved, true, tip);
        v.mark(ui, "watch-feed-save-button", r.rect);
        // Before the answer is there nobody knows what a press means.
        if (r.clicked || viewer::key(ui, v, area, Key::Left, false)) && known.is_some() {
            v.act(Action::Do(Change::Save { uris: uris.clone(), to: !saved }));
        }
        let button = |ui: &mut Ui, v: &mut View, mark: &str, y: f32, icon, tip| {
            let r = widgets::icon_button(ui, v, mark, vec2(x, middle + y), icon, 20., false, true, tip);
            v.mark(ui, mark, r.rect);
            r.clicked
        };
        let queue = button(ui, v, "watch-feed-queue-button", -48., Icon::AddToQueue, t("Add to queue"));
        if queue || viewer::key(ui, v, area, Key::Right, false) {
            v.act(Action::Player(Command::AddToQueue(uris)));
        }
        if button(ui, v, "watch-feed-copy-button", 0., Icon::Link, t("Copy Song Link")) {
            let text = match &item.share_url {
                Some(url) => url.to_string(),
                None => format!("https://open.spotify.com/track/{}", item.uri.id()),
            };
            v.act(Action::Copy { text, is_link: true });
        }
        if button(ui, v, "watch-feed-more-button", 48., Icon::More, t("More options")) {
            let mut about = Subject::one(&item.uri, &item.name, None);
            about.artists =
                item.artists.iter().map(|a| ArtistRef { uri: a.uri.clone(), name: a.name.clone() }).collect();
            about.album = item.album_uri.clone();
            v.open_menu(ui, about);
        }
    }

    /// The way to the clip before and to the next one.
    fn steps(&mut self, ui: &mut Ui, v: &mut View, viewer: &mut Viewer, area: Rect, card: Rect, total: usize) {
        let turned = viewer.wheel(ui, area, total > 1);
        let mut to = None;
        for (mark, icon, y, by, key, tip) in [
            ("watch-feed-previous-button", Icon::ChevronUp, 68., -1, Key::Up, t("Previous")),
            ("watch-feed-next-button", Icon::ChevronDown, 24., 1, Key::Down, t("Next")),
        ] {
            let next = self.index.checked_add_signed(by).filter(|i| *i < total);
            let at = vec2(beside(area, card), card.max.y - y);
            let r = widgets::icon_button(ui, v, mark, at, icon, 20., false, next.is_some(), tip);
            v.mark(ui, mark, r.rect);
            if r.clicked || viewer::key(ui, v, area, key, true) || turned as isize == by {
                to = next.or(to);
            }
        }
        if let Some(to) = to {
            self.go(ui.ctx, to);
        }
        if total > 0 {
            let text = v.text(ui, &format!("{} / {total}", self.index + 1), Text::Tiny);
            let pill = rect(card.min.x + 12., card.min.y + 12., text.size.x + 16., 22.);
            ui.painter().fill(pill, 11., OVER_MEDIA.base);
            ui.painter().text_centered(pill, &text, DARK.text, 1.);
        }
    }

    fn go(&mut self, ctx: &mut Context, to: usize) {
        self.down = to > self.index;
        self.index = to;
        ctx.request_repaint();
    }

    /// Close and the list of keys, in the corner.
    fn top(&mut self, ui: &mut Ui, v: &mut View, area: Rect, viewer: &mut Viewer) {
        let _dark = enter(Region::Media);
        let old = ui.opacity;
        ui.opacity *= viewer.beside();
        let corner = vec2(area.max.x - 28., area.min.y + 28.);
        let r = widgets::icon_button(ui, v, "watch-feed-close", corner, Icon::Close, 20., false, true, t("Close"));
        v.mark(ui, "watch-feed-close-button", r.rect);
        if r.clicked || viewer::key(ui, v, area, Key::Escape, false) {
            viewer.close(ui.ctx);
        }
        let (at, tip) = (corner - vec2(44., 0.), t("Using your keyboard"));
        let r = widgets::icon_button(ui, v, "watch-feed-shortcuts", at, Icon::Help, 18., self.help, true, tip);
        v.mark(ui, "watch-feed-shortcuts-button", r.rect);
        if r.clicked || viewer::key(ui, v, area, Key::Char('?'), false) {
            self.help = !self.help;
            ui.ctx.request_repaint();
        }
        if self.help {
            keys(ui, v, area);
        }
        ui.opacity = old;
        v.mark(ui, "watch-feed-overlay", area);
    }
}

/// The middle of the buttons on the right of the clip.
fn beside(area: Rect, card: Rect) -> f32 {
    (card.max.x + 36.).min(area.max.x - 28.)
}

fn keys(ui: &mut Ui, v: &mut View, area: Rect) {
    let lines = [
        ("↑", t("Go to previous")),
        ("↓", t("Go to next")),
        ("←", t("Save to Your Library")),
        ("→", t("Add to queue")),
        ("Esc", t("Close")),
    ];
    let place = rect(area.max.x - 300., area.min.y + 56., 272., 16. + 28. + 26. * lines.len() as f32 + 6.);
    ui.painter().fill(place, *radius::PANEL, ELEVATED.base);
    v.mark(ui, "watch-feed-shortcuts-card", place);
    let (x, width) = (place.min.x + 16., place.width() - 32.);
    let title = v.fit(ui, t("Using your keyboard"), Text::BodyBold, width);
    ui.painter().text(vec2(x, place.min.y + 14.), &title, DARK.text);
    for (i, (key, does)) in lines.into_iter().enumerate() {
        let y = place.min.y + 44. + 26. * i as f32;
        let key = v.text(ui, key, Text::Tiny);
        let back = rect(x, y, key.size.x.max(20.) + 10., 18.);
        ui.painter().fill(back, *radius::TINY, TINTED.base);
        ui.painter().text_centered(back, &key, DARK.text, 1.);
        let does = v.fit(ui, does, Text::Small, width - 52.);
        ui.painter().text(vec2(x + 52., y + 9. - does.size.y / 2.), &does, DARK.text);
    }
}
