//! From the start of the runtime to a drawn Home: the real runtime, the real live transport and the real interface
//! without a window, against a made-up service on 127.0.0.1 that counts and delays.
//!
//! Every address of the program goes through a proxy on 127.0.0.1 that this program is, so that nothing leaves the PC.
//!
//!   home_at_once rtt=200 setup=2 before=1 token=ok fault=none after=0 down=5 secs=8 log=1
//!   home_at_once suite=waits | suite=faults | suite=kept
//!
//! before: an earlier start on the same folder, after a sign-in as the program makes it. `new` signs in without one,
//! `known` puts the name into the session by hand. account: ms the answers about the account take longer than the others,
//! pages: the same for Home and the library. rtt: ms until an answer. setup: round trips before the first answer of each
//! server (TCP and TLS). fault: hole (no answer, no error), refuse (the line is cut), offline (no name can be looked up).
//! after: the fault begins once so many requests were answered. down: how many seconds it lasts. sections, each, rows:
//! how large Home and the library are.
use async_trait::async_trait;
use gravify_api::session::{InMemoryKeyStore, PersistStage, SessionConfig, SessionManager, StoredSession};
use gravify_api::transport::{LiveConfig, LiveTransport, Transport, TransportRequest, TransportResponse};
use gravify_api::{ApiError, EndpointConfig, SecretString};
use gravify_runtime::{ProxyMode, ProxySettings, Runtime, RuntimeBackend, RuntimeConfig, Settings, SettingsFile};
use gravify_state::cache::View;
use gravify_state::{App, Effect, Event, PictureRequest, Query, SavedPanels};
use gravify_ui::rust_glass::app::{App as Host, FrameInfo};
use gravify_ui::rust_glass::headless::Headless;
use gravify_ui::rust_glass::Context;
use gravify_ui::Interface;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

struct Args(HashMap<String, String>);
impl Args {
    fn text(&self, key: &str, or: &str) -> String {
        self.0.get(key).cloned().unwrap_or_else(|| or.into())
    }
    fn num(&self, key: &str, or: f64) -> f64 {
        self.0.get(key).map_or(or, |v| v.parse().unwrap())
    }
}

// ---- The made-up service ----

struct Asked {
    name: String,
    at: f64,
    done: Option<f64>,
}

struct Net {
    rtt: Duration,
    setup: f64,
    /// How much longer the two answers about the account take than the others.
    account: Duration,
    /// The same for Home and the library.
    pages: Duration,
    fault: String,
    after: usize,
    down: f64,
    began: OnceLock<Instant>,
    down_at: OnceLock<Instant>,
    answered: AtomicUsize,
    ready: Mutex<HashMap<String, Instant>>,
    log: Mutex<Vec<Asked>>,
    picture: Vec<u8>,
    home: Vec<u8>,
    library: Vec<u8>,
}

impl Net {
    fn now(&self) -> f64 {
        self.began.get().map_or(0., |b| b.elapsed().as_secs_f64())
    }
    fn is_down(&self) -> bool {
        if self.fault == "none" || self.answered.load(SeqCst) < self.after {
            return false;
        }
        let from = *self.down_at.get_or_init(Instant::now);
        from.elapsed().as_secs_f64() < self.down
    }
}

fn varint(out: &mut Vec<u8>, mut v: u64) {
    while v > 127 {
        out.push(v as u8 | 128);
        v >>= 7;
    }
    out.push(v as u8);
}
fn field(out: &mut Vec<u8>, n: u64, data: &[u8]) {
    varint(out, n << 3 | 2);
    varint(out, data.len() as u64);
    out.extend_from_slice(data);
}

fn card(section: usize, n: usize) -> Value {
    let id = format!("s{section}c{n}");
    json!({ "uri": format!("spotify:playlist:{id}"), "content": { "data": {
        "__typename": "Playlist", "uri": format!("spotify:playlist:{id}"), "name": format!("Playlist {section} {n}"),
        "description": "Songs that somebody made up for a measurement",
        "images": { "items": [{ "sources": [{ "url": format!("http://img.test/{id}"), "width": 300, "height": 300 }],
            "extractedColors": { "colorDark": { "hex": "#305060" } } }] },
        "ownerV2": { "data": { "name": "Mira" } } } } })
}

