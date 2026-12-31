//! The windows of the pages about events: the concerts behind one card, the days and the genres. See
//! docs/spec/concerts.md.
mod place;

use super::*;
use crate::pages::genres_of;
use crate::widgets::{Fill, Shape, Size};
use crate::words::{count_short, event, event_time, from_monday, month_of, put, t};
use gravify_model::concerts::{Concept, EventGroup};
use gravify_model::EntityCard;
use gravify_state::concerts::{day_number, day_of, day_text, weekends, Ask, Chosen, Window};
use std::sync::Arc;

/// What is chosen in a window and does not count before it is closed with its button.
#[derive(Default)]
pub(super) struct Draft {
    /// Ids, in the order they were chosen.
    genres: Vec<Arc<str>>,
    /// Days since 1970.
    from: Option<i64>,
    to: Option<i64>,
    /// The month on the left, counted from the year 0.
    month: i64,
    /// Height of what is in the window.
    tall: f32,
    place: place::Moving,
}

const LINE: f32 = 64.;

impl Draft {
    /// The color of the window and how round it is.
    pub fn surface(&self, window: &Window) -> (Color, f32) {
        match window {
            Window::Group(_) => (*EVENT_GROUP, 5.),
            Window::Place { .. } if self.place.asks() => (ELEVATED.base, *radius::PANEL),
            Window::Days | Window::Genres(_) | Window::Place { .. } => (DARK.base, *radius::BASE),
        }
    }

    pub fn size(&mut self, ui: &mut Ui, v: &mut View, window: &Window, screen: Rect, fresh: bool) -> Vec2 {
        if fresh {
            self.begin(v);
            if let Window::Place { account } = window {
                self.place.begin(v, *account);
            }
        }
        match window {
            Window::Group(group) => {
                let height = 16. + 32. + 48. + 26. + LINE * group.concerts.len() as f32 + 40.;
                vec2((screen.width() * 0.8).min(800.), height)
            }
            Window::Days => vec2(660., 540.),
            Window::Place { .. } => self.place.size(ui, v),
            Window::Genres(at) => {
                let (top, others) = sorted(genres(v, at));
                self.tall = genres_height(ui, v, &top, &others);
                vec2(480., self.tall)
            }
        }
    }

    fn begin(&mut self, v: &View) {
        let chosen = Chosen::of(v.app.page());
        self.genres = chosen.genres;
        if let Some((from, to)) = &chosen.days {
            (self.from, self.to) = (day_number(from), day_number(to));
        }
        let (year, month, _) = day_of(self.from.unwrap_or(v.local.today()));
        self.month = year * 12 + month - 1;
    }

    /// Returns whether the window is done.
    pub fn draw(&mut self, ui: &mut Ui, v: &mut View, area: Rect, window: &Window, fresh: bool) -> bool {
        let done = match window {
            Window::Group(group) => {
                rows(ui, v, area, group);
                false
            }
            Window::Days => self.days(ui, v, area),
            Window::Genres(at) => self.genres(ui, v, area, at),
            Window::Place { account } => self.place.draw(ui, v, area, *account),
        };
        // The cross of the question is one of the larger buttons.
        let large = matches!(window, Window::Place { .. }) && self.place.asks();
        let edge = match window {
            Window::Days => 8. + 16.,
            Window::Place { .. } => 8. + if large { 24. } else { 16. },
            _ => 16. + 16.,
        };
        let at = vec2(area.max.x - edge, area.min.y + edge);
        let disk = matches!(window, Window::Group(_));
        let _black = disk.then(|| crate::theme::enter(crate::theme::Region::Media));
        if disk {
            ui.painter().fill(Rect::from_center_size(at, Vec2::splat(32.)), 16., Color::BLACK);
        }
        let r = widgets::icon_button(
            ui,
            v,
            "close-dialog",
            at,
            Icon::Close,
            if large { 24. } else { 16. },
            false,
            true,
            t("Close"),
        );
        v.mark(ui, "Close", r.rect);
        if fresh && !matches!(window, Window::Place { account: true }) {
            ui.ctx.set_focus(Some(r.id));
        }
        done || r.clicked
    }

