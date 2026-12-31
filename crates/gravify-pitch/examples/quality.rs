//! How well a changed song keeps its sound, in numbers. The music is invented, so it is known exactly how it should
//! sound in another key or tempo.
//!
//! ```text
//! cargo run --release -p gravify-pitch --example quality               # table of this engine
//! quality songs <dir>                                                   # writes the invented music
//! quality table <dir>                                                   # table of files another program made
//! quality render <in.wav> <out.wav> <semitones> <tempo>
//! quality round <song.wav>                                              # there and back again, for real music
//! quality back <song.wav> <changed.wav> <semitones> <tempo>              # only back, from what another program made
//! quality band                                                          # what the resampler leaves of high tones
//! quality like <a.wav> <b.wav>                                          # how much b differs from a
//! ```
//!
//! All WAV files are stereo. Files for `table` are called `<song>_<semitones>_<tempo>.wav`.

use gravify_pitch::{Shifter, Tune, Tuner, Way};
use std::f64::consts::TAU;
use std::path::Path;
use std::sync::OnceLock;

const RATE: f64 = 44_100.0;
const SECONDS: f64 = 8.0;
/// What people use most.
const WAYS: [(i8, f32); 8] = [(1, 1.0), (-1, 1.0), (2, 1.0), (-3, 1.0), (0, 0.75), (0, 0.85), (0, 1.15), (0, 1.25)];
const SONGS: [&str; 8] = ["hits", "chord", "bass", "voice", "mix", "noise", "wide", "loud"];

type Sound = Vec<[f32; 2]>;

// ---------------------------------------------------------------------------------------------------------------------
// Music

struct Dice(u64);

impl Dice {
    /// Evenly from 0 to 1.
    fn roll(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as f64 / (1u64 << 31) as f64
    }
}

/// How a song is heard: `p` times as high, `s` times as fast.
#[derive(Clone, Copy)]
struct How {
    p: f64,
    s: f64,
}

impl How {
    fn frames(self) -> usize {
        (SECONDS / self.s * RATE).round() as usize
    }
}

/// Adds a tone. `hz` and `level` are asked by the place in the song.
fn tone(out: &mut Sound, how: How, start: f64, side: [f64; 2], hz: f64, level: impl Fn(f64) -> f64) {
    if hz * how.p > 21_500.0 {
        return;
    }
    let (sin, cos) = (TAU * hz * how.p / RATE).sin_cos();
    let (mut s, mut c) = start.sin_cos();
    for (i, f) in out.iter_mut().enumerate() {
        let a = level(i as f64 / RATE * how.s);
        f[0] += (s * a * side[0]) as f32;
        f[1] += (s * a * side[1]) as f32;
        (s, c) = (s * cos + c * sin, c * cos - s * sin);
    }
}

