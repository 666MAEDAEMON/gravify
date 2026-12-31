//! A long list is scrolled with the real App and Runtime and a made-up server. As in the window, the rows in view are asked
//! for in every frame, and once nothing moves there is a frame only when something has arrived.

use async_trait::async_trait;
use gravify_api::transport::{Transport, TransportRequest, TransportResponse};
use gravify_api::ApiError;
use gravify_model::{SearchTab, Uri};
use gravify_runtime::{Runtime, RuntimeConfig};
use gravify_state::{Action, App, Query};
use serde_json::{json, Value};
use std::ops::Range;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tempfile::TempDir;

const VIEW: usize = 18;
const AHEAD: usize = 20;

#[derive(Default)]
struct Now {
    total: usize,
    /// The first row of each page in the order in which it was sent.
    sent: Vec<usize>,
    wait: Duration,
    offline: bool,
    /// So many requests are turned away, with the seconds to wait.
    busy: (usize, u64),
}

#[derive(Default)]
struct Server(Mutex<Now>);

fn song(i: usize) -> Value {
    json!({ "__typename": "Track", "uri": format!("spotify:track:{i:022}"), "name": format!("{i}"),
        "artists": { "items": [] }, "playability": { "playable": true } })
}

#[async_trait]
impl Transport for Server {
    async fn send(&self, r: TransportRequest) -> Result<TransportResponse, ApiError> {
        let of = |name: &str| r.variables.as_ref().and_then(|v| v[name].as_u64()).unwrap_or(0) as usize;
        let what = r.operation.clone().unwrap_or_default();
        let list = ["fetchPlaylist", "searchTracks"].contains(&what.as_str());
        let (wait, total) = {
            let mut now = self.0.lock().unwrap();
            if now.offline {
                return Err(ApiError::Offline("made up".into()));
            }
            if list {
                now.sent.push(of("offset"));
                if now.busy.0 > 0 {
                    now.busy.0 -= 1;
                    return Err(ApiError::RateLimited { retry_after: Some(Duration::from_secs(now.busy.1)) });
                }
            }
            (now.wait, now.total)
        };
        tokio::time::sleep(wait).await;
        let rows = of("offset")..(of("offset") + of("limit")).min(total);
        let body = match what.as_str() {
            "fetchPlaylist" => {
                let row = |i| json!({ "uid": format!("{i}"), "attributes": [], "itemV2": { "data": song(i) } });
                let content = json!({ "totalCount": total, "items": rows.map(row).collect::<Vec<_>>() });
                json!({ "data": { "playlistV2":
                    { "__typename": "Playlist", "uri": "spotify:playlist:p", "name": "Mix", "content": content } } })
            }
            "searchTracks" => {
                let row = |i| json!({ "item": { "data": song(i) } });
                let tracks = json!({ "totalCount": total, "items": rows.map(row).collect::<Vec<_>>() });
                json!({ "data": { "searchV2": { "tracksV2": tracks } } })
            }
            _ => json!({ "data": {} }),
        };
        let body = serde_json::to_vec(&body).unwrap();
        Ok(TransportResponse { status: 200, content_type: None, headers: Vec::new(), body })
    }
}

struct Screen {
    app: App,
    rt: Runtime,
    server: Arc<Server>,
    query: Query,
    woken: Receiver<()>,
    began: Instant,
    _dir: TempDir,
}

impl Screen {
    fn open(query: Query, total: usize, wait: u64) -> Self {
        let server =
            Arc::new(Server(Mutex::new(Now { total, wait: Duration::from_millis(wait), ..Default::default() })));
        let dir = TempDir::new().unwrap();
        let mut config = RuntimeConfig::custom(server.clone(), true);
        config.settings_path = dir.path().join("settings.json");
        config.translation_dir = dir.path().join("translation");
        config.pictures.cache_dir = dir.path().join("pictures");
        config.time_zone = Some("UTC".into());
        config.offline_probe_delay = Duration::from_millis(50);
        let (wake, woken) = channel();
        let rt = Runtime::start(config, move || {
            let _ = wake.send(());
        })
        .unwrap();
        let mut s = Self {
            app: App::new(1440, &Default::default()),
            rt,
            server,
            query,
            woken,
            began: Instant::now(),
            _dir: dir,
        };
        s.settle(0);
        s.now(|now| now.sent.clear());
        s
    }

    fn now<R>(&self, change: impl FnOnce(&mut Now) -> R) -> R {
        change(&mut self.server.0.lock().unwrap())
    }

    /// What is in the list at a place.
    fn uri(&self, i: usize) -> Option<Uri> {
        match &self.query {
            Query::Search(text, tab, _) => {
                match self.app.store.search.view(&(text.clone(), *tab)).ready()?.rows.get(i)? {
                    gravify_model::SearchTopResult::Track(song) => Some(song.uri.clone()),
                    _ => None,
                }
            }
            Query::Playlist(uri, _) => {
                Some(self.app.store.playlists.view(uri).ready()?.rows.get(i)?.content.uri().clone())
            }
            _ => None,
        }
    }

    fn there(&self, mut rows: Range<usize>) -> bool {
        rows.all(|i| self.uri(i) == Some(Uri::track(&format!("{i:022}"))))
    }

    fn news(&mut self) {
        for event in self.rt.drain_events() {
            let effects = self.app.handle(event, self.began.elapsed().as_secs_f64());
            self.rt.send_all(effects);
        }
    }

