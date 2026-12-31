//! A made-up service at the other end of a proxy on this PC. It writes down every request as it came over the wire.
//!
//! The borrowed loader knows only the real names of the servers and insists on TLS. On Linux a certificate for them can
//! be given to this process alone, so both loaders run there. Windows would want it in the store of the system, which a
//! test must not touch: there only our loader runs, without TLS and with a made-up license.
#![allow(dead_code)]

use gravify_api::wire::{write_bytes_field as bytes, write_string_field as text, write_varint_field as number};
use gravify_api::{AccessTokens, ApiError, SecretString, Servers, SongRequests};
use gravify_audio::stream::Later;
use gravify_engine::loader::{BorrowedLicense, License, Loader, Opener, Refusal};
use gravify_engine::service::LoadError;
use rustify_audio::GrowingAudio;
use rustify_core::auth::{TokenAnswer, TokenSource};
use rustify_core::spclient::{Chunk, Chunks};
use rustify_core::{AuthSession, SpotifyError};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const DEVICE: &str = "00112233445566778899aabbccddeeff00112233";
pub const ACCOUNT: &str = "Made Up";
pub const TLS: bool = cfg!(target_os = "linux");

#[derive(Clone, Debug)]
pub struct Answer {
    pub status: u16,
    pub headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
    /// The connection ends after so many bytes of the body.
    pub cut: Option<usize>,
    /// It does not end there, but nothing comes any more. Without `cut` there is no answer at all.
    pub silent: bool,
    /// A pause after every 16 KiB.
    pub pace: Duration,
}

impl Answer {
    pub fn status(status: u16) -> Self {
        Self { status, headers: vec![], body: vec![], cut: None, silent: false, pace: Duration::ZERO }
    }

    pub fn ok(body: Vec<u8>) -> Self {
        Self { body, ..Self::status(200) }
    }

    pub fn wait(seconds: u64) -> Self {
        Self { headers: vec![("retry-after", seconds.to_string())], ..Self::status(429) }
    }
}

/// One request. `kind` is a short name for it.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Asked {
    pub kind: String,
    pub line: String,
    pub head: Vec<String>,
    pub body: Vec<u8>,
    /// What had been answered when it came.
    pub after: Vec<String>,
}

fn masked(line: &str) -> String {
    match line.split_once(": ") {
        Some((name @ ("authorization" | "client-token" | "proxy-authorization"), _)) => format!("{name}: ..."),
        _ => line.to_owned(),
    }
}

impl std::fmt::Debug for Asked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let head: Vec<_> = self.head.iter().map(|l| masked(l)).collect();
        write!(f, "{} <{}> {head:?} {:02x?} after {:?}", self.kind, self.line, self.body, self.after)
    }
}

/// A song as the service knows it.
#[derive(Clone, Default)]
pub struct Song {
    pub title: &'static str,
    pub isrc: &'static str,
    pub ms: u64,
    /// Numbers of formats. The id of each file is made of the id of the song and that number.
    pub formats: Vec<u32>,
    pub level: Option<(f32, f32)>,
    pub album: Option<(f32, f32)>,
    /// Ids of other releases.
    pub others: Vec<&'static str>,
    /// What plays in its place.
    pub stand_in: Option<&'static str>,
}

type Rule = Box<dyn Fn(usize) -> Option<Answer> + Send>;

#[derive(Default)]
pub struct World {
    tls: bool,
    songs: HashMap<String, Song>,
    /// What the files hold. The same for all of them.
    pub audio: Vec<u8>,
    rules: Vec<(String, Rule)>,
    counts: HashMap<String, usize>,
    renewed: bool,
}

/// 22 letters, as the ids of the service have.
pub fn id(short: &str) -> String {
    format!("{short:0>22}")
}

pub fn uri(short: &str) -> String {
    format!("spotify:track:{}", id(short))
}

/// The 16 bytes behind an id: a number in base 62, digits before small letters before capital ones.
fn gid(id: &str) -> [u8; 16] {
    let mut number = 0u128;
    for letter in id.bytes() {
        let value = match letter {
            b'0'..=b'9' => letter - b'0',
            b'a'..=b'z' => letter - b'a' + 10,
            _ => letter - b'A' + 36,
        };
        number = number * 62 + u128::from(value);
    }
    number.to_be_bytes()
}

