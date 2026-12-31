//! The tempo of a whole song.

use super::fft::Two;
use super::weights::TEMPO;

/// Looks in a second, about.
const LOOKS: f64 = 86.0;
/// Between them are the bands that are looked at, in Hz.
const EDGES: [f64; 19] = [
    30.0, 85.0, 150.0, 220.0, 310.0, 420.0, 560.0, 740.0, 960.0, 1250.0, 1600.0, 2050.0, 2600.0, 3300.0, 4200.0,
    5300.0, 6700.0, 8500.0, 10_700.0,
];
const BANDS: usize = EDGES.len() - 1;
/// The bands of the kick, of voices and snares, and of cymbals, and all of them.
const GROUPS: [std::ops::Range<usize>; 4] = [0..2, 2..10, 10..BANDS, 0..BANDS];
/// Seconds that are compared with what comes after them, from one such piece to the next, and how much later that is.
const PIECE: f64 = 12.0;
const EVERY: f64 = 6.0;
const FAR: f64 = 5.0;
/// The tempos that are compared, in beats a minute, and how many.
const SLOWEST: f64 = 40.0;
const FASTEST: f64 = 240.0;
const TRIED: usize = 216;
/// After so many beats a song is compared with itself.
const TIMES: [f64; 9] = [0.25, 1.0 / 3.0, 0.5, 2.0 / 3.0, 1.0, 1.5, 2.0, 3.0, 4.0];
/// What is known about each tempo: that for each group of bands, and where it lies.
const SEEN: usize = 4 * TIMES.len() + 14;
/// By so many dB the sound rises at its beats. The quietest real songs have 1.5, long tones half of one.
const WEAK: f32 = 1.0;
/// The part of all belief that a tempo needs.
const SURE: f32 = 0.7;
/// The part of all beats that lie where one steady tempo puts them.
const STEADY: f64 = 0.6;

pub(super) struct Pulse {
    rate: f64,
    hop: usize,
    fft: Two,
    edges: [usize; BANDS + 1],
    sound: Vec<f32>,
    energy: [Vec<f32>; 2],
    /// How loud each band was at each look.
    looks: Vec<[f32; BANDS]>,
}

/// The value that a part of all others is below.
fn part_of(values: impl Iterator<Item = f32>, part: f64) -> f32 {
    let mut all: Vec<f32> = values.collect();
    if all.is_empty() {
        return 0.0;
    }
    let at = ((all.len() - 1) as f64 * part) as usize;
    *all.select_nth_unstable_by(at, f32::total_cmp).1
}

impl Pulse {
    pub fn new(rate: f64) -> Self {
        let size = if rate < 15_000.0 { 512 } else { 1024 };
        let edges = EDGES.map(|hz| (hz / rate * size as f64).round().min(size as f64 / 2.0) as usize);
        Self {
            rate,
            hop: (rate / LOOKS).round() as usize,
            fft: Two::new(size),
            edges,
            sound: Vec::new(),
            energy: Default::default(),
            looks: Vec::new(),
        }
    }

    pub fn push(&mut self, sound: &[f32]) {
        self.sound.extend_from_slice(sound);
        let (size, hop) = (self.fft.size(), self.hop);
        let mut at = 0;
        while at + hop + size <= self.sound.len() {
            self.fft.run([&self.sound[at..], &self.sound[at + hop..]], &mut self.energy);
            for energy in &self.energy {
                self.looks.push(std::array::from_fn(|b| energy[self.edges[b]..self.edges[b + 1]].iter().sum()));
            }
            at += 2 * hop;
        }
        self.sound.drain(..at);
    }

    fn looks_a_second(&self) -> f64 {
        self.rate / self.hop as f64
    }