    fn days(&mut self, ui: &mut Ui, v: &mut View, area: Rect) -> bool {
        let inner = area.shrink(24.);
        let title = v.text(ui, t("What dates are you looking for?"), Text::BodyBold);
        ui.painter().text(vec2(inner.center().x - title.size.x / 2., inner.min.y), &title, DARK.text);
        let mut y = inner.min.y + title.size.y + 16.;
        let today = v.local.today();
        let labels = [t("This weekend"), t("Next weekend")];
        let widths = labels.map(|label| v.text(ui, label, Text::Body).size.x + 32.);
        let mut x = inner.center().x - (widths[0] + widths[1] + 4.) / 2.;
        for (i, (from, to)) in weekends(today, from_monday()).into_iter().enumerate() {
            let on = (self.from, self.to) == (Some(from), Some(to));
            let r = widgets::chip_in(ui, v, ("weekend", i), vec2(x, y), labels[i], on, *ACCENT, Size::Medium);
            v.mark(ui, if i == 0 { "days-this-weekend" } else { "days-next-weekend" }, r.rect);
            if r.clicked {
                (self.from, self.to) = if on { (None, None) } else { (Some(from), Some(to)) };
            }
            x += widths[i] + 4.;
        }
        y += 48. + 16.;
        ui.painter().fill(rect(inner.min.x, y, inner.width(), 1.), 0., *EVENT_LINE);
        self.months(ui, v, vec2(inner.min.x, y + 1. + 24.), inner.width(), today);
        self.days_foot(ui, v, inner.max)
    }

    fn days_foot(&mut self, ui: &mut Ui, v: &mut View, corner: Vec2) -> bool {
        let label = t("Done");
        let width = v.text(ui, label, Text::SmallBold).size.x + 32.;
        let at = corner - vec2(width, 32.);
        let r = widgets::button(ui, v, "done", at, label, Fill::Green, Size::Small);
        v.mark(ui, "days-done", r.rect);
        if r.clicked {
            let days = self.from.map(|from| (day_text(from), day_text(self.to.unwrap_or(from))));
            v.act(Action::Go(Chosen { days, ..Chosen::of(v.app.page()) }.location()));
        }
        let label = t("Clear");
        let width = v.text(ui, label, Text::SmallBold).size.x;
        let clear = ui.add_enabled(self.from.is_some(), |ui| {
            widgets::button(ui, v, "clear", at - vec2(width + 24., 0.), label, Fill::Plain, Size::Small)
        });
        v.mark(ui, "days-clear", clear.rect);
        if clear.clicked {
            (self.from, self.to) = (None, None);
        }
        r.clicked
    }

    /// Two months next to each other, as far as there is room.
    fn months(&mut self, ui: &mut Ui, v: &mut View, at: Vec2, width: f32, today: i64) {
        let (year, month, day) = day_of(today);
        let first = year * 12 + month - 1;
        // The 29th of February has no day a year later.
        let last = (0..3).find_map(|less| day_number(&format!("{}-{month}-{}", year + 1, day - less)));
        let last = last.unwrap_or(today + 365);
        let two = width >= 2. * MONTH + 32.;
        let shown = if two { 2 } else { 1 };
        self.month = self.month.clamp(first, (first + 13 - shown).max(first));
        let left = at.x + (width - (MONTH + (shown - 1) as f32 * (MONTH + 32.))) / 2.;
        for i in 0..shown {
            let corner = vec2(left + i as f32 * (MONTH + 32.), at.y);
            self.month(ui, v, corner, self.month + i, (today, last));
        }
        let right = left + (shown - 1) as f32 * (MONTH + 32.) + MONTH;
        for (next, x, on, label) in [
            (false, left + CELL / 2., self.month > first, t("Previous")),
            (true, right - CELL / 2., self.month < first + 13 - shown, t("Next")),
        ] {
            let icon = if next { Icon::ChevronRight } else { Icon::ChevronLeft };
            let r =
                widgets::icon_button(ui, v, ("month", next), vec2(x, at.y + CELL / 2.), icon, 16., false, on, label);
            v.mark(ui, if next { "days-next" } else { "days-previous" }, r.rect);
            if r.clicked {
                self.month += if next { 1 } else { -1 };
            }
        }
    }

