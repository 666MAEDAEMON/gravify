//! Finds the hits in the sound of a song: kicks, snares and everything else that begins at once.

use crate::fft::Spectrum;
use std::collections::VecDeque;

/// Looks at the sound in a second. Places of looks are multiples of this in the song, wherever it was begun.
pub(crate) const LOOKS: f64 = 100.0;
/// Below this is the kick.
const LOW: f64 = 120.0;
/// The edges of the other bands. The first two hold the body of a snare, the next two its noise.
const EDGES: [f32; 7] = [160.0, 350.0, 900.0, 2200.0, 5000.0, 9000.0, 16000.0];
const BANDS: usize = EDGES.len();
/// Looks before a hit that it is measured against, and behind it that tell what it was.
const BEFORE: usize = 5;
const BEHIND: usize = 17;
/// How much louder something gets at once until it is a hit, in dB.
const LEAST: f32 = 3.0;
/// Seconds until the loudest hits are half forgotten.
const FORGETS: f32 = 9.0;
/// Nothing stronger is so many looks around a hit.
const ALONE: usize = 4;
/// Seconds that the filter for the low band is late.
const LOW_LATE: f64 = 0.0035;
/// Seconds from each drum to the look at which it stands out most. Measured with drums whose place is known.
const LATE: [f64; 3] = [-0.007, -0.001, 0.0];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Drum {
    Kick,
    Snare,
    Other,
}

/// Something that began at once.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Hit {
    /// Seconds from the start of the song.
    pub at: f64,
    pub drum: Drum,
    /// Against the strongest of the last seconds, up to 1.
    pub weight: f32,
}

/// A low-pass of the second order.
#[derive(Clone, Copy, Default)]
struct Pass {
    by: [f32; 5],
    kept: [f32; 2],
}

impl Pass {
    fn new(hz: f64, q: f64, rate: f64) -> Self {
        let (sin, cos) = (std::f64::consts::TAU * hz / rate).sin_cos();
        let (alpha, side) = (sin / (2.0 * q), 1.0 - cos);
        let by = [side / 2.0, side, side / 2.0, -2.0 * cos, 1.0 - alpha].map(|x| (x / (1.0 + alpha)) as f32);
        Self { by, kept: [0.0; 2] }
    }

    fn run(&mut self, x: f32) -> f32 {
        let [b0, b1, b2, a1, a2] = self.by;
        let y = b0 * x + self.kept[0];
        self.kept = [b1 * x - a1 * y + self.kept[1], b2 * x - a2 * y];
        y
    }
}

/// How loud each band was at one look, in dB, the lowest first.
type Look = [f32; BANDS];

/// What speaks for a hit at one look: how much louder it got, how loud it is, and what else tells how much it counts.
#[derive(Clone, Copy, Default)]
struct Sign {
    rise: f32,
    size: f32,
    sure: f32,
}

pub(crate) struct Hits {
    rate: u32,
    /// So many frames of the song become one sample here, and so many of those one of `low`.
    thin: u64,
    low_thin: u64,
    sum: f32,
    /// The next frame of the song.
    frame: u64,
    passes: [Pass; 2],
    /// Sound that is still needed, with the number of its first sample, and the same below [`LOW`].
    sound: (Vec<f32>, u64),
    low: (Vec<f32>, u64),
    spectrum: Spectrum,
    edges: [usize; BANDS],
    energy: Vec<f32>,
    low_window: Vec<f32>,
    /// The next look, and the last ones.
    look: u64,
    looks: VecDeque<Look>,
    /// The signs of the last looks for each drum.
    signs: [[Sign; 2 * ALONE + 1]; 3],
    loudest: f32,
    /// The strongest of each drum in the last seconds.
    strongest: [f32; 3],
}