    /// How much louder it got at each look, for each group of bands. `None` when it hardly ever does.
    fn rises(&self) -> Option<[Vec<f32>; 4]> {
        let loud: [f32; BANDS] = std::array::from_fn(|b| part_of(self.looks.iter().map(|l| l[b]), 0.95));
        let all = loud.iter().copied().fold(1e-9, f32::max);
        let floor = loud.map(|l| (l * 1e-3).max(all * 1e-6));
        let level: Vec<[f32; BANDS]> =
            self.looks.iter().map(|l| std::array::from_fn(|b| 10.0 * (l[b] + floor[b]).log10())).collect();
        let rise = |i: usize| -> [f32; BANDS] {
            std::array::from_fn(|b| (level[i][b] - level[i - 2][b].min(level[i - 1][b])).clamp(0.0, 20.0))
        };
        let rises: Vec<[f32; BANDS]> = (0..level.len()).map(|i| if i < 2 { [0.0; BANDS] } else { rise(i) }).collect();
        let all = |r: &[f32; BANDS]| r.iter().sum::<f32>() / BANDS as f32;
        if part_of(rises.iter().map(all), 0.95) < WEAK {
            return None;
        }
        Some(GROUPS.map(|group| {
            let sum: Vec<f32> =
                rises.iter().map(|r| r[group.clone()].iter().sum::<f32>() / group.len() as f32).collect();
            above_the_mean(&sum, (self.looks_a_second() * 0.5) as usize)
        }))
    }

    /// How much a rhythm is like itself some looks later.
    fn likes(&self, rise: &[f32]) -> Vec<f32> {
        let looks = |seconds: f64| (seconds * self.looks_a_second()) as usize;
        let (far, every) = (looks(FAR), looks(EVERY));
        let long = looks(PIECE).min(rise.len().saturating_sub(far + 1));
        let mut sums = vec![0.0f32; far + 1];
        if long < looks(3.0) {
            return sums;
        }
        let mut from = 0;
        let mut pieces = 0.0;
        while from + long + far <= rise.len() {
            let piece = &rise[from..from + long];
            let own: f32 = piece.iter().map(|x| x * x).sum();
            if own > 0.0 {
                for (late, sum) in sums.iter_mut().enumerate() {
                    let other = &rise[from + late..][..long];
                    let both: f32 = piece.iter().zip(other).map(|(a, b)| a * b).sum();
                    *sum += both / own;
                }
            }
            pieces += 1.0;
            from += every;
        }
        sums.iter_mut().for_each(|s| *s /= pieces);
        sums
    }

    /// One tempo for the whole song. `None` without a beat, and when it is not clear which one people would tap.
    pub fn bpm(&self) -> Option<f64> {
        let rises = self.rises()?;
        let likes = [0, 1, 2, 3].map(|group: usize| self.likes(&rises[group]));
        let bpm = self.about(&likes)?;
        let bpm = self.nearer(&likes[3], bpm);
        Some(self.steady(&rises[3], bpm).unwrap_or(bpm))
    }

    /// The tempo to within a hundredth or two, by how the song repeats itself after a part of a beat, a beat and some.
    fn about(&self, likes: &[Vec<f32>; 4]) -> Option<f64> {
        let all: [f64; TRIED] =
            std::array::from_fn(|i| SLOWEST * (FASTEST / SLOWEST).powf(i as f64 / (TRIED - 1) as f64));
        let points = all.map(|bpm| {
            let mut seen = [0.0f32; SEEN];
            let beat = 60.0 / bpm * self.looks_a_second();
            for (g, likes) in likes.iter().enumerate() {
                for (m, times) in TIMES.iter().enumerate() {
                    let near = [0.992, 1.0, 1.008].map(|by| between(likes, beat * times * by));
                    seen[g * TIMES.len() + m] = near.into_iter().fold(f32::MIN, f32::max);
                }
            }
            for (i, seen) in seen[4 * TIMES.len()..].iter_mut().enumerate() {
                let far = ((bpm / 120.0).log2() - (-1.6 + 0.2 * i as f64)) / 0.17;
                *seen = (-0.5 * far * far).exp() as f32;
            }
            points(&seen, &TEMPO)
        });
        let best = (0..TRIED).max_by(|a, b| points[*a].total_cmp(&points[*b]))?;
        let share = points.map(|p| (p - points[best]).exp());
        let near: f32 = share[best.saturating_sub(4)..(best + 5).min(TRIED)].iter().sum();
        (near / share.iter().sum::<f32>() > SURE).then_some(all[best])
    }

    /// The tempo to within a thousandth, because after many beats a small difference is large.
    fn nearer(&self, likes: &[f32], bpm: f64) -> f64 {
        let mut best = (f32::MIN, bpm);
        // First with few beats and wide steps, or it lands on the beat next to the right one.
        for (beats, reach) in [(2, 0.03), (4, 0.012), (16, 0.005)] {
            let middle = best.1;
            best = (f32::MIN, middle);
            for step in -30..=30 {
                let by = 1.0 + reach * f64::from(step) / 30.0;
                let beat = 60.0 / (middle * by) * self.looks_a_second();
                let fits = (1..=beats).map(|n| between(likes, beat * f64::from(n))).sum::<f32>();
                if fits > best.0 {
                    best = (fits, middle * by);
                }
            }
        }
        best.1
    }

