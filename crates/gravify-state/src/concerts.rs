//! Live events: one concert, the feed around a place and the place itself. Behavior: `docs/spec/concerts.md`.

use crate::cache::{Cache, Failure, Keep};
use crate::store::Text;
use crate::{Action, App, Location, Route};
use gravify_model::concerts::{Concept, ConcertDetails, EventCard, EventGroup, Feed, FeedFilter, Place, Places, Tour};
use gravify_model::{EntityCard, ImageSet, RgbColor, Uri};

/// Id and name as the addresses of the official client have them: `123-North-Shore`.
pub fn segment(id: &str, name: &str) -> String {
    let mut out = id.to_owned();
    let mut words = name.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').peekable();
    if words.peek().is_some_and(|_| !name.is_empty()) {
        for word in words.enumerate().filter(|(i, word)| *i == 0 || !word.is_empty()).map(|(_, word)| word) {
            out.push('-');
            out += word;
        }
    }
    out
}

/// How far around a place the feed reaches unless something else is chosen, in kilometers.
pub const RADIUS: u32 = 100;
/// The distances that can be chosen.
pub const STOPS: [u32; 9] = [1, 5, 10, 25, 50, 100, 200, 500, 1000];

/// What is chosen on the page with live events. It is all in the address.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Chosen {
    /// GeoNames number and name of a place other than that of the account.
    pub place: Option<(Text, Text)>,
    /// Ids. The first is part of the path, all of them are parameters once there are several.
    pub genres: Vec<Text>,
    /// The name of the first, as far as the address has it.
    pub genre: Text,
    /// First and last day, `2030-04-23`.
    pub days: Option<(Text, Text)>,
    pub radius: Option<u32>,
}

/// Id and name of a part of an address. In the name dashes stand for everything that is no letter.
fn parts(segment: &str) -> (Text, Text) {
    let (id, name) = segment.split_once('-').unwrap_or((segment, ""));
    (id.into(), name.replace('-', " ").trim().into())
}

impl Chosen {
    pub fn of(at: &Location) -> Self {
        let Route::Events { place, genre } = &at.route else {
            return Self::default().with_params(at);
        };
        let number = |(id, _): &(Text, Text)| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit());
        let (genre, name) = genre.as_deref().map(parts).unwrap_or_default();
        Self {
            place: place.as_deref().map(parts).filter(number),
            genres: if genre.is_empty() { Vec::new() } else { vec![genre] },
            genre: name,
            ..Default::default()
        }
        .with_params(at)
    }

    fn with_params(mut self, at: &Location) -> Self {
        for (key, value) in &at.params {
            if &**key == "genres" && !value.is_empty() && !self.genres.contains(value) {
                self.genres.push(value.clone());
            }
        }
        let day = |key| at.param(key).map(str::trim).filter(|day| is_day(day));
        self.days = day("startDate").zip(day("endDate")).map(|(from, to)| (from.into(), to.into()));
        self.radius = at.param("radius").and_then(|km| km.parse().ok()).filter(|km| *km > 0);
        self
    }

    /// The address that says the same.
    pub fn location(&self) -> Location {
        let place = self.place.as_ref().map(|(id, name)| segment(id, name));
        let genre = self.genres.first().map(|id| segment(id, &self.genre));
        let mut to = Location::from(Route::events(place.as_deref(), genre.as_deref()));
        if let Some((from, until)) = &self.days {
            to = to.with("startDate", from).with("endDate", until);
        }
        if let Some(km) = self.radius {
            to = to.with("radius", &km.to_string());
        }
        for id in self.genres.iter().filter(|_| self.genres.len() > 1) {
            to = to.with("genres", id);
        }
        to
    }

    /// A distance other than the usual one.
    pub fn distance(&self) -> Option<u32> {
        self.radius.filter(|km| *km != RADIUS && STOPS.contains(km))
    }

    /// Goes to a place. That of the account is not part of the address.
    pub fn at(self, to: &Place, home: Option<&Place>) -> Self {
        let other = home.is_none_or(|home| home.id != to.id);
        Self { place: other.then(|| (to.id.clone(), to.label().into())), ..self }
    }

    /// Whether the feed is limited to something, so that there is something to clear.
    pub fn limited(&self) -> bool {
        self.place.is_some() || self.days.is_some() || !self.genres.is_empty()
    }

    /// What to ask for, once it is known where the account is and where the chosen place lies.
    pub fn filter(&self, places: &Places) -> FeedFilter {
        let known = if self.place.is_some() { &places.asked } else { &places.home };
        let place = match (&self.place, known) {
            (_, Some(at)) => Some((at.id.clone(), at.geohash.clone())),
            (Some((id, _)), None) => Some((id.clone(), "".into())),
            (None, None) => None,
        };
        let uri = |id: &Text| Uri::from_api(&format!("spotify:concept:{id}"));
        FeedFilter {
            place,
            days: self.days.clone(),
            genres: self.genres.iter().filter_map(uri).collect(),
            radius: self.radius,
        }
    }
}

