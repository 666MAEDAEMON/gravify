//! All concerts of an artist. See docs/spec/concerts.md, "All concerts of an artist".
use super::*;
use crate::theme::{BANNER_SHADE, LIGHT, LIVE_EVENTS, OUTLINE};
use gravify_model::concerts::Tour;
use gravify_state::concerts::{Ask, Window};
use gravify_state::Dialog;
use std::sync::{Arc, LazyLock};

/// Room at the sides of everything below the header.
const SIDE: f32 = 32.;

/// The picture on the block that leads to the live events.
static BANNER: LazyLock<Arc<str>> =
    LazyLock::new(|| "https://i.scdn.co/image/ab676d63000076a07ce4a60e6015185a1c0edf08".into());

pub(super) fn draw(ui: &mut Ui, v: &mut View, a: &ArtistDetails) {
    let title = title(a, Page::Concerts);
    let app = v.app;
    let tours = &app.store.concerts.tours;
    let from = if a.header_image.is_empty() { concerts::header_height(ui) } else { ui.ctx.screen.height() * 0.4 };
    let bar = TopBar { title: &title, color: a.color, shades: a.shades, from, ..Default::default() };
    widgets::scroll_page(ui, v, bar, |ui, v| {
        let over = t("All events");
        if a.header_image.is_empty() {
            concerts::plain_header(ui, v, from, a.color.map_or(DARK.line, widgets::solid), Some(over), &a.name);
        } else {
            let area = super::ground(ui, v, a);
            let _picture = crate::theme::enter(crate::theme::Region::Media);
            let side = music::side(area.width());
            let place = name(ui, vec2(area.min.x + side, area.max.y - side), area.width(), &a.name);
            music::label(ui, v, place, "adaptiveEntityTitle", &a.uri, &a.name, true);
            let over = v.text(ui, over, Text::Body);
            ui.painter().text(vec2(area.min.x + side, place.min.y - over.size.y), &over, DARK.text);
        }
        // What the page of the artist knows already stands here until the answer is there.
        let place: &str = match tours.view(&a.uri).ready() {
            Some(tour) => tour.place.as_ref().map_or(t("Your Location"), |at| &*at.name),
            None => &a.location,
        };
        controls(ui, v, a, place);
        let query = Query::Concerts(Ask::Tour(a.uri.clone()));
        widgets::view(ui, v, query, tours.view(&a.uri), |ui, v, tour| lists(ui, v, tour, place));
        ui.space(32.);
    });
}

fn block(ui: &mut Ui, height: f32) -> Rect {
    ui.allocate(vec2(ui.available_width(), height)).shrink2(vec2(SIDE, 0.))
}

fn controls(ui: &mut Ui, v: &mut View, a: &ArtistDetails, place: &str) {
    let gap = music::side(ui.available_width());
    let row = block(ui, 20. + 32. + 32.);
    let middle = row.min.y + 20. + 16.;
    let mut x = row.min.x;
    if !place.is_empty() {
        let width = (v.text(ui, place, Text::SmallBold).size.x + 24. + 34.).min(row.width() - 32. - gap);
        let area = rect(x, middle - 16., width, 32.);
        let r = widgets::action_pill(ui, v, area, place, Icon::MapPin, *OUTLINE);
        v.mark(ui, "change-location", area);
        if r {
            v.act(Action::ShowDialog(Some(Dialog::Concerts(Window::Place { account: true }))));
        }
        x += width + gap;
    }
    let at = vec2(x + 16., middle);
    let tip = t("Copy link to Concert");
    let r = widgets::icon_button(ui, v, "share concerts", at, Icon::Share, 16., false, true, tip);
    v.mark(ui, "share-concerts", r.rect);
    if r.clicked {
        let text = format!("https://open.spotify.com/artist/{}/concerts", a.uri.id());
        v.act(Action::Copy { text, is_link: true });
    }
}

