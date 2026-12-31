//! How long a picture that is on the screen waits until it is sharp, with the real runtime, interface and graphics card,
//! and a server on this PC that answers as late as a real one. Nothing is sent anywhere else.
//!
//! `CARGO_PROFILE_DEV_OPT_LEVEL=2 cargo test -p gravify-lab --test pictures_bench -- --ignored --nocapture`

use async_trait::async_trait;
use gravify_api::transport::{Transport, TransportRequest, TransportResponse};
use gravify_api::ApiError;
use gravify_model::*;
use gravify_runtime::{PicturePriority, Runtime, RuntimeConfig};
use gravify_state::{Action, Answer, App, Effect, Event as AppEvent, Location, PictureRequest, Query, SavedPanels};
use gravify_ui::rust_glass::app::{App as GlassApp, FrameInfo};
use gravify_ui::rust_glass::headless::Headless;
use gravify_ui::rust_glass::input::Event as InputEvent;
use gravify_ui::rust_glass::{vec2, Context, Vec2};
use gravify_ui::{Interface, Todo};
use image::{ImageBuffer, ImageFormat, Rgb};
use std::collections::{HashMap, HashSet};
use std::io::Cursor;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tempfile::TempDir;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio::sync::Notify;

struct DummyTransport;

#[async_trait]
impl Transport for DummyTransport {
    async fn send(&self, _req: TransportRequest) -> Result<TransportResponse, ApiError> {
        Err(ApiError::Network("unused".into()))
    }
}

fn make_jpeg(w: u32, h: u32, seed: u8) -> Vec<u8> {
    let img: ImageBuffer<Rgb<u8>, Vec<u8>> = ImageBuffer::from_fn(w, h, |x, y| {
        let r = ((x.wrapping_mul(3) + u32::from(seed) * 17) & 0xff) as u8;
        let g = ((y.wrapping_mul(5) + u32::from(seed) * 31) & 0xff) as u8;
        let b = (((x ^ y) + u32::from(seed) * 13) & 0xff) as u8;
        Rgb([r, g, b])
    });
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, ImageFormat::Jpeg).unwrap();
    out.into_inner()
}

#[derive(Default)]
struct ServerStats {
    connections: AtomicUsize,
    requests: AtomicUsize,
    bytes: AtomicUsize,
    in_flight: AtomicUsize,
    most_in_flight: AtomicUsize,
}

impl ServerStats {
    fn reset(&self) {
        [&self.connections, &self.requests, &self.bytes, &self.most_in_flight]
            .iter()
            .for_each(|n| n.store(0, Ordering::SeqCst));
    }

    fn show(&self) -> String {
        let n = |v: &AtomicUsize| v.load(Ordering::SeqCst);
        format!(
            "{} requests, {} KiB, {} at once, {} new connections",
            n(&self.requests),
            n(&self.bytes) >> 10,
            n(&self.most_in_flight),
            n(&self.connections)
        )
    }
}

