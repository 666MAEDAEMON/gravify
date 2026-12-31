//! The same transitions of a mixed playlist on both decks, without sound and with made-up songs. The borrowed one is a
//! box here: it gets the recipe through [`Deck::set_transition`], its silent output takes as long as the song does, and
//! what comes out is measured with its peak meter. Ours gives its frames to the test, so it is the same every time.

use gravify_audio::stream::{Later, Notify};
use gravify_audio::{Manual, Reader};
use gravify_engine::borrowed::BorrowedDeck;
use gravify_engine::deck::{Deck, DeckState, Playback};
use gravify_engine::own::{OwnDeck, Shelf, ShelfOpen};
use gravify_engine::queue::{From as QueueFrom, Item};
use gravify_model::*;
use rustify_audio::GrowingAudio;
use rustify_core::auth::{TokenAnswer, TokenSource};
use rustify_core::{AudioCache, AuthSession, SpotifyError};
use rustify_player::{LabOpen, LabStream, Player as BorrowedPlayer};
use std::collections::HashMap;
use std::f64::consts::TAU;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

const RATE: u32 = 44100;

/// A FLAC file that holds its samples as they are, because the borrowed player reads no WAV.
fn flac(samples: &[[i16; 2]]) -> Vec<u8> {
    const BLOCK: usize = 4096;
    let crc = |bytes: &[u8], bits: u32, poly: u32| {
        let top = 1 << (bits - 1);
        bytes.iter().fold(0u32, |c, b| {
            (0..8).fold(c ^ u32::from(*b) << (bits - 8), |c, _| if c & top > 0 { c << 1 ^ poly } else { c << 1 })
                & ((1 << bits) - 1)
        })
    };
    let mut out = b"fLaC\x80\0\0\x22".to_vec();
    out.extend((BLOCK as u16).to_be_bytes().repeat(2));
    out.extend([0; 6]);
    let info = u64::from(RATE) << 44 | 1 << 41 | 15 << 36 | samples.len() as u64;
    out.extend(info.to_be_bytes());
    out.extend([0; 16]);
    for (n, block) in samples.chunks(BLOCK).enumerate() {
        let start = out.len();
        out.extend([0xff, 0xf8, 0x79, 0x18]);
        match n as u32 {
            n @ 0..0x80 => out.push(n as u8),
            n @ 0x80..0x800 => out.extend([0xc0 | (n >> 6) as u8, 0x80 | (n & 63) as u8]),
            n => out.extend([0xe0 | (n >> 12) as u8, 0x80 | (n >> 6 & 63) as u8, 0x80 | (n & 63) as u8]),
        }
        out.extend((block.len() as u16 - 1).to_be_bytes());
        out.push(crc(&out[start..], 8, 0x07) as u8);
        for side in 0..2 {
            out.push(2);
            out.extend(block.iter().flat_map(|f| f[side].to_be_bytes()));
        }
        out.extend((crc(&out[start..], 16, 0x8005) as u16).to_be_bytes());
    }
    out
}

/// A song of one tone, or of a wave that somebody else knows.
fn song(seconds: f64, wave: impl Fn(f64) -> f64) -> Arc<Vec<u8>> {
    let at = |i: usize| (wave(i as f64 / f64::from(RATE)) * 32767.0) as i16;
    Arc::new(flac(&(0..(seconds * f64::from(RATE)) as usize).map(|i| [at(i); 2]).collect::<Vec<_>>()))
}

fn tone(hz: f64, gain: f64) -> impl Fn(f64) -> f64 {
    move |t| (TAU * hz * t).sin() * gain
}

struct Nobody;

impl TokenSource for Nobody {
    fn token(&self) -> TokenAnswer<'_> {
        Box::pin(async { Err(SpotifyError::MissingToken) })
    }
    fn replace(&self, _: String) -> TokenAnswer<'_> {
        Box::pin(async { Err(SpotifyError::MissingToken) })
    }
}

type Songs = Arc<HashMap<String, Arc<Vec<u8>>>>;

struct Memory(Songs);

