//! What is heard, sample by sample, and what the player tells about it.

mod common;

use common::{cache, data, encrypt, error, invented, wav, Reply, Server, FRAMES};
use gravify_audio::ring::Fed;
use gravify_audio::{Level, Loudness, Manual, Media, Player, Reader, Request, Silent, Sound, State};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const RATE: usize = 44100;

/// Every frame tells its number, on the left, and its song, on the right.
fn song(tag: i16, frames: usize) -> Vec<u8> {
    let samples: Vec<i16> = (0..frames).flat_map(|i| [(i % 30000) as i16, tag]).collect();
    wav(RATE as u32, &samples)
}

fn read(frame: &[f32; 2]) -> (usize, i16) {
    ((frame[0] * 32768.0) as usize, (frame[1] * 32768.0) as i16)
}

fn request(id: &str, reader: impl Fn() -> Reader + Send + Sync + 'static) -> Request {
    let open = Arc::new(move |_| -> gravify_audio::stream::Later<_> {
        let reader = reader();
        Box::pin(async move { Ok(reader.into()) })
    });
    Request { id: id.into(), title: None, duration: None, spoken: false, costly: false, open }
}

fn local(id: &str, data: Vec<u8>) -> Request {
    let data: Arc<[u8]> = data.into();
    request(id, move || Reader::memory(data.clone()))
}

fn refused(id: &str) -> Request {
    Request {
        id: id.into(),
        title: None,
        duration: None,
        spoken: false,
        costly: false,
        open: Arc::new(|_| Box::pin(async { Err("no".into()) })),
    }
}

fn from_server(id: &str, server: &Server) -> Request {
    let url = server.url.clone();
    let open = Arc::new(move |notify| -> gravify_audio::stream::Later<_> {
        let remote = common::remote(vec![format!("{url}/a")]);
        Box::pin(async move { Ok(remote.open(notify, &tokio::runtime::Handle::current()).into()) })
    });
    Request { id: id.into(), title: None, duration: Some(Duration::from_secs(100)), spoken: false, costly: false, open }
}

struct Stage {
    player: Player,
    out: Manual,
    woken: Arc<AtomicUsize>,
}

impl Stage {
    fn new() -> Self {
        let woken = Arc::new(AtomicUsize::new(0));
        let count = woken.clone();
        let wake = Arc::new(move || {
            count.fetch_add(1, Ordering::SeqCst);
        });
        let mut out = None;
        let output = |feed| {
            let (manual, output) = Manual::start(feed);
            out = Some(manual);
            output
        };
        let player = Player::start(tokio::runtime::Handle::current(), RATE as u32, 1.0, output, wake).unwrap();
        Self { player, out: out.unwrap(), woken }
    }

    /// The next frames that are heard. Waits for them, so that the ring never runs dry by the hurry of the test.
    fn hear(&self, n: usize) -> Vec<f32> {
        let mut all = Vec::new();
        while all.len() < n * 2 {
            let part = (n - all.len() / 2).min(500);
            self.until("there is sound", |_| self.out.waiting() >= part);
            let mut block = vec![0.0; part * 2];
            assert_eq!(self.out.take(&mut block), Fed::Sound);
            all.extend(block);
        }
        all
    }