/// Persistent HTTP/1.1 keep-alive CDN simulator with per-size latency.
struct KeepAliveCdn {
    addr: std::net::SocketAddr,
    stats: Arc<ServerStats>,
    stop: Arc<Notify>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl KeepAliveCdn {
    fn start(delay_64: Duration, delay_300: Duration, delay_640: Duration) -> Self {
        let stats = Arc::new(ServerStats::default());
        let stop = Arc::new(Notify::new());
        let (addr_tx, addr_rx) = std::sync::mpsc::channel();
        let stats_bg = stats.clone();
        let stop_bg = stop.clone();

        // Pre-generate 16 distinct realistic JPEG payloads per size (64, 300, 640).
        let j64: Arc<Vec<Vec<u8>>> = Arc::new((0..16u8).map(|s| make_jpeg(64, 64, s)).collect());
        let j300: Arc<Vec<Vec<u8>>> = Arc::new((0..16u8).map(|s| make_jpeg(300, 300, s)).collect());
        let j640: Arc<Vec<Vec<u8>>> = Arc::new((0..16u8).map(|s| make_jpeg(640, 640, s)).collect());

        let thread = std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
            rt.block_on(async move {
                let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
                let addr = listener.local_addr().unwrap();
                addr_tx.send(addr).unwrap();

                loop {
                    tokio::select! {
                        _ = stop_bg.notified() => break,
                        accepted = listener.accept() => {
                            let Ok((sock, _)) = accepted else { break };
                            let _ = sock.set_nodelay(true);
                            stats_bg.connections.fetch_add(1, Ordering::SeqCst);
                            let stats = stats_bg.clone();
                            let (j64, j300, j640) = (j64.clone(), j300.clone(), j640.clone());
                            tokio::spawn(async move {
                                let (read_half, mut write_half) = sock.into_split();
                                let mut reader = BufReader::new(read_half);
                                let mut line = String::new();
                                loop {
                                    line.clear();
                                    let Ok(n) = reader.read_line(&mut line).await else { break };
                                    if n == 0 { break; }
                                    let path = line.split_whitespace().nth(1).unwrap_or("/").to_string();
                                    let mut close = false;
                                    loop {
                                        line.clear();
                                        let Ok(h) = reader.read_line(&mut line).await else { return };
                                        if h == 0 || line == "\r\n" || line == "\n" { break; }
                                        if line.to_ascii_lowercase().starts_with("connection:")
                                            && line.to_ascii_lowercase().contains("close")
                                        {
                                            close = true;
                                        }
                                    }

                                    let cur = stats.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
                                    stats.most_in_flight.fetch_max(cur, Ordering::SeqCst);
                                    stats.requests.fetch_add(1, Ordering::SeqCst);

                                    let name = path.rsplit('/').next().unwrap_or("");
                                    let variant = name.bytes().fold(0usize, |a, b| a.wrapping_add(b as usize)) % 16;
                                    let (delay, body) = if name.starts_with("ab67616d00004851") {
                                        (delay_64, &j64[variant])
                                    } else if name.starts_with("ab67616d0000b273") {
                                        (delay_640, &j640[variant])
                                    } else {
                                        (delay_300, &j300[variant])
                                    };

                                    if !delay.is_zero() {
                                        tokio::time::sleep(delay).await;
                                    }
                                    stats.in_flight.fetch_sub(1, Ordering::SeqCst);
                                    stats.bytes.fetch_add(body.len(), Ordering::SeqCst);

                                    let conn = if close { "close" } else { "keep-alive" };
                                    let header = format!(
                                        "HTTP/1.1 200 OK\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\nCache-Control: public, max-age=31536000\r\nConnection: {conn}\r\n\r\n",
                                        body.len()
                                    );
                                    if write_half.write_all(header.as_bytes()).await.is_err() {
                                        break;
                                    }
                                    if write_half.write_all(body).await.is_err() {
                                        break;
                                    }
                                    if close { break; }
                                }
                            });
                        }
                    }
                }
            });
        });

        let addr = addr_rx.recv().unwrap();
        Self { addr, stats, stop, thread: Some(thread) }
    }

    fn images(&self, id: usize) -> ImageSet {
        let base = format!("http://{}/image", self.addr);
        // Exact Spotify 40-hex format so `motif()` recognizes all 3 sizes as the same picture!
        let tail = format!("{id:024x}");
        ImageSet::from_vec(vec![
            Image::new(format!("{base}/ab67616d00004851{tail}"), Some(64), Some(64)),
            Image::new(format!("{base}/ab67616d00001e02{tail}"), Some(300), Some(300)),
            Image::new(format!("{base}/ab67616d0000b273{tail}"), Some(640), Some(640)),
        ])
    }
}

