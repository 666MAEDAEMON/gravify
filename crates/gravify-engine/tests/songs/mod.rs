//! Invented songs whose tempo, key, beginning and end are known exactly, and what is heard when one of them goes over
//! into the next: both players, without a device, as fast as they can work.
#![allow(dead_code)]

use gravify_audio::stream::{Later, Notify};
use gravify_audio::{Manual, Reader};
use gravify_engine::deck::{Deck, Playback};
use gravify_engine::mix::{at_paces, recipe_to_blend};
use gravify_engine::own::{OwnDeck, Shelf, ShelfOpen};
use gravify_engine::queue::{From as QueueFrom, Item};
use gravify_model::*;
use std::collections::HashMap;
use std::f64::consts::TAU;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const RATE: usize = 44_100;

#[derive(Clone, Copy)]
pub enum End {
    /// It gets quieter for so many seconds, and so many are silent.
    Fade(f64, f64),
    /// It stops, and so many seconds are silent.
    Stop(f64),
}

/// From a second on: how loud (dB), and whether there are drums.
pub type Part = (f64, f64, bool);

#[derive(Clone)]
pub struct Made {
    pub name: &'static str,
    pub seconds: f64,
    /// 0 is a song without a beat.
    pub bpm: f64,
    /// Where the first bar begins. Before it is silence.
    pub first: f64,
    pub key: &'static str,
    pub parts: &'static [Part],
    pub end: End,
}

