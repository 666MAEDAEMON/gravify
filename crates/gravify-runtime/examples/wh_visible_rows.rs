//! A long list is scrolled, and the time until the rows on the screen are there is taken. The real App and Runtime do the
//! work, only the server is made up. As in the window, there is a frame while the list moves, and after that only when the
//! runtime says that something has arrived.
//!   wh_visible_rows [pull] [slow] [huge] [other] [wheel] [sort] [trouble]
use gravify_api::transport::{Transport, TransportRequest, TransportResponse};
use gravify_api::ApiError;
use gravify_model::{SearchTab, Uri};
use gravify_runtime::{Runtime, RuntimeConfig};
use gravify_state::{Action, App, Event, Query, Rows};
use serde_json::{json, Value};
use std::ops::Range;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const FRAME: f64 = 1. / 120.;
/// Rows of 56 points in a view of 1,000.
const VIEW: usize = 18;
const AHEAD: usize = 20;
/// Longer than any of these waits. What is not there by then does not come.
const GIVE_UP: Duration = Duration::from_secs(100);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Trouble {
    None,
    /// One request is told to come back after a second.
    Busy,
    /// No connection from the middle of the pull on, for 400 ms.
    Offline,
}

struct Server {
    total: usize,
    wait: Duration,
    pages: AtomicUsize,
    trouble: Mutex<(Trouble, Option<Instant>)>,
}

fn song(i: usize) -> Value {
    json!({ "__typename": "Track", "uri": format!("spotify:track:{i:022}"), "name": format!("Song number {i}"),
        "artists": { "items": [{ "uri": "spotify:artist:x", "profile": { "name": "Band" } }] },
        "albumOfTrack": { "uri": "spotify:album:x", "name": "Record", "coverArt": { "sources": [] } },
        "duration": { "totalMilliseconds": 180_000 }, "trackDuration": { "totalMilliseconds": 180_000 },
        "playability": { "playable": true, "reason": "PLAYABLE" } })
}

#[async_trait::async_trait]
impl Transport for Server {
    async fn send(&self, r: TransportRequest) -> Result<TransportResponse, ApiError> {
        let of = |name: &str| r.variables.as_ref().and_then(|v| v[name].as_u64()).unwrap_or(0) as usize;
        let rows = of("offset")..(of("offset") + of("limit")).min(self.total);
        let what = r.operation.clone().unwrap_or_default();
        let list = ["fetchPlaylist", "fetchLibraryTracks", "searchTracks"].contains(&what.as_str());
        self.pages.fetch_add(usize::from(list), Ordering::Relaxed);
        {
            let mut now = self.trouble.lock().unwrap();
            match *now {
                (Trouble::Busy, Some(from)) if list && from <= Instant::now() => {
                    now.0 = Trouble::None;
                    return Err(ApiError::RateLimited { retry_after: Some(Duration::from_secs(1)) });
                }
                (Trouble::Offline, Some(from))
                    if from <= Instant::now() && from.elapsed() < Duration::from_millis(400) =>
                {
                    return Err(ApiError::Offline("made up".into()));
                }
                _ => {}
            }
        }
        tokio::time::sleep(self.wait).await;
        let total = self.total;
        let body = match what.as_str() {
            "fetchPlaylist" => {
                let row = |i| json!({ "uid": format!("{i:016x}"), "attributes": [], "itemV2": { "data": song(i) } });
                json!({ "data": { "playlistV2": { "__typename": "Playlist", "uri": "spotify:playlist:p", "name": "Mix",
                    "content": { "totalCount": total, "items": rows.map(row).collect::<Vec<_>>() } } } })
            }
            "fetchLibraryTracks" => {
                let row = |i| json!({ "track": { "_uri": format!("spotify:track:{i:022}"), "data": song(i) } });
                json!({ "data": { "me": { "library": { "tracks":
                    { "totalCount": total, "items": rows.map(row).collect::<Vec<_>>() } } } } })
            }
            "searchTracks" => {
                let row = |i| json!({ "item": { "data": song(i) } });
                json!({ "data": { "searchV2": { "tracksV2":
                    { "totalCount": total, "items": rows.map(row).collect::<Vec<_>>() } } } })
            }
            _ => json!({ "data": {} }),
        };
        let body = serde_json::to_vec(&body).unwrap();
        Ok(TransportResponse { status: 200, content_type: None, headers: Vec::new(), body })
    }
}

/// The window without its pictures.
struct Screen {
    app: App,
    rt: Runtime,
    server: Arc<Server>,
    query: Query,
    woken: Receiver<()>,
    began: Instant,
    /// The answer to this one came.
    other: Option<(Query, Option<Instant>)>,
    _dir: tempfile::TempDir,
}

