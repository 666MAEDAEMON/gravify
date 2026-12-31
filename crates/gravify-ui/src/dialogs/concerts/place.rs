//! Change location: where the events come from and how far around. See docs/spec/concerts.md, "Change location".
use super::*;
use crate::pages::place_name;
use crate::widgets::{Field, Stops};
use gravify_model::concerts::Place;
use gravify_state::concerts::{Change, Placing, RADIUS, STOPS};
use gravify_state::settings::Setting;
use gravify_state::View as Stored;
use std::time::Duration;

/// Which part of the window is open.
#[derive(Clone, Debug, Default, PartialEq)]
enum Part {
    /// How far around the place.
    #[default]
    Radius,
    /// Another place for the feed.
    Browse,
    /// Another place for the account.
    Preferred,
    /// Whether it should really be that one.
    Confirm(Place),
}

#[derive(Default)]
pub(super) struct Moving {
    part: Part,
    text: String,
    /// What is looked for: the text once nothing was typed for a moment.
    query: Arc<str>,
    typed: f64,
    /// The last text that was answered. Its places stay until those of the next one are there.
    shown: Arc<str>,
    /// Which of [`STOPS`].
    stop: usize,
    /// A change was asked for in this part of the window, so its refusal belongs here.
    asked: bool,
    /// The field gets the focus when it is drawn next.
    enter: bool,
}

const ROW: f32 = 38.;
/// So long nothing may be typed before the text is looked for.
const PAUSE: f64 = 0.15;

impl Moving {
    pub fn begin(&mut self, v: &View, account: bool) {
        self.show(if account { Part::Preferred } else { Part::Radius });
        let km = Chosen::of(v.app.page()).radius.unwrap_or(RADIUS);
        let usual = STOPS.iter().position(|stop| *stop == RADIUS).unwrap_or_default();
        self.stop = STOPS.iter().position(|stop| *stop == km).unwrap_or(usual);
    }

    fn show(&mut self, part: Part) {
        let stop = self.stop;
        *self = Self { enter: matches!(part, Part::Browse | Part::Preferred), part, stop, ..Default::default() };
    }

    pub fn asks(&self) -> bool {
        matches!(self.part, Part::Confirm(_))
    }

    pub fn size(&self, ui: &mut Ui, v: &View) -> Vec2 {
        let Part::Confirm(to) = &self.part else { return vec2(544., 604.) };
        let lines = [question(ui, v, to), info(ui, v)].map(|text| text.size.y);
        let refused = if self.refused(v) { 8. + refusal(ui, v, SAVE_REFUSED).size.y } else { 0. };
        vec2(ASK, 32. + 32. + lines[0] + 8. + 56. + 90. + 56. + lines[1] + 24. + 48. + refused + 32.)
    }

    fn refused(&self, v: &View) -> bool {
        self.asked && v.app.store.concerts.placing == Placing::Refused
    }

    pub fn draw(&mut self, ui: &mut Ui, v: &mut View, area: Rect, account: bool) -> bool {
        v.act(Action::Want(Query::Concerts(Ask::Home)));
        let part = self.part.clone();
        if let Part::Confirm(to) = part {
            self.confirm(ui, v, area, to);
            return false;
        }
        let back = match part {
            Part::Browse => Some(Part::Radius),
            Part::Preferred if !account => Some(Part::Browse),
            _ => None,
        };
        if let Some(to) = back {
            let at = area.min + vec2(8. + 16., 16. + 16.);
            let r = widgets::icon_button(ui, v, "back", at, Icon::ChevronLeft, 16., false, true, t("Go back"));
            v.mark(ui, "place-back", r.rect);
            if r.clicked {
                self.show(to);
                return false;
            }
        }
        if part == Part::Radius {
            return self.radius(ui, v, area);
        }
        self.search(ui, v, area, part == Part::Browse);
        false
    }

    /// The title above the line. Returns where it ends.
    fn title(&self, ui: &mut Ui, v: &View, area: Rect, label: &'static str) -> f32 {
        let title = v.text(ui, t(label), Text::BodyBold);
        ui.painter().text(vec2(area.center().x - title.size.x / 2., area.min.y + 32.), &title, DARK.text);
        area.min.y + 32. + title.size.y
    }

