//! What did not come is asked for again by itself: soon, then less and less often, and only while somebody sees the gap.
//! The window here is one that nobody touches. It draws when something has arrived or when the app says so, and never else.

use gravify_model::{HomePage, Playlist, PlaylistItem, PlaylistItemContent, Uri};
use gravify_state::{Action, Answer, App, Effect, Event, Failure, Location, Query, Route, SavedPanels};
use std::ops::Range;

const SONGS: usize = 3_000;
const HOUR: f64 = 3600.;

type Said = Result<(), Failure>;
type Server = Box<dyn Fn(&Query, f64) -> Said>;

struct Window {
    app: App,
    now: f64,
    /// What the page wants in every frame.
    shown: Vec<(Query, Option<Range<usize>>)>,
    server: Server,
    trip: f64,
    coming: Vec<(f64, Query, Result<Answer, Failure>)>,
    wake: Option<f64>,
    frames: usize,
    asked: Vec<(f64, Query)>,
}

fn list() -> Query {
    Query::Playlist(Uri::playlist("p"), 0)
}

/// The rows somebody has scrolled to.
fn rows() -> Query {
    Query::Playlist(Uri::playlist("p"), 1500)
}

fn home() -> Query {
    Query::Home(None)
}

fn answer(query: &Query) -> Answer {
    let row = |i: usize| PlaylistItem {
        uid: i.to_string().into(),
        added_at: None,
        added_by: None,
        content: PlaylistItemContent::Track(Box::default()),
        mix: Default::default(),
    };
    match query {
        Query::Playlist(_, at) => Answer::Playlist(Box::new(Playlist {
            total_count: SONGS as u64,
            items: (*at..(at + 100).min(SONGS)).map(row).collect(),
            ..Default::default()
        })),
        _ => Answer::Home(HomePage::default()),
    }
}

impl Window {
    fn new(server: impl Fn(&Query, f64) -> Said + 'static) -> Self {
        let mut app = App::new(1920, &SavedPanels::default());
        app.handle(Event::SignedIn, 0.);
        // It has pauses and a test of its own.
        app.store.placed = Default::default();
        Self {
            app,
            now: 0.,
            shown: Vec::new(),
            server: Box::new(server),
            trip: 0.1,
            coming: Vec::new(),
            wake: None,
            frames: 0,
            asked: Vec::new(),
        }
    }

    /// The list is open, a second has passed, and somebody has scrolled to where nothing is yet. No frame was drawn since.
    fn scrolled(server: impl Fn(&Query, f64) -> Said + 'static) -> Self {
        let mut w = Self::new(server);
        w.shown = vec![(list(), Some(0..30))];
        w.frame();
        w.live(1.);
        assert!(w.there(0));
        w.forget();
        w.shown = vec![(list(), Some(1500..1530))];
        w
    }

    /// The same, with a second page that was never there.
    fn scrolled_and_home(server: impl Fn(&Query, f64) -> Said + 'static) -> Self {
        let mut w = Self::scrolled(server);
        w.shown.push((home(), None));
        w
    }

    fn take(&mut self, effects: Vec<Effect>) {
        for effect in effects {
            let Effect::Fetch(query) = effect else { continue };
            self.asked.push((self.now, query.clone()));
            let answer = (self.server)(&query, self.now).map(|()| answer(&query));
            self.coming.push((self.now + self.trip, query, answer));
        }
    }

    fn act(&mut self, action: Action) {
        let effects = self.app.act(action, self.now);
        self.take(effects);
    }

    fn frame(&mut self) {
        self.frames += 1;
        for (query, rows) in self.shown.clone() {
            self.act(match rows {
                Some(rows) => Action::WantRows(query, rows),
                None => Action::Want(query),
            });
        }
        self.wake = self.app.next_change(self.now);
    }

    fn hear(&mut self) {
        let now = self.now;
        let (due, later) = std::mem::take(&mut self.coming).into_iter().partition(|c| c.0 <= now);
        self.coming = later;
        for (_, query, answer) in Vec::into_iter(due) {
            let effects = self.app.handle(Event::Answer(query, answer), now);
            self.take(effects);
        }
    }

    fn live(&mut self, seconds: f64) {
        let end = self.now + seconds;
        let mut at_once = 0;
        while let Some(at) = self.coming.iter().map(|c| c.0).chain(self.wake).min_by(f64::total_cmp) {
            if at > end {
                break;
            }
            at_once = if at > self.now { 0 } else { at_once + 1 };
            assert!(at_once < 5, "frames without end at {at}");
            self.now = at.max(self.now);
            self.hear();
            self.frame();
        }
        self.now = end;
    }

