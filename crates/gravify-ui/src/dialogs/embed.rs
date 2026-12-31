//! Embedding a player on a web site: docs/spec/dialogs-and-feedback.md §2.4.
use super::*;
use crate::{
    menus,
    words::{clock, parts, percent, pieces, Part},
};
use gravify_model::{ArtistRef, ImageSet, RgbColor};
use rust_glass::text::TextStyle;

const WIDTH: f32 = 664.;
const PREVIEW: f32 = 352.;
const CODE_LINES: usize = 40;
const TERMS: [&str; 2] =
    ["https://developer.spotify.com/terms/", "https://www.spotify.com/safetyandprivacy/platform-rules"];

#[derive(Default)]
pub(super) struct Embed {
    dark: bool,
    compact: bool,
    timed: bool,
    show_code: bool,
    seconds: Option<u64>,
    /// What stands in the two text fields while they are edited.
    start: String,
    width: String,
    /// The last width that was accepted: percent, or pixels.
    accepted: Option<(u32, bool)>,
    editing: [bool; 2],
    copied_until: f64,
    code: String,
    preview: f32,
    slid: f32,
}

/// What the preview says about the entity.
struct Face {
    name: std::sync::Arc<str>,
    by: String,
    explicit: bool,
    images: ImageSet,
    color: Option<RgbColor>,
    video: bool,
}

fn names(artists: &[ArtistRef]) -> String {
    artists.iter().map(|a| &*a.name).collect::<Vec<_>>().join(", ")
}

fn face(v: &mut View, uri: &Uri) -> Option<Face> {
    let store = &v.app.store;
    let plain = |name: &std::sync::Arc<str>, by: &str, images: &ImageSet, color| Face {
        name: name.clone(),
        by: by.into(),
        explicit: false,
        images: images.clone(),
        color,
        video: false,
    };
    let (query, face) = match uri.kind() {
        UriKind::Track => (
            Query::Track(uri.clone()),
            store
                .tracks
                .view(uri)
                .ready()
                .map(|x| Face { explicit: x.explicit, ..plain(&x.name, &names(&x.artists), &x.images, x.color) }),
        ),
        UriKind::Album => (
            Query::Album(uri.clone(), 0),
            store
                .albums
                .view(uri)
                .ready()
                .map(|x| plain(&x.info.name, &names(&x.info.artists), &x.info.images, x.info.color)),
        ),
        UriKind::Artist => (
            Query::Artist(uri.clone()),
            store.artists.view(uri).ready().map(|x| plain(&x.name, "", &x.avatar, x.color)),
        ),
        UriKind::Playlist => (
            Query::Playlist(uri.clone(), 0),
            store
                .playlists
                .view(uri)
                .ready()
                .map(|x| plain(&x.info.name, &x.info.owner.display_name, &x.info.images, x.info.color)),
        ),
        UriKind::Show => (
            Query::Show(uri.clone(), 0),
            store.shows.view(uri).ready().map(|x| Face {
                video: x.info.media_type.eq_ignore_ascii_case("video"),
                ..plain(&x.info.name, &x.info.publisher, &x.info.images, x.info.color)
            }),
        ),
        UriKind::Episode => (
            Query::Episode(uri.clone()),
            store.episodes.view(uri).ready().map(|x| Face {
                explicit: x.explicit,
                video: x.is_video,
                ..plain(&x.name, &x.show_name, &x.images, x.color)
            }),
        ),
        _ => (
            Query::Audiobook(uri.clone(), 0),
            store
                .audiobooks
                .view(uri)
                .ready()
                .map(|x| plain(&x.info.name, &x.info.authors.join(", "), &x.info.images, x.info.color)),
        ),
    };
    v.act(Action::Want(query));
    face
}

/// A width with `px` stays between 280 and 600 pixels, any other number is a percentage from 40 to 100.
fn width(text: &str) -> (u32, bool) {
    let digits: String = text.trim().trim_start_matches('%').chars().take_while(char::is_ascii_digit).collect();
    match digits.parse::<u32>() {
        Ok(n) if text.contains("px") => (n.clamp(280, 600), true),
        Ok(n) => (n.clamp(40, 100), false),
        Err(_) => (100, false),
    }
}

fn shown((n, pixels): (u32, bool)) -> String {
    if pixels {
        format!("{n}px")
    } else {
        percent(n)
    }
}