fn ramp(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Every tone of the chord, for the exact comparison.
fn partials() -> Vec<(f64, f64, f64, [f64; 2])> {
    let mut dice = Dice(5);
    let mut all = Vec::new();
    for (hz, level, side) in [
        (55.0, 0.25, [1.0, 1.0]),
        (184.99, 0.12, [1.0, 0.6]),
        (220.0, 0.12, [0.5, 1.0]),
        (277.18, 0.1, [0.9, 0.7]),
        (415.3, 0.08, [0.6, 0.9]),
    ] {
        for k in 1..=12 {
            let k = f64::from(k);
            let hz: f64 = hz * k * (1.0 + 0.0002 * k * k).sqrt();
            // Two that are nearer to each other cannot be told apart in a quarter of a second.
            if all.iter().all(|p: &(f64, f64, f64, [f64; 2])| (p.0 - hz).abs() > 12.0) {
                all.push((hz, level / k.powf(1.1), dice.roll() * TAU, side));
            }
        }
    }
    all
}

fn chord(how: How) -> Sound {
    let mut out = vec![[0.0; 2]; how.frames()];
    for (hz, level, start, side) in partials() {
        tone(&mut out, how, start, side, hz, |_| level);
    }
    out
}

fn bass(how: How) -> Sound {
    let mut out = vec![[0.0; 2]; how.frames()];
    let notes = [41.2, 49.0, 55.0, 61.74, 73.42, 65.41, 55.0, 46.25];
    for (n, hz) in notes.iter().cycle().take((SECONDS / 0.4) as usize).enumerate() {
        let begin = n as f64 * 0.4;
        for k in 1..=10 {
            let k = f64::from(k);
            let level = |u: f64| {
                let x = u - begin;
                if x <= 0.0 || x > 0.42 {
                    return 0.0;
                }
                0.4 / k.powf(1.2) * ramp(x / 0.015) * (-x * (1.0 + 0.8 * k)).exp() * ramp((0.42 - x) / 0.04)
            };
            tone(&mut out, how, k * k, [1.0, 1.0], hz * k, level);
        }
    }
    out
}

/// Somebody sings vowels with vibrato. All tones of the voice keep step with each other, as in a throat.
fn voice(how: How) -> Sound {
    let mut out = vec![[0.0; 2]; how.frames()];
    let notes = [196.0, 220.0, 246.94, 293.66, 261.63, 220.0, 174.61, 196.0];
    let vowels = [[730.0, 1090.0, 2440.0], [270.0, 2290.0, 3010.0], [300.0, 870.0, 2240.0], [530.0, 1840.0, 2480.0]];
    let mut turn = 0.0f64;
    for (i, f) in out.iter_mut().enumerate() {
        let u = i as f64 / RATE * how.s;
        let n = (u as usize).min(7);
        let into = u - n as f64;
        let before = notes[n.max(1) - 1];
        let hz = before + (notes[n] - before) * ramp(into / 0.08);
        let hz = hz * (1.0 + 0.03 * ramp((into - 0.15) / 0.2) * (TAU * 5.5 * u).sin());
        turn += hz * how.p / RATE;
        let level = 0.35 * ramp(into / 0.03) * ramp((0.93 - into) / 0.06);
        if level == 0.0 {
            continue;
        }
        let morph = ramp((into - 0.3) / 0.4);
        let (a, b) = (vowels[n % 4], vowels[(n + 1) % 4]);
        let mut sum = 0.0;
        for k in 1..=(5000.0 / hz) as usize {
            let k = k as f64;
            let at = hz * k;
            let shape: f64 = (0..3)
                .map(|j| {
                    let middle = a[j] + (b[j] - a[j]) * morph;
                    let wide = 50.0 + 0.04 * middle;
                    [1.0, 0.5, 0.25][j] / (1.0 + ((at - middle) / wide).powi(2))
                })
                .sum();
            sum += (shape + 0.01) * ramp((5000.0 - at) / 500.0) * (TAU * (turn * k).fract() + 0.3 * k.sqrt()).cos();
        }
        let x = (sum * level) as f32;
        f[0] += x;
        f[1] += x;
    }
    out
}

/// When the drums are hit, in seconds of the song, and which one it is.
fn beats() -> Vec<(f64, usize)> {
    (1..31)
        .map(|n| (0.05 + f64::from(n) * 0.25 + 0.003 * f64::from(n % 5), [0, 2, 1, 2, 0, 3, 1, 2][n as usize % 8]))
        .collect()
}

/// A hit is as long as recorded at any tempo. That is how somebody would play it.
fn hits(how: How) -> Sound {
    let mut out = vec![[0.0; 2]; how.frames()];
    let mut dice = Dice(3);
    for (at, kind) in beats() {
        let hiss: Vec<f64> = (0..20_000).map(|_| dice.roll() * 2.0 - 1.0).collect();
        let begin = at / how.s * RATE;
        for i in begin.ceil() as usize..(begin as usize + 15_000).min(out.len()) {
            let t = (i as f64 - begin) / RATE;
            // The noise in another key, between its samples.
            let place = t * how.p * RATE;
            let j = place as usize;
            let noise = |d: usize| hiss.get(j + d).copied().unwrap_or(0.0);
            let white = noise(0) + (noise(1) - noise(0)) * place.fract();
            let sharp = (noise(1) - noise(0)) * 0.5;
            let x = match kind {
                0 => {
                    let turn = how.p * (48.0 * t + 90.0 / 35.0 * (1.0 - (-35.0 * t).exp()));
                    0.8 * (TAU * turn + 0.6).sin() * (-t * 14.0).exp() + 0.3 * white * (-t * 700.0).exp()
                }
                1 => 0.5 * white * (-t * 22.0).exp() + 0.3 * (TAU * 185.0 * how.p * t + 1.0).sin() * (-t * 25.0).exp(),
                2 => 0.5 * sharp * (-t * 60.0).exp(),
                _ => {
                    if t * how.p < 0.0006 {
                        0.8
                    } else {
                        0.0
                    }
                }
            };
            let side = [[1.0, 1.0], [0.9, 1.0], [0.4, 1.0], [1.0, 0.7]][kind];
            out[i][0] += (x * side[0]) as f32;
            out[i][1] += (x * side[1]) as f32;
        }
    }
    out
}

/// Two sides that have nothing to do with each other.
fn noise(how: How) -> Sound {
    let mut dice = Dice(11);
    (0..how.frames()).map(|_| [0; 2].map(|_| (dice.roll() - dice.roll()) as f32 * 0.25)).collect()
}

/// Wide pads: the same tones on both sides with other phases, one side of them only on the left.
fn wide(how: How) -> Sound {
    let mut out = vec![[0.0; 2]; how.frames()];
    let mut dice = Dice(23);
    for hz in [130.81, 196.0, 311.13, 392.0, 587.33, 783.99, 1174.66, 2349.3] {
        for detune in [0.997, 1.0, 1.0035] {
            for side in [[1.0, 0.0], [0.0, 1.0]] {
                tone(&mut out, how, dice.roll() * TAU, side, hz * detune, |_| 0.03);
            }
        }
    }
    out
}

fn mixed(all: [Sound; 4], level: [f32; 4]) -> Sound {
    let mut out = vec![[0.0; 2]; all[0].len()];
    for (sound, level) in all.iter().zip(level) {
        for (o, f) in out.iter_mut().zip(sound) {
            *o = [o[0] + f[0] * level, o[1] + f[1] * level];
        }
    }
    out
}

/// The song as it was recorded, made once.
fn recorded(name: &str) -> &'static Sound {
    static ALL: [OnceLock<Sound>; SONGS.len()] = [const { OnceLock::new() }; SONGS.len()];
    let n = SONGS.iter().position(|s| *s == name).expect("no such song");
    ALL[n].get_or_init(|| song(name, How { p: 1.0, s: 1.0 }))
}