/// Days since 1970 of `2030-04-23`.
pub fn day_number(day: &str) -> Option<i64> {
    let mut parts = day.splitn(3, '-').map(|n| n.parse::<i64>().ok());
    let (year, month, date) = (parts.next()??, parts.next()??, parts.next()??);
    if !(1..=12).contains(&month) || !(1970..=9999).contains(&year) {
        return None;
    }
    // Years start in March, so that the day that comes and goes is the last one.
    let (y, m) = if month < 3 { (year - 1, month + 9) } else { (year, month - 3) };
    let days = 365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + date - 719_469;
    // The 31st of April is the first of May.
    (date >= 1 && day_of(days) == (year, month, date)).then_some(days)
}

/// Year, month and day of a number of days since 1970.
pub fn day_of(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let m = (5 * doy + 2) / 153;
    let month = if m < 10 { m + 3 } else { m - 9 };
    (yoe + era * 400 + i64::from(month < 3), month, doy - (153 * m + 2) / 5 + 1)
}

pub fn day_text(days: i64) -> Text {
    let (year, month, day) = day_of(days);
    format!("{year:04}-{month:02}-{day:02}").into()
}

fn is_day(text: &str) -> bool {
    text.len() == 10 && day_number(text).is_some()
}

/// Friday to Sunday, for the day `today`: this weekend, which does not start before today, and the next one. On a
/// Sunday this weekend is that day if weeks start on Monday, otherwise the one that comes.
pub fn weekends(today: i64, from_monday: bool) -> [(i64, i64); 2] {
    // The first of January 1970 was a Thursday.
    let start = i64::from(from_monday);
    let weekday = (today + 4 - start).rem_euclid(7) + start;
    let friday = today + 5 - weekday;
    [(friday.max(today), friday + 2), (friday + 7, friday + 9)]
}

/// What the pages about events ask for.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Ask {
    Concert(Uri),
    /// Where the account is, and the place with this GeoNames number.
    Places(Option<Text>),
    /// The genres around a geohash, and the one that is chosen.
    Genres(Text, Option<Uri>),
    Feed(FeedFilter),
    /// The next page of the days in a feed.
    More(FeedFilter, Text),
    /// Where the account is.
    Home,
    /// Places with such a name.
    Find(Text),
    /// How many events a filter leaves.
    Count(FeedFilter),
    /// All concerts of an artist.
    Tour(Uri),
}

#[derive(Clone, Debug)]
pub enum Found {
    Concert(Box<ConcertDetails>),
    Places(Box<Places>),
    Genres(Vec<Concept>),
    Feed(Box<Feed>),
    Home(Option<Place>),
    List(Vec<Place>),
    Count(u64),
    Tour(Box<Tour>),
}

/// The windows of the pages about events.
#[derive(Clone, Debug, PartialEq)]
pub enum Window {
    /// The concerts behind one card.
    Group(Box<EventGroup>),
    Days,
    /// The genres around this geohash.
    Genres(Text),
    /// Change location. `account` asks at once for the place of the account, as on the page of an artist.
    Place {
        account: bool,
    },
}

/// A change on the server.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Save {
        concert: Uri,
        to: bool,
    },
    /// Recommends no such event any more, or none of the artist.
    Hide {
        concert: Uri,
        artist: Option<Uri>,
        to: bool,
    },
    /// The place of the account, or none.
    Place(Option<Place>),
}

