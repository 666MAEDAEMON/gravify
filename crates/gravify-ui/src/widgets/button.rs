//! Everything that is clicked.

use super::grave::{self, Grave, BUTTON, RING};
use super::moves::{pose, Cues, Pose};
use crate::icons::Icon;
use crate::menus::{drag, Subject};
use crate::motion::{fade, Curve, CONTROL_MS, TOGGLE_MS};
use crate::theme::{
    Colors, Text, ACCENT, CHECK_RADIUS, DARK, DISABLED, EQ_LINE, GREEN, LIGHT, OVER_MEDIA, PRESSED, SWITCH, TINTED,
};
use crate::view::View;
use crate::words::t;
use gravify_model::Uri;
use gravify_state::Action;
use rust_glass::accessibility::Role;
use rust_glass::context::Cursor;
use rust_glass::prelude::*;
use rust_glass::text::TextLayout;
use std::hash::Hash;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fill {
    Green,
    Negative,
    White,
    Tinted,
    Outline,
    /// Only the text. It turns white under the pointer.
    Plain,
}

/// Height of a button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    Small,
    Medium,
    Large,
}

impl Size {
    pub fn height(self) -> f32 {
        match self {
            Size::Small => 32.0,
            Size::Medium => 48.0,
            Size::Large => 56.0,
        }
    }
}

pub(super) fn control_painter<'a>(ui: &'a mut Ui, r: &Response) -> rust_glass::Painter<'a> {
    let opacity = ui.opacity
        * if !ui.enabled {
            DISABLED
        } else if r.held {
            PRESSED
        } else {
            1.
        };
    let mut painter = ui.painter();
    painter.opacity = opacity;
    painter
}

pub(super) fn focus(ui: &mut Ui, r: &Response, area: Rect, radius: f32) {
    if ui.enabled && ui.ctx.shows_focus(r.id) {
        ui.painter().stroke(area.expand(3.), Corner::Circular(radius + 3.), 2., DARK.text);
    }
}

pub(super) fn sense(ui: &mut Ui, id: impl Hash, area: Rect, role: Role, label: &str) -> Response {
    let id = ui.make_id(id);
    if let Some(node) = ui.access(id, role, area) {
        node.label(label);
    }
    ui.focusable(id);
    let r = ui.interact(id, area, Sense::Click);
    if r.hovered {
        ui.ctx.cursor = Cursor::Pointer;
    } else if !ui.enabled && ui.pointer_in(area) {
        ui.ctx.cursor = Cursor::NotAllowed;
    }
    r
}

/// The size a control has now: a little larger under the pointer, smaller while pressed.
pub(crate) fn grown(ui: &mut Ui, r: &Response, area: Rect) -> Rect {
    let scale = crate::touch::give(ui.ctx, r.id, crate::touch::size(r));
    area.scale_from_center(scale, scale)
}

/// A button with a text, its top left at `at`.
pub fn button(ui: &mut Ui, v: &mut View, id: impl Hash, at: Vec2, label: &str, fill: Fill, size: Size) -> Response {
    let area = Rect::from_min_size(at, button_size(ui, v, label, fill, size));
    button_in(ui, v, id, area, label, fill, size)
}

pub(crate) fn button_size(ui: &mut Ui, v: &View, label: &str, fill: Fill, size: Size) -> Vec2 {
    let style = if size == Size::Small { Text::SmallBold } else { Text::BodyBold };
    let side = match (fill, size) {
        (Fill::Plain, _) => 0.0,
        // The line around it takes a point on each side.
        (Fill::Outline, Size::Small) => 17.0,
        (_, Size::Small) => 16.0,
        (_, _) => 32.0,
    };
    vec2(v.text(ui, label, style).size.x + 2.0 * side, size.height())
}

/// A button as wide as `area`, whatever its text needs.
pub(crate) fn button_in(
    ui: &mut Ui,
    v: &mut View,
    id: impl Hash,
    area: Rect,
    label: &str,
    fill: Fill,
    size: Size,
) -> Response {
    let text = v.text(ui, label, if size == Size::Small { Text::SmallBold } else { Text::BodyBold });
    let r = sense(ui, id, area, Role::Button, label);
    let shown = grown(ui, &r, area);
    let of = |c: Colors| match (r.held, r.hovered) {
        (true, _) => (c.press, c.text),
        (_, true) => (c.highlight, c.text),
        _ => (c.base, c.text),
    };
    let corner = Corner::Circular(shown.height() / 2.0);
    let color = match fill {
        Fill::Green => Some(of(*ACCENT)),
        Fill::Negative => Some(of(crate::theme::NEGATIVE)),
        Fill::White => Some(of(*LIGHT)),
        Fill::Tinted => Some(of(*TINTED)),
        Fill::Outline | Fill::Plain => None,
    };
    let foreground = match color {
        Some((back, ink)) => {
            control_painter(ui, &r).fill(shown, corner, back);
            ink
        }
        None if r.hovered || fill == Fill::Outline => DARK.text,
        None => DARK.subdued,
    };
    if fill == Fill::Outline {
        control_painter(ui, &r).stroke(shown, corner, 1.0, if r.hovered { DARK.text } else { DARK.icon_subdued });
    }
    let scale = shown.height() / area.height();
    control_painter(ui, &r).text_centered(shown, &text, foreground, scale);
    focus(ui, &r, shown, shown.height() / 2.);
    r
}

