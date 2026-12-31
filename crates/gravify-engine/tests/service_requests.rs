//! How often our own player asks the service for something. Each song may be asked for once, and for no more than the
//! borrowed player asks. The service is made up, nothing goes over a network and nothing is heard.

#[path = "../../gravify-audio/tests/common/mod.rs"]
#[allow(clippy::all)]
mod common;
mod net;

use common::data;
use gravify_api::{AudioFile, AudioFormat, Offer};
use gravify_audio::stream::Later;
use gravify_audio::{Manual, Silent};
use gravify_engine::deck::{Deck, DeckState};
use gravify_engine::own::{Hosted, Offers, OwnDeck, Shelf, ShelfOpen};
use gravify_engine::queue::{From as QueueFrom, Item};
use gravify_engine::service::{
    BorrowedGrowing, FetchedFiles, FileEntry, LoadError, Service, ServiceBackend, StreamReady, TrackLoudness,
};
use gravify_model::{PlaylistItemContent, Track, TransitionOverlap, TransitionRecipe, Uri};
use gravify_state::settings::AudioQuality;
use rustify_audio::GrowingAudio;
use rustify_core::AudioCache;
use std::collections::HashMap;
use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone)]
enum Song {
    /// All of it at once.
    Whole(Vec<u8>),
    /// As far as the test lets it arrive.
    Slow(Arc<GrowingAudio>, Vec<u8>),
    Refused(LoadError),
    /// Nobody answers.
    Silent,
}

struct Fake {
    cache: AudioCache,
    songs: Mutex<HashMap<String, Song>>,
    log: Mutex<Vec<String>>,
    rest: Mutex<Option<Duration>>,
    steps: Mutex<u8>,
}

impl Fake {
    fn put(&self, id: &str, song: Song) {
        self.songs.lock().unwrap().insert(format!("spotify:track:{id}"), song);
    }

    fn note(&self, what: &str, uri: &str) {
        self.log.lock().unwrap().push(format!("{what} {}", uri.rsplit(':').next().unwrap()));
    }

    fn count(&self, entry: &str) -> usize {
        self.log.lock().unwrap().iter().filter(|e| *e == entry).count()
    }

    /// Asked for once, and for nothing twice.
    fn once(&self, id: &str) {
        for what in ["relink", "files", "key"] {
            assert_eq!(self.count(&format!("{what} {id}")), 1, "{what} {id}: {:?}", self.log.lock().unwrap());
        }
    }
}

/// Says when a download was broken off.
struct Left<'a>(&'a Fake, String, bool);

impl Drop for Left<'_> {
    fn drop(&mut self) {
        if !self.2 {
            self.0.note("left", &self.1);
        }
    }
}

struct Backend(Arc<Fake>);