fn song(name: &str, how: How) -> Sound {
    match name {
        "hits" => hits(how),
        "chord" => chord(how),
        "bass" => bass(how),
        "voice" => voice(how),
        "noise" => noise(how),
        "wide" => wide(how),
        "mix" => mixed([hits(how), chord(how), bass(how), voice(how)], [0.5, 0.25, 0.4, 0.6]),
        // As modern records are made: everything pressed against full level.
        _ => {
            let mut all = mixed([hits(how), chord(how), bass(how), voice(how)], [1.4, 1.0, 1.5, 1.6]);
            all.iter_mut().flatten().for_each(|x| *x = x.clamp(-1.0, 1.0));
            all
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// Ears

const LANES: usize = 16;

/// The loudness in each band of hearing for each millisecond, pressed together as the ear does it.
struct Heard {
    bands: Vec<Vec<f32>>,
    hz: Vec<f64>,
}

fn hear(sound: &Sound, side: usize) -> Heard {
    let erb = |hz: f64| 24.7 + hz / 9.265;
    let (mut hz, mut all) = (40.0f64, Vec::new());
    while hz < 16_000.0 {
        all.push(hz);
        hz += erb(hz) * 0.8;
    }
    let block = RATE / 1000.0;
    let mut bands = Vec::new();
    for hz in all.chunks(LANES) {
        // Several bands at once, for the lanes of the processor.
        let of =
            |f: &dyn Fn(f64) -> f64| std::array::from_fn::<f32, LANES, _>(|i| f(*hz.get(i).unwrap_or(&hz[0])) as f32);
        let r = |hz: f64| (-TAU * 1.019 * erb(hz) / RATE).exp();
        let (c, s) = (of(&|hz| (TAU * hz / RATE).cos() * r(hz)), of(&|hz| (TAU * hz / RATE).sin() * r(hz)));
        let scale = of(&|hz| (1.0 - r(hz)).powi(4));
        let mut z = [[[0.0f32; LANES]; 2]; 4];
        let mut out = vec![Vec::new(); LANES];
        let (mut sum, mut next, mut count) = ([0.0f32; LANES], block, 0.0f32);
        for (i, f) in sound.iter().enumerate() {
            let mut x: [f32; LANES] = std::array::from_fn(|n| f[side] * scale[n] + 1e-20);
            let mut y = [0.0f32; LANES];
            for z in &mut z {
                for n in 0..LANES {
                    let (a, b) = (z[0][n], z[1][n]);
                    x[n] += a * c[n] - b * s[n];
                    y[n] += a * s[n] + b * c[n];
                }
                *z = [x, y];
            }
            for n in 0..LANES {
                sum[n] += x[n] * x[n] + y[n] * y[n];
            }
            count += 1.0;
            if (i + 1) as f64 >= next {
                out.iter_mut().zip(sum).for_each(|(o, s)| o.push((s / count).sqrt()));
                (sum, count, next) = ([0.0; LANES], 0.0, next + block);
            }
        }
        out.truncate(hz.len());
        bands.append(&mut out);
    }
    Heard { bands, hz: all }
}

/// How different two sounds are for the ear, in dB below the sound itself. `late` is by how many ms b comes later.
/// `slow` is without what happens within 20 ms.
fn differ(a: &Heard, b: &Heard, late: isize, bands: &std::ops::Range<f64>, slow: bool) -> f64 {
    let top = a.bands.iter().flatten().fold(0.0f32, |a, b| a.max(*b));
    let press = |x: f32| (x.max(top * 1e-3)).powf(0.4) - (top * 1e-3).powf(0.4);
    let (mut off, mut all) = (0.0f64, 1e-12f64);
    for ((a, band), _) in a.bands.iter().zip(&b.bands).zip(&a.hz).filter(|(_, hz)| bands.contains(hz)) {
        // The edges are looked at elsewhere.
        for i in 200..a.len().saturating_sub(200) {
            let Some(b) = band.get((i as isize + late) as usize) else { continue };
            let (a, b) = if slow {
                if i % 10 > 0 {
                    continue;
                }
                let there = (i as isize + late) as usize;
                let mean =
                    |b: &[f32], i: usize| b[i - 10..(i + 10).min(b.len())].iter().map(|x| press(*x)).sum::<f32>();
                (mean(a, i), mean(band, there))
            } else {
                (press(a[i]), press(*b))
            };
            off += f64::from((a - b) * (a - b));
            all += f64::from(a * a);
        }
    }
    10.0 * (off / all).log10()
}

/// The best of it with a fixed delay, which nobody hears.
fn nearest(a: &Sound, b: &Sound, bands: std::ops::Range<f64>, reach: isize) -> (f64, isize, f64) {
    let ears = [0, 1].map(|side| (hear(a, side), hear(b, side)));
    let at = |late, slow| ears.iter().map(|(a, b)| differ(a, b, late, &bands, slow)).sum::<f64>() / 2.0;
    let all = (-reach..=reach).map(|late| (at(late, false), late));
    let (ear, late) = all.fold((f64::MAX, 0), |a, b| if b.0 < a.0 { b } else { a });
    (ear, late, at(0, true))
}

/// The same when each eighth of a second may come a little earlier or later. What is left has another colour.
fn loose(a: &Sound, b: &Sound, bands: std::ops::Range<f64>) -> f64 {
    let ears = [0, 1].map(|side| (hear(a, side), hear(b, side)));
    let press = |x: f32, top: f32| (x.max(top * 1e-3)).powf(0.4) - (top * 1e-3).powf(0.4);
    let (mut off, mut all) = (0.0, 1e-12);
    let pressed = ears.map(|(a, b)| {
        let top = a.bands.iter().flatten().fold(0.0f32, |a, b| a.max(*b));
        let keep = a.hz.iter().map(|hz| bands.contains(hz));
        let one = |h: &Heard| -> Vec<Vec<f32>> {
            let kept = h.bands.iter().zip(keep.clone()).filter(|(_, k)| *k);
            kept.map(|(b, _)| b.iter().map(|x| press(*x, top)).collect()).collect()
        };
        (one(&a), one(&b))
    });
    let length = pressed.iter().flat_map(|(a, b)| [a[0].len(), b[0].len()]).min().unwrap_or(0);
    for start in (200..length.saturating_sub(350)).step_by(125) {
        let at = |late: isize| {
            let mut sum = 0.0;
            for (a, b) in pressed.iter().flat_map(|(a, b)| a.iter().zip(b)) {
                let there = (start as isize + late) as usize;
                sum += a[start..start + 125]
                    .iter()
                    .zip(&b[there..there + 125])
                    .map(|(a, b)| (a - b) * (a - b))
                    .sum::<f32>();
            }
            sum
        };
        off += f64::from((-12..=12).map(at).fold(f32::MAX, f32::min));
        all += f64::from(
            pressed.iter().flat_map(|p| &p.0).flat_map(|a| &a[start..start + 125]).map(|a| a * a).sum::<f32>(),
        );
    }
    10.0 * (off / all).log10()
}

fn db(power: f64) -> f64 {
    10.0 * power.max(1e-15).log10()
}

fn power(s: &[[f32; 2]]) -> f64 {
    s.iter().flatten().map(|x| f64::from(*x) * f64::from(*x)).sum::<f64>() / (s.len().max(1) * 2) as f64
}

fn peak(s: &[[f32; 2]]) -> f64 {
    f64::from(s.iter().flatten().fold(0.0f32, |a, b| a.max(b.abs())))
}

/// How alike the sides are, from -1 to 1.
fn alike(s: &[[f32; 2]]) -> f64 {
    let sum = |a: usize, b: usize| s.iter().map(|f| f64::from(f[a]) * f64::from(f[b])).sum::<f64>();
    sum(0, 1) / (sum(0, 0) * sum(1, 1)).sqrt().max(1e-12)
}

/// Fits tones of known pitch to each quarter of a second. What is left over is roughness and noise that does not belong
/// there, and the changes of each tone from one quarter to the next are wobble. Both in dB.
fn fit(sound: &Sound, tones: &[f64]) -> (f64, f64) {
    let (n, m) = ((RATE * 0.25) as usize, tones.len() * 2);
    let window: Vec<f64> = (0..n).map(|i| 0.5 - 0.5 * (TAU * (i as f64 + 0.5) / n as f64).cos()).collect();
    let mut rows = vec![vec![0.0f64; n]; m];
    for (k, hz) in tones.iter().enumerate() {
        for i in 0..n {
            let (s, c) = (TAU * hz * i as f64 / RATE).sin_cos();
            (rows[2 * k][i], rows[2 * k + 1][i]) = (s * window[i], c * window[i]);
        }
    }
    // Cholesky.
    let mut l = vec![vec![0.0f64; m]; m];
    for i in 0..m {
        for j in 0..=i {
            let sum: f64 = rows[i].iter().zip(&rows[j]).map(|(a, b)| a * b).sum();
            let sum = sum - (0..j).map(|k| l[i][k] * l[j][k]).sum::<f64>();
            l[i][j] = if i == j { (sum + 1e-9).sqrt() } else { sum / l[j][j] };
        }
    }
    let (mut rest, mut all, mut levels) = (0.0, 1e-12, vec![Vec::new(); tones.len()]);
    let mut start = RATE as usize / 2;
    while start + n < sound.len() - RATE as usize / 2 {
        let y: Vec<f64> = (0..n).map(|i| f64::from(sound[start + i][0]) * window[i]).collect();
        let mut x: Vec<f64> = rows.iter().map(|r| r.iter().zip(&y).map(|(a, b)| a * b).sum()).collect();
        for i in 0..m {
            x[i] = (x[i] - (0..i).map(|k| l[i][k] * x[k]).sum::<f64>()) / l[i][i];
        }
        for i in (0..m).rev() {
            x[i] = (x[i] - (i + 1..m).map(|k| l[k][i] * x[k]).sum::<f64>()) / l[i][i];
        }
        for i in 0..n {
            let there: f64 = rows.iter().zip(&x).map(|(r, x)| r[i] * x).sum();
            rest += (y[i] - there).powi(2);
            all += y[i] * y[i];
        }
        levels.iter_mut().enumerate().for_each(|(k, l)| l.push(x[2 * k].hypot(x[2 * k + 1])));
        start += n / 2;
    }
    let (mut wobble, mut power) = (0.0, 1e-12);
    for l in &levels {
        let mean = l.iter().sum::<f64>() / l.len() as f64;
        wobble += l.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / l.len() as f64;
        power += mean * mean;
    }
    (db(rest / all), db(wobble / power))
}

/// How much sharpness there is. The deep end of the hit before has none.
fn sharp(s: &[[f32; 2]]) -> f64 {
    s.windows(3).map(|w| f64::from(w[2][0] - 2.0 * w[1][0] + w[0][0]).powi(2)).sum::<f64>() / s.len() as f64
}

/// What of a hit is heard before its time, in dB below the hit, and how much of its peak against the mean is left.
fn edges(sound: &Sound, ideal: &Sound, how: How, late: isize) -> (f64, f64) {
    let (mut early, mut crest) = (Vec::new(), Vec::new());
    for (at, _) in &beats()[1..29] {
        let at = ((at / how.s + late as f64 / 1000.0) * RATE) as usize;
        let ideal_at = at - (late as f64 / 1000.0 * RATE) as isize as usize;
        // From 40 to 2 ms before.
        let before = sharp(&sound[at - 1764..at - 88]) - sharp(&ideal[ideal_at - 1764..ideal_at - 88]);
        early.push(before.max(1e-12) / sharp(&sound[at - 88..at + 1764]));
        let ratio = |s: &[[f32; 2]]| peak(s).powi(2) / power(s);
        crest.push(db(ratio(&sound[at - 220..at + 1764]) / ratio(&ideal[ideal_at - 220..ideal_at + 1764])));
    }
    (db(early.iter().sum::<f64>() / early.len() as f64), crest.iter().sum::<f64>() / crest.len() as f64)
}

/// How much louder and quieter each band gets from moment to moment, against another sound. 0 is just as much: noise
/// that rings has less, noise that gurgles has more.
fn grain(sound: &Sound, ideal: &Sound) -> f64 {
    let uneven = |s: &Sound| {
        let heard = hear(s, 0);
        let each = heard.bands.iter().zip(&heard.hz).filter(|(_, hz)| **hz > 300.0).map(|(b, _)| {
            let b = &b[200..b.len() - 200];
            let mean = b.iter().sum::<f32>() / b.len() as f32;
            (b.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / b.len() as f32).sqrt() / mean
        });
        let all: Vec<f32> = each.collect();
        f64::from(all.iter().sum::<f32>() / all.len() as f32)
    };
    20.0 * (uneven(sound) / uneven(ideal)).log10()
}

// ---------------------------------------------------------------------------------------------------------------------
// Tables

fn run(sound: &Sound, rate: u32, tune: Tune) -> Sound {
    let (mut tuner, mut out) = (Tuner::new(Way::Music(tune), 2, rate), Vec::new());
    // As in the players, for a song that is played as loud as it is.
    tuner.limit(1.0);
    sound.as_flattened().chunks(2 * 1152).for_each(|c| tuner.push(c, &mut out));
    tuner.finish(&mut out);
    out.as_chunks::<2>().0.to_vec()
}

/// One row: the numbers that matter for this song. Lower is better, except where 0 is best.
fn score(name: &str, how: How, sound: &Sound) -> Vec<(&'static str, f64)> {
    let ideal = song(name, how);
    let top = match name {
        "voice" => 40.0..5000.0 * how.p.min(1.0),
        _ => 40.0..15_000.0,
    };
    let level = db(power(sound) / power(&ideal));
    let mut all = Vec::new();
    match name {
        "noise" => {
            all.push(("grain 0", grain(sound, &ideal)));
            all.push(("sides 0", alike(&sound[4000..]) - alike(&ideal)));
        }
        "wide" => all.push(("sides 0", alike(&sound[4000..]) - alike(&ideal))),
        "loud" => {
            all.push(("peak", peak(sound)));
            all.push((
                "over ‰",
                sound.iter().flatten().filter(|x| x.abs() > 1.0).count() as f64 / sound.len() as f64 * 500.0,
            ));
        }
        _ => {}
    }
    if name != "noise" {
        let (ear, late, slow) = nearest(&ideal, sound, top.clone(), 12);
        all.insert(0, ("ear", ear));
        all.insert(1, ("slow", slow));
        all.insert(2, ("loose", loose(&ideal, sound, top)));
        if name == "hits" {
            let (early, crest) = edges(sound, &ideal, how, late);
            all.push(("early", early));
            all.push(("crest 0", crest));
        }
        all.push(("late 0", late as f64));
    }
    if name == "chord" {
        let tones: Vec<f64> = partials().iter().map(|p| p.0 * how.p).collect();
        let (rough, wobble) = fit(sound, &tones);
        all.push(("rough", rough));
        all.push(("wobble", wobble));
    }
    all.push(("level 0", level));
    all
}

fn table(get: &(dyn Fn(&str, i8, f32) -> Option<Sound> + Sync)) {
    let only = std::env::var("ONLY").unwrap_or_default();
    for name in SONGS.iter().filter(|n| only.is_empty() || only.split(',').any(|o| o == **n)) {
        let row = |(semitones, tempo): (i8, f32)| {
            let how = How { p: 2f64.powf(f64::from(semitones) / 12.0), s: f64::from(tempo) };
            get(name, semitones, tempo).map(|sound| score(name, how, &sound))
        };
        // Four at once leave the PC to its owner.
        let rows: Vec<_> = WAYS
            .chunks(4)
            .flat_map(|ways| {
                std::thread::scope(|s| {
                    let all: Vec<_> = ways.iter().map(|way| s.spawn(move || row(*way))).collect();
                    all.into_iter().map(|t| t.join().unwrap()).collect::<Vec<_>>()
                })
            })
            .collect();
        let found: Vec<_> = rows.iter().flatten().collect();
        let Some(first) = found.first() else { continue };
        for (n, (what, _)) in first.iter().enumerate() {
            print!("{name:6} {what:8}");
            rows.iter().for_each(|r| match r {
                Some(r) => print!("{:8.2}", r[n].1),
                None => print!("{:>8}", "-"),
            });
            println!("  |{:8.2}", found.iter().map(|r| r[n].1).sum::<f64>() / found.len() as f64);
        }
    }
}

/// There and back again: what is lost twice is easier to find, and no ideal is needed.
fn round(sound: &Sound, rate: u32) {
    let ways = [(2i8, 1.0f32), (-3, 1.0), (0, 0.85), (0, 1.15)];
    std::thread::scope(|s| {
        let all: Vec<_> = ways
            .iter()
            .map(|&(semitones, tempo)| {
                s.spawn(move || {
                    let there = run(sound, rate, Tune { semitones, tempo, ..Tune::NEUTRAL });
                    let back = run(&there, rate, Tune { semitones: -semitones, tempo: 1.0 / tempo, ..Tune::NEUTRAL });
                    (semitones, tempo, like(sound, &back))
                })
            })
            .collect();
        for t in all {
            let (semitones, tempo, l) = t.join().unwrap();
            println!("{semitones:+} x{tempo}: {l}");
        }
    });
}

fn like(a: &Sound, b: &Sound) -> String {
    let ears = [0, 1].map(|side| (hear(a, side), hear(b, side)));
    let part =
        |bands: std::ops::Range<f64>, slow| ears.iter().map(|(a, b)| differ(a, b, 0, &bands, slow)).sum::<f64>() / 2.0;
    let parts = [40.0..250.0, 250.0..700.0, 700.0..2500.0, 2500.0..6000.0, 6000.0..14_000.0]
        .map(|r| format!("{:.1}/{:.1}", part(r.clone(), false), part(r, true)));
    println!("  by pitch: {}", parts.join("  "));
    let (ear, late, slow) = nearest(a, b, 40.0..14_000.0, 12);
    let crest = |s: &Sound| {
        let each = s.as_chunks::<2205>().0.iter().filter(|c| power(*c) > 1e-6).map(|c| db(peak(c).powi(2) / power(c)));
        let all: Vec<f64> = each.collect();
        all.iter().sum::<f64>() / all.len().max(1) as f64
    };
    format!(
        "ear {ear:.2} ({late} ms), slow {slow:.2}, loose {:.2}, crest {:+.2} dB, sides {:+.3}, level {:+.2} dB, peak {:.3} from {:.3}",
        loose(a, b, 40.0..14_000.0),
        crest(b) - crest(a),
        alike(b) - alike(a),
        db(power(b) / power(a)),
        peak(b),
        peak(a)
    )
}

// ---------------------------------------------------------------------------------------------------------------------
// Files

fn read(path: &Path) -> Option<(Sound, u32)> {
    let data = std::fs::read(path).ok()?;
    let word = |at: usize| Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?));
    let (mut at, mut rate, mut kind) = (12, 0, (0, 0));
    loop {
        let size = word(at + 4)? as usize;
        match &data[at..at + 4] {
            b"fmt " => {
                rate = word(at + 12)?;
                kind = (word(at + 8)? >> 16, word(at + 20)? >> 16);
            }
            b"data" => {
                assert_eq!(kind.0, 2, "stereo only");
                let body = &data[at + 8..(at + 8 + size).min(data.len())];
                let samples: Vec<f32> = match kind.1 {
                    16 => body.as_chunks().0.iter().map(|b| f32::from(i16::from_le_bytes(*b)) / 32768.0).collect(),
                    24 => {
                        let wide = |b: &[u8; 3]| i32::from_le_bytes([0, b[0], b[1], b[2]]) as f32 / 2_147_483_648.0;
                        body.as_chunks().0.iter().map(wide).collect()
                    }
                    _ => body.as_chunks().0.iter().map(|b| f32::from_le_bytes(*b)).collect(),
                };
                return Some((samples.as_chunks::<2>().0.to_vec(), rate));
            }
            _ => {}
        }
        at += 8 + size + size % 2;
    }
}

fn write(path: &Path, sound: &Sound, rate: u32) {
    let size = sound.len() as u32 * 8;
    let mut data = b"RIFF".to_vec();
    data.extend((36 + size).to_le_bytes());
    data.extend(b"WAVEfmt ");
    data.extend(16u32.to_le_bytes());
    data.extend([3, 0, 2, 0]);
    data.extend(rate.to_le_bytes());
    data.extend((rate * 8).to_le_bytes());
    data.extend([8, 0, 32, 0]);
    data.extend(b"data");
    data.extend(size.to_le_bytes());
    sound.iter().flatten().for_each(|x| data.extend(x.to_le_bytes()));
    std::fs::write(path, data).expect("the file cannot be written");
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let file = |n: usize| Path::new(&args[n]);
    let load = |n: usize| read(file(n)).expect("no WAV file");
    match args.first().map(String::as_str) {
        None => {
            table(&|name, semitones, tempo| {
                Some(run(recorded(name), RATE as u32, Tune { semitones, tempo, ..Tune::NEUTRAL }))
            });
        }
        // The answer itself has to be next to perfect, otherwise the table is worth nothing.
        Some("ideal") => table(&|name, semitones, tempo| {
            Some(song(name, How { p: 2f64.powf(f64::from(semitones) / 12.0), s: f64::from(tempo) }))
        }),
        Some("songs") => {
            for name in SONGS {
                write(&file(1).join(format!("{name}.wav")), recorded(name), RATE as u32);
            }
        }
        Some("table") => {
            table(&|name, semitones, tempo| {
                read(&file(1).join(format!("{name}_{semitones}_{tempo}.wav"))).map(|s| s.0)
            });
        }
        Some("render") => {
            let (sound, rate) = load(1);
            let tune = Tune { semitones: args[3].parse().unwrap(), tempo: args[4].parse().unwrap(), ..Tune::NEUTRAL };
            write(file(2), &run(&sound, rate, tune), rate);
        }
        Some("round") => {
            let (sound, rate) = load(1);
            round(&sound, rate);
        }
        Some("back") => {
            let ((song, rate), (there, _)) = (load(1), load(2));
            let (semitones, tempo): (i8, f32) = (args[3].parse().unwrap(), args[4].parse().unwrap());
            let back = Tune { semitones: -semitones, tempo: 1.0 / tempo, ..Tune::NEUTRAL };
            println!("{}", like(&song, &run(&there, rate, back)));
        }
        Some("band") => {
            // As on a turntable, so that only the resampler has work.
            for tempo in [0.84f32, 1.06, 1.12] {
                print!("x{tempo}: dB left (and of anything else)");
                for hz in [10_000.0, 16_000.0, 17_000.0, 18_000.0, 19_000.0, 20_000.0, 21_000.0] {
                    let mut song = vec![[0.0; 2]; RATE as usize];
                    tone(&mut song, How { p: 1.0, s: 1.0 }, 0.3, [0.5; 2], hz, |_| 1.0);
                    let (mut shifter, mut out) =
                        (Shifter::new(Tune { tempo, vinyl: true, ..Tune::NEUTRAL }, 44_100, 44_100), Vec::new());
                    shifter.push(song.as_flattened(), &mut out);
                    let out = &out.as_chunks::<2>().0[4000..30_000];
                    let (mut s, mut c, mut w) = (0.0, 0.0, 0.0);
                    let window = |i: usize| 1.0 - (TAU * (i as f64 + 0.5) / out.len() as f64).cos();
                    for (i, f) in out.iter().enumerate() {
                        let (a, b) = (TAU * hz * f64::from(tempo) * i as f64 / RATE).sin_cos();
                        (s, c) = (s + f64::from(f[0]) * window(i) * a, c + f64::from(f[0]) * window(i) * b);
                        w += (f64::from(f[0]) * window(i)).powi(2);
                    }
                    let there = (s * s + c * c) * 2.0 / (out.len() as f64).powi(2);
                    let rest = (w / out.len() as f64 / 1.5 - there).max(0.0);
                    print!("  {:.0}k {:.2} ({:.0})", hz / 1000.0, db(there / 0.125), db(rest / 0.125));
                }
                println!();
            }
        }
        Some("like") => println!("{}", like(&load(1).0, &load(2).0)),
        Some(other) => eprintln!("{other}: see the top of the file"),
    }
}
