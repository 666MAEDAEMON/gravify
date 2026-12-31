//! Service shelf: plays `spotify:track:` items and Spotify-hosted `spotify:episode:` items
//! through [`crate::loader`], which both the tests and `docs/independence.md` compare with the borrowed one.

use crate::deck::Playback;
use crate::formats::lower;
use crate::own::{Shelf, ShelfOpen};
use gravify_api::Offer;
use gravify_audio::stream::{Later, Notify};
use gravify_audio::{Growing, Loudness, Media, Reader, SongLevel};
use gravify_model::{Uri, UriKind};
use gravify_state::settings::AudioQuality;
use rustify_audio::{GrowingAudio, StreamDecoder};
use std::collections::HashMap;
use std::fmt;
use std::io;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};
use tokio::sync::watch;
use tokio::task::AbortHandle;

/// Waiting longer than this for a song to start marks the connection as slow.
pub const LONG_WAIT: Duration = Duration::from_secs(4);
/// After this much time without trouble, adaptive quality steps back up by one.
pub const CALM: Duration = Duration::from_secs(5 * 60);

/// Why a song of the service could not be played.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoadError {
    /// License, region, or account restriction (HTTP 403).
    Restricted(String),
    /// The service asked us to wait before requesting more tracks (HTTP 429).
    RateLimited { rest: Duration, message: String },
    /// No playable audio files exist for this item (e.g. removed or unavailable).
    Unavailable(String),
    /// Not signed in or token rejected (HTTP 401 / missing token).
    Unauthorized(String),
    /// Transient network or I/O failure.
    Network(String),
    /// No progress within the load timeout.
    TimedOut,
    /// Any other failure.
    Other(String),
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Restricted(msg) => write!(f, "track is not available for playback: {msg}"),
            Self::RateLimited { message, .. } => write!(f, "service asked to wait: {message}"),
            Self::Unavailable(msg) => write!(f, "no audio files available: {msg}"),
            Self::Unauthorized(msg) => write!(f, "authorization failed: {msg}"),
            Self::Network(msg) => write!(f, "network error: {msg}"),
            Self::TimedOut => f.write_str("track load timed out"),
            Self::Other(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for LoadError {}

/// Loudness of a song and, when available, of its album.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrackLoudness {
    pub song: Loudness,
    pub album: Option<Loudness>,
}

impl TrackLoudness {
    /// Fallback for music tracks without loudness metadata (as in the borrowed player).
    pub const TYPICAL_SONG: Loudness = Loudness { integrated: -8.0, peak: 0.0 };
    /// Fallback for episodes without loudness metadata (as in the borrowed player).
    pub const TYPICAL_SPEECH: Loudness = Loudness { integrated: -14.0, peak: 0.0 };

    fn from_offer(offer: &Offer) -> Option<Self> {
        let to = |l: gravify_api::files::Loudness| Loudness { integrated: l.loudness_db, peak: l.true_peak_db };
        SongLevel::new(offer.track_loudness.map(to), offer.album_loudness.map(to)).map(Into::into)
    }
}

/// One audio file entry returned by extended metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileEntry {
    pub file_id: String,
    pub format: u32,
}

/// Audio file entries and loudness metadata fetched for a single item.
#[derive(Clone, Debug)]
pub struct FetchedFiles {
    pub entries: Vec<FileEntry>,
    pub loudness: Option<TrackLoudness>,
}

impl FetchedFiles {
    pub(crate) fn from_offer(offer: &Offer) -> Option<Self> {
        if offer.files.is_empty() {
            return None;
        }
        let entries =
            offer.files.iter().map(|f| FileEntry { file_id: f.id.clone(), format: f.format.number() }).collect();
        Some(Self { entries, loudness: TrackLoudness::from_offer(offer) })
    }
}

/// Invoked as soon as a streaming download is ready to yield growing bytes.
pub type StreamReady = Box<dyn FnOnce(Arc<dyn Growing>, Option<TrackLoudness>) + Send>;

