//! Podcast page and controls shared with episodes and books.
use super::people_header as header;
use crate::dialogs;
use crate::menus::{drag, Subject};
use crate::theme::{self, radius, Text, DARK, GREEN, OVER_MEDIA, TINTED};
use crate::words::{shortened, t, thousands};
use crate::{
    widgets::{self, Entry, Header, Shape, TopBar},
    Icon, View,
};
use gravify_model::{Episode, ImageSet, Show, ShowRating, TextLink, TopicTag, Uri, UriKind};
use gravify_state::{
    store::{EpisodeFilter, EpisodeView},
    Action, Command, Dialog, Query, Rows, StartAt,
};
use rust_glass::{context::Cursor, prelude::*};

pub fn draw(ui: &mut Ui, v: &mut View, uri: &Uri) {
    let book = Uri::audiobook(uri.id());
    if v.app.store.audiobooks.contains(&book) {
        super::audiobook::draw(ui, v, &book);
        return;
    }
    widgets::view(ui, v, Query::Show(uri.clone(), 0), v.app.store.shows.view(uri), |ui, v, list| {
        let show = &list.info;
        if show.uri.kind() == UriKind::Audiobook || show.media_type.eq_ignore_ascii_case("audiobook") {
            super::audiobook::draw(ui, v, &show.uri);
            return;
        }
        let shades = widgets::shades(v, &show.images);
        let bar =
            TopBar { title: &show.name, color: show.color, shades, from: header::height(ui), ..Default::default() };
        widgets::scroll_page(ui, v, bar, |ui, v| {
            let h = header::header(
                ui,
                v,
                Header {
                    title: &show.name,
                    over: t(if &*show.media_type == "SHOW" { "Show" } else { "Podcast" }),
                    color: show.color,
                    shades,
                    kind: UriKind::Show,
                    images: &show.images,
                    description: None,
                },
                false,
                1,
                None,
            );
            artwork(ui, v, &h, &show.images, &show.uri, &show.name);
            v.mark(ui, "show-title", h.title);
            v.mark(ui, "show-artwork", h.cover);
            let by = v.fit(
                ui,
                &show.publisher,
                if h.by.height() < 29. { Text::BodyBold } else { Text::TitleSmall },
                h.by.width(),
            );
            ui.painter().text(h.by.min, &by, DARK.text);
            v.mark(ui, "entityAuthor", h.by);
            let r = header::actions(ui, v, false, false, false);
            v.act(Action::Want(Query::Saved([uri.clone()].into())));
            let end = header::follow(ui, v, uri, vec2(r.min.x, r.center().y), false);
            if header::page_more(ui, v, vec2(end, r.center().y), &show.name) {
                v.open_menu(ui, Subject::one(uri, &show.name, None));
            }
            columns(ui, v, |ui, v| about(ui, v, show), |ui, v| episodes(ui, v, uri, &list.rows));
        });
        sticky_title(ui, v, uri, &show.name, false);
    });
}

pub(super) fn artwork(ui: &mut Ui, v: &mut View, h: &header::Head, images: &ImageSet, uri: &Uri, name: &str) {
    v.mark(ui, "page-artwork", h.cover);
    let id = ui.make_id("artwork");
    ui.focusable(id);
    let r = ui.interact(id, h.cover, Sense::Click);
    let round = if uri.kind() == UriKind::Author { h.cover.width() / 2. } else { *radius::BASE };
    dialogs::cover::source(ui, v, &r, images, uri.kind(), round, uri, name);
    let title = ui.interact(id.with("title"), h.title, Sense::Drag);
    drag(ui, &title, || Subject::one(uri, name, None));
    if uri.kind() == UriKind::Audiobook {
        drag(ui, &r, || Subject::one(uri, name, None));
    }
    if r.secondary_clicked || title.secondary_clicked {
        v.open_menu(ui, Subject::one(uri, name, None));
    }
}

