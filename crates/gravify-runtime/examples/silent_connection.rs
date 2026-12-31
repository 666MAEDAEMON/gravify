//! A connection that is up but says nothing any more: the real runtime and transport against a server on 127.0.0.1 behind
//! a line that falls silent or is slow. All runs go on at the same time: they wait and hardly compute.
//!   silent_connection            lines that say nothing: every limit of the app and every number below is a fifth
//!   silent_connection full       the same with the limits of the app, takes three minutes
//!   silent_connection living     slow lines and slow servers, with the limits of the app
//!   silent_connection pings           what pings would do to a slow line, with a client of their own
#[path = "../../gravify-api/tests/common/wire.rs"]
mod wire;

use async_trait::async_trait;
use gravify_api::client::EndpointConfig;
use gravify_api::proxy::{choose, Proxy, ProxyKind};
use gravify_api::{ApiError, AuthMode, LiveConfig, LiveTransport, Transport, TransportRequest, TransportResponse};
use gravify_runtime::{Runtime, RuntimeConfig};
use gravify_state::cache::{Cache, Keep};
use gravify_state::Failure;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use wire::{after, client_token, Reply, Wire};

/// What the limits of the app are divided by.
static FASTER: AtomicU32 = AtomicU32::new(1);

fn faster() -> u32 {
    FASTER.load(Relaxed)
}

const fn secs(s: u64) -> Duration {
    Duration::from_secs(s)
}

/// The real transport, without a sign-in.
struct Open(LiveTransport);

#[async_trait]
impl Transport for Open {
    async fn send(&self, mut req: TransportRequest) -> Result<TransportResponse, ApiError> {
        req.auth = AuthMode::None;
        self.0.send(req).await
    }
}

struct App {
    /// With the gate of the runtime.
    transport: Arc<dyn Transport>,
    threads: tokio::runtime::Handle,
    wire: Arc<Wire>,
}

/// The runtime of an app may not end inside another one.
static RUNTIMES: Mutex<Vec<(Runtime, tempfile::TempDir)>> = Mutex::new(Vec::new());

impl App {
    async fn new(wire: Arc<Wire>, two: bool, token: bool) -> Arc<Self> {
        let app = LiveConfig::default();
        let live = LiveConfig {
            request_timeout: app.request_timeout / faster(),
            silence: app.silence / faster(),
            base_backoff: app.base_backoff / faster(),
            client_token_url: token.then(|| format!("{}/client-token", wire.url)),
            http2_without_tls: two,
            // As `Runtime` sets it for the real backend.
            max_rate_limit_retries: 0,
            ..app
        };
        let start = move || {
            let dir = tempfile::tempdir().unwrap();
            let mut config = RuntimeConfig::custom(Arc::new(Open(LiveTransport::new(live, None).unwrap())), true);
            config.endpoints = EndpointConfig {
                api_partner_base: wire.url.clone(),
                spclient_base: wire.url.clone(),
                image_upload_base: wire.url.clone(),
            };
            config.settings_path = dir.path().join("settings.json");
            config.translation_dir = dir.path().join("translation");
            config.pictures.cache_dir = dir.path().join("pictures");
            config.time_zone = Some("UTC".into());
            config.watch_network = false;
            let rt = Runtime::start(config, || ()).unwrap();
            let (transport, threads) = (rt.client().transport().clone(), rt.handle().clone());
            RUNTIMES.lock().unwrap().push((rt, dir));
            Arc::new(Self { transport, threads, wire })
        };
        tokio::task::spawn_blocking(start).await.unwrap()
    }

    fn read(&self, path: &str) -> TransportRequest {
        TransportRequest::get(format!("{}/{path}", self.wire.url))
    }

    /// The seconds until the end, and how it ended.
    async fn send(&self, req: TransportRequest) -> (f64, String) {
        let (transport, since) = (self.transport.clone(), Instant::now());
        // On the threads of the app.
        let end = self.threads.spawn(async move { transport.send(req).await }).await.unwrap();
        let end = end.map_or_else(|e| format!("{e:?}").split('(').next().unwrap().into(), |r| r.status.to_string());
        (since.elapsed().as_secs_f64(), end)
    }

    fn start(self: &Arc<Self>, req: TransportRequest) -> tokio::task::JoinHandle<(f64, String)> {
        let me = self.clone();
        tokio::spawn(async move { me.send(req).await })
    }
}

fn write(app: &App, path: &str) -> TransportRequest {
    TransportRequest::post_json(format!("{}/{path}", app.wire.url), &serde_json::json!({})).unwrap()
}

fn name(two: bool) -> &'static str {
    if two {
        "HTTP/2"
    } else {
        "HTTP/1.1"
    }
}