    fn line(&self, ui: &mut Ui, area: Rect, y: f32) -> f32 {
        ui.painter().fill(rect(area.min.x, y + 32., area.width(), 1.), 0., *EVENT_LINE);
        y + 32. + 1. + 32.
    }

    fn search(&mut self, ui: &mut Ui, v: &mut View, area: Rect, browse: bool) {
        // The arrows go through the places. They are taken before the field sees them.
        let step = i32::from(ui.ctx.input.take_key(Key::Down)) - i32::from(ui.ctx.input.take_key(Key::Up));
        let y = self.title(ui, v, area, if browse { "Location" } else { "Preferred location" }) + 16.;
        let field = rect(area.min.x + 32., y, area.width() - 64., 48.);
        let before = self.text.clone();
        let r = widgets::field(ui, v, "place", field, &mut self.text, t("Search locations"), Field::Form);
        v.mark(ui, "place-search", field);
        if std::mem::take(&mut self.enter) {
            ui.ctx.set_focus(Some(r.id));
        }
        if self.text != before {
            self.typed = ui.ctx.time;
        }
        let top = self.line(ui, area, field.max.y);
        let list = rect(area.min.x + 32., top, area.width() - 64., (area.max.y - 32. - top).max(1.));
        let home = v.app.store.concerts.home.view(&()).ready();
        let picked = ui.in_rect("places", list, |ui| {
            let mut picked = None;
            let area = ScrollArea::new().id("places");
            area.show(ui, |ui| {
                ui.spacing = 0.;
                picked = if self.text.trim().is_empty() {
                    (self.query, self.shown) = Default::default();
                    if let Some(home) = home.filter(|_| browse) {
                        self.home(ui, v, home.as_ref());
                    }
                    self.recent(ui, v, r.id, step)
                } else {
                    self.found(ui, v, r.id, step)
                };
            });
            picked
        });
        let Some(to) = picked else { return };
        if browse {
            let home = home.and_then(Option::as_ref);
            v.act(Action::Go(Chosen::of(v.app.page()).at(&to, home).location()));
            self.show(Part::Radius);
        } else {
            self.show(Part::Confirm(to));
        }
    }

    /// Asks for the text once nobody types anymore and lists what was found.
    fn found(&mut self, ui: &mut Ui, v: &mut View, field: Id, step: i32) -> Option<Place> {
        let text = self.text.trim();
        if *self.query != *text {
            let left = self.typed + PAUSE - ui.ctx.time;
            if left > 0. {
                ui.ctx.request_repaint_after(Duration::from_secs_f64(left));
            } else {
                self.query = text.into();
            }
        }
        if !self.query.is_empty() {
            v.act(Action::Want(Query::Concerts(Ask::Find(self.query.clone()))));
            if v.app.store.concerts.found.view(&self.query).ready().is_some() {
                self.shown = self.query.clone();
            }
        }
        let places = v.app.store.concerts.found.view(&self.shown).ready()?;
        if places.is_empty() {
            let message = v.wrapped(ui, t("We could not find the location you're looking for."), Text::Body, 480., 3);
            let at = ui.allocate(vec2(ui.available_width(), message.size.y));
            ui.painter().text(at.min, &message, DARK.text);
            v.mark(ui, "places-none", at);
            return None;
        }
        let to = list(ui, v, places, false, field, step).0?;
        v.act(Action::Set(Setting::RecentPlace(to.clone(), true)));
        Some(to)
    }

    fn recent(&mut self, ui: &mut Ui, v: &mut View, field: Id, step: i32) -> Option<Place> {
        let places = &v.app.settings.recent_places;
        if places.is_empty() {
            return None;
        }
        let title = v.text(ui, t("Recent searches"), Text::BodyBold);
        let at = ui.allocate(vec2(ui.available_width(), title.size.y + 8.));
        ui.painter().text(at.min, &title, DARK.text);
        let (picked, gone) = list(ui, v, places, true, field, step);
        if let Some(gone) = gone {
            v.act(Action::Set(Setting::RecentPlace(gone, false)));
        }
        picked
    }