/// What loads and keeps the songs. Tests put a fake or the borrowed loader in its place.
pub trait ServiceBackend: Send + Sync + 'static {
    /// Checks whether `uri` is already complete in the disk cache (zero network requests).
    fn has_cached(&self, uri: &str) -> bool;

    /// Opens a complete cached entry, touches its LRU timestamp, and returns the open file and known loudness.
    fn open_cached(&self, uri: &str) -> Option<(std::fs::File, Option<TrackLoudness>)>;

    /// Removes a damaged cache entry so the next attempt fetches it again.
    fn remove_cached(&self, uri: &str);

    /// Looks up the relinked URI for a `spotify:track:` (`Ok(None)` when no relink applies).
    fn resolve_relink(&self, uri: &str) -> Later<Result<Option<String>, LoadError>>;

    /// Fetches extended-metadata file entries and loudness for `uri`.
    fn fetch_files(&self, uri: &str) -> Later<Result<FetchedFiles, LoadError>>;

    /// Streams `resolved_uri` (stored in cache under `cache_uri`), invoking `on_ready` as soon as
    /// the growing byte stream is opened. Completes when the full file has been received or fails.
    fn stream(
        &self,
        resolved_uri: String,
        cache_uri: String,
        prefetched: Option<Result<FetchedFiles, LoadError>>,
        on_ready: StreamReady,
    ) -> Later<Result<(), LoadError>>;

    /// Remaining backoff time requested by the service (e.g. after HTTP 429).
    fn rest(&self) -> Option<Duration>;

    /// Updates the target streaming quality from user settings.
    fn set_quality(&self, quality: AudioQuality);

    /// Current effective quality after any adaptive step-down.
    fn effective_quality(&self) -> AudioQuality;

    /// Lowers effective quality by `steps` below the chosen quality (`0` restores chosen quality).
    fn ask_for_less(&self, steps: u8);

    /// Updates the on-disk cache size limit in bytes (must not block the caller).
    fn set_cache_limit(&self, bytes: u64);

    /// Returns cached loudness metadata for `uri`, if known.
    fn known_loudness(&self, uri: &str) -> Option<TrackLoudness>;

    /// Records loudness metadata for `uri`.
    fn note_loudness(&self, uri: &str, loudness: TrackLoudness);
}

/// Adapts `rustify_audio::GrowingAudio` to `gravify_audio::Growing` without blocking.
pub struct BorrowedGrowing(pub Arc<GrowingAudio>);

impl Growing for BorrowedGrowing {
    fn read_at(&self, at: u64, buf: &mut [u8]) -> io::Result<usize> {
        self.0.try_read_at(at, buf)
    }

    fn available(&self) -> u64 {
        self.0.len()
    }

    fn complete_len(&self) -> Option<u64> {
        self.0.complete_len()
    }

    fn error(&self) -> Option<String> {
        self.0.error()
    }

    fn subscribe(&self, wake: Weak<dyn Fn() + Send + Sync>) {
        self.0.subscribe(wake);
    }
}

/// Timings for adaptive quality on slow connections.
#[derive(Clone, Copy, Debug)]
pub struct ServiceConfig {
    pub long_wait: Duration,
    pub calm: Duration,
}

impl Default for ServiceConfig {
    fn default() -> Self {
        Self { long_wait: LONG_WAIT, calm: CALM }
    }
}

#[derive(Default)]
struct SlowState {
    on: bool,
    steps: u8,
    since: Option<Instant>,
    last_song: String,
    quality: Option<(AudioQuality, bool)>,
    cache_mib: Option<u32>,
}

/// How far a song has come.
enum Progress {
    Asking,
    Arrives(Arc<dyn Growing>, Option<TrackLoudness>),
    /// Another release of it is on the disk already, under this address.
    OnDisk(String),
    Failed(LoadError),
}

/// A song on its way. It is asked for once, however many want it.
struct Load {
    number: u64,
    progress: watch::Sender<Progress>,
    /// Those who wait for it or read it.
    users: usize,
    /// Somebody chose it. Otherwise it is fetched ahead.
    chosen: bool,
    /// All of it is there.
    done: bool,
    task: AbortHandle,
}

#[derive(Default)]
struct Loads {
    count: u64,
    chosen: String,
    running: HashMap<String, Load>,
}

struct Inner {
    backend: Arc<dyn ServiceBackend>,
    config: ServiceConfig,
    relinks: Mutex<HashMap<String, String>>,
    slow: Mutex<SlowState>,
    loads: Mutex<Loads>,
}

/// Somebody who wants a song. When the last one leaves, a song that was chosen stops loading. One that was fetched
/// ahead goes on into the cache, so that it is not asked for again when its turn comes after all.
struct User {
    inner: Arc<Inner>,
    uri: String,
    number: u64,
}