/// An icon without a background around `center`. `on` colors it green. `tip` is its name for the tooltip and for screen
/// readers.
#[allow(clippy::too_many_arguments)]
pub fn icon_button(
    ui: &mut Ui,
    v: &mut View,
    id: impl Hash,
    center: Vec2,
    icon: impl rust_glass::icon::IconSource,
    px: f32,
    on: bool,
    enabled: bool,
    tip: &str,
) -> Response {
    icon_button_in(ui, v, id, center, icon, px, on, enabled, tip, DARK.subdued)
}

/// An icon button with another colour at rest, such as white over a moving picture.
#[allow(clippy::too_many_arguments)]
pub(crate) fn icon_button_in(
    ui: &mut Ui,
    v: &mut View,
    id: impl Hash,
    center: Vec2,
    icon: impl rust_glass::icon::IconSource,
    px: f32,
    on: bool,
    enabled: bool,
    tip: &str,
    rest: Color,
) -> Response {
    let paint = |ui: &mut Ui, r: &Response, px, color| control_painter(ui, r).icon(center, px, icon, color);
    icon_button_with(ui, v, id, center, px, on, enabled, tip, rest, paint)
}

/// The sign to play on the shade over a cover, as a button by itself.
#[allow(clippy::too_many_arguments)]
pub(crate) fn art_play(
    ui: &mut Ui,
    v: &mut View,
    id: impl Hash,
    center: Vec2,
    icon: Icon,
    px: f32,
    enabled: bool,
    tip: &str,
) -> Response {
    let paint = |ui: &mut Ui, r: &Response, px, color| {
        let color = if crate::theme::is_original() { color } else { OVER_MEDIA.text };
        let sign = bare(ui.ctx, r.id, icon);
        paint_bare(&mut control_painter(ui, r), center, px, icon, sign, color)
    };
    icon_button_with(ui, v, id, center, px, false, enabled, tip, DARK.subdued, paint)
}

/// `paint` draws the icon in the size and the color that it has now.
#[allow(clippy::too_many_arguments)]
fn icon_button_with(
    ui: &mut Ui,
    v: &mut View,
    id: impl Hash,
    center: Vec2,
    px: f32,
    on: bool,
    enabled: bool,
    tip: &str,
    rest: Color,
    paint: impl FnOnce(&mut Ui, &Response, f32, Color),
) -> Response {
    let area = Rect::from_center_size(center, Vec2::splat((px + 16.0).max(32.0)));
    ui.add_enabled(enabled, |ui| {
        let r = sense(ui, id, area, Role::Button, tip);
        let shown = grown(ui, &r, area);
        let hover = fade(ui.ctx, r.id.with("ink"), r.hovered, CONTROL_MS, Curve::PRODUCTIVE);
        let color = if !ui.enabled {
            DARK.subdued
        } else if on {
            *GREEN
        } else {
            rest.lerp(DARK.text, hover)
        };
        paint(ui, &r, px * shown.width() / area.width(), color);
        focus(ui, &r, area, area.width() / 2.);
        if ui.enabled {
            // The button of a 24 px icon is higher than it is wide. Its tooltip keeps clear of that height.
            let height = if px == 24. { Size::Medium.height() } else { area.height() };
            v.tip(ui, &Response { rect: Rect::from_center_size(center, vec2(area.width(), height)), ..r }, tip);
        }
        r
    })
}

/// The round green button with a black triangle.
pub fn play_button(ui: &mut Ui, v: &mut View, id: impl Hash, center: Vec2, across: f32, playing: bool) -> Response {
    let area = Rect::from_center_size(center, Vec2::splat(across));
    let r = sense(ui, id, area, Role::Button, if playing { t("Pause") } else { t("Play") });
    let shown = grown(ui, &r, area);
    let back = match (r.held, r.hovered) {
        (true, _) => ACCENT.press,
        (_, true) => ACCENT.highlight,
        _ => ACCENT.base,
    };
    let sign = play_sign(ui.ctx, r.id, playing, r.hovered);
    paint_play(&mut control_painter(ui, &r), shown, sign_size(across), sign, back, ACCENT.text);
    focus_play(ui, &r, shown);
    v.mark(ui, "play-button", area);
    r
}

