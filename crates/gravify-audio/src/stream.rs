//! A file that is read while it is being loaded.
//!
//! A task on Tokio asks for ranges: first what is needed next, then calmly the rest, as long as there is a cache to put
//! it in. A read never waits. Where nothing is there yet it fails with `WouldBlock`, the task goes there next, and the
//! owner is told when it makes sense to try again.

use crate::cache::{piece_len, pieces, Cache, Store, PIECE};
use aes::cipher::{KeyIvInit, StreamCipher, StreamCipherSeek};
use reqwest::header::{CONTENT_RANGE, RANGE, RETRY_AFTER};
use reqwest::StatusCode;
use std::fs::File;
use std::future::Future;
use std::io::{self, Read, Seek, SeekFrom};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub type Later<T> = Pin<Box<dyn Future<Output = T> + Send>>;
pub type Locate = Arc<dyn Fn() -> Later<Result<Addresses, String>> + Send + Sync>;
/// Called from any thread. Must not wait.
pub type Notify = Arc<dyn Fn() + Send + Sync>;

type Aes = ctr::Ctr128BE<aes::Aes128>;

/// Pieces that are loaded at once ahead of the reader.
const AHEAD: usize = 3;
/// The same when there is no disk and nothing else is loaded.
const AHEAD_WITHOUT_DISK: usize = 5;
const IN_MEMORY: usize = 4;
const IN_MEMORY_WITHOUT_DISK: usize = 8;
/// Pieces of one request for the rest of the file.
const CALM_PIECES: usize = 4;
/// A reader that ran dry is told to go on when this much is there.
const ENOUGH: u64 = 24 * 1024;
/// A file that grows from its beginning is opened when this much is there.
pub(crate) const START: u64 = 64 * 1024;

/// All addresses lead to the same file.
#[derive(Clone, Debug, Default)]
pub struct Addresses {
    pub urls: Vec<String>,
    pub good_for: Option<Duration>,
}

/// AES-128 in counter mode. Both values belong to the file and are never shown.
#[derive(Clone, PartialEq, Eq)]
pub struct Cipher {
    pub key: [u8; 16],
    pub start: [u8; 16],
}

impl std::fmt::Debug for Cipher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Cipher(..)")
    }
}

/// A sequential byte stream that grows while it is being read. Must never block.
pub trait Growing: Send + Sync + 'static {
    /// Reads bytes that have arrived at `at`. Returns `WouldBlock` when not yet available, `0` at EOF,
    /// or another error if loading failed.
    fn read_at(&self, at: u64, buf: &mut [u8]) -> io::Result<usize>;
    /// Bytes available from the start so far.
    fn available(&self) -> u64;
    /// Final byte length once complete. `None` while still growing.
    fn complete_len(&self) -> Option<u64>;
    /// Why loading failed, if it did.
    fn error(&self) -> Option<String>;
    /// Registers a non-blocking callback called whenever bytes arrive or the stream finishes or fails.
    fn subscribe(&self, wake: std::sync::Weak<dyn Fn() + Send + Sync>);
}

struct GrowingHandle {
    source: Arc<dyn Growing>,
    waits: Arc<Mutex<Option<u64>>>,
    _wake: Arc<dyn Fn() + Send + Sync>,
}

impl GrowingHandle {
    fn new(source: Arc<dyn Growing>, notify: Notify) -> Arc<Self> {
        let waits: Arc<Mutex<Option<u64>>> = Arc::new(Mutex::new(None));
        let (src, waiting) = (source.clone(), waits.clone());
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            let mut guard = waiting.lock().unwrap_or_else(|e| e.into_inner());
            let fire = match *guard {
                Some(need) => src.complete_len().is_some() || src.error().is_some() || src.available() >= need,
                None => false,
            };
            if fire {
                *guard = None;
                drop(guard);
                notify();
            }
        });
        source.subscribe(Arc::downgrade(&wake));
        Arc::new(Self { source, waits, _wake: wake })
    }

    /// Returns `true` if `need` bytes are already available (or the stream ended/failed).
    /// Otherwise arms the wake callback and returns `false`.
    fn ready_or_arm(&self, need: u64) -> bool {
        let satisfied =
            || self.source.complete_len().is_some() || self.source.error().is_some() || self.source.available() >= need;
        if satisfied() {
            return true;
        }
        let mut guard = self.waits.lock().unwrap_or_else(|e| e.into_inner());
        *guard = Some(need);
        if satisfied() {
            *guard = None;
            return true;
        }
        false
    }
}