impl Drop for KeepAliveCdn {
    fn drop(&mut self) {
        self.stop.notify_one();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn make_home(cdn: &KeepAliveCdn, shelves: usize, per_shelf: usize) -> HomePage {
    let mut sections = Vec::with_capacity(shelves);
    let mut next_id = 1usize;
    for s in 0..shelves {
        let mut items = Vec::with_capacity(per_shelf);
        for c in 0..per_shelf {
            let id = next_id;
            next_id += 1;
            let uri = Uri::playlist(&format!("{id:022}"));
            items.push(EntityCard {
                kind: UriKind::Playlist,
                uri,
                title: format!("Shelf {s} Mix {c}").into(),
                subtitle: "Editorial".into(),
                images: cdn.images(id),
                color: Some(RgbColor::new(40 + ((id * 37) % 140) as u8, 60, 120)),
                ..Default::default()
            });
        }
        sections.push(HomeSection {
            uri: Some(Uri::from_api(&format!("spotify:section:{s:022}")).unwrap()),
            title: format!("Recommended Shelf {}", s + 1).into(),
            section_type: "HomeGenericSectionData".into(),
            items,
            ..Default::default()
        });
    }
    HomePage { sections, ..Default::default() }
}

fn make_library_page(cdn: &KeepAliveCdn, offset: usize, limit: usize, total: usize) -> LibraryPage {
    let end = total.min(offset + limit);
    let items = (offset..end)
        .map(|i| {
            let id = 10_000 + i;
            LibraryItem {
                uri: Uri::playlist(&format!("{id:022}")),
                kind: LibraryItemKind::Playlist,
                name: format!("Library Playlist #{i}").into(),
                subtitle: "Owner".into(),
                images: cdn.images(id),
                color: Some(RgbColor::new(80, 40 + ((i * 29) % 140) as u8, 100)),
                ..Default::default()
            }
        })
        .collect();
    LibraryPage { items, total_count: total as u64, ..Default::default() }
}

fn make_playlist_page(cdn: &KeepAliveCdn, uri: &Uri, offset: usize, limit: usize, total: usize) -> Playlist {
    // Every list has covers of its own.
    let first = 50_000 + 2_500 * uri.id().parse::<usize>().unwrap_or(0);
    let end = total.min(offset + limit);
    let items = (offset..end)
        .map(|i| {
            let id = first + i;
            let track = Track {
                uri: Uri::track(&format!("{id:022}")),
                name: format!("Track #{i}").into(),
                artists: vec![ArtistRef {
                    uri: Uri::artist(&format!("{:022}", 80_000 + i % 50)),
                    name: "Artist".into(),
                }]
                .into(),
                album: Some(AlbumRef {
                    uri: Uri::album(&format!("{:022}", 70_000 + i)),
                    name: format!("Album #{i}").into(),
                }),
                duration_ms: 210_000,
                images: cdn.images(id),
                color: Some(RgbColor::new(100, 70, 40 + ((i * 19) % 140) as u8)),
                playable: true,
                track_number: i as u32 + 1,
                disc_number: 1,
                ..Default::default()
            };
            PlaylistItem {
                uid: format!("uid-{i}").into(),
                added_at: None,
                added_by: None,
                content: PlaylistItemContent::Track(Box::new(track)),
                mix: PlaylistItemMix::default(),
            }
        })
        .collect();
    Playlist {
        uri: uri.clone(),
        name: "A long list".into(),
        images: cdn.images(first - 1),
        color: Some(RgbColor::new(60, 90, 140)),
        total_count: total as u64,
        items,
        ..Default::default()
    }
}

struct Rig {
    rt: Runtime,
    ui: Interface,
    start: Instant,
    pending: Vec<(Instant, Query, Answer)>,
    cdn: Arc<KeepAliveCdn>,
    asked: usize,
}

impl GlassApp for Rig {
    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        let now = Instant::now();
        let (ready, later) = std::mem::take(&mut self.pending).into_iter().partition(|(due, ..)| now >= *due);
        self.pending = later;
        for (_, query, answer) in ready {
            let effects = self.ui.event(AppEvent::Answer(query, Ok(answer)), ctx.time);
            self.carry_out(effects);
        }
        for picture in self.rt.drain_pictures() {
            self.ui.picture(picture);
        }
        let mut todo = self.ui.frame(ctx);
        self.carry_out(std::mem::take(&mut todo.effects));
        send(&self.rt, todo);
    }

    fn sleep(&mut self, _: &mut Context) {
        self.ui.pictures.forget_all();
        self.rt.keep_only_pictures(&[]);
    }
}

/// What the program does with the wishes of a frame.
fn send(rt: &Runtime, todo: Todo) {
    let mut previews = todo.picture_previews;
    for request in todo.pictures {
        let preview = previews.remove(&request);
        rt.request_picture_progressive(request, preview);
    }
    for request in todo.pictures_ahead {
        rt.request_picture_with_priority(request, PicturePriority::Low);
    }
    for url in todo.prefetch_urls {
        rt.prefetch_picture_url(url);
    }
    if let Some(keep) = todo.keep_pictures {
        rt.keep_only_pictures(&keep);
    }
}

impl Rig {
    fn carry_out(&mut self, effects: Vec<Effect>) {
        let due = Instant::now() + API;
        for effect in effects {
            if let Effect::Fetch(query) = effect {
                self.asked += 1;
                self.pending.extend(self.answer_query(&query).map(|answer| (due, query, answer)));
            }
        }
    }

