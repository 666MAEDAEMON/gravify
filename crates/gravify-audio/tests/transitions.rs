//! What happens around a planned transition: tempo, jumps, late songs, other settings. What each kind sounds like is
//! tested in `gravify-engine/tests/own_mix.rs`.

mod common;

use common::{wav, Reply, Server};
use gravify_audio::ring::Fed;
use gravify_audio::stream::Later;
use gravify_audio::transition::{Curve, Effect, Lane, Phrase, Room};
use gravify_audio::{Handover, Manual, Player, Reader, Request, Sound, State, Transition, Tune, Tunes};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::f64::consts::TAU;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const RATE: f64 = 44100.0;
/// Where the overlap starts in both songs, and how long it is.
const LEAVE: f64 = 4.0;
const ENTER: f64 = 1.0;
const LENGTH: f64 = 3.0;

/// Counts what a thread asks of the heap while it watches.
struct Watched;

thread_local! {
    static WATCHES: Cell<Option<usize>> = const { Cell::new(None) };
}

fn note() {
    let _ = WATCHES.try_with(|w| w.set(w.get().map(|n| n + 1)));
}

unsafe impl GlobalAlloc for Watched {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        note();
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        note();
        System.dealloc(p, l)
    }
}

#[global_allocator]
static HEAP: Watched = Watched;

fn secs(s: f64) -> Duration {
    Duration::from_secs_f64(s)
}

fn song(seconds: f64, wave: impl Fn(f64) -> f64) -> Vec<u8> {
    let sample = |i: usize| (wave(i as f64 / RATE) * 32767.0).round() as i16;
    wav(RATE as u32, &(0..(seconds * RATE) as usize).flat_map(|i| [sample(i); 2]).collect::<Vec<_>>())
}

fn tone(hz: f64, seconds: f64) -> Vec<u8> {
    song(seconds, |t| (TAU * hz * t).sin() * 0.3)
}

/// Every sample tells its frame.
fn count(seconds: f64) -> Vec<u8> {
    let samples: Vec<i16> = (0..(seconds * RATE) as usize).flat_map(|i| [(i % 30_000) as i16; 2]).collect();
    wav(RATE as u32, &samples)
}

fn frame_at(s: f64) -> usize {
    (s * RATE).round() as usize % 30_000
}

/// A song in memory, and how often it was opened.
fn local(id: &str, data: Vec<u8>) -> (Request, Arc<AtomicUsize>) {
    let (data, opened): (Arc<[u8]>, _) = (data.into(), Arc::new(AtomicUsize::new(0)));
    let count = opened.clone();
    let open = Arc::new(move |_| -> Later<_> {
        count.fetch_add(1, Ordering::SeqCst);
        let reader = Reader::memory(data.clone());
        Box::pin(async move { Ok(reader.into()) })
    });
    (Request { id: id.into(), title: None, duration: None, spoken: false, costly: false, open }, opened)
}

fn from_server(id: &str, server: &Server) -> Request {
    let url = server.url.clone();
    let open = Arc::new(move |notify| -> Later<_> {
        let remote = common::remote(vec![format!("{url}/a")]);
        Box::pin(async move { Ok(remote.open(notify, &tokio::runtime::Handle::current()).into()) })
    });
    Request { id: id.into(), title: None, duration: Some(secs(12.0)), spoken: false, costly: false, open }
}

/// Both songs at full volume.
fn plan() -> Transition {
    let lane = Lane::default;
    Transition { old: lane(), new: lane(), ..Transition::new(secs(LEAVE), secs(ENTER), secs(LENGTH)) }
}

fn mixed(plan: Transition) -> Handover {
    Handover::Mixed(Arc::new(plan))
}

struct Stage {
    player: Player,
    out: Manual,
}

impl Stage {
    fn new() -> Self {
        let mut out = None;
        let output = |feed| {
            let (manual, output) = Manual::start(feed);
            out = Some(manual);
            output
        };
        let player =
            Player::start(tokio::runtime::Handle::current(), RATE as u32, 1.0, output, Arc::new(|| {})).unwrap();
        Self { player, out: out.unwrap() }
    }

    /// Two songs, both open before anything is heard.
    fn begin(old: Vec<u8>, new: Vec<u8>, plan: Transition) -> Self {
        let s = Self::new();
        s.player.load(local("a", old).0, Duration::ZERO, true);
        s.follow(local("b", new).0, mixed(plan));
        s
    }

    fn follow(&self, next: Request, how: Handover) {
        self.player.follow_with(Some(next), how);
        self.settle();
    }

    /// For a next song that does not open by itself.
    fn follow_late(&self, next: Request, how: Handover) {
        self.player.follow_with(Some(next), how);
        self.player.sync();
    }