fn home(sections: usize, each: usize) -> Value {
    let section = |s: usize| {
        let kind = if s == 0 { "HomeShortsSectionData" } else { "HomeGenericSectionData" };
        let items: Vec<Value> = (0..if s == 0 { 8 } else { each }).map(|n| card(s, n)).collect();
        json!({ "uri": format!("spotify:section:{s}"),
            "data": { "__typename": kind, "title": { "transformedLabel": format!("Section {s}") } },
            "sectionItems": { "totalCount": items.len(), "items": items } })
    };
    let sections: Vec<Value> = (0..sections).map(section).collect();
    json!({ "data": { "home": { "greeting": { "transformedLabel": "Hello" }, "homeChips": [],
        "sectionContainer": { "sections": { "items": sections } } } } })
}

fn library(rows: usize) -> Value {
    let row = |n: usize| {
        let id = format!("l{n}");
        json!({ "addedAt": { "isoString": "2026-01-01T00:00:00Z" }, "pinned": false, "item": {
            "_uri": format!("spotify:playlist:{id}"), "data": { "__typename": "Playlist",
            "uri": format!("spotify:playlist:{id}"), "name": format!("List {n}"), "ownerV2": { "data": { "name": "Mira" } },
            "images": { "items": [{ "sources": [{ "url": format!("http://img.test/{id}"), "width": 300, "height": 300 }] }] } } } })
    };
    let items: Vec<Value> = (0..rows).map(row).collect();
    json!({ "data": { "me": { "libraryV3": { "totalCount": rows, "items": items } } } })
}

/// Name for the log, status, body.
fn answer(net: &Net, host: &str, path: &str, body: &[u8]) -> (String, u16, Vec<u8>) {
    let ok = |name: &str, body: Vec<u8>| (name.to_owned(), 200, body);
    let text = |v: Value| v.to_string().into_bytes();
    match host {
        "img.test" => ok("picture", net.picture.clone()),
        "accounts.test" => {
            ok("TOKEN", text(json!({ "access_token": "new", "refresh_token": "next", "expires_in": 3600 })))
        }
        "clienttoken.test" => {
            let (mut granted, mut all) = (Vec::new(), Vec::new());
            field(&mut granted, 1, b"made-up");
            varint(&mut granted, 2 << 3);
            varint(&mut granted, 1_209_600);
            field(&mut all, 2, &granted);
            ok("CLIENT-TOKEN", all)
        }
        "partner.test" => {
            let v: Value = serde_json::from_slice(body).unwrap_or_default();
            let name = v["operationName"].as_str().unwrap_or("?").to_owned();
            let body = match name.as_str() {
                "home" => net.home.clone(),
                "libraryV3" => net.library.clone(),
                "profileAttributes" => text(json!({ "data": { "me": { "profile": {
                    "uri": "spotify:user:mira", "username": "mira", "name": "Mira" } } } })),
                "accountAttributes" => text(json!({ "data": { "me": { "account": { "product": "premium" } } } })),
                _ => text(json!({ "data": {} })),
            };
            (name, 200, body)
        }
        _ if path.starts_with("/nebula") => {
            let (mut value, mut entry, mut all) = (Vec::new(), Vec::new(), Vec::new());
            field(&mut value, 4, b"1");
            field(&mut entry, 1, b"autoplay");
            field(&mut entry, 2, &value);
            field(&mut all, 1, &entry);
            ok("account settings", all)
        }
        _ if path.starts_with("/collection") => ok("collection", Vec::new()),
        _ => (path.split('?').next().unwrap_or("").to_owned(), 404, Vec::new()),
    }
}

