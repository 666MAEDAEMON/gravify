//! Covers from servers that stall, cut, refuse or are slow, and from one that works. Everything is made up and the servers
//! are on this PC. `thin` (two minutes) and `gone` (six minutes) are only run when they are named.
//!   wh_stalled_pictures [normal] [stall] [cut] [all] [down] [bad] [back] [ahead] [thin] [gone] [together]
//! With `together` the modes run at the same time: good for those that wait for seconds, not for `normal`.
use gravify_runtime::{Runtime, RuntimeConfig};
use gravify_state::PictureRequest;
use std::path::Path;
use std::sync::atomic::{AtomicU64, AtomicU8, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

struct Nobody;

#[async_trait::async_trait]
impl gravify_api::transport::Transport for Nobody {
    async fn send(
        &self,
        _: gravify_api::transport::TransportRequest,
    ) -> Result<gravify_api::transport::TransportResponse, gravify_api::ApiError> {
        Err(gravify_api::ApiError::Network("unused".into()))
    }
}

/// Soft shapes with some grain, so that the files are about as long as covers are.
fn jpeg(side: u32) -> Vec<u8> {
    let mut x = side | 1;
    let img = image::RgbImage::from_fn(side, side, |px, py| {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        let (fx, fy) = (px as f32 / side as f32 * 9., py as f32 / side as f32 * 7.);
        let c = |a: f32| ((fx * a).sin() * (fy * a + a).cos() * 90. + 122. + (x % 13) as f32) as u8;
        image::Rgb([c(1.), c(1.7), c(0.6)])
    });
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 82).encode_image(&img).unwrap();
    out
}

const WORKS: u8 = 0;
/// Takes the request and says nothing.
const SILENT: u8 = 1;
/// Closes the connection instead of answering.
const CLOSES: u8 = 2;
/// Sends one half and then nothing.
const HALF: u8 = 3;

#[derive(Default)]
struct Stats {
    how: AtomicU8,
    requests: AtomicUsize,
    /// Requests being answered now, and the most there were.
    open: AtomicUsize,
    most: AtomicUsize,
    sent: AtomicU64,
    seen: Mutex<Vec<String>>,
}

struct Open(Arc<Stats>);

impl Drop for Open {
    fn drop(&mut self) {
        self.0.open.fetch_sub(1, SeqCst);
    }
}

/// `/<side>/<name>`, and `/cut/<side>/<name>` ends in the middle the first time, with `/broken` every time. `/never` gets no
/// answer. All connections share one line.
fn server(trip: Duration, bytes_per_second: Option<u64>) -> (String, Arc<Stats>) {
    let stats = Arc::new(Stats::default());
    let (tell, told) = std::sync::mpsc::channel();
    let s = stats.clone();
    std::thread::spawn(move || {
        let files = Arc::new([64, 300, 640].map(|side| (side, jpeg(side))));
        let line = Arc::new(tokio::sync::Mutex::new(()));
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async move {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            tell.send(listener.local_addr().unwrap()).unwrap();
            while let Ok((sock, _)) = listener.accept().await {
                let _ = sock.set_nodelay(true);
                let (stats, files, line) = (s.clone(), files.clone(), line.clone());
                tokio::spawn(async move {
                    let (read, mut write) = sock.into_split();
                    let mut read = BufReader::new(read);
                    // The connection itself takes a round trip, too.
                    let mut wait = trip * 2;
                    loop {
                        let (mut first, mut rest) = (String::new(), String::new());
                        if read.read_line(&mut first).await.unwrap_or(0) == 0 {
                            return;
                        }
                        while read.read_line(&mut rest).await.unwrap_or(0) > 2 {
                            rest.clear();
                        }
                        let path = first.split(' ').nth(1).unwrap_or("/").to_owned();
                        let again = {
                            let mut seen = stats.seen.lock().unwrap();
                            seen.push(path.clone());
                            seen.iter().filter(|p| **p == path).count() > 1
                        };
                        stats.requests.fetch_add(1, SeqCst);
                        stats.most.fetch_max(stats.open.fetch_add(1, SeqCst) + 1, SeqCst);
                        let _open = Open(stats.clone());
                        let how = stats.how.load(SeqCst);
                        if how == CLOSES {
                            return;
                        }
                        if how == SILENT || path.starts_with("/never") {
                            // Until the other side hangs up.
                            let _ = read.read_line(&mut rest).await;
                            return;
                        }
                        tokio::time::sleep(wait).await;
                        wait = trip;
                        let side = path.split('/').rev().nth(1).and_then(|s| s.parse().ok()).unwrap_or(300);
                        let body = &files.iter().find(|(s, _)| *s == side).unwrap().1;
                        let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len());
                        let _ = write.write_all(head.as_bytes()).await;
                        if how == HALF || path.starts_with("/broken") || (path.starts_with("/cut") && !again) {
                            let _ = write.write_all(&body[..body.len() / 2]).await;
                            if how == HALF {
                                let _ = read.read_line(&mut rest).await;
                            }
                            return;
                        }
                        // Servers send large pieces in turn, so one connection is silent while others are served.
                        for part in body.chunks(16 << 10) {
                            if let Some(speed) = bytes_per_second {
                                let _mine = line.lock().await;
                                tokio::time::sleep(Duration::from_secs_f64(part.len() as f64 / speed as f64)).await;
                            }
                            if write.write_all(part).await.is_err() {
                                return;
                            }
                            stats.sent.fetch_add(part.len() as u64, SeqCst);
                        }
                    }
                });
            }
        });
    });
    (format!("http://{}", told.recv().unwrap()), stats)
}

