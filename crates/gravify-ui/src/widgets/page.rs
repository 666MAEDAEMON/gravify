//! What all pages have in common: they scroll, remember where they were, have a colored top and a bar that appears, and
//! can be on their way or have failed.

use super::{failed, feedback, play_button, Shape};
use crate::motion::{fade, transition, Curve, ARRIVE_MS, IMAGE_MS};
use crate::theme::{self, radius, space, Text, DARK, LIKED};
use crate::view::{Scroll, View};
use gravify_model::{HeaderColors, ImageSet, RgbColor, Uri, UriKind};
use gravify_state::{Action, Known, Query};
use rust_glass::prelude::*;
use rust_glass::widgets::scroll::{pull_to, restore_scroll_offset, scroll_position};

/// The bar over the page, 64 high. Its ground comes in while the header scrolls, its content once the header is gone.
#[derive(Default)]
pub struct TopBar<'a> {
    pub title: &'a str,
    /// Draws a play button in front of the title: is it playing, and what a click does.
    pub play: Option<(bool, Action)>,
    pub color: Option<RgbColor>,
    pub shades: Option<HeaderColors>,
    /// Scroll position at which the header has left the page.
    pub from: f32,
    /// What the title stands for. It has the menu of that and can be dragged.
    pub about: Option<&'a Uri>,
}

pub const TOP_BAR: f32 = 64.0;

pub(crate) fn solid(c: RgbColor) -> Color {
    Color::rgb(f32::from(c.r) / 255.0, f32::from(c.g) / 255.0, f32::from(c.b) / 255.0)
}

/// A color of a cover as a ground for text.
fn ground(c: RgbColor) -> Color {
    theme::tinted(solid(c))
}

/// The scrolling body of a page. Everything in `f` is laid out from top to bottom over the whole width.
pub fn scroll_page(ui: &mut Ui, v: &mut View, bar: TopBar, f: impl FnOnce(&mut Ui, &mut View)) {
    let area = ui.available();
    let key = ui.make_id(v.app.page().route.scroll_key());
    ui.in_rect(key, area, |ui| {
        ui.spacing = 0.0;
        if std::mem::take(&mut v.local.shell.scroll_home) && v.app.page().route == gravify_state::Route::Home {
            v.local.scroll_to = None;
            rust_glass::widgets::scroll::scroll_to(ui, "page", Vec2::ZERO);
        } else if let Some(top) = v.local.scroll_to.take() {
            restore_scroll_offset(ui, "page", vec2(0.0, top));
        } else if let Some(by) = v.local.scroll_by.take() {
            let top = scroll_position(ui, "page").y;
            rust_glass::widgets::scroll::scroll_to(ui, "page", vec2(0.0, (top + by).max(0.0)));
        }
        if let Some(top) = v.local.pull_to.take() {
            pull_to(ui, "page", vec2(0.0, top));
        }
        let before = scroll_position(ui, "page").y;
        // Where the page stands in this frame. After a jump `App::scroll_top` is still the place before it.
        v.scroll.top = before;
        let content = ScrollArea::new().id("page").show(ui, |ui| {
            let start = ui.next_pos().y;
            f(ui, v);
            ui.next_pos().y - start
        });
        let now = scroll_position(ui, "page").y;
        v.scroll = Scroll { top: now, content, view: area.height() };
        if now != before {
            v.act(Action::Scrolled);
        }
        if bar.from > 0.0 {
            top_bar(ui, v, &bar, area, now);
        }
        if bar.from > 0.0 || !bar.title.is_empty() {
            v.mark(ui, "topbar", rect(area.min.x, area.min.y, area.width(), TOP_BAR));
        }
    });
}

/// How much black lies over the plain color of a page in its top bar.
const BAR_SHADE: f32 = 0.6;

/// How much of the bar's ground covers the page. A page without a color of its own has it sooner.
fn bar_ground(colored: bool, scrolled: f32) -> f32 {
    let (start, end) = if colored { (76., 186.) } else { (0., TOP_BAR) };
    ((scrolled - start) / (end - start)).clamp(0., 1.)
}