pub(super) fn sticky_title(ui: &mut Ui, v: &mut View, uri: &Uri, name: &str, play: bool) {
    if v.scroll.top < header::height(ui) {
        return;
    }
    let viewport = ui.available();
    let x = viewport.min.x + header::inset(viewport.width()) + if play { 56.0 } else { 0.0 };
    let r = ui.interact(
        ui.make_id("sticky-title"),
        rect(x, viewport.min.y, (viewport.max.x - x).max(0.0), 64.0),
        Sense::Drag,
    );
    drag(ui, &r, || Subject::one(uri, name, None));
    v.menu_on(ui, &r, uri, name, None);
    v.mark(ui, "sticky-title", r.rect);
}

pub(super) const TWO_COLUMNS: f32 = 1024.;

pub(super) fn columns(
    ui: &mut Ui,
    v: &mut View,
    right: impl FnOnce(&mut Ui, &mut View),
    left: impl FnOnce(&mut Ui, &mut View),
) {
    let width = ui.available_width();
    let side = header::inset(width);
    let room = width - 2.0 * side;
    let split = width >= TWO_COLUMNS;
    let at = ui.next_pos() + vec2(side, 0.0);
    let right_w = if split { room * 0.32 } else { room };
    let right_rect = rect(at.x + room - right_w, at.y, right_w, ui.available_height());
    let rh = ui.in_rect("about", right_rect, |ui| {
        right(ui, v);
        ui.next_pos().y - at.y
    });
    let top = at.y + if split { 0.0 } else { rh };
    let left_rect = rect(at.x, top, if split { room * 0.64 } else { room }, ui.available_height());
    let lh = ui.in_rect("list", left_rect, |ui| {
        left(ui, v);
        ui.next_pos().y - top
    });
    ui.space(if split { rh.max(lh) } else { rh + lh });
}

fn about(ui: &mut Ui, v: &mut View, show: &Show) {
    if !show.description.is_empty() || !show.topics.is_empty() {
        let area = ui.allocate(vec2(ui.available_width(), 61.0));
        v.write(ui, area.min + vec2(0.0, 16.0), t("About"), Text::TitleSmall, DARK.text);
        description(ui, v, (&show.description, &show.links), f32::MAX, 4, None);
    }
    if let Some(trailer) = &show.trailer {
        trailer_card(ui, v, trailer, false);
        ui.space(24.0);
    }
    if let Some(rating) = &show.rating {
        rate(ui, v, &show.uri, rating);
    }
    topics(ui, v, &show.topics);
}

pub(super) fn topics(ui: &mut Ui, v: &mut View, topics: &[TopicTag]) {
    let mut x = 0.0;
    let mut y = 0.0;
    for topic in topics {
        let width = v.text(ui, &topic.title, Text::Small).size.x + 24.0;
        if x > 0.0 && x + width > ui.available_width() {
            x = 0.0;
            y += 40.0;
        }
        let r = widgets::chip(ui, v, topic.uri.as_str(), ui.next_pos() + vec2(x, y), &topic.title, false);
        if r.clicked {
            v.act(Action::Open(topic.uri.clone()));
        }
        v.mark(ui, "topic", r.rect);
        x += width + 8.0;
    }
    if x > 0.0 {
        ui.space(y + 40.0);
    }
}