    /// The tempo of a machine or a click track, by whether the beats of the end are still where those of the start say.
    /// `None` when the song breathes.
    fn steady(&self, rise: &[f32], bpm: f64) -> Option<f64> {
        const HARMONICS: [f64; 3] = [1.0, 2.0, 4.0];
        let long = (4.0 * self.looks_a_second()) as usize;
        // Where the beats of each piece are, if the tempo is right.
        let hands: Vec<[(f64, f64); 3]> = rise
            .chunks_exact(long)
            .enumerate()
            .map(|(n, piece)| {
                HARMONICS.map(|harmonic| {
                    let turn = std::f64::consts::TAU * bpm / 60.0 * harmonic / self.looks_a_second();
                    let hand = |(i, x): (usize, &f32)| ((n * long + i) as f64 * turn, f64::from(*x));
                    piece
                        .iter()
                        .enumerate()
                        .map(hand)
                        .fold((0.0, 0.0), |s, (at, x)| (s.0 + x * at.cos(), s.1 + x * at.sin()))
                })
            })
            .collect();
        let all: f64 = hands.iter().flatten().map(|h| h.0.hypot(h.1)).sum();
        let fits = |by: f64| -> f64 {
            let mut fits = 0.0;
            for (h, harmonic) in HARMONICS.iter().enumerate() {
                let turn = std::f64::consts::TAU * bpm / 60.0 * harmonic * by * long as f64 / self.looks_a_second();
                let sum = hands.iter().enumerate().fold((0.0, 0.0), |s, (n, hands)| {
                    let ((sin, cos), (x, y)) = ((n as f64 * turn).sin_cos(), hands[h]);
                    (s.0 + x * cos - y * sin, s.1 + x * sin + y * cos)
                });
                fits += sum.0.hypot(sum.1);
            }
            fits
        };
        let steps = (-120..=120).map(|step| f64::from(step) * 5e-5);
        let (best, by) = steps.map(|by| (fits(by), by)).max_by(|a, b| a.0.total_cmp(&b.0))?;
        (hands.len() >= 3 && best > STEADY * all).then_some(bpm * (1.0 + by))
    }
}

/// What the network thinks of something that looks like this. It has one layer in between.
pub(super) fn points<const N: usize>(seen: &[f32; N], weights: &[f32]) -> f32 {
    let hidden = (weights.len() - N) / (N + 2);
    let (straight, rest) = weights.split_at(N);
    let (into, rest) = rest.split_at(N * hidden);
    let (base, out) = rest.split_at(hidden);
    let sum = |weights: &[f32]| seen.iter().zip(weights).map(|(x, w)| x * w).sum::<f32>();
    let layer = into.as_chunks::<N>().0.iter().zip(base).zip(out);
    sum(straight) + layer.map(|((into, base), out)| (sum(into) + base).tanh() * out).sum::<f32>()
}

/// Between two looks. Nothing is known after the last one.
fn between(values: &[f32], at: f64) -> f32 {
    let (i, part) = (at as usize, at.fract() as f32);
    match values.get(i..i + 2) {
        Some(two) => two[0] + (two[1] - two[0]) * part,
        None => 0.0,
    }
}

/// Without what is around it anyway. The rest has a mean of 0.
fn above_the_mean(values: &[f32], reach: usize) -> Vec<f32> {
    let mut sums = Vec::with_capacity(values.len() + 1);
    sums.push(0.0f64);
    for v in values {
        sums.push(sums[sums.len() - 1] + f64::from(*v));
    }
    let over = |i: usize| {
        let (from, to) = (i.saturating_sub(reach), (i + reach + 1).min(values.len()));
        (values[i] - ((sums[to] - sums[from]) / (to - from) as f64) as f32).max(0.0)
    };
    let mut out: Vec<f32> = (0..values.len()).map(over).collect();
    let mean = out.iter().sum::<f32>() / out.len().max(1) as f32;
    out.iter_mut().for_each(|x| *x -= mean);
    out
}