/// How patient the loading is.
#[derive(Clone, Debug)]
pub struct Tuning {
    /// Between two requests for parts that are not needed soon.
    pub calm: Duration,
    /// After the second failure in a row. Doubles with each further one.
    pub backoff: Duration,
    /// Without a single byte in this time the connection counts as broken.
    pub patience: Duration,
    /// Failures in a row until the file is given up.
    pub tries: u32,
}

impl Default for Tuning {
    fn default() -> Self {
        Self {
            calm: Duration::from_millis(400),
            backoff: Duration::from_millis(500),
            patience: Duration::from_secs(10),
            tries: 6,
        }
    }
}

/// A file on a server.
pub struct Remote {
    /// Its name in the cache. Letters and digits only.
    pub name: String,
    pub locate: Locate,
    pub cipher: Option<Cipher>,
    pub http: reqwest::Client,
    pub cache: Option<Cache>,
    pub tuning: Tuning,
}

#[derive(Default)]
struct State {
    len: Option<u64>,
    memory: Vec<(usize, Arc<Vec<u8>>)>,
    /// The piece that is arriving, as far as it is there.
    filling: Option<(usize, Vec<u8>)>,
    store: Option<Store>,
    /// Where the reader is.
    focus: u64,
    /// The reader jumped to something that is missing.
    moved: bool,
    /// Somebody wants to know when this range is there.
    waits: Option<(u64, u64)>,
    /// Total bytes received over the network so far (for progress tracking).
    received: u64,
    error: Option<Arc<str>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Job {
    first: usize,
    /// Behind the last piece.
    end: usize,
    urgent: bool,
}

impl State {
    fn has(&self, piece: usize) -> bool {
        self.memory.iter().any(|m| m.0 == piece) || self.store.as_ref().is_some_and(|s| s.has(piece))
    }

    fn at_hand(&self, from: u64, n: u64) -> bool {
        let Some(len) = self.len else { return false };
        let end = from.saturating_add(n).min(len);
        let size = PIECE as u64;
        (from / size..end.div_ceil(size)).all(|p| {
            let filled = self.filling.as_ref().filter(|f| f.0 as u64 == p).map_or(0, |f| f.1.len() as u64);
            self.has(p as usize) || p * size + filled >= end
        })
    }

    fn missing(&self, from: usize, to: usize) -> Option<usize> {
        (from..to).find(|p| !self.has(*p))
    }

    /// The first piece that is needed soon and not there.
    fn urgent(&self) -> Option<(usize, usize)> {
        let count = pieces(self.len?);
        let ahead = if self.store.is_some() { AHEAD } else { AHEAD_WITHOUT_DISK };
        let focus = (self.focus / PIECE as u64) as usize;
        let end = (focus + ahead).min(count);
        Some((self.missing(focus, end)?, end))
    }

    fn next_job(&self) -> Option<Job> {
        let run = |first: usize, max: usize, urgent| {
            let end = (first..max).find(|p| self.has(*p)).unwrap_or(max);
            Some(Job { first, end, urgent })
        };
        let Some(len) = self.len else { return Some(Job { first: 0, end: AHEAD, urgent: true }) };
        if let Some((first, end)) = self.urgent() {
            return run(first, end, true);
        }
        self.store.as_ref()?;
        let count = pieces(len);
        let focus = (self.focus / PIECE as u64) as usize;
        let first = self.missing(focus.min(count), count).or_else(|| self.missing(0, count))?;
        run(first, (first + CALM_PIECES).min(count), false)
    }

    fn keep(&mut self, piece: usize, data: Arc<Vec<u8>>) {
        let focus = (self.focus / PIECE as u64) as usize;
        let max = if self.store.is_some() { IN_MEMORY } else { IN_MEMORY_WITHOUT_DISK };
        // What the reader has passed goes sooner than what it will reach.
        let distance = |p: usize| if p < focus { (focus - p) * 4 } else { p - focus };
        self.memory.push((piece, data));
        while self.memory.len() > max {
            let far = (0..self.memory.len()).max_by_key(|i| distance(self.memory[*i].0)).unwrap_or(0);
            self.memory.swap_remove(far);
        }
    }