pub(super) fn rate(ui: &mut Ui, v: &mut View, uri: &Uri, rating: &ShowRating) -> Rect {
    let total = rating.total_ratings;
    let compact = if total >= 1_000_000 {
        shortened(format!("{:.1}M", total as f64 / 1_000_000.0))
    } else if total >= 1000 {
        shortened(format!("{:.1}K", total as f64 / 1000.0))
    } else {
        thousands(total)
    };
    let score = if total == 0 { t("No ratings").to_owned() } else { shortened(format!("{:.1}", rating.average)) };
    let score = v.text(ui, &score, Text::SmallBold);
    let count = if total == 0 { String::new() } else { format!("({compact})") };
    let count = v.text(ui, &count, Text::Small);
    let across = if total == 0 { 24.0 } else { 46.0 };
    let area = Rect::from_min_size(ui.next_pos(), vec2(score.size.x + across + count.size.x, 32.0));
    let id = ui.make_id("rate");
    ui.focusable(id);
    let r = ui.interact(id, area, Sense::Click);
    if let Some(node) = ui.access(id, rust_glass::accessibility::Role::Button, area) {
        node.label(t("Rate show"));
    }
    let back = if r.hovered { TINTED.highlight } else { TINTED.base };
    ui.painter().fill(area, 16.0, back);
    let y = area.min.y + 6.0;
    ui.painter().text(vec2(area.min.x + 12.0, y), &score, DARK.text);
    if total > 0 {
        ui.painter().icon(vec2(area.min.x + 23.0 + score.size.x, area.center().y), 16.0, Icon::Star, DARK.text);
        ui.painter().text(vec2(area.min.x + 34.0 + score.size.x, y), &count, DARK.text.alpha(0.5));
    }
    ui.focus_ring(id, area.expand(3.0), 19.0);
    if r.clicked && v.app.online {
        v.act(Action::ShowDialog(Some(Dialog::RateShow(uri.clone()))));
    }
    v.mark(ui, "rating", area);
    ui.space(40.0);
    area
}

/// The end of the last word that is there as a whole before `end`, or `end` in a text without spaces.
fn whole_words(text: &str, end: usize) -> usize {
    if text[end..].starts_with(char::is_whitespace) {
        return end;
    }
    let word = text[..end].rfind(char::is_whitespace);
    // Some languages have no spaces between words. There a line may end anywhere.
    word.filter(|at| end - at < 40).unwrap_or(end)
}

/// A text cut after `lines` lines until it is opened. Shows and episodes have 4, books 7.
pub(super) fn description(
    ui: &mut Ui,
    v: &mut View,
    (text, links): (&str, &[TextLink]),
    width: f32,
    lines: usize,
    episode: Option<&Episode>,
) {
    if text.is_empty() {
        return;
    }
    let key = ui.make_id("expanded");
    let expanded = ui.ctx.try_get(key).unwrap_or(false);
    let width = ui.available_width().clamp(1.0, width);
    let full = ui.layout_text(text, &Text::Body.style(v.narrow).wrap(width));
    let line = v.text(ui, "x", Text::Body).size.y;
    let more = full.size.y > (lines as f32 + 0.5) * line;
    let layout = if more && !expanded {
        // The last line ends early, after a word, and the button stands on a line of its own below it.
        let label = v.text(ui, &format!("… {}", t("Show more")), Text::BodyBold).size.x;
        let end = whole_words(text, full.hit(vec2(width - label, line * (lines as f32 - 0.5))));
        ui.layout_text(text[..end].trim_end(), &Text::Body.style(v.narrow).wrap(width))
    } else {
        full
    };
    let area = ui.allocate(vec2(width, layout.size.y));
    ui.painter().text(area.min, &layout, DARK.subdued);
    v.mark(ui, "description", area);
    widgets::text_links(ui, v, key, (text, links), &layout, area.min);
    if let Some(e) = episode.filter(|e| e.playable) {
        for word in text.split_whitespace().filter(|word| word.contains(':')) {
            let word = word.trim_matches(|c: char| !c.is_ascii_digit());
            if let Some(ms) = timestamp(word).filter(|ms| *ms <= e.duration_ms) {
                let offset = word.as_ptr() as usize - text.as_ptr() as usize;
                let (x, y, h) = layout.caret(offset);
                if let Some((_, end)) = layout.span(offset, offset + word.len()) {
                    let r = rect(area.min.x + x, area.min.y + y, (end - x).max(0.0), h);
                    if ui.interact(key.with(offset), r, Sense::Click).clicked {
                        seek(v, e, ms);
                    }
                    v.mark(ui, "description-timestamp", r);
                    ui.painter().line(vec2(r.min.x, r.max.y - 2.0), r.max - vec2(0.0, 2.0), 1.0, DARK.text);
                }
            }
        }
    }
    if more {
        let (label, dots) = if expanded { (t("Show less"), "") } else { (t("Show more"), "… ") };
        let shown = v.text(ui, &format!("{dots}{label}"), Text::BodyBold);
        let place = rect(ui.next_pos().x, ui.next_pos().y, shown.size.x, shown.size.y);
        let id = ui.make_id("expand-description");
        ui.focusable(id);
        let r = ui.interact(id, place, Sense::Click);
        if let Some(node) = ui.access(id, rust_glass::accessibility::Role::Button, place) {
            node.label(label);
        }
        if r.hovered {
            ui.ctx.cursor = Cursor::Pointer;
            ui.painter().line(vec2(place.min.x, place.max.y - 3.0), place.max - vec2(0.0, 3.0), 1.0, DARK.text);
        }
        ui.painter().text(place.min, &shown, DARK.text);
        ui.focus_ring(id, place.expand(2.0), *radius::BASE);
        if r.clicked {
            ui.ctx.set(key, !expanded);
            ui.ctx.request_repaint();
        }
        v.mark(ui, label, place);
        ui.space(shown.size.y);
    }
    ui.space(24.0);
}