/// `old` requests lose their connection. Then somebody opens a page.
async fn page_behind(two: bool, old: usize, writes: bool) -> String {
    let app = App::new(Wire::start().await, two, false).await;
    let warm: Vec<_> = (0..6).map(|n| app.start(app.read(&format!("warm/{n}")))).collect();
    for one in warm {
        one.await.unwrap();
    }
    let was = app.wire.connections();
    app.wire.fall_silent();
    let before: Vec<_> = (0..old)
        .map(|n| app.start(if writes { write(&app, &format!("old/{n}")) } else { app.read(&format!("old/{n}")) }))
        .collect();
    tokio::time::sleep(Duration::from_millis(100)).await;
    let (at, end) = app.send(app.read("page")).await;
    let mut ends = Vec::new();
    for one in before {
        ends.push(one.await.unwrap());
    }
    ends.sort_by(|a, b| a.0.total_cmp(&b.0));
    let last = ends.last().unwrap();
    format!(
        "{}, {old} {} without an answer: the page {end} after {at:.1} s. The old ones end after {:.1} to {:.1} s, the last {}. They arrived {} times, new connections {}",
        name(two), if writes { "writes" } else { "reads" }, ends[0].0, last.0, last.1, app.wire.count("old/"), app.wire.connections() - was
    )
}

async fn token(n: usize) -> String {
    let app = App::new(Wire::start().await, true, true).await;
    app.wire.answer(|what, _| if what.contains("client-token") { client_token() } else { Reply::default() });
    // The first connection is made and silent at once.
    let line = app.wire.clone();
    line.all_silent(true);
    let all: Vec<_> = (0..n).map(|n| app.start(app.read(&format!("page/{n}")))).collect();
    line.until_seen("client-token", 1).await;
    line.all_silent(false);
    let mut ends = Vec::new();
    for one in all {
        ends.push(one.await.unwrap());
    }
    ends.sort_by(|a, b| a.0.total_cmp(&b.0));
    let ok = ends.iter().filter(|e| e.1 == "200").count();
    format!(
        "the first request for a client token is swallowed, {n} pages at once: {ok} answered, the first ends after {:.1} s, the last after {:.1} s, token asked for {} times",
        ends[0].0, ends[n - 1].0, app.wire.count("client-token")
    )
}