fn lists(ui: &mut Ui, v: &mut View, tour: &Tour, place: &str) {
    if tour.near.is_none() && tour.others.is_none() {
        heading(ui, v, t("No upcoming events."), true);
        note(ui, v, t("The artist has no upcoming events."));
        browse(ui, v);
    }
    if let Some(near) = &tour.near {
        heading(ui, v, &put("Near {0}", place), false);
        rows(ui, v, near, t("No upcoming events near this location."));
    }
    if let Some(others) = &tour.others {
        heading(ui, v, t("Other locations"), false);
        rows(ui, v, others, t("No upcoming events."));
        if others.is_empty() {
            browse(ui, v);
        }
    }
    banner(ui, v);
}

fn heading(ui: &mut Ui, v: &mut View, title: &str, centered: bool) {
    ui.space(20.);
    let text = v.fit(ui, title, Text::TitleSmall, ui.available_width() - 2. * SIDE);
    let area = block(ui, text.size.y + if centered { 0. } else { 8. });
    let x = if centered { (area.width() - text.size.x) / 2. } else { 0. };
    ui.painter().text(area.min + vec2(x, 0.), &text, DARK.text);
    v.mark(ui, "h2", Rect::from_min_size(area.min + vec2(x, 0.), text.size));
}

fn rows(ui: &mut Ui, v: &mut View, list: &[gravify_state::music::Concert], none: &str) {
    if list.is_empty() {
        return note(ui, v, none);
    }
    ui.space(16.);
    for c in list {
        concert::row(ui, v, c);
    }
    ui.space(24.);
}

/// A line in the middle.
fn note(ui: &mut Ui, v: &mut View, text: &str) {
    let text = v.fit(ui, text, Text::Body, ui.available_width() - 2. * SIDE);
    let area = block(ui, text.size.y + 24.);
    ui.painter().text(vec2(area.center().x - text.size.x / 2., area.min.y), &text, DARK.text);
}

fn browse(ui: &mut Ui, v: &mut View) {
    let area = block(ui, 32.);
    let label = t("Browse all events");
    let width = v.text(ui, label, Text::Small).size.x + 24.;
    let at = vec2(area.center().x - width / 2., area.min.y);
    if link(ui, v, at, label, false, "browse-events") {
        v.act(Action::Go(Route::Concerts.into()));
    }
}

/// A white chip that leads somewhere.
fn link(ui: &mut Ui, v: &mut View, at: Vec2, label: &str, bold: bool, mark: &str) -> bool {
    let style = if bold { Text::SmallBold } else { Text::Small };
    let r = widgets::chip_styled(ui, v, label, at, label, true, *LIGHT, Size::Small, style);
    v.mark(ui, mark, r.rect);
    r.clicked
}

fn banner(ui: &mut Ui, v: &mut View) {
    ui.space(32.);
    let row = block(ui, 92.);
    let _banner = crate::theme::enter(crate::theme::Region::Media);
    let area = rect(row.min.x, row.min.y, row.width().min(400.), 92.);
    ui.painter().fill(area, *radius::BASE, widgets::solid(LIVE_EVENTS));
    ui.painter().gradient(area, *radius::BASE, BANNER_SHADE, Color::TRANSPARENT, vec2(0., 1.));
    let old = ui.mask;
    ui.mask = ui.painter().add_mask(area, *radius::BASE, false, Default::default());
    let art = Rect::from_min_size(area.max + Vec2::splat(8. - 80.), Vec2::splat(80.));
    if let Some(image) = v.pictures.get(ui.ctx, &BANNER, art.size()) {
        ui.painter().turned(25_f32.to_radians(), |p| {
            p.shadow(art.translate(vec2(0., 4.)), 0., 60., Color::BLACK.alpha(0.4));
            p.image(art, 0., image, rect(0., 0., 1., 1.), Color::WHITE);
        });
    }
    ui.mask = old;
    let title = v.fit(ui, t("Find more concerts near you"), Text::BodyBold, area.width() - 112.);
    let at = area.min + vec2(12., 8.);
    ui.painter().text(at + vec2(0., (24. - title.size.y) / 2.), &title, DARK.text);
    v.mark(ui, "events-banner", area);
    if link(ui, v, at + vec2(0., 40.), t("Find nearby concerts"), true, "find-events") {
        v.act(Action::Go(Route::Concerts.into()));
    }
    ui.space(16.);
}