/// `3:07`, `1:02:03` or a number of seconds.
fn moment(text: &str) -> Option<u64> {
    let parts: Vec<_> = text.trim().split(':').collect();
    if parts.len() > 3 {
        return None;
    }
    parts.iter().try_fold(0_u64, |sum, part| sum.checked_mul(60)?.checked_add(part.trim().parse().ok()?))
}

impl Embed {
    fn sizes(&self, video: bool) -> (u32, String) {
        if video {
            return if self.compact { (279, "496".into()) } else { (351, "624".into()) };
        }
        let (n, pixels) = self.accepted.unwrap_or((100, false));
        (if self.compact { 152 } else { 352 }, if pixels { n.to_string() } else { format!("{n}%") })
    }

    fn write_code(&mut self, uri: &Uri, video: bool) {
        let mut url = menus::link(uri).replacen(".com/", ".com/embed/", 1);
        if video {
            url += "/video";
        }
        url += "?utm_source=generator";
        if self.dark {
            url += "&theme=0";
        }
        if let (true, Some(at)) = (self.timed, self.seconds) {
            url += &format!("&t={at}");
        }
        let (height, width) = self.sizes(video);
        self.code = format!(
            r#"<iframe data-testid="embed-iframe" style="border-radius:12px" src="{url}" width="{width}" height="{height}" frameBorder="0" allowfullscreen="" allow="autoplay; clipboard-write; encrypted-media; fullscreen; picture-in-picture" loading="lazy"></iframe>"#
        );
    }

    /// Where the dialog stands. The code below it takes its room in the column even while it is hidden.
    pub(super) fn place(&mut self, ui: &mut Ui, v: &mut View, uri: &Uri, moved: f32) -> Rect {
        let video = face(v, uri).is_some_and(|f| f.video);
        if self.seconds.is_none() {
            let p = &v.app.player;
            let here = p.playing.as_ref().is_some_and(|x| x.item.uri() == uri);
            self.seconds = Some(if here { p.position_ms(ui.ctx.time) / 1000 } else { 0 });
        }
        self.write_code(uri, video);
        let screen = ui.ctx.screen;
        self.preview = PREVIEW.min(screen.height() - 402.).max(0.);
        let height = 287. + self.preview;
        let code = self.code_height(ui, v);
        // The heading stays on screen in the smallest window.
        let y = (screen.center().y - (height + code - 8.) / 2. + 0.5).floor().max(8.);
        // There the preview gives up what the open code needs below it.
        let short = (y + height + code - screen.height()).clamp(0., self.preview) * self.slid;
        self.preview -= short;
        let height = height - short;
        rect(screen.center().x - WIDTH / 2., y - moved * height * 0.25, WIDTH, height)
    }

    fn code_height(&self, ui: &mut Ui, v: &View) -> f32 {
        v.wrapped(ui, &self.code, Text::BodyMono, WIDTH - 40., CODE_LINES).size.y + 48.
    }

    /// The code comes out from under the dialog. Returns the part of the screen it covers.
    pub(super) fn code(&mut self, ui: &mut Ui, v: &mut View, dialog: Rect) -> Option<Rect> {
        let (ms, curve) = if self.show_code { motion::CODE_IN } else { motion::CODE_OUT };
        self.slid = motion::fade(ui.ctx, ui.id.with("code"), self.show_code, ms, curve);
        if self.slid <= 0. {
            return None;
        }
        let height = self.code_height(ui, v);
        let area = rect(dialog.min.x, dialog.max.y - 8. - height * (1. - self.slid), WIDTH, height);
        let clip = ui.clip;
        ui.clip.min.y = ui.clip.min.y.max(dialog.max.y - 9.);
        let corner = Corner::Circular(*radius::PANEL);
        ui.painter().shadow(area.translate(vec2(0., 4.)), corner, 4., *SHADOW);
        ui.painter().fill(area, corner, DARK.base);
        let ground = rect(area.min.x + 8., area.min.y + 16., WIDTH - 16., height - 24.);
        ui.painter().fill(ground, 0., crate::theme::HAIR.alpha(0.1));
        let text = v.wrapped(ui, &self.code, Text::BodyMono, WIDTH - 40., CODE_LINES);
        ui.painter().text(ground.min + Vec2::splat(12.), &text, DARK.text);
        v.mark(ui, "iframe-code", ground);
        ui.clip = clip;
        Some(area)
    }
}