/// The real runtime as the program starts it, with every folder in `dir`.
fn runtime(dir: &Path) -> Runtime {
    let mut config = RuntimeConfig::custom(Arc::new(Nobody), false);
    config.settings_path = dir.join("settings.json");
    config.translation_dir = dir.join("translation");
    config.time_zone = Some("UTC".into());
    config.pictures.cache_dir = dir.join("pictures");
    let rt = Runtime::start(config, || {}).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    rt
}

fn req(url: String) -> PictureRequest {
    PictureRequest { url: url.into(), px: (215, 215), high: false }
}

/// Milliseconds until each answer, and whether it was a picture.
fn answers(rt: &Runtime, n: usize, since: Instant, limit: u64) -> Vec<(u64, bool, PictureRequest)> {
    let mut out = Vec::new();
    while out.len() < n {
        let left = (since + Duration::from_secs(limit)).saturating_duration_since(Instant::now());
        let Ok(a) = rt.pictures.recv_timeout(left) else { break };
        out.push((since.elapsed().as_millis() as u64, a.picture.is_some(), a.request));
    }
    out
}

/// How many pictures there are, when the first, the middle and the last came, and how many places stayed empty.
fn tell(got: &[(u64, bool, PictureRequest)], n: usize) -> String {
    let there: Vec<u64> = got.iter().filter(|g| g.1).map(|g| g.0).collect();
    let missing = n - there.len();
    if there.is_empty() {
        return format!("0 pictures, {missing} missing");
    }
    let at = |i: usize| there[i];
    format!("first {} half {} last {} ms, {missing} missing", at(0), at(there.len() / 2), at(there.len() - 1))
}

fn normal() {
    for trip in [35, 75, 300] {
        for n in [28, 200] {
            let (base, stats) = server(Duration::from_millis(trip), None);
            let dir = tempfile::tempdir().unwrap();
            let rt = runtime(dir.path());
            let start = Instant::now();
            (0..n).for_each(|i| rt.request_picture_progressive(req(format!("{base}/300/{i}")), None));
            let got = answers(&rt, n, start, 60);
            let (r, m) = (stats.requests.load(SeqCst), stats.most.load(SeqCst));
            println!("normal, {trip} ms, {n} covers: {}; {r} requests, at most {m} at once", tell(&got, n));
        }
    }
}