    fn month(&mut self, ui: &mut Ui, v: &mut View, at: Vec2, month: i64, (today, last): (i64, i64)) {
        let (year, month) = (month.div_euclid(12), month.rem_euclid(12) + 1);
        let caption = v.text(ui, &month_of(year, month), Text::BodyBold);
        ui.painter().text_centered(rect(at.x, at.y, MONTH, CELL), &caption, DARK.text, 1.);
        let start = i64::from(from_monday());
        for i in 0..7 {
            let name = WEEKDAYS[(i + start as usize) % 7];
            let name = v.text(ui, t(name), Text::Small);
            let cell = rect(at.x + i as f32 * CELL, at.y + CELL, CELL, CELL);
            ui.painter().text_centered(cell, &name, *DAY_NAME, 1.);
        }
        let Some(first) = day_number(&format!("{year}-{month:02}-01")) else { return };
        // The first of January 1970 was a Thursday.
        let before = (first + 4 - start).rem_euclid(7);
        for day in first..first + 31 {
            let (_, of, date) = day_of(day);
            if of != month {
                break;
            }
            let place = before + day - first;
            let cell = vec2((place % 7) as f32 * CELL, (2 + place / 7) as f32 * CELL);
            self.day(ui, v, Rect::from_min_size(at + cell, Vec2::splat(CELL)), day, date, (today, last));
        }
    }

    fn day(&mut self, ui: &mut Ui, v: &mut View, cell: Rect, day: i64, date: i64, (today, last): (i64, i64)) {
        let open = (today..=last).contains(&day);
        let until = self.to.or(self.from);
        let on = self.from.is_some_and(|from| from <= day) && until.is_some_and(|to| day <= to);
        let id = ui.make_id(("day", day));
        if open {
            ui.focusable(id);
        }
        let r = ui.interact(id, cell, if open { Sense::Click } else { Sense::Hover });
        ui.ctx.access_label(id, day_text(day).to_string());
        let lit = crate::hover::fade(ui.ctx, id, open && r.hovered);
        let ends = |edge: Option<i64>| if edge == Some(day) { CELL / 2. } else { 0. };
        if on {
            let (start, end) = (ends(self.from), ends(until));
            ui.painter().fill(cell, Corner::Radii([start, end, end, start]), *DAY_CHOSEN);
        } else if lit > 0. {
            ui.painter().fill(cell, CELL / 2., DAY_HOVER.fade(lit));
        }
        if day == today {
            ui.painter().stroke(cell.shrink(0.5), CELL / 2., 1., DARK.text);
        }
        let text = v.text(ui, &date.to_string(), if day == today { Text::BodyBold } else { Text::Body });
        ui.painter().text_centered(cell, &text, if open { DARK.text } else { DARK.text.alpha(0.25) }, 1.);
        ui.focus_ring(id, cell, CELL / 2.);
        v.mark(ui, format!("day-{}", day_text(day)), cell);
        if open && r.hovered {
            ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
        }
        if open && r.clicked {
            (self.from, self.to) = chosen(self.from, self.to, day);
        }
    }

