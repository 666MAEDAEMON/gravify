//! The row of an episode, as pages of podcasts, search results and the feed of followed shows list it.
//! See docs/spec/show-and-episode.md.
use super::{icon_button, picture, white_play, Heights, Shape};
use crate::theme::{radius, Text, COUNTER, DARK, GREEN, OVER_MEDIA, TINTED};
use crate::words::{day, put, spoken, t};
use crate::{Icon, View};
use gravify_model::{Episode, ImageSet, Uri, UriKind};
use rust_glass::prelude::*;
use time::{format_description::well_known::Rfc3339, OffsetDateTime};

/// From this width on the picture is large and the text stands beside it.
const LARGE: f32 = 600.;
const PAD: f32 = 12.;
const TOP: f32 = 17.;
const BOTTOM: f32 = 25.;

pub struct EpisodeRow<'a> {
    pub uri: &'a Uri,
    pub title: &'a str,
    pub show: &'a str,
    pub images: &'a ImageSet,
    pub episode: Option<&'a Episode>,
    pub duration_ms: u64,
    /// These words are marked in the title and the name of the show.
    pub query: &'a str,
    /// It is the song in the player, and it plays.
    pub active: bool,
    pub playing: bool,
    pub playable: bool,
}

pub struct EpisodeTouch {
    pub play: bool,
    pub menu: bool,
}

/// How far an episode was heard.
pub(crate) struct Listened {
    pub done: bool,
    pub ms: u64,
}

impl Listened {
    pub fn progress(&self, duration_ms: u64) -> bool {
        !self.done && self.ms > 0 && duration_ms > 0
    }
}

pub(crate) fn listened(ui: &Ui, v: &View, uri: &Uri, episode: Option<&Episode>, active: bool) -> Listened {
    let marked = v.app.store.played.get(uri);
    let (kept, finished) = episode.map_or((0, false), |e| (e.played_ms, e.finished));
    let ms = match marked {
        _ if active => v.app.player.position_ms(ui.ctx.time),
        Some(false) => 0,
        _ => kept,
    };
    Listened { done: marked.unwrap_or(finished), ms }
}

/// The dot of an episode that came out within a week and has not been listened to for more than five minutes.
pub(crate) fn new_episode(e: &Episode, finished: bool, ms: u64, now: OffsetDateTime) -> bool {
    let released = e.release_date.as_deref().and_then(|date| OffsetDateTime::parse(date, &Rfc3339).ok());
    !finished
        && ms <= 300_000
        && released.is_some_and(|date| (time::Duration::ZERO..time::Duration::days(7)).contains(&(now - date)))
}

/// `height` of a row `width` wide, with the line above it. A row with a progress bar is a little taller.
fn row_height(width: f32, progress: bool) -> f32 {
    let head = if width >= LARGE { 62. } else { 56.25 + PAD };
    TOP + head + 40. + 12. + if progress { 22. } else { 20. } + 16. + 32. + BOTTOM
}

/// Rows one below the other, `width` wide. `draw` gets the ones in view, which are returned.
pub fn episode_list(
    ui: &mut Ui,
    v: &mut View,
    count: usize,
    width: f32,
    progress: impl Fn(&Ui, &View, usize) -> Option<bool>,
    mut draw: impl FnMut(&mut Ui, &mut View, usize, Rect),
) -> std::ops::Range<usize> {
    let id = ui.next_id();
    let key = (count, width.to_bits());
    let (kept, mut sizes): ((usize, u32), Heights) = ui.ctx.take(id);
    if kept != key {
        sizes = Heights::default();
    }
    let stride = row_height(width, false);
    let origin = ui.next_pos();
    let first = sizes.first(ui.clip.min.y - origin.y, count, stride);
    let mut i = first;
    while i < count {
        let y = origin.y + sizes.top(i, stride);
        if y >= ui.clip.max.y {
            break;
        }
        let height = progress(ui, v, i).map(|progress| row_height(width, progress));
        sizes.measure(i, count, stride, height.unwrap_or(0.));
        if let Some(height) = height {
            draw(ui, v, i, rect(origin.x, y, width, height));
        }
        i += 1;
    }
    let area = ui.allocate(vec2(ui.available_width(), sizes.top(count, stride)));
    v.mark(ui, "infinite-scroll-list", area);
    ui.ctx.set(id, (key, sizes));
    first.min(count)..i
}