impl Shelf for Memory {
    fn open(&self, item: &Uri, _: Notify, _: Option<&gravify_api::Offer>) -> Option<Later<ShelfOpen>> {
        let data: Arc<[u8]> = self.0.get(item.as_str())?.as_slice().into();
        Some(Box::pin(async move { ShelfOpen::Found(Reader::memory(data).into()) }))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Borrowed,
    Own,
}

/// The deck, how loud it is, and whether its next song is open.
type Parts = (Box<dyn Deck>, Box<dyn Fn() -> f32>, Box<dyn Fn() -> bool>);

struct Rig {
    deck: Box<dyn Deck>,
    ear: Box<dyn Fn() -> f32>,
    songs: Vec<(Item, PlaylistItemContent)>,
    /// The output of our own one.
    out: Option<Manual>,
    /// Whether the next song is open.
    ready: Box<dyn Fn() -> bool>,
    _dir: tempfile::TempDir,
}

impl Rig {
    fn new(kind: Kind, songs: &[(Arc<Vec<u8>>, u64)]) -> Self {
        let uri = |n: usize| Uri::track(["a", "b", "c"][n]);
        let files: Songs =
            Arc::new(songs.iter().enumerate().map(|(n, s)| (uri(n).as_str().to_owned(), s.0.clone())).collect());
        let dir = tempfile::tempdir().unwrap();
        let mut manual = None;
        let (deck, ear, ready): Parts = match kind {
            Kind::Borrowed => {
                rustify_audio::set_silent_output(true);
                let cache = AudioCache::new(dir.path(), 64 << 20);
                let shared = cache.clone();
                let open: LabOpen = Arc::new(move |uri: &str, _| {
                    let (data, cache, uri) = (files.get(uri).cloned(), shared.clone(), uri.to_owned());
                    Box::pin(async move {
                        let data = data.ok_or(SpotifyError::MissingToken)?;
                        // It takes the next song from there.
                        let _ = cache.put(&uri, 16, &data);
                        let audio = GrowingAudio::in_memory();
                        audio.push(&data).map_err(SpotifyError::Io)?;
                        audio.finish();
                        Ok(LabStream::Growing(16, audio))
                    })
                });
                let session = AuthSession::from_source(None, Arc::new(Nobody));
                let wait = Duration::from_secs(10);
                let (id, none) = ("0".repeat(40), Arc::new(|_: &str| None));
                let player = BorrowedPlayer::spawn_lab(session, cache.clone(), id, none, open, wait, wait, wait);
                let ear = player.clone();
                let deck = BorrowedDeck::new(player, cache, 1.0, || {});
                (Box::new(deck), Box::new(move || ear.equalizer().output_level()), Box::new(|| true))
            }
            Kind::Own => {
                let tokio = tokio::runtime::Handle::current();
                let out = |feed| {
                    let (out, output) = Manual::start(feed);
                    manual = Some(out);
                    (output, None)
                };
                let deck = OwnDeck::new(vec![Arc::new(Memory(files))], tokio, 1.0, RATE, out, || {}).unwrap();
                let ready = deck.player().next_is_open();
                (Box::new(deck), Box::new(|| 0.0), Box::new(ready))
            }
        };
        let songs = songs.iter().enumerate().map(|(n, (_, duration_ms))| {
            let (uri, duration_ms) = (uri(n), *duration_ms);
            let item = Item { queued_by: None, uid: format!("{n}").into(), uri: uri.clone(), from: QueueFrom::Context };
            (item, PlaylistItemContent::Track(Box::new(Track { uri, duration_ms, ..Track::default() })))
        });
        let mut rig = Self { deck, ear, songs: songs.collect(), out: manual, ready, _dir: dir };
        rig.deck.apply(&Playback { level: None, ..Playback::default() });
        rig
    }