pub(super) fn draw(ui: &mut Ui, v: &mut View, area: Rect, uri: &Uri, state: &mut Embed) {
    let kind = uri.kind();
    let left = area.min.x + 32.;
    let heading = match kind {
        UriKind::Album => "Embed album",
        UriKind::Artist => "Embed artist",
        UriKind::Episode => "Embed episode",
        UriKind::Show => "Embed show",
        UriKind::Playlist => "Embed playlist",
        UriKind::Audiobook => "Embed audiobook",
        _ => "Embed track",
    };
    v.write(ui, area.min + Vec2::splat(32.), t(heading), Text::TitleSmall, DARK.text);
    let face = face(v, uri);
    let video = face.as_ref().is_some_and(|f| f.video);
    let color = face.as_ref().map(|f| f.color.map_or(*HOME_FALLBACK, widgets::solid));

    // The dark card is dark on every page, whatever the theme of the window.
    let dark = {
        let _card = crate::theme::enter(crate::theme::Region::Media);
        *EDITOR
    };

    let y = area.min.y + 101.;
    let line = |ui: &mut Ui, v: &View, x: f32, text: &str, style: Text, color: Color| {
        let text = v.text(ui, text, style);
        ui.painter().text(vec2(x, y - text.size.y / 2.), &text, color);
        x + text.size.x
    };
    let x = line(ui, v, left, t("Color"), Text::Body, DARK.text) + 24.;
    for (i, fill) in [color.unwrap_or(Color::WHITE), dark].into_iter().enumerate() {
        let on = state.dark == (i == 1);
        let center = vec2(x + i as f32 * 36., y);
        let r = widgets::swatch(ui, ("color", i), center, fill, on, t("Color"));
        v.mark(ui, if i == 0 { "embed-color" } else { "embed-dark" }, r.rect);
        if r.clicked {
            state.dark = i == 1;
        }
    }

    let select = rect(area.min.x + if video { 458. } else { 293. }, y - 16., 174., 32.);
    let label = format!("{}:", t("Size"));
    let size = v.text(ui, &label, Text::Body);
    ui.painter().text(vec2(select.min.x - 12. - size.size.x, y - size.size.y / 2.), &size, DARK.text);
    let sizes = if video { [351, 279] } else { [352, 152] };
    let labels = [("Normal", sizes[0]), ("Compact", sizes[1])].map(|(name, px)| format!("{} ({px}px)", t(name)));
    let option = |i: usize| widgets::Choice {
        label: &labels[i],
        checked: i == usize::from(state.compact),
        ..Default::default()
    };
    let current = usize::from(state.compact);
    let picked = widgets::select_in(ui, v, "size", select, t("Size"), current, (2, option), Some([ELEVATED.base; 2]));
    if let Some(i) = picked {
        state.compact = i == 1;
    }
    if !video {
        let field = rect(area.min.x + 492., y - 16., 140., 32.);
        let times = v.text(ui, "×", Text::Body);
        let gap = (select.max.x + field.min.x) / 2.;
        ui.painter().text(vec2(gap - times.size.x / 2., y - times.size.y / 2.), &times, DARK.icon_subdued);
        ui.painter().fill(field, *radius::BASE, ELEVATED.base);
        if !state.editing[0] {
            state.width = shown(state.accepted.unwrap_or((100, false)));
        }
        let input = rect(field.min.x - 1., field.min.y - 1., 110., 32.);
        let (typing, done) = typed(ui, v, "width", input, &mut state.width, t("Size"), &mut state.editing[0]);
        if typing {
            ui.painter().stroke(field, *radius::BASE, 1., *INPUT_LINE);
        }
        if done {
            state.accepted = Some(width(&state.width));
        }
        v.mark(ui, "embed-width", field);
        let help = t("When set to 100%, the player width will automatically expand to fit mobile and desktop layouts.");
        let r = widgets::icon_button(ui, v, "help", vec2(field.max.x - 20., y), Icon::Help, 16., false, true, help);
        v.mark(ui, "embed-help", r.rect);
    }

    let place = rect(left, area.min.y + 141., 600., state.preview);
    v.mark(ui, "embed-preview", place);
    let (height, _) = state.sizes(video);
    let across = match state.accepted {
        _ if video => 624.,
        Some((n, true)) => n as f32,
        Some((n, false)) => 6. * n as f32,
        None => 600.,
    }
    .min(600.);
    let color = if state.dark { dark } else { color.unwrap_or(dark) };
    ui.in_rect("preview", place, |ui| {
        ui.spacing = 0.;
        let height = height as f32;
        let tall = height > place.height();
        let room = place.width() - if tall { widgets::CLASSIC_BAR } else { 0. };
        let bar = ui.make_id("bar");
        ScrollArea::new().id("embed-preview").bars(false).show(ui, |ui| {
            let row = ui.allocate(vec2(place.width(), height.max(place.height())));
            let row = rect(row.min.x, row.min.y, room, row.height());
            let card = Rect::from_center_size(row.center(), vec2(across * room / 600., height));
            match &face {
                Some(face) => preview(ui, v, card, face, kind, color),
                None => widgets::eyes(ui, place.center()),
            }
        });
        if tall && face.is_some() {
            use rust_glass::widgets::scroll::{pull_to, restore_scroll_offset, scroll_position};
            let old = scroll_position(ui, "embed-preview").y;
            let mut top = old;
            let by = widgets::classic_scrollbar(ui, bar, place, height, &mut top);
            if let Some(by) = by {
                pull_to(ui, "embed-preview", vec2(0., top + by));
            } else if top != old {
                restore_scroll_offset(ui, "embed-preview", vec2(0., top));
            }
        }
    });

    terms(ui, v, vec2(left, place.max.y + 24.));

    let y = area.max.y - 48.;
    let center = |ui: &mut Ui, v: &View, x: f32, text: &str| {
        let text = v.text(ui, text, Text::Small);
        ui.painter().text(vec2(x, y - text.size.y / 2.), &text, DARK.subdued);
        text.size.x
    };
    if matches!(kind, UriKind::Episode | UriKind::Show) {
        if widgets::labeled_checkbox(ui, v, "start-at", vec2(left + 8., y), state.timed, t("Start at")) {
            state.timed = !state.timed;
        }
        let x = left + 24. + center(ui, v, left + 24., t("Start at")) + 4.;
        if !state.editing[1] {
            state.start = state.seconds.map_or("-:--".into(), |s| clock(s * 1000));
        }
        let field = rect(x, y - 16., 80., 32.);
        let enabled = std::mem::replace(&mut ui.enabled, state.timed);
        let opacity = ui.opacity;
        if !state.timed {
            ui.opacity *= DISABLED;
        }
        let input = rect(x - 14., y - 16., 100., 32.);
        let (_, done) = typed(ui, v, "start", input, &mut state.start, t("Start at"), &mut state.editing[1]);
        let line = v.text(ui, &state.start, Text::Small).size.x;
        ui.painter().fill(rect(x, y + 8., line, 1.), 0., DARK.subdued);
        (ui.enabled, ui.opacity) = (enabled, opacity);
        v.mark(ui, "embed-start", field);
        if done {
            state.seconds = moment(&state.start);
        }
    }
    let copied = state.copied_until > ui.ctx.time;
    let label = t(if copied { "Copied!" } else { "Copy" });
    let button = v.text(ui, label, Text::SmallBold).size.x + 32.;
    let at = vec2(area.max.x - 32. - button, y - 16.);
    let r = widgets::button(ui, v, "copy", at, label, widgets::Fill::Green, widgets::Size::Small);
    v.mark(ui, "Copy", r.rect);
    if r.clicked {
        state.write_code(uri, video);
        ui.ctx.copy_text(state.code.as_str());
        state.copied_until = ui.ctx.time + motion::EMBED_COPIED;
    }
    if copied {
        ui.ctx.request_repaint_after(std::time::Duration::from_secs_f64(state.copied_until - ui.ctx.time));
    }
    let text = v.text(ui, t("Show code"), Text::Small).size.x;
    let x = at.x - 16. - text;
    center(ui, v, x, t("Show code"));
    if widgets::labeled_checkbox(ui, v, "show-code", vec2(x - 16., y), state.show_code, t("Show code")) {
        state.show_code = !state.show_code;
        ui.ctx.request_repaint();
    }
}