/// A description without its lines, for the few words of it that stand in a row.
pub(crate) fn one_line(text: &str) -> std::borrow::Cow<'_, str> {
    if text.contains('\n') {
        text.split('\n').filter(|line| !line.is_empty()).collect::<Vec<_>>().join(" ").into()
    } else {
        text.into()
    }
}

/// Whether the row shows how far the episode was listened to.
pub fn has_progress(ui: &Ui, v: &View, row: &EpisodeRow) -> bool {
    listened(ui, v, row.uri, row.episode, row.active).progress(row.duration_ms)
}

#[allow(clippy::too_many_arguments)]
fn marked_line(ui: &mut Ui, v: &View, at: Vec2, room: f32, text: &str, query: &str, style: Text, ink: Color) -> Vec2 {
    let layout = v.fit(ui, text, style, room);
    if !query.is_empty() {
        let needle = query.to_ascii_lowercase();
        for (offset, matched) in text.to_ascii_lowercase().match_indices(needle.as_str()) {
            let (a, y, h) = layout.caret(offset);
            let (b, _, _) = layout.caret(offset + matched.len());
            let left = a.min(b);
            let width = (a - b).abs().min(room - left);
            if width > 0. {
                ui.painter().fill(rect(at.x + left, at.y + y, width, h), *radius::TINY, TINTED.press);
            }
        }
    }
    ui.painter().text(at, &layout, ink);
    layout.size
}

/// The length of an episode or chapter, or how much of it is left with a bar for the part that was heard.
pub(crate) fn length_line(
    ui: &mut Ui,
    v: &mut View,
    at: Vec2,
    end: f32,
    duration_ms: u64,
    told: &Listened,
    ink: Color,
) {
    let progress = told.progress(duration_ms);
    let length = if told.done {
        t("Played").to_owned()
    } else if progress {
        put("{0} left", &crate::words::minutes(duration_ms.saturating_sub(told.ms)))
    } else {
        spoken(duration_ms)
    };
    let bar_room = if progress { 93. } else { 0. };
    let text = v.fit(ui, &length, Text::Small, (end - at.x - bar_room).max(1.));
    ui.painter().text(at, &text, ink);
    v.mark(ui, "episode-length", Rect::from_min_size(at, text.size));
    if progress {
        let x = at.x + text.size.x + 8.;
        let bar = rect(x, at.y + 8., 85.0_f32.min(end - x).max(0.), 4.);
        ui.painter().fill(bar, 2., DARK.text.alpha(0.4));
        let part = (told.ms as f32 / duration_ms as f32).min(1.);
        ui.painter().fill(rect(bar.min.x, bar.min.y, bar.width() * part, 4.), 2., DARK.text);
        v.mark(ui, "episode-progress", bar);
    }
}