    /// Goes on with the second song like the engine does, from `at_ms` of the first.
    fn begin(&mut self, recipe: Option<&TransitionRecipe>, at_ms: u64) {
        self.deck.load(&self.songs[0].0, Some(&self.songs[0].1), at_ms, true);
        self.deck.set_transition(recipe);
        self.deck.follow(Some((&self.songs[1].0, Some(&self.songs[1].1))));
        // The test may hear faster than anybody else, but not before both songs are open.
        let began = Instant::now();
        while !(self.ready)() {
            assert!(began.elapsed() < Duration::from_secs(20), "the next song is not opened");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// The next few frames of our own deck: how long they are and their peak.
    fn take(&self, out: &Manual) -> (f64, f32) {
        let (mut block, began) = ([0.0f32; 400], Instant::now());
        while out.waiting() < block.len() / 2 {
            assert!(began.elapsed() < Duration::from_secs(20), "no sound");
            std::thread::sleep(Duration::from_millis(1));
        }
        out.take(&mut block);
        ((block.len() / 2) as f64 / f64::from(RATE), block.iter().fold(0.0, |a, b| a.max(b.abs())))
    }

    /// Looks at the deck for so long. Tells the time since `zero` ms of the first song were heard, which is known as long
    /// as that one is shown, the state and the peak of the last block.
    fn watch(&mut self, seconds: f64, zero: f64) -> Vec<(f64, DeckState, f32)> {
        let (began, mut all, mut heard) = (Instant::now(), Vec::new(), 0.0);
        while let Some(out) = self.out.as_ref().filter(|_| heard < seconds) {
            let (more, peak) = self.take(out);
            heard += more;
            all.push((heard, self.deck.state(), peak));
        }
        while self.out.is_none() && began.elapsed().as_secs_f64() < seconds {
            std::thread::sleep(Duration::from_millis(4));
            let state = self.deck.state();
            all.push((began.elapsed().as_secs_f64(), state, (self.ear)()));
        }
        // The clock of the wall against the position of the first song, in the middle of all looks.
        let first = self.songs[0].0.uri.clone();
        let mut offsets: Vec<f64> = all
            .iter()
            .filter(|(_, s, _)| s.uri.as_ref() == Some(&first) && s.starts == 1 && !s.loading && s.position_ms > 0)
            .map(|(t, s, _)| t - (s.position_ms as f64 - zero) / 1000.0 / f64::from(s.speed))
            .collect();
        offsets.sort_by(f64::total_cmp);
        let offset = offsets.get(offsets.len() / 2).copied().unwrap_or_default();
        all.into_iter().map(|(t, s, l)| (t - offset, s, l)).collect()
    }
}

/// The highest peak of each 50 ms from `from` to `to`.
fn levels(looks: &[(f64, DeckState, f32)], from: f64, to: f64) -> Vec<f32> {
    let mut all = vec![0.0f32; ((to - from) * 20.0).round() as usize];
    for (t, _, level) in looks {
        if let Some(l) = all.get_mut(((t - from) * 20.0).floor() as usize).filter(|_| *t >= from) {
            *l = l.max(*level);
        }
    }
    all
}

fn recipe(overlap: TransitionOverlap, preset: TransitionPresetData) -> TransitionRecipe {
    let [a, b] = ["a", "b"].map(|s| Uri::track(s).as_str().into());
    TransitionRecipe {
        overlap: Some(TransitionOverlap { track_a_uri: a, track_b_uri: b, ..overlap }),
        preset: Some(preset),
        is_preset_id_override: true,
        ..Default::default()
    }
}

const START: f64 = 4.0;
const LENGTH: f64 = 4.0;

fn overlap() -> TransitionOverlap {
    TransitionOverlap { start_a_ms: 4000, start_b_ms: 1000, duration_ms: 4000, bpm_a: 120.0, ..Default::default() }
}

fn run(
    kind: Kind,
    a: &Arc<Vec<u8>>,
    b: &Arc<Vec<u8>>,
    r: &TransitionRecipe,
    seconds: f64,
) -> Vec<(f64, DeckState, f32)> {
    let mut rig = Rig::new(kind, &[(a.clone(), 12_000), (b.clone(), 30_000)]);
    rig.begin(Some(r), 2500);
    rig.watch(seconds, START * 1000.0)
}

/// The borrowed player has only an output that works in real time, and on a busy PC that one runs dry now and then, or a
/// look at its level comes too late, so it gets three attempts. Ours gives the same frames every time and gets one where
/// the two are not compared with each other.
async fn soon<F: std::future::Future<Output = Result<(), String>>>(attempt: impl Fn() -> F) {
    // Each has two players and needs about two threads to keep time.
    static AT_ONCE: LazyLock<tokio::sync::Semaphore> = LazyLock::new(|| {
        let threads = std::thread::available_parallelism().map_or(2, |n| n.get());
        tokio::sync::Semaphore::new((threads / 2).clamp(1, 8))
    });
    let mut wrong = String::new();
    for _ in 0..3 {
        let _turn = AT_ONCE.acquire().await.unwrap();
        match attempt().await {
            Ok(()) => return,
            Err(what) => wrong = what,
        }
    }
    panic!("{wrong}");
}

/// Both decks at once.
async fn both(a: Arc<Vec<u8>>, b: Arc<Vec<u8>>, r: TransitionRecipe, seconds: f64) -> [Vec<(f64, DeckState, f32)>; 2] {
    let handle = tokio::runtime::Handle::current();
    let [old, own] = [Kind::Borrowed, Kind::Own].map(|kind| {
        let (a, b, r, handle) = (a.clone(), b.clone(), r.clone(), handle.clone());
        std::thread::spawn(move || {
            let _in = handle.enter();
            run(kind, &a, &b, &r, seconds)
        })
    });
    let join = |t: std::thread::JoinHandle<_>| tokio::task::block_in_place(|| t.join().unwrap());
    [join(old), join(own)]
}

fn full() -> TransitionPresetData {
    TransitionPresetData {
        id: TransitionPreset::SimpleFade,
        volume_style_override: Some(VolumeStyle::FullOverlap),
        ..Default::default()
    }
}

/// The level of the old and of the new song in parts of the level of the file, every 50 ms, on both decks. The clocks
/// of the outputs and of the test differ by less than one such step, so the closest of three is taken.
async fn alike(cases: Vec<(&'static str, TransitionPresetData, f64)>) {
    let mut running = Vec::new();
    for (name, preset, hz) in cases {
        for old_one in [true, false] {
            let preset = preset.clone();
            running.push(tokio::spawn(soon(move || {
                let preset = preset.clone();
                async move {
                    let (quiet, sounds) = (song(30.0, |_| 0.0), song(30.0, tone(hz, 0.25)));
                    let (a, b) = if old_one { (sounds, quiet) } else { (quiet, sounds) };
                    let looks = both(a, b, recipe(overlap(), preset), 1.5 + LENGTH + 1.0).await;
                    let [borrowed, own] = looks.each_ref().map(|l| levels(l, -0.5, LENGTH + 0.5));
                    for i in 1..borrowed.len() - 1 {
                        let off = |a: &[f32], b: &[f32]| {
                            (i - 1..=i + 1).map(|j| (a[i] - b[j]).abs() * 4.0).fold(f32::INFINITY, f32::min)
                        };
                        if off(&own, &borrowed).min(off(&borrowed, &own)) > 0.1 {
                            let at = i as f64 * 0.05 - 0.5;
                            let levels = (borrowed[i], own[i]);
                            return Err(format!("{name}, old {old_one}, {hz} Hz at {at:.2}: {levels:?}"));
                        }
                    }
                    for (looks, kind) in looks.iter().zip([Kind::Borrowed, Kind::Own]) {
                        let Some((t, s, _)) = looks.iter().find(|l| l.1.starts == 2) else {
                            return Err(format!("{name} {kind:?}: only one song"));
                        };
                        let at = s.position_ms as f64 / 1000.0;
                        if t.abs() > 0.15 || (at - 1.0 - t).abs() > 0.1 {
                            assert_eq!(kind, Kind::Borrowed, "{name}: at {at} after {t}");
                            return Err(format!("{name} {kind:?}: at {at} after {t}"));
                        }
                    }
                    Ok(())
                }
            })));
        }
    }
    for one in running {
        one.await.unwrap();
    }
}

/// What both make alike. Where they differ is written down in `docs/spec/audio.md`, section 11.
#[tokio::test(flavor = "multi_thread")]
async fn plain_fades_sound_the_same_on_both() {
    let volume = |v| TransitionPresetData { volume_style_override: Some(v), ..full() };
    alike(vec![
        ("no style", volume(VolumeStyle::None), 700.0),
        ("smooth", volume(VolumeStyle::CrossShape), 700.0),
        ("straight", volume(VolumeStyle::Crossfade), 700.0),
        ("cut", volume(VolumeStyle::Cut), 700.0),
    ])
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_swap_of_the_bass_leaves_the_rest_alone_on_both() {
    let preset = |id| TransitionPresetData { id, ..Default::default() };
    alike(vec![
        ("swap", preset(TransitionPreset::BassSwap), 700.0),
        ("swap", preset(TransitionPreset::BassSwap), 8000.0),
        ("swap at the end", preset(TransitionPreset::BassSwapAtEnd), 8000.0),
        ("filter out", preset(TransitionPreset::FilterFadeOut), 8000.0),
    ])
    .await;
}

/// The moments of the echo and of the phrase.
#[tokio::test(flavor = "multi_thread")]
async fn echo_and_phrase_fall_on_the_same_moments_on_both() {
    let fx = |x| TransitionPresetData { fx_style_override: Some(x), ..full() };
    let looping = |l| TransitionPresetData { looping_style_override: Some(l), ..full() };
    let cases = [
        (fx(FxEffectStyle::EchoHalfOutEnd), 2.0, vec![2.0, 2.25, 2.5, 2.75]),
        (fx(FxEffectStyle::Echo3QCutEnd), 2.0, vec![2.0, 2.375, 2.75, 3.125]),
        (fx(FxEffectStyle::Echo1OutEnd), 2.0, vec![2.0, 2.5, 3.0]),
        (fx(FxEffectStyle::DelayHalfCutEnd), 2.0, vec![2.0, 2.25]),
        (looping(LoopingStyle::OneBeat), 0.2, (0..8).map(|n| 0.2 + f64::from(n) * 0.5).collect()),
        (looping(LoopingStyle::FourBeat), 0.2, vec![0.2, 2.2]),
    ];
    let running = cases.map(|(preset, at, want)| {
        tokio::spawn(soon(move || {
            let (preset, want) = (preset.clone(), want.clone());
            async move {
                let name = format!("{:?} {:?}", preset.fx_style_override, preset.looping_style_override);
                let looks = both(beep(at), song(30.0, |_| 0.0), recipe(overlap(), preset), 1.5 + LENGTH).await;
                for (kind, looks) in [Kind::Borrowed, Kind::Own].iter().zip(&looks) {
                    let got: Vec<f64> = beeps(looks).iter().filter(|b| b.2 > 0.006).map(|b| b.0).collect();
                    // The echo is louder on the borrowed one, so more of its last ones are found.
                    let count = got.len() == want.len() || name.contains("Echo") && got.len() > want.len();
                    if !count || got.iter().zip(&want).any(|(a, b)| (a - b).abs() > 0.07) {
                        assert_eq!(*kind, Kind::Borrowed, "{name}: {got:.2?} instead of {want:.2?}");
                        return Err(format!("{name} {kind:?}: {got:.2?} instead of {want:.2?}"));
                    }
                }
                Ok(())
            }
        }))
    });
    for one in running {
        one.await.unwrap();
    }
}

/// The place of the new song while it follows the tempo of the old one, and that it does not when that is too far away.
#[tokio::test(flavor = "multi_thread")]
async fn the_new_song_is_at_the_same_place_on_both_when_beats_match() {
    let running = [(1.04, 1.04), (0.95, 0.95), (1.2, 1.0f32)].map(|(speed, heard)| {
        tokio::spawn(soon(move || async move {
            let mut r = recipe(overlap(), full());
            if let Some(o) = &mut r.overlap {
                (o.speed_b, o.is_beatmatched, o.duration_bars) = (Some(speed), true, Some(2));
            }
            let quiet = song(30.0, |_| 0.0);
            let looks = both(quiet.clone(), quiet, r, 1.5 + LENGTH + 1.0).await;
            for (kind, looks) in [Kind::Borrowed, Kind::Own].iter().zip(&looks) {
                for at in [1.0, 2.0, 3.0, 3.9] {
                    let Some((t, s, _)) = looks.iter().find(|l| l.0 >= at) else {
                        return Err(format!("{speed} {kind:?}: too short"));
                    };
                    let (got, want) = (s.position_ms as f64 / 1000.0, 1.0 + t * f64::from(heard));
                    if (got - want).abs() > 0.08 {
                        assert_eq!(*kind, Kind::Borrowed, "{speed}: at {got} instead of {want} after {t}");
                        return Err(format!("{speed} {kind:?}: at {got} instead of {want} after {t}"));
                    }
                }
            }
            Ok(())
        }))
    });
    for one in running {
        one.await.unwrap();
    }
}

/// Prints what each deck makes of every kind. Only for a look: `--ignored --nocapture`.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "takes minutes and only prints"]
async fn what_both_do() {
    let say = |name: String, preset: TransitionPresetData, kinds: Vec<Kind>| {
        let handle = tokio::runtime::Handle::current();
        std::thread::spawn(move || {
            let _in = handle.enter();
            let quiet = song(30.0, |_| 0.0);
            let mut text = String::new();
            for kind in kinds {
                for (side, hz) in
                    [("old", 80.0), ("old", 700.0), ("old", 8000.0), ("new", 80.0), ("new", 700.0), ("new", 8000.0)]
                {
                    let sounds = song(30.0, tone(hz, 0.25));
                    let cut = song(12.0, tone(hz, 0.25));
                    let (a, b) = if side == "old" { (&cut, &quiet) } else { (&quiet, &sounds) };
                    let looks = run(kind, a, b, &recipe(overlap(), preset.clone()), 1.5 + LENGTH + 3.0);
                    let l = levels(&looks, -0.5, LENGTH + 2.0);
                    let line: Vec<String> =
                        l.chunks(5).map(|c| format!("{:3.0}", c.iter().fold(0f32, |a, b| a.max(*b)) * 400.0)).collect();
                    let starts = looks
                        .iter()
                        .find(|(_, s, _)| s.starts == 2)
                        .map(|(t, s, _)| (format!("{t:.3}"), s.position_ms));
                    text += &format!("{name:24} {kind:8?} {side} {hz:5} |{}| b {starts:?}\n", line.join(" "));
                }
            }
            print!("{text}");
        })
    };
    let which = std::env::var("KINDS").unwrap_or_default();
    let kinds: Vec<Kind> = match which.as_str() {
        "own" => vec![Kind::Own],
        "borrowed" => vec![Kind::Borrowed],
        _ => vec![Kind::Borrowed, Kind::Own],
    };
    let mut all: Vec<(String, TransitionPresetData)> = Vec::new();
    let with = |f: &dyn Fn(&mut TransitionPresetData)| {
        let mut p = full();
        f(&mut p);
        p
    };
    for id in 0..=22 {
        let id = TransitionPreset::from_i32(id);
        all.push((format!("P {id:?}"), TransitionPresetData { id, ..Default::default() }));
    }
    for v in 0..=11 {
        let v = VolumeStyle::from_i32(v);
        all.push((format!("V {v:?}"), with(&|p| p.volume_style_override = Some(v))));
    }
    for e in (0..=15).filter(|e| ![5, 6].contains(e)) {
        let e = EqStyle::from_i32(e);
        all.push((format!("E {e:?}"), with(&|p| p.eq_style_override = Some(e))));
    }
    for e in 0..=15 {
        let e = FilterFxStyle::from_i32(e);
        all.push((format!("F {e:?}"), with(&|p| p.filter_fx_style_override = Some(e))));
    }
    let curve = |a: f32, b: f32| {
        [(0.0, a), (1.0, b)].map(|(position, value)| TransitionCurvePoint { position, value }).to_vec()
    };
    for (name, a, b) in [("0-1", 0.0, 1.0), ("1-0", 1.0, 0.0), (".5", 0.5, 0.5)] {
        all.push((
            format!("C vol {name}"),
            with(&|p| (p.volume_out_curve, p.volume_in_curve) = (curve(a, b), curve(a, b))),
        ));
        all.push((format!("C eq {name}"), with(&|p| (p.eq_out_curve, p.eq_in_curve) = (curve(a, b), curve(a, b)))));
        for f in [FilterFxStyle::None, FilterFxStyle::FilterOut, FilterFxStyle::LowPassFilterOut] {
            all.push((
                format!("C {f:?} {name}"),
                with(&|p| {
                    p.filter_fx_style_override = Some(f);
                    (p.filter_out_curve, p.filter_in_curve) = (curve(a, b), curve(a, b));
                }),
            ));
        }
    }
    let only = std::env::var("ONLY").unwrap_or_default();
    all.retain(|(name, _)| only.is_empty() || name.starts_with(&only));
    for part in all.chunks(12) {
        let running: Vec<_> = part.iter().map(|(n, p)| say(n.clone(), p.clone(), kinds.clone())).collect();
        running.into_iter().for_each(|t| t.join().unwrap());
    }
}

/// A short tone at a moment after the start of the overlap.
fn beep(at: f64) -> Arc<Vec<u8>> {
    song(12.0, move |t| {
        let t = t - START - at;
        if (0.0..0.03).contains(&t) {
            (TAU * 1000.0 * t).sin() * 0.25
        } else {
            0.0
        }
    })
}

/// From when to when something is heard, in seconds after the start of the overlap, and its peak.
fn beeps(looks: &[(f64, DeckState, f32)]) -> Vec<(f64, f64, f32)> {
    let mut all: Vec<(f64, f64, f32)> = Vec::new();
    for (t, _, level) in looks.iter().filter(|l| l.2 > 0.001) {
        match all.last_mut().filter(|b| t - b.1 < 0.03) {
            Some(b) => (b.1, b.2) = (*t, b.2.max(*level)),
            None => all.push((*t, *t, *level)),
        }
    }
    all
}

/// The same for echo, reverb, phrases and tempo.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "only prints"]
async fn what_both_do_with_time() {
    let which = std::env::var("KINDS").unwrap_or_default();
    let kinds = [Kind::Borrowed, Kind::Own]
        .into_iter()
        .filter(|k| which.is_empty() || format!("{k:?}").to_lowercase() == which);
    let mut threads = Vec::new();
    for kind in kinds {
        let mut run_one = |name: String, preset: TransitionPresetData, old: Arc<Vec<u8>>, beat: Option<f32>| {
            let handle = tokio::runtime::Handle::current();
            threads.push(std::thread::spawn(move || {
                let _in = handle.enter();
                let quiet = song(30.0, |_| 0.0);
                let mut r = recipe(overlap(), preset);
                if let (Some(speed), Some(o)) = (beat, &mut r.overlap) {
                    (o.speed_b, o.is_beatmatched, o.duration_bars) = (Some(speed), true, Some(2));
                }
                let looks = run(kind, &old, &quiet, &r, 1.5 + LENGTH + 5.0);
                let places: Vec<String> = [0.5, 2.0, 3.5, 5.0, 7.0, 8.5]
                    .iter()
                    .filter_map(|at| looks.iter().find(|l| l.0 >= *at))
                    .map(|(t, s, _)| {
                        format!("{:.0}+{:.3}x{:.3}", t * 1000.0, s.position_ms as f64 / 1000.0 - t, s.speed)
                    })
                    .collect();
                if beat.is_some() {
                    println!("{kind:?} {name}: {}", places.join(" "));
                } else {
                    let all = beeps(&looks);
                    let all: Vec<String> =
                        all.iter().map(|(from, to, l)| format!("{from:.2}-{to:.2}:{:.0}", l * 400.0)).collect();
                    println!("{kind:?} {name}: {}", all.join(" "));
                }
            }));
        };
        for x in 1..=11 {
            let x = FxEffectStyle::from_i32(x);
            for at in [2.0, 3.8] {
                run_one(
                    format!("X {x:?} {at}"),
                    TransitionPresetData { fx_style_override: Some(x), ..full() },
                    beep(at),
                    None,
                );
            }
        }
        for l in [1, 2, 3, 5, 8] {
            let l = LoopingStyle::from_i32(l);
            run_one(
                format!("L {l:?}"),
                TransitionPresetData { looping_style_override: Some(l), ..full() },
                beep(0.2),
                None,
            );
        }
        for speed in [1.0, 1.04, 0.95, 1.2] {
            run_one(format!("T {speed}"), full(), beep(0.2), Some(speed));
        }
    }
    threads.into_iter().for_each(|t| t.join().unwrap());
}