/// A line of subdued text without a box. Returns whether it is being edited, and whether that has just ended.
fn typed(
    ui: &mut Ui,
    v: &View,
    id: &'static str,
    area: Rect,
    text: &mut String,
    label: &str,
    editing: &mut bool,
) -> (bool, bool) {
    let enter = *editing && ui.ctx.input.take_key(Key::Enter);
    let opacity = ui.opacity;
    ui.opacity *= 0.66;
    let r = ui.in_rect(id, area, |ui| {
        let theme = &mut ui.ctx.theme;
        let old = (theme.body_size, theme.control_height, theme.focus_ring, theme.accent);
        (theme.body_size, theme.control_height) = (Text::Small.size(v.narrow), area.height());
        (theme.focus_ring, theme.accent) = (false, DARK.text);
        let r = ui.add(TextEdit::new(text).plain().width(area.width()));
        let theme = &mut ui.ctx.theme;
        (theme.body_size, theme.control_height, theme.focus_ring, theme.accent) = old;
        r
    });
    ui.opacity = opacity;
    if let Some(node) = ui.ctx.access_edit(r.id) {
        node.label = label.into();
    }
    if enter {
        ui.ctx.set_focus(None);
    }
    let now = r.focused && !enter;
    let done = std::mem::replace(editing, now) && !now;
    if done {
        ui.ctx.request_repaint();
    }
    (now, done)
}