impl ServiceBackend for Backend {
    fn has_cached(&self, uri: &str) -> bool {
        self.0.cache.open(uri).is_some()
    }
    fn open_cached(&self, uri: &str) -> Option<(std::fs::File, Option<TrackLoudness>)> {
        Some((self.0.cache.open(uri)?.1, None))
    }
    fn remove_cached(&self, uri: &str) {
        self.0.cache.remove(uri);
    }
    fn resolve_relink(&self, uri: &str) -> Later<Result<Option<String>, LoadError>> {
        self.0.note("relink", uri);
        Box::pin(async {
            tokio::time::sleep(Duration::from_millis(5)).await;
            Ok(None)
        })
    }
    fn fetch_files(&self, uri: &str) -> Later<Result<FetchedFiles, LoadError>> {
        self.0.note("files", uri);
        Box::pin(async {
            tokio::time::sleep(Duration::from_millis(5)).await;
            Ok(FetchedFiles { entries: vec![FileEntry { file_id: "01".repeat(20), format: 2 }], loudness: None })
        })
    }
    fn stream(
        &self,
        _: String,
        uri: String,
        _: Option<Result<FetchedFiles, LoadError>>,
        ready: StreamReady,
    ) -> Later<Result<(), LoadError>> {
        self.0.note("key", &uri);
        let fake = self.0.clone();
        Box::pin(async move {
            let song = fake.songs.lock().unwrap().get(&uri).cloned().expect("a song of the test");
            let mut left = Left(&fake, uri.clone(), false);
            tokio::time::sleep(Duration::from_millis(5)).await;
            let result = match song {
                Song::Whole(bytes) => {
                    let audio = GrowingAudio::in_memory();
                    ready(Arc::new(BorrowedGrowing(audio.clone())), None);
                    audio.push(&bytes).unwrap();
                    fake.cache.put(&uri, 2, &bytes).unwrap();
                    audio.finish();
                    Ok(())
                }
                Song::Slow(audio, bytes) => {
                    ready(Arc::new(BorrowedGrowing(audio.clone())), None);
                    while audio.is_running() {
                        tokio::time::sleep(Duration::from_millis(2)).await;
                    }
                    if audio.error().is_none() {
                        fake.cache.put(&uri, 2, &bytes).unwrap();
                    }
                    audio.error().map_or(Ok(()), |e| Err(LoadError::Network(e)))
                }
                Song::Refused(error) => Err(error),
                Song::Silent => std::future::pending().await,
            };
            left.2 = true;
            result
        })
    }
    fn rest(&self) -> Option<Duration> {
        *self.0.rest.lock().unwrap()
    }
    fn set_quality(&self, _: AudioQuality) {}
    fn effective_quality(&self) -> AudioQuality {
        match *self.0.steps.lock().unwrap() {
            0 => AudioQuality::VeryHigh,
            1 => AudioQuality::High,
            _ => AudioQuality::Normal,
        }
    }
    fn ask_for_less(&self, steps: u8) {
        *self.0.steps.lock().unwrap() = steps;
    }
    fn set_cache_limit(&self, _: u64) {}
    fn known_loudness(&self, _: &str) -> Option<TrackLoudness> {
        None
    }
    fn note_loudness(&self, _: &str, _: TrackLoudness) {}
}

/// Episodes that only the service has. One without files cannot be played.
struct Offered(Arc<AtomicUsize>);

impl Offers for Offered {
    fn offer(&self, item: &Uri) -> Later<Result<Offer, String>> {
        self.0.fetch_add(1, Ordering::SeqCst);
        let file = AudioFile { id: "aa".repeat(20), format: AudioFormat::OggVorbis160 };
        let files = if item.as_str().ends_with("none") { vec![] } else { vec![file] };
        let (track_loudness, album_loudness, restrictions, alternatives) = Default::default();
        let uri = item.clone();
        let offer = Offer { uri, files, address: None, track_loudness, album_loudness, restrictions, alternatives };
        Box::pin(async move { Ok(offer) })
    }
}

struct Stage {
    deck: OwnDeck,
    out: Manual,
    fake: Arc<Fake>,
    service: std::sync::Weak<Service>,
    offers: Arc<AtomicUsize>,
    _dir: tempfile::TempDir,
}

fn item(id: &str) -> Item {
    Item { queued_by: None, uri: Uri::track(id), uid: id.into(), from: QueueFrom::Context }
}

fn about(seconds: u64) -> PlaylistItemContent {
    PlaylistItemContent::Track(Box::new(Track { duration_ms: seconds * 1000, ..Track::default() }))
}

impl Stage {
    fn new() -> Self {
        Self::with(tempfile::tempdir().unwrap(), |fake| Arc::new(Backend(fake)))
    }

    fn with(dir: tempfile::TempDir, backend: impl FnOnce(Arc<Fake>) -> Arc<dyn ServiceBackend>) -> Self {
        let fake = Arc::new(Fake {
            cache: AudioCache::new(dir.path(), 64 << 20),
            songs: Mutex::default(),
            log: Mutex::default(),
            rest: Mutex::default(),
            steps: Mutex::default(),
        });
        let mut manual = None;
        let output = |feed| {
            let (hand, out) = Manual::start(feed);
            manual = Some(hand);
            (out, None)
        };
        let service = Arc::new(Service::new(backend(fake.clone())));
        let (weak, offers) = (Arc::downgrade(&service), Arc::new(AtomicUsize::new(0)));
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        let hosted =
            Hosted { offers: Arc::new(Offered(offers.clone())), http, cache: None, tuning: Default::default() };
        let shelves: Vec<Arc<dyn Shelf>> = vec![Arc::new(hosted), service];
        let tokio = tokio::runtime::Handle::current();
        let deck = OwnDeck::new(shelves, tokio, 1.0, Silent::RATE, output, || {}).unwrap();
        Self { deck, out: manual.unwrap(), fake, service: weak, offers, _dir: dir }
    }