pub fn episode_row(ui: &mut Ui, v: &mut View, id: Id, area: Rect, line: bool, row: &EpisodeRow) -> EpisodeTouch {
    let body = Rect { min: area.min + vec2(0., 1.), max: area.max };
    let over = ui.pointer_in(body) || ui.ctx.shows_focus(id);
    if over {
        ui.painter().fill(body, *radius::BASE, TINTED.base);
    }
    if line {
        super::row_line(ui, area.translate(vec2(0., -1.)));
    }
    let large = area.width() >= LARGE;
    let video = row.episode.is_some_and(|e| e.is_video);
    let h: f32 = if large { 99. } else { 56.25 };
    let side = if video { (h * 16. / 9.).round() } else { h };
    let art = rect(area.min.x + PAD, area.min.y + TOP, side, h);
    let wide = row.episode.map(|e| &e.wide_images).filter(|images| video && !images.is_empty());
    picture::card_cover(
        ui,
        v,
        art,
        wide.unwrap_or(row.images),
        row.episode.and_then(|e| e.color),
        UriKind::Episode.into(),
        Shape::Square(*radius::BASE),
    );
    v.mark(ui, "entity-image", art);
    v.mark(ui, "media", art);
    let at = vec2(art.max.x + if large { 24. } else { 12. }, art.min.y);
    let end = area.max.x - PAD;
    let room = (end - at.x).max(1.);
    let told = listened(ui, v, row.uri, row.episode, row.active);
    let now = OffsetDateTime::now_utc();
    let mut x = at.x;
    if row.episode.is_some_and(|e| new_episode(e, told.done, told.ms, now)) {
        let dot = rect(x, at.y + 8., 8., 8.);
        ui.painter().fill(dot, 4., COUNTER);
        v.mark(ui, "new-episode-dot", dot);
        x += 16.;
    }
    let ink = if row.active { *GREEN } else { DARK.text };
    marked_line(ui, v, vec2(x, at.y), (end - x).max(1.), row.title, row.query, Text::Body, ink);
    marked_line(ui, v, at + vec2(0., 26.), room, row.show, row.query, Text::Small, DARK.subdued);

    // Below the picture in a narrow row.
    let mut at = if large { at + vec2(0., 62.) } else { vec2(art.min.x, art.max.y + PAD) };
    let room = (end - at.x).max(1.);
    if let Some(e) = row.episode {
        let text = v.wrapped(ui, &one_line(&e.description), Text::Small, room, 2);
        ui.painter().text(at, &text, DARK.subdued);
    }
    at.y += 52.;
    let progress = has_progress(ui, v, row);
    if progress {
        at.y += 1.;
    }
    let mut x = at.x;
    let date = row.episode.and_then(|e| e.release_date.as_deref()).map(|date| day(date, now)).unwrap_or_default();
    let explicit = row.episode.is_some_and(|e| e.explicit);
    if explicit {
        super::explicit_badge(ui, v, vec2(x, at.y + 2.));
        x += 20.;
    }
    if !date.is_empty() {
        let size = v.write(ui, vec2(x, at.y), &date, Text::Small, DARK.text);
        v.mark(ui, "episode-date", Rect::from_min_size(vec2(x, at.y), size));
        x += size.x;
    }
    let ink = if progress || told.done { DARK.subdued } else { DARK.text };
    if !date.is_empty() {
        let dot = v.text(ui, "•", Text::Small);
        ui.painter().text(vec2(x + 4., at.y), &dot, ink);
        x += dot.size.x + 8.;
    }
    length_line(ui, v, vec2(x, at.y), end, row.duration_ms, &told, ink);
    if progress {
        at.y += 1.;
    }
    let y = at.y + 52.;
    crate::dialogs::add_button_sized(ui, v, id.with("save"), vec2(at.x + 12., y), row.uri, 24.);
    v.mark(ui, "save-button", Rect::from_center_size(vec2(at.x + 12., y), Vec2::splat(24.)));
    let mut menu = false;
    if over {
        let label = put("More options for {0}", row.title);
        let center = vec2(at.x + 52., y);
        let more = icon_button(ui, v, id.with("more"), center, Icon::More, 24., false, true, &label);
        v.mark(ui, "more-button", more.rect);
        v.mark(ui, "discover-more", more.rect);
        menu = more.clicked || more.secondary_clicked;
    }
    let button =
        ui.add_enabled(row.playable, |ui| white_play(ui, v, id.with("play"), vec2(end - 16., y), 32., row.playing));
    v.mark(ui, "episode-row-play", button.rect);
    let mut play = button.clicked;
    if row.playable && ui.pointer_in(art) {
        ui.painter().fill(art, crate::theme::cover_radius(*radius::BASE, art), OVER_MEDIA.base);
        let icon = if row.playing { Icon::Pause } else { Icon::Play };
        let tip = t(if row.playing { "Pause" } else { "Play" });
        let r = super::art_play(ui, v, id.with("art play"), art.center(), icon, 32., true, tip);
        v.mark(ui, "episode-art-play", r.rect);
        play |= r.clicked;
    }
    v.mark(ui, "episode-card", area);
    EpisodeTouch { play, menu }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_episode_is_a_week_old_at_most_and_barely_started() {
        let now = OffsetDateTime::parse("2026-12-29T00:00:00Z", &Rfc3339).unwrap();
        let of = |date: &str| Episode { release_date: Some(date.into()), ..Default::default() };
        assert!(new_episode(&of("2026-12-24T08:00:00Z"), false, 0, now));
        assert!(!new_episode(&of("2026-12-21T08:00:00Z"), false, 0, now));
        assert!(!new_episode(&of("2026-12-24T08:00:00Z"), true, 0, now));
        assert!(!new_episode(&of("2026-12-24T08:00:00Z"), false, 300_001, now));
        assert!(!new_episode(&Episode::default(), false, 0, now));
    }

    #[test]
    fn rows_have_the_measured_heights() {
        assert_eq!((row_height(732., false), row_height(888., true)), (224., 226.));
    }
}