/// The play button of a book or chapter that is not included, green on top of a page and white in a row.
pub fn locked_button(ui: &mut Ui, v: &mut View, id: impl Hash, center: Vec2, across: f32, green: bool) -> Response {
    let area = Rect::from_center_size(center, Vec2::splat(across));
    let r = sense(ui, id, area, Role::Button, t("Unavailable"));
    let back = if green { ACCENT.base } else { LIGHT.base };
    let sign = Sign { icons: [(Icon::LockFilled, 1.), (Icon::Play, 0.)], pose: None };
    paint_play(&mut ui.painter(), area, sign_size(across), sign, back, ACCENT.text);
    focus_play(ui, &r, area);
    v.mark(ui, "locked", area);
    r
}

/// The white one at the end of a row.
pub fn white_play(ui: &mut Ui, v: &mut View, id: impl Hash, center: Vec2, across: f32, playing: bool) -> Response {
    let area = Rect::from_center_size(center, Vec2::splat(across));
    let r = sense(ui, id, area, Role::Button, if playing { t("Pause") } else { t("Play") });
    let shown = grown(ui, &r, area);
    let back = match (r.held, r.hovered) {
        (true, _) => LIGHT.press,
        (_, true) => LIGHT.highlight,
        _ => LIGHT.base,
    };
    let sign = play_sign(ui.ctx, r.id, playing, r.hovered);
    paint_play(&mut control_painter(ui, &r), shown, sign_size(across), sign, back, ACCENT.text);
    focus_play(ui, &r, shown);
    v.mark(ui, "play-button", area);
    r
}

/// What a play button shows now.
#[derive(Clone, Copy)]
pub(crate) struct Sign {
    /// Each with its size and opacity: one of them, or both while one turns into the other.
    icons: [(Icon, f32); 2],
    /// Grave has his own way from one to the other.
    pose: Option<Pose>,
}

/// He winks as long as the pointer `rests` on the bars of pause.
pub(crate) fn play_sign(ctx: &mut Context, id: Id, playing: bool, rests: bool) -> Sign {
    if crate::theme::grave().plays {
        return Sign { icons: at_once(playing), pose: Some(pose(ctx, id, playing, rests, None)) };
    }
    let pause = fade(ctx, id.with("sign"), playing, crate::motion::SIGN_MS, Curve::PRODUCTIVE);
    Sign { icons: [(Icon::Play, 1. - pause), (Icon::Pause, pause)], pose: None }
}

/// The one of the player, where he also looks where the songs go, smiles at a saved one and blinks now and then.
pub(crate) fn player_sign(ctx: &mut Context, id: Id, playing: bool, rests: bool, cues: &Cues) -> Sign {
    if !crate::theme::grave().plays {
        return play_sign(ctx, id, playing, rests);
    }
    Sign { icons: at_once(playing), pose: Some(pose(ctx, id, playing, rests, Some(cues))) }
}

fn at_once(playing: bool) -> [(Icon, f32); 2] {
    [(Icon::Play, f32::from(!playing)), (Icon::Pause, f32::from(playing))]
}

/// For the buttons that change their sign at once, until Grave takes their place.
pub(crate) fn play_sign_at_once(ctx: &mut Context, id: Id, playing: bool, rests: bool) -> Sign {
    if crate::theme::grave().plays {
        return play_sign(ctx, id, playing, rests);
    }
    Sign { icons: at_once(playing), pose: None }
}

fn sign_size(across: f32) -> f32 {
    24_f32.min(across * 0.5) / across.max(1.)
}

pub(crate) fn paint_sign(p: &mut rust_glass::Painter, center: Vec2, px: f32, sign: Sign, color: Color) {
    for (icon, part) in sign.icons.into_iter().filter(|s| s.1 > 0.) {
        p.icon(center, px * (0.5 + 0.5 * part), icon, color.fade(part));
    }
}

/// The ground of a play button and what is on it. `px` is the size of a sign on a circle, as a part of the circle.
pub(crate) fn paint_play(p: &mut rust_glass::Painter, shown: Rect, px: f32, sign: Sign, back: Color, ink: Color) {
    let (center, across) = (shown.center(), shown.width());
    if !crate::theme::grave().plays {
        p.fill(shown, Corner::Circular(across / 2.0), back);
        return paint_sign(p, center, across * px, sign, ink);
    }
    match sign.pose {
        Some(pose) => grave::face(p, center, across * BUTTON, &pose, back, ink),
        None => {
            p.icon(center, across * BUTTON, Grave::Head, back);
            paint_sign(p, center, across * px, sign, ink);
        }
    }
}

/// The sign to play or to pause where no button is around it: on a cover and in a row. `px` is the size of the icon.
/// Grave comes with his head, which is as large as the icon and the room it needs.
pub(crate) fn bare_sign(ui: &mut Ui, id: Id, center: Vec2, px: f32, icon: Icon, color: Color) {
    let sign = bare(ui.ctx, id, icon);
    paint_bare(&mut ui.painter(), center, px, icon, sign, color);
}

fn bare(ctx: &mut Context, id: Id, icon: Icon) -> Sign {
    play_sign_at_once(ctx, id, matches!(icon, Icon::Pause | Icon::RowPause), false)
}