impl Drop for User {
    fn drop(&mut self) {
        let mut loads = lock(&self.inner.loads);
        let Some(load) = loads.running.get_mut(&self.uri).filter(|l| l.number == self.number) else { return };
        load.users -= 1;
        if load.users == 0 && (load.chosen || load.done) {
            load.task.abort();
            let gone = loads.running.remove(&self.uri);
            drop(loads);
            drop(gone);
        }
    }
}

/// The bytes of a song as they arrive.
struct Arriving {
    growing: Arc<dyn Growing>,
    _user: User,
}

impl Growing for Arriving {
    fn read_at(&self, at: u64, buf: &mut [u8]) -> io::Result<usize> {
        self.growing.read_at(at, buf)
    }

    fn available(&self) -> u64 {
        self.growing.available()
    }

    fn complete_len(&self) -> Option<u64> {
        self.growing.complete_len()
    }

    fn error(&self) -> Option<String> {
        self.growing.error()
    }

    fn subscribe(&self, wake: Weak<dyn Fn() + Send + Sync>) {
        self.growing.subscribe(wake);
    }
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

impl Inner {
    fn relink(&self, uri: &str) -> Option<String> {
        lock(&self.relinks).get(uri).cloned()
    }

    /// The file on the disk, under the address of the song or of the release that stands in for it.
    fn on_disk(self: &Arc<Self>, uri: &str) -> Option<Media> {
        let names = [Some(uri.to_owned()), self.relink(uri).filter(|r| r != uri)];
        names.into_iter().flatten().find_map(|name| {
            let (file, known) = self.backend.open_cached(&name)?;
            // An error here says nothing about what is in the file, so it stays.
            let reader = Reader::from_file(file).ok()?;
            let backend = self.backend.clone();
            // The borrowed player uses the same files, so only what it cannot open either is removed.
            let removed = move || {
                let broken = backend.open_cached(&name).is_none_or(|(file, _)| StreamDecoder::cached(file).is_err());
                if broken {
                    backend.remove_cached(&name);
                }
                broken
            };
            Some(Media {
                reader,
                loudness: known.map(|l| l.song),
                album_loudness: known.and_then(|l| l.album),
                measure: known.is_none(),
                damaged: Some(Arc::new(removed)),
            })
        })
    }

    /// Joins the load of this song, or starts it. Nobody else can start it in between.
    fn want(
        self: &Arc<Self>,
        uri: &str,
        kind: UriKind,
        hint: Option<FetchedFiles>,
    ) -> (User, watch::Receiver<Progress>) {
        let mut loads = lock(&self.loads);
        if let Some(load) = loads.running.get_mut(uri) {
            load.users += 1;
            let user = User { inner: self.clone(), uri: uri.into(), number: load.number };
            return (user, load.progress.subscribe());
        }
        loads.count += 1;
        let number = loads.count;
        // Only this once. When it is fetched ahead later on, it is like any other song.
        let chosen = loads.chosen == uri;
        if chosen {
            loads.chosen.clear();
        }
        let (progress, seen) = watch::channel(Progress::Asking);
        let (inner, name) = (self.clone(), uri.to_owned());
        let task = tokio::spawn(async move {
            let end = inner.fetch(&name, kind, hint, number).await;
            let mut loads = lock(&inner.loads);
            let Some(load) = loads.running.get_mut(&name).filter(|l| l.number == number) else { return };
            load.done = true;
            let failed = end.is_err();
            if let Err(error) = end {
                let arrives = matches!(*load.progress.borrow(), Progress::Arrives(..));
                // Whoever reads it already learns of it from what they read.
                if !arrives {
                    load.progress.send_replace(Progress::Failed(error));
                }
            }
            if failed || load.users == 0 {
                loads.running.remove(&name);
            }
        });
        let load = Load { number, progress, users: 1, chosen, done: false, task: task.abort_handle() };
        loads.running.insert(uri.into(), load);
        (User { inner: self.clone(), uri: uri.into(), number }, seen)
    }

    fn tell(&self, uri: &str, number: u64, progress: Progress) {
        if let Some(load) = lock(&self.loads).running.get(uri).filter(|l| l.number == number) {
            load.progress.send_replace(progress);
        }
    }