fn file_id(song: &str, format: u32) -> [u8; 20] {
    let mut out = [format as u8; 20];
    out[..16].copy_from_slice(&gid(&id(song)));
    out
}

pub fn file_name(song: &str, format: u32) -> String {
    file_id(song, format).iter().map(|b| format!("{b:02x}")).collect()
}

fn part(number: u32, inner: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    bytes(&mut out, number, inner);
    out
}

fn wrap(value: &[u8]) -> Vec<u8> {
    [2, 3, 3, 2].iter().rev().fold(value.to_vec(), |inner, n| part(*n, &inner))
}

fn level((loud, peak): (f32, f32)) -> Vec<u8> {
    [&[1 << 3 | 5][..], &loud.to_le_bytes(), &[2 << 3 | 5], &peak.to_le_bytes()].concat()
}

impl World {
    pub fn song(&mut self, short: &str, song: Song) {
        self.songs.insert(id(short), song);
    }

    /// Answers a kind of request in its own way. The number says how often it came before.
    pub fn rule(&mut self, kind: &str, answer: impl Fn(usize) -> Option<Answer> + Send + 'static) {
        self.rules.push((kind.into(), Box::new(answer)));
    }

    fn files(&self, song: &Song, id: &str) -> Vec<u8> {
        let mut out = Vec::new();
        for format in &song.formats {
            let mut file = part(1, &file_id(id, *format));
            number(&mut file, 2, (*format).into());
            bytes(&mut out, 1, &part(1, &file));
        }
        for (n, of) in [(2, song.level), (3, song.album)] {
            if let Some(of) = of {
                bytes(&mut out, n, &level(of));
            }
        }
        out
    }

    fn about(&self, song: &Song) -> Vec<u8> {
        let (mut isrc, mut out) = (Vec::new(), Vec::new());
        text(&mut isrc, 1, "isrc");
        text(&mut isrc, 2, song.isrc);
        text(&mut out, 2, song.title);
        bytes(&mut out, 4, &part(2, b"Nobody"));
        number(&mut out, 7, song.ms * 2);
        bytes(&mut out, 10, &isrc);
        for other in &song.others {
            bytes(&mut out, 13, &part(1, &gid(&id(other))));
        }
        out
    }

    /// The short name of a request, how slow the answer is beside the others, and the answer.
    fn answer(&mut self, line: &str, head: &[String], body: &[u8]) -> (String, Duration, Answer) {
        let after = |mark: &str| line.split_once(mark).map(|(_, rest)| rest.split(['?', ' ']).next().unwrap());
        let short = |id: &str| id.trim_start_matches('0').to_owned();
        let ms = Duration::from_millis;
        let (kind, slow, usual) = if line.contains("/clienttoken") {
            let token = if self.renewed { "client-two" } else { "client-one" };
            ("token".into(), ms(20), Answer::ok(part(2, &part(1, token.as_bytes()))))
        } else if line.contains("/extended-metadata") {
            let all = String::from_utf8_lossy(body);
            let at = all.find("spotify:").unwrap();
            let id: String = all[at..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == ':').collect();
            let id = id.rsplit(':').next().unwrap();
            // The number of the kind is the last byte.
            let files = body.last() == Some(&5);
            let kind = format!("{} {}", if files { "files" } else { "about" }, short(id));
            let song = self.songs.get(id).cloned();
            let value = song.map(|s| if files { self.files(&s, id) } else { self.about(&s) });
            (kind, ms(20), value.map_or(Answer::status(404), |v| Answer::ok(wrap(&v))))
        } else if let Some(at) = after("/track-playback/v1/media/spotify%3Atrack%3A") {
            let plays = self.songs.get(at).and_then(|s| s.stand_in).map_or(at.to_owned(), id);
            let plays = format!("spotify:track:{plays}");
            let body =
                serde_json::json!({"media": {&plays: {"item": {"track_type": "AUDIO", "metadata": {"uri": plays}}}}});
            (format!("release {}", short(at)), ms(100), Answer::ok(body.to_string().into_bytes()))
        } else if let Some(at) = after("/interactive/") {
            let (_, file) = at.split_once('/').unwrap();
            let scheme = if self.tls { "https" } else { "http" };
            let urls = ["one", "two"].map(|n| format!("{scheme}://cdn-{n}.invalid/{file}"));
            let body = serde_json::json!({"result": "CDN", "cdnurl": urls}).to_string().into_bytes();
            (format!("address {file}"), ms(20), Answer::ok(body))
        } else if let Some(file) = after("/key/") {
            (format!("license {file}"), ms(200), Answer::ok(LICENSE.to_vec()))
        } else {
            let host = line.split("cdn-").nth(1).unwrap().split('.').next().unwrap();
            let range = head.iter().find_map(|h| h.strip_prefix("range: bytes=")?.strip_suffix('-')).unwrap();
            let (from, len) = (range.parse::<usize>().unwrap(), self.audio.len());
            let headers = vec![("content-range", format!("bytes {from}-{}/{len}", len - 1))];
            let answer = Answer { status: 206, headers, ..Answer::ok(self.audio[from..].to_vec()) };
            (format!("data {host} {}", after(".invalid/").unwrap()), ms(20), answer)
        };
        let count = self.counts.entry(kind.clone()).or_default();
        let ruled = self.rules.iter().rev().filter(|(k, _)| kind.starts_with(k)).find_map(|(_, r)| r(*count));
        *count += 1;
        let mut answer = ruled.unwrap_or(usual.clone());
        if answer.status == 206 && answer.body.is_empty() {
            answer = Answer { cut: answer.cut, silent: answer.silent, pace: answer.pace, ..usual };
        }
        self.renewed |= kind.starts_with("license") && answer.status == 401;
        (kind, slow, answer)
    }
}