    fn answer_query(&self, q: &Query) -> Option<Answer> {
        match q {
            Query::Account => Some(Answer::Account(AccountProfile {
                uri: Uri::user("bench"),
                username: "bench".into(),
                display_name: "Bench User".into(),
                ..Default::default()
            })),
            Query::Home(_) => Some(Answer::Home(make_home(&self.cdn, 6, 10))),
            Query::Library(_, offset) => Some(Answer::Library(make_library_page(&self.cdn, *offset, q.page(), 300))),
            Query::Playlist(uri, offset) => {
                Some(Answer::Playlist(Box::new(make_playlist_page(&self.cdn, uri, *offset, q.page(), 2000))))
            }
            Query::Album(uri, offset) => {
                let p = make_playlist_page(&self.cdn, uri, *offset, q.page(), 12);
                let tracks = p
                    .items
                    .into_iter()
                    .filter_map(|it| match it.content {
                        PlaylistItemContent::Track(t) => Some(*t),
                        _ => None,
                    })
                    .collect();
                Some(Answer::AlbumPage(Box::new(gravify_state::music::AlbumPage {
                    album: Album {
                        uri: uri.clone(),
                        name: "Bench Album".into(),
                        images: self.cdn.images(90_000),
                        color: Some(RgbColor::new(90, 50, 120)),
                        total_tracks: 12,
                        tracks,
                        ..Default::default()
                    },
                    ..Default::default()
                })))
            }
            Query::Mix(_) => Some(Answer::Mix(Box::default())),
            Query::Shades(_) => Some(Answer::Shades(None)),
            Query::Hidden => Some(Answer::Hidden(Box::default())),
            Query::AccountSettings => None,
            Query::Saved(uris) => Some(Answer::Saved(uris.iter().map(|u| (u.clone(), false)).collect())),
            _ => None,
        }
    }
}

const SIZE: (u32, u32) = (1800, 1125);
const API: Duration = Duration::from_millis(120);
const FRAME: Duration = Duration::from_micros(8333);

/// What a stretch of frames was like for the eye.
#[derive(Default)]
struct Watch {
    waits: Vec<f64>,
    open: HashMap<PictureRequest, Instant>,
    known: HashSet<PictureRequest>,
    /// Left the screen before they were sharp.
    missed: usize,
    worst: f32,
    worst_upload: f32,
}

impl Watch {
    fn look(&mut self, rig: &Rig, host: &Headless) {
        self.worst = self.worst.max(host.info.ui_ms + host.info.encode_ms);
        self.worst_upload = self.worst_upload.max(host.upload_ms);
        let mut here = HashSet::new();
        for (request, sharp) in rig.ui.pictures.on_screen() {
            here.insert(request.clone());
            let new = self.known.insert(request.clone());
            if !sharp {
                self.open.entry(request.clone()).or_insert_with(Instant::now);
            } else if let Some(since) = self.open.remove(request) {
                self.waits.push(since.elapsed().as_secs_f64() * 1000.);
            } else if new {
                self.waits.push(0.);
            }
        }
        let before = self.open.len();
        self.open.retain(|request, _| here.contains(request));
        self.missed += before - self.open.len();
    }

