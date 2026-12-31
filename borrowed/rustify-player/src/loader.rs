//! Track downloads that run next to the player thread.
//!
//! Everything goes through one runtime and one HTTP client, so a track reuses
//! the connections of the previous one, and a track that is already being
//! prefetched is picked up where it is instead of being downloaded twice.

use rustify_audio::GrowingAudio;
use rustify_core::{ApiClient, AudioCache, SpClient, SpotifyError};
use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tokio::sync::{Notify, Semaphore};

/// What a finished wait gives the player: audio to stream now, or the name of
/// a cache entry that is already on disk.
pub(crate) enum Loaded {
    Stream(u32, Arc<GrowingAudio>),
    Cached(String),
}

enum Progress {
    Waiting,
    Ready(u32, Arc<GrowingAudio>),
    Cached(String),
    Failed(Option<SpotifyError>),
}

pub(crate) struct Load {
    pub(crate) uri: String,
    progress: Mutex<Progress>,
    changed: Condvar,
    urgent: Notify,
    task: Mutex<Option<tokio::task::AbortHandle>>,
}

impl Load {
    fn new(uri: &str) -> Self {
        Self {
            uri: uri.to_string(),
            progress: Mutex::new(Progress::Waiting),
            changed: Condvar::new(),
            urgent: Notify::new(),
            task: Mutex::new(None),
        }
    }

    fn progress(&self) -> MutexGuard<'_, Progress> {
        self.progress.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn set(&self, next: Progress) {
        *self.progress() = next;
        self.changed.notify_all();
    }

    /// Waits up to `wait` for audio that can start playing.
    pub(crate) fn wait(&self, wait: Duration) -> Option<Result<Loaded, SpotifyError>> {
        let (mut progress, _) = self
            .changed
            .wait_timeout_while(self.progress(), wait, |p| matches!(p, Progress::Waiting))
            .unwrap_or_else(|e| e.into_inner());
        let (format, audio) = match &mut *progress {
            Progress::Waiting => return None,
            Progress::Failed(e) => {
                return Some(Err(e.take().unwrap_or_else(|| {
                    SpotifyError::Io(std::io::Error::other("download cancelled"))
                })))
            }
            Progress::Cached(uri) => return Some(Ok(Loaded::Cached(uri.clone()))),
            Progress::Ready(format, audio) => (*format, audio.clone()),
        };
        drop(progress);
        if !audio.wait_ready(wait) {
            return None;
        }
        Some(match audio.error() {
            Some(e) => Err(SpotifyError::Io(std::io::Error::other(e))),
            None => Ok(Loaded::Stream(format, audio)),
        })
    }

    /// Why a download that was already playing broke off.
    pub(crate) fn interrupted(&self) -> Option<String> {
        match &*self.progress() {
            Progress::Ready(_, audio) => audio.error(),
            _ => None,
        }
    }

    /// None while resolving the track. Opening the stream and receiving bytes
    /// are both progress, even before the decoder's startup buffer is full.
    pub(crate) fn buffered_bytes(&self) -> Option<u64> {
        match &*self.progress() {
            Progress::Ready(_, audio) => Some(audio.len()),
            _ => None,
        }
    }

    pub(crate) fn is_done(&self) -> bool {
        match &*self.progress() {
            Progress::Waiting => false,
            Progress::Ready(_, audio) => !audio.is_running(),
            Progress::Cached(_) => true,
            Progress::Failed(_) => true,
        }
    }

    #[cfg(test)]
    pub(crate) fn ready(&self, format: u32, audio: Arc<GrowingAudio>) {
        self.set(Progress::Ready(format, audio));
    }
}

type Loads = Arc<Mutex<HashMap<String, Arc<Load>>>>;

fn lock(loads: &Loads) -> MutexGuard<'_, HashMap<String, Arc<Load>>> {
    loads.lock().unwrap_or_else(|e| e.into_inner())
}

fn forget(loads: &Loads, load: &Arc<Load>) {
    let mut loads = lock(loads);
    if loads.get(&load.uri).is_some_and(|l| Arc::ptr_eq(l, load)) {
        loads.remove(&load.uri);
    }
}