/// How a change of the place goes. The window stays open until the answer is there and says it if it was refused.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Placing {
    #[default]
    Idle,
    Sent,
    Refused,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Notice {
    Saved(bool),
    NotSaved,
    HiddenEvent,
    HiddenArtist,
    NotHidden,
}

pub struct Concerts {
    pub events: Cache<Uri, ConcertDetails>,
    pub places: Cache<Option<Text>, Places>,
    pub genres: Cache<(Text, Option<Uri>), Vec<Concept>>,
    pub feeds: Cache<FeedFilter, Feed>,
    /// The page of a feed that is on its way.
    more: Option<(FeedFilter, Text)>,
    pub home: Cache<(), Option<Place>>,
    pub found: Cache<Text, Vec<Place>>,
    pub counts: Cache<FeedFilter, u64>,
    pub tours: Cache<Uri, Tour>,
    pub placing: Placing,
}

const MINUTE: f64 = 60.;

impl Default for Concerts {
    fn default() -> Self {
        let keep = |fresh, unused, most| Keep { fresh, unused: unused * MINUTE, most };
        Self {
            events: Cache::new(keep(300., 15., 8)),
            places: Cache::new(keep(300., 15., 8)),
            genres: Cache::new(keep(300., 15., 8)),
            feeds: Cache::new(keep(300., 5., 6)),
            more: None,
            home: Cache::new(keep(300., 15., 1)),
            found: Cache::new(keep(300., 5., 24)),
            counts: Cache::new(keep(300., 5., 24)),
            tours: Cache::new(keep(300., 15., 8)),
            placing: Placing::Idle,
        }
    }
}

impl Concerts {
    pub(crate) fn want(&mut self, ask: &Ask, now: f64) -> bool {
        match ask {
            Ask::Concert(uri) => self.events.want(uri, now),
            Ask::Places(id) => self.places.want(id, now),
            Ask::Genres(at, genre) => self.genres.want(&(at.clone(), genre.clone()), now),
            Ask::Feed(filter) => self.feeds.want(filter, now),
            Ask::Home => self.home.want(&(), now),
            Ask::Find(text) => self.found.want(text, now),
            Ask::Count(filter) => self.counts.want(filter, now),
            Ask::Tour(artist) => self.tours.want(artist, now),
            Ask::More(filter, page) => {
                let fits = self.feeds.view(filter).ready().is_some_and(|f| f.next.as_ref() == Some(page));
                let send = fits && self.more.is_none();
                if send {
                    self.more = Some((filter.clone(), page.clone()));
                }
                send
            }
        }
    }

    /// Whether the next page of a feed is on its way.
    pub fn loading_more(&self, filter: &FeedFilter) -> bool {
        self.more.as_ref().is_some_and(|(of, _)| of == filter)
    }

    pub(crate) fn answer(&mut self, ask: &Ask, found: Result<Found, Failure>, now: f64) {
        macro_rules! take {
            ($kind:ident) => {
                match found {
                    Ok(Found::$kind(it)) => Ok(it),
                    Ok(_) => Err(Failure::Other),
                    Err(why) => Err(why),
                }
            };
        }
        match ask {
            Ask::Concert(uri) => self.events.fill(uri, take!(Concert).map(|c| *c), now),
            Ask::Places(id) => self.places.fill(id, take!(Places).map(|p| *p), now),
            Ask::Home => self.home.fill(&(), take!(Home), now),
            Ask::Find(text) => self.found.fill(text, take!(List), now),
            Ask::Count(filter) => self.counts.fill(filter, take!(Count), now),
            Ask::Tour(artist) => self.tours.fill(artist, take!(Tour).map(|t| *t), now),
            Ask::Genres(at, genre) => self.genres.fill(&(at.clone(), genre.clone()), take!(Genres), now),
            // Days that were loaded one after the other do not go away under the pointer.
            Ask::Feed(filter) => self.feeds.fill_with(filter, take!(Feed).map(|f| *f), now, |old, new| {
                if old.days.len() > new.days.len() {
                    old
                } else {
                    new
                }
            }),
            Ask::More(filter, page) => {
                let asked = self.more.take_if(|(of, at)| of == filter && at == page).is_some();
                if let (true, Ok(more)) = (asked, take!(Feed)) {
                    if let Some(feed) = self.feeds.get_mut(filter).filter(|f| f.next.as_ref() == Some(page)) {
                        feed.extend(*more);
                    }
                }
            }
        }
    }