    /// Asks the service for everything a song needs, each of it once, and stays until all of the file is there.
    async fn fetch(
        self: &Arc<Self>,
        uri: &str,
        kind: UriKind,
        hint: Option<FetchedFiles>,
        number: u64,
    ) -> Result<(), LoadError> {
        let backend = &self.backend;
        // Another load of it may have ended since somebody looked.
        if backend.has_cached(uri) {
            self.tell(uri, number, Progress::OnDisk(uri.to_owned()));
            return Ok(());
        }
        if let Some(rest) = backend.rest().filter(|d| !d.is_zero()) {
            return Err(LoadError::RateLimited { rest, message: "service asked to wait".into() });
        }
        self.relax_slow();
        let began = Instant::now();
        let (resolved, files) = match (hint, kind) {
            (Some(files), _) => (uri.to_owned(), Some(Ok(files))),
            (None, UriKind::Track) => match self.relink(uri) {
                Some(resolved) => {
                    let files = backend.fetch_files(&resolved).await;
                    (resolved, Some(files))
                }
                None => {
                    let (relink, files) = tokio::join!(backend.resolve_relink(uri), backend.fetch_files(uri));
                    let resolved = match relink {
                        Ok(found) => {
                            let target = found.unwrap_or_else(|| uri.to_owned());
                            let mut relinks = lock(&self.relinks);
                            relinks.insert(uri.to_owned(), target.clone());
                            relinks.insert(target.clone(), target.clone());
                            target
                        }
                        // Not kept, so that another try can ask again.
                        Err(_) => uri.to_owned(),
                    };
                    let same = resolved == uri;
                    if !same && backend.has_cached(&resolved) {
                        self.tell(uri, number, Progress::OnDisk(resolved));
                        return Ok(());
                    }
                    (resolved, same.then_some(files))
                }
            },
            (None, _) => (uri.to_owned(), None),
        };
        // These are the last word. After a 403 there may be another release that can be played.
        if let Some(Err(e @ (LoadError::RateLimited { .. } | LoadError::Unavailable(_) | LoadError::Unauthorized(_)))) =
            files
        {
            return Err(e);
        }
        let known = files.as_ref().and_then(|r| r.as_ref().ok()).and_then(|f| f.loudness);
        if let Some(loudness) = known {
            backend.note_loudness(uri, loudness);
        }
        let (inner, name, other) = (self.clone(), uri.to_owned(), resolved.clone());
        let ready: StreamReady = Box::new(move |growing, loudness| {
            let backend = &inner.backend;
            let loudness =
                loudness.or(known).or_else(|| backend.known_loudness(&name)).or_else(|| backend.known_loudness(&other));
            if let Some(loudness) = loudness {
                backend.note_loudness(&name, loudness);
            }
            if began.elapsed() > inner.config.long_wait {
                inner.waited(&name);
            }
            inner.tell(&name, number, Progress::Arrives(growing, loudness));
        });
        let result = backend.stream(resolved, uri.to_owned(), files, ready).await;
        if matches!(result, Err(LoadError::TimedOut)) {
            self.waited(uri);
        }
        result
    }

    /// It took long. That only says something about the connection when somebody waited for the song.
    fn waited(&self, uri: &str) {
        let chosen = lock(&self.loads).running.get(uri).is_some_and(|l| l.chosen);
        if chosen {
            self.note_slow(uri);
        }
    }

    fn note_slow(&self, uri: &str) {
        let mut s = lock(&self.slow);
        if !s.on || s.last_song == uri {
            return;
        }
        s.last_song = uri.to_owned();
        s.since = Some(Instant::now());
        let now = self.backend.effective_quality();
        if lower(now) != now {
            s.steps = s.steps.saturating_add(1);
            self.backend.ask_for_less(s.steps);
        }
    }

    fn relax_slow(&self) {
        let mut s = lock(&self.slow);
        if s.steps > 0 && s.since.is_none_or(|t| t.elapsed() >= self.config.calm) {
            s.steps -= 1;
            s.since = Some(Instant::now());
            self.backend.ask_for_less(s.steps);
        }
    }