    fn genres(&mut self, ui: &mut Ui, v: &mut View, area: Rect, at: &Arc<str>) -> bool {
        let all = genres(v, at);
        let (top, others) = sorted(all);
        let mut done = false;
        let tall = self.tall;
        ui.in_rect("genres", area, |ui| {
            ScrollArea::new().id("genres").show(ui, |ui| {
                let page = ui.allocate(vec2(area.width(), tall));
                let inner = page.shrink(16.);
                let title = v.text(ui, t("Genres"), Text::BodyBold);
                let mut y = inner.min.y + 32.;
                ui.painter().text(vec2(inner.center().x - title.size.x / 2., y), &title, DARK.text);
                y += title.size.y + 24.;
                ui.painter().fill(rect(page.min.x, y, page.width(), 1.), 0., *EVENT_LINE);
                y += 1. + 24.;
                for (i, (label, list)) in
                    [(t("Your top genres"), &top), (t("All genres"), &others)].into_iter().enumerate()
                {
                    if i == 0 && top.is_empty() {
                        continue;
                    }
                    let clear = i == 0 || top.is_empty();
                    y = self.genre_list(ui, v, vec2(inner.min.x, y), inner.width(), label, list, clear) + 24.;
                }
                y += 8.;
                let label = t("Show events");
                let width = v.text(ui, label, Text::BodyBold).size.x + 64.;
                let place = vec2(inner.center().x - width / 2., y);
                let r = widgets::button(ui, v, "show events", place, label, Fill::Green, Size::Medium);
                v.mark(ui, "genres-show", r.rect);
                done = r.clicked;
            });
        });
        if done {
            let genre = self.genres.first().and_then(|id| all.iter().find(|g| g.uri.id() == &**id));
            let old = Chosen::of(v.app.page());
            let name = genre.map_or(old.genre.clone(), |g| g.name.clone());
            v.act(Action::Go(Chosen { genres: self.genres.clone(), genre: name, ..old }.location()));
        }
        done
    }

    #[allow(clippy::too_many_arguments)]
    fn genre_list(
        &mut self,
        ui: &mut Ui,
        v: &mut View,
        at: Vec2,
        width: f32,
        label: &'static str,
        list: &[&Concept],
        clear: bool,
    ) -> f32 {
        let title = v.text(ui, label, Text::TitleSmall);
        ui.painter().text(at + vec2(0., (32. - title.size.y) / 2.), &title, DARK.text);
        if clear {
            let label = t("Clear");
            let x = at.x + width - v.text(ui, label, Text::SmallBold).size.x;
            let r = ui.add_enabled(!self.genres.is_empty(), |ui| {
                widgets::button(ui, v, "clear genres", vec2(x, at.y), label, Fill::Plain, Size::Small)
            });
            v.mark(ui, "genres-clear", r.rect);
            if r.clicked {
                self.genres.clear();
            }
        }
        let top = at.y + 32. + 24.;
        let (places, height) = flow(ui, v, list, width);
        for (genre, place) in list.iter().zip(places) {
            let id: &str = genre.uri.id();
            let on = self.genres.iter().any(|chosen| &**chosen == id);
            let r = widgets::chip(ui, v, ("genre", id), vec2(at.x, top) + place, &genre.name, on);
            v.mark(ui, format!("genre-{}", genre.name), r.rect);
            if r.clicked {
                if on {
                    self.genres.retain(|chosen| &**chosen != id);
                } else {
                    self.genres.push(id.into());
                }
            }
        }
        top + height
    }
}

const CELL: f32 = 40.;
const MONTH: f32 = 7. * CELL;
const WEEKDAYS: [&str; 7] = ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"];

/// The days after a click on `day`. The first click is a beginning, the second one the other end. A click on the
/// beginning takes everything back, one on the end begins there, and any other moves the nearer end.
fn chosen(from: Option<i64>, to: Option<i64>, day: i64) -> (Option<i64>, Option<i64>) {
    match (from, to) {
        (None, _) => (Some(day), None),
        (Some(from), None) => (Some(from.min(day)), Some(from.max(day))),
        (Some(from), Some(_)) if day == from => (None, None),
        (Some(_), Some(to)) if day == to => (Some(to), None),
        (Some(from), Some(to)) if day < from => (Some(day), Some(to)),
        (Some(from), Some(_)) => (Some(from), Some(day)),
    }
}