/// Made up.
const LICENSE: [u8; 24] = [0x0a, 0x10, 9, 8, 7, 6, 5, 4, 3, 2, 1, 0, 1, 2, 3, 4, 5, 6, 0x12, 4, 2, 0, 0, 0];

/// `plain` as the made-up service sends it.
fn locked(plain: &[u8], tls: bool) -> Vec<u8> {
    // Each file once: it takes a while.
    static DONE: Mutex<Vec<(Vec<u8>, Vec<u8>)>> = Mutex::new(Vec::new());
    if !tls {
        return plain.to_vec();
    }
    let mut done = DONE.lock().unwrap();
    if let Some((_, data)) = done.iter().find(|(of, _)| of == plain) {
        return data.clone();
    }
    // The borrowed code does this as well.
    let mut data = plain.to_vec();
    let mut engine = rustify_core::playplay::PlayPlayEngine::new().map_err(|e| e.to_string()).unwrap();
    let key = engine.derive(&LICENSE).map_err(|e| e.to_string()).unwrap();
    engine.init_cipher(&key).map_err(|e| e.to_string()).unwrap();
    engine.decrypt(0, &mut data).map_err(|e| e.to_string()).unwrap();
    done.push((plain.to_vec(), data.clone()));
    data
}

/// Nothing happened for so long, so whoever wanted to ask something has asked it.
const QUIET: Duration = Duration::from_millis(100);

/// Answers go out one after another, the quick kinds first, and each only when nothing else is on its way. So what was
/// answered before a request came does not depend on how busy this PC is.
#[derive(Default)]
struct Turns {
    waiting: std::collections::BTreeSet<(Duration, String, usize)>,
    count: usize,
    /// Connections that do not carry anything yet.
    opening: usize,
    last: Option<Instant>,
}

impl Turns {
    fn moved(&mut self) {
        self.last = Some(Instant::now());
    }
}

#[derive(Default)]
struct Log {
    turns: Turns,
    asked: Vec<Asked>,
    done: Vec<String>,
    /// What each connection told the proxy about itself.
    logins: Vec<Option<String>>,
}

pub struct Net {
    pub port: u16,
    log: Arc<Mutex<Log>>,
    pub plain: Vec<u8>,
    busy: Arc<AtomicUsize>,
}