fn top_bar(ui: &mut Ui, v: &mut View, bar: &TopBar, area: Rect, scrolled: f32) {
    let covers = bar_ground(bar.shades.is_some() || bar.color.is_some(), scrolled);
    let id = ui.make_id("top bar");
    let covers = transition(ui.ctx, id.with("ground"), covers, 400., Curve::EASE_OUT);
    let shown = fade(ui.ctx, id.with("content"), scrolled >= bar.from, 500., Curve::EASE);
    if covers <= 0. && shown <= 0. {
        return;
    }
    let place = rect(area.min.x, area.min.y, area.width(), TOP_BAR);
    let ground = match (bar.shades, bar.color) {
        (Some(shades), _) => ground(shades.bottom),
        (None, color) => color.map_or(DARK.highlight, ground).lerp(*theme::SHADE, BAR_SHADE),
    };
    ui.painter().fill(place, 0.0, ground.alpha(covers));
    if shown <= 0. {
        return;
    }
    let mut x = place.min.x + 16.;
    if let Some((playing, action)) = &bar.play {
        let old = ui.opacity;
        ui.opacity *= shown;
        let r = play_button(ui, v, "top bar play", vec2(x + 24.0, place.center().y), 48.0, *playing);
        ui.opacity = old;
        if r.clicked {
            v.act(action.clone());
        }
        x += 56.0;
    }
    let title = v.fit(ui, bar.title, Text::TitleSmall, place.max.x - x - 16.0);
    ui.painter().text(vec2(x, place.center().y - title.size.y / 2.0), &title, DARK.text.alpha(shown));
    if let Some(uri) = bar.about {
        let area = Rect::from_min_size(vec2(x, place.center().y - title.size.y / 2.), title.size);
        let r = ui.interact(ui.make_id("top bar title"), area, Sense::Drag);
        v.mark(ui, "topbar-title", area);
        v.menu_on(ui, &r, uri, bar.title, None);
        crate::menus::drag(ui, &r, || crate::menus::Subject::one(uri, bar.title, None));
    }
}

/// The top of a playlist, album, show or profile.
pub struct Header<'a> {
    pub images: &'a ImageSet,
    pub kind: UriKind,
    pub color: Option<RgbColor>,
    /// Takes the place of `color` once it is there.
    pub shades: Option<HeaderColors>,
    /// Above the title: "Public Playlist", "Album", "Profile".
    pub over: &'a str,
    pub title: &'a str,
    pub description: Option<&'a str>,
}

/// Cover side and height of the standard entity header, in logical pixels.
pub fn header_size(width: f32, window_height: f32) -> (f32, f32) {
    let t = ((width - 600.) / 424.).clamp(0., 1.);
    let cover = 128. + t * 104.;
    let min = 186. + 90. * t;
    let height = (window_height * 0.3).clamp(min, 186. + 150. * t);
    (cover, height)
}

/// The palette of a header picture. Album and artist answers bring theirs, for the others it is asked for.
pub(crate) fn shades(v: &mut View, images: &ImageSet) -> Option<HeaderColors> {
    let largest = images.sources.iter().max_by_key(|image| image.width.or(image.height))?;
    if !largest.url.contains("://") {
        return None;
    }
    v.act(Action::Want(Query::Shades(largest.url.clone())));
    v.app.store.shades.view(&largest.url).ready().copied().flatten()
}

/// The color of a profile's header: the one that stands for the portrait, gray without one.
pub(crate) fn tint(v: &mut View, images: &ImageSet) -> Option<gravify_model::RgbColor> {
    let gray = gravify_model::RgbColor { r: 0x53, g: 0x53, b: 0x53 };
    let largest = images.sources.iter().max_by_key(|image| image.width.or(image.height));
    let Some(largest) = largest.filter(|image| image.url.contains("://")) else {
        return Some(gray);
    };
    v.act(Action::Want(Query::Tint(largest.url.clone())));
    Some(v.app.store.tints.view(&largest.url).ready().copied().flatten().unwrap_or(gray))
}

pub(crate) fn backdrop(ui: &mut Ui, v: &mut View, area: Rect, color: Color, shades: Option<HeaderColors>) {
    match shades {
        Some(s) => ui.painter().gradient(area, 0., ground(s.top), ground(s.bottom), vec2(0., 1.)),
        None => {
            ui.painter().fill(area, 0., theme::tinted(color));
            grain(ui, v, area);
            ui.painter().gradient(area, 0., Color::TRANSPARENT, theme::SHADE.alpha(0.5), vec2(0., 1.));
        }
    }
    glow(ui, v, area, color, shades);
}