    /// Lets time pass until `there`, looked at ten times a second.
    #[track_caller]
    fn until(&mut self, most: f64, there: impl Fn(&Self) -> bool) {
        let from = self.now;
        while !there(self) {
            assert!(self.now - from < most, "still empty after {most} s, asked at {:?}", self.asked);
            self.live(0.1);
        }
    }

    fn there(&self, row: usize) -> bool {
        self.app.store.playlists.view(&Uri::playlist("p")).ready().is_some_and(|l| l.rows.get(row).is_some())
    }

    fn home(&self) -> bool {
        self.app.store.home.view(&None).ready().is_some()
    }

    fn count(&self, query: &Query) -> usize {
        self.asked.iter().filter(|(_, q)| q == query).count()
    }

    fn forget(&mut self) {
        self.asked.clear();
        self.frames = 0;
    }
}

/// It fails in this way for so many seconds, from the first one on.
fn down(failure: Failure, seconds: f64) -> impl Fn(&Query, f64) -> Said {
    move |_, now| if (1. ..1. + seconds).contains(&now) { Err(failure) } else { Ok(()) }
}

const FAILURES: [Failure; 5] =
    [Failure::Other, Failure::Offline, Failure::Busy(None), Failure::Busy(Some(1)), Failure::Busy(Some(5))];

#[test]
fn rows_that_failed_come_once_the_line_is_fine() {
    for failure in FAILURES {
        for trip in [0.035, 0.6] {
            let mut w = Window::scrolled(down(failure, 2.));
            w.trip = trip;
            w.frame();
            // Who is told to wait and not for how long waits a minute.
            w.until(if failure == Failure::Busy(None) { 63. } else { 8. }, |w| w.there(1500));
        }
    }
}

#[test]
fn a_page_that_failed_wakes_the_window() {
    let mut w = Window::new(|_, now| if now < 5. { Err(Failure::Other) } else { Ok(()) });
    w.shown = vec![(home(), None)];
    w.frame();
    w.until(7., Window::home);
}

#[test]
fn a_server_that_says_five_seconds_is_not_asked_every_five_seconds() {
    let mut w = Window::new(|_, _| Err(Failure::Busy(Some(5))));
    w.shown = vec![(home(), None)];
    // As while a song plays: a frame every second.
    for _ in 0..200 {
        w.now += 1.;
        w.hear();
        w.frame();
    }
    let times: Vec<f64> = w.asked.iter().map(|a| a.0).collect();
    let waits: Vec<f64> = times.windows(2).map(|t| t[1] - t[0]).collect();
    // The answer is heard in the frame after the question.
    assert_eq!(waits[..6], [6., 6., 9., 17., 33., 65.]);
}

/// Requests and frames in an hour of made-up time, with a page and rows that never came.
#[test]
fn an_hour_of_a_server_that_fails_is_quiet() {
    for failure in FAILURES {
        let mut w = Window::scrolled_and_home(down(failure, 2. * HOUR));
        w.frame();
        w.live(HOUR);
        println!("{failure:?}: {} requests and {} frames in an hour", w.asked.len(), w.frames);
        for query in [home(), rows()] {
            let n = w.count(&query);
            assert!((50..=62).contains(&n), "{failure:?}: {query:?} {n} times");
        }
        // One frame for a question, one for its answer, and the list itself is read again when it is old.
        assert!(w.frames <= 2 * w.asked.len() + 2 && w.asked.len() <= 3 * 62, "{failure:?}: {}", w.asked.len());
    }
}

#[test]
fn what_does_not_exist_is_never_asked_for_again() {
    for failure in [Failure::NotFound, Failure::SignedOut] {
        let mut w = Window::scrolled_and_home(down(failure, 2. * HOUR));
        w.frame();
        w.live(600.);
        assert_eq!(w.wake, None, "{failure:?}");
        for _ in 0..100 {
            w.now += 0.05;
            w.frame();
        }
        assert_eq!((w.count(&home()), w.count(&rows())), (1, 1), "{failure:?}");
    }
}

#[test]
fn try_again_does_not_wait() {
    let mut w = Window::scrolled_and_home(down(Failure::Other, HOUR));
    w.frame();
    w.live(20.);
    w.forget();
    w.act(Action::TryAgain);
    w.frame();
    assert_eq!((w.count(&home()), w.count(&rows())), (1, 1));
}