fn timestamp(s: &str) -> Option<u64> {
    let mut parts = s.split(':');
    let first = parts.next()?.parse::<u64>().ok()?;
    let mut secs = first;
    let mut count = 0;
    for part in parts {
        let n = part.parse::<u64>().ok()?;
        if part.len() != 2 || n >= 60 {
            return None;
        }
        secs = secs.checked_mul(60)?.checked_add(n)?;
        count += 1;
    }
    if !(1..=2).contains(&count) {
        return None;
    }
    secs.checked_mul(1000)
}

pub(super) fn active(v: &View, e: &Episode) -> bool {
    v.app.player.playing.as_ref().is_some_and(|p| p.item.uri() == &e.uri)
}

pub(super) fn play(v: &View, e: &Episode, context: Option<&Uri>) -> Action {
    if active(v, e) {
        return Action::TogglePlay;
    }
    Action::Player(Command::PlayContext {
        uri: context.unwrap_or(&e.uri).clone(),
        start: context.map(|_| StartAt::Item(e.uri.clone())),
        shuffle: None,
    })
}

pub(super) fn seek(v: &mut View, e: &Episode, ms: u64) {
    if !e.playable || ms > e.duration_ms {
        return;
    }
    if active(v, e) {
        v.act(Action::Seek(ms));
    } else {
        v.act(Action::PlayEpisode { episode: e.uri.clone(), position_ms: ms });
    }
}

pub(super) fn menu(ui: &Ui, v: &mut View, e: &Episode) {
    let mut s = Subject::one(&e.uri, &e.name, e.show_uri.as_ref());
    s.played = Some(v.app.store.played.get(&e.uri).unwrap_or(e.finished));
    v.open_menu(ui, s);
}

pub(super) fn trailer_card(ui: &mut Ui, v: &mut View, e: &Episode, sample: bool) {
    let width = if sample { ui.available_width().min(672.) } else { ui.available_width() };
    let area = ui.allocate(vec2(width, 88.));
    ui.painter().fill(area, *radius::PANEL, TINTED.base);
    let art = rect(area.min.x + 12.0, area.min.y + 12.0, 64.0, 64.0);
    widgets::picture(ui, v, art, &e.images, e.uri.kind(), Shape::Square(*radius::BASE));
    ui.painter().fill(art, crate::theme::cover_radius(*radius::BASE, art), OVER_MEDIA.base);
    let playing = active(v, e) && v.app.player.is_playing.get();
    let glyph = if playing { Icon::Pause } else { Icon::Play };
    let tip = t(if playing { "Pause" } else { "Play" });
    let r = widgets::art_play(ui, v, "trailer-play", art.center(), glyph, 24.0, e.playable, tip);
    if e.playable && theme::is_original() {
        ui.painter().icon(art.center(), 24.0, glyph, DARK.text);
    }
    if r.clicked {
        v.act(play(v, e, None));
    }
    v.mark(ui, "trailer-component", area);
    v.mark(ui, "trailer-play-button", r.rect);
    let at = vec2(art.max.x + 12.0, area.min.y + 22.0);
    let title = v.fit(ui, &e.name, Text::BodyBold, (area.max.x - at.x - 56.0).max(1.0));
    ui.painter().text(at, &title, if active(v, e) { *GREEN } else { DARK.text });
    let kind = v.text(ui, t(if sample { "Sample" } else { "Trailer" }), Text::MarginalBold);
    let tag = rect(at.x, at.y + 26.0, kind.size.x + 8.0, 16.0);
    ui.painter().fill(tag, *radius::BASE, DARK.text.alpha(0.07));
    ui.painter().text_centered(tag, &kind, DARK.text, 1.0);
    v.mark(ui, "trailer-tag", tag);
    let length = crate::words::spoken(e.duration_ms);
    v.write(ui, vec2(tag.max.x + 8.0, tag.min.y - 2.0), &length, Text::Small, DARK.subdued);
    if !sample
        && (header::more_sized(ui, v, vec2(area.max.x - 32.0, area.center().y), &e.name, 32.0)
            || (ui.pointer_in(area) && ui.ctx.input.secondary_clicked))
    {
        menu(ui, v, e);
    }
    if sample {
        ui.space(24.0);
    }
}

