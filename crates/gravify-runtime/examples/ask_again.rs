//! How long a page and the rows of a list stay empty after the line has failed for a few seconds, with the real App and
//! Runtime and a made-up server. The window draws when something arrives or when the app says so. Nobody moves the mouse.
//!   ask_again recover          seconds until things are there, for different faults
//!   ask_again busy <seconds>   429: what the interface asks for and what reaches the server
use async_trait::async_trait;
use gravify_api::transport::{Transport, TransportRequest, TransportResponse};
use gravify_api::ApiError;
use gravify_model::Uri;
use gravify_runtime::{Runtime, RuntimeConfig};
use gravify_state::{Action, App, Effect, Query};
use serde_json::{json, Value};
use std::ops::Range;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
enum Fault {
    Cut,
    Status(u16),
    Busy(Option<u64>),
}

struct Server {
    began: Instant,
    trip: Duration,
    fault: Fault,
    /// Whether it fails at this second.
    down: Mutex<Box<dyn Fn(f64) -> bool + Send + Sync>>,
    seen: Mutex<usize>,
}

fn song(i: usize) -> Value {
    json!({ "__typename": "Track", "uri": format!("spotify:track:{i:022}"), "name": format!("{i}"),
        "artists": { "items": [] }, "playability": { "playable": true } })
}

#[async_trait]
impl Transport for Server {
    async fn send(&self, r: TransportRequest) -> Result<TransportResponse, ApiError> {
        let of = |name: &str| r.variables.as_ref().and_then(|v| v[name].as_u64()).unwrap_or(0) as usize;
        *self.seen.lock().unwrap() += 1;
        let down = (self.down.lock().unwrap())(self.began.elapsed().as_secs_f64());
        tokio::time::sleep(self.trip).await;
        if down {
            return match self.fault {
                Fault::Cut => Err(ApiError::Network("made up".into())),
                Fault::Busy(wait) => Err(ApiError::RateLimited { retry_after: wait.map(Duration::from_secs) }),
                Fault::Status(status) => {
                    Ok(TransportResponse { status, content_type: None, headers: Vec::new(), body: b"{}".to_vec() })
                }
            };
        }
        let uri = r.variables.as_ref().and_then(|v| v["uri"].as_str()).unwrap_or("spotify:playlist:p");
        let row = |i| json!({ "uid": format!("{i}"), "attributes": [], "itemV2": { "data": song(i) } });
        let rows: Vec<Value> = (of("offset")..(of("offset") + of("limit")).min(3_000)).map(row).collect();
        let content = json!({ "totalCount": 3_000, "items": rows });
        let body = json!({ "data": { "playlistV2":
            { "__typename": "Playlist", "uri": uri, "name": "Mix", "content": content } } });
        let body = serde_json::to_vec(&body).unwrap();
        Ok(TransportResponse { status: 200, content_type: None, headers: Vec::new(), body })
    }
}

fn list(name: &str) -> Query {
    Query::Playlist(Uri::playlist(name), 0)
}

struct Window {
    app: App,
    rt: Runtime,
    server: Arc<Server>,
    woken: Receiver<()>,
    began: Instant,
    shown: Vec<(Query, Range<usize>)>,
    asked: usize,
    frames: usize,
    _dir: tempfile::TempDir,
}

impl Window {
    fn new(fault: Fault, trip: u64) -> Self {
        let began = Instant::now();
        let server = Arc::new(Server {
            began,
            trip: Duration::from_millis(trip),
            fault,
            down: Mutex::new(Box::new(|_| false)),
            seen: Mutex::new(0),
        });
        let dir = tempfile::tempdir().unwrap();
        let mut config = RuntimeConfig::custom(server.clone(), true);
        config.settings_path = dir.path().join("settings.json");
        config.translation_dir = dir.path().join("translation");
        config.pictures.cache_dir = dir.path().join("pictures");
        config.time_zone = Some("UTC".into());
        let (wake, woken) = channel();
        let rt = Runtime::start(config, move || _ = wake.send(())).unwrap();
        let mut w = Self {
            app: App::new(1440, &Default::default()),
            rt,
            server,
            woken,
            began,
            shown: vec![(list("open"), 0..30)],
            asked: 0,
            frames: 0,
            _dir: dir,
        };
        w.live(10., |w| w.there("open", 0)).expect("the list opens");
        // Its own timer would draw a frame that helps the others.
        w.app.store.placed = Default::default();
        w
    }

    fn now(&self) -> f64 {
        self.began.elapsed().as_secs_f64()
    }

    fn send(&mut self, effects: Vec<Effect>) {
        for effect in effects.into_iter().filter(|e| matches!(e, Effect::Fetch(Query::Playlist(..)))) {
            self.asked += 1;
            self.rt.send(effect);
        }
    }