/// Fetches a song into the cache and tells `load` when it can be played.
async fn fetch(sp: &SpClient, cache: &AudioCache, load: &Arc<Load>) -> Result<(), SpotifyError> {
    let cache_uri = load.uri.clone();
    if cache.open(&cache_uri).is_some() {
        load.set(Progress::Cached(cache_uri));
        return Ok(());
    }
    // Relinked tracks keep the requested URI as the cache key, so a
    // prefetch and playback of the same track share one download.
    // The relink lookup and the audio files are asked for together;
    // for a track that needs no relink the files are used as they are.
    let files = sp.audio_files_for_track(&cache_uri);
    let resolved = crate::resolve_track_uri(sp, &cache_uri);
    let (resolved, files) = tokio::join!(resolved, files);
    if cache.open(&cache_uri).is_some() {
        load.set(Progress::Cached(cache_uri));
        return Ok(());
    }
    let files = if resolved == cache_uri { Some(files) } else { None };
    let ready = {
        let load = load.clone();
        move |format, audio| load.set(Progress::Ready(format, audio))
    };
    sp.stream_audio_under_with(&resolved, &cache_uri, Some(cache), ready, files)
        .await
        .map(|_| ())
}

/// How long after a failure that passes everything is asked for once more, and how quick that failure must have been:
/// whoever waited for long does not wait for the same again.
const PAUSE: Duration = Duration::from_millis(300);
const QUICK: Duration = Duration::from_secs(10);

/// Tries a second time when nothing of the song came yet and the same requests may work a moment later. Not when one of
/// them was refused or a server asked for a pause: a second try would ask that again too.
async fn twice<F>(load: &Load, refusals: impl Fn() -> usize, fetch: impl Fn() -> F) -> Result<(), SpotifyError>
where
    F: Future<Output = Result<(), SpotifyError>>,
{
    let (began, before) = (Instant::now(), refusals());
    match fetch().await {
        Err(e)
            if passes(&e)
                && began.elapsed() < QUICK
                && matches!(&*load.progress(), Progress::Waiting) =>
        {
            tokio::time::sleep(PAUSE).await;
            if refusals() != before {
                return Err(e);
            }
            fetch().await
        }
        end => end,
    }
}

fn passes(e: &SpotifyError) -> bool {
    match e.status_code() {
        Some(status) => matches!(status, 408 | 500 | 502 | 503 | 504),
        None => matches!(e, SpotifyError::Http(_)),
    }
}

/// Test-only stream provider for running `rustify-player` against made-up files without live requests.
#[cfg(feature = "lab")]
pub enum LabStream {
    Growing(u32, Arc<GrowingAudio>),
    Cached(String),
}

#[cfg(feature = "lab")]
pub type LabOpen = Arc<
    dyn Fn(&str, bool) -> std::pin::Pin<Box<dyn Future<Output = Result<LabStream, SpotifyError>> + Send>>
        + Send
        + Sync,
>;

pub(crate) struct Loader {
    rt: tokio::runtime::Runtime,
    pub(crate) sp: SpClient,
    cache: AudioCache,
    loads: Loads,
    background: Arc<Semaphore>,
    #[cfg(feature = "lab")]
    pub(crate) lab: Option<LabOpen>,
}

impl Loader {
    pub(crate) fn new(api: ApiClient, cache: AudioCache, device_id: String) -> std::io::Result<Self> {
        Ok(Self {
            rt: tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()?,
            sp: SpClient::with_device_id(api, device_id),
            cache,
            loads: Default::default(),
            background: Arc::new(Semaphore::new(1)),
            #[cfg(feature = "lab")]
            lab: None,
        })
    }

    /// Runs `task` next to the downloads.
    pub(crate) fn spawn(&self, task: impl Future<Output = ()> + Send + 'static) {
        self.rt.spawn(task);
    }

    /// Joins the running download of `uri` or starts one. Prefetches take turns
    /// so they do not slow down the track the user is waiting for; an urgent
    /// request starts at once, also when it was queued as a prefetch before.
    pub(crate) fn open(&self, uri: &str, urgent: bool) -> Arc<Load> {
        #[cfg(feature = "lab")]
        if let Some(lab) = &self.lab {
            let lab = lab.clone();
            let cache = self.cache.clone();
            return self.open_with(uri, urgent, move |load| async move {
                let cache_uri = load.uri.clone();
                if cache.open(&cache_uri).is_some() {
                    load.set(Progress::Cached(cache_uri));
                    return Ok(());
                }
                match lab(&cache_uri, urgent).await? {
                    LabStream::Cached(uri) => load.set(Progress::Cached(uri)),
                    LabStream::Growing(format, audio) => load.set(Progress::Ready(format, audio)),
                }
                Ok(())
            });
        }
        let sp = self.sp.clone();
        let cache = self.cache.clone();
        self.open_with(uri, urgent, move |load| async move {
            twice(&load, || sp.refusals(), || fetch(&sp, &cache, &load)).await
        })
    }