impl Net {
    pub fn start(plain: Vec<u8>, tls: bool, set: impl FnOnce(&mut World)) -> Self {
        let mut world = World { tls, audio: locked(&plain, tls), ..World::default() };
        set(&mut world);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (world, log, busy) =
            (Arc::new(Mutex::new(world)), Arc::<Mutex<Log>>::default(), Arc::<AtomicUsize>::default());
        let (seen, count) = (log.clone(), busy.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (world, log, busy) = (world.clone(), seen.clone(), count.clone());
                std::thread::spawn(move || accept(stream, &world, &log, &busy));
            }
        });
        Self { port, log, plain, busy }
    }

    pub fn asked(&self) -> Vec<Asked> {
        self.log.lock().unwrap().asked.clone()
    }

    pub fn kinds(&self) -> Vec<String> {
        self.asked().into_iter().map(|a| a.kind).collect()
    }

    pub fn logins(&self) -> Vec<Option<String>> {
        self.log.lock().unwrap().logins.clone()
    }

    /// Answers that are being sent.
    pub fn sending(&self) -> usize {
        self.busy.load(Ordering::SeqCst)
    }
}

fn read_head(from: &mut impl BufRead) -> Option<(String, Vec<String>)> {
    let mut lines = Vec::new();
    loop {
        let mut line = String::new();
        if from.read_line(&mut line).ok()? == 0 {
            return None;
        }
        match line.trim_end() {
            "" => break,
            line => lines.push(line.to_owned()),
        }
    }
    let first = (!lines.is_empty()).then(|| lines.remove(0))?;
    Some((first, lines))
}

fn login(head: &mut Vec<String>) -> Option<String> {
    let at = head.iter().position(|h| h.starts_with("proxy-authorization: "))?;
    Some(head.remove(at))
}

fn accept(stream: TcpStream, world: &Mutex<World>, log: &Mutex<Log>, busy: &AtomicUsize) {
    let _ = stream.set_nodelay(true);
    let begins = |more: bool| {
        let turns = &mut log.lock().unwrap().turns;
        turns.opening = if more { turns.opening + 1 } else { turns.opening - 1 };
        turns.moved();
    };
    begins(true);
    let mut plain = BufReader::new(stream);
    let mut peek = [0; 8];
    let seen = plain.get_ref().peek(&mut peek).is_ok();
    if !seen || !peek.starts_with(b"CONNECT") {
        begins(false);
        return serve(plain, "", world, log, busy);
    }
    let Some((first, mut head)) = read_head(&mut plain) else { return begins(false) };
    log.lock().unwrap().logins.push(login(&mut head));
    let host = first.split([' ', ':']).nth(1).unwrap().to_owned();
    let answered = write!(plain.get_mut(), "HTTP/1.1 200 OK\r\n\r\n");
    let stream = answered.ok().and_then(|()| tls(plain.into_inner()));
    begins(false);
    if let Some(stream) = stream {
        serve(BufReader::new(stream), &host, world, log, busy);
    }
}

/// Counts for as long as it lives.
struct Busy<'a>(&'a AtomicUsize);

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// `host` is empty when the requests name it themselves.
fn serve(
    mut stream: BufReader<impl Read + Write>,
    host: &str,
    world: &Mutex<World>,
    log: &Mutex<Log>,
    busy: &AtomicUsize,
) {
    while let Some((first, mut head)) = read_head(&mut stream) {
        busy.fetch_add(1, Ordering::SeqCst);
        let _busy = Busy(busy);
        if host.is_empty() {
            let login = login(&mut head);
            log.lock().unwrap().logins.push(login);
        }
        let length = head.iter().find_map(|h| h.strip_prefix("content-length: ")?.parse().ok()).unwrap_or(0);
        let mut body = vec![0; length];
        if stream.read_exact(&mut body).is_err() {
            return;
        }
        let mut parts = first.split(' ');
        let (method, target) = (parts.next().unwrap(), parts.next().unwrap());
        let line = format!("{method} {host}{}", target.trim_start_matches("http://"));
        let (kind, slow, answer) = {
            let mut world = world.lock().unwrap();
            let answer = world.answer(&line, &head, &body);
            let mut log = log.lock().unwrap();
            let mut after = log.done.clone();
            after.sort();
            log.asked.push(Asked { kind: answer.0.clone(), line, head, body, after });
            answer
        };
        let turn = {
            let turns = &mut log.lock().unwrap().turns;
            turns.moved();
            turns.count += 1;
            let turn = (slow, kind.clone(), turns.count);
            turns.waiting.insert(turn.clone());
            turn
        };
        loop {
            std::thread::sleep(Duration::from_millis(3));
            let mut log = log.lock().unwrap();
            let turns = &mut log.turns;
            let quiet = turns.opening == 0 && turns.last.is_some_and(|last| last.elapsed() > QUIET);
            if quiet && turns.waiting.first() == Some(&turn) {
                turns.waiting.remove(&turn);
                turns.moved();
                log.done.push(kind);
                break;
            }
        }
        if answer.silent && answer.cut.is_none() {
            // Until the other side has had enough.
            let _ = stream.read(&mut [0]);
            return;
        }
        let headers: String = answer.headers.iter().map(|(n, v)| format!("{n}: {v}\r\n")).collect();
        let len = answer.body.len();
        let start = format!("HTTP/1.1 {} x\r\n{headers}content-length: {len}\r\n\r\n", answer.status);
        let out = stream.get_mut();
        if out.write_all(start.as_bytes()).is_err() {
            return;
        }
        for part in answer.body[..answer.cut.unwrap_or(len)].chunks(16 * 1024) {
            if out.write_all(part).and_then(|()| out.flush()).is_err() {
                return;
            }
            std::thread::sleep(answer.pace);
        }
        if answer.silent {
            let _ = stream.read(&mut [0]);
            return;
        }
        if answer.cut.is_some() || out.flush().is_err() {
            return;
        }
    }
}