/// The color goes on below a header, darker and fading into the page.
pub(crate) fn glow(ui: &mut Ui, v: &mut View, area: Rect, color: Color, shades: Option<HeaderColors>) {
    let below = |reach| rect(area.min.x, area.max.y, area.width(), reach);
    if let Some(s) = shades {
        let start = DARK.base.lerp(ground(s.bottom), 0.7);
        let end = if theme::clear() > 0. { start.alpha(0.) } else { DARK.base };
        return ui.painter().gradient(below(174.), 0., start, end, vec2(0., 1.));
    }
    fall(ui, v, below(232.), color);
}

/// A plain color that is dark at the top of `area` and gone at its bottom.
pub(crate) fn fall(ui: &mut Ui, v: &mut View, area: Rect, color: Color) {
    let color = theme::tinted(color);
    if theme::clear() > 0. {
        // The panel below is not one color, so the end has to be nothing instead of the color of the panel.
        let start = color.lerp(*theme::SHADE, 0.6);
        return ui.painter().gradient(area, 0., start, start.alpha(0.), vec2(0., 1.));
    }
    // The color ends a little earlier than what covers it. On a page that is drawn smaller their common edge would lie
    // between two pixels and show as a line.
    let under = rect(area.min.x, area.min.y, area.width(), area.height() - 1.);
    ui.painter().fill(under, 0., color);
    grain(ui, v, under);
    ui.painter().gradient(area, 0., theme::SHADE.alpha(0.6), DARK.base, vec2(0., 1.));
}

/// The texture on a plain color. It goes below the gradient of that color.
fn grain(ui: &mut Ui, v: &mut View, area: Rect) {
    if !area.intersects(&ui.clip) {
        return;
    }
    let tile = *v.pictures.header_grain.get_or_insert_with(|| ui.ctx.add_image(300, 300, theme::grain()));
    let clip = ui.clip;
    ui.clip = clip.intersect(area);
    for row in 0..(area.height() / 300.).ceil() as usize {
        for col in 0..(area.width() / 300.).ceil() as usize {
            let at = area.min + vec2(col as f32, row as f32) * 300.;
            ui.painter().image(
                Rect::from_min_size(at, Vec2::splat(300.)),
                0.,
                tile,
                rect(0., 0., 1., 1.),
                Color::WHITE,
            );
        }
    }
    ui.clip = clip;
}

pub(crate) fn title(
    ui: &mut Ui,
    text: &str,
    room: f32,
    height: f32,
    steps: &[f32],
) -> (f32, std::rc::Rc<rust_glass::text::TextLayout>) {
    for &size in steps {
        let layout = ui.layout_text(text, &theme::entity_font(size));
        if layout.size.x <= room {
            return (size, layout);
        }
    }
    let size = *steps.last().unwrap();
    let form = theme::entity_font(size);
    let line = form.line_height.unwrap_or_default();
    let lines = (height / line).floor().clamp(1., 3.) as usize;
    let room = balanced(ui, text, &form, room, lines as f32 * line);
    (size, ui.layout_text(text, &form.clamp_lines(room, lines)))
}

/// The least width at which `text` needs no more lines than at `room`, so that the lines come out about equally long.
/// A text that is higher than `height` is cut and keeps the whole width.
fn balanced(ui: &mut Ui, text: &str, form: &rust_glass::text::TextStyle, room: f32, height: f32) -> f32 {
    let mut tall = |width: f32| ui.layout_text(text, &form.wrap(width)).size.y;
    let full = tall(room);
    if full > height + 0.5 {
        return room;
    }
    let (mut least, mut most) = (0., room);
    while most - least > 1. {
        let middle = (least + most) / 2.;
        if tall(middle) > full + 0.5 {
            least = middle;
        } else {
            most = middle;
        }
    }
    most.ceil().min(room)
}

/// What differs between the headers of the pages.
#[derive(Clone, Copy)]
struct Look<'a> {
    /// Height of the metadata line at the bottom.
    meta: f32,
    verified: bool,
    /// The artwork fills the header instead of standing on the left.
    wide: bool,
    /// A 16:9 picture that takes the place of the color.
    behind: Option<&'a ImageSet>,
}