    async fn open(
        self: Arc<Self>,
        uri: String,
        kind: UriKind,
        hint: Option<FetchedFiles>,
        notify: Notify,
    ) -> ShelfOpen {
        if let Some(media) = self.on_disk(&uri) {
            return ShelfOpen::Found(media);
        }
        let (user, mut seen) = self.want(&uri, kind, hint);
        loop {
            match &*seen.borrow_and_update() {
                Progress::Asking => {}
                Progress::Arrives(growing, known) => {
                    let (loudness, album_loudness) = fallback_loudness(kind, *known);
                    let arriving = Arriving { growing: growing.clone(), _user: user };
                    let reader = Reader::growing(Arc::new(arriving), notify);
                    return ShelfOpen::Found(Media { reader, loudness, album_loudness, measure: false, damaged: None });
                }
                Progress::OnDisk(at) => {
                    let gone = || ShelfOpen::Failed("the file is gone".into());
                    return self.on_disk(at).map_or_else(gone, ShelfOpen::Found);
                }
                Progress::Failed(error) => return ShelfOpen::Failed(error.to_string()),
            }
            if seen.changed().await.is_err() {
                return ShelfOpen::Failed("download cancelled".into());
            }
        }
    }
}

/// Shelf for `spotify:track:` items and Spotify-hosted `spotify:episode:` items.
pub struct Service(Arc<Inner>);

impl Service {
    pub fn new(backend: Arc<dyn ServiceBackend>) -> Self {
        Self::with_config(backend, ServiceConfig::default())
    }

    pub fn with_config(backend: Arc<dyn ServiceBackend>, config: ServiceConfig) -> Self {
        let (relinks, slow, loads) = Default::default();
        Self(Arc::new(Inner { backend, config, relinks, slow, loads }))
    }

    /// Songs that are on their way now.
    pub fn loading(&self) -> usize {
        lock(&self.0.loads).running.values().filter(|l| !l.done).count()
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        let running = std::mem::take(&mut lock(&self.0.loads).running);
        running.values().for_each(|l| l.task.abort());
    }
}

fn fallback_loudness(kind: UriKind, known: Option<TrackLoudness>) -> (Option<Loudness>, Option<Loudness>) {
    match known {
        Some(l) => (Some(l.song), l.album),
        None => {
            let typical = match kind {
                UriKind::Episode | UriKind::Chapter => TrackLoudness::TYPICAL_SPEECH,
                _ => TrackLoudness::TYPICAL_SONG,
            };
            (Some(typical), None)
        }
    }
}

/// What the service has under its own addresses.
fn ours(item: &Uri) -> bool {
    matches!(item.kind(), UriKind::Track | UriKind::Episode)
}

impl Shelf for Service {
    fn has(&self, item: &Uri) -> bool {
        let (inner, uri) = (&self.0, item.as_str());
        ours(item)
            && (inner.backend.has_cached(uri)
                || lock(&inner.loads).running.contains_key(uri)
                || inner.relink(uri).is_some_and(|r| inner.backend.has_cached(&r)))
    }

    fn open(&self, item: &Uri, notify: Notify, hint: Option<&Offer>) -> Option<Later<ShelfOpen>> {
        if !ours(item) {
            return None;
        }
        let hint = hint.and_then(FetchedFiles::from_offer);
        Some(Box::pin(self.0.clone().open(item.as_str().to_owned(), item.kind(), hint, notify)))
    }

    fn chosen(&self, item: &Uri) {
        let mut loads = lock(&self.0.loads);
        loads.chosen.clear();
        match loads.running.get_mut(item.as_str()) {
            Some(load) => load.chosen = true,
            None => loads.chosen = item.as_str().to_owned(),
        }
    }

    fn apply(&self, playback: &Playback) {
        let backend = &self.0.backend;
        let mut s = lock(&self.0.slow);
        let wanted_quality = (playback.quality, playback.auto_quality);
        if s.quality != Some(wanted_quality) {
            s.quality = Some(wanted_quality);
            backend.set_quality(playback.quality);
            // "Automatic" adapts to the connection regardless of the separate toggle.
            let adapts = playback.auto_quality || playback.quality == AudioQuality::Automatic;
            s.on = adapts;
            s.steps = 0;
            s.since = None;
            s.last_song.clear();
            backend.ask_for_less(0);
        }
        if s.cache_mib != Some(playback.cache_mib) {
            s.cache_mib = Some(playback.cache_mib);
            backend.set_cache_limit(u64::from(playback.cache_mib) << 20);
        }
    }

    fn rest(&self) -> Option<Duration> {
        self.0.backend.rest()
    }

    fn note_slow(&self, id: &str) {
        self.0.note_slow(id);
    }
}