const SORTS: [&str; 2] = ["Newest to Oldest", "Oldest to Newest"];
const FILTERS: [&str; 3] = ["All Episodes", "Unplayed", "In Progress"];

fn choices(ui: &mut Ui, v: &mut View, view: &EpisodeView, sort: bool, area: Rect) {
    let labels: &[_] = if sort { &SORTS } else { &FILTERS };
    let current = if sort { usize::from(view.oldest) } else { view.filter as usize };
    let style = if sort { Text::Small } else { Text::BodyBold };
    let text = v.fit(ui, t(labels[current]), style, (area.width() - 40.0).max(1.0));
    let id = ui.make_id(("show-choices", sort));
    ui.focusable(id);
    let r = ui.interact(id, area, Sense::Click);
    ui.painter().text(
        vec2(
            if sort { area.max.x - 32.0 - text.size.x } else { area.min.x + 8.0 },
            area.center().y - text.size.y / 2.0,
        ),
        &text,
        if !sort || r.hovered { DARK.text } else { DARK.subdued },
    );
    if sort {
        let x = area.max.x - 32.0 - text.size.x;
        v.mark(ui, "episode-sort-label", rect(x, area.center().y - text.size.y / 2.0, text.size.x, text.size.y));
    }
    let x = if sort { area.max.x - 16.0 } else { area.min.x + text.size.x + 24.0 };
    ui.painter().icon(vec2(x, area.center().y), 16.0, Icon::CaretDown, DARK.subdued);
    v.mark(ui, if sort { "episode-sort" } else { "episode-filter" }, area);
    if r.clicked {
        let entries = labels
            .iter()
            .enumerate()
            .map(|(i, label)| {
                let mut next = view.clone();
                if sort {
                    next.oldest = i == 1;
                } else {
                    next.filter = [EpisodeFilter::All, EpisodeFilter::Unplayed, EpisodeFilter::InProgress][i];
                }
                Entry::Item {
                    label: t(label).into(),
                    icon: (current == i).then_some(Icon::Check),
                    enabled: true,
                    action: Action::EpisodeView(next),
                }
            })
            .collect();
        v.local.menu = Some(widgets::Open { at: vec2(area.min.x, area.max.y), entries, since: ui.ctx.time });
    }
}