/// The server is there and says nothing for three minutes. The pages stay open and ask again as the state of the app does.
async fn never(pages: usize) -> String {
    let app = App::new(Wire::start().await, true, false).await;
    app.send(app.read("warm")).await;
    app.wire.all_silent(true);
    let since = Instant::now();
    let mut state = Cache::<usize, ()>::new(Keep { fresh: 300., unused: 1e6, most: 100 });
    let (tx, mut ended) = tokio::sync::mpsc::unbounded_channel();
    while since.elapsed() < secs(180) / faster() {
        let now = since.elapsed().as_secs_f64() * f64::from(faster());
        while let Ok(page) = ended.try_recv() {
            state.fill(&page, Err(Failure::Other), now);
        }
        for page in 0..pages {
            if state.want(&page, now) {
                let (me, tx) = (app.clone(), tx.clone());
                tokio::spawn(async move {
                    me.send(me.read(&format!("page/{page}"))).await;
                    let _ = tx.send(page);
                });
            }
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let seen = app.wire.seen.lock().unwrap();
    let until =
        |s: u64| seen.iter().filter(|(at, _, name)| name.contains("page/") && *at < since + secs(s) / faster()).count();
    format!(
        "never an answer, {pages} pages: requests until 9, 29, 59, 89, 119, 149, 179 s: {:?}",
        [9, 29, 59, 89, 119, 149, 179].map(until)
    )
}

/// Living lines, which must not get worse.
async fn living(what: &str, trip: u64, width: usize, pages: usize, reply: Reply) -> String {
    let app = App::new(Wire::slow(Duration::from_millis(trip), width).await, true, false).await;
    app.send(app.read("warm")).await;
    let size = reply.body.len();
    app.wire.answer(move |_, _| reply.clone());
    let all: Vec<_> = (0..pages).map(|n| app.start(app.read(&format!("page/{n}")))).collect();
    let mut ends = Vec::new();
    for one in all {
        ends.push(one.await.unwrap());
    }
    ends.sort_by(|a, b| a.0.total_cmp(&b.0));
    let ok = ends.iter().filter(|e| e.1 == "200").count();
    format!(
        "{what}, {pages} pages of {} KB: {ok} answered, after {:.1} to {:.1} s, requests {}, connections {}",
        size / 1000,
        ends[0].0,
        ends[pages - 1].0,
        app.wire.count("page/"),
        app.wire.connections()
    )
}

/// One answer that starts late and then comes slowly, and a client that sends pings.
async fn pinged(ping: Option<u64>, think: Duration, size: usize) -> String {
    let wire = Wire::slow(Duration::from_millis(600), 12_500).await;
    let mut client = reqwest::Client::builder().no_proxy().http2_prior_knowledge().timeout(secs(60));
    if let Some(s) = ping {
        client = client.http2_keep_alive_interval(secs(s)).http2_keep_alive_timeout(secs(s));
    }
    let client = client.build().unwrap();
    client.get(format!("{}/warm", wire.url)).send().await.unwrap();
    wire.answer(move |_, _| after(think, size));
    let since = Instant::now();
    let end = async { client.get(format!("{}/page", wire.url)).send().await?.bytes().await }.await;
    let end = end.map_or_else(
        |e| {
            use std::error::Error;
            let mut why: &dyn Error = &e;
            while let Some(next) = why.source() {
                why = next;
            }
            format!("fails: {why}")
        },
        |b| format!("{} KB", b.len() / 1000),
    );
    let ping = ping.map_or("no pings".into(), |s| format!("a ping after {s} s, {s} s of patience"));
    format!(
        "{ping}: an answer of {} KB that starts after {:.1} s, 600 ms, 0.1 Mbit/s: {end} after {:.1} s",
        size / 1000,
        think.as_secs_f64(),
        since.elapsed().as_secs_f64()
    )
}

fn main() {
    choose(Proxy { kind: ProxyKind::Direct, ..Proxy::default() });
    let own = tokio::runtime::Runtime::new().unwrap();
    own.block_on(all());
    drop(own);
    RUNTIMES.lock().unwrap().clear();
}

async fn all() {
    let mut runs: Vec<std::pin::Pin<Box<dyn std::future::Future<Output = String> + Send>>> = Vec::new();
    let which = std::env::args().nth(1).unwrap_or_default();
    if which == "pings" {
        for ping in [None, Some(5), Some(10), Some(20)] {
            // The ping leaves when nothing came for so long. Once its answer is quick, once it meets that of the server.
            let every = secs(ping.unwrap_or(5));
            for think in [every + secs(1), every - Duration::from_millis(400)] {
                runs.push(Box::pin(pinged(ping, think, 300_000)));
            }
        }
    } else if which == "living" {
        runs.push(Box::pin(living("600 ms, 0.1 Mbit/s", 600, 12_500, 6, after(Duration::ZERO, 40_000))));
        runs.push(Box::pin(living("600 ms, 0.1 Mbit/s, 6 s of thought", 600, 12_500, 2, after(secs(6), 100_000))));
        runs.push(Box::pin(living("600 ms, 0.1 Mbit/s, 9 s of thought", 600, 12_500, 1, after(secs(9), 200_000))));
        for (think, pages, size) in [(12, 1, 200_000), (12, 6, 25_000), (25, 1, 40_000), (25, 6, 8_000)] {
            let what = format!("600 ms, 0.1 Mbit/s, {think} s of thought");
            runs.push(Box::pin(async move { living(&what, 600, 12_500, pages, after(secs(think), size)).await }));
        }
        runs.push(Box::pin(living("8 s of thought", 35, 0, 6, after(secs(8), 1000))));
        runs.push(Box::pin(living("12 s of thought", 35, 0, 6, after(secs(12), 1000))));
        runs.push(Box::pin(living("25 s of thought", 35, 0, 6, after(secs(25), 1000))));
        let since = Instant::now();
        drop(LiveTransport::new(LiveConfig::default(), None).unwrap());
        println!("a client for new connections is made in {:.2} ms", since.elapsed().as_secs_f64() * 1000.);
        runs.push(Box::pin(living("35 ms, no limit", 35, 0, 12, after(Duration::ZERO, 40_000))));
    } else {
        FASTER.store(if which == "full" { 1 } else { 5 }, Relaxed);
        for two in [true, false] {
            for old in [6, 12] {
                runs.push(Box::pin(page_behind(two, old, false)));
            }
        }
        runs.push(Box::pin(page_behind(true, 1, true)));
        runs.push(Box::pin(page_behind(true, 6, true)));
        runs.push(Box::pin(token(1)));
        runs.push(Box::pin(token(8)));
        for pages in [1, 6, 12] {
            runs.push(Box::pin(never(pages)));
        }
    }
    for run in runs.into_iter().map(tokio::spawn).collect::<Vec<_>>() {
        println!("{}", run.await.unwrap());
    }
}
