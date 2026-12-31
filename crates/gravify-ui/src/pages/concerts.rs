//! Live events around a place. See docs/spec/concerts.md, "Live events".
use super::{discover, music};
use crate::theme::{self, Colors, Text, ACCENT, DARK, LIVE_EVENTS, OUTLINE};
use crate::view::View;
use crate::widgets::{self, Fill, Shelf, Size, TopBar};
use crate::words::{chosen_days, event_day, from_monday, put, t};
use crate::Icon;
use gravify_model::concerts::{Concept, Feed, FeedFilter, FeedSection, Places};
use gravify_model::Uri;
use gravify_state::concerts::{day_text, weekends, Ask, Chosen, Window};
use gravify_state::{Action, Dialog, Query, Route, View as Stored};
use rust_glass::prelude::*;

pub(super) fn draw(ui: &mut Ui, v: &mut View) {
    v.mark(ui, "events-page", ui.available());
    let chosen = Chosen::of(v.app.page());
    let id = chosen.place.as_ref().map(|(id, _)| id.clone());
    v.act(Action::Want(Query::Concerts(Ask::Places(id.clone()))));
    let app = v.app;
    let places = &app.store.concerts.places;
    let from = header_height(ui);
    let bar = TopBar { title: t("Live Events"), color: Some(LIVE_EVENTS), from, ..Default::default() };
    widgets::scroll_page(ui, v, bar, |ui, v| {
        plain_header(ui, v, from, widgets::solid(LIVE_EVENTS), None, t("Live Events"));
        ui.space(32.);
        filters(ui, v, &chosen, places.view(&id).ready());
        ui.space(24.);
        match places.view(&id) {
            Stored::Waiting => widgets::loading(ui, v),
            Stored::Failed(why) => widgets::failed(ui, v, &why),
            Stored::Ready(places) => {
                let filter = chosen.filter(places);
                let stored = app.store.concerts.feeds.view(&filter);
                let query = Query::Concerts(Ask::Feed(filter.clone()));
                widgets::view(ui, v, query, stored, |ui, v, it| feed(ui, v, it, &filter, place_name(&chosen, places)));
            }
        }
        ui.space(32.);
    });
}

/// The header without a picture, as low as it gets.
pub(super) fn header_height(ui: &Ui) -> f32 {
    let wide = ((ui.available_width() - 600.) / 424.).clamp(0., 1.);
    (ui.ctx.screen.height() * 0.3).clamp(186., 186. + 150. * wide)
}

/// A title on a color, with a line above it if there is one.
pub(super) fn plain_header(ui: &mut Ui, v: &mut View, height: f32, color: Color, over: Option<&str>, label: &str) {
    let width = ui.available_width();
    let area = ui.allocate(vec2(width, height));
    v.mark(ui, "entity-header", area);
    widgets::backdrop(ui, v, area, color, None);
    let side = music::side(width);
    let steps = theme::entity_steps(width < 640.);
    let room = (width - 2. * side - 4.).max(1.);
    let (size, layout) = widgets::entity_title(ui, label, room, height - 2. * side, steps);
    let place = Rect::from_min_size(vec2(area.min.x + side, area.max.y - side - layout.size.y), layout.size);
    ui.painter().text(place.min, &layout, DARK.text);
    if let Some(over) = over {
        let over = v.text(ui, over, Text::Body);
        ui.painter().text(vec2(place.min.x, place.min.y - over.size.y), &over, DARK.text);
    }
    v.mark(ui, "entityTitle", place);
    v.mark_sized("entityTitle", label, size, DARK.text);
}

/// What the place of the feed is called.
pub(crate) fn place_name<'a>(chosen: &'a Chosen, places: &'a Places) -> &'a str {
    let known = if chosen.place.is_some() { &places.asked } else { &places.home };
    known.as_ref().map(|at| &*at.name).or(chosen.place.as_ref().map(|(_, name)| &**name)).unwrap_or_default()
}

/// Puts controls next to each other, and on the next line where they do not fit.
struct Row {
    start: Vec2,
    at: Vec2,
    end: f32,
}

impl Row {
    fn place(&mut self, width: f32, gap: f32) -> Vec2 {
        if self.at.x > self.start.x && self.at.x + width > self.end {
            self.at = vec2(self.start.x, self.at.y + 32. + 8.);
        }
        let place = self.at;
        self.at.x += width + gap;
        place
    }
}