impl Screen {
    /// The list is open and its first page is there.
    fn open(query: &Query, total: usize, wait: u64) -> Self {
        let trouble = Mutex::new((Trouble::None, None));
        let server = Arc::new(Server { total, wait: Duration::from_millis(wait), pages: AtomicUsize::new(0), trouble });
        let dir = tempfile::tempdir().unwrap();
        let mut config = RuntimeConfig::custom(server.clone(), true);
        config.settings_path = dir.path().join("settings.json");
        config.translation_dir = dir.path().join("translation");
        config.pictures.cache_dir = dir.path().join("pictures");
        config.time_zone = Some("UTC".into());
        config.offline_probe_delay = Duration::from_millis(300);
        let (wake, woken) = channel();
        let rt = Runtime::start(config, move || {
            let _ = wake.send(());
        })
        .unwrap();
        let (app, query) = (App::new(1440, &Default::default()), query.clone());
        let mut s = Self { app, rt, server, query, woken, began: Instant::now(), other: None, _dir: dir };
        s.settle(0);
        assert!(s.there(0..VIEW), "the first page did not come");
        // What the start asks for is out of the way.
        std::thread::sleep(Duration::from_millis(2 * wait + 100));
        s.frame(0);
        s.server.pages.store(0, Ordering::Relaxed);
        s
    }

    fn there(&self, rows: Range<usize>) -> bool {
        fn all<T>(list: &Rows<T>, mut rows: Range<usize>) -> bool {
            rows.all(|i| list.get(i).is_some())
        }
        let store = &self.app.store;
        match &self.query {
            Query::Playlist(uri, _) => store.playlists.view(uri).ready().is_some_and(|l| all(&l.rows, rows)),
            Query::LikedSongs(_) => store.liked.view(&()).ready().is_some_and(|l| all(&l.rows, rows)),
            Query::Search(text, tab, _) => {
                store.search.view(&(text.clone(), *tab)).ready().is_some_and(|l| all(&l.rows, rows))
            }
            _ => false,
        }
    }

    fn act(&mut self, action: Action) {
        let effects = self.app.act(action, self.began.elapsed().as_secs_f64());
        self.rt.send_all(effects);
    }

    fn news(&mut self) {
        for event in self.rt.drain_events() {
            if let (Event::Answer(q, _), Some((other, at @ None))) = (&event, &mut self.other) {
                if q == other {
                    *at = Some(Instant::now());
                }
            }
            let effects = self.app.handle(event, self.began.elapsed().as_secs_f64());
            self.rt.send_all(effects);
        }
    }

    fn frame(&mut self, top: usize) {
        self.news();
        let rows = top.saturating_sub(AHEAD)..(top + VIEW + AHEAD).min(self.server.total);
        self.act(Action::WantRows(self.query.clone(), rows));
    }

    /// Nothing moves any more. The time until the rows in view are there.
    fn settle(&mut self, top: usize) -> Option<f64> {
        let from = Instant::now();
        self.frame(top);
        while !self.there(top..top + VIEW) {
            self.woken.recv_timeout(GIVE_UP.checked_sub(from.elapsed())?).ok()?;
            self.frame(top);
        }
        Some(from.elapsed().as_secs_f64() * 1e3)
    }

    /// Frames for `takes` seconds. `at` gives the first row in view for a time from 0 to 1. Returns how many
    /// milliseconds some row in view was missing.
    fn scroll(&mut self, takes: f64, at: impl Fn(f64) -> usize) -> f64 {
        let (from, frames) = (Instant::now(), (takes / FRAME) as usize);
        let mut missing = 0;
        for f in 1..=frames {
            std::thread::sleep(Duration::from_secs_f64(f as f64 * FRAME).saturating_sub(from.elapsed()));
            let top = at(f as f64 / frames as f64);
            self.frame(top);
            missing += usize::from(!self.there(top..top + VIEW));
        }
        missing as f64 * FRAME * 1e3
    }

    fn pull(&mut self, takes: f64) -> usize {
        let last = self.server.total - VIEW;
        self.scroll(takes, |t| (last as f64 * t) as usize);
        last
    }
}

fn say(what: &str, value: Option<f64>, pages: usize) {
    let value = value.map_or("never".into(), |v| format!("{v:.0}"));
    println!("{what}\t{value}\t{pages}");
}

fn playlist() -> Query {
    Query::Playlist(Uri::playlist("p"), 0)
}

fn search() -> Query {
    Query::Search("x".into(), SearchTab::Tracks, 0)
}

fn pulled(query: &Query, name: &str, total: usize, wait: u64, takes: f64) {
    let mut s = Screen::open(query, total, wait);
    let last = s.pull(takes);
    let value = s.settle(last);
    let what = format!("{name}, {total} rows, {wait} ms, pulled in {takes} s: until the last rows are there");
    say(&what, value, s.server.pages.load(Ordering::Relaxed));
}