fn stall() {
    for dead in [0, 11, 12, 40] {
        let (good, _) = server(Duration::from_millis(50), None);
        let (bad, stats) = server(Duration::from_millis(50), None);
        stats.how.store(SILENT, SeqCst);
        let dir = tempfile::tempdir().unwrap();
        let rt = runtime(dir.path());
        (0..dead).for_each(|i| rt.request_picture(req(format!("{bad}/300/{i}"))));
        std::thread::sleep(Duration::from_millis(300));
        let start = Instant::now();
        let one = req(format!("{good}/300/good"));
        rt.request_picture(one.clone());
        let mut came = None;
        while came.is_none() && start.elapsed() < Duration::from_secs(25) {
            came = answers(&rt, 1, start, 25).into_iter().find(|g| g.2 == one && g.1).map(|g| g.0);
        }
        println!("stall, {dead} from the dead server: one from another after {came:?} ms");
    }
    let servers = [0; 3].map(|_| server(Duration::from_millis(50), None));
    servers[..2].iter().for_each(|(_, stats)| stats.how.store(SILENT, SeqCst));
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(dir.path());
    (0..80).for_each(|i| rt.request_picture(req(format!("{}/300/{i}", servers[i / 40].0))));
    std::thread::sleep(Duration::from_millis(300));
    let start = Instant::now();
    rt.request_picture(req(format!("{}/300/good", servers[2].0)));
    let got = answers(&rt, 81, start, 25).into_iter().find(|g| g.1).map(|g| g.0);
    println!("stall, 40 from each of two dead servers: one from a third after {got:?} ms");
}

fn cut() {
    let (base, stats) = server(Duration::from_millis(50), None);
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(dir.path());
    let start = Instant::now();
    (0..28).for_each(|i| rt.request_picture(req(format!("{base}{}/300/{i}", if i % 6 == 0 { "/cut" } else { "" }))));
    let got = answers(&rt, 28, start, 25);
    println!("cut, 5 of 28 in the middle: {}; {} requests", tell(&got, 28), stats.requests.load(SeqCst));
}

/// All covers of a page come from one server that has nothing to say for some seconds.
fn outage(what: &str, how: u8, seconds: u64, n: usize) {
    let (base, stats) = server(Duration::from_millis(50), None);
    stats.how.store(how, SeqCst);
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(dir.path());
    let (s, what_was) = (stats.clone(), what.to_owned());
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(seconds));
        println!(
            "  {} requests for {n} covers in {seconds} s without the server ({what_was})",
            s.requests.load(SeqCst)
        );
        s.how.store(WORKS, SeqCst);
    });
    let start = Instant::now();
    (0..n).for_each(|i| rt.request_picture(req(format!("{base}/300/{i}"))));
    // Without the fix all have an answer by then.
    let got = answers(&rt, n, start, 60);
    println!("{what} for {seconds} s, {n} covers: {}; {} requests", tell(&got, n), stats.requests.load(SeqCst));
}

/// One file that never comes, from a server that works. A page of 14 is opened while it is asked for again.
fn bad() {
    for (path, tries, what) in [("/broken", 4, "cut every time"), ("/never", 2, "never answered")] {
        let (base, stats) = server(Duration::from_millis(50), None);
        let dir = tempfile::tempdir().unwrap();
        let rt = runtime(dir.path());
        rt.request_picture(req(format!("{base}{path}/300/x")));
        while stats.requests.load(SeqCst) < tries {
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(300));
        let start = Instant::now();
        (0..14).for_each(|i| rt.request_picture(req(format!("{base}/300/{i}"))));
        // The file itself may get its answer first.
        let mut got = Vec::new();
        while got.len() < 14 && start.elapsed() < Duration::from_secs(40) {
            got.extend(answers(&rt, 1, start, 40).into_iter().filter(|g| !g.2.url.contains(path)));
        }
        println!("bad, one {what}: page of 14 {}", tell(&got, 14));
    }
}

/// The server falls silent, and after 3 s it works and the program hears that the connection is back.
fn back() {
    for n in [1, 2, 28] {
        let (base, stats) = server(Duration::from_millis(50), None);
        stats.how.store(SILENT, SeqCst);
        let dir = tempfile::tempdir().unwrap();
        let rt = runtime(dir.path());
        (0..n).for_each(|i| rt.request_picture(req(format!("{base}/300/{i}"))));
        std::thread::sleep(Duration::from_secs(3));
        stats.how.store(WORKS, SeqCst);
        let start = Instant::now();
        rt.notify_network_change(false);
        rt.notify_network_change(true);
        let got = answers(&rt, n, start, 40);
        println!("back after 3 s, {n} covers: {}; {} requests", tell(&got, n), stats.requests.load(SeqCst));
    }
}