/// The creator portrait also determines the height of the metadata line.
pub(crate) fn metadata_size(width: f32) -> f32 {
    if width >= 900. {
        24.
    } else {
        20.
    }
}

/// Draws cover and title on the color of the page. The callback draws the metadata under the title.
pub fn header(ui: &mut Ui, v: &mut View, h: &Header, line: impl FnOnce(&mut Ui, &mut View, Vec2, f32)) -> Rect {
    header_rows(ui, v, h, false, false, line)
}

pub(crate) fn header_rows(
    ui: &mut Ui,
    v: &mut View,
    h: &Header,
    wrap: bool,
    wide: bool,
    line: impl FnOnce(&mut Ui, &mut View, Vec2, f32),
) -> Rect {
    let meta = metadata_size(ui.available_width()) + if wrap { 20. } else { 0. };
    let (cover, _, by) = parts(ui, v, h, Look { meta, verified: false, wide, behind: None });
    let _picture = wide.then(|| theme::enter(theme::Region::Media));
    line(ui, v, by.min, by.width());
    cover
}

/// Interactive headers need hit areas for the actual adaptive title and the artwork.
pub(crate) fn header_parts(
    ui: &mut Ui,
    v: &mut View,
    h: &Header,
    meta: f32,
    verified: bool,
    behind: Option<&ImageSet>,
) -> (Rect, Rect, Rect) {
    parts(ui, v, h, Look { meta, verified, wide: false, behind: behind.filter(|images| !images.is_empty()) })
}

/// A picture behind the header, two fifths of the window high and cut off where the header ends. It is a tenth larger
/// than its place and shrinks to it while the page scrolls.
fn picture_behind(ui: &mut Ui, v: &mut View, area: Rect, images: &ImageSet) {
    let place = vec2(area.width(), (ui.ctx.screen.height() * 0.4).max(area.height()));
    let grown = 1. + 0.1 * (1. - (v.scroll.top / area.height() / 0.8).clamp(0., 1.));
    let whole = place * 1.1;
    let (_, image) = v.pictures.artwork(
        ui.ctx,
        vec2(whole.x.max(whole.y * 16. / 9.), whole.y.max(whole.x * 9. / 16.)),
        images,
        None,
    );
    let seen = fade(ui.ctx, ui.make_id("behind"), image.is_some(), IMAGE_MS, Curve::EASE_OUT);
    let Some(image) = image else {
        return;
    };
    let clip = ui.clip;
    ui.clip = clip.intersect(area);
    let shown = vec2(place.x.max(place.y * 16. / 9.), place.y.max(place.x * 9. / 16.)) * grown;
    let top = area.min.y + place.y / 2. - place.y * grown / 2.;
    let at = vec2(area.center().x - shown.x / 2., top - (shown.y - place.y * grown) * 0.15);
    let all = rect(0., 0., 1., 1.);
    ui.painter().image(Rect::from_min_size(at, shown), 0., image, all, Color::WHITE.alpha(seen));
    let shade = rect(area.min.x, area.min.y, place.x, place.y);
    ui.painter().gradient(shade, 0., Color::BLACK.alpha(0.), Color::BLACK.alpha(0.6 * seen), vec2(0., 1.));
    ui.clip = clip;
}