    /// Copies what is there at `at`, without going beyond the end of a piece. `None` if it is missing.
    fn copy(&mut self, at: u64, out: &mut [u8]) -> Option<usize> {
        let (piece, from) = ((at / PIECE as u64) as usize, (at % PIECE as u64) as usize);
        if !self.memory.iter().any(|m| m.0 == piece) {
            if let Some(data) = self.store.as_mut().and_then(|s| s.read(piece)) {
                self.keep(piece, Arc::new(data));
            }
        }
        let memory = self.memory.iter().find(|m| m.0 == piece).map(|m| &m.1[..]);
        let data = memory.or(self.filling.as_ref().filter(|f| f.0 == piece).map(|f| &f.1[..]))?;
        let data = data.get(from..).filter(|d| !d.is_empty())?;
        let n = data.len().min(out.len());
        out[..n].copy_from_slice(&data[..n]);
        Some(n)
    }
}

struct Shared {
    state: Mutex<State>,
    changed: tokio::sync::Notify,
    notify: Notify,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Tells the owner if what it waits for is there, or never will be.
    fn tell(&self, mut state: MutexGuard<'_, State>) {
        let done = |(from, n)| state.error.is_some() || state.at_hand(from, n);
        if state.waits.is_some_and(done) {
            state.waits = None;
            drop(state);
            (self.notify)();
        }
    }
}

/// Loading ends when the last reader is gone.
struct Handle {
    shared: Arc<Shared>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Remote {
    pub fn open(self, notify: Notify, tokio: &tokio::runtime::Handle) -> Reader {
        let store = self.cache.as_ref().and_then(|c| c.open(&self.name));
        let state = State { len: store.as_ref().map(Store::len), store, ..State::default() };
        let shared = Arc::new(Shared { state: Mutex::new(state), changed: tokio::sync::Notify::new(), notify });
        let cipher = self.cipher.clone();
        let loader = Loader { remote: self, shared: shared.clone(), addresses: None, turn: 0 };
        let task = tokio.spawn(loader.run());
        Reader::new(Source::Remote(Arc::new(Handle { shared, task }), cipher))
    }
}

enum Trouble {
    /// The address is not valid, or not any more.
    Refused(StatusCode),
    /// The server wants to be left alone for a while.
    Busy(Option<Duration>),
    Broken(String),
    /// Trying again cannot help.
    Hopeless(String),
}

fn broken(e: reqwest::Error) -> Trouble {
    // The address may hold a signature.
    Trouble::Broken(e.without_url().to_string())
}

struct Loader {
    remote: Remote,
    shared: Arc<Shared>,
    addresses: Option<(Vec<String>, Option<Instant>)>,
    turn: usize,
}

impl Loader {
    async fn run(mut self) {
        let (mut failures, mut refused) = (0, 0);
        loop {
            let job = self.shared.lock().next_job();
            let Some(job) = job else {
                self.shared.changed.notified().await;
                continue;
            };
            if !job.urgent {
                tokio::select! {
                    _ = tokio::time::sleep(self.remote.tuning.calm) => {}
                    _ = self.shared.changed.notified() => continue,
                }
            }
            let trouble = match self.load(job).await {
                Ok(()) => {
                    (failures, refused) = (0, 0);
                    continue;
                }
                Err(trouble) => trouble,
            };
            failures += 1;
            self.turn += 1;
            let known = self.addresses.as_ref().map_or(1, |a| a.0.len());
            let mut pause = match failures {
                1 => Duration::ZERO,
                n => (self.remote.tuning.backoff * 2u32.pow(n.min(8) - 2)).min(Duration::from_secs(10)),
            };
            let (reason, lost) = match trouble {
                Trouble::Refused(status) => {
                    // They may have expired. Fresh ones that are refused as well are the last word.
                    refused += 1;
                    self.addresses = None;
                    (format!("the server answered {status}"), refused > known)
                }
                Trouble::Busy(wish) => {
                    pause = pause.max(wish.unwrap_or(Duration::from_secs(5)).min(Duration::from_secs(60)));
                    ("the server is busy".into(), false)
                }
                Trouble::Broken(reason) => {
                    if self.turn.is_multiple_of(known) {
                        self.addresses = None;
                    }
                    (reason, false)
                }
                Trouble::Hopeless(reason) => (reason, true),
            };
            if lost || failures >= self.remote.tuning.tries {
                let mut state = self.shared.lock();
                state.filling = None;
                state.error = Some(reason.into());
                self.shared.tell(state);
                return;
            }
            tokio::time::sleep(pause).await;
        }
    }