    fn show(mut self, what: &str, cdn: &KeepAliveCdn) {
        self.waits.sort_by(f64::total_cmp);
        let n = self.waits.len();
        let at = |part: usize| self.waits.get((n * part / 100).min(n.saturating_sub(1))).copied().unwrap_or(0.);
        let ready = self.waits.iter().filter(|&&w| w == 0.).count();
        println!(
            "{what:<28} {n:>4} pictures, {ready:>4} sharp at once, {:>3} left before, wait p50 {:>6.1} p95 {:>6.1} max {:>6.1} ms, \
             frame max {:>5.2} ms, upload max {:>5.2} ms | {}",
            self.missed + self.open.len(),
            at(50),
            at(95),
            at(100),
            self.worst,
            self.worst_upload,
            cdn.stats.show()
        );
        cdn.stats.reset();
    }
}

struct Bench {
    host: Headless,
    rig: Rig,
    last: Instant,
}

impl Bench {
    fn new(dir: &Path, cdn: &Arc<KeepAliveCdn>, page: &str, scale: f32) -> Self {
        let mut cfg = RuntimeConfig::custom(Arc::new(DummyTransport), true);
        cfg.settings_path = dir.join("settings.json");
        cfg.pictures.cache_dir = dir.join("pictures");
        let rt = Runtime::start(cfg, || {}).unwrap();
        let saved = SavedPanels { left_default: Some(280), right: None, ..Default::default() };
        let mut app = App::new((SIZE.0 as f32 / scale) as i32, &saved);
        app.open_now_playing = false;
        app.handle(AppEvent::SignedIn, 0.0);
        app.act(Action::Replace(Location::parse(page).unwrap()), 0.0);
        let ui = Interface::new(app);
        let (cdn, start) = (cdn.clone(), Instant::now());
        let mut host = Headless::new(SIZE.0, SIZE.1, scale).unwrap();
        host.set_full_redraw(false);
        Self { host, rig: Rig { rt, ui, start, pending: Vec::new(), cdn, asked: 0 }, last: start }
    }

    fn step(&mut self, watch: &mut Watch, input: &[InputEvent]) {
        std::thread::sleep(FRAME.saturating_sub(self.last.elapsed()));
        let dt = self.last.elapsed().as_secs_f64();
        self.last = Instant::now();
        self.host.step(&mut self.rig, dt, input);
        watch.look(&self.rig, &self.host);
    }

    fn rest(&mut self, watch: &mut Watch, time: Duration) {
        let end = Instant::now() + time;
        while Instant::now() < end {
            self.step(watch, &[]);
        }
    }

    /// Until everything on the screen is sharp.
    fn settle(&mut self, watch: &mut Watch) -> f64 {
        let from = Instant::now();
        while from.elapsed() < Duration::from_secs(10) {
            self.step(watch, &[]);
            if !watch.known.is_empty() && watch.open.is_empty() && self.rig.pending.is_empty() {
                break;
            }
        }
        self.rig.start.elapsed().as_secs_f64() * 1000.
    }