    pub(crate) fn take_due(&mut self) -> f64 {
        [
            self.events.take_due(),
            self.places.take_due(),
            self.genres.take_due(),
            self.feeds.take_due(),
            self.home.take_due(),
            self.found.take_due(),
            self.counts.take_due(),
            self.tours.take_due(),
        ]
        .into_iter()
        .fold(f64::INFINITY, f64::min)
    }

    pub(crate) fn retry(&mut self) {
        self.events.retry();
        self.places.retry();
        self.genres.retry();
        self.feeds.retry();
        self.home.retry();
        self.found.retry();
        self.counts.retry();
        self.tours.retry();
    }

    pub(crate) fn outdate_all(&mut self) {
        self.events.outdate_all();
        self.places.outdate_all();
        self.genres.outdate_all();
        self.feeds.outdate_all();
        self.home.outdate_all();
        self.found.outdate_all();
        self.counts.outdate_all();
        self.tours.outdate_all();
    }

    /// The account is somewhere else now. Until that is loaded the new place counts, or the old one if it was cleared.
    fn moved(&mut self, to: Option<&Place>) {
        if let Some(to) = to {
            if let Some(home) = self.home.get_mut(&()) {
                *home = Some(to.clone());
            }
            for (_, places) in self.places.entries_mut() {
                places.home = Some(to.clone());
            }
            for (_, tour) in self.tours.entries_mut() {
                tour.place = Some(to.clone());
            }
        }
        self.home.outdate_all();
        self.places.outdate_all();
        self.feeds.outdate_all();
        self.events.outdate_all();
        self.tours.outdate_all();
    }

    pub(crate) fn sweep(&mut self, now: f64, drawn_at: f64) {
        self.events.sweep(now, drawn_at);
        self.places.sweep(now, drawn_at);
        self.genres.sweep(now, drawn_at);
        self.feeds.sweep(now, drawn_at);
        self.home.sweep(now, drawn_at);
        self.found.sweep(now, drawn_at);
        self.counts.sweep(now, drawn_at);
        self.tours.sweep(now, drawn_at);
    }

    /// Everything loaded here that has a name and leads to a page.
    pub(crate) fn mentions(&self, mut f: impl FnMut(&Uri, &Text, &ImageSet, Option<RgbColor>)) {
        let mut card = |c: &EntityCard| f(&c.uri, &c.title, &c.images, c.color);
        for feed in self.feeds.values() {
            for shown in feed.sections.iter().chain(&feed.days).flat_map(|s| &s.cards) {
                match shown.event.as_deref() {
                    Some(EventCard::Group(group)) => {
                        card(&group.artist);
                        group.concerts.iter().for_each(&mut card);
                    }
                    Some(EventCard::Venue { .. }) => {}
                    _ => card(shown),
                }
            }
        }
        for event in self.events.values() {
            for artist in &event.lineup {
                card(&artist.artist);
                artist.cards.iter().chain(&artist.near).for_each(&mut card);
            }
            event.similar.iter().chain(&event.setlist).for_each(&mut card);
        }
        for event in self.events.values() {
            f(&event.uri, &event.title, &event.wide, event.color);
        }
        for concert in self.tours.values().flat_map(|t| t.near.iter().chain(&t.others)).flatten() {
            f(&concert.uri, &concert.title, &ImageSet::default(), None);
        }
    }
}

impl App {
    /// Whether the event is in the library, also while the server has not agreed yet.
    pub fn saved_concert(&self, concert: &Uri) -> bool {
        let page = || self.store.concerts.events.view(concert).ready().is_some_and(|c| c.saved);
        self.store.saved.get(concert).unwrap_or_else(page)
    }

    /// Shows the result of a change at once.
    pub(crate) fn concert_starts(&mut self, change: &Change) {
        match change {
            Change::Save { concert, to } => self.store.saved.set(concert, *to),
            Change::Hide { .. } => {}
            Change::Place(_) => self.store.concerts.placing = Placing::Sent,
        }
    }