    fn open_with<F>(
        &self,
        uri: &str,
        urgent: bool,
        fetch: impl FnOnce(Arc<Load>) -> F + Send + 'static,
    ) -> Arc<Load>
    where
        F: Future<Output = Result<(), SpotifyError>> + Send + 'static,
    {
        let mut loads = lock(&self.loads);
        if let Some(load) = loads.get(uri) {
            if urgent {
                load.urgent.notify_one();
            }
            return load.clone();
        }
        let load = Arc::new(Load::new(uri));
        loads.insert(uri.to_string(), load.clone());
        let (this, all, background) = (load.clone(), self.loads.clone(), self.background.clone());
        let task = self.rt.spawn(async move {
            let mut _turn = None;
            if !urgent {
                tokio::select! {
                    turn = background.acquire_owned() => _turn = turn.ok(),
                    _ = this.urgent.notified() => {}
                }
            }
            let res = fetch(this.clone()).await;
            // The finished file is found in the cache from now on.
            forget(&all, &this);
            let error = res.err();
            // After playback started the audio itself carries the error.
            if matches!(&*this.progress(), Progress::Waiting) {
                this.set(Progress::Failed(error));
            }
        });
        *load.task.lock().unwrap_or_else(|e| e.into_inner()) = Some(task.abort_handle());
        load
    }

    /// True while a track is still being fetched into the cache.
    #[cfg(test)]
    pub(crate) fn loading(&self, uri: &str) -> bool {
        lock(&self.loads).contains_key(uri)
    }

    /// Stops a download nobody is waiting for any more.
    pub(crate) fn cancel(&self, load: &Arc<Load>) {
        if load.is_done() {
            return;
        }
        forget(&self.loads, load);
        if let Some(task) = load.task.lock().unwrap_or_else(|e| e.into_inner()).take() {
            task.abort();
        }
        if matches!(&*load.progress(), Progress::Waiting) {
            load.set(Progress::Failed(None));
        }
    }
}