fn episodes(ui: &mut Ui, v: &mut View, uri: &Uri, rows: &Rows<Episode>) {
    let view = &v.app.episode_view;
    let start = ui.next_pos();
    let width = ui.available_width();
    let area = ui.allocate(vec2(width, 64.0));
    let key = ui.make_id("search-shown");
    let search = ui.ctx.try_get(key).unwrap_or(false) || !view.text.is_empty();
    // As wide as its words.
    let label = v.text(ui, t(SORTS[usize::from(view.oldest)]), Text::Small);
    let sort_width = (label.size.x + 40.0).ceil().min(width * 0.44);
    let x = area.max.x - sort_width;
    let label = v.text(ui, t(FILTERS[view.filter as usize]), Text::BodyBold);
    let filter_width = (label.size.x + 40.0).ceil().max(140.0);
    if !search || width >= 530.0 {
        choices(ui, v, view, false, rect(area.min.x, start.y, (width - sort_width - 44.0).min(filter_width), 64.0));
    }
    choices(ui, v, view, true, rect(x, start.y, sort_width, 64.0));
    let button = widgets::icon_button(
        ui,
        v,
        "search",
        vec2(x - 16.0, start.y + 32.0),
        if search { Icon::Close } else { Icon::Search },
        16.0,
        false,
        true,
        t("Search"),
    );
    v.mark(ui, "expand-button", button.rect);
    v.mark(ui, "show-search-button", button.rect);
    if button.clicked {
        ui.ctx.set(key, !search);
        if search {
            v.act(Action::EpisodeView(EpisodeView { text: "".into(), ..view.clone() }));
        }
        ui.ctx.request_repaint();
    }
    if search || !view.text.is_empty() {
        let w = (x - 44.0 - start.x - if width >= 530.0 { filter_width + 30.0 } else { 0.0 }).clamp(1.0, 180.0);
        let field = rect(x - 44.0 - w, start.y + 16.0, w, 32.0);
        let mut value = view.text.to_string();
        let r = widgets::field(ui, v, "search-input", field, &mut value, t("Search"), widgets::Field::Filter);
        v.mark(ui, "episode-search", field);
        if r.changed {
            v.act(Action::EpisodeView(EpisodeView { text: value.into(), ..view.clone() }));
        }
    }
    if view == &EpisodeView::default() {
        episode_list(ui, v, uri, rows, Query::Show(uri.clone(), 0));
    } else {
        let query = Query::ShowEpisodes(uri.clone(), view.clone(), 0);
        let data = v.app.store.show_episodes.view(&(uri.clone(), view.clone()));
        widgets::view(ui, v, query.clone(), data, |ui, v, list| episode_list(ui, v, uri, &list.rows, query));
    }
    v.mark(ui, "show-all-episode-list", Rect::from_min_size(start, vec2(width, ui.next_pos().y - start.y)));
}

fn episode_list(ui: &mut Ui, v: &mut View, uri: &Uri, rows: &Rows<Episode>, query: Query) {
    if rows.is_empty() {
        v.write(ui, ui.next_pos(), t("No results found"), Text::Body, DARK.subdued);
        ui.space(22.0);
        return;
    }
    // The line above the first row begins here, and a row one pixel below its line.
    ui.space(1.);
    let seen = episode_rows(ui, v, uri, rows.len(), "", |i| rows.get(i), |v, _, e| v.act(play(v, e, Some(uri))));
    v.act(Action::WantRows(query, seen));
}

/// Rows of episodes from the list `context`. Returns those in view. `play` gets the one whose button was clicked.
pub(super) fn episode_rows<'a>(
    ui: &mut Ui,
    v: &mut View,
    context: &Uri,
    count: usize,
    query: &str,
    get: impl Fn(usize) -> Option<&'a Episode>,
    mut play: impl FnMut(&mut View, usize, &Episode),
) -> std::ops::Range<usize> {
    let width = ui.available_width();
    let progress = |ui: &Ui, v: &View, i: usize| match get(i) {
        Some(e) if withheld(e) => None,
        e => Some(e.is_some_and(|e| widgets::has_progress(ui, v, &row(v, e)))),
    };
    widgets::episode_list(ui, v, count, width, progress, |ui, v, i, area| {
        let Some(e) = get(i) else { return };
        let id = ui.make_id(("episode", i));
        ui.focusable(id);
        let r = ui.interact(id, area, Sense::Drag);
        ui.hand(&r);
        drag(ui, &r, || Subject::one(&e.uri, &format!("{} • {}", e.name, e.show_name), Some(context)));
        let line = i > 0 || context.kind() != UriKind::Collection;
        let touch = widgets::episode_row(ui, v, id, area, line, &widgets::EpisodeRow { query, ..row(v, e) });
        if touch.menu || r.secondary_clicked {
            menu(ui, v, e);
        }
        if touch.play {
            play(v, i, e);
        }
        if (r.clicked || r.middle_clicked) && ui.ctx.dragged_id() != Some(id) {
            v.act(Action::Open(e.uri.clone()));
        }
        ui.focus_ring(id, area, *radius::BASE);
        v.mark(ui, format!("episode-{i}"), area);
    })
}