    /// Closes the window and shows what there is around the new place.
    fn moved(&mut self, to: Option<&Place>) {
        self.store.concerts.moved(to);
        if matches!(self.dialog, Some(crate::Dialog::Concerts(Window::Place { .. }))) {
            self.dialog = None;
        }
        if to.is_some() && matches!(self.page().route, Route::Concerts | Route::Events { .. }) {
            let chosen = Chosen { place: None, radius: Some(RADIUS), ..Chosen::of(self.page()) };
            self.go(chosen.location());
        }
    }

    pub(crate) fn concert_changed(&mut self, change: Change, result: Result<(), Failure>, now: f64) {
        let ok = result.is_ok();
        if let Change::Place(to) = &change {
            self.store.concerts.placing = if ok { Placing::Idle } else { Placing::Refused };
            if ok {
                self.moved(to.as_ref());
            }
            return;
        }
        let notice = match &change {
            Change::Place(_) => None,
            Change::Save { concert, to } => {
                self.store.saved.settled(concert, *to, ok);
                if let Some(event) = self.store.concerts.events.get_mut(concert).filter(|_| ok) {
                    event.saved = *to;
                }
                // The number of those who saved it comes from the server.
                self.store.concerts.events.outdate(concert);
                self.store.library.outdate_all();
                Some(if ok { Notice::Saved(*to) } else { Notice::NotSaved })
            }
            Change::Hide { concert, artist, to } => {
                self.store.concerts.events.outdate(concert);
                match (ok, to) {
                    (false, _) => Some(Notice::NotHidden),
                    (true, false) => None,
                    (true, true) if artist.is_some() => Some(Notice::HiddenArtist),
                    (true, true) => Some(Notice::HiddenEvent),
                }
            }
        };
        if result == Err(Failure::SignedOut) {
            return;
        }
        let undo = match change {
            Change::Hide { concert, artist, to: true } if ok => Some(Change::Hide { concert, artist, to: false }),
            _ => None,
        };
        let undo = undo.map(|change| Action::Do(crate::Change::Concerts(change)));
        if let Some(notice) = notice {
            self.toasts.show(crate::Message::Concerts(notice), undo, now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Answer, Effect, Event, Message, Query, SavedPanels};

    fn uri(text: &str) -> Uri {
        Uri::parse(text).unwrap()
    }

    /// A concert that is open and loaded.
    fn open() -> (App, Uri) {
        let mut app = App::new(1440, &SavedPanels::default());
        app.handle(Event::SignedIn, 0.);
        let concert = uri("spotify:concert:evening");
        app.act(Action::Open(concert.clone()), 1.);
        let ask = Query::Concerts(Ask::Concert(concert.clone()));
        assert_eq!(app.act(Action::Want(ask.clone()), 1.), [Effect::Fetch(ask.clone())]);
        let details = ConcertDetails { uri: concert.clone(), title: "Evening".into(), ..Default::default() };
        app.handle(Event::Answer(ask, Ok(Answer::Concerts(Found::Concert(Box::new(details))))), 2.);
        (app, concert)
    }

    fn messages(app: &App) -> Vec<Message> {
        app.toasts.shown().iter().map(|t| t.text.clone()).collect()
    }

    #[test]
    fn a_name_in_an_address_has_letters_digits_and_dashes() {
        assert_eq!(segment("123", "North Shore, NO"), "123-North-Shore-NO");
        assert_eq!((segment("123", ""), segment("7", "R&B")), ("123".into(), "7-R-B".into()));
    }

    #[test]
    fn everything_chosen_is_in_the_address_and_comes_back_from_it() {
        let all = Chosen {
            place: Some(("123".into(), "North Shore".into())),
            genres: vec!["a1".into(), "b2".into()],
            genre: "R B".into(),
            days: Some(("2030-04-26".into(), "2030-04-28".into())),
            radius: Some(50),
        };
        let address = "/concerts/location/123-North-Shore/genre/a1-R-B\
                       ?startDate=2030-04-26&endDate=2030-04-28&radius=50&genres=a1&genres=b2";
        assert_eq!(all.location().to_string(), address);
        assert_eq!(Chosen::of(&Location::parse(address).unwrap()), all);
        assert_eq!(Chosen::default().location().to_string(), "/concerts");
        assert!(all.limited() && !Chosen { radius: Some(5), ..Default::default() }.limited());
        // Half a range and a place without a number are none.
        let odd = Location::parse("/concerts/location/nowhere?startDate=2030-02-30&endDate=2030-03-01").unwrap();
        assert_eq!(Chosen::of(&odd), Chosen::default());
    }

    #[test]
    fn days_have_numbers_and_weekends_start_on_friday() {
        for (text, number) in [("1970-01-01", 0), ("2000-02-29", 11_016), ("2030-04-23", 22_027)] {
            assert_eq!((day_number(text), &*day_text(number)), (Some(number), text));
        }
        for bad in ["2030-02-29", "2030-04-31", "2030-13-01", "soon", "2030-04"] {
            assert_eq!(day_number(bad), None, "{bad}");
        }
        let weeks = |today: &str, from_monday: bool| {
            weekends(day_number(today).unwrap(), from_monday)
                .map(|(from, to)| format!("{} {}", day_text(from), day_text(to)))
        };
        let of = |today: &str| weeks(today, false);
        // The 23rd of April 2030 is a Tuesday.
        assert_eq!(of("2030-04-23"), ["2030-04-26 2030-04-28", "2030-05-03 2030-05-05"]);
        assert_eq!(of("2030-04-27"), ["2030-04-27 2030-04-28", "2030-05-03 2030-05-05"], "Saturday");
        assert_eq!(of("2030-04-28"), ["2030-05-03 2030-05-05", "2030-05-10 2030-05-12"], "Sunday");
        for day in ["2030-04-22", "2030-04-23", "2030-04-27"] {
            assert_eq!(weeks(day, true), of(day), "only a Sunday differs");
        }
        assert_eq!(weeks("2030-04-28", true), ["2030-04-28 2030-04-28", "2030-05-03 2030-05-05"]);
    }

    #[test]
    fn the_feed_is_asked_for_around_the_chosen_place() {
        let at = |id: &str, hash: &str| gravify_model::concerts::Place {
            id: id.into(),
            geohash: hash.into(),
            ..Default::default()
        };
        let places = Places { home: Some(at("1", "aa")), asked: Some(at("2", "bb")) };
        assert_eq!(Chosen::default().filter(&places).place, Some(("1".into(), "aa".into())));
        let away = Chosen { place: Some(("2".into(), "".into())), genres: vec!["x".into()], ..Default::default() };
        assert_eq!(away.filter(&places).place, Some(("2".into(), "bb".into())));
        assert_eq!(away.filter(&places).genres, [uri("spotify:concept:x")]);
        assert_eq!(away.filter(&Places::default()).place, Some(("2".into(), "".into())));
        assert_eq!(Chosen::default().filter(&Places::default()), FeedFilter::default());
    }

    #[test]
    fn the_days_of_a_feed_go_on_once_for_each_page() {
        let mut app = App::new(1440, &SavedPanels::default());
        app.handle(Event::SignedIn, 0.);
        let filter = FeedFilter::default();
        let ask = Query::Concerts(Ask::Feed(filter.clone()));
        let more = |page: &str| Query::Concerts(Ask::More(filter.clone(), page.into()));
        let page = |day: &str, next: Option<&str>| {
            let day = gravify_model::concerts::FeedSection {
                key: day.into(),
                cards: vec![Default::default()],
                ..Default::default()
            };
            let feed = Feed { days: vec![day], next: next.map(Into::into), ..Default::default() };
            Ok(Answer::Concerts(Found::Feed(Box::new(feed))))
        };
        app.act(Action::Want(ask.clone()), 1.);
        app.handle(Event::Answer(ask, page("2030-04-23", Some("p2"))), 2.);
        // Other questions of the program may go out along with it.
        let asked = |out: Vec<Effect>| out.contains(&Effect::Fetch(more("p2")));
        assert!(asked(app.act(Action::Want(more("p2")), 3.)));
        assert!(app.act(Action::Want(more("p2")), 3.).is_empty() && app.store.concerts.loading_more(&filter));
        // It failed: what is there stays, and it can be asked for again.
        app.handle(Event::Answer(more("p2"), Err(Failure::Other)), 4.);
        assert!(asked(app.act(Action::Want(more("p2")), 5.)));
        app.handle(Event::Answer(more("p2"), page("2030-04-24", None)), 6.);
        let feed = app.store.concerts.feeds.view(&filter).ready().unwrap();
        assert_eq!((feed.days.len(), &feed.next), (2, &None));
        assert!(app.act(Action::Want(more("p2")), 7.).is_empty());
    }

    #[test]
    fn an_event_opens_its_own_page() {
        let (app, concert) = open();
        assert_eq!(app.page().to_string(), "/concert/evening");
        assert_eq!(&*app.store.known(&concert).unwrap().name, "Evening");
    }

    #[test]
    fn saving_an_event_shows_at_once_and_goes_back_when_it_is_refused() {
        let (mut app, concert) = open();
        let save = |to| crate::Change::Concerts(Change::Save { concert: concert.clone(), to });
        assert!(app.act(Action::Do(save(true)), 3.).contains(&Effect::Change(save(true))));
        assert!(app.saved_concert(&concert) && messages(&app).is_empty());
        app.handle(Event::Changed(save(true), Err(Failure::Other)), 4.);
        assert!(!app.saved_concert(&concert));
        assert_eq!(messages(&app), [Message::Concerts(Notice::NotSaved)]);

        app.act(Action::Do(save(true)), 20.);
        app.handle(Event::Changed(save(true), Ok(None)), 21.);
        assert!(app.saved_concert(&concert));
        assert_eq!(messages(&app), [Message::Concerts(Notice::Saved(true))]);
        // The page is asked for again, and what is there stays.
        let ask = Query::Concerts(Ask::Concert(concert.clone()));
        assert_eq!(app.act(Action::Want(ask.clone()), 22.), [Effect::Fetch(ask)]);
        assert!(app.store.concerts.events.view(&concert).ready().is_some());
    }

    #[test]
    fn not_interested_can_be_taken_back_for_seven_seconds() {
        let (mut app, concert) = open();
        let artist = Some(uri("spotify:artist:someone"));
        for (artist, notice) in [(None, Notice::HiddenEvent), (artist, Notice::HiddenArtist)] {
            let hide =
                |to| crate::Change::Concerts(Change::Hide { concert: concert.clone(), artist: artist.clone(), to });
            app.act(Action::Do(hide(true)), 30.);
            app.handle(Event::Changed(hide(true), Ok(None)), 31.);
            let toast = app.toasts.shown().last().unwrap().clone();
            assert_eq!((toast.text, toast.leaves_at), (Message::Concerts(notice), 38.));
            assert!(app.act(Action::ToastAction(toast.id), 32.).contains(&Effect::Change(hide(false))));
            app.handle(Event::Changed(hide(false), Err(Failure::Other)), 33.);
            assert_eq!(messages(&app).last(), Some(&Message::Concerts(Notice::NotHidden)));
            app.act(Action::Scrolled, 60.);
        }
    }

    #[test]
    fn a_signed_out_account_is_not_told_twice() {
        let (mut app, concert) = open();
        let save = crate::Change::Concerts(Change::Save { concert: concert.clone(), to: true });
        app.act(Action::Do(save.clone()), 3.);
        app.handle(Event::Changed(save, Err(Failure::SignedOut)), 4.);
        assert!(!app.saved_concert(&concert) && messages(&app).is_empty());
    }

    fn place(id: &str, name: &str) -> Place {
        Place { id: id.into(), name: name.into(), ..Default::default() }
    }

    /// The feed with its window for the place, for an account that is in the valley.
    fn moving() -> App {
        let mut app = App::new(1440, &SavedPanels::default());
        app.handle(Event::SignedIn, 0.);
        app.act(
            Action::Go(Location::parse("/concerts/location/2-Far?startDate=2030-04-26&endDate=2030-04-28").unwrap()),
            1.,
        );
        for (ask, found) in [
            (Ask::Home, Found::Home(Some(place("1", "Valley")))),
            (
                Ask::Places(Some("2".into())),
                Found::Places(Box::new(Places { home: Some(place("1", "Valley")), asked: Some(place("2", "Far")) })),
            ),
        ] {
            app.act(Action::Want(Query::Concerts(ask.clone())), 1.);
            app.handle(Event::Answer(Query::Concerts(ask), Ok(Answer::Concerts(found))), 1.);
        }
        app.act(Action::ShowDialog(Some(crate::Dialog::Concerts(Window::Place { account: false }))), 2.);
        app
    }

    #[test]
    fn a_new_place_of_the_account_closes_the_window_and_opens_its_feed() {
        let mut app = moving();
        let to = crate::Change::Concerts(Change::Place(Some(place("3", "North Shore"))));
        assert!(app.act(Action::Do(to.clone()), 3.).contains(&Effect::Change(to.clone())));
        assert_eq!(
            (app.store.concerts.placing, app.dialog.is_some()),
            (Placing::Sent, true),
            "it waits for the answer"
        );
        app.handle(Event::Changed(to, Ok(None)), 4.);
        assert_eq!((app.store.concerts.placing, app.dialog.is_none()), (Placing::Idle, true));
        assert_eq!(app.page().to_string(), "/concerts?startDate=2030-04-26&endDate=2030-04-28&radius=100");
        let home = app.store.concerts.home.view(&()).ready().unwrap().clone().unwrap();
        assert_eq!(&*home.name, "North Shore", "known before it is loaded again");
        let ask = Query::Concerts(Ask::Home);
        assert_eq!(app.act(Action::Want(ask.clone()), 5.), [Effect::Fetch(ask)]);
        assert!(messages(&app).is_empty(), "the official client says nothing");
    }

    #[test]
    fn a_refused_place_leaves_everything_as_it_was() {
        for to in [Some(place("3", "North Shore")), None] {
            let mut app = moving();
            let before = app.page().clone();
            let to = crate::Change::Concerts(Change::Place(to));
            app.act(Action::Do(to.clone()), 3.);
            app.handle(Event::Changed(to, Err(Failure::Other)), 4.);
            assert_eq!((app.store.concerts.placing, app.dialog.is_some()), (Placing::Refused, true));
            assert_eq!(app.page(), &before);
            assert_eq!(&*app.store.concerts.home.view(&()).ready().unwrap().as_ref().unwrap().name, "Valley");
        }
    }

    #[test]
    fn a_cleared_place_is_asked_for_again() {
        let mut app = moving();
        let clear = crate::Change::Concerts(Change::Place(None));
        app.act(Action::Do(clear.clone()), 3.);
        app.handle(Event::Changed(clear, Ok(None)), 4.);
        assert!(app.dialog.is_none());
        let ask = Query::Concerts(Ask::Home);
        assert_eq!(app.act(Action::Want(ask.clone()), 5.), [Effect::Fetch(ask)]);
    }

    #[test]
    fn the_place_of_the_account_is_not_part_of_the_address() {
        let home = place("1", "Valley");
        let far = Place { full: "Far, NO".into(), ..place("2", "Far") };
        let to = |at: &Place| Chosen::default().at(at, Some(&home)).location().to_string();
        assert_eq!((to(&home), to(&far)), ("/concerts".into(), "/concerts/location/2-Far-NO".into()));
        let distance = |km| Chosen { radius: Some(km), ..Default::default() }.distance();
        assert_eq!((distance(100), distance(25), distance(33)), (None, Some(25), None));
    }

    #[test]
    fn recent_places_stay_on_this_computer_until_the_account_leaves() {
        use crate::settings::Setting;
        let mut app = App::new(1440, &SavedPanels::default());
        app.handle(Event::SignedIn, 0.);
        let set = |app: &mut App, at: &Place, on| app.act(Action::Set(Setting::RecentPlace(at.clone(), on)), 1.);
        let (one, two) = (place("1", "Valley"), place("2", "Far"));
        assert_eq!(set(&mut app, &one, true), [Effect::SaveSettings]);
        set(&mut app, &two, true);
        assert!(set(&mut app, &one, true).is_empty(), "it is there already");
        assert_eq!(app.settings.recent_places, [one.clone(), two.clone()]);
        set(&mut app, &one, false);
        assert_eq!(app.settings.recent_places, [two]);
        assert!(app.settings.clear_account_state() && app.settings.recent_places.is_empty());
    }
}