async fn serve(net: Arc<Net>, mut line: TcpStream) -> Option<()> {
    let _ = line.set_nodelay(true);
    let mut read = Vec::new();
    loop {
        let end = loop {
            if let Some(at) = read.windows(4).position(|w| w == b"\r\n\r\n") {
                break at + 4;
            }
            let mut part = [0; 8192];
            let n = line.read(&mut part).await.ok().filter(|n| *n > 0)?;
            read.extend_from_slice(&part[..n]);
        };
        let head = String::from_utf8_lossy(&read[..end]).into_owned();
        let long =
            head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:")?.trim().parse().ok());
        let long: usize = long.unwrap_or(0);
        while read.len() < end + long {
            let mut part = [0; 8192];
            let n = line.read(&mut part).await.ok().filter(|n| *n > 0)?;
            read.extend_from_slice(&part[..n]);
        }
        let body = read[end..end + long].to_vec();
        read.drain(..end + long);
        let mut first = head.split(' ');
        let (method, url) = (first.next()?, first.next()?.to_owned());
        let whole = url.trim_start_matches("http://");
        let (host, path) = whole.split_once('/').map_or((whole, "/".to_owned()), |(h, p)| (h, format!("/{p}")));
        // TLS to a fixed address of the program. Nothing is connected, the answer is a refusal.
        let tls = method == "CONNECT";
        let (name, status, answer) =
            if tls { (format!("TLS {host}"), 502, Vec::new()) } else { answer(&net, host, &path, &body) };
        let number = {
            let mut log = net.log.lock().unwrap();
            log.push(Asked { name: name.clone(), at: net.now(), done: None });
            log.len() - 1
        };
        if net.is_down() {
            if net.fault == "hole" {
                // The client gives up some day and closes the line.
                let _ = line.read(&mut [0; 1]).await;
            }
            return None;
        }
        let ready = {
            let ready = Instant::now() + net.rtt.mul_f64(net.setup);
            *net.ready.lock().unwrap().entry(host.to_owned()).or_insert(ready)
        };
        tokio::time::sleep_until(ready.max(Instant::now()).into()).await;
        tokio::time::sleep(net.rtt).await;
        if name.ends_with("Attributes") {
            tokio::time::sleep(net.account).await;
        }
        if name == "home" || name == "libraryV3" {
            tokio::time::sleep(net.pages).await;
        }
        let head = format!("HTTP/1.1 {status} OK\r\ncontent-length: {}\r\n\r\n", answer.len());
        line.write_all(head.as_bytes()).await.ok()?;
        line.write_all(&answer).await.ok()?;
        net.answered.fetch_add(1, SeqCst);
        net.log.lock().unwrap()[number].done = Some(net.now());
    }
}

/// While the names of servers cannot be looked up, each request ends at once.
struct Offline(LiveTransport, Arc<Net>);
#[async_trait]
impl Transport for Offline {
    async fn send(&self, request: TransportRequest) -> Result<TransportResponse, ApiError> {
        if self.1.is_down() {
            let name = format!("(offline) {}", request.operation.as_deref().unwrap_or("other"));
            let at = self.1.now();
            self.1.log.lock().unwrap().push(Asked { name, at, done: None });
            return Err(ApiError::Offline("dns error".into()));
        }
        self.0.send(request).await
    }
}

// ---- The host, as in gravify-app/src/host.rs ----

#[derive(Default)]
struct Seen {
    home_answer: Option<f64>,
    library: Option<f64>,
    library_shown: Option<f64>,
    failed: Vec<(f64, String)>,
    online: Vec<(f64, bool)>,
    shown: Option<(f64, &'static str)>,
    asked_pictures: HashSet<PictureRequest>,
    got_pictures: HashSet<PictureRequest>,
    first_cover: Option<f64>,
    all_covers: Option<f64>,
}

struct Screen {
    ui: Interface,
    runtime: Runtime,
    seen: Seen,
    net: Arc<Net>,
}

impl Screen {
    fn news(&mut self, now: f64) {
        let at = self.net.now();
        for picture in self.runtime.drain_pictures() {
            if picture.picture.is_some() {
                self.seen.got_pictures.insert(picture.request.clone());
                self.seen.first_cover.get_or_insert(at);
            }
            self.ui.picture(picture);
        }
        for event in self.runtime.drain_events() {
            match &event {
                Event::Online(on) => self.seen.online.push((at, *on)),
                Event::Answer(Query::Home(_), Ok(_)) => self.seen.home_answer = self.seen.home_answer.or(Some(at)),
                Event::Answer(Query::Library(..), Ok(_)) => self.seen.library = self.seen.library.or(Some(at)),
                Event::Answer(q @ (Query::Home(_) | Query::Library(..) | Query::Account), Err(why)) => {
                    let name = format!("{q:?}");
                    self.seen.failed.push((at, format!("{} {why:?}", name.split('(').next().unwrap())));
                }
                _ => {}
            }
            let effects = self.ui.event(event, now);
            self.send(effects);
        }
    }