fn terms(ui: &mut Ui, v: &mut View, at: Vec2) {
    let style = |bold: bool| {
        let style = TextStyle::new(12.8).line_height(17.);
        if bold {
            style.weight(rust_glass::text::Weight::Bold)
        } else {
            style
        }
    };
    let links = [t("Spotify's Developer Terms"), t("Spotify Platform Rules")];
    let mut pen = at;
    let mut hits: [Vec<Rect>; 2] = Default::default();
    let mut words = Vec::new();
    let space = ui.layout_text("a b", &style(false)).size.x - ui.layout_text("ab", &style(false)).size.x;
    for part in parts("By embedding a Spotify player on your site, you are agreeing to {0} and {1}") {
        let (text, link) = match part {
            Part::Gap(link) => (links[link.min(1)], Some(link.min(1))),
            Part::Words(text) => (text, None),
        };
        let (mut start, mut from, mut at_byte) = (pen.x, 0, 0);
        for word in pieces(text) {
            let layout = ui.layout_text(word.trim_end(), &style(link.is_some()));
            let width = layout.size.x;
            // The letters of the line keep their distances across the spaces.
            at_byte += word.len();
            let end = at_byte - (word.len() - word.trim_end().len());
            pen.x = start + ui.layout_text(&text[from..end], &style(link.is_some())).size.x - width;
            if pen.x + width > at.x + 600. {
                pen = vec2(at.x, pen.y + 17.);
                (start, from) = (at.x, at_byte - word.len());
            }
            if let Some(i) = link {
                hits[i].push(rect(pen.x, pen.y, width, 17.));
            }
            words.push((pen, layout, link));
            pen.x += width + if word.ends_with(' ') { space } else { 0. };
        }
    }
    let mut over = [false; 2];
    for (i, areas) in hits.iter().enumerate() {
        for (n, &area) in areas.iter().enumerate() {
            let id = ui.make_id(("terms", i, n));
            if n == 0 {
                ui.focusable(id);
                if let Some(node) = ui.access(id, rust_glass::accessibility::Role::Link, area) {
                    node.label(links[i]);
                }
                v.mark(ui, links[i], area);
            }
            let r = ui.interact(id, area, Sense::Click);
            if r.hovered {
                over[i] = true;
                ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
            }
            if ui.ctx.shows_focus(id) {
                ui.painter().stroke(area.expand(2.), 2., 2., DARK.text);
            }
            if r.clicked {
                v.act(Action::OpenUrl(TERMS[i].into()));
            }
        }
    }
    for (at, layout, link) in words {
        ui.painter().text(at, &layout, if link.is_some() { DARK.text } else { DARK.icon_subdued });
        if link.is_some_and(|i| over[i]) {
            ui.painter().fill(rect(at.x, at.y + 14., layout.size.x + space, 1.), 0., DARK.text);
        }
    }
}