fn parts(ui: &mut Ui, v: &mut View, h: &Header, look: Look) -> (Rect, Rect, Rect) {
    let width = ui.available_width();
    let screen = ui.ctx.screen.height();
    let (cover, height) = if look.wide { (0., screen * 0.4) } else { header_size(width, screen) };
    let side = space::content(width);
    let area = ui.allocate(vec2(width, height));
    // What was known before the page was loaded stands still, and the rest appears around it.
    let arriving = v.arriving;
    let mut color = h.color.map_or(DARK.line, solid);
    if arriving < 1. {
        let before = v.local.turn.known.as_ref().and_then(|k| k.color).map_or(DARK.line, solid);
        color = before.lerp(color, arriving);
    }
    // The palette mostly comes later than the page.
    let shaded = fade(ui.ctx, Id::new(("header-shades", h.title)), h.shades.is_some(), ARRIVE_MS, Curve::EASE_OUT);
    if h.shades.is_none() || shaded < 1. {
        backdrop(ui, v, area, color, None);
    }
    if h.shades.is_some() {
        let before = ui.opacity;
        ui.opacity *= shaded;
        backdrop(ui, v, area, color, h.shades);
        ui.opacity = before;
    }
    if let Some(images) = look.behind {
        picture_behind(ui, v, area, images);
    }

    let _picture = (look.wide || look.behind.is_some()).then(|| theme::enter(theme::Region::Media));
    let place = if look.wide {
        let color = h.color.map_or(DARK.line, solid);
        super::picture::header_picture(ui, v, area, h.images, h.shades.map_or(color, |s| solid(s.bottom)));
        rect(area.min.x, area.max.y - side, 0., 0.)
    } else {
        let place = rect(area.min.x + side, area.max.y - side - cover, cover, cover);
        let round = matches!(h.kind, UriKind::Artist | UriKind::User | UriKind::Author);
        let radius = if round { cover / 2. } else { *radius::BASE };
        // The shader takes the distance to the edge, which makes corners twice as dark as a blurred box has them.
        // With this radius a corner has a quarter of the shadow, like in the desktop client.
        let soft = radius.max(48.);
        let mark = ui.ctx.paint_mark();
        ui.painter().shadow(place.translate(vec2(0., 4.)), soft, 60., *theme::HERO_SHADOW);
        if h.kind == UriKind::Collection && h.color == Some(LIKED) {
            super::liked_cover(ui, place, rust_glass::Corner::Circular(radius));
        } else {
            super::picture_tinted(
                ui,
                v,
                place,
                h.images,
                h.color,
                h.kind,
                if round { Shape::Round } else { Shape::Square(radius) },
            );
        }
        v.local.flight.head(ui, place, &mark);
        v.mark(ui, if h.kind == UriKind::User { "user-image" } else { "entity-image" }, place);
        place
    };
    v.mark(ui, "entity-header", area);
    let x = place.max.x + side;
    let room = (area.max.x - side - x).max(1.);
    let mut y = place.max.y - look.meta;
    let by = rect(x, y, room, look.meta);
    if !matches!(h.kind, UriKind::Show | UriKind::Author | UriKind::Audiobook) {
        y -= 8.;
    }
    if look.wide && h.description.is_none_or(str::is_empty) {
        y -= 20.;
    }
    if let Some(text) = h.description.filter(|d| !d.is_empty()) {
        let text = v.fit(ui, text, Text::Small, room);
        y -= text.size.y;
        let ink = if look.wide { DARK.text } else { DARK.subdued };
        ui.painter().text(vec2(x, y), &text, ink.fade(arriving));
    }
    let steps = theme::entity_steps(width < 640. && h.kind != UriKind::User);
    let (size, title) = title(ui, h.title, (room - 4.).max(1.), y - area.min.y - 20., steps);
    y -= title.size.y;
    let mut ink = DARK.text;
    match &v.local.turn.title {
        // Only now it is known how much room the title has. It moves to its place, or one size goes over into the other.
        Some((old, layout)) if arriving < 1. && layout.font_size == title.font_size => {
            let scale = ui.ctx.pixels_per_point;
            y += ((area.min.y + old - y) * (1. - arriving) * scale).round() / scale;
        }
        Some((old, layout)) if arriving < 1. => {
            ui.painter().text(vec2(x, area.min.y + old), layout, ink.fade(1. - arriving));
            ink = ink.fade(arriving);
        }
        _ => v.local.turn.title = Some((y - area.min.y, title.clone())),
    }
    ui.painter().text(vec2(x, y), &title, ink);
    let heading = rect(x, y, (room - 4.).max(1.), title.size.y);
    v.mark(ui, "h1", heading);
    v.mark_sized("h1", h.title, size, DARK.text);
    v.mark(ui, "entityTitle", heading.expand(2.));
    v.mark_sized("entityTitle", h.title, size, DARK.text);
    let over = v.fit(ui, h.over, Text::Small, room);
    let mut at = vec2(x, y - over.size.y);
    ui.opacity *= arriving;
    if look.verified {
        ui.painter().icon(at + Vec2::splat(10.), 20., crate::Icon::Verified, DARK.text);
        at.x += 24.;
    }
    ui.painter().text(at, &over, DARK.text);
    v.mark(ui, "entity-pretitle", Rect::from_min_size(at, over.size));
    v.mark_label("entity-pretitle", h.over, Text::Small, DARK.text);
    (place, rect(x, y, room, title.size.y), by)
}