    /// `speed` in points a second.
    fn scroll(&mut self, watch: &mut Watch, at: Vec2, speed: f32, time: Duration) {
        self.step(watch, &[InputEvent::PointerMoved(at)]);
        let end = Instant::now() + time;
        while Instant::now() < end {
            let moved = speed * self.last.elapsed().max(FRAME).as_secs_f32();
            self.step(watch, &[InputEvent::ScrollPrecise(vec2(0., -moved))]);
        }
        self.settle(watch);
    }

    fn open(&mut self, page: &str) {
        let effects = self.rig.ui.app.act(Action::Go(Location::parse(page).unwrap()), self.host.ctx.time);
        self.rig.carry_out(effects);
    }
}

#[cfg(windows)]
fn private_mib() -> f64 {
    use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut c: PROCESS_MEMORY_COUNTERS = unsafe { std::mem::zeroed() };
    c.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    if unsafe { GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) } == 0 {
        return 0.0;
    }
    c.PagefileUsage as f64 / (1024.0 * 1024.0)
}

#[cfg(not(windows))]
fn private_mib() -> f64 {
    0.0
}

#[test]
#[ignore = "timings, run alone on a quiet PC"]
fn what_the_eye_waits_for() {
    let ms = Duration::from_millis;
    let cdn = Arc::new(KeepAliveCdn::start(ms(35), ms(55), ms(75)));
    let list = format!("/playlist/{:022}", 0);
    for scale in [1.25, 1.5] {
        println!("scale {scale}");
        let dir = TempDir::new().unwrap();
        for state in ["cold", "warm"] {
            for (name, page, at, speed) in [
                ("home", "/", vec2(800., 500.), 1500.),
                ("library", "/", vec2(140., 450.), 2000.),
                ("list of 2000", list.as_str(), vec2(800., 500.), 3000.),
            ] {
                // The library is scrolled in a cache of its own, because Home is open next to it.
                let own = dir.path().join(name.split(' ').next().unwrap());
                let mut b = Bench::new(&own, &cdn, page, scale);
                let mut watch = Watch::default();
                let all = b.settle(&mut watch);
                watch.show(&format!("{name}, {state}, all {all:.0} ms"), &cdn);
                let mut watch = Watch::default();
                b.scroll(&mut watch, at, speed, ms(2500));
                watch.show(&format!("{name}, {state}, scrolled"), &cdn);
                b.rig.rt.shutdown();
            }
        }
    }

    let dir = TempDir::new().unwrap();
    let mut b = Bench::new(dir.path(), &cdn, "/", 1.25);
    let mut watch = Watch::default();
    b.settle(&mut watch);
    b.rest(&mut watch, ms(1500));
    watch.show("home, at rest", &cdn);
    let (idle, asked) = (private_mib(), b.rig.asked);

    let mut watch = Watch::default();
    for i in 0..50 {
        b.open(&format!("/playlist/{:022}", 1 + i));
        b.rest(&mut watch, ms(60));
    }
    b.settle(&mut watch);
    b.rest(&mut watch, ms(1000));
    watch.show("50 pages, 60 ms each", &cdn);
    println!("  {} questions to the server", b.rig.asked - asked);

    let mut watch = Watch::default();
    for i in 0..20 {
        b.open(&format!("/playlist/{:022}", 100 + i));
        b.rest(&mut watch, ms(500));
    }
    watch.show("20 pages, 500 ms each", &cdn);
    let after = private_mib();
    let (textures, waiting) = b.rig.ui.pictures.memory_bytes();
    b.host.sleep(&mut b.rig);
    std::thread::sleep(ms(1000));
    let tray = private_mib();
    println!(
        "private MiB: at rest {idle:.1}, after 70 pages {after:.1}, in the tray {tray:.1}. Pictures {:.1}, waiting {:.1}",
        textures as f64 / 1048576.,
        waiting as f64 / 1048576.
    );
    b.rig.rt.shutdown();
}