impl Hits {
    pub fn new(rate: u32) -> Self {
        let rate = rate.max(8000);
        let thin = u64::from(rate / 40_000).max(1);
        let own = f64::from(rate) / thin as f64;
        let size = if own < 30_000.0 { 512 } else { 1024 };
        let low_thin = (own / 1500.0) as u64;
        let low_size = (own / low_thin as f64 * 0.036) as usize;
        let hann = |i: usize| 0.5 - 0.5 * (std::f32::consts::TAU * (i as f32 + 0.5) / low_size as f32).cos();
        let mut hits = Self {
            rate,
            thin,
            low_thin,
            sum: 0.0,
            frame: 0,
            passes: [0.5412, 1.3066].map(|q| Pass::new(LOW, q, own)),
            sound: (Vec::new(), 0),
            low: (Vec::new(), 0),
            spectrum: Spectrum::new(size),
            edges: EDGES.map(|hz| (f64::from(hz) / own * size as f64).round().min(size as f64 / 2.0) as usize),
            energy: Vec::new(),
            low_window: (0..low_size).map(hann).collect(),
            look: 0,
            looks: VecDeque::new(),
            signs: Default::default(),
            loudest: 1e-4,
            strongest: [0.0; 3],
        };
        hits.go_to(0);
        hits
    }

