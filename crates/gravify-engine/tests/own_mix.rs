//! What is heard of each kind of transition of a mixed playlist with our own player, from the recipe to the samples.
//! What it should be: `docs/spec/audio.md`, section 11.

use gravify_audio::ring::Fed;
use gravify_audio::stream::{Later, Notify};
use gravify_audio::{Manual, Reader};
use gravify_engine::deck::{Deck, Playback};
use gravify_engine::own::{OwnDeck, Shelf, ShelfOpen};
use gravify_engine::queue::{From as QueueFrom, Item};
use gravify_model::*;
use std::collections::HashMap;
use std::f64::consts::TAU;
use std::sync::Arc;
use std::time::{Duration, Instant};

const RATE: usize = 44100;
/// Where the overlap starts in both songs, and how long it is.
const LEAVE: f64 = 2.0;
const ENTER: f64 = 1.0;
const LENGTH: f64 = 4.0;

/// Bass, middle and high tones, others for each song.
const OLD: [f64; 3] = [60.0, 700.0, 9000.0];
const NEW: [f64; 3] = [80.0, 800.0, 10_000.0];

fn wav(seconds: f64, wave: impl Fn(f64) -> f64) -> Arc<[u8]> {
    let samples: Vec<[u8; 2]> = (0..(seconds * RATE as f64) as usize)
        .flat_map(|i| [((wave(i as f64 / RATE as f64) * 32767.0) as i16).to_le_bytes(); 2])
        .collect();
    let (size, rate) = (samples.len() as u32 * 2, RATE as u32);
    let mut out = [b"RIFF".as_slice(), &(36 + size).to_le_bytes(), b"WAVEfmt ", &16u32.to_le_bytes()].concat();
    out.extend([1, 0, 2, 0]);
    out.extend([rate.to_le_bytes(), (rate * 4).to_le_bytes()].concat());
    out.extend([4, 0, 16, 0]);
    out.extend([b"data".as_slice(), &size.to_le_bytes(), &samples.concat()].concat());
    out.into()
}

fn tones(hz: [f64; 3]) -> impl Fn(f64) -> f64 {
    move |t| hz.iter().map(|hz| (TAU * hz * t).sin() * 0.1).sum()
}

struct Memory(HashMap<String, Arc<[u8]>>);

impl Shelf for Memory {
    fn open(&self, item: &Uri, _: Notify, _: Option<&gravify_api::Offer>) -> Option<Later<ShelfOpen>> {
        let data = self.0.get(item.as_str())?.clone();
        Some(Box::pin(async move { ShelfOpen::Found(Reader::memory(data).into()) }))
    }
}

struct Stage {
    deck: OwnDeck,
    out: Manual,
}

fn item(name: &str) -> Item {
    Item { queued_by: None, uid: name.into(), uri: Uri::track(name), from: QueueFrom::Context }
}

impl Stage {
    fn new(songs: &[(&str, Arc<[u8]>)]) -> Self {
        let files = songs.iter().map(|(n, d)| (Uri::track(n).as_str().to_owned(), d.clone())).collect();
        let (shelves, mut out) = (vec![Arc::new(Memory(files)) as Arc<dyn Shelf>], None);
        let output = |feed| {
            let (manual, output) = Manual::start(feed);
            out = Some(manual);
            (output, None)
        };
        let deck = OwnDeck::new(shelves, tokio::runtime::Handle::current(), 1.0, RATE as u32, output, || {}).unwrap();
        let mut stage = Self { deck, out: out.unwrap() };
        stage.deck.apply(&Playback { level: None, ..Playback::default() });
        stage
    }