    fn send(&self, effects: Vec<Effect>) {
        self.runtime.send_all(effects);
    }
}

impl Host for Screen {
    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        self.news(ctx.time);
        let todo = self.ui.frame(ctx);
        self.send(todo.effects);
        let mut previews = todo.picture_previews;
        for picture in todo.pictures {
            self.seen.asked_pictures.insert(picture.clone());
            let preview = previews.remove(&picture);
            self.runtime.request_picture_progressive(picture, preview);
        }
        for picture in todo.pictures_ahead {
            self.runtime.request_picture_with_priority(picture, gravify_runtime::PicturePriority::Low);
        }
        for url in todo.prefetch_urls {
            self.runtime.prefetch_picture_url(url);
        }
        if let Some(keep) = todo.keep_pictures {
            self.runtime.keep_only_pictures(&keep);
        }
        let at = self.net.now();
        let ready = matches!(self.ui.app.store.home.view(&None), View::Ready(h) if !h.sections.is_empty());
        if ready && self.seen.shown.is_none() {
            self.seen.shown = Some((at, if self.seen.home_answer.is_some() { "server" } else { "saved" }));
        }
        let rows = matches!(self.ui.app.store.library.view(&Default::default()), View::Ready(l) if !l.rows.is_empty());
        if rows {
            self.seen.library_shown.get_or_insert(at);
        }
        let s = &mut self.seen;
        if ready && s.all_covers.is_none() && s.asked_pictures.len() > 4 && s.asked_pictures.is_subset(&s.got_pictures)
        {
            s.all_covers = Some(at);
        }
    }
}

/// What stays between two starts.
struct Place {
    dir: std::path::PathBuf,
    keys: Arc<InMemoryKeyStore>,
    /// How often the file of the session was written.
    session_writes: Arc<AtomicUsize>,
    picture: Vec<u8>,
}

impl Place {
    fn session(&self) -> SessionConfig {
        let mut c = SessionConfig::new(self.dir.join("session"), format!("Local\\HomeAtOnce{}", std::process::id()));
        c.accounts_base = "http://accounts.test".into();
        c.key_store = Some(self.keys.clone());
        let writes = self.session_writes.clone();
        c.persist_hook = Some(Arc::new(move |stage| {
            writes.fetch_add(usize::from(stage == PersistStage::BeforeStageWrite), SeqCst);
            Ok(())
        }));
        c
    }

    fn pictures(&self) -> std::path::PathBuf {
        self.dir.join("cache/pictures")
    }
}