    /// Bytes it needs.
    pub fn holds(&self) -> usize {
        let sound =
            self.sound.0.capacity() + self.low.0.capacity() + self.energy.capacity() + self.low_window.capacity();
        4 * sound + self.looks.capacity() * size_of::<Look>() + 16 * self.spectrum.size()
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// The next frame it wants.
    pub fn frame(&self) -> u64 {
        self.frame
    }

    /// The number of the next look.
    pub fn look(&self) -> u64 {
        self.look
    }

    /// Goes on at another frame of the song.
    pub fn go_to(&mut self, frame: u64) {
        self.frame = frame;
        self.sum = 0.0;
        let first = frame.div_ceil(self.thin);
        self.sound = (Vec::new(), first);
        self.low = (Vec::new(), first.div_ceil(self.low_thin));
        self.looks.clear();
        self.signs = Default::default();
        self.passes.iter_mut().for_each(|p| p.kept = [0.0; 2]);
        // The first look has all of its sound.
        let start = first as f64 + self.spectrum.size() as f64;
        self.look = (start / self.own_rate() * LOOKS).ceil() as u64;
    }

    fn own_rate(&self) -> f64 {
        f64::from(self.rate) / self.thin as f64
    }

    /// Until where in the song the hits are known.
    pub fn known(&self) -> f64 {
        self.look.saturating_sub((BEHIND + ALONE) as u64) as f64 / LOOKS
    }

    /// Takes the next frames of the song and gives the hits that are known then, and how loud each look was.
    pub fn push(&mut self, samples: &[f32], channels: usize, found: &mut Vec<Hit>, levels: &mut Vec<f32>) {
        let channels = channels.max(1);
        let by = 1.0 / (channels as u64 * self.thin) as f32;
        for frame in samples.chunks_exact(channels) {
            self.sum += frame.iter().sum::<f32>();
            self.frame += 1;
            if !self.frame.is_multiple_of(self.thin) {
                continue;
            }
            let x = std::mem::take(&mut self.sum) * by;
            let x = if x.is_finite() { x.clamp(-4.0, 4.0) } else { 0.0 };
            // The first one after a jump may be only a part of one.
            let number = self.frame / self.thin - 1;
            if number < self.sound.1 {
                continue;
            }
            self.sound.0.push(x);
            let low = self.passes.iter_mut().fold(x, |x, p| p.run(x));
            if number.is_multiple_of(self.low_thin) {
                self.low.0.push(low);
            }
        }
        let (size, low_size, own) = (self.spectrum.size() as u64, self.low_window.len() as u64, self.own_rate());
        loop {
            let middle = self.look as f64 / LOOKS;
            let from = (middle * own).round() as u64 - size / 2;
            let low_from = ((middle + LOW_LATE) * own / self.low_thin as f64).round() as u64 - low_size / 2;
            let enough = |s: &(Vec<f32>, u64), end: u64| s.1 + s.0.len() as u64 >= end;
            if !enough(&self.sound, from + size) || !enough(&self.low, low_from + low_size) {
                break;
            }
            let sound = &self.sound.0[(from - self.sound.1) as usize..][..size as usize];
            self.spectrum.run(sound, &mut self.energy);
            let low = &self.low.0[low_from.saturating_sub(self.low.1) as usize..];
            let low = low.iter().zip(&self.low_window).map(|(x, w)| x * x * w).sum::<f32>() * 4.0 / low_size as f32;
            levels.push(self.note(low));
            self.look += 1;
            if self.looks.len() == BEFORE + BEHIND {
                self.weigh(found);
            }
        }
        // What is left is less than one look, unless nothing came of it yet.
        let done = ((self.look as f64 / LOOKS * own) as u64).saturating_sub(size);
        let cut = |s: &mut (Vec<f32>, u64), to: u64| {
            let gone = (to.saturating_sub(s.1) as usize).min(s.0.len());
            s.0.drain(..gone);
            s.1 += gone as u64;
        };
        cut(&mut self.sound, done);
        cut(&mut self.low, (done / self.low_thin).saturating_sub(low_size));
    }

    /// Keeps how loud the bands are. Gives how loud all of it is, as energy.
    fn note(&mut self, low: f32) -> f32 {
        let mut look = [low; BANDS];
        for (band, edges) in look[1..].iter_mut().zip(self.edges.windows(2)) {
            *band = self.energy[edges[0]..edges[1]].iter().sum();
        }
        let all = look.iter().sum::<f32>();
        self.loudest = (self.loudest * 0.9998).max(all).max(1e-6);
        let floor = self.loudest * 3e-5;
        if self.looks.len() == BEFORE + BEHIND {
            self.looks.pop_front();
        }
        self.looks.push_back(look.map(|e| 10.0 * (e + floor).log10()));
        all
    }

    /// Looks whether something began [`BEHIND`] looks ago, or a little before.
    fn weigh(&mut self, found: &mut Vec<Hit>) {
        let looks = &self.looks;
        let mean =
            |band: usize, from: usize, to: usize| (from..to).map(|i| looks[i][band]).sum::<f32>() / (to - from) as f32;
        // Against the time right before it.
        let rise = |band: usize, long: usize| mean(band, BEFORE, BEFORE + long) - mean(band, BEFORE - 4, BEFORE);
        let top = |band: usize| (BEFORE..BEFORE + 4).map(|i| looks[i][band]).fold(f32::MIN, f32::max);
        let size = |bands: std::ops::Range<usize>| bands.map(|b| 10f32.powf(top(b) / 10.0)).sum::<f32>().sqrt();
        let short: [f32; BANDS] = std::array::from_fn(|band| rise(band, 4));

        // A kick is over soon and has a click. A note of the bass stays.
        let after = (BEFORE + 8..BEFORE + BEHIND).map(|i| looks[i][0]).fold(f32::MAX, f32::min);
        let over = ((top(0) - after) / 9.0).clamp(0.0, 1.0);
        let click = (short[4].min(short[3] + 3.0) / 8.0).clamp(0.0, 1.0);
        let kick = Sign { rise: short[0], size: size(0..1), sure: 0.3 + 0.7 * over.max(0.7 * click) };
        // A snare or a clap has both a body and noise that goes on for a moment.
        let body = short[1].max(short[2]).max(short[3]);
        let noise = 0.5 * (rise(4, 7) + rise(5, 7));
        let both = ((body - 1.0).max(0.0) * (noise - 1.0).max(0.0)).sqrt();
        let snare = Sign { rise: both, size: size(3..6), sure: 1.0 };
        let other = Sign { rise: short[1..].iter().sum::<f32>() / (BANDS - 1) as f32, size: size(1..BANDS), sure: 1.0 };

        let least = 0.12 * self.loudest.sqrt();
        for (n, sign) in [kick, snare, other].into_iter().enumerate() {
            let signs = &mut self.signs[n];
            signs.rotate_left(1);
            signs[2 * ALONE] = sign;
            self.strongest[n] = (self.strongest[n] * 0.5f32.powf(1.0 / (FORGETS * LOOKS as f32))).max(least);
            let here = signs[ALONE];
            let before = signs[..ALONE].iter().all(|s| s.rise < here.rise);
            if here.rise < LEAST || !before || signs[ALONE + 1..].iter().any(|s| s.rise > here.rise) {
                continue;
            }
            self.strongest[n] = self.strongest[n].max(here.size);
            let clear = ((here.rise - LEAST) / 7.0 + 0.25).min(1.0);
            let (a, b, c) = (signs[ALONE - 1].rise, here.rise, signs[ALONE + 1].rise);
            let part = f64::from(0.5 * (a - c) / (a - 2.0 * b + c).min(-1e-3)).clamp(-0.5, 0.5);
            let look = (self.look - (BEHIND + ALONE) as u64) as f64;
            found.push(Hit {
                at: (look + part) / LOOKS - LATE[n],
                drum: [Drum::Kick, Drum::Snare, Drum::Other][n],
                weight: here.sure * clear * (here.size / self.strongest[n]).powf(0.8),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hits(sound: &[f32], rate: u32, from: u64) -> Vec<Hit> {
        let (mut hits, mut found, mut levels) = (Hits::new(rate), Vec::new(), Vec::new());
        hits.go_to(from);
        sound[from as usize..].chunks(1152).for_each(|part| hits.push(part, 1, &mut found, &mut levels));
        found
    }

    /// Kicks at every half second and noise between them.
    fn drums(rate: u32) -> Vec<f32> {
        let (mut sound, mut noise) = (vec![0.0f32; rate as usize * 6], 7u32);
        for i in 0..10 {
            let kick = (0.5 + f64::from(i) * 0.5) * f64::from(rate);
            for n in 0..rate as usize / 4 {
                let t = n as f32 / rate as f32;
                noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let hiss = noise as f32 / u32::MAX as f32 - 0.5;
                let sweep = std::f32::consts::TAU * (50.0 * t + 2.0 * (1.0 - (-t / 0.02).exp()));
                sound[kick as usize + n] += sweep.sin() * (-t / 0.08).exp() * 0.7 + hiss * (-t / 0.003).exp() * 0.2;
                let body = (std::f32::consts::TAU * 190.0 * t).sin() * (-t / 0.05).exp() * 0.3;
                sound[kick as usize + rate as usize / 4 + n] += hiss * (-t / 0.07).exp() * 0.6 + body;
            }
        }
        sound
    }

    #[test]
    fn kicks_and_snares_are_told_apart_and_are_in_their_place() {
        for rate in [22_050, 44_100, 48_000, 96_000] {
            let found = hits(&drums(rate), rate, 0);
            for (drum, first) in [(Drum::Kick, 0.5), (Drum::Snare, 0.75)] {
                let strong: Vec<_> = found.iter().filter(|h| h.drum == drum && h.weight > 0.5 && h.at > 0.6).collect();
                let first = first + if drum == Drum::Kick { 0.5 } else { 0.0 };
                assert_eq!(strong.len(), if drum == Drum::Kick { 9 } else { 10 }, "{rate} {drum:?}: {strong:?}");
                for (i, hit) in strong.iter().enumerate() {
                    let off = hit.at - first - i as f64 * 0.5;
                    assert!(off.abs() < 0.004, "{rate} {drum:?}: {off}");
                }
            }
        }
    }

    #[test]
    fn a_hit_is_at_the_same_place_wherever_one_begins_to_listen() {
        let sound = drums(44_100);
        let all = hits(&sound, 44_100, 0);
        for from in [30_001, 77_777] {
            for hit in hits(&sound, 44_100, from).iter().filter(|h| h.weight > 0.5 && h.at > 2.2) {
                assert!(all.iter().any(|h| h.drum == hit.drum && (h.at - hit.at).abs() < 1e-3), "{hit:?}");
            }
        }
    }
}