    /// The next song is open by then.
    fn settle(&self) {
        let (open, began) = (self.player.next_is_open(), Instant::now());
        for _ in 0..3 {
            std::thread::sleep(Duration::from_millis(15));
            self.player.sync();
        }
        while !open() {
            assert!(began.elapsed() < Duration::from_secs(20), "the next song is not opened");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn hear(&self, seconds: f64) -> Vec<f32> {
        let mut all = vec![0.0; (seconds * RATE).round() as usize * 2];
        for block in all.chunks_mut(800) {
            let began = Instant::now();
            while self.out.waiting() < block.len() / 2 {
                assert!(began.elapsed() < Duration::from_secs(20), "no sound: {:?}", self.player.state());
                std::thread::sleep(Duration::from_millis(1));
            }
            assert_eq!(self.out.take(block), Fed::Sound);
        }
        all
    }

    fn state(&self) -> State {
        self.player.sync();
        self.player.state()
    }

    /// The shown song, how many were started, and the place in it.
    fn shows(&self, id: &str, starts: u64, at: f64) {
        let s = self.state();
        assert_eq!((s.id.as_deref(), s.starts, s.failures), (Some(id), starts, 0), "{s:?}");
        assert!((s.position.as_secs_f64() - at).abs() < 0.002, "{:?}, not {at}", s.position);
    }
}

fn frames(sound: &[f32], at: f64) -> usize {
    (sound[(at * RATE).round() as usize * 2] * 32768.0).round() as usize
}

/// The amplitude of a tone in this part of the sound.
fn level(sound: &[f32], from: f64, to: f64, hz: f64) -> f64 {
    let part = &sound.as_chunks::<2>().0[(from * RATE) as usize..(to * RATE) as usize];
    let (a, b) = part.iter().enumerate().fold((0.0, 0.0), |(a, b), (i, f)| {
        let (sin, cos) = (TAU * hz * i as f64 / RATE).sin_cos();
        (a + f64::from(f[0]) * sin, b + f64::from(f[0]) * cos)
    });
    (a * a + b * b).sqrt() * 2.0 / part.len() as f64
}

fn step(sound: &[f32]) -> f32 {
    sound.windows(3).map(|w| (w[2] - w[0]).abs()).fold(0.0, f32::max)
}

/// How often it goes up through zero in a second.
fn pitch(sound: &[f32]) -> f64 {
    let left: Vec<f64> = sound.as_chunks::<2>().0.iter().map(|f| f64::from(f[0])).collect();
    let up: Vec<f64> = left
        .windows(2)
        .enumerate()
        .filter(|(_, w)| w[0] < 0.0 && w[1] >= 0.0)
        .map(|(i, w)| i as f64 - w[0] / (w[1] - w[0]))
        .collect();
    (up.len() - 1) as f64 * RATE / (up[up.len() - 1] - up[0])
}

#[tokio::test(flavor = "multi_thread")]
async fn the_new_song_comes_in_at_its_frame_and_counts_from_then_on() {
    let s = Stage::begin(song(9.0, |_| 0.0), count(12.0), plan());
    s.hear(LEAVE - 0.01);
    s.shows("a", 1, LEAVE - 0.01);
    assert!(s.hear(0.01).iter().all(|v| *v == 0.0));
    s.shows("b", 2, ENTER);
    let got = s.hear(LENGTH + 1.0);
    s.shows("b", 2, ENTER + LENGTH + 1.0);
    // The volume needs a hundredth of a second to rise.
    for at in [0.02, 1.0, LENGTH - 0.01, LENGTH + 0.9] {
        assert_eq!(frames(&got, at), frame_at(ENTER + at), "at {at}");
    }
    s.hear(12.0 - ENTER - LENGTH - 1.0 - 0.01);
    assert_eq!(s.state().ends, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_tempo_glides_back_and_the_pitch_stays() {
    const PACE: f64 = 1.05;
    // A tone for the pitch, and a mark at a known place of the song after the glide.
    let s = Stage::begin(song(9.0, |_| 0.0), tone(1000.0, 20.0), Transition { pace: Some(PACE), ..plan() });
    s.hear(LEAVE);
    let overlap = s.hear(LENGTH - 0.01);
    assert!((f64::from(s.state().speed) - PACE).abs() < 1e-6);
    s.hear(0.01);
    s.shows("b", 2, ENTER + LENGTH * PACE);
    let glide = s.hear(5.0);
    s.shows("b", 2, ENTER + LENGTH * PACE + 5.0 * (1.0 + PACE) / 2.0);
    let after = s.hear(1.0);
    assert_eq!(s.state().speed, 1.0);
    for part in [&overlap[8820..], &glide, &after] {
        for second in part.as_chunks::<44100>().0 {
            let cents = 1200.0 * (pitch(second) / 1000.0).log2();
            assert!(cents.abs() < 3.0, "{cents} cents off");
        }
    }
    assert!(step(&glide) < 0.05 && step(&after) < 0.05);
}

/// At its own tempo again the samples are those of the file, so nothing works on them any more.
#[tokio::test(flavor = "multi_thread")]
async fn after_the_glide_the_song_is_as_it_was_recorded() {
    let s = Stage::begin(song(9.0, |_| 0.0), count(20.0), Transition { pace: Some(0.97), ..plan() });
    s.hear(LEAVE + LENGTH + 4.0);
    s.settle();
    s.hear(1.0);
    let (at, got) = (s.state().position.as_secs_f64(), s.hear(0.5));
    let numbers: Vec<usize> = got.as_chunks::<2>().0.iter().map(|f| (f[0] * 32768.0).round() as usize).collect();
    let holes: Vec<_> = numbers.windows(2).enumerate().filter(|(_, w)| w[1] != (w[0] + 1) % 30_000).take(5).collect();
    assert!(holes.is_empty(), "{holes:?}");
    assert!(numbers[0].abs_diff(frame_at(at)) < 100, "{} at {at}", numbers[0]);
}

#[tokio::test(flavor = "multi_thread")]
async fn two_beats_stay_together() {
    // A beat every half second against one that is 4 % slower. Both begin with a beat.
    let clicks = |every: f64| {
        move |t: f64| {
            let t = (t + 1e-9) % every;
            if t < 0.01 {
                (TAU * 1000.0 * t).sin() * 0.8
            } else {
                0.0
            }
        }
    };
    let s = Stage::new();
    let enter = 0.52 * 2.0;
    let plan = Transition { enter: secs(enter), pace: Some(1.04), ..plan() };
    s.player.load(local("a", song(9.0, |_| 0.0)).0, Duration::ZERO, true);
    s.follow(local("b", song(12.0, clicks(0.52))).0, mixed(plan));
    s.hear(LEAVE);
    let got = s.hear(LENGTH);
    for beat in 1..6 {
        let near = |from: f64, to: f64| {
            let part = &got[(from * RATE) as usize * 2..(to * RATE) as usize * 2];
            part.iter().position(|v| v.abs() > 0.2).map(|i| from + (i / 2) as f64 / RATE)
        };
        let want = f64::from(beat) * 0.5;
        let got = near(want - 0.1, want + 0.1).expect("a beat");
        assert!((got - want).abs() < 0.015, "beat {beat} at {got}, not {want}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pause_in_the_middle_changes_nothing() {
    let s = Stage::begin(tone(500.0, 9.0), tone(1500.0, 12.0), plan());
    s.hear(LEAVE + 1.0);
    s.player.pause();
    s.player.sync();
    let mut rest = vec![0.0; 8000];
    s.out.take(&mut rest);
    let held = s.state();
    assert!(!held.playing && held.id.as_deref() == Some("b"));
    for _ in 0..5 {
        assert!(s.out.take(&mut rest) != Fed::Sound);
    }
    assert_eq!(s.state().position, held.position);
    s.player.play();
    s.player.sync();
    let left = ENTER + LENGTH - held.position.as_secs_f64();
    let got = s.hear(left + 0.5);
    let (old, new) = (level(&got, 0.1, left - 0.1, 500.0), level(&got, 0.1, left - 0.1, 1500.0));
    assert!((old - 0.3).abs() < 0.005 && (new - 0.3).abs() < 0.005, "both go on: {old} {new}");
    assert!(level(&got, left + 0.05, left + 0.45, 500.0) < 0.001, "and the old one ends in its place");
    s.shows("b", 2, ENTER + LENGTH + 0.5);
}

/// The new song is in the ring but was not heard.
#[tokio::test(flavor = "multi_thread")]
async fn a_jump_in_the_old_song_takes_the_new_one_back() {
    let (b, opened) = local("b", count(12.0));
    let s = Stage::new();
    s.player.load(local("a", song(9.0, |_| 0.0)).0, Duration::ZERO, true);
    s.follow(b, mixed(plan()));
    s.hear(LEAVE - 0.3);
    s.settle();
    s.player.seek(secs(LEAVE - 1.0));
    s.player.sync();
    s.shows("a", 1, LEAVE - 1.0);
    // The jump fades out what was heard before.
    let fade = s.hear(1.0 + 0.5);
    assert_eq!(s.state().starts, 2);
    let place = s.state().position.as_secs_f64();
    let last = frames(&fade, 1.5 - 1.0 / RATE);
    assert!(last.abs_diff(frame_at(place)) <= 2, "{last} at {place}");
    assert_eq!(opened.load(Ordering::SeqCst), 1, "it was asked for once");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_jump_into_the_overlap_brings_the_new_song_to_its_place() {
    let s = Stage::begin(song(9.0, |_| 0.0), count(12.0), plan());
    s.hear(1.0);
    s.player.seek(secs(LEAVE + 1.0));
    s.settle();
    s.hear(0.5);
    let state = s.state();
    assert_eq!((state.id.as_deref(), state.starts), (Some("b"), 2));
    let at = state.position.as_secs_f64();
    assert!((ENTER + 1.44..ENTER + 1.52).contains(&at), "{at}");
    let got = s.hear(LENGTH);
    assert_eq!(frames(&got, 0.0), frame_at(at));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_jump_behind_the_overlap_goes_on_as_the_settings_say() {
    let s = Stage::begin(count(9.0), count(12.0), plan());
    s.hear(1.0);
    s.player.seek(secs(LEAVE + LENGTH - 0.1));
    s.settle();
    s.hear(0.5);
    assert_eq!(s.state().starts, 1);
    let left = 9.0 - s.state().position.as_secs_f64();
    let got = s.hear(left + 1.0);
    s.shows("b", 2, 1.0);
    assert_eq!(frames(&got, left + 0.5), frame_at(0.5), "from its start, without a gap");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_jump_in_the_new_song_ends_the_overlap() {
    let old = tone(500.0, 9.0);
    let s = Stage::begin(old, tone(1500.0, 20.0), Transition { pace: Some(1.05), ..plan() });
    s.hear(LEAVE + 1.0);
    // Commands are for the song that was shown when somebody looked last.
    assert_eq!(s.state().starts, 2);
    s.player.seek(secs(8.0));
    s.player.sync();
    s.hear(0.1);
    let got = s.hear(1.0);
    let (old, new) = (level(&got, 0.0, 1.0, 500.0), level(&got, 0.0, 1.0, 1500.0));
    assert!(old < 0.001 && (new - 0.3).abs() < 0.002, "{old} {new}");
    let state = s.state();
    assert_eq!((state.starts, state.speed), (2, 1.0));
    assert!((state.position.as_secs_f64() - 9.1).abs() < 0.04, "{:?}", state.position);
}

#[tokio::test(flavor = "multi_thread")]
async fn another_next_song_before_the_overlap_is_heard() {
    let s = Stage::begin(tone(500.0, 9.0), tone(1500.0, 12.0), plan());
    let before = s.hear(LEAVE - 0.4);
    s.settle();
    s.follow(local("c", tone(3000.0, 12.0)).0, Handover::Usual);
    let got = s.hear(9.0 - LEAVE + 0.4);
    assert!(step(&before) < 0.03 && step(&got) < 0.03, "{}", step(&got));
    assert!(level(&got, 0.0, 5.0, 1500.0) < 1e-3, "nothing of b");
    assert!((level(&got, 0.0, 5.0, 500.0) - 0.3).abs() < 0.002, "a goes on to its end");
    s.hear(0.5);
    s.shows("c", 2, 0.5);
}

#[tokio::test(flavor = "multi_thread")]
async fn another_plan_for_the_same_songs_needs_no_other_file() {
    let (b, opened) = local("b", count(12.0));
    let s = Stage::new();
    s.player.load(local("a", song(9.0, |_| 0.0)).0, Duration::ZERO, true);
    s.follow(b.clone(), mixed(plan()));
    s.hear(LEAVE - 0.4);
    s.settle();
    s.follow(b.clone(), mixed(Transition { leave: secs(LEAVE + 1.0), enter: secs(2.0), ..plan() }));
    assert!(s.hear(1.39).iter().all(|v| v.abs() < 1e-6), "not yet");
    assert_eq!(s.state().starts, 1);
    let got = s.hear(1.01);
    assert_eq!(frames(&got, 0.51), frame_at(2.5));
    s.shows("b", 2, 3.0);
    // For somebody who is late, and for the song that is heard already, nothing changes.
    s.follow(local("c", tone(900.0, 5.0)).0, Handover::Usual);
    assert_eq!(frames(&s.hear(0.5), 0.2), frame_at(3.2));
    assert_eq!(opened.load(Ordering::SeqCst), 1);
}

/// The player works more than a second ahead, and only one change can be on its way. Without a gap the second overlap waits
/// until the end of the first one is heard, for 0.15 s at most. It comes in sooner if the player sleeps with a full ring
/// while that end is heard. In both cases the new song is where it would be by then.
#[tokio::test(flavor = "multi_thread")]
async fn an_overlap_right_after_another_one_comes_in_time() {
    // After a stop at 5.6 s the ring is full up to 7.09 s, behind the end at 7 s and before the limit at 7.15 s.
    for (gap, stop, most) in [(0.5, 1.0, 0.0), (0.0, 1.0, 0.15), (0.0, 1.5, 0.15)] {
        let s = Stage::begin(song(9.0, |_| 0.0), song(12.0, |_| 0.0), plan());
        s.hear(LEAVE + 0.1);
        assert_eq!(s.state().starts, 2);
        let next = Transition { leave: secs(ENTER + LENGTH + gap), enter: secs(2.0), length: secs(1.0), ..plan() };
        s.follow(local("c", count(12.0)).0, mixed(next));
        s.hear(stop);
        s.shows("b", 2, ENTER + 0.1 + stop);
        // Nobody asks the player anything from here on, as that would wake it.
        std::thread::sleep(Duration::from_millis(30));
        let left = LENGTH + gap - 0.1 - stop;
        let got = s.hear(left + 0.5);
        let first = got.iter().position(|v| v.abs() >= 1e-6).expect("the new song is not heard") / 2;
        let late = first as f64 / RATE - left;
        assert!((-0.0001..most + 0.0001).contains(&late), "{late} s late with a gap of {gap}: {:?}", s.state());
        for at in [0.2, 0.49] {
            assert_eq!(frames(&got, left + at), frame_at(2.0 + at), "{at} s with a gap of {gap}");
        }
        s.shows("c", 3, 2.5);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn another_song_in_the_middle_silences_both() {
    let s = Stage::begin(tone(500.0, 9.0), tone(1500.0, 12.0), plan());
    s.hear(LEAVE + 1.0);
    assert_eq!(s.state().starts, 2);
    s.player.load(local("c", tone(3000.0, 5.0)).0, Duration::ZERO, true);
    s.settle();
    s.hear(0.05);
    let got = s.hear(1.0);
    assert!(level(&got, 0.0, 1.0, 500.0) < 1e-3 && level(&got, 0.0, 1.0, 1500.0) < 1e-3);
    let state = s.state();
    assert_eq!((state.id.as_deref(), state.starts), (Some("c"), 3));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_late_song_comes_in_where_it_would_be() {
    // The reading of the start is held up by the test, not by a clock.
    let gate = Arc::new(tokio::sync::Semaphore::new(0));
    let (b, _) = local("b", count(12.0));
    let (open, wait) = (b.open.clone(), gate.clone());
    let open = Arc::new(move |notify| -> Later<_> {
        let (open, wait) = (open(notify), wait.clone());
        Box::pin(async move {
            let _ = wait.acquire().await;
            open.await
        })
    });
    let s = Stage::new();
    s.player.load(local("a", song(9.0, |_| 0.0)).0, Duration::ZERO, true);
    s.follow_late(Request { open, ..b }, mixed(plan()));
    s.hear(LEAVE + 0.2);
    assert_eq!(s.state().starts, 1, "a plays on");
    gate.add_permits(1);
    s.settle();
    s.hear(2.3);
    let state = s.state();
    assert_eq!((state.id.as_deref(), state.starts), (Some("b"), 2));
    s.shows("b", 2, ENTER + 2.5);
    assert_eq!(frames(&s.hear(0.1), 0.0), frame_at(ENTER + 2.5));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_song_that_never_comes_in_time_or_fails_stops_nothing() {
    let gate = Arc::new(tokio::sync::Semaphore::new(0));
    let (b, _) = local("b", count(12.0));
    let (open, wait) = (b.open.clone(), gate.clone());
    let late = Arc::new(move |notify| -> Later<_> {
        let (open, wait) = (open(notify), wait.clone());
        Box::pin(async move {
            let _ = wait.acquire().await;
            open.await
        })
    });
    let s = Stage::new();
    s.player.load(local("a", count(9.0)).0, Duration::ZERO, true);
    s.follow_late(Request { open: late, ..b.clone() }, mixed(plan()));
    s.hear(LEAVE + LENGTH);
    gate.add_permits(1);
    s.settle();
    let got = s.hear(3.0);
    s.shows("b", 2, 1.0);
    assert_eq!((frames(&got, 1.9), frames(&got, 2.5)), (frame_at(8.9), frame_at(0.5)));

    let s = Stage::new();
    s.player.load(local("a", count(9.0)).0, Duration::ZERO, true);
    s.follow_late(Request { open: Arc::new(|_| Box::pin(async { Err("no".into()) })), ..b }, mixed(plan()));
    let got = s.hear(9.0);
    assert_eq!(frames(&got, 8.9), frame_at(8.9), "a is heard to its end");
    let began = Instant::now();
    while s.state().failures == 0 {
        s.out.take(&mut [0.0; 200]);
        assert!(began.elapsed() < Duration::from_secs(10));
    }
    let state = s.state();
    assert_eq!((state.id.as_deref(), state.starts, state.ends), (Some("b"), 2, 1), "as without a transition");
}

/// The start of the overlap in the next song has not arrived when the file is opened.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_that_still_arrives_is_read_from_the_place_where_it_enters() {
    let server = Server::start(count(12.0), |_, _| Reply::Slow(16_000)).await;
    let s = Stage::new();
    s.player.load(local("a", song(9.0, |_| 0.0)).0, Duration::ZERO, true);
    let enter = Transition { enter: secs(7.0), ..plan() };
    s.follow(from_server("b", &server), mixed(enter));
    // The test hears faster than anybody else.
    s.hear(1.0);
    std::thread::sleep(Duration::from_millis(400));
    s.hear(LEAVE - 1.0);
    let got = s.hear(1.0);
    s.shows("b", 2, 8.0);
    assert_eq!(frames(&got, 0.5), frame_at(7.5));
}

#[tokio::test(flavor = "multi_thread")]
async fn places_that_make_no_sense_are_left_out() {
    let nonsense = [
        Transition { leave: secs(20.0), ..plan() },
        Transition { enter: secs(20.0), ..plan() },
        Transition { length: Duration::ZERO, ..plan() },
        Transition { leave: secs(8.98), ..plan() },
    ];
    for plan in nonsense {
        let s = Stage::begin(count(9.0), count(12.0), plan.clone());
        let got = s.hear(10.0);
        assert_eq!((frames(&got, 8.99), frames(&got, 9.5)), (frame_at(8.99), frame_at(0.5)), "{plan:?}");
        s.shows("b", 2, 1.0);
    }
    // A wild effect, phrase or tempo is left out, and the rest is done.
    let wild = Transition {
        pace: Some(3.0),
        effect: Some(Effect {
            room: Room::Echo { every: secs(90.0), again: 2.0 },
            level: f32::NAN,
            send: Curve::flat(1.0),
            rings: true,
        }),
        phrase: Some(Phrase { every: Duration::ZERO, halves: true }),
        ..plan()
    };
    let s = Stage::begin(song(9.0, |_| 0.0), count(12.0), wild);
    s.hear(LEAVE + 1.0);
    s.shows("b", 2, ENTER + 1.0);
    // One that is too long ends with the shorter song.
    let s = Stage::begin(tone(500.0, 9.0), tone(1500.0, 6.0), Transition { length: secs(100.0), ..plan() });
    s.hear(LEAVE + 4.9);
    assert_eq!((s.state().starts, s.state().ends), (2, 0));
}

#[tokio::test(flavor = "multi_thread")]
async fn without_an_overlap_whatever_the_settings_say() {
    let s = Stage::new();
    s.player.set_sound(Sound { crossfade: secs(3.0), ..Sound::default() });
    s.player.load(local("a", count(9.0)).0, Duration::ZERO, true);
    s.follow(local("b", count(12.0)).0, Handover::Direct);
    let got = s.hear(10.0);
    assert_eq!((frames(&got, 8.99), frames(&got, 9.01)), (frame_at(8.99), frame_at(0.01)));
}

#[tokio::test(flavor = "multi_thread")]
async fn after_the_last_song_it_is_over_once() {
    let ringing = Effect { room: Room::Reverb, level: 0.5, send: Curve::flat(1.0), rings: true };
    let s = Stage::begin(tone(500.0, 9.0), tone(1500.0, 4.5), Transition { effect: Some(ringing), ..plan() });
    s.player.sync();
    s.hear(LEAVE + 3.4);
    let began = Instant::now();
    while s.state().ends == 0 {
        s.out.take(&mut [0.0; 200]);
        assert!(began.elapsed() < Duration::from_secs(10), "{:?}", s.state());
    }
    let state = s.state();
    assert_eq!((state.starts, state.ends, state.failures, state.position), (2, 1, 0, secs(4.5)));
}

/// Equalizer, volume, key and tempo in the middle of it all: nothing clicks, and everybody stays in their place.
#[tokio::test(flavor = "multi_thread")]
async fn settings_in_the_middle_move_nothing() {
    let echo =
        Effect { room: Room::Echo { every: secs(0.25), again: 0.4 }, level: 0.5, send: Curve::flat(1.0), rings: true };
    let s = Stage::begin(tone(500.0, 9.0), tone(1500.0, 20.0), Transition { effect: Some(echo), ..plan() });
    s.hear(LEAVE + 0.5);
    let tune = |semitones, tempo| Tune { semitones, tempo, ..Tune::NEUTRAL };
    s.player.set_sound(Sound { equalizer: Some([3.0, 0.0, 0.0, 0.0, 0.0, 0.0]), ..Sound::default() });
    s.player.sync();
    let mut got = s.hear(0.5);
    s.shows("b", 2, ENTER + 1.0);
    s.player.set_tunes(Tunes { default: tune(2, 1.0), ..Tunes::default() });
    s.player.sync();
    got.extend(s.hear(0.5));
    s.shows("b", 2, ENTER + 1.5);
    let up = 2f64.powf(2.0 / 12.0);
    let (old, new) = (level(&got, 0.7, 1.0, 500.0 * up), level(&got, 0.7, 1.0, 1500.0 * up));
    assert!(new > 0.27 && old > 0.2, "both are two semitones higher: {old} {new}");
    // From now on all of it is a quarter faster, and the overlap with it.
    s.player.set_tunes(Tunes { default: tune(0, 1.25), ..Tunes::default() });
    s.player.sync();
    got.extend(s.hear(0.5));
    let place = s.state().position.as_secs_f64();
    assert!((place - (ENTER + 1.5 + 0.1 + 0.4 * 1.25)).abs() < 0.02, "{place}");
    assert!(step(&got) < 0.12, "{}", step(&got));
    let left = (ENTER + LENGTH - place) / 1.25;
    let rest = s.hear(left + 2.0);
    assert!(level(&rest, left - 0.4, left - 0.1, 500.0) > 0.2);
    assert!(level(&rest, left + 1.6, left + 1.9, 500.0) < 0.002, "the echo has faded");
    let at = s.state().position.as_secs_f64();
    assert!((at - (place + (left + 2.0) * 1.25)).abs() < 0.005, "{at}");
}

/// The volume is not part of what is made ahead.
#[tokio::test(flavor = "multi_thread")]
async fn the_volume_is_heard_at_once() {
    let s = Stage::begin(tone(500.0, 9.0), tone(1500.0, 12.0), plan());
    s.hear(LEAVE + 1.0);
    s.player.set_volume(0.5);
    s.hear(0.06);
    let got = s.hear(0.5);
    for hz in [500.0, 1500.0] {
        assert!((level(&got, 0.0, 0.5, hz) - 0.15).abs() < 0.002);
    }
}

/// To the player another device is another time from the ring to the ear. The sound goes on, and the place waits for it.
#[tokio::test(flavor = "multi_thread")]
async fn another_device_in_the_middle_never_takes_the_place_back() {
    const PACE: f64 = 1.05;
    let s = Stage::begin(song(9.0, |_| 0.0), count(20.0), Transition { pace: Some(PACE), ..plan() });
    s.hear(LEAVE + 0.1);
    s.shows("b", 2, ENTER + 0.1 * PACE);
    s.out.set_latency(secs(0.3));
    let mut last = 0.0;
    for _ in 0..(LENGTH as usize + 5) * 20 {
        s.hear(0.05);
        let state = s.state();
        let at = state.position.as_secs_f64();
        assert!(state.id.as_deref() == Some("b") && state.starts == 2 && at >= last, "{at} after {last}");
        last = at;
    }
    // 0.3 s ago, at its own tempo again.
    let taken = ENTER + LENGTH * PACE + 5.0 * (1.0 + PACE) / 2.0 + 0.1;
    assert!((last - (taken - 0.3)).abs() < 0.03, "{last}, taken {taken}");
}

/// Settings change while an echo is heard: it goes on from the same sound.
#[tokio::test(flavor = "multi_thread")]
async fn an_echo_outlives_a_change_of_settings() {
    let beep = |t: f64| if (LEAVE + 2.8..LEAVE + 2.82).contains(&t) { (TAU * 1000.0 * t).sin() * 0.8 } else { 0.0 };
    let (every, again) = (secs(0.5), 0.6);
    let echo = Effect { room: Room::Echo { every, again }, level: 0.5, send: Curve::flat(1.0), rings: true };
    let peaks = |change: bool| {
        let s = Stage::begin(song(9.0, beep), song(12.0, |_| 0.0), Transition { effect: Some(echo.clone()), ..plan() });
        s.hear(LEAVE + LENGTH + 0.2);
        if change {
            s.player.set_sound(Sound { equalizer: Some([0.0, 0.0, 0.0, 0.0, 0.0, 0.1]), ..Sound::default() });
            s.player.sync();
        }
        let got = s.hear(1.5);
        [0.1, 0.6, 1.1].map(|at| level(&got, at, at + 0.02, 1000.0))
    };
    let (plain, changed) = (peaks(false), peaks(true));
    for (a, b) in plain.into_iter().zip(changed) {
        assert!(a > 0.05 && (a / b - 1.0).abs() < 0.03, "{plain:?} {changed:?}");
    }
}

/// The thread of the output only copies, also while two songs are mixed.
#[tokio::test(flavor = "multi_thread")]
async fn the_output_never_asks_the_heap_for_anything() {
    let ringing = Effect { room: Room::Reverb, level: 0.5, send: Curve::flat(1.0), rings: true };
    let phrase = Some(Phrase { every: secs(0.5), halves: true });
    let s = Stage::begin(
        tone(500.0, 9.0),
        tone(1500.0, 20.0),
        Transition { effect: Some(ringing), phrase, pace: Some(1.03), ..plan() },
    );
    let mut block = [0.0; 882];
    for _ in 0..(LEAVE + LENGTH + 5.0) as usize * 100 {
        while s.out.waiting() < 441 {
            std::thread::sleep(Duration::from_millis(1));
        }
        WATCHES.set(Some(0));
        s.out.take(&mut block);
        assert_eq!(WATCHES.take(), Some(0));
    }
    assert_eq!(s.state().starts, 2);
}

/// The largest difference between two sounds, and where the first one is that can be heard.
fn apart(a: &[f32], b: &[f32]) -> (f32, Option<f64>) {
    assert_eq!(a.len(), b.len());
    let far = |(a, b): (&f32, &f32)| (a - b).abs();
    let first = a.iter().zip(b).position(|p| far(p) > 1e-3).map(|i| (i / 2) as f64 / RATE);
    (a.iter().zip(b).map(far).fold(0.0, f32::max), first)
}

/// Plays `a` and then `b`, and at these moments changes something that is not heard, so that the ring is made again.
fn heard_with(changes: &[f64], old: &[u8], new: &[u8], how: Handover, crossfade: f64, seconds: f64) -> Vec<f32> {
    let s = Stage::new();
    let sound = |more: usize| Sound { crossfade: secs(crossfade + 0.1 * more as f64), ..Sound::default() };
    s.player.set_sound(sound(0));
    s.player.load(local("a", old.to_vec()).0, Duration::ZERO, true);
    s.follow(local("b", new.to_vec()).0, how);
    let (mut got, mut at) = (Vec::new(), 0.0);
    for (i, change) in changes.iter().enumerate() {
        got.extend(s.hear(change - at));
        at = *change;
        s.player.sync();
        s.player.set_sound(sound(i + 1));
        s.player.sync();
    }
    got.extend(s.hear((seconds * RATE).round() / RATE - got.len() as f64 / 2.0 / RATE));
    got
}

/// All of the overlap is in the ring long before it is heard, and may still have to be made again.
#[tokio::test(flavor = "multi_thread")]
async fn a_change_late_in_a_fade_keeps_the_fade() {
    let (old, new) = (tone(500.0, 6.0), tone(1500.0, 12.0));
    let fade = Transition::new(secs(4.0), secs(1.0), secs(2.0));
    for how in [Handover::Usual, mixed(fade)] {
        let play = |changes: &[f64]| heard_with(changes, &old, &new, how.clone(), 2.0, 7.0);
        let plain = play(&[]);
        for changes in [&[4.8][..], &[5.7], &[4.3, 5.0, 5.4]] {
            let (most, first) = apart(&plain, &play(changes));
            assert!(most < 1e-3, "{how:?} {changes:?}: {most} from {first:?}");
        }
    }
}

/// The old song only rings on. What is done to the new one is over, and the end of the echo stays where it is.
#[tokio::test(flavor = "multi_thread")]
async fn changes_while_an_echo_rings_do_not_start_anything_again() {
    let (every, again) = (secs(0.5), 0.5);
    let echo = Effect { room: Room::Echo { every, again }, level: 0.5, send: Curve::flat(1.0), rings: true };
    let without_bass = Lane { low: Curve::flat(0.0), ..Lane::default() };
    let plan = Transition { effect: Some(echo), new: without_bass, ..plan() };
    let (old, new, end) = (tone(500.0, 9.0), tone(60.0, 20.0), LEAVE + LENGTH);
    let play = |changes: &[f64]| heard_with(changes, &old, &new, mixed(plan.clone()), 0.0, end + 8.0);
    let plain = play(&[]);
    for changes in [&[end + 0.7][..], &[end + 1.0, end + 2.0, end + 3.0, end + 4.0]] {
        let changed = play(changes);
        let bass = |s: &[f32]| level(s, end + 0.8, end + 1.8, 60.0);
        assert!((bass(&plain) - 0.3).abs() < 0.005 && (bass(&changed) - 0.3).abs() < 0.005, "{}", bass(&changed));
        let (most, first) = apart(&plain, &changed);
        assert!(most < 5e-3, "{changes:?}: {most} from {first:?}");
    }
}

/// The song that follows such an echo is not held up by somebody who drags a slider.
#[tokio::test(flavor = "multi_thread")]
async fn changes_while_an_echo_rings_do_not_hold_up_the_next_overlap() {
    let echo =
        Effect { room: Room::Echo { every: secs(0.5), again: 0.5 }, level: 0.5, send: Curve::flat(1.0), rings: true };
    let s = Stage::begin(song(9.0, |_| 0.0), song(20.0, |_| 0.0), Transition { effect: Some(echo), ..plan() });
    s.hear(LEAVE + LENGTH + 0.1);
    assert_eq!(s.state().starts, 2);
    // The echo is gone 5.5 s after the overlap.
    let leave = ENTER + LENGTH + 6.0;
    s.follow(local("c", count(12.0)).0, mixed(Transition { leave: secs(leave), enter: secs(2.0), ..plan() }));
    for i in 1..=40 {
        s.player.set_sound(Sound { crossfade: secs(0.1 * f64::from(i)), ..Sound::default() });
        s.hear(0.1);
    }
    s.hear(2.4);
    s.shows("c", 3, 2.5);
}

/// A place far behind the end of the song says nothing about when the next one is needed.
#[tokio::test(flavor = "multi_thread")]
async fn a_plan_that_cannot_be_done_does_not_make_the_next_song_late() {
    for leave in [100.0, 2_147_483.647] {
        let (b, opened) = local("b", count(12.0));
        let s = Stage::new();
        s.player.load(local("a", song(20.0, |_| 0.0)).0, Duration::ZERO, true);
        s.follow(b, mixed(Transition { leave: secs(leave), ..plan() }));
        s.hear(0.1);
        s.settle();
        assert_eq!(opened.load(Ordering::SeqCst), 1, "30 s before its turn, as without a plan");
    }
}

/// The two gains of a plain fade at every single frame.
#[tokio::test(flavor = "multi_thread")]
async fn a_plain_fade_has_equal_power_at_every_frame() {
    let flat = |left: f64, seconds: f64| song(seconds, move |_| left);
    let (silent, loud) = (flat(0.0, 6.0), flat(0.5, 6.0));
    for (old, new, rises) in [(&silent, &loud, true), (&loud, &silent, false)] {
        let got = heard_with(&[], old, new, Handover::Usual, 1.0, 6.0);
        let first = (5.0 * RATE) as usize;
        for i in 0..RATE as usize - 1 {
            let (down, up) = gravify_audio::effects::fade(i as f64 / RATE);
            let want = if rises { up } else { down } * (0.5f64 * 32767.0).round() as f32 / 32768.0;
            let off = (got[(first + i) * 2] - want).abs();
            assert!(off < 1e-6, "{off} off at frame {i}");
        }
    }
}

/// A page of this file is most of a second, so more than one beat is decoded before the first one is heard.
#[tokio::test(flavor = "multi_thread")]
async fn a_phrase_of_a_file_with_large_pages_is_the_right_one() {
    let every = 0.3;
    for leave in [4.0, 4.3, 4.6, 4.9] {
        let phrase = Some(Phrase { every: secs(every), halves: false });
        let plan = Transition { leave: secs(leave), phrase, ..plan() };
        let s = Stage::begin(common::data("sweep.ogg"), song(12.0, |_| 0.0), plan);
        s.hear(leave);
        let got = s.hear(LENGTH - 0.1);
        let (first, beat) = ((leave * RATE).round() as usize, (every * RATE).round() as usize);
        for n in 0..9 {
            let part = &got[(n * beat + 400) * 2..((n + 1) * beat - 400) * 2];
            let off = common::error(part, first + 400);
            assert!(off < 0.02, "phrase {n} from {leave} is {off} off");
        }
    }
}

/// The song still glides to its own tempo when it has to give way: the next overlap starts at its place all the same.
#[tokio::test(flavor = "multi_thread")]
async fn an_overlap_during_the_glide_starts_at_its_place() {
    let quiet = song(30.0, |_| 0.0);
    let s = Stage::begin(quiet.clone(), song(30.0, |_| 0.0), Transition { pace: Some(1.09), ..plan() });
    s.hear(LEAVE + 0.1);
    assert_eq!(s.state().starts, 2);
    let leave = ENTER + LENGTH * 1.09 + 1.0;
    let next = Transition { leave: secs(leave), enter: secs(2.0), length: secs(6.0), ..plan() };
    s.follow(local("c", count(30.0)).0, mixed(next));
    let mut before = 0.0;
    while s.state().starts == 2 {
        before = s.state().position.as_secs_f64();
        s.hear(0.005);
    }
    assert!((before - leave).abs() < 0.012, "b was left at {before}, not at {leave}");
}

/// A key and a tempo that the listener chose before: for all songs, or for one of the two.
#[tokio::test(flavor = "multi_thread")]
async fn a_tempo_of_the_listener_keeps_the_places_of_the_overlap() {
    let tune = |semitones, tempo| Tune { semitones, tempo, ..Tune::NEUTRAL };
    let songs = |list: &[(&str, Tune)]| list.iter().map(|(id, t)| (Arc::from(*id), *t)).collect();
    let cases = [
        // What is chosen, the tempo of both songs, and by how many semitones each is higher.
        (Tunes { default: tune(3, 1.25), ..Tunes::default() }, [1.25, 1.25], [3.0, 3.0]),
        (Tunes { songs: songs(&[("a", tune(-2, 0.8))]), ..Tunes::default() }, [0.8, 1.0], [-2.0, 0.0]),
        (Tunes { songs: songs(&[("b", tune(5, 1.2))]), ..Tunes::default() }, [1.0, 1.2], [0.0, 5.0]),
    ];
    for (tunes, [a, b], [up_a, up_b]) in cases {
        let s = Stage::new();
        s.player.set_tunes(tunes.clone());
        s.player.load(local("a", tone(500.0, 9.0)).0, Duration::ZERO, true);
        s.follow(local("b", tone(1500.0, 20.0)).0, mixed(plan()));
        let a = f64::from(a as f32);
        s.hear(LEAVE / a - 0.05);
        assert_eq!(s.state().starts, 1, "{tunes:?}");
        s.hear(0.05);
        let length = LENGTH / a;
        let got = s.hear(length + 1.0);
        let state = s.state();
        assert_eq!((state.id.as_deref(), state.starts), (Some("b"), 2), "{tunes:?}");
        let (at, want) = (state.position.as_secs_f64(), ENTER + (length + 1.0) * b);
        assert!((at - want).abs() < 0.02, "{tunes:?}: at {at}, not {want}");
        let hz = [500.0 * 2f64.powf(up_a / 12.0), 1500.0 * 2f64.powf(up_b / 12.0)];
        for (part, old) in [((0.5, length - 0.3), 0.3), ((length + 0.3, length + 0.9), 0.0)] {
            // Short parts, so that a tone that is a few cents off counts as well.
            let near = |hz| level(&got, part.0, part.0 + 0.1, hz);
            assert!((near(hz[0]) - old).abs() < 0.04, "{tunes:?}: the old one at {}, {part:?}", near(hz[0]));
            assert!((near(hz[1]) - 0.3).abs() < 0.04, "{tunes:?}: the new one at {}, {part:?}", near(hz[1]));
        }
    }
}

/// The speed of episodes belongs to episodes only.
#[tokio::test(flavor = "multi_thread")]
async fn the_speed_of_episodes_leaves_an_overlap_alone() {
    let play = |speeds: &[f32]| {
        let s = Stage::begin(tone(500.0, 9.0), tone(1500.0, 20.0), Transition { pace: Some(1.04), ..plan() });
        let mut got = s.hear(LEAVE - 0.5);
        for i in 0..4 {
            if let Some(speed) = speeds.get(i) {
                s.player.set_speed(*speed);
                s.player.sync();
            }
            got.extend(s.hear(1.0));
        }
        assert_eq!(s.state().starts, 2);
        got
    };
    assert!(play(&[]) == play(&[1.5, 3.5, 0.5, 2.0]));
}

/// An episode is never laid over a song, whatever the plan says, and has its own speed from its first frame on.
#[tokio::test(flavor = "multi_thread")]
async fn an_episode_waits_for_the_end_of_the_song() {
    let s = Stage::new();
    s.player.set_sound(Sound { crossfade: secs(3.0), ..Sound::default() });
    s.player.set_speed(2.0);
    s.player.load(local("a", tone(500.0, 6.0)).0, Duration::ZERO, true);
    s.follow(Request { spoken: true, ..local("e", tone(1500.0, 20.0)).0 }, mixed(plan()));
    let got = s.hear(6.0);
    assert!((level(&got, 5.0, 5.9, 500.0) - 0.3).abs() < 0.003, "the song keeps its volume");
    assert!(level(&got, 4.0, 5.9, 1500.0) < 0.002);
    s.hear(1.0);
    let state = s.state();
    assert_eq!((state.id.as_deref(), state.starts, state.speed), (Some("e"), 2, 2.0));
    assert!((state.position.as_secs_f64() - 2.0).abs() < 0.02, "{state:?}");
}