    /// The place of the account, to take away or to change.
    fn home(&mut self, ui: &mut Ui, v: &mut View, home: Option<&Place>) {
        let start = ui.next_pos();
        let width = ui.available_width();
        let name = home.map_or("", |at| &*at.name);
        let line = v.text(ui, t("Preferred location"), Text::Body).size.y;
        let card = rect(start.x, start.y, width, 24. + 2. * line);
        ui.painter().fill(card, *radius::BASE, ELEVATED.base);
        v.mark(ui, "place-home", card);
        let middle = card.center().y;
        ui.painter().icon(vec2(card.min.x + 16. + 8., middle), 16., Icon::MapPin, DARK.text);
        let sent = v.app.store.concerts.placing == Placing::Sent;
        let mut right = card.max.x - 16.;
        for (label, mark, on) in [("Change", "place-change", true), ("Clear", "place-clear", !sent)] {
            if label == "Clear" && home.is_none() {
                continue;
            }
            let wide = v.text(ui, t(label), Text::SmallBold).size.x + 34.;
            let at = vec2(right - wide, middle - 16.);
            let r = ui.add_enabled(on, |ui| widgets::button(ui, v, label, at, t(label), Fill::Outline, Size::Small));
            v.mark(ui, mark, r.rect);
            right -= wide + 8.;
            if r.clicked && label == "Change" {
                self.show(Part::Preferred);
            } else if r.clicked {
                self.asked = true;
                v.act(Action::Do(gravify_state::Change::Concerts(Change::Place(None))));
            }
        }
        let x = card.min.x + 16. + 16. + 12.;
        let room = (right - 4. - x).max(1.);
        let texts = [(name, *crate::theme::GREEN), (t("Preferred location"), DARK.subdued)];
        for (i, (text, color)) in texts.into_iter().enumerate() {
            let text = v.fit(ui, text, Text::Body, room);
            ui.painter().text(vec2(x, card.min.y + 12. + i as f32 * line), &text, color);
        }
        let mut y = card.max.y + 8.;
        let note = t("Your preferred location is used to recommend live events near you.");
        let refused = self.refused(v).then_some((CLEAR_REFUSED, *WARNING));
        for (text, color) in refused.map(|(text, color)| (t(text), color)).into_iter().chain([(note, DARK.subdued)]) {
            let text = v.wrapped(ui, text, Text::Marginal, width, 3);
            ui.painter().text(vec2(start.x, y), &text, color);
            if color == *WARNING {
                v.mark(ui, "place-refused", rect(start.x, y, text.size.x, text.size.y));
            }
            y += text.size.y;
        }
        ui.space(y + 24. - start.y);
    }

    fn radius(&mut self, ui: &mut Ui, v: &mut View, area: Rect) -> bool {
        let app = v.app;
        let old = Chosen::of(app.page());
        let id = old.place.as_ref().map(|(id, _)| id.clone());
        let places = app.store.concerts.places.view(&id).ready();
        let inner = area.shrink(32.);
        let y = self.title(ui, v, area, "Browse events by location") + 12. + 16.;
        v.write(ui, vec2(inner.min.x, y + 4.), t("Location"), Text::Body, DARK.text);
        let name = places.map_or("", |places| place_name(&old, places));
        if place_button(ui, v, vec2(inner.max.x, y + 16.), name, inner.width() - 120.) {
            self.show(Part::Browse);
            return false;
        }
        let mut y = self.line(ui, area, y + 32.);
        for (text, style, color, gap) in [
            ("Set radius", Text::BodyBold, DARK.text, 8.),
            ("Only show events within a certain distance", Text::Body, DARK.subdued, 48.),
        ] {
            y += v.write(ui, vec2(inner.min.x, y), t(text), style, color).y + gap;
        }
        let rail = rect(inner.min.x + 16., y, inner.width() - 32., 30.);
        let name = |i: usize| put("{0} km", &STOPS[i].to_string());
        let slider = Stops { label: t("Set location radius"), at: self.stop, count: STOPS.len(), name: &name };
        let key = ui.make_id("radius");
        let (response, to) = slider.draw(ui, v, key, rail);
        self.stop = to.unwrap_or(self.stop);
        for (i, end) in [(0, false), (STOPS.len() - 1, true)] {
            let text = v.text(ui, &name(i), Text::Small);
            let x = if end { inner.max.x - text.size.x } else { inner.min.x };
            ui.painter().text(vec2(x, rail.max.y + 14.), &text, DARK.subdued);
        }
        let chosen = Chosen { radius: Some(STOPS[self.stop]), ..old };
        let mut count = None;
        // While the handle moves nothing is asked for.
        if let Some(filter) = places.map(|places| chosen.filter(places)).filter(|_| !response.held) {
            v.act(Action::Want(Query::Concerts(Ask::Count(filter.clone()))));
            count = match app.store.concerts.counts.view(&filter) {
                Stored::Waiting => None,
                Stored::Failed(_) => Some(0),
                Stored::Ready(count) => Some(*count),
            };
        }
        let label = count.map(|n| {
            let shown = if n >= 500 { "500+".into() } else { n.to_string() };
            count_short("Show {0} events", n, &shown)
        });
        let wide = inner.width() * 0.7;
        let place = rect(inner.center().x - wide / 2., inner.max.y - 48., wide, 48.);
        let r = ui.add_enabled(label.is_some(), |ui| {
            let r = widgets::button_in(
                ui,
                v,
                "show",
                place,
                label.as_deref().unwrap_or_default(),
                Fill::Green,
                Size::Medium,
            );
            if label.is_none() {
                widgets::eyes(ui, place.center());
            }
            r
        });
        v.mark(ui, "place-show", place);
        if r.clicked {
            v.act(Action::Go(chosen.location()));
        }
        r.clicked
    }