/// A picture of the player, painted from what the client knows. The page of the real one is not loaded.
fn preview(ui: &mut Ui, v: &mut View, card: Rect, face: &Face, kind: UriKind, color: Color) {
    // The card keeps its colors on every page that it is put on.
    let _card = crate::theme::enter(crate::theme::Region::Media);
    ui.painter().fill(card, 12., color);
    let tall = card.height() > 200.;
    let pad = if tall { 40. } else { 16. };
    let side = (card.height() - 2. * pad).min((card.width() - 2. * pad) * 0.55);
    let cover = rect(card.min.x + pad, card.center().y - side / 2., side, side);
    if tall {
        ui.painter().shadow(cover.translate(vec2(0., 8.)), 8., 24., *MENU_SHADOW);
    }
    let shape = if kind == UriKind::Artist { widgets::Shape::Round } else { widgets::Shape::Square(*radius::PANEL) };
    widgets::picture(ui, v, cover, &face.images, kind, shape);
    let left = cover.max.x + 24.;
    let right = card.max.x - pad;
    if right - left < 80. {
        return;
    }
    let mut y = card.min.y + if tall { 114. } else { 24. };
    // Nothing moves here, so what is too long ends with dots.
    let name = v.fit(ui, &face.name, Text::TitleSmall, right - left);
    ui.painter().text(vec2(left, y), &name, DARK.text);
    y += 38.;
    let mut x = left;
    let ink = DARK.text.alpha(0.7);
    for badge in [(kind == UriKind::Track).then(|| t("Preview")), face.explicit.then_some("E")].into_iter().flatten() {
        let text = v.text(ui, badge, Text::TinyBold);
        let area = rect(x, y + 3., (text.size.x + 6.).max(15.), 16.);
        ui.painter().fill(area, 2., *EDITOR);
        ui.painter().text_centered(area, &text, DARK.text, 1.);
        x += area.width() + 4.;
    }
    if !face.by.is_empty() {
        let by = v.fit(ui, &face.by, Text::Body, right - x);
        ui.painter().text(vec2(x, y), &by, ink);
    }
    if tall {
        y += 46.;
        ui.painter().icon(vec2(left + 12., y), 24., Icon::PlusCircle, DARK.text);
        v.write(ui, vec2(left + 36., y - 10.), t("Save on Spotify"), Text::SmallBold, DARK.text);
    }
    let play = card.max - vec2(if tall { 66. } else { 40. }, if tall { 64. } else { 40. });
    let across = if tall { 44. } else { 36. };
    ui.painter().fill(Rect::from_center_size(play, Vec2::splat(across)), across / 2., DARK.text);
    ui.painter().icon(play, across * 0.55, Icon::Play, color);
    ui.painter().icon(play + vec2(-54., 3.), 20., Icon::More, DARK.text);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_width_ends_in_the_allowed_range() {
        for (text, to) in
            [("100%", "100%"), ("20", "40%"), ("300px", "300px"), ("9000px", "600px"), ("12px", "280px"), ("x", "100%")]
        {
            assert_eq!(shown(width(text)), to, "{text}");
        }
    }

    #[test]
    fn a_start_time_is_read_like_a_clock() {
        for (text, to) in
            [("1:05", Some(65)), ("90", Some(90)), ("1:00:01", Some(3601)), ("a", None), ("1:2:3:4", None)]
        {
            assert_eq!(moment(text), to, "{text}");
        }
    }

    #[test]
    fn the_code_names_only_what_was_chosen() {
        let uri = Uri::parse("spotify:track:aaaaaaaaaaaaaaaaaaaaaa").unwrap();
        let mut e = Embed::default();
        e.write_code(&uri, false);
        assert!(e
            .code
            .contains(r#"/embed/track/aaaaaaaaaaaaaaaaaaaaaa?utm_source=generator" width="100%" height="352""#));
        (e.dark, e.compact, e.timed, e.seconds) = (true, true, true, Some(65));
        e.accepted = Some((320, true));
        e.write_code(&uri, false);
        assert!(e.code.contains(r#"generator&theme=0&t=65" width="320" height="152""#), "{}", e.code);
        e.write_code(&uri, true);
        assert!(e.code.contains(r#"/video?utm_source"#) && e.code.contains(r#"width="496" height="279""#));
    }
}