    fn until(&self, what: &str, is: impl Fn(&State) -> bool) -> State {
        let began = Instant::now();
        loop {
            let state = self.player.state();
            if is(&state) {
                return state;
            }
            assert!(began.elapsed() < Duration::from_secs(20), "never: {what}, but {state:?}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Hears whatever comes in the meantime.
    fn hear_until(&self, what: &str, is: impl Fn(&State) -> bool) -> State {
        self.until(what, |state| {
            self.out.take(&mut [0.0; 100]);
            is(state)
        })
    }

    /// Two songs, both open before anything is heard.
    fn load_both(&self, a: Request, b: Request) {
        self.player.load(a, Duration::ZERO, true);
        self.follow_open(b);
    }

    /// The next song, open before anything more is heard. The test hears faster than files are opened.
    fn follow_open(&self, b: Request) {
        let opened = Arc::new(AtomicUsize::new(0));
        let (open, count) = (b.open.clone(), opened.clone());
        let open = Arc::new(move |notify| -> gravify_audio::stream::Later<_> {
            let (media, count) = (open(notify), count.clone());
            Box::pin(async move {
                let media = media.await;
                count.fetch_add(1, Ordering::SeqCst);
                media
            })
        });
        self.player.follow(Some(Request { open, ..b }));
        self.until("the next song is open", |_| opened.load(Ordering::SeqCst) > 0);
        std::thread::sleep(ms(20));
        self.player.sync();
    }

    fn id(&self) -> String {
        self.player.state().id.map_or("-".into(), |i| i.to_string())
    }
}

fn ms(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

/// Checks that these are the frames of this song without a hole.
fn is_song(got: &[f32], tag: i16, from: usize) {
    for (i, frame) in got.as_chunks::<2>().0.iter().enumerate() {
        assert_eq!(read(frame), ((from + i) % 30000, tag), "frame {i}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn songs_follow_each_other_without_a_missing_or_extra_sample() {
    let s = Stage::new();
    let (a, b, c) = (100_001, 70_003, 9_001);
    s.player.load(local("a", song(1, a)), Duration::ZERO, true);
    s.player.follow(Some(local("b", song(2, b))));
    is_song(&s.hear(a - 1), 1, 0);
    assert_eq!((s.id().as_str(), s.player.state().starts), ("a", 1));
    is_song(&s.hear(1), 1, a - 1);
    // On a busy PC the file may still be opening, and its length is not known before that.
    let state = s.until("b is heard", |st| st.starts == 2 && !st.duration.is_zero());
    assert_eq!((state.id.as_deref(), state.position, state.ends), (Some("b"), Duration::ZERO, 0));
    assert_eq!(state.duration, Duration::from_secs_f64(b as f64 / RATE as f64));
    s.player.follow(Some(local("c", song(3, c))));
    is_song(&s.hear(b), 2, 0);
    is_song(&s.hear(c), 3, 0);
    let state = s.until("the end", |st| st.ends == 1);
    assert_eq!((state.playing, state.starts, state.failures), (false, 3, 0));
    assert_eq!(state.position, state.duration);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tone_goes_on_from_one_file_to_the_next_at_another_rate() {
    let tone = |i: usize| ((std::f64::consts::TAU * 441.0 * i as f64 / 48000.0).sin() * 16000.0) as i16;
    let part = |from: usize, to: usize| wav(48000, &(from..to).flat_map(|i| [tone(i), tone(i)]).collect::<Vec<_>>());
    let s = Stage::new();
    s.player.load(local("a", part(0, 60_010)), Duration::ZERO, true);
    s.player.follow(Some(local("b", part(60_010, 150_000))));
    s.until("the ring is full", |_| s.out.waiting() == 1 << 16);
    let got = s.hear(130_000);
    let want = |i: usize| (std::f64::consts::TAU * 441.0 * i as f64 / 44100.0).sin() as f32 * 16000.0 / 32768.0;
    let worst = (100..130_000).map(|i| (got[i * 2] - want(i)).abs()).fold(0.0, f32::max);
    assert!(worst < 0.001, "{worst}");
    assert_eq!(s.player.state().starts, 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn encoded_albums_have_no_gap_either() {
    for name in ["sweep.ogg", "sweep.mp3", "sweep.flac"] {
        let s = Stage::new();
        s.player.load(local("a", data(name)), Duration::ZERO, true);
        s.player.follow(Some(local("b", data(name))));
        assert!(error(&s.hear(FRAMES), 0) < 0.03, "{name}");
        assert!(error(&s.hear(100_000), 0) < 0.03, "{name}: the second starts where the first ends");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_jump_lands_on_the_frame() {
    let s = Stage::new();
    s.player.load(local("a", song(1, 400_000)), Duration::ZERO, true);
    s.hear(5000);
    for at in [4321u64, 17, 8500, 0] {
        s.player.seek(ms(at));
        assert_eq!(s.player.state().position, ms(at), "at once");
        // The old place fades out for 30 ms first.
        s.player.sync();
        let frame = (at as usize * RATE + 500) / 1000;
        let mut heard = Vec::new();
        while !heard.iter().rev().take(4000).all(|f: &(usize, i16)| f.1 == 1) || heard.len() < 8000 {
            heard.extend(s.hear(500).as_chunks::<2>().0.iter().map(read));
        }
        let state = s.player.state();
        let last = heard.last().unwrap().0;
        let place = (state.position.as_secs_f64() * RATE as f64).round() as usize;
        assert_eq!((last + 1) % 30000, place % 30000, "what is told is what is heard");
        assert!(place >= frame + 6000 && place <= frame + 9000, "{place} {frame}");
    }
}

/// The output may pass the skipped part at any moment, also just before the decoding thread goes to sleep.
#[tokio::test(flavor = "multi_thread")]
async fn many_jumps_never_leave_it_silent() {
    let s = Stage::new();
    s.player.load(local("a", song(1, 400_000)), Duration::ZERO, true);
    for i in 0..500u64 {
        s.until("the ring is full", |_| s.out.waiting() > 60_000);
        s.player.seek(ms(i % 5000));
        s.player.sync();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_song_can_start_in_the_middle_and_paused() {
    let s = Stage::new();
    s.player.load(local("a", song(1, 400_000)), ms(3000), false);
    let state = s.until("loaded", |st| !st.loading);
    assert_eq!((state.playing, state.position), (false, ms(3000)));
    s.player.sync();
    s.player.play();
    s.until("the knob is turned", |_| s.out.take(&mut [0.0; 2]) == Fed::Sound);
    s.hear(3000);
    let state = s.player.state();
    let place = (state.position.as_secs_f64() * RATE as f64).round() as usize;
    let frame = read(s.hear(1).first_chunk().unwrap());
    assert_eq!((place % 30000, 1), frame, "at full level again and at the right place");
}

#[tokio::test(flavor = "multi_thread")]
async fn another_song_may_follow_until_the_last_moment() {
    let s = Stage::new();
    let a = 60_000;
    s.player.load(local("a", song(1, a)), Duration::ZERO, true);
    s.player.follow(Some(local("b", song(2, 200_000))));
    s.hear(20_000);
    s.until("b is in the ring behind a", |_| s.out.waiting() > 41_000);
    s.player.follow(Some(local("c", song(3, 200_000))));
    s.player.sync();
    is_song(&s.hear(a - 20_000), 1, 20_000);
    is_song(&s.hear(5000), 3, 0);
    assert_eq!((s.id().as_str(), s.player.state().starts), ("c", 2));
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_follows_when_the_next_song_is_taken_away() {
    let s = Stage::new();
    s.player.load(local("a", song(1, 60_000)), Duration::ZERO, true);
    s.player.follow(Some(local("b", song(2, 200_000))));
    s.hear(20_000);
    s.until("b is in the ring behind a", |_| s.out.waiting() > 41_000);
    s.player.follow(None);
    s.player.sync();
    is_song(&s.hear(40_000), 1, 20_000);
    let state = s.until("the end", |st| st.ends == 1);
    assert_eq!((state.starts, state.id.as_deref()), (1, Some("a")));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_jump_back_while_the_next_song_is_ready() {
    let s = Stage::new();
    let a = 60_000;
    s.player.load(local("a", song(1, a)), Duration::ZERO, true);
    s.player.follow(Some(local("b", song(2, 200_000))));
    s.hear(20_000);
    s.until("b is in the ring behind a", |_| s.out.waiting() > 41_000);
    s.player.seek(ms(1000));
    s.player.sync();
    // 30 ms of the old place, then the rest of the song from there on, then the next one from its start.
    s.hear(1323 + 1323 + 100);
    let left = a - (s.player.state().position.as_secs_f64() * RATE as f64).round() as usize;
    is_song(&s.hear(left), 1, a - left);
    is_song(&s.hear(3000), 2, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn after_the_end_it_can_play_again_or_go_on() {
    let s = Stage::new();
    s.player.load(local("a", song(1, 30_000)), Duration::ZERO, true);
    s.hear(30_000);
    s.until("the end", |st| st.ends == 1);
    s.player.play();
    assert_eq!((s.player.state().playing, s.player.state().starts), (true, 2));
    is_song(&s.hear(10_000), 1, 0);
    // Word of the next song comes when everything is decoded.
    s.player.follow(Some(local("a", song(1, 30_000))));
    is_song(&s.hear(20_000), 1, 10_000);
    is_song(&s.hear(10_000), 1, 0);
    assert_eq!((s.player.state().starts, s.player.state().ends), (3, 1));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_jump_after_the_end_waits_for_play() {
    let s = Stage::new();
    s.player.load(local("a", song(1, 80_000)), Duration::ZERO, true);
    s.hear(80_000);
    s.until("the end", |st| st.ends == 1);
    s.player.seek(ms(1000));
    let state = s.until("loaded", |st| !st.loading);
    assert_eq!((state.playing, state.position), (false, ms(1000)));
    s.player.play();
    assert!(s.player.state().playing && s.player.state().position == ms(1000));
}

#[tokio::test(flavor = "multi_thread")]
async fn another_song_while_one_is_loading() {
    let never = Server::start(song(1, 100_000), |_, _| Reply::Silence).await;
    let s = Stage::new();
    s.player.load(from_server("a", &never), Duration::ZERO, true);
    let state = s.until("it was asked for", |_| never.count() > 0);
    assert!(state.loading && state.playing && state.duration == Duration::from_secs(100));
    s.player.load(local("b", song(2, 50_000)), Duration::ZERO, true);
    assert_eq!((s.id().as_str(), s.player.state().starts), ("b", 2));
    is_song(&s.hear(10_000), 2, 0);
    let state = s.player.state();
    assert_eq!((state.failures, state.loading), (0, false));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_song_that_cannot_be_loaded_is_over_at_once() {
    let gone = Server::start(song(1, 100_000), |_, _| Reply::Status(404)).await;
    let s = Stage::new();
    s.player.load(from_server("a", &gone), Duration::ZERO, true);
    let state = s.until("it fails", |st| st.failures == 1);
    assert_eq!((state.starts, state.ends, state.playing, state.loading), (1, 1, false, false));
    assert!(state.error.is_some());
    s.player.load(local("b", song(2, 50_000)), Duration::ZERO, true);
    is_song(&s.hear(1000), 2, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_paused_song_that_fails_is_passed_over_when_it_should_play() {
    let s = Stage::new();
    s.player.load(refused("a"), Duration::ZERO, false);
    s.until("tried", |st| !st.loading);
    s.player.sync();
    assert_eq!((s.player.state().failures, s.player.state().ends), (0, 0));
    s.player.play();
    s.until("it fails", |st| st.failures == 1 && st.ends == 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_next_song_that_fails_fails_in_its_turn() {
    let s = Stage::new();
    s.player.load(local("a", song(1, 60_000)), Duration::ZERO, true);
    s.player.follow(Some(refused("b")));
    is_song(&s.hear(59_999), 1, 0);
    assert_eq!((s.id().as_str(), s.player.state().failures), ("a", 0));
    s.hear(1);
    let state = s.until("it fails", |st| st.failures == 1);
    assert_eq!((state.id.as_deref(), state.starts, state.ends), (Some("b"), 2, 1));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_next_song_that_comes_late_starts_whole() {
    // The test hears faster than any device, so the song has to be really late.
    let slow = Server::start(song(2, 100_000), |_, _| Reply::Slow(500)).await;
    let s = Stage::new();
    s.player.load(local("a", song(1, 30_000)), Duration::ZERO, true);
    s.player.follow(Some(from_server("b", &slow)));
    is_song(&s.hear(30_000), 1, 0);
    let state = s.until("b is due", |st| st.starts == 2);
    assert!(state.loading && state.playing, "{state:?}");
    is_song(&s.hear(20_000), 2, 0);
    assert!(!s.player.state().loading);
}

/// Everything that came is heard, and the next bytes are not there yet. That once overflowed the stack of the decoder.
#[tokio::test(flavor = "multi_thread")]
async fn a_song_that_runs_dry_waits_for_the_connection_and_goes_on() {
    let frames = 60_000;
    let server = Server::start(song(1, frames), |_, _| Reply::Slow(2000)).await;
    let s = Stage::new();
    s.player.load(from_server("a", &server), Duration::ZERO, true);
    let dry = std::cell::Cell::new(0);
    let end = s.until("the end", |state| {
        while s.out.take(&mut [0.0; 1000]) == Fed::Sound {}
        dry.set(dry.get() + usize::from(state.playing && state.position > ms(100) && s.out.waiting() == 0));
        state.ends == 1
    });
    assert!(dry.get() > 10, "the server was too fast for this test");
    assert_eq!((end.failures, end.position), (0, end.duration));
    assert!(s.player.turns() < 2_000, "it woke up {} times", s.player.turns());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_encrypted_song_from_a_server_with_a_cache() {
    let server = Server::start(encrypt(&data("sweep.ogg")), |_, _| Reply::Range).await;
    let dir = tempfile::tempdir().unwrap();
    let (url, store) = (server.url.clone(), cache(&dir));
    let open = Arc::new(move |notify| -> gravify_audio::stream::Later<_> {
        let mut remote = common::remote(vec![format!("{url}/a")]);
        (remote.cipher, remote.cache) = (Some(invented()), store.clone());
        Box::pin(async move { Ok(remote.open(notify, &tokio::runtime::Handle::current()).into()) })
    });
    let one = Request { id: "a".into(), title: None, duration: None, spoken: false, costly: false, open };
    let s = Stage::new();
    s.player.load(one.clone(), Duration::ZERO, true);
    s.player.follow(Some(one));
    assert!(error(&s.hear(FRAMES), 0) < 0.03);
    assert!(error(&s.hear(FRAMES / 2), 0) < 0.03, "the same song once more");
}

#[tokio::test(flavor = "multi_thread")]
async fn paused_means_that_nothing_wakes_up() {
    let s = Stage::new();
    s.player.load(local("a", song(1, 400_000)), Duration::ZERO, true);
    s.player.follow(Some(local("b", song(2, 400_000))));
    s.hear(10_000);
    s.player.pause();
    assert!(!s.player.state().playing);
    s.until("the fade is over", |_| s.out.take(&mut [0.0; 256]) == Fed::Resting);
    s.player.sync();
    let (turns, woken, place) = (s.player.turns(), s.woken.load(Ordering::SeqCst), s.player.state().position);
    std::thread::sleep(ms(1500));
    assert_eq!((s.player.turns(), s.woken.load(Ordering::SeqCst)), (turns, woken));
    assert_eq!(s.player.state().position, place);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_silent_output_runs_by_the_clock() {
    let tokio = tokio::runtime::Handle::current();
    let player = Player::start(tokio, Silent::RATE, 0.5, Silent::start, Arc::new(|| {})).unwrap();
    player.load(local("a", song(1, 400_000)), Duration::ZERO, true);
    while player.state().position.is_zero() {
        std::thread::sleep(ms(1));
    }
    // On a busy PC the thread may come late, but what it missed it takes at once.
    let off = |_| {
        let (began, from) = (Instant::now(), player.state().position);
        std::thread::sleep(ms(700));
        ((player.state().position - from).as_secs_f64() - began.elapsed().as_secs_f64()).abs()
    };
    let turns = player.turns();
    let best = (0..5).map(off).fold(9.0, f64::min);
    assert!(best < 0.02, "{best}");
    let turns = player.turns() - turns;
    assert!(turns < 15, "it wakes up when there is something to do: {turns}");
    let rest = || {
        player.sync();
        let began = Instant::now();
        loop {
            let place = player.state().position;
            std::thread::sleep(ms(150));
            if player.state().position == place {
                return place;
            }
            assert!(began.elapsed() < Duration::from_secs(10), "it does not stop");
        }
    };
    player.pause();
    rest();
    // A jump while it is paused, and again before the output came by.
    player.seek(ms(5000));
    player.seek(ms(2000));
    assert_eq!((rest(), player.state().loading), (ms(2000), false));
    std::thread::sleep(ms(100));
    let turns = player.turns();
    std::thread::sleep(ms(300));
    assert_eq!(player.turns(), turns);
}

fn sine(rate: u32, hz: f64, gain: f64, seconds: f64) -> Vec<u8> {
    let wave = |i: usize| (gain * 32767.0 * (std::f64::consts::TAU * hz * i as f64 / f64::from(rate)).sin()) as i16;
    wav(rate, &(0..(seconds * f64::from(rate)) as usize).flat_map(|i| [wave(i); 2]).collect::<Vec<_>>())
}

fn talk(id: &str, data: Vec<u8>) -> Request {
    Request { spoken: true, ..local(id, data) }
}

/// The amplitude of one tone in the left channel.
fn tone(s: &[f32], hz: f64) -> f64 {
    let (mut a, mut b, n) = (0.0, 0.0, s.len() / 2);
    for (i, f) in s.as_chunks::<2>().0.iter().enumerate() {
        let (sin, cos) = (std::f64::consts::TAU * hz * i as f64 / RATE as f64).sin_cos();
        (a, b) = (a + f64::from(f[0]) * sin, b + f64::from(f[0]) * cos);
    }
    (a * a + b * b).sqrt() * 2.0 / n as f64
}

fn crack(s: &[f32]) -> f32 {
    s.as_chunks::<2>()
        .0
        .iter()
        .collect::<Vec<_>>()
        .windows(3)
        .map(|w| (w[0][0] - 2.0 * w[1][0] + w[2][0]).abs())
        .fold(0.0, f32::max)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_crossfade_overlaps_both_songs() {
    let s = Stage::new();
    s.player.set_sound(Sound { crossfade: Duration::from_secs(2), ..Sound::default() });
    s.load_both(local("a", sine(44100, 500.0, 0.4, 10.0)), local("b", sine(48000, 1500.0, 0.4, 10.0)));
    let second = |s: &[f32], at: f64| {
        let from = (at * RATE as f64) as usize * 2;
        let part = &s[from..from + 4410 * 2];
        (tone(part, 500.0), tone(part, 1500.0))
    };
    let got = s.hear(8 * RATE);
    assert_eq!((s.id().as_str(), s.player.state().starts), ("b", 2), "the next song counts from its first frame on");
    assert!(crack(&got) < 0.005);
    let got = s.hear(3 * RATE);
    for (at, old, new) in [(0.0, 1.0, 0.04), (0.95, 0.707, 0.707), (1.9, 0.04, 1.0), (2.5, 0.0, 1.0)] {
        let (a, b) = second(&got, at);
        assert!((a / 0.4 - old).abs() < 0.02 && (b / 0.4 - new).abs() < 0.02, "{at}: {a} {b}");
    }
    assert!(crack(&got) < 0.02);
    let state = s.player.state();
    assert!((state.position.as_secs_f64() - 3.0).abs() < 0.001, "{state:?}");
    s.hear(7 * RATE - 10);
    assert_eq!(s.player.state().ends, 0);
    s.hear_until("the end comes when b is over", |st| st.ends == 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn short_songs_overlap_only_by_half() {
    let s = Stage::new();
    s.player.set_sound(Sound { crossfade: Duration::from_secs(12), ..Sound::default() });
    s.load_both(local("a", sine(44100, 500.0, 0.4, 10.0)), local("b", sine(44100, 1500.0, 0.4, 3.0)));
    s.hear((8.5 * RATE as f64) as usize - 10);
    assert_eq!(s.id(), "a");
    s.hear(20);
    assert_eq!(s.until("b", |st| st.starts == 2).id.as_deref(), Some("b"));
    s.player.follow(Some(local("c", sine(44100, 500.0, 0.4, 0.2))));
    // One song after the other, and at the end silence.
    s.hear(2 * RATE);
    s.hear_until("the last one", |st| st.starts == 3);
    s.hear_until("the end", |st| st.ends == 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_next_song_can_be_changed_during_a_crossfade() {
    let s = Stage::new();
    s.player.set_sound(Sound { crossfade: Duration::from_secs(1), ..Sound::default() });
    s.load_both(local("a", sine(44100, 500.0, 0.4, 5.0)), local("b", sine(44100, 1500.0, 0.4, 5.0)));
    s.hear(3 * RATE);
    // The ring is only filled up when half of it was heard. b is in it when it reaches past the fourth second.
    let mut heard = 3 * RATE;
    while heard + s.out.waiting() < 4 * RATE + 4000 {
        s.hear(500);
        heard += 500;
        s.player.sync();
    }
    assert!(heard < 4 * RATE - 10_000, "the crossfade is not heard yet");
    s.follow_open(local("c", sine(44100, 3000.0, 0.4, 5.0)));
    let got = s.hear(3 * RATE);
    assert!(crack(&got) < 0.08, "{}", crack(&got));
    assert!(tone(&got, 1500.0) < 0.001, "nothing is left of b");
    assert!((tone(&got[got.len() / 2..], 3000.0) - 0.4).abs() < 0.12);
    assert_eq!((s.id().as_str(), s.player.state().starts), ("c", 2));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_jump_during_a_crossfade_stays_in_the_new_song() {
    let s = Stage::new();
    s.player.set_sound(Sound { crossfade: Duration::from_secs(2), ..Sound::default() });
    s.load_both(local("a", sine(44100, 500.0, 0.4, 5.0)), local("b", sine(44100, 1500.0, 0.4, 10.0)));
    s.hear(4 * RATE);
    assert_eq!(s.id(), "b");
    s.player.seek(ms(4000));
    s.player.sync();
    s.hear(3000);
    let got = s.hear(RATE);
    assert!((tone(&got, 1500.0) - 0.4).abs() < 0.001 && tone(&got, 500.0) < 0.001);
}

#[tokio::test(flavor = "multi_thread")]
async fn without_gapless_there_is_a_pause() {
    let s = Stage::new();
    s.player.set_sound(Sound { gapless: false, ..Sound::default() });
    s.player.load(local("a", song(1, 60_000)), Duration::ZERO, true);
    s.player.follow(Some(local("b", song(2, 60_000))));
    is_song(&s.hear(60_000), 1, 0);
    assert_eq!(s.id(), "a");
    assert!(s.hear(8820).iter().all(|v| *v == 0.0));
    is_song(&s.hear(1000), 2, 0);
    assert_eq!((s.id().as_str(), s.player.state().position.as_millis()), ("b", 22));
}

/// Settings are heard a tenth of a second later, without a crack, and the song goes on where it was.
#[tokio::test(flavor = "multi_thread")]
async fn settings_are_heard_at_once() {
    for rate in [44100, 48000] {
        let s = Stage::new();
        let both = |i: usize| (std::f64::consts::TAU * 1000.0 * i as f64 / f64::from(rate)).sin();
        let data = wav(rate, &(0..rate as usize * 10).flat_map(|i| [(both(i) * 8000.0) as i16, 0]).collect::<Vec<_>>());
        s.player.load(local("a", data), Duration::ZERO, true);
        s.hear(20_000);
        s.until("the ring is full", |_| s.out.waiting() > 30_000);
        let level = |s: &[f32]| tone(s, 1000.0) * 32768.0 / 8000.0;
        let mut all = Vec::new();
        for (sound, want) in [
            (Sound { mono: true, ..Sound::default() }, 0.5),
            (Sound { equalizer: Some([0.0, 0.0, 0.0, 6.0, 0.0, 0.0]), ..Sound::default() }, 1.995),
            (Sound::default(), 1.0),
        ] {
            s.player.set_sound(sound);
            s.player.sync();
            all.extend(s.hear(4410 - 100));
            all.extend(s.hear(1100));
            let got = s.hear(8820);
            assert!((level(&got) - want).abs() < 0.01, "{rate}: {} {want}", level(&got));
            all.extend(got);
        }
        // The curve of this tone is 0.0049, at twice the level 0.0099.
        assert!(crack(&all) < 0.012, "{rate}: {}", crack(&all));
        let state = s.player.state();
        let place = (20_000 + all.len() / 2) as f64 / RATE as f64;
        assert!((state.position.as_secs_f64() - place).abs() < 0.0005, "{state:?} {place}");
        assert_eq!((state.starts, state.loading), (1, false));
    }
}

/// Not a frame is lost or doubled, however often somebody turns a knob.
#[tokio::test(flavor = "multi_thread")]
async fn turning_knobs_moves_nothing() {
    let s = Stage::new();
    s.player.load(local("a", song(1, 200_000)), Duration::ZERO, true);
    s.player.follow(Some(local("b", song(2, 200_000))));
    let mut heard = 0;
    for i in 0..60u64 {
        // These have no effect on what is heard here, but all of it is made again.
        s.player.set_sound(Sound { crossfade: ms(0), gapless: i % 2 == 0, ..Sound::default() });
        if i > 40 {
            s.player.set_sound(Sound::default());
        }
        s.player.sync();
        for frame in s.hear(3307).as_chunks::<2>().0.iter().map(read) {
            let want = if heard < 200_000 { (heard % 30000, 1) } else { ((heard - 200_000) % 30000, 2) };
            assert_eq!(frame, want, "frame {heard} in round {i}");
            heard += 1;
        }
        if heard > 100_000 && i <= 40 {
            s.player.set_sound(Sound::default());
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_podcast_at_another_speed() {
    let s = Stage::new();
    s.player.load(talk("a", sine(48000, 1000.0, 0.4, 30.0)), Duration::ZERO, true);
    s.player.follow(Some(local("b", sine(44100, 500.0, 0.4, 5.0))));
    s.hear(RATE);
    s.until("the ring is full", |_| s.out.waiting() > 30_000);
    s.player.set_speed(2.0);
    s.player.sync();
    let state = s.player.state();
    assert_eq!((state.speed, state.position.as_millis()), (2.0, 1000));
    s.hear(4410 + 1000);
    let got = s.hear(5 * RATE);
    assert!((tone(&got[..RATE], 1000.0) - 0.4).abs() < 0.02, "the pitch stays: {}", tone(&got[..RATE], 1000.0));
    let want = 1.1 + (5.0 + 1000.0 / RATE as f64) * 2.0;
    let state = s.player.state();
    assert!((state.position.as_secs_f64() - want).abs() < 0.01, "{state:?} {want}");
    // The rest takes half its time, and the song behind it has no other speed.
    let left = ((30.0 - want) / 2.0 * RATE as f64) as usize;
    s.hear(left - 200);
    assert_eq!(s.id(), "a");
    s.hear(400);
    let state = s.until("b", |st| st.starts == 2);
    assert_eq!((state.id.as_deref(), state.speed), (Some("b"), 1.0));
    s.hear(RATE);
    assert!((s.player.state().position.as_secs_f64() - 1.0).abs() < 0.01);
}

fn with_loudness(request: Request, loudness: Option<Loudness>, measure: bool) -> Request {
    let open = request.open.clone();
    let open = Arc::new(move |notify| -> gravify_audio::stream::Later<_> {
        let opened = open(notify);
        Box::pin(async move { Ok(Media { loudness, measure, ..opened.await? }) })
    });
    Request { open, ..request }
}

#[tokio::test(flavor = "multi_thread")]
async fn songs_get_equally_loud() {
    let s = Stage::new();
    s.player.set_sound(Sound { normalize: Some(Level::Normal), ..Sound::default() });
    // A sine of this kind has the loudness of its peak level in both channels.
    let loud = Loudness { integrated: -6.0, peak: -6.0 };
    let quiet = sine(44100, 1000.0, 10f64.powf(-20.0 / 20.0), 5.0);
    s.player.load(with_loudness(local("a", sine(44100, 1000.0, 0.501, 5.0)), Some(loud), false), ms(0), true);
    s.player.follow(Some(with_loudness(local("b", quiet), None, true)));
    let want = 10f64.powf(-14.0 / 20.0);
    let got = s.hear(5 * RATE);
    assert!((tone(&got, 1000.0) / want - 1.0).abs() < 0.01, "from the server: {}", tone(&got, 1000.0));
    let got = s.hear(RATE);
    assert_eq!(s.id(), "b");
    assert!((tone(&got, 1000.0) / want - 1.0).abs() < 0.02, "measured: {}", tone(&got, 1000.0));
    s.player.set_sound(Sound::default());
    s.player.sync();
    s.hear(6000);
    assert!((tone(&s.hear(RATE), 1000.0) - 0.1).abs() < 0.001, "off again");
    s.player.set_sound(Sound { normalize: Some(Level::Quiet), ..Sound::default() });
    s.player.sync();
    s.hear(6000);
    assert!((tone(&s.hear(RATE), 1000.0) / 10f64.powf(-19.0 / 20.0) - 1.0).abs() < 0.02);
}

/// Turned on in the middle of a file that nobody has measured yet.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_is_measured_when_it_is_needed() {
    let s = Stage::new();
    s.player.load(with_loudness(local("a", sine(44100, 1000.0, 0.1, 20.0)), None, true), ms(0), true);
    s.hear(5000);
    s.player.set_sound(Sound { normalize: Some(Level::Normal), ..Sound::default() });
    s.until("it was measured", |_| (tone(&s.hear(4410), 1000.0) - 0.1995).abs() < 0.004);
    assert_eq!(s.player.state().starts, 1);
}

/// Whoever looks right after `load` must see the new song, and never an end that belongs to the one before.
#[tokio::test(flavor = "multi_thread")]
async fn the_end_of_the_old_song_does_not_count_for_the_new_one() {
    let s = Stage::new();
    let (out, stop) = (s.out.clone(), Arc::new(AtomicUsize::new(0)));
    let stopped = stop.clone();
    let listener = std::thread::spawn(move || {
        while stopped.load(Ordering::SeqCst) == 0 {
            out.take(&mut [0.0; 128]);
            // Much faster than a device, but the long song must not end by itself.
            std::thread::sleep(Duration::from_micros(50));
        }
    });
    for i in 0..400u64 {
        // This one is over at about the time when the next one is loaded.
        s.player.load(local("short", song(1, 3000)), Duration::ZERO, true);
        std::thread::sleep(Duration::from_micros(i * 37 % 6000));
        let before = s.player.state();
        s.player.load(local("long", song(2, 1_000_000)), Duration::ZERO, i % 2 == 0);
        let first = s.player.state();
        assert_eq!((first.id.as_deref(), first.starts, first.playing), (Some("long"), before.starts + 1, i % 2 == 0));
        // The old one may have ended between both looks, but not after the load.
        assert!(first.ends <= before.ends + 1);
        s.player.sync();
        let later = s.player.state();
        assert_eq!((later.ends, later.starts, later.playing), (first.ends, first.starts, first.playing), "round {i}");
    }
    stop.store(1, Ordering::SeqCst);
    listener.join().unwrap();
}

/// A chord pressed against full scale. In another key its waves meet elsewhere and get higher than that.
#[tokio::test(flavor = "multi_thread")]
async fn another_key_does_not_push_a_loud_song_past_full_scale() {
    let chord = |i: usize| {
        let turn = std::f64::consts::TAU * i as f64 / RATE as f64;
        let sum: f64 = [82.4, 164.8, 247.0, 392.0, 659.0, 988.0].iter().map(|hz| (turn * hz).sin()).sum();
        (sum.clamp(-1.0, 1.0) * 32767.0) as i16
    };
    let samples: Vec<i16> = (0..3 * RATE).flat_map(|i| [chord(i); 2]).collect();
    let s = Stage::new();
    s.player.set_tune(gravify_audio::Tune { semitones: 2, ..gravify_audio::Tune::NEUTRAL });
    s.player.load(local("a", wav(RATE as u32, &samples)), Duration::ZERO, true);
    // To the end: what the last pieces still hold counts as well.
    let heard = s.hear(3 * RATE);
    let peak = |part: &[f32]| part.iter().fold(0.0f32, |a, b| a.max(b.abs()));
    assert!(peak(&heard[6 * RATE - RATE / 5..]) > 0.9, "the end is missing");
    let peak = peak(&heard);
    assert!(peak > 0.9 && peak <= 1.0001, "{peak}");
}

#[tokio::test(flavor = "multi_thread")]
async fn neutral_tune_passes_samples_bit_for_bit() {
    let s = Stage::new();
    s.player.set_tune(gravify_audio::Tune::NEUTRAL);
    s.player.load(local("a", song(1, 30_000)), Duration::ZERO, true);
    is_song(&s.hear(30_000), 1, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn live_key_and_tempo_changes_have_no_clicks_and_keep_song_position() {
    use gravify_audio::{Tune, Tunes};
    let s = Stage::new();
    s.player.load(local("a", sine(RATE as u32, 440.0, 0.4, 12.0)), Duration::ZERO, true);
    s.player.follow(Some(talk("pod", sine(RATE as u32, 600.0, 0.4, 3.0))));

    // Play 1 second at neutral pitch/tempo.
    let before = s.hear(RATE);
    assert!((tone(&before, 440.0) - 0.4).abs() < 0.02);
    s.until("the ring is full", |_| s.out.waiting() > 30_000);

    // Change pitch +5 semitones and tempo 1.25x mid-playback.
    let moved = Tune { semitones: 5, cents: 0, tempo: 1.25, vinyl: false };
    s.player.set_tune(moved);
    s.player.sync();

    // Capture the entire transition window (~0.35 s) and verify no clicks (max sample jump).
    let transition = s.hear(RATE / 3);
    let max_jump = transition
        .as_chunks::<2>()
        .0
        .windows(2)
        .map(|w| (w[1][0] - w[0][0]).abs().max((w[1][1] - w[0][1]).abs()))
        .fold(0.0f32, f32::max);
    // Max slope of a 587 Hz sine at amp 0.4 is 2*pi*587/44100 * 0.4 ~= 0.033; allow margin for blend.
    assert!(max_jump < 0.12, "click detected across live pitch/tempo change: max_jump={max_jump}");

    // Verify shifted pitch (~440 * 2^(5/12) = 587.33 Hz) within 3 cents.
    let after = s.hear(RATE * 2);
    let left: Vec<f32> = after.as_chunks::<2>().0.iter().map(|f| f[0]).collect();
    let ups: Vec<f64> = left
        .windows(2)
        .enumerate()
        .filter(|(_, w)| w[0] < 0.0 && w[1] >= 0.0)
        .map(|(i, w)| i as f64 + f64::from(-w[0] / (w[1] - w[0])))
        .collect();
    let got_hz = (ups.len() - 1) as f64 / (ups[ups.len() - 1] - ups[0]) * RATE as f64;
    let want_hz = 440.0 * 2.0f64.powf(5.0 / 12.0);
    let cents = (1200.0 * (got_hz / want_hz).log2()).abs();
    assert!(cents < 3.0, "live shifted pitch {got_hz:.2} Hz vs {want_hz:.2} Hz ({cents:.2} cents)");

    // Verify reported position is exact song time, not wall time:
    // ~1.1 s at 1.0x + (1/3 + 2.0 - 0.1) s at 1.25x = 1.1 + 2.2333 * 1.25 = 3.892 s.
    let st = s.player.state();
    assert_eq!(st.speed, 1.25);
    let expected_pos = 1.1 + (1.0 / 3.0 + 2.0 - 0.1) * 1.25;
    assert!(
        (st.position.as_secs_f64() - expected_pos).abs() < 0.05,
        "position {} s != expected song time {expected_pos:.3} s",
        st.position.as_secs_f64()
    );

    // Per-song override resets track "a" back to neutral while keeping global default moved.
    let mut tunes = Tunes { default: moved, songs: Default::default() };
    tunes.songs.insert("a".into(), Tune::NEUTRAL);
    s.player.set_tunes(tunes);
    s.player.sync();
    s.hear(RATE / 2);
    let back = s.hear(RATE);
    assert!((tone(&back, 440.0) - 0.4).abs() < 0.02, "returned to original 440 Hz");
    assert_eq!(s.player.state().speed, 1.0);

    // Finish song "a" and confirm the following podcast is unaffected by global music tune.
    // Most of it at once: looks that hear 50 frames each take longer than the song on a computer that sleeps too long.
    let left = s.player.state();
    let left = left.duration.saturating_sub(left.position).as_secs_f64();
    s.hear((left * RATE as f64) as usize - RATE / 4);
    let st = s.hear_until("podcast starts", |st| st.starts == 2);
    assert_eq!((st.id.as_deref(), st.speed), (Some("pod"), 1.0));
    let pod = s.hear(RATE);
    assert!((tone(&pod, 600.0) - 0.4).abs() < 0.02, "podcast pitch untouched");
}

#[tokio::test(flavor = "multi_thread")]
async fn crossfade_and_loudness_stay_right_with_key_and_tempo() {
    use gravify_audio::{Tune, Tunes};
    let s = Stage::new();
    s.player.set_sound(Sound {
        normalize: Some(Level::Normal),
        crossfade: Duration::from_secs(1),
        gapless: true,
        ..Sound::default()
    });
    let loud = Loudness { integrated: -6.0, peak: -6.0 };
    let want_amp = 10f64.powf(-14.0 / 20.0);
    let mut tunes = Tunes::default();
    tunes.songs.insert("a".into(), Tune { semitones: 2, cents: 0, tempo: 1.5, vinyl: false });
    tunes.songs.insert("b".into(), Tune { semitones: -3, cents: 0, tempo: 0.8, vinyl: false });
    s.player.set_tunes(tunes);
    s.load_both(
        with_loudness(local("a", sine(RATE as u32, 440.0, 0.501, 6.0)), Some(loud), false),
        with_loudness(local("b", sine(RATE as u32, 880.0, 0.501, 6.0)), Some(loud), false),
    );
    let part_a = s.hear(RATE * 2);
    let rms_a = (part_a.as_chunks::<2>().0.iter().map(|f| f64::from(f[0]).powi(2)).sum::<f64>()
        / (part_a.len() / 2) as f64)
        .sqrt()
        * std::f64::consts::SQRT_2;
    assert!((rms_a / want_amp - 1.0).abs() < 0.08, "loudness with tune: rms_a={rms_a:.4} want={want_amp:.4}");

    let st = s.hear_until("b starts", |st| st.starts == 2);
    assert_eq!((st.id.as_deref(), st.speed), (Some("b"), 0.8));
    s.hear(RATE + RATE / 2);
    let part_b = s.hear(RATE);
    let want_b = 880.0 * 2.0f64.powf(-3.0 / 12.0);
    let left: Vec<f32> = part_b.as_chunks::<2>().0.iter().map(|f| f[0]).collect();
    let ups: Vec<f64> = left
        .windows(2)
        .enumerate()
        .filter(|(_, w)| w[0] < 0.0 && w[1] >= 0.0)
        .map(|(i, w)| i as f64 + f64::from(-w[0] / (w[1] - w[0])))
        .collect();
    let got_b = (ups.len() - 1) as f64 / (ups[ups.len() - 1] - ups[0]) * RATE as f64;
    let cents = (1200.0 * (got_b / want_b).log2()).abs();
    assert!(cents < 3.0, "song b after crossfade: got {got_b:.2} Hz want {want_b:.2} Hz ({cents:.2} cents)");
}

use std::sync::Mutex;

struct FakeGrowing {
    bytes: Mutex<Vec<u8>>,
    complete: Mutex<bool>,
    error: Mutex<Option<String>>,
    listeners: Mutex<Vec<std::sync::Weak<dyn Fn() + Send + Sync>>>,
}

impl FakeGrowing {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            bytes: Mutex::default(),
            complete: Mutex::new(false),
            error: Mutex::new(None),
            listeners: Mutex::default(),
        })
    }

    fn wake(&self) {
        let mut live = Vec::new();
        self.listeners.lock().unwrap().retain(|w| match w.upgrade() {
            Some(f) => {
                live.push(f);
                true
            }
            None => false,
        });
        for f in live {
            f();
        }
    }

    fn push(&self, chunk: &[u8]) {
        self.bytes.lock().unwrap().extend_from_slice(chunk);
        self.wake();
    }

    fn finish(&self) {
        *self.complete.lock().unwrap() = true;
        self.wake();
    }
}

impl gravify_audio::Growing for FakeGrowing {
    fn read_at(&self, at: u64, buf: &mut [u8]) -> std::io::Result<usize> {
        let bytes = self.bytes.lock().unwrap();
        let avail = bytes.len() as u64;
        if at < avail {
            let from = at as usize;
            let n = (avail - at).min(buf.len() as u64) as usize;
            buf[..n].copy_from_slice(&bytes[from..from + n]);
            return Ok(n);
        }
        drop(bytes);
        if let Some(err) = self.error.lock().unwrap().clone() {
            return Err(std::io::Error::other(err));
        }
        if *self.complete.lock().unwrap() {
            Ok(0)
        } else {
            Err(std::io::ErrorKind::WouldBlock.into())
        }
    }

    fn available(&self) -> u64 {
        self.bytes.lock().unwrap().len() as u64
    }

    fn complete_len(&self) -> Option<u64> {
        if *self.complete.lock().unwrap() {
            Some(self.bytes.lock().unwrap().len() as u64)
        } else {
            None
        }
    }

    fn error(&self) -> Option<String> {
        self.error.lock().unwrap().clone()
    }

    fn subscribe(&self, wake: std::sync::Weak<dyn Fn() + Send + Sync>) {
        if *self.complete.lock().unwrap() || self.error.lock().unwrap().is_some() {
            if let Some(f) = wake.upgrade() {
                f();
            }
            return;
        }
        self.listeners.lock().unwrap().push(wake);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn growing_stream_plays_and_seeks_into_unloaded_bytes_for_ogg_flac_and_mp3() {
    // It starts with 64 KiB, which is most of the small Ogg file.
    for (name, to) in [("sweep.ogg", 16), ("sweep.flac", 12), ("sweep.mp3", 12)] {
        let raw = data(name);
        let first_cut = (raw.len() / 3).max(66_000);
        let growing = FakeGrowing::new();
        growing.push(&raw[..first_cut]);
        let g = growing.clone();
        let req = Request {
            id: name.into(),
            title: None,
            duration: Some(Duration::from_millis(common::FRAMES as u64 * 1000 / 44100)),
            spoken: false,
            costly: false,
            open: Arc::new(move |notify| {
                let g = g.clone();
                Box::pin(async move { Ok(Reader::growing(g, notify).into()) })
            }),
        };
        let s = Stage::new();
        s.player.load(req, ms(0), true);
        // Plays the first half second while only a third of the file has arrived.
        let head = s.hear(RATE / 2);
        let head_err = common::error(&head, 0);
        assert!(head_err < 0.03, "{name} head: err={head_err}");

        // Past what has arrived so far.
        s.player.seek(Duration::from_secs(to));
        s.player.sync();
        s.until("waiting for unloaded bytes", |st| st.loading);

        // Now deliver the rest of the file; seek completes and produces the exact waveform.
        let feeder = {
            let growing = growing.clone();
            let rest = raw[first_cut..].to_vec();
            std::thread::spawn(move || {
                for chunk in rest.chunks(32 * 1024) {
                    growing.push(chunk);
                    std::thread::sleep(Duration::from_millis(5));
                }
                growing.finish();
            })
        };
        let after = s.hear(RATE / 2);
        feeder.join().unwrap();
        // Skip the 30 ms seek fade-in ramp before comparing against the exact sweep waveform.
        let err = common::error(&after[4000..], to as usize * RATE + 2000);
        assert!(err < 0.05, "{name} after seek into unloaded bytes: err={err}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn album_normalization_uses_album_loudness_when_enabled() {
    let s = Stage::new();
    s.player.set_sound(Sound { normalize: Some(Level::Normal), ..Sound::default() });
    let song = Loudness { integrated: -6.0, peak: -6.0 };
    let album = Loudness { integrated: -10.0, peak: -6.0 };
    let base = local("a", sine(44100, 1000.0, 0.501, 10.0));
    let open = base.open.clone();
    let req = Request {
        open: Arc::new(move |notify| {
            let fut = open(notify);
            Box::pin(async move {
                Ok(Media { loudness: Some(song), album_loudness: Some(album), measure: false, ..fut.await? })
            })
        }),
        ..base
    };
    s.player.load(req, ms(0), true);
    // Song mode: -14 - (-6) = -8 dB on 0.501 (-6 dBFS) -> -14 dBFS.
    let got_song = tone(&s.hear(RATE), 1000.0);
    let want_song = 10f64.powf(-14.0 / 20.0);
    assert!((got_song / want_song - 1.0).abs() < 0.02, "song mode: {got_song} vs {want_song}");

    // Album mode: -14 - (-10) = -4 dB on 0.501 (-6 dBFS) -> -10 dBFS.
    s.player.set_album_normalization(true);
    s.player.sync();
    s.hear(6000);
    let got_album = tone(&s.hear(RATE), 1000.0);
    let want_album = 10f64.powf(-10.0 / 20.0);
    assert!((got_album / want_album - 1.0).abs() < 0.02, "album mode: {got_album} vs {want_album}");
}

#[tokio::test(flavor = "multi_thread")]
async fn load_timeout_fails_stalled_playing_track_but_not_paused_or_progressing() {
    let slow_hits = Arc::new(AtomicUsize::new(0));
    let hits = slow_hits.clone();
    let s = Stage::new();
    s.player.set_load_timeout(Some(Duration::from_millis(120)));
    s.player.set_slow_hook(Some(Arc::new(move |_| {
        hits.fetch_add(1, Ordering::SeqCst);
    })));

    // 1. Paused stalled load does not time out.
    let stalled = Request {
        id: "stalled".into(),
        title: None,
        duration: None,
        spoken: false,
        costly: false,
        open: Arc::new(|_| Box::pin(std::future::pending())),
    };
    s.player.load(stalled.clone(), ms(0), false);
    std::thread::sleep(Duration::from_millis(220));
    assert_eq!(s.player.state().failures, 0, "paused stalled load must not time out");

    // 2. Pressing play triggers the load timeout and reports slowness.
    s.player.play();
    let failed = s.until("timed out", |st| st.failures == 1);
    assert_eq!(failed.ends, 1);
    assert!(failed.error.as_deref().is_some_and(|e| e.contains("timed out")));
    assert_eq!(slow_hits.load(Ordering::SeqCst), 1);

    // 3. Steady progress resets the timeout timer.
    let raw = data("sweep.ogg");
    let growing = FakeGrowing::new();
    let g = growing.clone();
    let trickle = Request {
        id: "trickle".into(),
        title: None,
        duration: None,
        spoken: false,
        costly: false,
        open: Arc::new(move |notify| {
            let g = g.clone();
            Box::pin(async move { Ok(Reader::growing(g, notify).into()) })
        }),
    };
    s.player.set_load_timeout(Some(Duration::from_millis(200)));
    s.player.load(trickle, ms(0), true);
    let pusher = {
        let growing = growing.clone();
        std::thread::spawn(move || {
            for chunk in raw.chunks(24 * 1024) {
                growing.push(chunk);
                std::thread::sleep(Duration::from_millis(40));
            }
            growing.finish();
        })
    };
    let audio = s.hear(RATE / 4);
    pusher.join().unwrap();
    assert!(common::error(&audio, 0) < 0.02);
    assert_eq!(s.player.state().failures, 1, "progress kept load alive");
}

#[tokio::test(flavor = "multi_thread")]
async fn position_accounts_for_output_latency() {
    let s = Stage::new();
    s.out.set_latency(ms(200));
    s.player.load(local("a", song(1, RATE * 5)), ms(0), true);
    // While less than latency has been pulled, position stays at 0.
    s.hear(RATE / 10);
    assert_eq!(s.player.state().position, Duration::ZERO);
    // After 1.0 s pulled with 200 ms latency, position is 0.8 s.
    s.hear(RATE - RATE / 10);
    let pos = s.player.state().position.as_secs_f64();
    assert!((pos - 0.8).abs() < 0.01, "got {pos}");
    // Clearing latency (e.g. when stopped) reveals the full consumed position.
    s.out.set_latency(Duration::ZERO);
    let pos = s.player.state().position.as_secs_f64();
    assert!((pos - 1.0).abs() < 0.01, "got {pos}");
    // Seek never reports a position earlier than the seek target.
    s.out.set_latency(ms(300));
    s.player.seek(ms(2000));
    s.player.sync();
    s.hear(RATE / 10);
    let pos = s.player.state().position.as_secs_f64();
    assert!((pos - 2.0).abs() < 0.01, "got {pos}");
    // Spoken speed scales latency together with playback rate.
    s.player.set_speed(2.0);
    s.player.load(talk("pod", song(2, RATE * 10)), ms(0), true);
    s.player.sync();
    s.out.set_latency(ms(100));
    s.hear(RATE);
    let pos = s.player.state().position.as_secs_f64();
    // 1.0 s of output at 2x speed minus 0.1 s latency at 2x speed = 1.8 s.
    assert!((pos - 1.8).abs() < 0.02, "got {pos}");
}

#[tokio::test(flavor = "multi_thread")]
async fn with_latency_the_position_only_moves_as_fast_as_the_sound() {
    let s = Stage::new();
    s.out.set_latency(ms(500));
    s.player.load(talk("pod", song(1, RATE * 10)), ms(0), true);
    let mut last = 0.0;
    let mut step = |speed: f64| {
        s.hear(RATE / 100);
        s.player.sync();
        let now = s.player.state().position.as_secs_f64();
        assert!(now >= last && now - last <= 0.01 * speed + 0.001, "from {last} to {now}");
        last = now;
    };
    (0..100).for_each(|_| step(1.0));
    // The new speed is in the ring soon, but what sounds is still from before it for half a second.
    s.player.set_speed(2.0);
    (0..100).for_each(|_| step(2.0));
    let state = s.player.state();
    assert!(state.speed == 2.0 && state.position > ms(1000), "{state:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn output_receives_song_labels_across_gapless_and_end() {
    use gravify_audio::Output;
    use std::sync::Mutex;

    struct LabelSpy {
        inner: Box<dyn Output>,
        seen: Arc<Mutex<Vec<Option<String>>>>,
    }

    impl Output for LabelSpy {
        fn wake(&self) {
            self.inner.wake();
        }
        fn label(&self, title: Option<&str>) {
            self.seen.lock().unwrap().push(title.map(str::to_owned));
        }
    }

    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut manual = None;
    let spy_seen = seen.clone();
    let player = Player::start(
        tokio::runtime::Handle::current(),
        RATE as u32,
        1.0,
        |feed| {
            let (m, out) = Manual::start(feed);
            manual = Some(m);
            Box::new(LabelSpy { inner: out, seen: spy_seen })
        },
        Arc::new(|| {}),
    )
    .unwrap();
    let out = manual.unwrap();
    let a = Request { title: Some("First Track".into()), ..local("a", song(1, RATE / 2)) };
    let b = Request { title: Some("Second Track".into()), ..local("b", song(2, RATE / 2)) };
    player.load(a, Duration::ZERO, true);
    player.follow(Some(b));

    let drain = |frames: usize| {
        let mut left = frames;
        let mut buf = [0.0; 1024];
        while left > 0 {
            let n = left.min(512);
            if out.waiting() < n {
                std::thread::sleep(Duration::from_millis(1));
                continue;
            }
            out.take(&mut buf[..n * 2]);
            left -= n;
        }
    };
    drain(RATE / 4);
    player.sync();
    assert_eq!(*seen.lock().unwrap(), [Some("First Track".into())]);
    drain(RATE / 2);
    player.sync();
    assert_eq!(*seen.lock().unwrap(), [Some("First Track".into()), Some("Second Track".into())]);
    drain(RATE / 4);
    let began = Instant::now();
    while player.state().ends < 1 && began.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(2));
    }
    player.sync();
    assert_eq!(*seen.lock().unwrap(), [Some("First Track".into()), Some("Second Track".into()), None]);
}

#[tokio::test(flavor = "multi_thread")]
async fn with_latency_the_position_does_not_jump_when_the_tempo_is_dragged() {
    let s = Stage::new();
    s.out.set_latency(ms(500));
    s.player.load(local("a", song(1, RATE * 10)), ms(0), true);
    let mut last = 0.0;
    let mut step = || {
        s.hear(RATE / 100);
        s.player.sync();
        let now = s.player.state().position.as_secs_f64();
        assert!(now >= last && now - last <= 0.01 * 1.6 + 0.001, "from {last} to {now}");
        last = now;
    };
    (0..100).for_each(|_| step());
    // Each of these is in the ring before the one before it is heard.
    for tempo in [1.2, 1.4, 1.6, 1.3] {
        s.player.set_tune(gravify_audio::Tune { tempo, ..gravify_audio::Tune::NEUTRAL });
        (0..12).for_each(|_| step());
    }
    (0..100).for_each(|_| step());
    assert!(last > 1.5, "{last}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_beat_is_told_for_the_place_that_is_heard() {
    const RATE: usize = 48_000;
    let s = Stage::new();
    // A kick twice in a second.
    let kick = |t: f64| ((t * std::f64::consts::TAU * 50.0).sin() * (-t / 0.1).exp() * 26_000.0) as i16;
    let kicks: Vec<i16> = (0..RATE * 24).flat_map(|n| [kick((n % (RATE / 2)) as f64 / RATE as f64); 2]).collect();
    let kicks = wav(RATE as u32, &kicks);
    let beat = s.player.beat();
    let right = |what: &str| {
        let (heard, position) = (beat(None).unwrap(), s.player.state().position.as_secs_f64());
        assert!((heard.place - position).abs() < 1e-6, "{what}: {} and not {position}", heard.place);
        let next = heard.plan.around(heard.place).1.unwrap_or_else(|| panic!("{what}: no nod after {position}"));
        assert!((next.at * 2.0 - (next.at * 2.0).round()).abs() < 0.03 && next.force > 0.3, "{what}: {next:?}");
        heard
    };
    beat(None);
    s.player.load(local("a", kicks.clone()), Duration::ZERO, true);
    s.until("it plays", |s| !s.loading);
    // After a jump he goes on at once only with a beat that he knows.
    s.hear(8 * RATE);
    let first = right("as it is");
    assert_eq!(first.speed, 1.0);
    s.player.set_tune(gravify_pitch::Tune { semitones: 0, cents: 0, tempo: 1.2, vinyl: false });
    s.player.sync();
    s.hear(RATE);
    assert!((right("faster").speed - 1.2).abs() < 1e-3);
    s.player.seek(ms(5320));
    s.player.sync();
    s.hear(RATE);
    right("elsewhere");
    s.player.seek(ms(23_700));
    s.follow_open(local("b", kicks));
    beat(None);
    s.hear_until("the next song", |s| s.starts == 2);
    // It takes a few seconds to be sure of a song that nobody has heard.
    s.hear(5 * RATE);
    assert_ne!(right("the next one").song, first.song);
}

/// The frames at which a kick begins in what was heard.
fn kicks_in(sound: &[f32], rate: usize) -> Vec<f64> {
    let part = rate / 500;
    let loud: Vec<f32> = sound.chunks(part * 2).map(|c| c.iter().fold(0.0, |m: f32, x| m.max(x.abs()))).collect();
    let mut found: Vec<usize> = Vec::new();
    for i in 40..loud.len() {
        let before = loud[i - 40..i - 5].iter().copied().fold(0.0, f32::max);
        if loud[i] > 0.35 && before < 0.2 && found.last().is_none_or(|last| i > last + 100) {
            found.push(i);
        }
    }
    found.iter().map(|i| (i * part) as f64 / rate as f64).collect()
}

/// What is heard decides, not what the player says: his head has to be lowest where the kick is in the output.
#[tokio::test(flavor = "multi_thread")]
async fn his_head_is_lowest_on_the_kicks_that_are_heard_at_every_key_and_tempo() {
    let kick = |t: f64| ((t * std::f64::consts::TAU * 60.0).sin() * (-t / 0.06).exp() * 26_000.0) as i16;
    // 100 kicks in a minute.
    let apart = RATE * 6 / 10;
    let kicks: Vec<i16> = (0..RATE * 24).flat_map(|n| [kick((n % apart) as f64 / RATE as f64); 2]).collect();
    let kicks = wav(RATE as u32, &kicks);
    let ways = [(0, 1.0, false), (0, 0.85, false), (0, 0.96, false), (0, 1.04, false), (0, 1.2, false)];
    let ways = ways.into_iter().chain([(3, 0.85, false), (-4, 1.2, false), (12, 1.0, false), (0, 1.2, true)]);
    for (semitones, tempo, vinyl) in ways {
        let s = Stage::new();
        let beat = s.player.beat();
        beat(None);
        s.player.load(local("a", kicks.clone()), Duration::ZERO, true);
        s.hear(RATE);
        s.player.set_tune(gravify_pitch::Tune { semitones, cents: 0, tempo, vinyl });
        s.player.sync();
        let (mut head, mut sound, mut nods, mut last) = (gravify_beat::Head::default(), vec![], vec![], [0.0f32; 2]);
        for n in 0..1300 {
            let now = n as f64 / 100.0;
            head.hear(beat(None).as_ref(), now);
            let down = head.bow(now).down;
            if last[1] > 0.4 && last[1] > last[0] && down <= last[1] {
                nods.push(now - 0.01);
            }
            last = [last[1], down];
            sound.extend(s.hear(RATE / 100));
        }
        let heard = kicks_in(&sound, RATE);
        let off = |t: f64| heard.iter().map(|k| t - k).min_by(|a, b| a.abs().total_cmp(&b.abs())).unwrap() * 1000.0;
        let away: Vec<f64> = nods.iter().filter(|t| (2.0..12.5).contains(*t)).map(|t| off(*t)).collect();
        let mean = away.iter().sum::<f64>() / away.len() as f64;
        let most = away.iter().fold(0.0f64, |m, a| m.max(a.abs()));
        let what = format!("{semitones:+} at {:.0} %, vinyl {vinyl}", tempo * 100.0);
        println!("{what}: {} kicks, {} nods, {mean:+.0} ms, at most {most:.0}", heard.len(), away.len());
        assert!(
            heard.len() as f64 >= 12.0 * f64::from(tempo) / 0.6 - 2.0 && away.len() >= 7,
            "{what}: {heard:?} {nods:?}"
        );
        assert!(most <= 40.0 && mean.abs() < 20.0, "{what}: {away:?}");
    }
}

/// Nobody looks at the window for a minute, or it is in the tray, and the music goes on. Whoever comes back finds him on the
/// beat: his first nod is due within half a second and one beat. The same after a pause.
#[tokio::test(flavor = "multi_thread")]
async fn he_is_on_the_beat_at_once_when_somebody_looks_again() {
    let kick = |t: f64| ((t * std::f64::consts::TAU * 60.0).sin() * (-t / 0.06).exp() * 26_000.0) as i16;
    // 100 kicks in a minute.
    let apart = RATE * 6 / 10;
    let kicks: Vec<i16> = (0..RATE * 90).flat_map(|n| [kick((n % apart) as f64 / RATE as f64); 2]).collect();
    let kicks = wav(RATE as u32, &kicks);
    let other = kicks.clone();
    let s = Stage::new();
    let beat = s.player.beat();
    beat(None);
    s.player.load(local("a", kicks), Duration::ZERO, true);
    let (mut head, mut now) = (gravify_beat::Head::default(), 0.0);
    // The seconds from now until his first nods, by what comes out of the player, and until one is known.
    let mut look = |seconds: usize| {
        let began_at = Instant::now();
        let (began, mut last, mut nods, mut sound) = (now, [0.0f32; 2], vec![], vec![]);
        let mut known = None;
        for _ in 0..seconds * 100 {
            let heard = beat(None);
            if heard.as_ref().is_some_and(|h| h.plan.around(h.place).1.is_some()) {
                known.get_or_insert(now - began);
            }
            head.hear(heard.as_ref(), now);
            let down = head.bow(now).down;
            if last[1] > 0.4 && last[1] > last[0] && down <= last[1] {
                nods.push(now - began - 0.01);
            }
            last = [last[1], down];
            sound.extend(s.hear(RATE / 100));
            now += 0.01;
            // As fast as in life: the beat of another place is looked for while it is heard.
            std::thread::sleep(
                (began_at + Duration::from_secs_f64(now - began)).saturating_duration_since(Instant::now()),
            );
        }
        now += 60.0;
        (nods, kicks_in(&sound, RATE), known.unwrap_or(99.0))
    };
    let mut check = |what: &str| {
        let (nods, heard, known) = look(4);
        // Later than this the nod would have begun.
        assert!(known < 0.3, "{what}: a nod is known after {known:.2} s");
        let first = nods.first().copied().unwrap_or(99.0);
        assert!(first < 0.5 + 0.6, "{what}: the first of {nods:?}");
        let off = |t: f64| heard.iter().map(|k| (t - k).abs()).fold(f64::MAX, f64::min);
        // The first kick may have begun before.
        let right = nods.iter().filter(|t| **t > 0.1).all(|t| off(*t) < 0.03);
        assert!(nods.len() >= 5 && right, "{what}: {nods:?} to {heard:?}");
    };
    s.hear(RATE * 8);
    check("at first");
    // The test hears faster than anybody else, and he may not have been forgotten by the clock on the wall either.
    std::thread::sleep(ms(3000));
    s.hear(RATE * 60);
    check("a minute later");
    s.player.pause();
    s.player.sync();
    std::thread::sleep(ms(3000));
    s.player.play();
    s.player.sync();
    check("after a pause");
    s.player.seek(ms(40_000));
    s.player.sync();
    check("at another place");
    s.player.seek(ms(85_000));
    s.follow_open(local("b", other));
    // Most of the way in larger steps: waiting for each of the small ones takes a slow computer too long.
    s.hear(RATE * 4);
    s.hear_until("the next song", |s| s.starts == 2);
    check("the next song");
}

#[tokio::test(flavor = "multi_thread")]
async fn whoever_has_heard_the_start_waits_longer_for_the_rest() {
    let growing = FakeGrowing::new();
    growing.push(&data("sweep.flac")[..100_000]);
    let request = Request {
        id: "dry".into(),
        title: None,
        duration: None,
        spoken: false,
        costly: false,
        open: Arc::new(move |notify| {
            let growing = growing.clone();
            Box::pin(async move { Ok(Reader::growing(growing, notify).into()) })
        }),
    };
    let s = Stage::new();
    s.player.set_load_timeout(Some(ms(300)));
    s.player.load(request, ms(0), true);
    s.hear(RATE / 4);
    s.hear_until("the end of what is there", |st| st.loading);
    let dry = Instant::now();
    s.hear_until("timed out", |st| st.failures == 1);
    assert!((ms(600)..ms(3000)).contains(&dry.elapsed()), "{:?}", dry.elapsed());
}