fn paint_bare(p: &mut rust_glass::Painter, center: Vec2, px: f32, icon: Icon, sign: Sign, color: Color) {
    if !crate::theme::grave().plays {
        return p.icon(center, px, icon, color);
    }
    // The button around an icon of 24 has 32, and in less than 20 his face is hard to see.
    let across = (px * 4. / 3.).max(20.);
    let ink = if color.r + color.g + color.b > 1.5 { Color::BLACK } else { Color::WHITE };
    let shown = Rect::from_center_size(center, Vec2::splat(across));
    paint_play(p, shown, 0.5, sign, color, ink.alpha(color.a));
}

pub(crate) fn focus_play(ui: &mut Ui, r: &Response, shown: Rect) {
    if !crate::theme::grave().plays {
        focus(ui, r, shown, shown.width() / 2.);
    } else if ui.enabled && ui.ctx.shows_focus(r.id) {
        ui.painter().icon(shown.center(), shown.width() * BUTTON * RING, Grave::Ring, DARK.text);
    }
}

/// One of a row of filters.
pub fn chip(ui: &mut Ui, v: &mut View, id: impl Hash, at: Vec2, label: &str, on: bool) -> Response {
    chip_in(ui, v, id, at, label, on, *LIGHT, Size::Small)
}

/// A chip of another size, or with other colors once it is chosen.
#[allow(clippy::too_many_arguments)]
pub(crate) fn chip_in(
    ui: &mut Ui,
    v: &mut View,
    id: impl Hash,
    at: Vec2,
    label: &str,
    on: bool,
    chosen: Colors,
    size: Size,
) -> Response {
    let style = if size == Size::Small { Text::Small } else { Text::Body };
    chip_styled(ui, v, id, at, label, on, chosen, size, style)
}

/// A chip with a text of another weight.
#[allow(clippy::too_many_arguments)]
pub(crate) fn chip_styled(
    ui: &mut Ui,
    v: &mut View,
    id: impl Hash,
    at: Vec2,
    label: &str,
    on: bool,
    chosen: Colors,
    size: Size,
    style: Text,
) -> Response {
    let side = if size == Size::Small { 12. } else { 16. };
    let text = v.text(ui, label, style);
    let area = rect(at.x, at.y, text.size.x + 2. * side, size.height());
    let r = sense(ui, id, area, Role::CheckBox, label);
    if let Some(node) = ui.ctx.access_edit(r.id) {
        node.toggled(on);
    }
    let c = if on { chosen } else { *TINTED };
    let back = match (r.held, r.hovered) {
        (true, _) => c.press,
        (_, true) => c.highlight,
        _ => c.base,
    };
    let round = area.height() / 2.;
    control_painter(ui, &r).fill(area, Corner::Circular(round), back);
    control_painter(ui, &r).text_centered(area, &text, c.text, 1.);
    focus(ui, &r, area, round);
    v.mark(ui, "chip", area);
    r
}

/// A chip with an icon in front of its label.
pub fn icon_chip(
    ui: &mut Ui,
    v: &mut View,
    id: impl Hash,
    at: Vec2,
    icon: Icon,
    label: &str,
    enabled: bool,
) -> Response {
    ui.add_enabled(enabled, |ui| {
        let text = v.text(ui, label, Text::SmallBold);
        let area = rect(at.x, at.y, (text.size.x + 52.).round(), 32.);
        let r = sense(ui, id, area, Role::Button, label);
        // The pointer makes it larger and leaves its color alone.
        let shown = grown(ui, &r, area);
        let back = if r.held { TINTED.press } else { TINTED.base };
        control_painter(ui, &r).fill(shown, Corner::Circular(shown.height() / 2.), back);
        let scale = shown.height() / area.height();
        let middle = shown.center().y;
        control_painter(ui, &r).icon(vec2(shown.min.x + 20. * scale, middle), 16. * scale, icon, DARK.text);
        let place = vec2(shown.min.x + 36. * scale, middle - text.size.y / 2.);
        control_painter(ui, &r).text(place, &text, DARK.text);
        focus(ui, &r, area, 16.);
        r
    })
}

/// One line of text that leads somewhere, cut off at `width`. A click opens the page of `to`, a right click its menu.
/// Returns how much room it took.
#[allow(clippy::too_many_arguments)]
pub fn link(
    ui: &mut Ui,
    v: &mut View,
    id: impl Hash,
    at: Vec2,
    text: &str,
    style: Text,
    color: Color,
    width: f32,
    to: &Uri,
) -> Vec2 {
    if width <= 0. || text.is_empty() {
        return Vec2::ZERO;
    }
    let layout = v.fit(ui, text, style, width);
    linked_text(ui, v, id, at, text, style, color, &layout, to)
}