/// Spotify counts an episode that is not allowed here and says nothing else about it.
pub(super) fn withheld(e: &Episode) -> bool {
    e.name.is_empty() && e.duration_ms == 0
}

fn row<'a>(v: &View, e: &'a Episode) -> widgets::EpisodeRow<'a> {
    let active = active(v, e);
    widgets::EpisodeRow {
        uri: &e.uri,
        title: &e.name,
        show: &e.show_name,
        images: &e.images,
        episode: Some(e),
        duration_ms: e.duration_ms,
        query: "",
        active,
        playing: active && v.app.player.is_playing.get(),
        playable: e.playable,
    }
}

pub(crate) fn release_date(date: &str) -> String {
    crate::words::released(date, false)
}

/// The day with the whole name of the month.
pub(crate) fn long_date(date: &str) -> String {
    crate::words::released(date, true)
}

/// Kind, date and length above the buttons of an episode or book.
pub(super) fn metadata(ui: &mut Ui, v: &mut View, e: &Episode, at: Vec2, width: f32) {
    let told = widgets::listened(ui, v, &e.uri, Some(e), active(v, e));
    let end = at.x + width;
    let mut x = at.x;
    let bullet = |ui: &mut Ui, v: &mut View, x: &mut f32| {
        let dot = v.text(ui, "•", Text::Small);
        ui.painter().text(vec2(*x + 6.5 - dot.size.x / 2.0, at.y), &dot, DARK.subdued);
        *x += 13.0;
    };
    if e.is_video {
        ui.painter().icon(vec2(x + 8.0, at.y + 10.0), 16.0, Icon::VideoBadge, DARK.subdued);
        x += 20.0;
        x += v.write(ui, vec2(x, at.y), t("Video"), Text::Small, DARK.subdued).x;
        bullet(ui, v, &mut x);
    }
    if e.explicit {
        widgets::explicit_badge(ui, v, vec2(x, at.y + 2.0));
        x += 20.0;
    }
    if let Some(date) = &e.release_date {
        let shown = if e.uri.kind() == UriKind::Episode {
            crate::words::day(date, time::OffsetDateTime::now_utc())
        } else {
            release_date(date)
        };
        let shown = v.fit(ui, &shown, Text::Small, (end - x).max(1.0));
        ui.painter().text(vec2(x, at.y), &shown, DARK.subdued);
        x += shown.size.x;
        if e.duration_ms == 0 {
            return;
        }
        bullet(ui, v, &mut x);
    }
    widgets::length_line(ui, v, vec2(x, at.y), end, e.duration_ms, &told, DARK.subdued);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dates_do_not_cut_a_formatted_year_in_half() {
        assert_eq!(release_date("Dec 12, 2026"), "Dec 12, 2026");
        assert_eq!(release_date("2026-11-02T08:00:00Z"), "Nov 2, 2026");
    }
    #[test]
    fn description_timestamps_are_checked() {
        assert_eq!(timestamp("1:30"), Some(90000));
        assert_eq!(timestamp("2:00:45"), Some(7245000));
        assert_eq!(timestamp("0:65"), None);
        assert_eq!(timestamp("18446744073709551615:00"), None);
    }

    #[test]
    fn a_shortened_description_ends_with_a_whole_word() {
        let cut = |text: &'static str, end: usize| &text[..whole_words(text, end)];
        assert_eq!(cut("a guest who brought tea", 15), "a guest who");
        assert_eq!(cut("a guest who brought tea", 11), "a guest who");
        assert_eq!(cut("夜に駆ける", 6), "夜に");
    }
}