#[test]
fn only_what_is_on_the_screen_asks_and_wakes() {
    // Somebody goes to another page, or scrolls back, before the next try.
    for next in [Vec::new(), vec![(list(), Some(0..30))]] {
        let mut w = Window::scrolled_and_home(down(Failure::Other, HOUR));
        w.frame();
        w.live(1.);
        assert!(w.wake.is_some());
        w.act(Action::Go(Location::from(Route::WhatsNew)));
        w.shown = next;
        w.frame();
        w.forget();
        w.live(20.);
        assert_eq!((w.asked.len(), w.wake), (0, None));
    }
}

#[test]
fn nothing_wakes_the_window_without_a_connection_or_an_account() {
    let mut w = Window::scrolled_and_home(down(Failure::Other, HOUR));
    w.frame();
    w.live(0.5);
    w.app.handle(Event::Online(false), w.now);
    w.frame();
    assert_eq!(w.wake, None);
    // Its return is what counts.
    w.app.handle(Event::Online(true), w.now);
    w.forget();
    w.frame();
    assert_eq!((w.count(&home()), w.count(&rows())), (1, 1));
    w.live(0.5);
    assert!(w.wake.is_some());
    w.app.handle(Event::SignedOut, w.now);
    w.forget();
    w.frame();
    assert_eq!((w.asked.len(), w.wake), (0, None));
}

/// A hidden window draws nothing. When it is shown again, its first frame asks for what is overdue.
#[test]
fn a_window_that_was_hidden_catches_up_at_once() {
    let mut w = Window::scrolled_and_home(down(Failure::Other, 60.));
    w.frame();
    w.now += 0.5;
    w.hear();
    w.now += 300.;
    w.forget();
    w.frame();
    assert_eq!((w.count(&home()), w.count(&rows())), (1, 1));
}

#[test]
fn one_page_that_always_fails_stays_alone() {
    let mut w = Window::scrolled(|q, _| if *q == rows() { Err(Failure::Other) } else { Ok(()) });
    w.shown = vec![(list(), Some(1350..1650))];
    w.frame();
    w.until(1., |w| w.there(1400) && w.there(1600));
    w.live(HOUR);
    assert!(!w.there(1500));
    // The others are read again when they are old and a frame is drawn. That does not start the pauses anew.
    let bad = w.count(&rows());
    assert!((50..=62).contains(&bad), "{bad} times");
}

/// Another page says that the list has changed, and then only the first one does not come. A sorted list needs it.
#[test]
fn the_first_page_comes_too_when_it_alone_has_failed() {
    let mut w =
        Window::scrolled(|q, now| if *q == list() && (1. ..11.).contains(&now) { Err(Failure::Other) } else { Ok(()) });
    w.frame();
    let Some((_, query, Ok(Answer::Playlist(mut other)))) = w.coming.pop() else { panic!() };
    other.total_count -= 1;
    w.coming.push((1.1, query, Ok(Answer::Playlist(other))));
    w.live(5.);
    let first = |w: &Window| {
        w.app.store.playlists.view(&Uri::playlist("p")).ready().is_some_and(|l| l.rows.missing().start > 0)
    };
    assert!(!first(&w) && w.count(&list()) > 1);
    w.until(20., first);
}

#[test]
fn a_page_that_is_too_short_is_asked_for_again() {
    let mut w = Window::scrolled(|_, _| Ok(()));
    w.frame();
    let Some((_, query, Ok(Answer::Playlist(mut short)))) = w.coming.pop() else { panic!() };
    short.items.pop();
    w.coming.push((1.1, query, Ok(Answer::Playlist(short))));
    w.live(1.);
    assert!(!w.there(1500));
    w.until(2., |w| w.there(1500));
}

/// One to six seconds with a connection, one to six without, again and again.
#[test]
fn a_connection_that_comes_and_goes_fills_the_page_all_the_same() {
    let mut took = Vec::new();
    for seed in 1..=200_u64 {
        let mut state = seed;
        let mut turns = vec![1.];
        for _ in 0..400 {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            turns.push(turns.last().unwrap() + 1. + (state >> 33) as f64 % 5_000. / 1_000.);
        }
        let up = move |now: f64| turns.iter().filter(|t| **t <= now).count() % 2 == 0;
        let mut w = Window::scrolled_and_home(move |_, now| if up(now) { Ok(()) } else { Err(Failure::Other) });
        w.frame();
        w.until(400., |w| w.there(1500) && w.home());
        assert!(w.asked.len() <= 24, "{} requests", w.asked.len());
        took.push(w.now - 1.);
    }
    took.sort_by(f64::total_cmp);
    println!("it comes and goes: there after {:.0} s in the middle, {:.0} s at the most", took[100], took[199]);
    assert!(took[100] < 16. && took[180] < 128.);
}