/// A small button with an icon, green once something is chosen.
fn choice(ui: &mut Ui, v: &mut View, row: &mut Row, icon: Icon, label: &str, on: bool) -> bool {
    let colors: Colors = if on { *ACCENT } else { *OUTLINE };
    let side = if on { 16. } else { 17. };
    let width = v.text(ui, label, Text::SmallBold).size.x + 16. + 8. + 2. * side;
    let at = row.place(width, 8.);
    widgets::action_pill(ui, v, rect(at.x, at.y, width, 32.), label, icon, colors)
}

fn filters(ui: &mut Ui, v: &mut View, chosen: &Chosen, places: Option<&Places>) {
    let side = music::side(ui.available_width());
    let start = ui.next_pos() + vec2(side, 0.);
    let mut row = Row { start, at: start, end: start.x + ui.available_width() - 2. * side };
    if chosen.limited() {
        let at = row.place(32., 8.);
        let area = Rect::from_min_size(at, Vec2::splat(32.));
        let r = widgets::icon_button(ui, v, "clear", area.center(), Icon::Close, 16., false, true, t("Close"));
        ui.painter().stroke(area, 16., 1., if r.hovered { DARK.text } else { DARK.icon_subdued });
        v.mark(ui, "events-clear", area);
        if r.clicked {
            v.act(Action::Go(Route::Concerts.into()));
        }
    }
    place(ui, v, chosen, places, &mut row);
    days(ui, v, chosen, &mut row);
    let filter = places.map(|places| chosen.filter(places));
    genres(ui, v, chosen, filter.as_ref().and_then(|f| f.place.as_ref()).map(|(_, at)| at), &mut row);
    ui.space(row.at.y + 32. - start.y);
}

/// Where the events are and how far around. It turns green once it is not the place of the account at the usual distance.
fn place(ui: &mut Ui, v: &mut View, chosen: &Chosen, places: Option<&Places>, row: &mut Row) {
    // The button stands there from the start, so that the others do not move away from it.
    let unknown = Places::default();
    let known = places.unwrap_or(&unknown);
    let mut label = place_name(chosen, known).to_owned();
    if label.is_empty() {
        label = t("Your Location").into();
    }
    let elsewhere = chosen.place.as_ref().is_some_and(|(id, _)| known.home.as_ref().is_none_or(|at| at.id != *id));
    let on = elsewhere || chosen.distance().is_some();
    if let Some(km) = chosen.distance() {
        label = format!("{label} +{km}km");
    }
    let clicked = if on {
        let at = row.place(v.text(ui, &label, Text::SmallBold).size.x + 32., 8.);
        let r = widgets::button(ui, v, "events-place", at, &label, Fill::Green, Size::Small);
        v.mark(ui, "events-place", r.rect);
        r.clicked
    } else {
        let width = v.text(ui, &label, Text::SmallBold).size.x + 16. + 8. + 34.;
        let at = row.place(width, 8.);
        let area = rect(at.x, at.y, width, 32.);
        v.mark(ui, "events-place", area);
        widgets::action_pill(ui, v, area, &label, Icon::MapPin, *OUTLINE)
    };
    if clicked {
        v.act(Action::ShowDialog(Some(Dialog::Concerts(Window::Place { account: false }))));
    }
}

fn days(ui: &mut Ui, v: &mut View, chosen: &Chosen, row: &mut Row) {
    let label = match &chosen.days {
        Some((from, to)) => chosen_days(from, to),
        None => t("Select dates").into(),
    };
    if choice(ui, v, row, Icon::Calendar, &label, chosen.days.is_some()) {
        v.act(Action::ShowDialog(Some(Dialog::Concerts(Window::Days))));
    }
    if ui.ctx.screen.width() < 1024. {
        return;
    }
    let presets = weekends(v.local.today(), from_monday()).into_iter().zip([t("This weekend"), t("Next weekend")]);
    for (i, ((from, to), label)) in presets.enumerate() {
        let range = (day_text(from), day_text(to));
        let on = chosen.days.as_ref() == Some(&range);
        let width = v.text(ui, label, Text::Small).size.x + 24.;
        if i == 0 && row.at.x > row.start.x {
            // The three belong together and stand closer than the others.
            row.at.x -= 4.;
        }
        let at = row.place(width, if i == 0 { 4. } else { 8. });
        let r = widgets::chip_in(ui, v, ("weekend", i), at, label, on, *ACCENT, Size::Small);
        v.mark(ui, label, r.rect);
        if r.clicked {
            v.act(Action::Go(Chosen { days: (!on).then_some(range), ..chosen.clone() }.location()));
        }
    }
}