#[cfg(target_os = "linux")]
fn tls(stream: TcpStream) -> Option<native_tls::TlsStream<TcpStream>> {
    let (cert, key) = certificate();
    let identity = native_tls::Identity::from_pkcs8(cert, key).unwrap();
    native_tls::TlsAcceptor::new(identity).unwrap().accept(stream).ok()
}

#[cfg(not(target_os = "linux"))]
fn tls(_: TcpStream) -> Option<TcpStream> {
    panic!("a request with TLS, which cannot be answered here");
}

/// A certificate for the names of the servers that only this process believes in.
/// The first call changes the environment, so it comes before anything else that could look there.
#[cfg(target_os = "linux")]
pub fn certificate() -> &'static (Vec<u8>, Vec<u8>) {
    static MADE: std::sync::OnceLock<(Vec<u8>, Vec<u8>)> = std::sync::OnceLock::new();
    MADE.get_or_init(|| {
        // It has to be there for as long as clients are built, so it stays in the folder of the build.
        let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap().keep();
        let (cert, key) = (dir.join("cert.pem"), dir.join("key.pem"));
        let names = ["spclient.wg.spotify.com", "clienttoken.spotify.com", "cdn-one.invalid", "cdn-two.invalid"];
        let names = names.map(|n| format!("DNS:{n}")).join(",");
        let made = std::process::Command::new("openssl")
            .args([
                "req",
                "-x509",
                "-newkey",
                "ec",
                "-pkeyopt",
                "ec_paramgen_curve:prime256v1",
                "-nodes",
                "-days",
                "2",
                "-subj",
                "/CN=made-up",
                "-addext",
            ])
            .arg(format!("subjectAltName={names}"))
            .args(["-out".as_ref(), cert.as_os_str(), "-keyout".as_ref(), key.as_os_str()])
            .output()
            .expect("openssl makes the certificate");
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
        std::env::set_var("SSL_CERT_FILE", &cert);
        std::env::remove_var("SSL_CERT_DIR");
        (std::fs::read(&cert).unwrap(), std::fs::read(&key).unwrap())
    })
}

/// Everything of this process goes to the made-up service from now on, and with a wrong port nowhere.
pub fn go_through(port: u16, login: Option<(&str, &str)>) {
    let (username, password) = login.map(|(n, p)| (n.into(), p.into())).unwrap_or_default();
    let host = "127.0.0.1".into();
    let kind = gravify_api::proxy::ProxyKind::Http;
    let proxy = gravify_api::proxy::Proxy { kind, host, port: Some(port), username, password };
    gravify_api::proxy::choose(proxy.clone());
    gravify_engine::borrowed::use_proxy(Path::new("no such folder"), proxy);
}

/// A made-up sign-in. Each token is the one before plus one.
#[derive(Default)]
pub struct Login {
    count: AtomicU32,
    pub ended: bool,
}

impl Login {
    fn now(&self) -> String {
        format!("access-{}", self.count.load(Ordering::SeqCst))
    }