/// A sign and a word that lead out of the program, `rest` until the pointer is there. The sign may be missing.
#[allow(clippy::too_many_arguments)]
pub(crate) fn signed_link(
    ui: &mut Ui,
    v: &mut View,
    id: impl Hash,
    at: Vec2,
    icon: Option<crate::Icon>,
    text: &str,
    width: f32,
    rest: Color,
) -> Response {
    const SIGN: f32 = 24.;
    let before = if icon.is_some() { SIGN + 4. } else { 0. };
    let line = v.fit(ui, text, Text::Small, width - before);
    let area = rect(at.x, at.y, before + line.size.x, SIGN);
    let r = sense(ui, id, area, Role::Link, text);
    let on = fade(ui.ctx, r.id.with("ink"), r.hovered, CONTROL_MS, Curve::PRODUCTIVE);
    let color = rest.lerp(DARK.text, on);
    let mut painter = control_painter(ui, &r);
    if let Some(icon) = icon {
        painter.icon(vec2(at.x + SIGN / 2., area.center().y), SIGN, icon, color);
    }
    painter.text(vec2(at.x + before, area.center().y - line.size.y / 2.), &line, color);
    focus(ui, &r, area, 2.);
    r
}

/// The line below a link of one row, one pixel row that is never spread over two. `text` is the box of its words.
pub(crate) fn underline(ui: &mut Ui, text: Rect, color: Color) {
    let px = 1. / ui.ctx.pixels_per_point;
    let y = ((text.min.y + text.height() * 0.86) / px).floor() * px;
    ui.painter().fill(rect(text.min.x, y, text.width(), px.max(1.)), 0., color);
}

/// The link at the end of a heading that leads to all of it. `place` is where its words stand.
pub(crate) fn show_all(ui: &mut Ui, v: &mut View, id: Id, place: Rect, label: &str, text: &Rc<TextLayout>) -> bool {
    all_link(ui, v, id, place, label, text).clicked
}

pub(crate) struct AllLink {
    pub clicked: bool,
    /// The pointer stays on it and does not only pass.
    pub rested: bool,
}

/// [`show_all`] for a page that can be fetched before the click.
pub(crate) fn all_link(ui: &mut Ui, v: &mut View, id: Id, place: Rect, label: &str, text: &Rc<TextLayout>) -> AllLink {
    if let Some(node) = ui.access(id, Role::Link, place) {
        node.label(label);
    }
    ui.focusable(id);
    let r = ui.interact(id, place.expand2(vec2(8., 6.)), Sense::Click);
    let lit = crate::motion::fade(ui.ctx, id, r.hovered || r.held, crate::motion::LINK_MS, Curve::EASE);
    let color = DARK.subdued.lerp(DARK.text, lit);
    ui.painter().text(place.min, text, color);
    if r.hovered {
        ui.ctx.cursor = Cursor::Pointer;
    }
    if lit > 0. {
        // The line grows out of the start of the words.
        let line = rect(place.min.x, place.min.y, place.width() * lit, place.height());
        underline(ui, line, color);
    }
    ui.focus_ring(id, place.expand(2.), *crate::theme::radius::BASE);
    v.mark(ui, "see-all-link", place);
    AllLink { clicked: r.clicked, rested: r.hovered && lit >= 1. }
}

/// A link whose words are laid out already, on one line or more.
#[allow(clippy::too_many_arguments)]
pub(crate) fn linked_text(
    ui: &mut Ui,
    v: &mut View,
    id: impl Hash,
    at: Vec2,
    text: &str,
    style: Text,
    color: Color,
    layout: &std::rc::Rc<rust_glass::text::TextLayout>,
    to: &Uri,
) -> Vec2 {
    if to.as_str().is_empty() {
        // Nobody has a page for the artist and the album of a song that lies on this PC.
        ui.painter().text(at, layout, color);
        return layout.size;
    }
    let area = Rect::from_min_size(at, layout.size);
    let r = sense(ui, id, area, Role::Link, text);
    focus(ui, &r, area, 2.);
    control_painter(ui, &r).text(at, layout, if r.hovered { DARK.text } else { color });
    if r.hovered {
        for line in layout.lines() {
            underline(ui, line.translate(at), DARK.text);
        }
    }
    if (r.hovered || ui.ctx.shows_focus(r.id)) && v.text(ui, text, style).size.x > layout.size.x {
        v.tip(ui, &r, text);
    }
    v.menu_on(ui, &r, to, text, None);
    drag(ui, &r, || Subject::one(to, text, None));
    if r.clicked && ui.ctx.dragged_id().is_none() {
        v.act(Action::Open(to.clone()));
    }
    layout.size
}

/// A separator is only painted if both neighbors will be visible. The
/// remaining space after elision belongs to the removed cluster, not a comma.
pub(crate) struct Byline {
    pub at: Vec2,
    end: f32,
    style: Text,
    color: Color,
    separator: bool,
    pub clipped: bool,
}

impl Byline {
    pub fn new(at: Vec2, width: f32, style: Text, color: Color) -> Self {
        Self { at, end: at.x + width, style, color, separator: false, clipped: false }
    }