/// Files for the disk only, from a server that closes every connection and works again after 2 s.
fn ahead() {
    let (base, stats) = server(Duration::from_millis(50), None);
    stats.how.store(CLOSES, SeqCst);
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime(dir.path());
    (0..28).for_each(|i| rt.prefetch_picture_url(format!("{base}/300/{i}").into()));
    std::thread::sleep(Duration::from_secs(2));
    let without = stats.requests.load(SeqCst);
    stats.how.store(WORKS, SeqCst);
    std::thread::sleep(Duration::from_secs(8));
    let with = stats.requests.load(SeqCst) - without;
    println!("ahead, 28 files: {without} requests without the server, {with} in the 8 s after it is back");
}

/// Requests to a server that never comes back, all cases at the same time.
fn gone() {
    let mut cases = Vec::new();
    for (how, what) in [(SILENT, "silent"), (CLOSES, "closing"), (HALF, "half and silent")] {
        for n in [1, 2, 28, 200] {
            cases.push(std::thread::spawn(move || {
                let (base, stats) = server(Duration::from_millis(50), None);
                stats.how.store(how, SeqCst);
                let dir = tempfile::tempdir().unwrap();
                let rt = runtime(dir.path());
                let start = Instant::now();
                (0..n).for_each(|i| rt.request_picture(req(format!("{base}/300/{i}"))));
                let got = answers(&rt, n, start, 345);
                let (first, last) = (got.first().map(|g| g.0), got.last().map(|g| g.0));
                let there = stats.requests.load(SeqCst);
                std::thread::sleep(Duration::from_secs(360).saturating_sub(start.elapsed()));
                let after = stats.requests.load(SeqCst) - there;
                format!("gone, {what}, {n} covers: {there} requests, {} answers from {first:?} to {last:?} ms, then {after} more until 360 s", got.len())
            }));
        }
    }
    cases.into_iter().for_each(|c| println!("{}", c.join().unwrap()));
}

/// Everything on the way at once at 0.1, 0.3 and 1 Mbit/s.
fn thin() {
    for speed in [12_500, 37_500, 125_000] {
        let (base, stats) = server(Duration::from_millis(300), Some(speed));
        let dir = tempfile::tempdir().unwrap();
        let rt = runtime(dir.path());
        let start = Instant::now();
        (0..14).for_each(|i| rt.request_picture(req(format!("{base}/640/{i}"))));
        let got = answers(&rt, 14, start, 170);
        let (r, kib) = (stats.requests.load(SeqCst), stats.sent.load(SeqCst) >> 10);
        println!("thin, {} kbit/s, 14 covers of 640 px: {}; {r} requests, {kib} KiB", speed / 125, tell(&got, 14));
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let want = |name: &str| {
        args.iter().any(|a| a == name) || (args.is_empty() && !["thin", "gone", "together"].contains(&name))
    };
    let all: [(&str, fn()); 10] = [
        ("normal", normal),
        ("stall", stall),
        ("cut", cut),
        ("all", || [1, 2, 28].into_iter().for_each(|n| outage("silent", SILENT, 5, n))),
        ("down", || {
            [1, 2, 28].into_iter().for_each(|n| outage("closing", CLOSES, 5, n));
            [1, 2, 28].into_iter().for_each(|n| outage("half and silent", HALF, 5, n));
        }),
        ("bad", bad),
        ("back", back),
        ("ahead", ahead),
        ("thin", thin),
        ("gone", gone),
    ];
    let wanted = all.into_iter().filter(|(name, _)| want(name));
    if want("together") {
        let running: Vec<_> = wanted.map(|(_, run)| std::thread::spawn(run)).collect();
        running.into_iter().for_each(|r| r.join().unwrap());
    } else {
        wanted.for_each(|(_, run)| run());
    }
}