    fn load(&mut self, id: &str, play: bool) {
        self.deck.load(&item(id), Some(&about(200)), 0, play);
    }

    fn follow(&mut self, id: &str) {
        self.deck.follow(Some((&item(id), Some(&about(200)))));
    }

    fn until(&mut self, what: &str, is: impl Fn(&DeckState, &Fake) -> bool) -> DeckState {
        let began = Instant::now();
        loop {
            self.out.take(&mut [0.0; 400]);
            let state = self.deck.state();
            if is(&state, &self.fake) {
                return state;
            }
            let log = self.fake.log.lock().unwrap().clone();
            assert!(began.elapsed() < Duration::from_secs(60), "never: {what}, but {state:?} {log:?}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn plays(&mut self, id: &str) {
        self.until(&format!("{id} plays"), |s, _| {
            s.uri == Some(Uri::track(id)) && s.playing && !s.loading && s.position_ms > 0
        });
    }

    /// Time in which something could go wrong.
    fn wait(&mut self, ms: u64) {
        let began = Instant::now();
        while began.elapsed() < Duration::from_millis(ms) {
            self.out.take(&mut [0.0; 100]);
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

fn slow(name: &str, part: usize) -> (Song, Arc<GrowingAudio>, Vec<u8>) {
    let bytes = data(name);
    let audio = GrowingAudio::in_memory();
    audio.push(&bytes[..part]).unwrap();
    (Song::Slow(audio.clone(), bytes.clone()), audio, bytes[part..].to_vec())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_song_that_repeats_is_asked_for_once_from_its_first_moment() {
    let mut s = Stage::new();
    s.fake.put("a", Song::Whole(data("sweep.ogg")));
    // Shorter than the time in which the next song is fetched, so both are wanted at once.
    s.deck.load(&item("a"), Some(&about(10)), 0, true);
    s.deck.follow(Some((&item("a"), Some(&about(10)))));
    s.plays("a");
    s.until("it plays again", |state, _| state.starts == 2 && !state.loading);
    s.fake.once("a");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_song_that_loads_is_not_asked_for_again_in_another_quality() {
    let mut s = Stage::new();
    let (song, audio, rest) = slow("sweep.ogg", 66_000);
    s.fake.put("a", song);
    s.load("a", true);
    s.plays("a");
    // The connection was found to be slow in the meantime.
    *s.fake.steps.lock().unwrap() = 1;
    s.deck.follow(Some((&item("a"), Some(&about(17)))));
    s.wait(200);
    audio.push(&rest).unwrap();
    audio.finish();
    s.until("it plays again", |state, _| state.starts == 2 && !state.loading);
    s.fake.once("a");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_song_that_waits_in_a_pause_asks_for_nothing_until_it_shall_play() {
    let mut s = Stage::new();
    for id in ["a", "b", "c"] {
        s.fake.put(id, Song::Whole(data("sweep.ogg")));
    }
    // What was played last time, and somebody goes on through the list without playing it.
    for id in ["a", "b", "c"] {
        s.deck.load(&item(id), Some(&about(17)), 5000, false);
        s.follow("a");
        s.wait(50);
    }
    s.deck.seek(7000);
    s.wait(50);
    assert_eq!(*s.fake.log.lock().unwrap(), [""; 0]);
    let state = s.until("it rests", |state, _| !state.loading);
    assert_eq!((state.position_ms, state.duration_ms), (7000, 17_000));
    s.deck.play();
    s.plays("c");
    assert!(s.deck.state().position_ms >= 7000);
    s.fake.once("c");
    assert_eq!(s.fake.count("key b"), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_song_that_was_fetched_ahead_is_kept_when_another_one_comes_first() {
    let mut s = Stage::new();
    s.fake.put("a", Song::Whole(data("sweep.ogg")));
    s.fake.put("c", Song::Whole(data("sweep.ogg")));
    let (song, audio, rest) = slow("sweep.ogg", 66_000);
    s.fake.put("b", song);
    s.deck.load(&item("a"), Some(&about(17)), 0, true);
    s.follow("b");
    s.until("b is on its way", |_, f| f.count("key b") == 1);
    // The order changes back and forth, and somebody chooses another song.
    s.deck.follow(None);
    s.follow("b");
    s.wait(50);
    s.load("c", true);
    s.plays("c");
    s.load("b", true);
    s.plays("b");
    audio.push(&rest).unwrap();
    audio.finish();
    s.until("it is on the disk", |_, f| f.cache.open("spotify:track:b").is_some());
    s.fake.once("b");
    assert_eq!(s.fake.count("left b"), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_song_that_somebody_skips_stops_loading() {
    let mut s = Stage::new();
    for id in ["a", "b", "c", "d"] {
        s.fake.put(id, Song::Silent);
    }
    s.fake.put("e", Song::Whole(data("sweep.ogg")));
    for id in ["a", "b", "c", "d"] {
        s.load(id, true);
        s.until("it is asked for", |_, f| f.count(&format!("key {id}")) == 1);
    }
    s.load("e", true);
    s.plays("e");
    for id in ["a", "b", "c", "d"] {
        s.fake.once(id);
        assert_eq!(s.fake.count(&format!("left {id}")), 1, "{id}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn jumps_pauses_and_settings_ask_for_nothing() {
    let mut s = Stage::new();
    let (song, audio, rest) = slow("sweep.ogg", 66_000);
    s.fake.put("a", song);
    s.load("a", true);
    s.plays("a");
    for ms in [1000, 12_000, 0, 15_000, 3000] {
        s.deck.seek(ms);
        s.deck.pause();
        s.wait(20);
        s.deck.play();
        s.deck.apply(&gravify_engine::Playback { mono: ms == 0, ..Default::default() });
    }
    audio.push(&rest).unwrap();
    audio.finish();
    s.deck.seek(12_000);
    s.until("the place", |state, _| state.position_ms > 12_000 && !state.loading);
    s.fake.once("a");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_song_that_was_refused_ahead_is_asked_for_once_more_and_no_further() {
    let mut s = Stage::new();
    s.fake.put("a", Song::Whole(data("sweep.ogg")));
    s.fake.put("bad", Song::Refused(LoadError::Restricted("no".into())));
    s.deck.load(&item("a"), Some(&about(17)), 0, true);
    s.follow("bad");
    s.until("it is asked for", |_, f| f.count("key bad") == 1);
    for _ in 0..20 {
        s.follow("bad");
        s.wait(10);
    }
    assert_eq!(s.fake.count("key bad"), 1, "the same song after this one, told again and again");
    s.deck.seek(17_000);
    let state = s.until("it fails", |state, _| state.failures == 1);
    assert_eq!((state.starts, state.ends), (2, 1));
    s.wait(200);
    // It may have been the connection, so it is tried when its turn comes, as the borrowed player does.
    assert_eq!(s.fake.count("key bad"), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_connection_that_came_back_plays_the_next_song() {
    let mut s = Stage::new();
    s.fake.put("a", Song::Whole(data("sweep.ogg")));
    s.fake.put("b", Song::Refused(LoadError::Network("gone".into())));
    s.deck.load(&item("a"), Some(&about(17)), 0, true);
    s.follow("b");
    s.until("b was tried", |_, f| f.count("key b") == 1);
    s.wait(50);
    s.fake.put("b", Song::Whole(data("sweep.ogg")));
    s.deck.seek(17_000);
    s.plays("b");
    assert_eq!(s.deck.state().failures, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn while_the_service_wants_a_rest_nobody_asks_it() {
    let mut s = Stage::new();
    for id in ["a", "b"] {
        s.fake.put(id, Song::Whole(data("sweep.ogg")));
    }
    s.deck.load(&item("a"), Some(&about(17)), 0, true);
    s.plays("a");
    *s.fake.rest.lock().unwrap() = Some(Duration::from_secs(30));
    s.follow("b");
    s.wait(200);
    s.load("b", true);
    s.until("it fails", |state, _| state.failures == 1 && state.rest_ms == 30_000);
    s.wait(200);
    assert!(s.fake.log.lock().unwrap().iter().all(|e| !e.ends_with(" b")), "{:?}", s.fake.log.lock().unwrap());
    // The one on the disk still plays.
    s.load("a", true);
    s.plays("a");
    s.fake.once("a");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_kept_file_that_does_not_play_is_fetched_again_once() {
    let mut s = Stage::new();
    // Written by a program that was killed, or by a disk that lost power.
    s.fake.cache.put("spotify:track:a", 2, &[0; 300_000]).unwrap();
    s.fake.put("a", Song::Whole(data("sweep.ogg")));
    s.load("a", true);
    s.plays("a");
    assert_eq!(s.deck.state().failures, 0);
    s.fake.once("a");
    // And when what comes from the service is no better, it ends there.
    s.fake.cache.put("spotify:track:b", 2, &[0; 300_000]).unwrap();
    s.fake.put("b", Song::Whole(vec![0; 300_000]));
    s.load("b", true);
    s.until("it fails", |state, _| state.failures == 1);
    s.wait(200);
    s.fake.once("b");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_kept_file_that_the_borrowed_player_can_open_is_never_deleted() {
    let s = Stage::new();
    s.fake.cache.put("spotify:track:a", 2, &data("sweep.ogg")).unwrap();
    let service = s.service.upgrade().unwrap();
    let ShelfOpen::Found(media) = service.open(&Uri::track("a"), Arc::new(|| {}), None).unwrap().await else {
        panic!("it is on the disk")
    };
    // Our decoder could not go on with it. Both players use these files.
    assert!(!media.damaged.unwrap()());
    assert!(s.fake.cache.open("spotify:track:a").is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_kept_file_that_was_cut_plays_as_far_as_it_goes() {
    let mut s = Stage::new();
    let whole = data("sweep.ogg");
    s.fake.cache.put("spotify:track:a", 2, &whole[..whole.len() / 2]).unwrap();
    s.load("a", true);
    let state = s.until("it is over", |state, _| state.ends == 1);
    assert_eq!(state.failures, 0);
    assert!(s.fake.cache.open("spotify:track:a").is_some());
    assert_eq!(*s.fake.log.lock().unwrap(), [""; 0]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_that_was_only_half_written_is_not_used() {
    let mut s = Stage::new();
    // The program was killed while the song arrived.
    let half = s.fake.cache.begin("spotify:track:a", 2).unwrap();
    half.file().unwrap().write_all(&data("sweep.ogg")[..66_000]).unwrap();
    std::mem::forget(half);
    s.fake.put("a", Song::Whole(data("sweep.ogg")));
    s.load("a", true);
    s.plays("a");
    s.fake.once("a");
    let (_, file) = s.fake.cache.open("spotify:track:a").unwrap();
    assert_eq!(file.metadata().unwrap().len(), data("sweep.ogg").len() as u64);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_download_that_breaks_off_is_an_error_and_leaves_no_file() {
    let mut s = Stage::new();
    let (song, audio, _) = slow("sweep.ogg", 66_000);
    s.fake.put("a", song);
    s.load("a", true);
    s.plays("a");
    // Also what a full disk looks like from here.
    audio.fail("no room");
    let state = s.until("it fails", |state, _| state.ends == 1);
    assert_eq!(state.failures, 1, "not taken for the end of the song");
    assert!(s.fake.cache.open("spotify:track:a").is_none());
    s.fake.once("a");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_next_song_is_there_early_but_only_one_for_each_song() {
    let mut s = Stage::new();
    for id in ["a", "b", "c"] {
        s.fake.put(id, Song::Whole(data("sweep.ogg")));
    }
    // By its length the next song would not be fetched for a long time.
    let long = {
        let samples: Vec<i16> = (0..44_100 * 60).flat_map(|i| [(i % 1000) as i16; 2]).collect();
        common::wav(44_100, &samples)
    };
    s.fake.put("long", Song::Whole(long));
    s.load("long", true);
    s.follow("b");
    s.until("half a second", |state, _| state.position_ms > 500);
    assert_eq!(s.fake.count("key b"), 0, "who skips at once asks for one song and not for two");
    s.until("the next one is fetched", |state, f| f.count("key b") == 1 || state.position_ms > 20_000);
    assert_eq!(s.fake.count("key b"), 1);
    s.follow("c");
    let at = s.deck.state().position_ms;
    s.until("some seconds more", |state, _| state.position_ms > at + 4000);
    assert_eq!(s.fake.count("key c"), 0, "the order can change many times");
    s.load("b", true);
    s.plays("b");
    s.fake.once("b");
}

fn mixed(leave: i32, enter: i32) -> TransitionRecipe {
    let [a, b] = ["a", "b"].map(|id| Uri::track(id).as_str().into());
    let overlap = TransitionOverlap {
        track_a_uri: a,
        track_b_uri: b,
        start_a_ms: leave,
        start_b_ms: enter,
        duration_ms: 3000,
        ..TransitionOverlap::default()
    };
    TransitionRecipe { overlap: Some(overlap), ..TransitionRecipe::default() }
}

/// Also when the plan changes, somebody jumps about, and the place where it enters has not arrived for long.
#[tokio::test(flavor = "multi_thread")]
async fn a_mixed_playlist_asks_for_the_next_song_once() {
    let mut s = Stage::new();
    s.fake.put("a", Song::Whole(data("sweep.ogg")));
    let (song, audio, rest) = slow("sweep.ogg", 66_000);
    s.fake.put("b", song);
    s.deck.load(&item("a"), Some(&about(17)), 0, true);
    s.deck.set_transition(Some(&mixed(9_000, 12_000)));
    s.follow("b");
    s.until("b is fetched", |_, f| f.count("key b") == 1);
    s.deck.seek(8_000);
    s.wait(100);
    s.deck.set_transition(Some(&mixed(10_000, 13_000)));
    s.wait(100);
    s.deck.set_transition(None);
    s.deck.set_transition(Some(&mixed(10_000, 13_000)));
    s.deck.seek(6_000);
    let state = s.until("the start of the overlap goes by", |state, _| state.position_ms > 10_500);
    assert_eq!((state.starts, state.loading), (1, false), "a goes on");
    audio.push(&rest).unwrap();
    audio.finish();
    let state = s.until("b", |state, _| state.starts == 2);
    assert_eq!((state.uri, state.loading), (Some(Uri::track("b")), false));
    assert!((13_500..16_000).contains(&state.position_ms), "{}", state.position_ms);
    s.fake.once("a");
    s.fake.once("b");
}

/// The start of the overlap counts as the end does without one.
#[tokio::test(flavor = "multi_thread")]
async fn the_next_song_of_a_mix_is_fetched_in_time_for_the_overlap() {
    let mut s = Stage::new();
    let long = common::wav(44_100, &vec![0; 44_100 * 2 * 60]);
    s.fake.put("a", Song::Whole(long));
    s.fake.put("b", Song::Whole(data("sweep.ogg")));
    s.deck.load(&item("a"), Some(&about(60)), 0, true);
    s.deck.set_transition(Some(&mixed(40_000, 0)));
    // So long that it is not fetched while there is nothing else to do.
    s.deck.follow(Some((&item("b"), Some(&about(700)))));
    s.plays("a");
    s.deck.seek(15_000);
    let state = s.until("b is fetched", |_, f| f.count("key b") == 1);
    assert!((17_000..22_000).contains(&state.position_ms), "{}", state.position_ms);
    s.until("b", |state, _| state.starts == 2);
    s.fake.once("b");
}

/// A plan that lies behind the end of the song changes nothing about when the next one is fetched.
#[tokio::test(flavor = "multi_thread")]
async fn a_plan_that_cannot_be_done_does_not_keep_the_next_song_away() {
    let mut s = Stage::new();
    let long = common::wav(44_100, &vec![0; 44_100 * 2 * 60]);
    s.fake.put("a", Song::Whole(long));
    s.fake.put("b", Song::Whole(data("sweep.ogg")));
    s.deck.load(&item("a"), Some(&about(60)), 0, true);
    s.deck.set_transition(Some(&mixed(500_000, 0)));
    s.deck.follow(Some((&item("b"), Some(&about(700)))));
    s.plays("a");
    s.deck.seek(44_000);
    let state = s.until("b is fetched", |_, f| f.count("key b") == 1);
    assert!((44_000..50_000).contains(&state.position_ms), "{}", state.position_ms);
    s.fake.once("b");
}

#[tokio::test(flavor = "multi_thread")]
async fn without_gapless_the_next_song_is_fetched_once_however_often_it_changes() {
    let mut s = Stage::new();
    for id in ["a", "b", "c", "d"] {
        s.fake.put(id, Song::Whole(data("sweep.ogg")));
    }
    s.deck.apply(&gravify_engine::Playback { gapless: false, ..Default::default() });
    s.deck.load(&item("a"), Some(&about(17)), 0, true);
    s.plays("a");
    s.deck.seek(8000);
    s.follow("b");
    s.until("b is fetched", |_, f| f.count("key b") == 1);
    for id in ["c", "d", "c"] {
        s.follow(id);
        s.wait(100);
    }
    assert_eq!((s.fake.count("key c"), s.fake.count("key d")), (0, 0));
    s.plays("c");
    s.fake.once("c");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_long_song_is_not_fetched_ahead_unless_it_has_to_join() {
    for gapless in [false, true] {
        let mut s = Stage::new();
        for id in ["a", "b"] {
            s.fake.put(id, Song::Whole(data("sweep.ogg")));
        }
        s.deck.apply(&gravify_engine::Playback { gapless, ..Default::default() });
        s.deck.load(&item("a"), Some(&about(17)), 0, true);
        s.plays("a");
        s.deck.seek(8000);
        s.deck.follow(Some((&item("b"), Some(&about(700)))));
        if gapless {
            let state = s.until("b is fetched ahead", |_, f| f.count("key b") == 1);
            assert_eq!(state.starts, 1, "while a plays");
        } else {
            s.wait(200);
            assert_eq!(s.fake.count("key b"), 0);
        }
        s.plays("b");
        s.fake.once("b");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_song_is_as_long_as_its_file_whatever_was_said() {
    for said in [5, 200] {
        let mut s = Stage::new();
        s.fake.put("a", Song::Whole(data("sweep.ogg")));
        s.deck.load(&item("a"), Some(&about(said)), 0, true);
        s.plays("a");
        s.deck.seek(4000);
        let state = s.until("it is over", |state, _| state.ends == 1);
        assert_eq!((state.failures, state.duration_ms), (0, 17_799), "{said} s were said");
        assert!(state.position_ms > 17_700, "{state:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_song_that_played_before_is_fetched_ahead_like_any_other() {
    let mut s = Stage::new();
    for id in ["a", "b", "c"] {
        s.fake.put(id, Song::Whole(data("sweep.ogg")));
    }
    s.deck.load(&item("a"), Some(&about(17)), 0, true);
    s.plays("a");
    s.deck.seek(16_000);
    s.follow("b");
    s.plays("b");
    // There was no room for it any more.
    s.fake.cache.remove("spotify:track:a");
    s.fake.put("a", Song::Silent);
    s.follow("a");
    s.until("a is asked for again", |_, f| f.count("key a") == 2);
    s.follow("c");
    s.wait(100);
    assert_eq!(s.fake.count("left a"), 0, "it would have to be asked for a third time");
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_goes_on_when_nobody_wants_it() {
    let mut s = Stage::new();
    let (song, first, _) = slow("sweep.ogg", 66_000);
    s.fake.put("a", song);
    s.load("a", true);
    s.plays("a");
    let readers = Arc::strong_count(&first);
    s.fake.put("b", Song::Silent);
    s.load("b", true);
    s.until("a is left, b is asked for", |_, f| f.count("left a") == 1 && f.count("key b") == 1);
    assert_eq!(s.service.upgrade().unwrap().loading(), 1);
    // The decoder, its readers and the download let go of the bytes.
    let service = s.service.clone();
    s.until("the bytes are free", |_, _| Arc::strong_count(&first) < readers - 1);
    assert_eq!(Arc::strong_count(&first), 2, "the test and its list of songs");
    drop(s.deck);
    let began = Instant::now();
    while s.fake.count("left b") == 0 || service.strong_count() > 0 {
        assert!(began.elapsed() < Duration::from_secs(10), "{:?}", s.fake.log.lock().unwrap());
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_whole_song_is_not_kept_in_memory_after_it() {
    let mut s = Stage::new();
    for id in ["a", "b"] {
        s.fake.put(id, Song::Whole(data("sweep.ogg")));
        s.load(id, true);
        s.plays(id);
    }
    let service = s.service.upgrade().unwrap();
    assert_eq!(service.loading(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_episode_is_looked_up_once() {
    let mut s = Stage::new();
    let (song, audio, rest) = slow("sweep.ogg", 66_000);
    s.fake.songs.lock().unwrap().insert("spotify:episode:e".into(), song);
    let of = |id: &str| Item { uri: Uri::episode(id), ..item(id) };
    s.deck.load(&of("e"), None, 0, true);
    s.until("e plays", |state, _| state.playing && !state.loading && state.position_ms > 0);
    s.deck.follow(Some((&of("e"), None)));
    s.deck.seek(17_000);
    s.wait(100);
    audio.push(&rest).unwrap();
    audio.finish();
    s.until("it plays again", |state, _| state.starts == 2 && !state.loading);
    assert_eq!((s.offers.load(Ordering::SeqCst), s.fake.count("key e"), s.fake.count("files e")), (1, 1, 0));
    // What cannot be played is not looked up a second time with the other shelf.
    s.deck.load(&of("none"), None, 0, true);
    s.until("it fails", |state, _| state.failures == 1);
    assert_eq!((s.offers.load(Ordering::SeqCst), s.fake.count("files none"), s.fake.count("key none")), (2, 0, 0));
}

/// The same with the loader of the app before a made-up service: every request for a song goes out once, whatever the
/// deck does with it.
#[tokio::test(flavor = "multi_thread")]
async fn the_real_loader_asks_for_each_thing_of_a_song_once() {
    let song = |title| net::Song { title, isrc: "XX0000000001", formats: vec![2, 1], ..net::Song::default() };
    let net =
        net::Net::start(data("sweep.ogg"), false, |world| ["a", "b"].iter().for_each(|id| world.song(id, song(id))));
    net::go_through(net.port, None);
    let dir = tempfile::tempdir().unwrap();
    let loader = net::our_loader(&Default::default(), dir.path(), 64 << 20, false);
    let mut s = Stage::with(dir, |_| Arc::new(loader));
    let once = |song: &str, format: u32, times: usize| {
        let file = net::file_name(song, format);
        let kinds = net.kinds();
        for (kind, times) in [("files", times), ("release", 1)] {
            assert_eq!(kinds.iter().filter(|k| **k == format!("{kind} {song}")).count(), times, "{kind}: {kinds:?}");
        }
        for kind in ["address", "license", "data one"] {
            assert_eq!(kinds.iter().filter(|k| **k == format!("{kind} {file}")).count(), 1, "{kind}: {kinds:?}");
        }
        let all = kinds.iter().filter(|k| k.ends_with(&format!(" {song}")) || k.contains(&file[..32]));
        assert_eq!(all.count(), times + 1 + 3 * times, "{kinds:?}");
    };
    let (a, b) = (net::id("a"), net::id("b"));
    let quality = |quality| gravify_engine::Playback { quality, ..Default::default() };
    s.deck.apply(&quality(AudioQuality::VeryHigh));
    // Wanted twice at once: now, and as the next one.
    s.deck.load(&item(&a), Some(&about(17)), 0, true);
    s.deck.follow(Some((&item(&a), Some(&about(17)))));
    s.plays(&a);
    s.deck.seek(9000);
    s.deck.pause();
    s.wait(50);
    s.deck.play();
    s.until("it plays again", |state, _| state.starts == 2 && !state.loading);
    once("a", 2, 1);
    s.follow(&b);
    s.wait(300);
    s.load(&b, true);
    s.plays(&b);
    s.load(&a, true);
    s.plays(&a);
    once("a", 2, 1);
    once("b", 2, 1);
    // Another quality is another file. Which release plays is known by now.
    s.deck.apply(&quality(AudioQuality::High));
    s.load(&b, true);
    s.plays(&b);
    s.deck.apply(&quality(AudioQuality::VeryHigh));
    s.load(&b, true);
    s.plays(&b);
    once("b", 1, 2);
}