/// Asks for `query` and draws what the store has for it: the page itself, that it is loading, or that it failed.
pub fn view<T>(
    ui: &mut Ui,
    v: &mut View,
    query: Query,
    stored: gravify_state::View<T>,
    f: impl FnOnce(&mut Ui, &mut View, &T),
) {
    let there = !matches!(stored, gravify_state::View::Waiting);
    let seen = fade(ui.ctx, Id::new(("arrived", &query)), there, ARRIVE_MS, Curve::EASE_OUT);
    let head = known(v, &query);
    if !there {
        if let Some(head) = &head {
            announce(ui, v, head);
        }
        feedback::waiting(ui, v, &query);
    }
    v.act(Action::Want(query));
    match stored {
        gravify_state::View::Ready(it) if head.is_some() => {
            v.arriving = seen;
            f(ui, v, it);
            v.arriving = 1.;
        }
        gravify_state::View::Ready(it) => {
            let before = ui.opacity;
            ui.opacity *= seen;
            f(ui, v, it);
            ui.opacity = before;
        }
        gravify_state::View::Waiting => {}
        gravify_state::View::Failed(why) => failed(ui, v, &why),
    }
}

/// Name, cover and color of the page `query` loads, when something that is loaded already mentions it.
fn known(v: &View, query: &Query) -> Option<(UriKind, Known)> {
    let kind = match query {
        Query::Playlist(..) => UriKind::Playlist,
        Query::Album(..) => UriKind::Album,
        Query::Show(..) => UriKind::Show,
        Query::Artist(_) => UriKind::Artist,
        Query::LikedSongs(_) => UriKind::Collection,
        Query::Concerts(gravify_state::concerts::Ask::Concert(_)) => UriKind::Other,
        _ => return None,
    };
    Some((kind, v.local.turn.known.clone()?))
}

/// The header of a page that is still being loaded.
fn announce(ui: &mut Ui, v: &mut View, (kind, known): &(UriKind, Known)) {
    if *kind == UriKind::Artist {
        return crate::pages::announce_artist(ui, v, &known.name);
    }
    if *kind == UriKind::Other {
        return crate::pages::announce_concert(ui, v, &known.name);
    }
    // An album brings its palette. For the others it is asked for now, so it is there with the page.
    let shades = matches!(kind, UriKind::Playlist | UriKind::Show).then(|| shades(v, &known.images)).flatten();
    let head = Header {
        images: &known.images,
        kind: *kind,
        color: known.color,
        shades,
        over: "",
        title: &known.name,
        description: None,
    };
    header(ui, v, &head, |_, _, _, _| {});
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_of_two_lines_is_balanced_and_a_cut_one_is_not() {
        let mut ctx = Context::new();
        let mut ui = Ui::new(&mut ctx, 0, Id::new("title"), rect(0., 0., 800., 600.));
        let form = theme::entity_font(32.);
        let text = "Improve Fascia for Health, Mobility & Pain Relief";
        let one = ui.layout_text(text, &form).size;
        let room = one.x * 0.9;
        let lines = |ui: &mut Ui, width: f32| ui.layout_text(text, &form.wrap(width)).size;
        assert_eq!(lines(&mut ui, room).y, one.y * 2.);
        let width = balanced(&mut ui, text, &form, room, one.y * 2.);
        assert!(width < room * 0.75, "{width} of {room}");
        assert_eq!(lines(&mut ui, width).y, one.y * 2.);
        assert_eq!(balanced(&mut ui, text, &form, one.x * 0.3, one.y), one.x * 0.3);
    }

    #[test]
    fn standard_headers_follow_the_panel_and_viewport() {
        assert_eq!(header_size(416., 600.), (128., 186.));
        assert_eq!(header_size(568., 900.), (128., 186.));
        assert_eq!(header_size(1048., 1080.), (232., 324.));
        assert_eq!(header_size(812., 900.), (180., 261.));
        assert_eq!(header_size(1280., 600.), (232., 276.));
        assert_eq!(header_size(1436., 1080.), (232., 324.));
    }
}