#[cfg(test)]
impl Loader {
    /// A download that never delivers anything.
    pub(crate) fn stalled(&self, uri: &str) -> Arc<Load> {
        self.open_with(uri, true, |_| std::future::pending())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const LONG: Duration = Duration::from_secs(20);

    fn loader() -> Loader {
        let dir = std::env::temp_dir().join("player-loader-test-unused");
        Loader::new(ApiClient::new("test"), AudioCache::new(dir, 1), String::new()).unwrap()
    }

    fn play(load: &Load) -> Arc<GrowingAudio> {
        let audio = GrowingAudio::in_memory();
        audio
            .push(&vec![0; rustify_audio::growing::START_BYTES as usize])
            .unwrap();
        load.set(Progress::Ready(2, audio.clone()));
        audio
    }

    #[test]
    fn playing_a_prefetched_track_joins_the_same_download() {
        let loader = loader();
        let runs = Arc::new(AtomicUsize::new(0));
        let start = |urgent| {
            let runs = runs.clone();
            loader.open_with("a", urgent, move |load| async move {
                runs.fetch_add(1, Ordering::SeqCst);
                let _audio = play(&load);
                std::future::pending().await
            })
        };
        let first = start(false);
        let second = start(true);
        assert!(Arc::ptr_eq(&first, &second));
        // Playable although the download never ends.
        let Some(Ok(Loaded::Stream(format, audio))) = second.wait(LONG) else {
            panic!("prefetched track should be playable");
        };
        assert!(format == 2 && audio.is_running() && !second.is_done());
        assert_eq!(runs.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn an_urgent_request_overtakes_the_prefetch_queue() {
        let loader = loader();
        let busy = loader.open_with("busy", false, |load| async move {
            play(&load);
            std::future::pending().await
        });
        busy.wait(LONG).unwrap().unwrap();
        let next = |urgent| {
            loader.open_with("next", urgent, |load| async move {
                play(&load);
                Ok(())
            })
        };
        let queued = next(false);
        assert!(queued.wait(Duration::from_millis(50)).is_none());
        next(true);
        assert!(queued.wait(LONG).unwrap().is_ok());
    }

    #[test]
    fn cancelling_wakes_waiters_and_allows_a_new_attempt() {
        let loader = loader();
        let load = loader.open_with("a", true, |_| std::future::pending());
        assert!(load.wait(Duration::from_millis(10)).is_none());
        let waiting = {
            let load = load.clone();
            std::thread::spawn(move || {
                let start = Instant::now();
                (load.wait(LONG).unwrap().is_err(), start.elapsed())
            })
        };
        loader.cancel(&load);
        let (failed, took) = waiting.join().unwrap();
        assert!(failed && took < LONG / 2);
        let again = loader.open_with("a", true, |load| async move {
            play(&load);
            Ok(())
        });
        assert!(!Arc::ptr_eq(&load, &again));
        assert!(again.wait(LONG).unwrap().is_ok());
    }

    #[test]
    fn loading_tracks_a_request_until_it_is_cancelled() {
        let loader = loader();
        assert!(!loader.loading("a"));
        let load = loader.open_with("a", true, |load| async move {
            play(&load);
            std::future::pending().await
        });
        assert!(loader.loading("a"));
        assert!(load.wait(LONG).unwrap().is_ok());
        loader.cancel(&load);
        assert!(!loader.loading("a"));
    }

    #[test]
    fn a_failure_that_passes_gets_one_more_try_as_long_as_nothing_came() {
        let loader = loader();
        // The answers one after the other, 200 is a song that plays. The last one says whether some of it came before.
        let tries = |statuses: &'static [u16], came: bool| {
            let runs = Arc::new(AtomicUsize::new(0));
            let count = runs.clone();
            let load = loader.open_with(&format!("{statuses:?}{came}"), true, move |load| async move {
                twice(&load, || 0, || async {
                    if came {
                        play(&load);
                    }
                    match statuses[count.fetch_add(1, Ordering::SeqCst)] {
                        200 => {
                            play(&load);
                            Ok(())
                        }
                        status => Err(SpotifyError::Status { status, body: String::new() }),
                    }
                })
                .await
            });
            let plays = load.wait(LONG).unwrap().is_ok();
            std::thread::sleep(if came { PAUSE * 2 } else { Duration::ZERO });
            (plays, runs.load(Ordering::SeqCst))
        };
        assert_eq!(tries(&[503, 200], false), (true, 2));
        assert_eq!(tries(&[500, 502, 200], false), (false, 2));
        for last in [&[404, 200], &[403, 200], &[429, 200]] {
            assert_eq!(tries(last, false), (false, 1), "{last:?}");
        }
        assert_eq!(tries(&[503, 200], true), (true, 1), "the audio carries the error");
    }

    /// The release that plays, or a format before the one that failed: nobody hears of these answers.
    #[test]
    fn nothing_is_asked_again_when_a_part_of_it_was_refused() {
        let loader = loader();
        // When that is: before the failure, or while the second try waits, as another song may be told to wait then.
        for late in [false, true] {
            let (runs, refused) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(7)));
            let (count, answers) = (runs.clone(), refused.clone());
            let load = loader.open_with(&format!("{late}"), true, move |load| async move {
                let refusals = || answers.load(Ordering::SeqCst);
                twice(&load, refusals, || async {
                    count.fetch_add(1, Ordering::SeqCst);
                    let answers = answers.clone();
                    let refuse = move || _ = answers.fetch_add(1, Ordering::SeqCst);
                    if late {
                        tokio::spawn(async move {
                            tokio::time::sleep(PAUSE / 6).await;
                            refuse();
                        });
                    } else {
                        refuse();
                    }
                    Err(SpotifyError::Status { status: 503, body: String::new() })
                })
                .await
            });
            assert!(matches!(load.wait(LONG), Some(Err(e)) if e.status_code() == Some(503)));
            assert_eq!(runs.load(Ordering::SeqCst), 1, "late: {late}");
        }
    }

    #[test]
    fn a_failed_request_reports_its_error() {
        let loader = loader();
        let load = loader.open_with("a", true, |_| async {
            Err(SpotifyError::Status {
                status: 403,
                body: String::new(),
            })
        });
        assert!(crate::license_restricted(
            &load.wait(LONG).unwrap().err().unwrap()
        ));
        assert!(load.is_done());
    }
}