fn pull() {
    for wait in [50, 100, 300] {
        pulled(&playlist(), "playlist", 1_000, wait, 1.);
        pulled(&playlist(), "playlist", 10_000, wait, 1.);
    }
    pulled(&playlist(), "playlist", 10_000, 300, 3.);
    pulled(&Query::LikedSongs(0), "liked songs", 10_000, 100, 1.);
    pulled(&search(), "songs of a search", 1_000, 100, 1.);
    pulled(&playlist(), "playlist", 50_000, 50, 1.);
}

fn slow() {
    pulled(&playlist(), "playlist", 1_000, 600, 1.);
    pulled(&playlist(), "playlist", 10_000, 600, 1.);
}

fn huge() {
    pulled(&playlist(), "playlist", 50_000, 100, 1.);
    pulled(&playlist(), "playlist", 50_000, 300, 1.);
}

/// Something else is asked for when the pull ends.
fn other() {
    for wait in [100, 300] {
        let mut s = Screen::open(&playlist(), 10_000, wait);
        let last = s.pull(1.);
        let (query, from) = (Query::Track(Uri::track("other")), Instant::now());
        s.other = Some((query.clone(), None));
        s.act(Action::Want(query));
        while s.other.as_ref().is_some_and(|o| o.1.is_none()) && s.woken.recv_timeout(GIVE_UP).is_ok() {
            s.frame(last);
        }
        let took = s.other.as_ref().and_then(|o| o.1).map(|at| (at - from).as_secs_f64() * 1e3);
        say(
            &format!("{wait} ms: another page opened when the pull ends"),
            took,
            s.server.pages.load(Ordering::Relaxed),
        );
    }
}

/// Points per second: a wheel turned fast, and one that is thrown.
fn wheel() {
    for (query, name) in [(playlist(), "playlist"), (search(), "songs of a search")] {
        for (speed, wait) in [(4_000., 100), (4_000., 600), (12_000., 100), (12_000., 600)] {
            let mut s = Screen::open(&query, 10_000, wait);
            let missing = s.scroll(3., |t| (t * 3. * speed / 56.) as usize);
            let rest = s.settle((3. * speed / 56.) as usize);
            let value = rest.map(|r| missing + r);
            let what = format!("{name}, {wait} ms, wheel at {speed} points/s for 3 s: rows in view missing");
            say(&what, value, s.server.pages.load(Ordering::Relaxed));
        }
    }
}

/// The list is sorted at the end of the pull, which takes all pages.
fn sort() {
    for (pulls, wait) in [(false, 100), (true, 100), (true, 300)] {
        let mut s = Screen::open(&playlist(), 10_000, wait);
        if pulls {
            s.pull(1.);
        }
        let from = Instant::now();
        loop {
            s.news();
            let list = s.app.store.playlists.view(&Uri::playlist("p")).ready().unwrap();
            let missing = (!list.rows.is_complete()).then(|| list.rows.missing());
            let Some(missing) = missing else { break };
            s.act(Action::WantRows(s.query.clone(), missing));
            s.woken.recv_timeout(GIVE_UP).unwrap();
        }
        let what =
            format!("{wait} ms, sorted {}: until all pages are there", if pulls { "after a pull" } else { "at once" });
        say(&what, Some(from.elapsed().as_secs_f64() * 1e3), s.server.pages.load(Ordering::Relaxed));
    }
}

fn trouble() {
    for (kind, from) in [(Trouble::Busy, 0.5), (Trouble::Busy, 0.95), (Trouble::Offline, 0.5), (Trouble::Offline, 0.95)]
    {
        let mut s = Screen::open(&playlist(), 10_000, 100);
        *s.server.trouble.lock().unwrap() = (kind, Some(Instant::now() + Duration::from_secs_f64(from)));
        let last = s.pull(1.);
        let mut value = None;
        // A page that failed is asked for again when the connection is back, or by a click.
        let until = Instant::now();
        s.frame(last);
        while until.elapsed() < Duration::from_secs(8) {
            if s.there(last..last + VIEW) {
                value = Some(until.elapsed().as_secs_f64() * 1e3);
                break;
            }
            if s.woken.recv_timeout(Duration::from_secs(1)).is_ok() {
                s.frame(last);
            }
        }
        let what = format!("100 ms, {kind:?} after {from} s of the pull: until the last rows are there");
        say(&what, value, s.server.pages.load(Ordering::Relaxed));
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    for (name, run) in [
        ("pull", pull as fn()),
        ("slow", slow),
        ("huge", huge),
        ("other", other),
        ("wheel", wheel),
        ("sort", sort),
        ("trouble", trouble),
    ] {
        if args.is_empty() || args.iter().any(|a| a == name) {
            run();
        }
    }
}