    fn confirm(&mut self, ui: &mut Ui, v: &mut View, area: Rect, to: Place) {
        let sent = v.app.store.concerts.placing == Placing::Sent;
        let refused = self.refused(v);
        ui.in_rect("confirm place", area, |ui| {
            ScrollArea::new().id("confirm place").show(ui, |ui| {
                ui.spacing = 0.;
                let x = area.center().x;
                let text = |ui: &mut Ui, text: std::rc::Rc<rust_glass::text::TextLayout>, before: f32, color| {
                    let at = ui.allocate(vec2(area.width(), before + text.size.y));
                    let at = vec2(x - text.size.x / 2., at.min.y + before);
                    ui.painter().text(at, &text, color);
                    Rect::from_min_size(at, text.size)
                };
                let words = question(ui, v, &to);
                let at = text(ui, words, 64., DARK.text);
                v.mark(ui, "place-question", at);
                let pin = ui.allocate(vec2(area.width(), 8. + 56. + 90. + 56.));
                let pin = vec2(x, pin.min.y + 8. + 56. + 45.);
                for across in [90., 90. - 2. + 64.] {
                    let ring = Rect::from_center_size(pin, Vec2::splat(across - 1.));
                    ui.painter().stroke(ring, ring.width() / 2., 1., DARK.text.alpha(0.4));
                }
                ui.painter().icon(pin, 48., Icon::MapPin, DARK.text);
                let words = info(ui, v);
                text(ui, words, 0., DARK.subdued);
                let label = t("Confirm");
                let wide = v.text(ui, label, Text::BodyBold).size.x + 64.;
                let at = ui.allocate(vec2(area.width(), 24. + 48.)).min + vec2((area.width() - wide) / 2., 24.);
                let r =
                    ui.add_enabled(!sent, |ui| widgets::button(ui, v, "confirm", at, label, Fill::Green, Size::Medium));
                v.mark(ui, "place-confirm", r.rect);
                if r.clicked {
                    self.asked = true;
                    v.act(Action::Do(gravify_state::Change::Concerts(Change::Place(Some(to.clone())))));
                }
                if refused {
                    let words = refusal(ui, v, SAVE_REFUSED);
                    let at = text(ui, words, 8., *WARNING);
                    v.mark(ui, "place-refused", at);
                }
                ui.space(32.);
            });
        });
    }
}

/// Width of the question and of the text in it.
const ASK: f32 = 480.;
const SAVE_REFUSED: &str = "Couldn't update your location, please try again.";
const CLEAR_REFUSED: &str = "Couldn't clear your location, please try again.";

type Words = std::rc::Rc<rust_glass::text::TextLayout>;