    pub fn next(
        &mut self,
        ui: &mut Ui,
        v: &View,
        name: &str,
        next: Option<&str>,
    ) -> Option<(Vec2, std::rc::Rc<rust_glass::text::TextLayout>)> {
        if self.clipped || self.at.x >= self.end {
            return None;
        }
        let style = self.style;
        if self.separator {
            self.at.x += v.write(ui, self.at, ", ", style, self.color).x;
        }
        let room = self.end - self.at.x;
        let full = v.text(ui, name, style);
        let layout = if full.size.x > room {
            self.clipped = true;
            v.fit(ui, name, style, room)
        } else if next.is_some_and(|name| {
            let left = room - full.size.x - v.text(ui, ", ", style).size.x;
            left < v.text(ui, "…", style).size.x && left < v.text(ui, name, style).size.x
        }) {
            self.clipped = true;
            v.fit(ui, &format!("{name}…"), style, room)
        } else {
            full
        };
        let at = self.at;
        self.at.x += layout.size.x;
        self.separator = true;
        Some((at, layout))
    }

    pub fn links<H: Hash>(
        &mut self,
        ui: &mut Ui,
        v: &mut View,
        artists: &[gravify_model::ArtistRef],
        id: impl Fn(usize) -> H,
        mark: Option<&str>,
    ) {
        for (i, artist) in artists.iter().enumerate() {
            let next = artists.get(i + 1).map(|a| &*a.name);
            let Some((at, layout)) = self.next(ui, v, &artist.name, next) else { break };
            let size = linked_text(ui, v, id(i), at, &artist.name, self.style, self.color, &layout, &artist.uri);
            if let Some(mark) = mark {
                v.mark(ui, mark, Rect::from_min_size(at, size));
            }
        }
    }
}

/// A small tinted button with its right edge and its center at `right`. The text wraps when the button would be wider than
/// `most`. `external` adds the sign of a page that opens in the browser.
#[allow(clippy::too_many_arguments)]
pub(crate) fn wrapping_button(
    ui: &mut Ui,
    v: &mut View,
    id: impl Hash,
    right: Vec2,
    most: f32,
    label: &str,
    external: bool,
) -> Response {
    wrapping_button_in(ui, v, id, right, most, label, external, *TINTED)
}

/// The same button on another ground, such as the green one that leads to tickets.
#[allow(clippy::too_many_arguments)]
pub(crate) fn wrapping_button_in(
    ui: &mut Ui,
    v: &mut View,
    id: impl Hash,
    right: Vec2,
    most: f32,
    label: &str,
    external: bool,
    colors: Colors,
) -> Response {
    let size = wrapping_button_size(ui, v, label, external, most);
    let area = rect(right.x - size.x, right.y - size.y / 2., size.x, size.y);
    let r = sense(ui, id, area, Role::Button, label);
    let shown = grown(ui, &r, area);
    let scale = shown.height() / area.height();
    let back = match (r.held, r.hovered) {
        (true, _) => colors.press,
        (_, true) => colors.highlight,
        _ => colors.base,
    };
    // Without the room for one line the words and the sign give way alike, and the words begin at the left.
    let part = give_way(ui, v, label, external, size.x);
    let sign = if external { 8. + 12. * part } else { 0. };
    let align = if external { rust_glass::text::TextAlign::Left } else { rust_glass::text::TextAlign::Center };
    let style = Text::SmallBold.style(v.narrow).wrap(size.x - 32. - sign + 0.5).align(align);
    let text = ui.layout_text(label, &style);
    let mut painter = control_painter(ui, &r);
    painter.fill(shown, Corner::Circular(shown.height() / 2.), back);
    let width = if external { text.size.x * scale } else { shown.width() - 32. * scale };
    let words = rect(shown.min.x + 16. * scale, shown.min.y, width, shown.height());
    painter.text_centered(words, &text, colors.text, scale);
    if external {
        let icon = vec2(shown.max.x - (16. + 6. * part) * scale, shown.center().y);
        painter.icon(icon, 12. * part * scale, Icon::ExternalLink, colors.text);
    }
    focus(ui, &r, shown, shown.height() / 2.);
    r
}

/// How much of their width the words and the sign of a button keep that may be `most` wide. The smallest sign seen in the
/// client has 8 of its 12 px, ours gets no smaller.
fn give_way(ui: &mut Ui, v: &View, label: &str, external: bool, most: f32) -> f32 {
    let (gap, sign) = if external { (8., 12.) } else { (0., 0.) };
    let line = v.text(ui, label, Text::SmallBold).size.x;
    // The width of a button on one line may be off by what a sum of such numbers is.
    let part = (most - 32. - gap) / (line + sign);
    if part > 0.999 {
        1.
    } else {
        part.max(2. / 3.)
    }
}