/// The genres around the place of the page.
fn genres<'a>(v: &View<'a>, at: &Arc<str>) -> &'a [Concept] {
    let Ask::Genres(at, first) = genres_of(&Chosen::of(v.app.page()), at.clone()) else { return &[] };
    v.app.store.concerts.genres.view(&(at, first)).ready().map_or(&[], |all| &all[..])
}

/// Those the account likes, the most liked first, and the others.
fn sorted(all: &[Concept]) -> (Vec<&Concept>, Vec<&Concept>) {
    let (mut top, others): (Vec<_>, Vec<_>) = all.iter().partition(|g| g.weight != 0.);
    top.sort_by(|a, b| b.weight.total_cmp(&a.weight));
    (top, others)
}

/// Where chips stand that go on in the next line, and how high all of them are.
fn flow(ui: &mut Ui, v: &View, list: &[&Concept], width: f32) -> (Vec<Vec2>, f32) {
    let mut at = Vec2::ZERO;
    let mut places = Vec::with_capacity(list.len());
    for genre in list {
        let wide = v.text(ui, &genre.name, Text::Small).size.x + 24.;
        if at.x > 0. && at.x + wide > width {
            at = vec2(0., at.y + 40.);
        }
        places.push(at);
        at.x += wide + 8.;
    }
    (places, if list.is_empty() { 0. } else { at.y + 32. })
}

fn genres_height(ui: &mut Ui, v: &View, top: &[&Concept], others: &[&Concept]) -> f32 {
    let list = |ui: &mut Ui, list: &[&Concept]| 32. + 24. + flow(ui, v, list, 448.).1 + 24.;
    let title = v.text(ui, t("Genres"), Text::BodyBold).size.y;
    let first = if top.is_empty() { 0. } else { list(ui, top) };
    16. + 32. + title + 24. + 1. + 24. + first + list(ui, others) + 8. + 48. + 16. + 16.
}

/// The concerts behind one card.
fn rows(ui: &mut Ui, v: &mut View, area: Rect, group: &EventGroup) {
    ui.in_rect("group", area, |ui| {
        ScrollArea::new().id("group").show(ui, |ui| {
            ui.spacing = 0.;
            let head = ui.allocate(vec2(area.width(), 16. + 32. + 48. + 26.)).shrink2(vec2(32., 0.));
            let picture = rect(head.min.x, head.min.y + 48., 48., 48.);
            widgets::picture(ui, v, picture, &group.artist.images, UriKind::Artist, Shape::Round);
            let x = picture.max.x + 16.;
            let name = v.fit(ui, &group.artist.title, Text::BodyBold, head.max.x - x);
            let about = {
                let n = group.concerts.len();
                count_short("{0} concerts near {1}", n as u64, &n.to_string())
            }
            .replacen("{1}", &group.city, 1);
            let about = v.fit(ui, &about, Text::Small, head.max.x - x);
            let y = picture.center().y - (name.size.y + about.size.y) / 2.;
            ui.painter().text(vec2(x, y), &name, DARK.text);
            ui.painter().text(vec2(x, y + name.size.y), &about, DARK.text);
            for concert in &group.concerts {
                let row = ui.allocate(vec2(area.width(), LINE)).shrink2(vec2(24., 0.));
                self::row(ui, v, row, concert);
            }
            ui.space(40.);
        });
    });
}