fn centered(ui: &mut Ui, v: &View, text: &str, style: Text) -> Words {
    ui.layout_text(text, &style.style(v.narrow).wrap(ASK - 64. - 24.).align(rust_glass::text::TextAlign::Center))
}

fn question(ui: &mut Ui, v: &View, to: &Place) -> Words {
    let text = put("Sure you want to update your preferred location to {0}?", &to.name);
    centered(ui, v, &text, Text::TitleSmall)
}

fn info(ui: &mut Ui, v: &View) -> Words {
    centered(ui, v, t("This will update your recommendations for live events."), Text::Body)
}

fn refusal(ui: &mut Ui, v: &View, text: &'static str) -> Words {
    centered(ui, v, t(text), Text::Body)
}

/// The name of a place in green with an arrow, its right edge at `right`.
fn place_button(ui: &mut Ui, v: &mut View, right: Vec2, name: &str, room: f32) -> bool {
    let text = v.fit(ui, name, Text::SmallBold, room - 24.);
    let area = rect(right.x - text.size.x - 24., right.y - 16., text.size.x + 24., 32.);
    let id = ui.make_id("place name");
    ui.focusable(id);
    if let Some(node) = ui.access(id, rust_glass::accessibility::Role::Button, area) {
        node.label(name);
    }
    let r = ui.interact(id, area, Sense::Click);
    if r.hovered {
        ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
    }
    let lit = crate::hover::fade(ui.ctx, id, r.hovered);
    let color = crate::theme::GREEN.lerp(ACCENT.highlight, lit);
    ui.painter().text(vec2(area.min.x, area.center().y - text.size.y / 2.), &text, color);
    ui.painter().icon(vec2(area.max.x - 8., area.center().y), 16., Icon::ChevronRight, DARK.subdued);
    ui.focus_ring(id, area.expand(2.), *radius::BASE);
    v.mark(ui, "place-name", area);
    r.clicked
}

/// Places below each other. Returns the one that was clicked and the one whose cross was.
fn list(
    ui: &mut Ui,
    v: &mut View,
    places: &[Place],
    crosses: bool,
    field: Id,
    step: i32,
) -> (Option<Place>, Option<Place>) {
    let ids: Vec<Id> = places.iter().map(|at| ui.make_id(("place", &at.id))).collect();
    if step != 0 {
        let now = ids.iter().position(|id| ui.ctx.has_focus(*id)).map_or(-1, |i| i as i32);
        let to = (now + step).clamp(-1, ids.len() as i32 - 1);
        ui.ctx.focus_with_keys(usize::try_from(to).map_or(field, |i| ids[i]));
    }
    let (mut picked, mut gone) = (None, None);
    for (at, id) in places.iter().zip(ids) {
        let row = ui.allocate(vec2(ui.available_width(), ROW));
        let room = if crosses { row.width() - 32. } else { row.width() };
        ui.focusable(id);
        let r = ui.interact(id, row, Sense::Click);
        if let Some(node) = ui.access(id, rust_glass::accessibility::Role::Button, row) {
            node.label(at.label());
        }
        let over = r.hovered || ui.ctx.has_focus(id) || (crosses && ui.pointer_in(row));
        // One row can have the focus and another the pointer, so each has a light of its own.
        let lit = crate::hover::fade(ui.ctx, id, over);
        ui.painter().fill(row, 0., crate::theme::HAIR.alpha(0.05 * lit));
        if r.hovered {
            ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
        }
        let text = v.fit(ui, at.label(), Text::Small, room - 24.);
        ui.painter().text(vec2(row.min.x + 12., row.center().y - text.size.y / 2.), &text, DARK.text);
        ui.focus_ring(id, row.shrink(2.), 0.);
        v.mark(ui, format!("place-{}", at.id), rect(row.min.x, row.min.y, room, ROW));
        if r.clicked {
            picked = Some(at.clone());
        }
        if crosses {
            let middle = vec2(row.max.x - 16., row.center().y);
            let r = widgets::icon_button(ui, v, ("gone", &at.id), middle, Icon::Close, 16., false, true, t("Remove"));
            v.mark(ui, format!("forget-{}", at.id), r.rect);
            if r.clicked {
                gone = Some(at.clone());
            }
        }
    }
    (picked, gone)
}