/// One start of the program that ends after `secs`. Prints what a person saw of it when `tell`.
fn start(place: &Place, a: &Args, secs: f64, tell: bool) {
    let text = |key: &str, or: &str| if tell { a.text(key, or) } else { or.into() };
    let num = |key: &str, or: f64| if tell { a.num(key, or) } else { or };
    let (sections, each) = (a.num("sections", 11.) as usize, a.num("each", 10.) as usize);
    let net = Arc::new(Net {
        rtt: Duration::from_secs_f64(num("rtt", 5.) / 1000.),
        setup: if tell { a.num("setup", 2.) } else { 0. },
        account: Duration::from_secs_f64(a.num("account", 0.) / 1000.),
        pages: Duration::from_secs_f64(a.num("pages", 0.) / 1000.),
        fault: text("fault", "none"),
        after: num("after", 0.) as usize,
        down: num("down", 5.),
        began: OnceLock::new(),
        down_at: OnceLock::new(),
        answered: AtomicUsize::new(0),
        ready: Mutex::default(),
        log: Mutex::default(),
        picture: place.picture.clone(),
        home: home(sections, each).to_string().into_bytes(),
        library: library(a.num("rows", 50.) as usize).to_string().into_bytes(),
    });
    let service = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let listener = service.block_on(TcpListener::bind("127.0.0.1:0")).unwrap();
    let port = listener.local_addr().unwrap().port();
    let shared = net.clone();
    service.spawn(async move {
        while let Ok((line, _)) = listener.accept().await {
            tokio::spawn(serve(shared.clone(), line));
        }
    });

    let settings_path = place.dir.join("settings.json");
    let proxy =
        ProxySettings { mode: ProxyMode::Http, host: "127.0.0.1".into(), port: Some(port), ..Default::default() };
    let settings = Settings { proxy, ..Settings::default() };
    settings.write_atomic(&settings_path).unwrap();
    gravify_runtime::choose_proxy(&settings_path, &settings.proxy);

    let session = place.session();
    let manager = SessionManager::new(session.clone());
    if text("token", "ok") == "expired" {
        let mut old = service.block_on(manager.load_session()).unwrap().unwrap();
        old.expires_at_ms = 1000;
        service.block_on(manager.save_session(old)).unwrap();
    }

    let mut host = Headless::new(1600, 900, 1.).unwrap();
    host.set_on_demand(true);
    gravify_ui::theme::use_fonts(&mut host.ctx, Vec::new());

    let live = || LiveConfig {
        client_token_url: Some("http://clienttoken.test/v1/clienttoken".into()),
        max_rate_limit_retries: 0,
        ..Default::default()
    };
    let mut config = RuntimeConfig::live(session);
    config.backend = match config.backend {
        RuntimeBackend::Live { session, .. } if net.fault != "offline" => {
            RuntimeBackend::Live { session, live: Box::new(live()) }
        }
        _ => {
            let transport = LiveTransport::new(live(), Some(manager.clone())).unwrap();
            RuntimeBackend::Custom {
                transport: Arc::new(Offline(transport, net.clone())),
                session: Some(manager),
                initial_signed_in: true,
            }
        }
    };
    config.endpoints = EndpointConfig {
        api_partner_base: "http://partner.test".into(),
        spclient_base: "http://spclient.test".into(),
        image_upload_base: "http://upload.test".into(),
    };
    config.settings_path = settings_path;
    config.translation_dir = place.dir.join("translation");
    config.pictures.cache_dir = place.pictures();
    config.time_zone = Some("UTC".into());
    config.watch_network = false;

    place.session_writes.store(0, SeqCst);
    let woken = Arc::new(AtomicBool::new(false));
    let wake = woken.clone();
    net.began.set(Instant::now()).unwrap();
    let runtime = Runtime::start(config, move || wake.store(true, SeqCst)).unwrap();
    let built = net.now();
    let mut app = App::new(1600, &SavedPanels::default());
    app.restore_settings(runtime.settings());
    let mut screen = Screen { ui: Interface::new(app), runtime, seen: Seen::default(), net: net.clone() };

    let (mut last, mut frames, mut before, mut slowest, mut lost) = (0., 0usize, 0usize, 0f64, 0usize);
    let mut pending = true;
    loop {
        let now = net.now();
        if now >= secs {
            break;
        }
        let due = host.ctx.repaint_deadline().is_some_and(|at| at <= now);
        let news = woken.swap(false, SeqCst);
        if pending || due || news {
            host.step(&mut screen, now - last, &[]);
            last = now;
            frames += 1;
            slowest = slowest.max(net.now() - now);
            let ready = matches!(screen.ui.app.store.home.view(&None), View::Ready(h) if !h.sections.is_empty());
            before += usize::from(screen.seen.shown.is_none());
            lost += usize::from(screen.seen.shown.is_some() && !ready);
            pending = host.ctx.wants_repaint();
            let left = 1. / 60. - (net.now() - now);
            if pending && left > 0. {
                std::thread::sleep(Duration::from_secs_f64(left));
            }
        } else {
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    if tell {
        let s = &screen.seen;
        let time = |t: Option<f64>| t.map_or("never".into(), |t| format!("{t:.3}"));
        let log = net.log.lock().unwrap();
        let requests = log.iter().filter(|r| r.name != "picture").count();
        println!(
            "Home drawn {} ({}), {before} frames without it, {lost} after it | runtime {:.0} ms | from server {} | library seen {}, from server {} | first cover {} | all covers {} | requests {requests}, {} pictures | frames {frames}, slowest {:.0} ms | session written {} | failed {} | online {:?}",
            time(s.shown.map(|t| t.0)), s.shown.map_or("-", |t| t.1), built * 1000., time(s.home_answer),
            time(s.library_shown), time(s.library), time(s.first_cover), time(s.all_covers), log.len() - requests,
            slowest * 1000., place.session_writes.load(SeqCst), s.failed.len(),
            s.online.iter().map(|(t, w)| format!("{t:.1} {w}")).collect::<Vec<_>>(),
        );
        if a.num("log", 0.) > 0. {
            for r in log.iter().filter(|r| r.name != "picture") {
                println!("   {:>7.3} -> {:>7} {}", r.at, r.done.map_or("-".into(), |t| format!("{t:.3}")), r.name);
            }
        }
    }
    screen.runtime.shutdown();
    drop(host);
    service.shutdown_background();
}

fn one(a: &Args) {
    let folder = tempfile::tempdir().unwrap();
    let mut picture = std::io::Cursor::new(Vec::new());
    let pixels = image::RgbImage::from_fn(300, 300, |x, y| image::Rgb([x as u8, y as u8, (x * y) as u8]));
    pixels.write_to(&mut picture, image::ImageFormat::Jpeg).unwrap();
    let place = Place {
        dir: folder.path().into(),
        keys: Arc::new(InMemoryKeyStore::random()),
        session_writes: Arc::default(),
        picture: picture.into_inner(),
    };
    // As `poll_device_authorization` makes it: without a name.
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as u64;
    let earlier = a.text("before", "1");
    let stored = StoredSession {
        access_token: SecretString::new("old"),
        refresh_token: SecretString::new("first"),
        expires_at_ms: now + 3_000_000,
        scope: None,
        username: (earlier == "known").then(|| "mira".into()),
    };
    let own = tokio::runtime::Runtime::new().unwrap();
    own.block_on(SessionManager::new(place.session()).save_session(stored)).unwrap();
    print!("{} | ", std::env::args().skip(1).collect::<Vec<_>>().join(" "));
    if earlier != "new" {
        start(&place, a, a.num("first", 3.), false);
        let file = place.pictures().join("startup.json");
        let bytes = std::fs::read(&file).unwrap_or_default();
        let kept: Value = serde_json::from_slice(&bytes).unwrap_or_default();
        let has = |part: &str| if kept[part].is_object() { "kept" } else { "LOST" };
        print!("Home {}, library {}, {} KiB | ", has("home"), has("library"), bytes.len() / 1024);
    }
    start(&place, a, a.num("secs", 5.), true);
}

/// Each case is a process of its own. What mostly waits runs at the same time.
fn suite(name: &str) {
    let mut cases: Vec<String> = Vec::new();
    match name {
        "kept" => {
            for (account, pages) in [(0, 0), (20, 0), (100, 0), (0, 20), (0, 100)] {
                cases.push(format!("rtt=35 account={account} pages={pages} secs=2"));
            }
        }
        "waits" => {
            for rtt in [35, 200, 600] {
                for token in ["ok", "expired"] {
                    cases.push(format!("rtt={rtt} token={token} secs=8"));
                }
            }
            cases.push("before=new rtt=35 secs=5".into());
            cases.push("before=new rtt=200 secs=5".into());
        }
        _ => {
            for fault in
                ["offline after=0 down=20", "refuse after=0 down=5", "refuse after=1 down=5", "hole after=1 down=5"]
            {
                cases.push(format!("rtt=35 fault={fault} secs=40"));
            }
            cases.push("rtt=35 fault=offline after=0 down=99 secs=10".into());
        }
    }
    let exe = std::env::current_exe().unwrap();
    for group in cases.chunks(4) {
        let running: Vec<_> = group
            .iter()
            .map(|case| {
                std::process::Command::new(&exe)
                    .args(case.split(' '))
                    .stdout(std::process::Stdio::piped())
                    .stderr(std::process::Stdio::piped())
                    .spawn()
                    .unwrap()
            })
            .collect();
        for child in running {
            let out = child.wait_with_output().unwrap();
            print!("{}", String::from_utf8_lossy(&out.stdout));
            if !out.status.success() {
                println!("failed: {}", String::from_utf8_lossy(&out.stderr));
            }
        }
    }
}

fn main() {
    // What the window of Windows draws with.
    if std::env::var_os("RUST_GLASS_BACKEND").is_none() {
        std::env::set_var("RUST_GLASS_BACKEND", "d3d11");
    }
    let given = std::env::args().skip(1).filter_map(|a| a.split_once('=').map(|(k, v)| (k.to_owned(), v.to_owned())));
    let args = Args(given.collect());
    match args.0.get("suite") {
        Some(name) => suite(name),
        None => one(&args),
    }
}