/// One of the concerts of an artist: the day, its name, the hour and the place.
fn row(ui: &mut Ui, v: &mut View, row: Rect, concert: &EntityCard) {
    if !row.intersects(&ui.clip) {
        return;
    }
    let id = ui.make_id(("event", &concert.uri));
    ui.focusable(id);
    let r = ui.interact(id, row, Sense::Click);
    ui.ctx.access_label(id, concert.title.to_string());
    if r.hovered {
        ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
    }
    let list = Id::new("events of an artist");
    crate::hover::row(ui, list, row, r.hovered, *radius::BASE, crate::theme::HAIR.alpha(0.1));
    ui.focus_ring(id, row, *radius::BASE);
    v.mark(ui, "group-event", row);
    let (date, time) = concert.when().map_or(("", ""), |at| (&*at.date, &*at.time));
    let [month, day, _] = event(date, time);
    let tile = rect(row.min.x + 8., row.min.y + 8., 48., 48.);
    ui.painter().fill(tile, *radius::BASE, crate::theme::HAIR.alpha(0.1));
    let (month, day) = (v.text(ui, &month, Text::MarginalBold), v.text(ui, &day, Text::BodyBold));
    let mut y = tile.center().y - (month.size.y + day.size.y) / 2.;
    for line in [&month, &day] {
        ui.painter().text(vec2(tile.center().x - line.size.x / 2., y), line, DARK.text);
        y += line.size.y;
    }
    let first = tile.max.x + 12.;
    let column = (row.max.x - 8. - first) / 3.;
    let [weekday, hour] = event_time(date, time);
    let at = if hour.is_empty() { weekday } else { format!("{weekday} • {hour}") };
    for (i, (text, style, color)) in [
        (&*concert.title, Text::SmallBold, DARK.text),
        (&*at, Text::Small, DARK.subdued),
        (&*concert.subtitle, Text::Small, DARK.subdued),
    ]
    .into_iter()
    .enumerate()
    {
        let text = v.fit(ui, text, style, column - 12.);
        let x = first + i as f32 * column + if i == 1 { (column - text.size.x) / 2. } else { 0. };
        ui.painter().text(vec2(x, row.center().y - text.size.y / 2.), &text, color);
    }
    if r.clicked {
        v.act(Action::Open(concert.uri.clone()));
        v.act(Action::ShowDialog(None));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_range_of_days_grows_from_two_clicks_and_goes_again() {
        let clicks = |days: &[i64]| days.iter().fold((None, None), |(from, to), day| chosen(from, to, *day));
        assert_eq!(clicks(&[5]), (Some(5), None));
        assert_eq!(clicks(&[5, 9]), (Some(5), Some(9)));
        assert_eq!(clicks(&[9, 5]), (Some(5), Some(9)), "the earlier day comes first");
        assert_eq!(clicks(&[5, 5]), (Some(5), Some(5)), "one day is a range too");
        assert_eq!(clicks(&[5, 5, 5]), (None, None));
        assert_eq!(clicks(&[5, 9, 2]), (Some(2), Some(9)));
        assert_eq!(clicks(&[5, 9, 7]), (Some(5), Some(7)));
        assert_eq!(clicks(&[5, 9, 12]), (Some(5), Some(12)));
        assert_eq!(clicks(&[5, 9, 5]), (None, None));
        assert_eq!(clicks(&[5, 9, 9]), (Some(9), None));
    }

    #[test]
    fn liked_genres_come_first() {
        let genre = |id: u32, weight| Concept {
            uri: Uri::from_api(&format!("spotify:concept:{id}")).unwrap(),
            name: format!("Genre {id}").into(),
            weight,
        };
        let all = [genre(1, 0.), genre(2, 0.3), genre(3, 0.9), genre(4, 0.)];
        let (top, others) = sorted(&all);
        let ids = |list: &[&Concept]| list.iter().map(|g| g.uri.id().to_owned()).collect::<Vec<_>>();
        assert_eq!((ids(&top), ids(&others)), (vec!["3".into(), "2".into()], vec!["1".into(), "4".to_owned()]));
    }
}