    /// Draws until `done`. Gives the seconds that took, or nothing after `most`.
    fn live(&mut self, most: f64, done: impl Fn(&Self) -> bool) -> Option<f64> {
        let from = self.now();
        let end = from + most;
        loop {
            for event in self.rt.drain_events() {
                let effects = self.app.handle(event, self.began.elapsed().as_secs_f64());
                self.send(effects);
            }
            self.frames += 1;
            for (query, rows) in self.shown.clone() {
                let effects = self.app.act(Action::WantRows(query, rows), self.began.elapsed().as_secs_f64());
                self.send(effects);
            }
            let now = self.now();
            if done(self) {
                return Some(now - from);
            }
            let wake = self.app.next_change(now).map_or(end, |at| at.min(end));
            match self.woken.recv_timeout(Duration::from_secs_f64((wake - now).max(0.))) {
                Err(RecvTimeoutError::Timeout) if self.now() >= end => return None,
                _ => while self.woken.try_recv().is_ok() {},
            }
        }
    }

    fn there(&self, name: &str, row: usize) -> bool {
        self.app.store.playlists.view(&Uri::playlist(name)).ready().is_some_and(|l| l.rows.get(row).is_some())
    }

    fn down(&self, down: impl Fn(f64) -> bool + Send + Sync + 'static) {
        *self.server.down.lock().unwrap() = Box::new(down);
    }
}

fn recover() {
    let say = |t: Option<f64>| t.map_or("not in 40 s".into(), |t| format!("{t:.1} s"));
    let mut runs = Vec::new();
    for (what, fault) in [
        ("cut", Fault::Cut),
        ("500", Fault::Status(500)),
        ("429", Fault::Busy(None)),
        ("429, retry after 1 s", Fault::Busy(Some(1))),
    ] {
        runs.extend([(35, 2., false), (35, 5., false), (600, 2., false), (35, 3., true)].map(|run| (what, fault, run)));
    }
    // They only wait, so all go at once.
    let threads: Vec<_> = runs
        .into_iter()
        .map(|(what, fault, (trip, secs, again))| {
            std::thread::spawn(move || {
                let mut w = Window::new(fault, trip);
                let from = w.now();
                w.down(move |now| {
                    now >= from && if again { (now - from) % (2. * secs) < secs } else { now < from + secs }
                });
                // The list is scrolled to where nothing is yet, and beside it a page opens for the first time.
                w.shown = vec![(list("open"), 1500..1530), (list("new"), 0..30)];
                (w.asked, w.frames) = (0, 0);
                let (mut rows, mut page) = (None, None);
                while rows.is_none() || page.is_none() {
                    let (r, p) = (rows.is_none(), page.is_none());
                    let left = 40. - (w.now() - from);
                    if w.live(left, move |w| r && w.there("open", 1500) || p && w.there("new", 0)).is_none() {
                        break;
                    }
                    let took = Some(w.now() - from);
                    rows = rows.or(took.filter(|_| w.there("open", 1500)));
                    page = page.or(took.filter(|_| w.there("new", 0)));
                }
                let down = format!("{secs} s{}", if again { " down, 3 s up, ..." } else { "" });
                format!(
                    "{what:<21} {down:<22} trip {trip:>3} ms: rows {:<12} page {:<12} requests {:>3}, frames {}",
                    say(rows),
                    say(page),
                    w.asked,
                    w.frames
                )
            })
        })
        .collect();
    println!("seconds since the line went down");
    for t in threads {
        println!("{}", t.join().unwrap());
    }
}

/// Five lists on the screen, each scrolled to rows that are not there: as many questions as a page with its panels has.
fn busy(seconds: f64) {
    let threads = [Some(5), Some(1), None].map(|wait| {
        std::thread::spawn(move || {
            let mut w = Window::new(Fault::Busy(wait), 35);
            w.down(|_| true);
            w.shown = ["open", "a", "b", "c", "d"].map(|name| (list(name), 1500..1530)).into();
            (w.asked, w.frames, *w.server.seen.lock().unwrap()) = (0, 0, 0);
            let from = w.now();
            // As while a song plays: a frame every second.
            while w.now() - from < seconds {
                w.live(1., |_| false);
            }
            let seen = *w.server.seen.lock().unwrap();
            format!("429, retry after {wait:?}: in {seconds} s the interface asks {} times, {seen} requests reach the server", w.asked)
        })
    });
    for t in threads {
        println!("{}", t.join().unwrap());
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("recover") => recover(),
        Some("busy") => busy(args.next().map_or(120., |s| s.parse().unwrap())),
        _ => eprintln!("recover | busy <seconds>"),
    }
}