fn noise(n: usize) -> f64 {
    let x = (n as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let x = (x ^ x >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    f64::from((x ^ x >> 27) as i32) / f64::from(i32::MAX)
}

impl Made {
    pub fn uri(&self) -> Uri {
        Uri::track(self.name)
    }

    fn root(&self) -> f64 {
        let key = key_tempo::PitchKey::from_camelot(self.key).unwrap_or(key_tempo::PitchKey::new(0, false));
        261.63 * 2f64.powf(f64::from(key.root) / 12.0)
    }

    /// How loud it is at a second.
    pub fn gain(&self, t: f64) -> f64 {
        let part = self.parts.iter().rev().find(|p| p.0 <= t - self.first);
        let Some(part) = part.filter(|_| t >= self.first) else { return 0.0 };
        let end = match self.end {
            End::Fade(long, silent) => ((self.seconds - silent - t) / long).clamp(0.0, 1.0),
            End::Stop(silent) => f64::from(u8::from(t < self.seconds - silent)),
        };
        10f64.powf(part.1 / 20.0) * end
    }

    fn drums(&self, t: f64) -> bool {
        self.bpm > 0.0 && self.parts.iter().rev().find(|p| p.0 <= t - self.first).is_some_and(|p| p.2)
    }

    /// One channel. A bar of drums and a bar of tones are made once and laid one after the other.
    pub fn samples(&self) -> Vec<f32> {
        let rate = RATE as f64;
        let beat = 60.0 / if self.bpm > 0.0 { self.bpm } else { 60.0 };
        let long = (4.0 * beat * rate).ceil() as usize + 1;
        let minor = self.key.ends_with('A');
        let root = self.root();
        let bar = |i: usize| {
            let t = i as f64 / rate;
            let (n, dt) = ((t / beat) as usize, t % beat);
            let half = (t + beat / 2.0) % beat;
            let kick = (TAU * (48.0 * dt + 2.6 * (1.0 - (-dt * 35.0).exp()))).sin() * (-dt * 11.0).exp() * 0.55;
            let snare = if n % 2 == 1 { noise(i) * (-dt * 22.0).exp() * 0.16 } else { 0.0 };
            let hat = (noise(i) - noise(i + 1)) * (-half * 55.0).exp() * 0.07;
            let edge = (t.min(4.0 * beat - t) / 0.01).clamp(0.0, 1.0);
            let third = root * 2f64.powf(if minor { 3.0 } else { 4.0 } / 12.0);
            let tone =
                |hz: f64| (TAU * hz * t).sin() + 0.5 * (TAU * 2.0 * hz * t).sin() + 0.2 * (TAU * 5.0 * hz * t).sin();
            let tones = tone(root) + tone(third) + tone(root * 1.4983);
            let bass = (TAU * root / 4.0 * t).sin() * 0.2;
            ((kick + snare + hat) as f32, ((tones * 0.045 + bass) * edge) as f32)
        };
        let bars: (Vec<f32>, Vec<f32>) = (0..long).map(bar).unzip();
        (0..(self.seconds * rate) as usize)
            .map(|i| {
                let t = i as f64 / rate;
                let gain = self.gain(t);
                if gain == 0.0 {
                    return 0.0;
                }
                let into = i as f64 - self.first * rate;
                let at = (into % (4.0 * beat * rate)) as usize;
                let drums = if self.drums(t) { bars.0[at] } else { 0.0 };
                ((drums + bars.1[at]) as f64 * gain) as f32
            })
            .collect()
    }

    /// What the service would know about it.
    pub fn audio(&self, samples: &[f32]) -> TrackAudioInfo {
        let key = key_tempo::PitchKey::from_camelot(self.key).unwrap();
        let mut out = TrackAudioInfo {
            bpm: (self.bpm > 0.0).then_some(self.bpm),
            key: Some(MusicalKey {
                standard_key: key.note_name().into(),
                minor: key.minor,
                camelot: self.key.into(),
                color: "".into(),
            }),
            ..Default::default()
        };
        out.set_waveform(waveform(samples));
        out
    }
}

/// Three bands in steps of 20 ms, with numbers of the size that the service sends.
pub fn waveform(samples: &[f32]) -> ThreeBandWaveform {
    let pass = |hz: f64| 1.0 - (-TAU * hz / RATE as f64).exp();
    let (slow, fast) = (pass(200.0), pass(2500.0));
    let (mut low, mut mid) = ([0.0f64; 2], [0.0f64; 2]);
    let mut out = ThreeBandWaveform { sample_rate: RATE as i32, sample_window_ms: 20, ..Default::default() };
    for bin in samples.chunks(RATE / 50) {
        let mut sums = [0.0f64; 3];
        for x in bin.iter().map(|x| f64::from(*x)) {
            low[0] += (x - low[0]) * slow;
            low[1] += (low[0] - low[1]) * slow;
            mid[0] += (x - mid[0]) * fast;
            mid[1] += (mid[0] - mid[1]) * fast;
            for (sum, v) in sums.iter_mut().zip([low[1], mid[1] - low[1], x - mid[1]]) {
                *sum += v * v;
            }
        }
        let level = |sum: f64| ((sum / bin.len() as f64).sqrt() * 420.0).round().min(255.0) as i32;
        out.lows.push(level(sums[0]));
        out.mids.push(level(sums[1]));
        out.highs.push(level(sums[2]));
    }
    out.with_maxima()
}

pub fn wav(samples: &[f32], channels: u16) -> Vec<u8> {
    let data: Vec<u8> = samples.iter().flat_map(|x| ((x.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()).collect();
    let (size, rate, frame) = (data.len() as u32, RATE as u32, u32::from(channels) * 2);
    let mut out = [b"RIFF".as_slice(), &(36 + size).to_le_bytes(), b"WAVEfmt ", &16u32.to_le_bytes()].concat();
    out.extend([1, 0, channels as u8, 0]);
    out.extend([rate.to_le_bytes(), (rate * frame).to_le_bytes()].concat());
    out.extend([frame as u8, 0, 16, 0]);
    out.extend([b"data".as_slice(), &size.to_le_bytes(), &data].concat());
    out
}

fn stereo(samples: &[f32]) -> Vec<f32> {
    samples.iter().flat_map(|x| [*x; 2]).collect()
}

/// A song with everything that is needed to play it.
pub struct Ready {
    pub made: Made,
    pub audio: TrackAudioInfo,
    pub file: Arc<[u8]>,
    /// As long, and silent.
    pub quiet: Arc<[u8]>,
    pub ms: u64,
}

impl Ready {
    pub fn new(made: Made) -> Self {
        let samples = made.samples();
        let file = wav(&stereo(&samples), 2).into();
        let quiet = wav(&vec![0.0; samples.len() * 2], 2).into();
        Self { audio: made.audio(&samples), ms: (made.seconds * 1000.0) as u64, file, quiet, made }
    }
}

struct Memory(HashMap<String, Arc<[u8]>>);

impl Shelf for Memory {
    fn open(&self, item: &Uri, _: Notify, _: Option<&gravify_api::Offer>) -> Option<Later<ShelfOpen>> {
        let data = self.0.get(item.as_str())?.clone();
        Some(Box::pin(async move { ShelfOpen::Found(Reader::memory(data).into()) }))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Player {
    Borrowed,
    Own,
}

/// `seconds` of sound from `from_ms` of the first song on.
pub fn render(
    player: Player,
    songs: [(&Arc<[u8]>, Uri, u64); 2],
    recipe: Option<&TransitionRecipe>,
    from_ms: u64,
    seconds: f64,
) -> Vec<f32> {
    let frames = (seconds * RATE as f64) as usize;
    match player {
        Player::Borrowed => {
            let dir = tempfile::tempdir().unwrap();
            let readers = [0, 1].map(|i| {
                let path = dir.path().join(format!("{i}.wav"));
                std::fs::write(&path, songs[i].0).unwrap();
                rustify_audio::StreamDecoder::file(&path).unwrap()
            });
            let lengths = [songs[0].2, songs[1].2];
            let mapped = recipe.map(|r| recipe_to_blend(r, lengths[0], lengths[1]));
            let blend = mapped.and_then(|m| m.blend).map(|b| at_paces(b, [1.0; 2]));
            let ways = [rustify_audio::Way::PLAIN; 2];
            rustify_audio::render_blend(readers, ways, lengths, blend, from_ms, RATE as u32, frames)
        }
        Player::Own => {
            let tokio = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
            let files = songs.iter().map(|s| (s.1.as_str().to_owned(), s.0.clone())).collect();
            let (shelves, mut out) = (vec![Arc::new(Memory(files)) as Arc<dyn Shelf>], None);
            let output = |feed| {
                let (manual, output) = Manual::start(feed);
                out = Some(manual);
                (output, None)
            };
            let mut deck = OwnDeck::new(shelves, tokio.handle().clone(), 1.0, RATE as u32, output, || {}).unwrap();
            let out = out.unwrap();
            let item = |i: usize| Item {
                queued_by: None,
                uid: format!("{i}").into(),
                uri: songs[i].1.clone(),
                from: QueueFrom::Context,
            };
            deck.apply(&Playback { level: None, ..Playback::default() });
            deck.load(&item(0), None, from_ms, true);
            deck.set_transition(recipe);
            deck.follow(Some((&item(1), None)));
            let (open, began) = (deck.player().next_is_open(), Instant::now());
            while !open() {
                assert!(began.elapsed() < Duration::from_secs(20), "the next song is not opened");
                std::thread::sleep(Duration::from_millis(1));
            }
            let mut all = vec![0.0; frames * 2];
            for block in all.chunks_mut(1000) {
                let began = Instant::now();
                while out.waiting() < block.len() / 2 {
                    assert!(began.elapsed() < Duration::from_secs(20), "no sound");
                    std::thread::sleep(Duration::from_micros(200));
                }
                out.take(block);
            }
            all
        }
    }
}

/// What is heard of a transition, in numbers. Levels are in dB.
#[derive(Clone, Debug, Default)]
pub struct Heard {
    /// Seconds in which both songs are heard and neither is more than 12 dB quieter than the other.
    pub both: f64,
    /// The same without the bass, of which only one of them may have any.
    pub over: f64,
    /// Seconds in which both have bass, not more than 10 dB apart.
    pub basses: f64,
    /// How loud it is before, on average meanwhile, at the quietest second meanwhile, and after.
    pub levels: [f64; 4],
}

#[derive(Clone, Copy, PartialEq)]
enum Range {
    All,
    Bass,
    /// Voices, tones and cymbals: what tells one song from another.
    Over,
}

const STEP: usize = RATE / 10;

/// The level of each tenth of a second, over a window of four of them.
fn levels(sound: &[f32], range: Range) -> Vec<f64> {
    let pass = 1.0 - (-TAU * if range == Range::Over { 250.0 } else { 110.0 } / RATE as f64).exp();
    let mut z = [0.0f64; 3];
    let squares: Vec<f64> = sound
        .chunks(2 * STEP)
        .map(|part| {
            part.iter()
                .step_by(2)
                .map(|x| {
                    let mut x = f64::from(*x);
                    for z in z.iter_mut().filter(|_| range != Range::All) {
                        *z += (x - *z) * pass;
                        x = if range == Range::Over { x - *z } else { *z };
                    }
                    x * x
                })
                .sum::<f64>()
                / STEP as f64
        })
        .collect();
    (0..squares.len())
        .map(|i| {
            let part = &squares[i.saturating_sub(2)..(i + 2).min(squares.len())];
            10.0 * (part.iter().sum::<f64>() / part.len() as f64).max(1e-12).log10()
        })
        .collect()
}

fn mean(levels: &[f64]) -> f64 {
    let sum: f64 = levels.iter().map(|l| 10f64.powf(l / 10.0)).sum();
    10.0 * (sum / levels.len().max(1) as f64).max(1e-12).log10()
}

/// Plays the first song alone, the second alone and both, always with the same transition.
pub fn hear(player: Player, a: &Ready, b: &Ready, recipe: Option<&TransitionRecipe>) -> Heard {
    let o = recipe.and_then(|r| r.overlap.clone()).filter(|o| o.duration_ms > 0);
    let (leave, length) = o.map_or((a.ms, 0), |o| (o.start_a_ms as u64, o.duration_ms as u64));
    let from = leave.saturating_sub(5000);
    let before = (leave - from) as f64 / 1000.0;
    let long = length as f64 / 1000.0;
    let seconds = before + long + 6.0;
    let run = |x: &Arc<[u8]>, y: &Arc<[u8]>| {
        render(player, [(x, a.made.uri(), a.ms), (y, b.made.uri(), b.ms)], recipe, from, seconds)
    };
    let (old, new, all) = std::thread::scope(|s| {
        let old = s.spawn(|| run(&a.file, &b.quiet));
        let new = s.spawn(|| run(&a.quiet, &b.file));
        let all = run(&a.file, &b.file);
        (old.join().unwrap(), new.join().unwrap(), all)
    });
    let count = |range: Range, apart: f64, floor: f64| {
        let (x, y) = (levels(&old, range), levels(&new, range));
        x.iter().zip(&y).filter(|(x, y)| (**x - **y).abs() <= apart && x.min(**y) > floor).count() as f64 / 10.0
    };
    let sum = levels(&all, Range::All);
    let part = |from: f64, to: f64| &sum[(from * 10.0).max(0.0) as usize..((to * 10.0) as usize).min(sum.len())];
    let during = part(before, before + long.max(1.0));
    let quietest = during.windows(10.min(during.len())).map(mean).fold(f64::INFINITY, f64::min);
    Heard {
        both: count(Range::All, 12.0, -42.0),
        over: count(Range::Over, 12.0, -50.0),
        basses: count(Range::Bass, 10.0, -36.0),
        levels: [
            mean(part(before - 4.0, before)),
            mean(during),
            quietest,
            mean(part(before + long + 1.0, before + long + 6.0)),
        ],
    }
}

/// What gravify does between the two of itself.
pub fn auto(a: &Ready, b: &Ready) -> Option<TransitionRecipe> {
    let mix = PlaylistItemMix::default();
    let (x, y) = (a.made.uri(), b.made.uri());
    let side =
        |uri, long_ms, audio| Side { uri, uid: "", long_ms, mix: &mix, audio, tune: Default::default(), album: None };
    auto_mix(&side(&x, a.ms, Some(&a.audio)), &side(&y, b.ms, Some(&b.audio)), 0)
}

/// How far the beats of the two songs are apart at most while both play, in ms. `None` without a beat.
pub fn apart(a: &Made, b: &Made, recipe: &TransitionRecipe) -> Option<f64> {
    let o = recipe.overlap.as_ref().filter(|_| a.bpm > 0.0 && b.bpm > 0.0)?;
    let speed = o.speed_b.filter(|_| o.is_beatmatched).map_or(1.0, f64::from);
    let long = f64::from(o.duration_ms) / 1000.0;
    // When the beats of a song come, counted from the start of the overlap.
    let beats = |song: &Made, from: i32, speed: f64| {
        let (beat, from) = (60.0 / song.bpm, f64::from(from) / 1000.0);
        let n = ((from - song.first) / beat).ceil() as i64;
        (n..)
            .map(move |n| (song.first + n as f64 * beat - from) / speed)
            .take_while(move |t| *t < long)
            .collect::<Vec<_>>()
    };
    let (x, y) = (beats(a, o.start_a_ms, 1.0), beats(b, o.start_b_ms, speed));
    // The faster of the two may have a beat between two of the other, half or double tempo.
    let (few, many) = if x.len() <= y.len() { (x, y) } else { (y, x) };
    let near = |t: &f64| many.iter().map(|m| (m - t).abs() * 1000.0).fold(f64::INFINITY, f64::min);
    // One at the very edge may have its partner outside.
    let inner = few.iter().filter(|t| (0.2..long - 0.2).contains(*t));
    inner.map(near).max_by(f64::total_cmp)
}

/// Songs with the tempos of the list that sounded as if nothing was mixed.
pub fn list() -> Vec<Made> {
    const FULL: &[Part] = &[(0.0, 0.0, true)];
    let song = |name, seconds, bpm, first, key, parts, end| Made { name, seconds, bpm, first, key, parts, end };
    vec![
        song("s125", 150.0, 125.0, 0.05, "8A", FULL, End::Fade(14.0, 1.0)),
        song("s115", 140.0, 115.0, 0.4, "8B", &[(0.0, -14.0, false), (8.348, 0.0, true)], End::Stop(3.0)),
        song("s116", 150.0, 116.0, 0.1, "9A", &[(0.0, 0.0, true), (132.414, -20.0, false)], End::Stop(1.5)),
        song("s129", 160.0, 129.0, 0.3, "3B", &[(0.0, -22.0, false), (22.326, 0.0, true)], End::Fade(10.0, 0.5)),
        song("s103", 145.0, 103.0, 0.02, "5A", FULL, End::Stop(0.2)),
        song("s71", 150.0, 71.0, 0.6, "5A", &[(0.0, -9.0, false), (13.521, 0.0, true)], End::Fade(12.0, 2.0)),
        song("s110", 150.0, 110.0, 0.15, "10B", &[(0.0, 0.0, true), (109.091, -5.0, true)], End::Stop(0.5)),
        song("s118", 150.0, 118.0, 1.0, "9B", FULL, End::Stop(0.4)),
    ]
}