    fn next(&self, refused: &str) -> Option<String> {
        if self.ended {
            return None;
        }
        if refused == self.now() {
            self.count.fetch_add(1, Ordering::SeqCst);
        }
        Some(self.now())
    }

    pub fn replaced(&self) -> u32 {
        self.count.load(Ordering::SeqCst)
    }
}

#[async_trait::async_trait]
impl AccessTokens for Login {
    async fn token(&self) -> Result<SecretString, ApiError> {
        Ok(self.now().into())
    }

    async fn replace(&self, refused: &SecretString) -> Result<SecretString, ApiError> {
        self.next(refused.expose()).map(Into::into).ok_or(ApiError::SessionRevoked)
    }
}

impl TokenSource for Login {
    fn token(&self) -> TokenAnswer<'_> {
        Box::pin(async { Ok(self.now()) })
    }

    fn replace(&self, refused: String) -> TokenAnswer<'_> {
        Box::pin(async move { self.next(&refused).ok_or_else(|| SpotifyError::Io(std::io::Error::other("ended"))) })
    }
}

/// After these our loader asks once more. The borrowed one does not.
pub fn passes(status: u16) -> bool {
    matches!(status, 408 | 500 | 502 | 503 | 504)
}

/// Stands in for the borrowed one where that cannot be reached. The files are not locked then.
struct MadeUp {
    http: reqwest::Client,
    rest: Arc<Mutex<Option<Instant>>>,
}

impl License for MadeUp {
    fn ask(&self, file: String, token: SecretString) -> Later<Result<Opener, Refusal>> {
        let last = |why| Refusal { why, passes: false };
        let broken = |e: reqwest::Error| Refusal { why: LoadError::Network(e.to_string()), passes: true };
        let request = self.http.post(format!("http://spclient.wg.spotify.com/key/{file}"));
        let (request, rest) = (request.header("client-token", token.expose()).send(), self.rest.clone());
        Box::pin(async move {
            let answer = request.await.map_err(broken)?;
            match answer.status().as_u16() {
                200 => {}
                401 => return Err(last(LoadError::Unauthorized("401".into()))),
                403 => return Err(last(LoadError::Restricted("403".into()))),
                429 => {
                    let seconds = answer.headers()["retry-after"].to_str().unwrap().parse().unwrap();
                    let wait = Duration::from_secs(seconds);
                    *rest.lock().unwrap() = Some(Instant::now() + wait);
                    return Err(last(LoadError::RateLimited { rest: wait, message: "429".into() }));
                }
                other => return Err(Refusal { why: LoadError::Other(other.to_string()), passes: passes(other) }),
            }
            answer.bytes().await.map_err(broken)?;
            let open: Opener = Box::new(|mut chunks: Chunks, audio: &GrowingAudio| loop {
                match chunks.blocking_recv() {
                    Some(Chunk::Data(data)) => audio.push(&data).map_err(|e| LoadError::Network(e.to_string()))?,
                    Some(Chunk::End) => return Ok(()),
                    None => return Err(LoadError::Other("the download stopped".into())),
                }
            });
            Ok(open)
        })
    }

    fn rest(&self) -> Option<Duration> {
        let until = (*self.rest.lock().unwrap())?;
        until.checked_duration_since(Instant::now()).filter(|d| !d.is_zero())
    }
}

pub fn borrowed_session(login: &Arc<Login>) -> AuthSession {
    AuthSession::from_source(None, login.clone())
}

/// Our loader as the app starts it, or without TLS and with a made-up license. It goes where [`go_through`] said last.
pub fn our_loader(login: &Arc<Login>, dir: &Path, limit: u64, tls: bool) -> Loader {
    let servers = match tls {
        true => Servers::default(),
        false => Servers {
            spclient: "http://spclient.wg.spotify.com".into(),
            client_token: "http://clienttoken.spotify.com/v1/clienttoken".into(),
        },
    };
    let requests = SongRequests::new(login.clone(), DEVICE, servers).unwrap();
    if tls {
        let license = BorrowedLicense::new(&borrowed_session(login), DEVICE);
        return Loader::new(requests, license, dir, limit, Some(ACCOUNT));
    }
    let license = MadeUp { http: gravify_api::proxy::client().build().unwrap(), rest: Default::default() };
    Loader::new(requests, license, dir, limit, Some(ACCOUNT))
}