    async fn address(&mut self) -> Result<String, Trouble> {
        let old = |a: &(Vec<String>, Option<Instant>)| a.1.is_some_and(|end| Instant::now() >= end);
        if self.addresses.as_ref().is_none_or(old) {
            let found = (self.remote.locate)().await.map_err(Trouble::Broken)?;
            let end = found.good_for.map(|d| Instant::now() + d);
            self.addresses = Some((found.urls, end));
        }
        let urls = self.addresses.as_ref().map(|a| &a.0[..]).unwrap_or_default();
        urls.get(self.turn % urls.len().max(1)).cloned().ok_or(Trouble::Broken("no address".into()))
    }

    async fn load(&mut self, mut job: Job) -> Result<(), Trouble> {
        let url = self.address().await?;
        let patience = self.remote.tuning.patience;
        let late = |_| Trouble::Broken("the server does not answer".into());
        let start = job.first as u64 * PIECE as u64;
        let range = format!("bytes={start}-{}", job.end as u64 * PIECE as u64 - 1);
        let request = self.remote.http.get(url).header(RANGE, range).send();
        let mut answer = tokio::time::timeout(patience, request).await.map_err(late)?.map_err(broken)?;
        let header = |name| answer.headers().get(name).and_then(|v| v.to_str().ok());
        let mut skip = 0;
        let len = match answer.status() {
            StatusCode::PARTIAL_CONTENT => {
                let range = header(CONTENT_RANGE).and_then(|v| v.strip_prefix("bytes "));
                let (part, len) = range.and_then(|v| v.split_once('/')).unwrap_or_default();
                if part.split('-').next().and_then(|v| v.parse().ok()) != Some(start) {
                    return Err(Trouble::Broken("the server sent another range".into()));
                }
                len.parse().ok()
            }
            StatusCode::OK => {
                // It knows no ranges. All of it has to come in one go.
                skip = start;
                answer.content_length()
            }
            StatusCode::TOO_MANY_REQUESTS | StatusCode::SERVICE_UNAVAILABLE => {
                return Err(Trouble::Busy(header(RETRY_AFTER).and_then(|v| v.parse().ok()).map(Duration::from_secs)));
            }
            s if s.is_client_error() => return Err(Trouble::Refused(s)),
            s => return Err(Trouble::Broken(format!("the server answered {s}"))),
        };
        let whole = answer.status() == StatusCode::OK;
        let len = len.filter(|l| *l > 0).ok_or(Trouble::Hopeless("the length of the file is unknown".into()))?;
        {
            let mut state = self.shared.lock();
            if state.len.is_some_and(|l| l != len) {
                return Err(Trouble::Hopeless("the file changed".into()));
            }
            if state.len.is_none() {
                state.len = Some(len);
                state.store = self.remote.cache.as_ref().and_then(|c| c.create(&self.remote.name, len));
            }
            if whole && state.store.is_none() && pieces(len) > IN_MEMORY_WITHOUT_DISK {
                return Err(Trouble::Hopeless("the server knows no ranges and there is no room on the disk".into()));
            }
            state.filling = None;
        }
        job.end = if whole { pieces(len) } else { job.end.min(pieces(len)) };

        let mut piece = job.first;
        while piece < job.end {
            let next = tokio::time::timeout(patience, answer.chunk()).await.map_err(late)?;
            let Some(chunk) = next.map_err(broken)? else {
                return Err(Trouble::Broken("the connection ended early".into()));
            };
            let passed = (chunk.len() as u64).min(skip);
            skip -= passed;
            let mut chunk = &chunk[passed as usize..];
            while !chunk.is_empty() && piece < job.end {
                let full = piece_len(len, piece);
                let done = {
                    let mut state = self.shared.lock();
                    let filling = state.filling.get_or_insert_with(|| (piece, Vec::with_capacity(full)));
                    let n = (full - filling.1.len()).min(chunk.len());
                    filling.1.extend_from_slice(&chunk[..n]);
                    let done = filling.1.len() == full;
                    state.received += n as u64;
                    chunk = &chunk[n..];
                    if !done {
                        self.shared.tell(state);
                    }
                    done
                };
                if done {
                    self.complete(piece).await;
                    piece += 1;
                }
            }
            let mut state = self.shared.lock();
            if !whole && std::mem::take(&mut state.moved) {
                // The reader went somewhere else. Go there, unless it is on the way.
                if state.urgent().is_some_and(|(p, _)| p < piece || p >= job.end) {
                    state.filling = None;
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    /// Puts the piece that arrived on the disk and keeps it in memory for a while.
    async fn complete(&self, piece: usize) {
        let (data, writer) = {
            let mut state = self.shared.lock();
            let Some((_, data)) = state.filling.take() else { return };
            let data = Arc::new(data);
            state.keep(piece, data.clone());
            let writer = state.store.as_ref().filter(|s| !s.has(piece)).map(|s| s.writer(piece));
            // It was kept only for a moment if it is far away, so nobody is told before it is on the disk.
            if state.has(piece) {
                self.shared.tell(state);
            }
            (data, writer)
        };
        let Some(writer) = writer else { return };
        let shared = self.shared.clone();
        let written = tokio::task::spawn_blocking(move || {
            let sum = writer.run(&data);
            let mut state = shared.lock();
            match (sum, &mut state.store) {
                (Ok(sum), Some(store)) => {
                    store.written(piece, sum);
                    store.finish();
                }
                // No room, or the folder is gone. It goes on in memory.
                (Err(_), store) => *store = None,
                _ => {}
            }
            shared.tell(state);
        });
        let _ = written.await;
    }
}

enum Source {
    Remote(Arc<Handle>, Option<Cipher>),
    Growing(Arc<GrowingHandle>),
    File(Arc<File>, u64),
    Memory(Arc<[u8]>),
}

/// What others may know about a reader that is buried in a decoder.
#[derive(Default)]
pub(crate) struct Sight {
    pos: AtomicU64,
    /// A read failed because nothing was there.
    dry: AtomicBool,
}

/// Reads a file from anywhere, decrypted.
pub struct Reader {
    source: Source,
    pos: u64,
    sight: Arc<Sight>,
    aes: Option<(u64, Box<Aes>)>,
}

impl Reader {
    fn new(source: Source) -> Self {
        Self { source, pos: 0, sight: Arc::default(), aes: None }
    }

    /// A file on this PC.
    pub fn file(path: impl AsRef<std::path::Path>) -> io::Result<Self> {
        Self::from_file(File::open(path)?)
    }

    /// An already-open file handle on this PC.
    pub fn from_file(file: File) -> io::Result<Self> {
        let len = file.metadata()?.len();
        Ok(Self::new(Source::File(file.into(), len)))
    }

    /// A sequential byte stream that grows while it is being read.
    pub fn growing(source: Arc<dyn Growing>, notify: Notify) -> Self {
        Self::new(Source::Growing(GrowingHandle::new(source, notify)))
    }

    pub fn memory(data: impl Into<Arc<[u8]>>) -> Self {
        Self::new(Source::Memory(data.into()))
    }

    /// Another reader of the same file, at its beginning.
    pub fn again(&self) -> io::Result<Self> {
        Ok(Self::new(match &self.source {
            Source::Remote(handle, cipher) => Source::Remote(handle.clone(), cipher.clone()),
            Source::Growing(handle) => Source::Growing(handle.clone()),
            Source::File(file, len) => Source::File(file.clone(), *len),
            Source::Memory(data) => Source::Memory(data.clone()),
        }))
    }

    #[allow(clippy::len_without_is_empty)]
    pub fn len(&self) -> Option<u64> {
        match &self.source {
            Source::Remote(handle, _) => handle.shared.lock().len,
            Source::Growing(handle) => handle.source.complete_len(),
            Source::File(_, len) => Some(*len),
            Source::Memory(data) => Some(data.len() as u64),
        }
    }

    /// Monotonic count of bytes available or received so far (for progress tracking).
    pub(crate) fn progress(&self) -> u64 {
        match &self.source {
            Source::Remote(handle, _) => handle.shared.lock().received,
            Source::Growing(handle) => handle.source.available(),
            Source::File(_, len) => *len,
            Source::Memory(data) => data.len() as u64,
        }
    }

    /// Whether a part of the file is there. Asks for nothing.
    pub(crate) fn holds(&self, from: u64, n: u64) -> bool {
        match &self.source {
            Source::Remote(handle, _) => handle.shared.lock().at_hand(from, n),
            Source::Growing(handle) => {
                handle.source.complete_len().is_some()
                    || handle.source.error().is_some()
                    || handle.source.available() >= from.saturating_add(n)
            }
            _ => true,
        }
    }

    pub(crate) fn watch(&self) -> Watch {
        let kind = match &self.source {
            Source::Remote(handle, _) => WatchKind::Remote(handle.clone()),
            Source::Growing(handle) => WatchKind::Growing(handle.clone()),
            _ => WatchKind::Static,
        };
        Watch { kind, sight: self.sight.clone() }
    }
}

enum WatchKind {
    Remote(Arc<Handle>),
    Growing(Arc<GrowingHandle>),
    Static,
}

/// Looks after a reader that was given away.
pub(crate) struct Watch {
    kind: WatchKind,
    sight: Arc<Sight>,
}

impl Watch {
    /// Whether a read failed for want of data since this was asked last.
    pub fn ran_dry(&self) -> bool {
        self.sight.dry.swap(false, Ordering::Relaxed)
    }

    /// Whether the next bytes are there. If not, they are asked for and the owner is told when they are.
    pub fn ahead(&self, n: u64) -> bool {
        match &self.kind {
            WatchKind::Remote(remote) => {
                let at = self.sight.pos.load(Ordering::Relaxed);
                let mut state = remote.shared.lock();
                if state.error.is_some() || state.at_hand(at, n) {
                    return true;
                }
                state.focus = at;
                state.waits = Some((at, n));
                state.moved = true;
                drop(state);
                remote.shared.changed.notify_one();
                false
            }
            WatchKind::Growing(growing) => {
                let at = self.sight.pos.load(Ordering::Relaxed);
                // Once it is open, a reader finds out by itself where the bytes end.
                at > 0 || growing.ready_or_arm(START)
            }
            WatchKind::Static => true,
        }
    }

    /// The same for a file that grows from its beginning, wherever the reader is. The others are always ahead.
    pub fn grown(&self, n: u64) -> bool {
        match &self.kind {
            WatchKind::Growing(growing) => {
                growing.ready_or_arm(self.sight.pos.load(Ordering::Relaxed).saturating_add(n))
            }
            _ => true,
        }
    }

    /// Whether every byte is there.
    pub fn whole(&self) -> bool {
        match &self.kind {
            WatchKind::Remote(remote) => remote.shared.lock().at_hand(0, u64::MAX),
            WatchKind::Growing(growing) => growing.source.complete_len().is_some(),
            WatchKind::Static => true,
        }
    }

    /// Why nothing more will come.
    pub fn error(&self) -> Option<Arc<str>> {
        match &self.kind {
            WatchKind::Remote(remote) => remote.shared.lock().error.clone(),
            WatchKind::Growing(growing) => growing.source.error().map(Into::into),
            WatchKind::Static => None,
        }
    }

    /// Monotonic count of bytes available or received so far.
    pub fn progress(&self) -> u64 {
        match &self.kind {
            WatchKind::Remote(remote) => remote.shared.lock().received,
            WatchKind::Growing(growing) => growing.source.available(),
            WatchKind::Static => 0,
        }
    }
}

/// All readers of a file share its handle, and with it the place that a plain read would go on from.
fn read_at(file: &File, buf: &mut [u8], at: u64) -> io::Result<usize> {
    #[cfg(windows)]
    return std::os::windows::fs::FileExt::seek_read(file, buf, at);
    #[cfg(not(windows))]
    return std::os::unix::fs::FileExt::read_at(file, buf, at);
}

impl Read for Reader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let n = match &mut self.source {
            Source::File(file, _) => read_at(file, buf, self.pos)?,
            Source::Memory(data) => {
                let rest = &data[(self.pos as usize).min(data.len())..];
                let n = rest.len().min(buf.len());
                buf[..n].copy_from_slice(&rest[..n]);
                n
            }
            Source::Growing(handle) => match handle.source.read_at(self.pos, buf) {
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    if handle.ready_or_arm(self.pos.saturating_add(ENOUGH)) {
                        match handle.source.read_at(self.pos, buf) {
                            Ok(n) => n,
                            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                                self.sight.dry.store(true, Ordering::Relaxed);
                                return Err(e);
                            }
                            Err(e) => return Err(e),
                        }
                    } else {
                        self.sight.dry.store(true, Ordering::Relaxed);
                        return Err(e);
                    }
                }
                Err(e) => return Err(e),
            },
            Source::Remote(handle, cipher) => {
                let shared = &handle.shared;
                let mut state = shared.lock();
                if state.len.is_some_and(|len| self.pos >= len) {
                    return Ok(0);
                }
                let known = state.len.is_some();
                let turned = state.focus / PIECE as u64 != self.pos / PIECE as u64;
                state.focus = self.pos;
                let Some(n) = known.then(|| state.copy(self.pos, buf)).flatten() else {
                    if let Some(error) = &state.error {
                        return Err(io::Error::other(error.to_string()));
                    }
                    state.waits = Some((self.pos, ENOUGH));
                    state.moved = true;
                    drop(state);
                    shared.changed.notify_one();
                    self.sight.dry.store(true, Ordering::Relaxed);
                    return Err(io::ErrorKind::WouldBlock.into());
                };
                drop(state);
                if turned {
                    shared.changed.notify_one();
                }
                if let Some(cipher) = cipher {
                    let fresh = || (u64::MAX, Box::new(Aes::new(&cipher.key.into(), &cipher.start.into())));
                    let (at, aes) = self.aes.get_or_insert_with(fresh);
                    // The counter is far longer than any file.
                    let unlikely = |_| io::Error::other("the file is too long");
                    if *at != self.pos {
                        aes.try_seek(self.pos).map_err(unlikely)?;
                    }
                    aes.try_apply_keystream(&mut buf[..n]).map_err(unlikely)?;
                    *at = self.pos + n as u64;
                }
                n
            }
        };
        self.pos += n as u64;
        self.sight.pos.store(self.pos, Ordering::Relaxed);
        Ok(n)
    }
}

impl Seek for Reader {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let target = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::Current(by) => self.pos.checked_add_signed(by),
            SeekFrom::End(by) => match self.len() {
                Some(len) => len.checked_add_signed(by),
                None => match &self.source {
                    Source::Growing(handle) => {
                        if handle.ready_or_arm(u64::MAX) {
                            if let Some(len) = self.len() {
                                len.checked_add_signed(by)
                            } else if let Some(err) = handle.source.error() {
                                return Err(io::Error::other(err));
                            } else {
                                self.sight.dry.store(true, Ordering::Relaxed);
                                return Err(io::ErrorKind::WouldBlock.into());
                            }
                        } else {
                            self.sight.dry.store(true, Ordering::Relaxed);
                            return Err(io::ErrorKind::WouldBlock.into());
                        }
                    }
                    _ => {
                        // Asking for the first byte asks for the length.
                        self.pos = 0;
                        self.read(&mut [0]).map(drop)?;
                        if self.len().is_none() {
                            return Err(io::ErrorKind::Unsupported.into());
                        }
                        return self.seek(to);
                    }
                },
            },
        };
        self.pos = target.ok_or(io::ErrorKind::InvalidInput)?;
        self.sight.pos.store(self.pos, Ordering::Relaxed);
        Ok(self.pos)
    }
}

impl symphonia::core::io::MediaSource for Reader {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        self.len()
    }
}