pub(crate) fn wrapping_button_size(ui: &mut Ui, v: &View, label: &str, external: bool, most: f32) -> Vec2 {
    let line = v.text(ui, label, Text::SmallBold).size.x;
    let part = give_way(ui, v, label, external, most);
    if part == 1. {
        return vec2(line + if external { 52. } else { 32. }, 32.);
    }
    let side = if external { 40. + 12. * part } else { 32. };
    vec2(most, v.wrapped(ui, label, Text::SmallBold, most - side, 8).size.y + 8.)
}

/// The switch of the settings page, its right edge at `right`. Returns whether it was clicked.
pub(crate) fn switch(ui: &mut Ui, v: &mut View, id: impl Hash, right: Vec2, on: bool) -> bool {
    let area = rect(right.x - 42., right.y - 12., 42., 24.);
    let r = sense(ui, id, area, Role::Switch, "");
    if let Some(node) = ui.ctx.access_edit(r.id) {
        node.toggled(on);
    }
    let progress = fade(ui.ctx, r.id, on, CONTROL_MS, Curve::PRODUCTIVE);
    let lit = usize::from(r.hovered && !r.held && ui.enabled);
    let back = SWITCH[lit].lerp([*EQ_LINE, *GREEN][lit], progress);
    let enabled = ui.enabled;
    let mut painter = ui.painter();
    if !enabled {
        painter.opacity *= 0.4;
    }
    painter.fill(area, Corner::Circular(12.), back);
    let knob = rect(area.min.x + 2. + 18. * progress, area.min.y + 2., 20., 20.);
    if crate::theme::eyes() {
        // Both as faint would make one color of them.
        painter.opacity *= if enabled { 1. } else { 4. };
        super::eye::eye(&mut painter, knob.center(), vec2(6., 18.), super::eye::on_switch(progress));
    } else {
        painter.fill(knob, Corner::Circular(10.), *crate::theme::KNOB);
    }
    focus(ui, &r, area, 12.);
    v.mark(ui, "toggle", area);
    r.clicked
}

/// The small switch of the Jam, the miniplayer and the extensions, its right edge at `right`. Returns whether it was
/// clicked.
pub fn toggle(ui: &mut Ui, v: &mut View, id: impl Hash, right: Vec2, on: bool) -> bool {
    let area = rect(right.x - 28., right.y - 8., 28., 16.);
    let r = sense(ui, id, area.expand2(vec2(0., 8.)), Role::Switch, "");
    if let Some(node) = ui.ctx.access_edit(r.id) {
        node.toggled(on);
    }
    let progress = fade(ui.ctx, r.id, on, TOGGLE_MS, Curve::PRODUCTIVE);
    let back = DARK.icon_subdued.lerp(*GREEN, progress);
    let length = if r.held { 16. } else { 12. };
    let x = area.min.x + 2. + (24. - length) * progress;
    let enabled = ui.enabled;
    let mut painter = control_painter(ui, &r);
    painter.fill(area, Corner::Circular(8.), back);
    if crate::theme::eyes() {
        painter.opacity *= if enabled { 1. } else { 2. };
        let center = vec2(area.min.x + 8. + 12. * progress, right.y);
        super::eye::eye(&mut painter, center, vec2(4., 12.), super::eye::on_switch(progress));
    } else {
        painter.fill(rect(x, right.y - 6., length, 12.), Corner::Circular(6.), DARK.base);
    }
    focus(ui, &r, area, 8.);
    v.mark(ui, "toggle", area);
    r.clicked
}

/// A round color of 24 to choose from. The chosen one has a white line around it.
pub(crate) fn swatch(ui: &mut Ui, id: impl Hash, center: Vec2, color: Color, on: bool, label: &str) -> Response {
    let area = Rect::from_center_size(center, Vec2::splat(24.));
    let r = sense(ui, id, area, Role::Button, label);
    if let Some(node) = ui.ctx.access_edit(r.id) {
        node.selected = Some(on);
    }
    let mut painter = control_painter(ui, &r);
    painter.fill(area, 12., color);
    // A color may be that of the ground.
    let edge = if crate::theme::is_original() { 0.08 } else { 0.3 };
    painter.stroke(area, 12., 1., if on { DARK.text } else { crate::theme::HAIR.alpha(edge) });
    focus(ui, &r, area, 12.);
    r
}

/// A checkbox whose text, 8 px to its right, takes the click as well.
pub(crate) fn labeled_checkbox(
    ui: &mut Ui,
    v: &mut View,
    id: &'static str,
    center: Vec2,
    on: bool,
    label: &str,
) -> bool {
    let width = v.text(ui, label, Text::Small).size.x;
    let text = rect(center.x + 16., center.y - 10., width, 20.);
    let r = ui.interact(ui.make_id((id, "text")), text, Sense::Click);
    if r.hovered {
        ui.ctx.cursor = Cursor::Pointer;
    }
    if !on {
        ui.painter().fill(Rect::from_center_size(center, Vec2::splat(16.)), CHECK_RADIUS, DARK.base);
    }
    let hit = checkbox(ui, v, id, center, Some(on));
    v.mark(ui, id, Rect::from_center_size(center, Vec2::splat(16.)));
    if let Some(node) = ui.ctx.access_edit(ui.make_id(id)) {
        node.label = label.into();
    }
    hit || r.clicked
}