    fn want(&mut self, rows: Range<usize>) {
        let effects = self.app.act(Action::WantRows(self.query.clone(), rows), self.began.elapsed().as_secs_f64());
        self.rt.send_all(effects);
    }

    fn frame(&mut self, top: usize) {
        self.news();
        self.want(top.saturating_sub(AHEAD)..top + VIEW + AHEAD);
    }

    #[track_caller]
    fn settle(&mut self, top: usize) {
        self.frame(top);
        let until = Instant::now() + Duration::from_secs(10);
        while !self.there(top..top + VIEW) {
            assert!(Instant::now() < until, "rows on the screen stay empty");
            // Something arrives, or the app wants another frame.
            let now = self.began.elapsed().as_secs_f64();
            let wait = self.app.next_change(now).map_or(10., |at| at - now).clamp(0., 10.);
            let _ = self.woken.recv_timeout(Duration::from_secs_f64(wait));
            self.frame(top);
        }
    }

    fn pull(&mut self, tops: impl Iterator<Item = usize>) {
        for top in tops {
            self.frame(top);
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

fn playlist() -> Query {
    Query::Playlist(Uri::playlist("p"), 0)
}

fn search() -> Query {
    Query::Search("x".into(), SearchTab::Tracks, 0)
}

#[test]
fn the_page_where_the_bar_stops_does_not_wait_behind_all_that_were_passed() {
    for (query, total) in [(playlist(), 10_000), (search(), 2_000)] {
        let page = query.page();
        let mut s = Screen::open(query, total, 100);
        let last = total - VIEW;
        s.pull((0..=last).step_by(page / 2).chain([last]));
        // However long the pull took: only those that are on their way by now may come first.
        let passed = s.now(|now| now.sent.len());
        s.settle(last);
        let before = s.now(|now| now.sent.iter().position(|o| *o == total - page).unwrap());
        assert!(before <= passed + 6, "{before} pages were sent before it, {passed} of them during the pull");
        s.settle(last / 2);
        s.settle(0);
    }
}

#[test]
fn down_and_up_again_and_away_and_back() {
    let mut s = Screen::open(playlist(), 5_000, 15);
    s.pull((0..4_900).step_by(40).chain((1_230..4_900).rev().step_by(40)));
    s.settle(1_230);
    s.pull((1_230..3_000).step_by(60));
    // Another page is shown, and answers come meanwhile.
    std::thread::sleep(Duration::from_millis(60));
    s.news();
    s.settle(2_950);
    for top in [4_982, 0, 700, 2_345, 690] {
        s.settle(top);
    }
}

#[test]
fn all_pages_still_come_for_sorting_after_a_pull() {
    let mut s = Screen::open(playlist(), 3_000, 5);
    s.pull((0..2_900).step_by(40));
    loop {
        s.news();
        let missing = {
            let rows = &s.app.store.playlists.view(&Uri::playlist("p")).ready().unwrap().rows;
            (!rows.is_complete()).then(|| rows.missing())
        };
        let Some(missing) = missing else { break };
        s.want(missing);
        s.woken.recv_timeout(Duration::from_secs(10)).expect("the rest of the list does not come");
    }
    assert!(s.there(0..3_000));
}

#[test]
fn the_connection_breaks_during_the_pull() {
    let mut s = Screen::open(playlist(), 5_000, 15);
    s.pull((0..2_500).step_by(40));
    s.now(|now| now.offline = true);
    s.pull((2_500..4_900).step_by(40));
    s.now(|now| now.offline = false);
    s.settle(4_982);
    s.settle(3_333);
}

#[test]
fn the_server_asks_to_wait_during_the_pull() {
    let mut s = Screen::open(playlist(), 5_000, 15);
    s.pull((0..4_800).step_by(40));
    s.now(|now| now.busy = (1, 1));
    s.pull((4_800..4_980).step_by(20));
    let from = Instant::now();
    s.settle(4_982);
    // Two seconds are the shortest pause. The rest is for a busy PC.
    assert!(from.elapsed() < Duration::from_secs(10));
}

#[test]
fn the_list_gets_shorter_during_the_pull() {
    let mut s = Screen::open(playlist(), 5_000, 15);
    s.pull((0..2_500).step_by(40));
    s.now(|now| now.total = 4_321);
    s.pull((2_500..4_200).step_by(40));
    s.settle(4_321 - VIEW);
    s.settle(0);
    assert_eq!(s.app.store.playlists.view(&Uri::playlist("p")).ready().unwrap().rows.len(), 4_321);
}

#[test]
fn the_page_on_the_screen_is_turned_away_and_comes_later() {
    let mut s = Screen::open(playlist(), 5_000, 15);
    s.now(|now| now.busy = (1, 1));
    let from = Instant::now();
    s.settle(3_333);
    assert!(
        from.elapsed() >= Duration::from_secs(2),
        "it went out before the server wanted it, or before our own pause"
    );
    assert_eq!(s.now(|now| now.sent.clone()), [3_300, 3_300]);
    // One that is turned away again and again is not asked for without end.
    s.now(|now| {
        now.busy = (usize::MAX, 0);
        now.sent.clear();
    });
    s.frame(1_140);
    let until = Instant::now() + Duration::from_millis(500);
    while Instant::now() < until {
        s.pull([1_140].into_iter());
    }
    assert_eq!(s.now(|now| now.sent.len()), 1);
}