fn genres(ui: &mut Ui, v: &mut View, chosen: &Chosen, geohash: Option<&std::sync::Arc<str>>, row: &mut Row) {
    let geohash = geohash.cloned().unwrap_or_default();
    let ask = genres_of(chosen, geohash.clone());
    let known: &[Concept] = match &ask {
        Ask::Genres(at, first) => {
            v.app.store.concerts.genres.view(&(at.clone(), first.clone())).ready().map_or(&[], |all| &all[..])
        }
        _ => &[],
    };
    v.act(Action::Want(Query::Concerts(ask)));
    let label = match chosen.genres.first() {
        None => t("All genres").to_owned(),
        Some(first) => {
            let name = known.iter().find(|g| g.uri.id() == &**first).map_or(&*chosen.genre, |g| &g.name);
            match chosen.genres.len() - 1 {
                0 => name.to_owned(),
                more => format!("{name} +{more}"),
            }
        }
    };
    let (fill, side) = if chosen.genres.is_empty() { (Fill::Outline, 17.) } else { (Fill::Green, 16.) };
    let at = row.place(v.text(ui, &label, Text::SmallBold).size.x + 2. * side, 8.);
    let r = widgets::button(ui, v, "genres", at, &label, fill, Size::Small);
    v.mark(ui, "events-genres", r.rect);
    if r.clicked {
        v.act(Action::ShowDialog(Some(Dialog::Concerts(Window::Genres(geohash)))));
    }
}

/// Which genres there are around a place. The one in the address is among them in any case.
pub(crate) fn genres_of(chosen: &Chosen, geohash: std::sync::Arc<str>) -> Ask {
    let first = chosen.genres.first().and_then(|id| Uri::from_api(&format!("spotify:concept:{id}")));
    Ask::Genres(geohash, first)
}

fn heading(key: &str) -> &str {
    match key {
        "recommended-events" => t("Recommended for you"),
        "popular-events" => t("Popular concerts"),
        "concerts-near-you" => t("Discover concerts near you"),
        "venues" => t("Venues we think you'll like"),
        "recently-viewed" => t("Recently viewed"),
        "all-events" => t("All events"),
        key => key,
    }
}

fn feed(ui: &mut Ui, v: &mut View, it: &Feed, filter: &FeedFilter, place: &str) {
    if it.sections.iter().chain(&it.days).all(|s| s.cards.is_empty()) {
        let title = t("We couldn't find concerts in your location.");
        let message = if place.is_empty() { String::new() } else { put("We couldn't find concerts in {0}.", place) };
        widgets::nothing_yet(ui, v, false, None, [title, &message], None);
        return;
    }
    for (i, s) in it.sections.iter().enumerate().filter(|(_, s)| !s.cards.is_empty()) {
        if s.cards.len() < 5 {
            few(ui, v, s, heading(&s.key));
        } else {
            let about = Some(&*s.about).filter(|about| !about.is_empty());
            let shelf = Shelf { title: heading(&s.key), subtitle: about, ..Default::default() };
            widgets::shelf(ui, v, ("events", i), &shelf, &s.cards);
            ui.space(16.);
        }
    }
    for day in &it.days {
        let date = event_day(&day.key);
        few(ui, v, day, if date.is_empty() { heading(&day.key) } else { &date });
    }
    let Some(next) = &it.next else { return };
    ui.space(16.);
    let at = ui.allocate(vec2(ui.available_width(), 48.)).min + vec2(music::side(ui.available_width()), 0.);
    if v.app.store.concerts.loading_more(filter) {
        widgets::eyes(ui, at + vec2(48., 24.));
        return;
    }
    let r = widgets::button(ui, v, "more events", at, t("Load more"), Fill::Outline, Size::Medium);
    v.mark(ui, "events-more", r.rect);
    if r.clicked {
        v.act(Action::Want(Query::Concerts(Ask::More(filter.clone(), next.clone()))));
    }
}

/// Events below each other instead of in a carousel.
fn few(ui: &mut Ui, v: &mut View, s: &FeedSection, title: &str) {
    discover::heading(ui, v, title, music::side(ui.available_width()), None);
    widgets::grid(ui, v, s.cards.len(), |i| s.cards.get(i));
    ui.space(24.);
}