/// `None` means that only some of the children are checked.
pub fn checkbox(ui: &mut Ui, v: &mut View, id: impl Hash, center: Vec2, on: Option<bool>) -> bool {
    let area = Rect::from_center_size(center, Vec2::splat(16.));
    let r = sense(ui, id, area.expand(8.), Role::CheckBox, "");
    if let Some(node) = ui.ctx.access_edit(r.id) {
        node.toggled = on;
    }
    let corner = Corner::Circular(CHECK_RADIUS);
    let mut painter = control_painter(ui, &r);
    if on == Some(false) {
        let line = if r.held {
            *GREEN
        } else if r.hovered {
            DARK.text
        } else {
            DARK.icon_subdued
        };
        painter.fill(area, corner, DARK.base);
        painter.stroke(area, corner, 1., line);
    } else {
        painter.fill(area, corner, *GREEN);
        let (size, icon) = if on.is_some() { (16., Icon::BoxCheck) } else { (12., Icon::Minus) };
        painter.icon(center, size, icon, DARK.base);
    }
    focus(ui, &r, area, CHECK_RADIUS);
    v.mark(ui, "checkbox", area);
    r.clicked
}
/// The badge of explicit songs: a light letter on a tinted square of 16.
pub fn explicit(ui: &mut Ui, at: Vec2, opacity: f32) {
    let area = rect(at.x, at.y, 16., 16.);
    ui.painter().fill(area, 4., TINTED.base.fade(opacity));
    ui.painter().icon(area.center(), 16., Icon::Explicit, DARK.text.fade(opacity));
}

/// The playback surfaces use a leading glyph and asymmetric padding on action pills. A pill without a fill has a line
/// around it.
pub fn action_pill(
    ui: &mut Ui,
    v: &mut View,
    area: Rect,
    label: &str,
    icon: Icon,
    colors: crate::theme::Colors,
) -> bool {
    pill(ui, v, area, label, icon, 8., colors)
}

/// `gap` is the room between the icon and the text.
#[allow(clippy::too_many_arguments)]
pub fn pill(
    ui: &mut Ui,
    v: &mut View,
    area: Rect,
    label: &str,
    icon: Icon,
    gap: f32,
    colors: crate::theme::Colors,
) -> bool {
    pill_response(ui, v, area, label, icon, gap, colors).clicked
}

/// The same button, for a caller that has a tooltip for it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn pill_response(
    ui: &mut Ui,
    v: &mut View,
    area: Rect,
    label: &str,
    icon: Icon,
    gap: f32,
    colors: crate::theme::Colors,
) -> Response {
    let r = sense(ui, label, area, Role::Button, label);
    // A pill that is only a line fills up a little under the pointer. It stands close to words and must not push them.
    let outline = colors.base == Color::TRANSPARENT;
    let shown = if outline { area } else { grown(ui, &r, area) };
    let scale = shown.height() / area.height();
    let middle = area.center();
    let placed = |part: Rect| Rect::from_center_size(middle + (part.center() - middle) * scale, part.size() * scale);
    let fill = if r.held {
        colors.press
    } else if r.hovered {
        colors.highlight
    } else {
        colors.base
    };
    if outline {
        let lit = fade(ui.ctx, r.id.with("lit"), r.hovered, crate::motion::LINK_MS, Curve::EASE);
        let ground = if r.held { TINTED.press } else { TINTED.base };
        control_painter(ui, &r).fill(shown, shown.height() * 0.5, Color::TRANSPARENT.lerp(ground, lit));
        control_painter(ui, &r).stroke(shown, shown.height() * 0.5, 1., DARK.icon_subdued.lerp(DARK.text, lit));
    } else {
        control_painter(ui, &r).fill(shown, shown.height() * 0.5, fill);
    }
    let large = area.height() == 48.0;
    let style = if large { Text::BodyBold } else { Text::SmallBold };
    let label_layout = v.text(ui, label, style);
    let icon_size = if large { 24.0 } else { 16.0 };
    let room = label_layout.size.x + icon_size + gap;
    let x = if large { area.center().x - room * 0.5 } else { area.max.x - if outline { 17. } else { 16. } - room };
    let sign = placed(rect(x, middle.y - icon_size * 0.5, icon_size, icon_size));
    control_painter(ui, &r).icon(sign.center(), sign.width(), icon, colors.text);
    let words = vec2(x + icon_size + gap, middle.y - label_layout.size.y * 0.5);
    let words = placed(Rect::from_min_size(words, label_layout.size));
    control_painter(ui, &r).text_centered(words, &label_layout, colors.text, scale);
    focus(ui, &r, area, area.height() * 0.5);
    v.mark(ui, label, area);
    r
}