    /// The first song with the second one after it, both open.
    fn begin(&mut self, recipe: Option<&TransitionRecipe>) {
        self.deck.load(&item("a"), None, 0, true);
        self.deck.set_transition(recipe);
        self.deck.follow(Some((&item("b"), None)));
        let (open, began) = (self.deck.player().next_is_open(), Instant::now());
        while !open() {
            assert!(began.elapsed() < Duration::from_secs(20), "the next song is not opened");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn hear(&self, seconds: f64) -> Vec<f32> {
        let mut all = vec![0.0; (seconds * RATE as f64).round() as usize * 2];
        for block in all.chunks_mut(1000) {
            let began = Instant::now();
            while self.out.waiting() < block.len() / 2 {
                assert!(began.elapsed() < Duration::from_secs(20), "no sound");
                std::thread::sleep(Duration::from_millis(1));
            }
            assert_eq!(self.out.take(block), Fed::Sound);
        }
        all
    }
}

/// The amplitude of a tone in a tenth of a second around a moment, in the left channel.
fn level(sound: &[f32], at: f64, hz: f64) -> f64 {
    let from = ((at - 0.05) * RATE as f64) as usize;
    let part = &sound.as_chunks::<2>().0[from..from + RATE / 10];
    let (a, b) = part.iter().enumerate().fold((0.0, 0.0), |(a, b), (i, f)| {
        let (sin, cos) = (TAU * hz * i as f64 / RATE as f64).sin_cos();
        (a + f64::from(f[0]) * sin, b + f64::from(f[0]) * cos)
    });
    (a * a + b * b).sqrt() * 2.0 / part.len() as f64
}

fn overlap() -> TransitionOverlap {
    let ms = |s: f64| (s * 1000.0) as i32;
    let [a, b] = ["a", "b"].map(|s| Uri::track(s).as_str().into());
    let (start_a_ms, start_b_ms, duration_ms) = (ms(LEAVE), ms(ENTER), ms(LENGTH));
    TransitionOverlap {
        track_a_uri: a,
        track_b_uri: b,
        start_a_ms,
        start_b_ms,
        duration_ms,
        bpm_a: 120.0,
        ..Default::default()
    }
}

fn recipe(preset: TransitionPresetData) -> TransitionRecipe {
    let (overlap, preset) = (Some(overlap()), Some(preset));
    TransitionRecipe { overlap, preset, is_preset_id_override: true, ..Default::default() }
}

/// Both songs at full volume, so that only the rest is heard.
fn full() -> TransitionPresetData {
    let volume_style_override = Some(VolumeStyle::FullOverlap);
    TransitionPresetData { id: TransitionPreset::SimpleFade, volume_style_override, ..Default::default() }
}

async fn play(preset: TransitionPresetData, old: Arc<[u8]>, new: Arc<[u8]>, seconds: f64) -> Vec<f32> {
    let task = tokio::task::spawn_blocking(move || {
        let mut s = Stage::new(&[("a", old), ("b", new)]);
        s.begin(Some(&recipe(preset)));
        s.hear(LEAVE + seconds)
    });
    task.await.unwrap()
}

/// What is left of a band or a volume at 1/8, 3/8, 5/8 and 7/8 of the overlap.
type Course = [f64; 4];
const ALL: Course = [1.0; 4];
const FALLS: Course = [0.875, 0.625, 0.375, 0.125];
const RISES: Course = [0.125, 0.375, 0.625, 0.875];
const FIRST: Course = [1.0, 1.0, 0.0, 0.0];
const SECOND: Course = [0.0, 0.0, 1.0, 1.0];
const OUT_LATE: Course = [1.0, 1.0, 0.75, 0.25];
const IN_EARLY: Course = [0.25, 0.75, 1.0, 1.0];

fn round(course: Course) -> Course {
    course.map(|x| (x * TAU / 4.0).sin())
}

/// Bass, middle and high tones of the old song, and the same of the new one.
type Bands = [[Course; 3]; 2];

fn check(name: &str, sound: &[f32], want: Bands) {
    for (song, (hz, want)) in [OLD, NEW].into_iter().zip(want).enumerate() {
        for (hz, want) in hz.into_iter().zip(want) {
            for (n, want) in want.into_iter().enumerate() {
                let got = level(sound, LEAVE + LENGTH * (n as f64 / 4.0 + 0.125), hz) / 0.1;
                assert!((got - want).abs() < 0.055, "{name}: {hz} Hz of song {song} at {n}: {got:.3}, not {want:.3}");
            }
        }
    }
    let after = LEAVE + LENGTH + 0.7;
    assert!(OLD.iter().all(|hz| level(sound, after, *hz) < 1e-3), "{name}: the old song is over");
    assert!(NEW.iter().all(|hz| (level(sound, after, *hz) / 0.1 - 1.0).abs() < 0.01), "{name}: the new song is whole");
    assert!(sound.iter().all(|s| s.abs() <= 1.0), "{name}");
}

async fn check_all(cases: Vec<(String, TransitionPresetData, Bands)>) {
    let (old, new) = (wav(9.0, tones(OLD)), wav(12.0, tones(NEW)));
    let heard = cases.into_iter().map(|(name, preset, want)| {
        let sound = tokio::spawn(play(preset, old.clone(), new.clone(), LENGTH + 1.0));
        (name, sound, want)
    });
    for (name, sound, want) in heard.collect::<Vec<_>>() {
        check(&name, &sound.await.unwrap(), want);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn each_volume_style_has_its_shape() {
    use VolumeStyle as V;
    let smooth = (round(FALLS), round(RISES));
    let cases = [
        (V::None, smooth),
        (V::CrossShape, smooth),
        (V::Switcheroo, smooth),
        (V::Unknown, smooth),
        (V::Crossfade, (FALLS, RISES)),
        (V::FullOverlap, (ALL, ALL)),
        (V::Cut, (FIRST, SECOND)),
        (V::SlowInSlowOut, (OUT_LATE, IN_EARLY)),
        (V::SlowInFastOut, (FIRST, IN_EARLY)),
        (V::FastInSlowOut, (OUT_LATE, SECOND)),
        (V::SlowInFastOutAtEnd, (ALL, RISES)),
        (V::FastInAtStartSlowOut, (FALLS, ALL)),
        (V::SlowInSemiFastOutAtEnd, ([1.0, 1.0, 1.0, 0.5], RISES)),
    ];
    let case = |(v, (old, new))| {
        let preset = TransitionPresetData { volume_style_override: Some(v), ..full() };
        (format!("{v:?}"), preset, [[old; 3], [new; 3]])
    };
    check_all(cases.into_iter().map(case).collect()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn each_equalizer_style_moves_its_bands() {
    use EqStyle as E;
    const NONE: Course = [0.0; 4];
    const GAP: Course = [1.0, 0.0, 0.0, 1.0];
    // The middle takes a little of its neighbours along.
    const BESIDE: [Course; 2] = [[1.0, 1.0, 0.9, 0.9], [0.9, 0.9, 1.0, 1.0]];
    let cases = [
        (E::None, [[ALL; 3]; 2]),
        (E::BassSwap, [[FIRST, ALL, ALL], [SECOND, ALL, ALL]]),
        (E::BassSwapAtStart, [[NONE, ALL, ALL], [ALL; 3]]),
        (E::BassSwapAtEnd, [[ALL; 3], [NONE, ALL, ALL]]),
        (E::MidSwap, [[BESIDE[0], FIRST, BESIDE[0]], [BESIDE[1], SECOND, BESIDE[1]]]),
        (E::HiSwap, [[ALL, ALL, FIRST], [ALL, ALL, SECOND]]),
        (E::BassAndMidSwap, [[FIRST, FIRST, BESIDE[0]], [SECOND, SECOND, BESIDE[1]]]),
        (E::BassCrossfade, [[FALLS, ALL, ALL], [RISES, ALL, ALL]]),
        (E::BassFadeIn, [[ALL; 3], [RISES, ALL, ALL]]),
        (E::BassFadeOut, [[FALLS, ALL, ALL], [ALL; 3]]),
        (E::StartFadeOut, [[[0.75, 0.25, 0.0, 0.0], ALL, ALL], [ALL; 3]]),
        (E::BassCuts, [[GAP, ALL, ALL], [GAP, ALL, ALL]]),
        (E::NoBass, [[NONE, ALL, ALL], [NONE, ALL, ALL]]),
        (
            E::EqSwap,
            [
                [[1.0, 1.0, 1.0, 0.375], [1.0, 0.875, 0.125, 0.0], [0.625, 0.0, 0.0, 0.0]],
                [[0.0, 0.0, 0.0, 0.625], [0.0, 0.125, 0.875, 1.0], [0.375, 1.0, 1.0, 1.0]],
            ],
        ),
    ];
    let case = |(e, want)| (format!("{e:?}"), TransitionPresetData { eq_style_override: Some(e), ..full() }, want);
    check_all(cases.into_iter().map(case).collect()).await;
}

/// What a filter of 24 dB per octave leaves of a tone.
fn passes(hz: f64, edge: f64, high: bool) -> f64 {
    let far = if high { edge / hz } else { hz / edge };
    1.0 / (1.0 + far.powi(8)).sqrt()
}

#[tokio::test(flavor = "multi_thread")]
async fn each_filter_opens_or_closes_on_its_way() {
    use FilterFxStyle as F;
    // How far it is closed at the end that is not open, for the high pass and the low pass of both songs.
    let cases = [
        (F::None, [[0.0, 0.0], [0.0, 0.0]]),
        (F::FilterIn, [[0.0, 0.0], [1.0, 0.0]]),
        (F::FilterOut, [[1.0, 0.0], [0.0, 0.0]]),
        (F::FilterInFilterOut, [[1.0, 0.0], [1.0, 0.0]]),
        (F::LowPassFilterIn, [[0.0, 0.0], [0.0, 1.0]]),
        (F::LowPassFilterOut, [[0.0, 1.0], [0.0, 0.0]]),
        (F::LowPassFilterInLowPassFilterOut, [[0.0, 1.0], [0.0, 1.0]]),
        (F::FilterInLowPassFilterOut, [[0.0, 1.0], [1.0, 0.0]]),
        (F::LowPassFilterInFilterOut, [[1.0, 0.0], [0.0, 1.0]]),
        (F::HighPassFilterHalfOut, [[0.5, 0.0], [0.0, 0.0]]),
    ];
    let case = |(f, closed): (F, [[f64; 2]; 2])| {
        let song = |n: usize| {
            let way = if n == 0 { RISES } else { FALLS };
            [OLD, NEW][n].map(|hz| {
                way.map(|way| {
                    let [high, low] = closed[n].map(|c| c * way);
                    let high = if high > 0.0 { passes(hz, 20.0 * 300f64.powf(high), true) } else { 1.0 };
                    let low = if low > 0.0 { passes(hz, 20_000.0 * 0.01f64.powf(low), false) } else { 1.0 };
                    high * low
                })
            })
        };
        (format!("{f:?}"), TransitionPresetData { filter_fx_style_override: Some(f), ..full() }, [song(0), song(1)])
    };
    check_all(cases.into_iter().map(case).collect()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn curves_drawn_by_hand_take_the_place_of_the_style() {
    let points = |p: &[(f32, f32)]| -> Vec<TransitionCurvePoint> {
        p.iter().map(|&(position, value)| TransitionCurvePoint { position, value }).collect()
    };
    let (half, wedge) = (points(&[(0.0, 0.5)]), points(&[(0.0, 1.0), (0.5, 0.0), (1.0, 1.0)]));
    let volume = TransitionPresetData { volume_out_curve: half.clone(), volume_in_curve: wedge.clone(), ..full() };
    const WEDGE: Course = [0.75, 0.25, 0.25, 0.75];
    let bass = TransitionPresetData { eq_out_curve: wedge.clone(), eq_in_curve: half.clone(), ..full() };
    let filter = TransitionPresetData {
        filter_fx_style_override: Some(FilterFxStyle::LowPassFilterInFilterOut),
        filter_out_curve: half.clone(),
        filter_in_curve: half,
        ..full()
    };
    let through = |hz: [f64; 3], edge: f64, high| hz.map(|hz| [passes(hz, edge, high); 4]);
    let nothing = TransitionPresetData { filter_out_curve: wedge, ..full() };
    let broken = TransitionPresetData { volume_out_curve: points(&[(0.0, f32::NAN)]), ..full() };
    let cases = [
        ("volume", volume, [[[0.5; 4]; 3], [WEDGE; 3]]),
        ("bass", bass, [[WEDGE, ALL, ALL], [[0.5; 4], ALL, ALL]]),
        ("filter", filter, [through(OLD, 20.0 * 300f64.sqrt(), true), through(NEW, 2000.0, false)]),
        ("a filter curve without a filter", nothing, [[ALL; 3]; 2]),
        ("a broken curve", broken, [[ALL; 3]; 2]),
    ];
    check_all(cases.into_iter().map(|(name, p, want)| (name.to_owned(), p, want)).collect()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn each_preset_is_made_of_its_parts() {
    use TransitionPreset as P;
    let (falls, rises) = (round(FALLS), round(RISES));
    let times = |a: Course, b: Course| [0, 1, 2, 3].map(|i| a[i] * b[i]);
    let swap = [[times(falls, FIRST), falls, falls], [times(rises, SECOND), rises, rises]];
    let mut both = swap;
    (both[0][1], both[1][1]) = (both[0][0], both[1][0]);
    // The middle takes a little of its neighbours along.
    (both[0][2], both[1][2]) = (times(falls, [1.0, 1.0, 0.9, 0.9]), times(rises, [0.9, 0.9, 1.0, 1.0]));
    let mut end = [[falls; 3], [rises; 3]];
    end[1][0] = [0.0; 4];
    let thirds = [
        [[1.0, 1.0, 1.0, 0.375], [1.0, 0.875, 0.125, 0.0], [0.625, 0.0, 0.0, 0.0]].map(|c| times(c, falls)),
        [[0.0, 0.0, 0.0, 0.625], [0.0, 0.125, 0.875, 1.0], [0.375, 1.0, 1.0, 1.0]].map(|c| times(c, rises)),
    ];
    let filtered = |mut want: Bands, song: usize, high: bool| {
        let way = if song == 0 { RISES } else { FALLS };
        for (hz, course) in [OLD, NEW][song].into_iter().zip(&mut want[song]) {
            for (level, way) in course.iter_mut().zip(way) {
                let edge = if high { 20.0 * 300f64.powf(way) } else { 20_000.0 * 0.01f64.powf(way) };
                *level *= passes(hz, edge, high);
            }
        }
        want
    };
    let fade = [[falls; 3], [rises; 3]];
    let cases = [
        (P::SimpleFade, fade),
        (P::Dissolve, fade),
        (P::Surge, fade),
        (P::Afterglow, fade),
        (P::SimpleCut, [[FIRST; 3], [SECOND; 3]]),
        (P::BassSwap, swap),
        (P::BassAndMidSwap, both),
        (P::BassSwapAtEnd, end),
        (P::EqSwap, thirds),
        (P::BassSwapFilterIn, filtered(swap, 1, true)),
        (P::BassSwapFilterOut, filtered(swap, 0, true)),
        (P::BassSwapLowPassFilterIn, filtered(swap, 1, false)),
        (P::BassSwapLowPassFilterOut, filtered(swap, 0, false)),
        (P::FilterFadeIn, filtered(fade, 1, true)),
        (P::FilterFadeOut, filtered(fade, 0, true)),
        (P::FilterFadeInOut, filtered(filtered(fade, 1, true), 0, true)),
        (P::LowPassFilterFadeInOut, filtered(filtered(fade, 1, false), 0, false)),
    ];
    let case = |(id, want)| (format!("{id:?}"), TransitionPresetData { id, ..Default::default() }, want);
    check_all(cases.into_iter().map(case).collect()).await;
}

/// The loudest sample from `from` to `to`.
fn peak(sound: &[f32], from: f64, to: f64) -> f64 {
    let at = |s: f64| (s * RATE as f64) as usize * 2;
    f64::from(sound[at(from)..at(to)].iter().fold(0.0f32, |a, b| a.max(b.abs())))
}

/// A short sound at a moment of the overlap, and silence.
fn beep(at: f64) -> Arc<[u8]> {
    wav(9.0, move |t| {
        let t = t - LEAVE - at;
        if (0.0..0.02).contains(&t) {
            (TAU * 1000.0 * t).sin() * 0.8
        } else {
            0.0
        }
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn an_echo_falls_on_its_beat() {
    use FxEffectStyle as X;
    // The part of a beat, how loud the second one is against the first, and whether it goes on after the end.
    let cases = [
        (X::EchoHalfCutEnd, 0.25, 0.4, false),
        (X::EchoHalfOutEnd, 0.25, 0.4, true),
        (X::Echo3QCutEnd, 0.375, 0.4, false),
        (X::Echo3QOutEnd, 0.375, 0.4, true),
        (X::Echo1CutEnd, 0.5, 0.4, false),
        (X::Echo1OutEnd, 0.5, 0.4, true),
        (X::DelayHalfCutEnd, 0.25, 0.0, false),
        (X::Delay3QCutEnd, 0.375, 0.0, false),
    ];
    let silence = wav(12.0, |_| 0.0);
    let heard = cases.map(|(style, every, again, rings)| {
        let preset = TransitionPresetData { fx_style_override: Some(style), ..full() };
        let early = tokio::spawn(play(preset.clone(), beep(2.0), silence.clone(), LENGTH));
        (style, every, again, rings, early, tokio::spawn(play(preset, beep(3.9), silence.clone(), LENGTH + 2.0)))
    });
    for (style, every, again, rings, early, late) in heard {
        let (early, late) = (early.await.unwrap(), late.await.unwrap());
        // Half of the way was gone, so half of the sound went in.
        for (n, want) in [0.8, 0.8 * 0.5 * 0.5, 0.8 * 0.5 * 0.5 * again].into_iter().enumerate() {
            let at = LEAVE + 2.0 + every * n as f64;
            let got = peak(&early, at, at + 0.02);
            assert!((got - want).abs() < 0.02, "{style:?}: {got:.3} after {n} beats, not {want:.3}");
            assert!(peak(&early, at + 0.022, at + every - 0.002) < 0.001, "{style:?}: silence in between");
        }
        let (first, more) = (LEAVE + 3.9 + every, peak(&late, LEAVE + LENGTH, LEAVE + LENGTH + 2.0));
        assert_eq!(more > 0.01, rings, "{style:?}: {more}");
        assert!(!rings || peak(&late, first, first + 0.02) > 0.35, "{style:?} rings on in time");
    }
}

/// How loud a part is on average.
fn power(sound: &[f32], from: f64, to: f64) -> f64 {
    let at = |s: f64| (s * RATE as f64) as usize * 2;
    let part = &sound[at(from)..at(to)];
    (part.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / part.len() as f64).sqrt()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reverb_fades_and_ends_where_it_should() {
    let silence = wav(12.0, |_| 0.0);
    let with = |style, at| {
        let preset = TransitionPresetData { fx_style_override: Some(style), ..full() };
        tokio::spawn(play(preset, beep(at), silence.clone(), LENGTH + 3.5))
    };
    use FxEffectStyle as X;
    let [out, late, cut] = [with(X::ReverbOutEnd, 2.0), with(X::ReverbOutEnd, 3.9), with(X::ReverbCutEnd, 3.9)];
    let [before, after] = [1.9, 2.1].map(|at| with(X::ReverbOutCentre, at));
    let (out, late, cut) = (out.await.unwrap(), late.await.unwrap(), cut.await.unwrap());
    let from = LEAVE + 2.0;
    let fall = 20.0 * (power(&out, from + 0.2, from + 0.4) / power(&out, from + 1.3, from + 1.5)).log10();
    assert!((25.0..38.0).contains(&fall), "about 60 dB in 2.2 s, so 30 in 1.1 s: {fall}");
    let end = LEAVE + LENGTH;
    assert!(power(&late, end + 0.1, end + 0.3) > 0.005, "it rings on");
    assert!(peak(&late, end + 2.3, end + 3.4) == 0.0, "and is over");
    assert!(power(&cut, end - 0.05, end - 0.02) > 0.005 && peak(&cut, end, end + 3.0) == 0.0, "it is cut at the end");
    assert!(power(&before.await.unwrap(), from + 0.1, from + 0.3) > 0.005);
    assert!(peak(&after.await.unwrap(), from + 0.13, end) < 1e-6, "nothing goes in after the centre");
}

/// Every sample tells its frame.
fn count(seconds: f64) -> Arc<[u8]> {
    wav(seconds, |t| ((t * RATE as f64).round() % 30_000.0 + 0.5) / 32767.0)
}

fn frames(sound: &[f32], at: f64) -> usize {
    (sound[(at * RATE as f64).round() as usize * 2] * 32768.0) as usize
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phrase_repeats_from_its_first_beat() {
    use LoopingStyle as L;
    const BEAT: f64 = 0.5;
    // Where each phrase begins after the start of the overlap. It is four seconds long.
    let every = |n: f64| (0..).map(|i| f64::from(i) * n * BEAT).take_while(|t| *t < LENGTH).collect::<Vec<_>>();
    let cases = [
        (L::OneBeat, every(1.0)),
        (L::TwoBeat, every(2.0)),
        (L::FourBeat, every(4.0)),
        (L::EightBeat, vec![0.0]),
        (L::SixteenBeat, vec![0.0]),
        (L::HalvingEnd, vec![0.0, 2.0, 3.0, 3.5, 3.75]),
    ];
    let (old, silence) = (count(9.0), wav(12.0, |_| 0.0));
    let heard = cases.map(|(style, starts)| {
        let preset = TransitionPresetData { looping_style_override: Some(style), ..full() };
        (style, starts, tokio::spawn(play(preset, old.clone(), silence.clone(), LENGTH + 0.2)))
    });
    for (style, starts, sound) in heard {
        let sound = sound.await.unwrap();
        for (n, start) in starts.iter().enumerate() {
            let end = starts.get(n + 1).copied().unwrap_or(LENGTH);
            for at in [start + 0.006, (start + end) / 2.0, end - 0.011] {
                let (got, place) = (frames(&sound, LEAVE + at), LEAVE + at - start);
                let want = (place * RATE as f64).round() as usize % 30_000;
                assert!(got.abs_diff(want) <= 1, "{style:?}: frame {got} at {at}, not {want}");
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn noise_rises_where_it_should() {
    let silence = wav(12.0, |_| 0.0);
    let only = |preset| tokio::spawn(play(preset, silence.clone(), silence.clone(), LENGTH + 0.5));
    let style = |f| only(TransitionPresetData { filter_fx_style_override: Some(f), ..full() });
    let id = |id| only(TransitionPresetData { id, ..Default::default() });
    use FilterFxStyle as F;
    let cases = [
        (style(F::NoiseOutEnd), [0.0, 0.0, 0.25, 0.75]),
        (style(F::Riser), RISES),
        (style(F::ReverbRiser), RISES),
        (id(TransitionPreset::RiserCut), [0.25, 0.75, 0.0, 0.0]),
        (id(TransitionPreset::ReverbRiserCut), [0.25, 0.75, 0.0, 0.0]),
        // A style that nobody knows changes nothing about the preset.
        (
            only(TransitionPresetData {
                id: TransitionPreset::RiserCut,
                filter_fx_style_override: Some(FilterFxStyle::Unknown),
                ..Default::default()
            }),
            [0.25, 0.75, 0.0, 0.0],
        ),
    ];
    for (n, (sound, want)) in cases.into_iter().enumerate() {
        let sound = sound.await.unwrap();
        for (i, want) in want.into_iter().enumerate() {
            let at = LEAVE + LENGTH * (i as f64 / 4.0 + 0.125);
            let got = power(&sound, at - 0.05, at + 0.05) / (0.05 / 3f64.sqrt());
            assert!((got - want).abs() < 0.03, "{n}: {got} at {i}, not {want}");
        }
        assert!(peak(&sound, LEAVE + LENGTH, LEAVE + LENGTH + 0.5) < 1e-6);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn presets_with_an_effect_let_it_ring_after_the_cut() {
    let silence = wav(12.0, |_| 0.0);
    let with = |id, at| {
        let preset = TransitionPresetData { id, ..Default::default() };
        tokio::spawn(play(preset, beep(at), silence.clone(), LENGTH + 1.0))
    };
    use TransitionPreset as P;
    for (id, at) in [(P::ReverbCut, 1.9), (P::ReverbRiserCut, 1.9), (P::EchoCut, 1.9), (P::BassSwapEcho, 3.0)] {
        let heard = with(id, at).await.unwrap();
        let from = LEAVE + at + 0.24;
        assert!(power(&heard, from, from + 0.05) > 0.01, "{id:?}");
    }
}

/// Every kind there is, and some together.
fn everything() -> Vec<(String, TransitionPresetData)> {
    let style = |set: &dyn Fn(&mut TransitionPresetData)| {
        let mut preset = full();
        set(&mut preset);
        preset
    };
    let mut all = Vec::new();
    for n in 0..=22 {
        let id = TransitionPreset::from_i32(n);
        all.push((format!("{id:?}"), TransitionPresetData { id, ..Default::default() }));
    }
    for n in 0..=15 {
        let (v, e, f) = (VolumeStyle::from_i32(n), EqStyle::from_i32(n), FilterFxStyle::from_i32(n));
        let (x, l) = (FxEffectStyle::from_i32(n), LoopingStyle::from_i32(n));
        all.push((format!("volume {v:?}"), style(&|p| p.volume_style_override = Some(v))));
        all.push((format!("equalizer {e:?}"), style(&|p| p.eq_style_override = Some(e))));
        all.push((format!("filter {f:?}"), style(&|p| p.filter_fx_style_override = Some(f))));
        all.push((format!("effect {x:?}"), style(&|p| p.fx_style_override = Some(x))));
        all.push((format!("loop {l:?}"), style(&|p| p.looping_style_override = Some(l))));
    }
    let jumps = |p: &mut TransitionPresetData| {
        let edge = [(0.0, 1.0), (0.3, 1.0), (0.3, 0.0), (0.6, 0.0), (0.6, 1.0)];
        let edge = edge.map(|(position, value)| TransitionCurvePoint { position, value }).to_vec();
        (p.volume_out_curve, p.volume_in_curve, p.eq_out_curve, p.eq_in_curve) =
            (edge.clone(), edge.clone(), edge.clone(), edge.clone());
        (p.filter_out_curve, p.filter_in_curve) = (edge.clone(), edge);
        p.filter_fx_style_override = Some(FilterFxStyle::FilterInLowPassFilterOut);
    };
    all.push(("edges drawn by hand".into(), style(&jumps)));
    all.push((
        "all at once".into(),
        style(&|p| {
            p.volume_style_override = Some(VolumeStyle::Crossfade);
            p.eq_style_override = Some(EqStyle::EqSwap);
            p.filter_fx_style_override = Some(FilterFxStyle::FilterInFilterOut);
            p.fx_style_override = Some(FxEffectStyle::ReverbOutEnd);
            p.looping_style_override = Some(LoopingStyle::HalvingEnd);
        }),
    ));
    all.dedup_by(|a, b| a.0 == b.0);
    all
}

/// The largest step from one sample to the next. A tone of its own takes at most 0.0143 for each song.
#[tokio::test(flavor = "multi_thread")]
async fn no_kind_of_transition_clicks() {
    let low = |hz: [f64; 2]| wav(10.0, move |t| hz.iter().map(|hz| (TAU * hz * t).sin() * 0.2).sum());
    let (old, new) = (low([100.0, 400.0]), low([150.0, 350.0]));
    let mut worst = (0.0f32, String::new());
    for part in everything().chunks(12) {
        let heard: Vec<_> = part
            .iter()
            .map(|(name, preset)| {
                let noise = format!("{preset:?} {name}").contains("Riser") || name.contains("Noise");
                (name.clone(), noise, tokio::spawn(play(preset.clone(), old.clone(), new.clone(), LENGTH + 1.5)))
            })
            .collect();
        for (name, noise, sound) in heard {
            let sound = sound.await.unwrap();
            let step = sound.windows(3).map(|w| (w[2] - w[0]).abs()).fold(0.0, f32::max);
            // The noise itself takes 0.1.
            let most = if noise { 0.13 } else { 0.045 };
            assert!(step < most, "{name}: a step of {step}");
            if !noise && step > worst.0 {
                worst = (step, name);
            }
        }
    }
    println!("largest step {worst:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn no_kind_of_transition_is_louder_than_full_scale() {
    let loud = wav(10.0, |t| (TAU * 220.0 * t).sin() * 0.99);
    for part in everything().chunks(12) {
        let play = |p: &TransitionPresetData| tokio::spawn(play(p.clone(), loud.clone(), loud.clone(), LENGTH + 1.5));
        let heard: Vec<_> = part.iter().map(|(name, p)| (name, play(p))).collect();
        for (name, sound) in heard {
            let peak = peak(&sound.await.unwrap(), 0.0, LEAVE + LENGTH + 1.5);
            assert!((0.5..=1.0).contains(&peak), "{name}: {peak}");
        }
    }
}

/// Whatever comes from the service, the second song is heard: with an overlap if the places make sense, else after the
/// first one.
#[tokio::test(flavor = "multi_thread")]
async fn a_recipe_that_makes_no_sense_never_stops_the_music() {
    const SONG: f64 = 7.0;
    let with = |f: &dyn Fn(&mut TransitionRecipe)| {
        let mut r = recipe(full());
        f(&mut r);
        r
    };
    let place = |f: &dyn Fn(&mut TransitionOverlap)| with(&|r| f(r.overlap.as_mut().unwrap()));
    let look = |f: &dyn Fn(&mut TransitionPresetData)| with(&|r| f(r.preset.as_mut().unwrap()));
    let point = |position, value| TransitionCurvePoint { position, value };
    let wild = vec![point(f32::NAN, 0.5), point(9e9, f32::INFINITY), point(-3.0, -7.0)];
    // Whether the songs overlap, and the recipe.
    let cases = [
        ("nothing in it", false, TransitionRecipe::default()),
        ("no places", false, with(&|r| r.overlap = None)),
        ("before the start", false, place(&|o| o.start_a_ms = -5000)),
        ("enters before the start", false, place(&|o| o.start_b_ms = i32::MIN)),
        ("behind the end", false, place(&|o| o.start_a_ms = i32::MAX)),
        ("enters behind the end", false, place(&|o| o.start_b_ms = i32::MAX)),
        ("no length", false, place(&|o| o.duration_ms = 0)),
        ("less than no length", false, place(&|o| o.duration_ms = -1)),
        ("other songs", false, place(&|o| o.track_a_uri = "spotify:track:x".into())),
        ("no songs", false, place(&|o| (o.track_a_uri, o.track_b_uri) = Default::default())),
        (
            "a preset nobody knows",
            false,
            with(&|r| {
                r.preset = Some(TransitionPresetData { id: TransitionPreset::from_i32(999), ..Default::default() });
            }),
        ),
        ("no preset", true, with(&|r| r.preset = None)),
        ("starts a moment before the end", false, place(&|o| (o.start_a_ms, o.duration_ms) = (6900, i32::MAX))),
        ("a tempo without end", true, place(&|o| (o.is_beatmatched, o.bpm_a) = (true, f32::MIN_POSITIVE))),
        (
            "far too many points",
            true,
            look(&|p| p.volume_out_curve = (0..50_000).map(|i| point((i % 7) as f32 / 7.0, (i % 2) as f32)).collect()),
        ),
        (
            "every effect with a tempo that is far too high",
            true,
            with(&|r| {
                let (o, p) = (r.overlap.as_mut().unwrap(), r.preset.as_mut().unwrap());
                (o.is_beatmatched, o.bpm_a) = (true, 1e30);
                p.fx_style_override = Some(FxEffectStyle::Echo1OutEnd);
                p.looping_style_override = Some(LoopingStyle::HalvingEnd);
            }),
        ),
        ("longer than both songs", true, place(&|o| o.duration_ms = i32::MAX)),
        (
            "tempos that are none",
            true,
            place(&|o| {
                (o.is_beatmatched, o.bpm_a, o.speed_a, o.speed_b) = (true, f32::NAN, Some(0.0), Some(f32::INFINITY));
            }),
        ),
        (
            "styles nobody knows",
            true,
            look(&|p| {
                p.volume_style_override = Some(VolumeStyle::from_i32(999));
                p.eq_style_override = Some(EqStyle::from_i32(-1));
                p.filter_fx_style_override = Some(FilterFxStyle::from_i32(999));
                p.fx_style_override = Some(FxEffectStyle::from_i32(i32::MIN));
                p.looping_style_override = Some(LoopingStyle::from_i32(77));
            }),
        ),
        (
            "curves without sense",
            true,
            look(&|p| {
                p.filter_fx_style_override = Some(FilterFxStyle::FilterInFilterOut);
                for curve in
                    [&mut p.volume_out_curve, &mut p.volume_in_curve, &mut p.eq_out_curve, &mut p.filter_in_curve]
                {
                    *curve = wild.clone();
                }
            }),
        ),
    ];
    let running = cases.map(|(name, overlaps, recipe)| {
        tokio::task::spawn_blocking(move || {
            let low = |hz: f64| wav(SONG, move |t| (TAU * hz * t).sin() * 0.3);
            let mut s = Stage::new(&[("a", low(700.0)), ("b", low(1900.0))]);
            s.begin(Some(&recipe));
            // With an overlap the second one ends after 8 s, else after 14 s.
            let sound = s.hear(SONG + if overlaps { 0.9 } else { 2.0 });
            s.deck.player().sync();
            let state = s.deck.state();
            assert_eq!((state.starts, state.failures), (2, 0), "{name}: {state:?}");
            // Two songs of 0.3 and an echo half as loud: far below the place where the limiter would hide a burst.
            let most = sound.iter().fold(0.0, |m: f32, v| if v.is_finite() { m.max(v.abs()) } else { f32::INFINITY });
            assert!(most < 0.76, "{name}: {most}");
            let early = (1..20).any(|i| level(&sound, LEAVE + f64::from(i) * 0.2, 1900.0) > 0.02);
            assert_eq!(early, overlaps, "{name}");
            assert!(level(&sound, SONG + 0.8, 1900.0) > 0.25, "{name}");
        })
    });
    for one in running {
        one.await.unwrap();
    }
}
