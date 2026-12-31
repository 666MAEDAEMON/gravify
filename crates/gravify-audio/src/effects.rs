//! What is done to the mixed sound: equalizer, mono and limiter. And how loud a song has to be.
//!
//! `docs/spec/audio.md` says what is known of the official client and what is our choice.

use gravify_pitch::Limiter;
use std::f64::consts::{FRAC_PI_2, PI};
use std::time::Duration;

/// Frequencies of the six bands. The first and the last one are shelves.
pub const BANDS: [f64; 6] = [60.0, 150.0, 400.0, 1000.0, 2400.0, 15000.0];
/// Nothing gets louder than this when a song is raised or the equalizer is on.
const CEILING_DB: f32 = -1.0;
/// The limiter sees the peaks so many seconds ahead, and lets go within so many.
const ATTACK: f64 = 0.005;
const RELEASE: f64 = 0.100;
/// `Loud` raises a song by no more than this. Spotify names no limit; it is the one of the borrowed player.
const MOST_DB: f32 = 12.0;

pub fn factor(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Level {
    Quiet,
    #[default]
    Normal,
    Loud,
}

/// What is known of how loud a song is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Loudness {
    /// LUFS
    pub integrated: f32,
    /// dBFS
    pub peak: f32,
}

impl Level {
    fn target(self) -> f32 {
        match self {
            Self::Quiet => -19.0,
            Self::Normal => -14.0,
            Self::Loud => -11.0,
        }
    }

    /// The gain in dB for a song. Only `Loud` raises it so far that the limiter has work.
    pub fn gain(self, song: Loudness) -> f32 {
        let room = if self == Self::Loud { MOST_DB } else { (CEILING_DB - song.peak).max(0.0) };
        (self.target() - song.integrated).min(room)
    }
}

/// How the sound should be. Whatever is changed is heard after a tenth of a second.
#[derive(Clone, Debug, PartialEq)]
pub struct Sound {
    pub normalize: Option<Level>,
    pub mono: bool,
    /// Gains in dB, see [`BANDS`].
    pub equalizer: Option<[f32; 6]>,
    /// How long two songs overlap. Zero for not at all.
    pub crossfade: Duration,
    pub gapless: bool,
}

impl Default for Sound {
    fn default() -> Self {
        Self { normalize: None, mono: false, equalizer: None, crossfade: Duration::ZERO, gapless: true }
    }
}

/// The gains of the old and the new song, `at` from 0 to 1. Together they are always as loud as one.
pub fn fade(at: f64) -> (f32, f32) {
    let angle = at.clamp(0.0, 1.0) * FRAC_PI_2;
    (angle.cos() as f32, angle.sin() as f32)
}

/// A filter of second order for two channels.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z: [[f64; 2]; 2],
}

enum Shape {
    Low,
    Peak,
    High,
}

impl Biquad {
    pub fn new(b: [f64; 3], a: [f64; 3]) -> Self {
        Self { b: b.map(|v| v / a[0]), a: [a[1] / a[0], a[2] / a[0]], z: Default::default() }
    }

    /// The common formulas for audio equalizers, with a slope or quality of 1.
    fn band(shape: Shape, hz: f64, db: f64, rate: f64) -> Self {
        let a = 10f64.powf(db / 40.0);
        let w = 2.0 * PI * (hz / rate).min(0.49);
        let (sin, cos) = w.sin_cos();
        if let Shape::Peak = shape {
            let alpha = sin / 2.0;
            let (up, down) = (alpha * a, alpha / a);
            return Self::new([1.0 + up, -2.0 * cos, 1.0 - up], [1.0 + down, -2.0 * cos, 1.0 - down]);
        }
        let side = 2.0 * a.sqrt() * sin / 2.0 * 2f64.sqrt();
        // The shelves are mirror images of each other.
        let s = if let Shape::Low = shape { 1.0 } else { -1.0 };
        let (up, down) = (a + 1.0, a - 1.0);
        Self::new(
            [a * (up - s * down * cos + side), s * 2.0 * a * (down - s * up * cos), a * (up - s * down * cos - side)],
            [up + s * down * cos + side, -s * 2.0 * (down + s * up * cos), up + s * down * cos - side],
        )
    }

    #[inline]
    pub fn run(&mut self, side: usize, x: f64) -> f64 {
        let z = &mut self.z[side];
        let y = self.b[0] * x + z[0];
        z[0] = self.b[1] * x - self.a[0] * y + z[1];
        z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

/// Everything that is done to the mix. Gives as many frames as it takes, but keeps the last few until more come.
pub(crate) struct Chain {
    rate: f64,
    mono: bool,
    bands: Vec<Biquad>,
    limiter: Limiter,
}

impl Chain {
    pub fn new(rate: u32, sound: &Sound) -> Self {
        let rate = f64::from(rate);
        let gains = sound.equalizer.unwrap_or_default();
        let bands = BANDS.iter().zip(gains).enumerate().filter(|(_, (_, db))| *db != 0.0);
        let bands = bands.map(|(i, (hz, db))| {
            let shape = match i {
                0 => Shape::Low,
                5 => Shape::High,
                _ => Shape::Peak,
            };
            Biquad::band(shape, *hz, f64::from(db.clamp(-12.0, 12.0)), rate)
        });
        Self { rate, mono: sound.mono, bands: bands.collect(), limiter: Limiter::new(rate, ATTACK, RELEASE) }
    }

    /// `limit` says that something may have become louder than it was recorded, `mixed` that two songs overlap.
    pub fn run(&mut self, input: &[f32], limit: bool, mixed: bool, out: &mut Vec<f32>) {
        let ceiling = match (limit || !self.bands.is_empty(), mixed) {
            (true, _) => factor(CEILING_DB),
            (false, true) => 1.0,
            (false, false) => f32::INFINITY,
        };
        for f in input.as_chunks::<2>().0 {
            let mut f = [f[0], f[1]];
            if !self.bands.is_empty() {
                for (side, sample) in f.iter_mut().enumerate() {
                    *sample = self.bands.iter_mut().fold(f64::from(*sample), |x, b| b.run(side, x)) as f32;
                }
            }
            if self.mono {
                f = [(f[0] + f[1]) * 0.5; 2];
            }
            if let Some(f) = self.limiter.run(f, ceiling) {
                out.extend(f);
            }
        }
    }

    /// The frames that were kept, when nothing follows for now.
    pub fn drain(&mut self, out: &mut Vec<f32>) {
        for _ in 0..self.limiter.delay() {
            out.extend(self.limiter.run([0.0; 2], f32::INFINITY).into_iter().flatten());
        }
        self.limiter = Limiter::new(self.rate, ATTACK, RELEASE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 44100;

    fn tone(hz: f64, gain: f64, n: usize) -> Vec<f32> {
        (0..n).flat_map(|i| [(2.0 * PI * hz * i as f64 / f64::from(RATE)).sin() as f32 * gain as f32; 2]).collect()
    }

    fn all(sound: &Sound, input: &[f32], limit: bool) -> Vec<f32> {
        let (mut chain, mut out) = (Chain::new(RATE, sound), Vec::new());
        for part in input.chunks(2 * 1000) {
            chain.run(part, limit, false, &mut out);
        }
        chain.drain(&mut out);
        assert_eq!(out.len(), input.len(), "no frame more or less");
        out
    }

    fn peak(s: &[f32]) -> f32 {
        s.iter().fold(0.0, |a, b| a.max(b.abs()))
    }

    #[test]
    fn nothing_to_do_changes_nothing() {
        let input = tone(700.0, 1.0, 9000);
        assert_eq!(all(&Sound::default(), &input, false), input);
        assert_eq!(all(&Sound { equalizer: Some([0.0; 6]), ..Sound::default() }, &input, false), input);
    }

    /// The end of a song would never be heard if a single frame was missing.
    #[test]
    fn a_few_frames_come_out_again() {
        for n in [1, 23, 219, 220, 221, 500] {
            let input = tone(700.0, 0.5, n);
            assert_eq!(all(&Sound::default(), &input, true), input);
        }
    }

    /// Bands of an equalizer reach over to each other, so one is measured at a time.
    #[test]
    fn each_band_has_its_gain() {
        for (band, hz) in [(0, 15.0), (1, 150.0), (2, 400.0), (3, 1000.0), (4, 2400.0), (5, 21500.0)] {
            for db in [-12.0f32, -3.0, 6.0, 12.0] {
                let mut gains = [0.0; 6];
                gains[band] = db;
                let sound = Sound { equalizer: Some(gains), ..Sound::default() };
                let measure = |hz: f64| {
                    let out = all(&sound, &tone(hz, 0.1, 60_000), false);
                    let power = out[80_000..].iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / 40_000.0;
                    20.0 * (power * 2.0).sqrt().log10() + 20.0
                };
                let got = measure(hz);
                assert!((got - f64::from(db)).abs() < 0.35, "band {band} at {db} dB gives {got}");
                let far = measure(if band < 3 { 18_000.0 } else { 30.0 });
                assert!(far.abs() < 0.2, "band {band} at {db} dB leaves {far} elsewhere");
            }
        }
        let shelf = |hz: f64| {
            let sound = Sound { equalizer: Some([8.0, 0.0, 0.0, 0.0, 0.0, 0.0]), ..Sound::default() };
            20.0 * (peak(&all(&sound, &tone(hz, 0.1, 60_000), false)[80_000..]) * 10.0).log10()
        };
        assert!((shelf(60.0) - 4.0).abs() < 0.1, "a shelf has half its gain at its frequency");
    }

    #[test]
    fn mono_is_the_mean_of_both_sides() {
        let input: Vec<f32> = (0..2000).flat_map(|i| [i as f32 / 4000.0, 0.25]).collect();
        let out = all(&Sound { mono: true, ..Sound::default() }, &input, false);
        assert!(out
            .as_chunks::<2>()
            .0
            .iter()
            .enumerate()
            .all(|(i, f)| f[0] == f[1] && f[0] == (i as f32 / 4000.0 + 0.25) / 2.0));
    }

    /// Decoders give a little more than 1. That is only for the volume to deal with once a song is alone again.
    #[test]
    fn peaks_of_one_song_are_left_alone_after_two_overlapped() {
        let (mut chain, mut out) = (Chain::new(RATE, &Sound::default()), Vec::new());
        chain.run(&tone(700.0, 1.6, 4410), false, true, &mut out);
        assert!(peak(&out) <= 1.0, "{}", peak(&out));
        chain.run(&[0.0; 2 * 4410], false, false, &mut out);
        let had = out.len();
        chain.run(&[1.2; 2 * 4410], false, false, &mut out);
        assert!(peak(&out[had..]) > 1.05, "{}", peak(&out[had..]));
    }

    #[test]
    fn the_limiter_holds_the_ceiling_and_lets_go() {
        let ceiling = factor(CEILING_DB);
        // Quiet, then three times too loud, then quiet again.
        let mut input = tone(300.0, 0.3, 20_000);
        input.extend(tone(300.0, 2.7, 20_000));
        input.extend(tone(300.0, 0.3, 60_000));
        let out = all(&Sound::default(), &input, true);
        assert!(peak(&out) <= ceiling * 1.0001, "{}", peak(&out));
        assert!(peak(&out[50_000..80_000]) > ceiling * 0.97, "it does not push down more than needed");
        assert_eq!(out[..39_000], input[..39_000], "more than 5 ms before the loud part nothing happens");
        let half = 80_000 + (0.5 * f64::from(RATE)) as usize * 2;
        assert!(out[half..].iter().zip(&input[half..]).all(|(a, b)| (a - b).abs() < 0.003), "it lets go within 0.5 s");
        // The gain itself does not jump.
        let gain = |i: usize| out[i] / input[i];
        let steps = (1000..199_000).step_by(2).filter(|i| input[*i].abs() > 0.1 && input[i + 2].abs() > 0.1);
        assert!(steps.into_iter().all(|i| (gain(i + 2) - gain(i)).abs() < 0.02));
    }

    #[test]
    fn levels() {
        let song = |integrated, peak| Loudness { integrated, peak };
        assert_eq!(Level::Normal.gain(song(-8.0, 0.5)), -6.0);
        assert_eq!(Level::Quiet.gain(song(-8.0, 0.5)), -11.0);
        assert_eq!(Level::Normal.gain(song(-20.0, -10.0)), 6.0);
        assert_eq!(Level::Normal.gain(song(-20.0, -4.0)), 3.0, "only as far as there is room");
        assert_eq!(Level::Normal.gain(song(-20.0, 0.0)), 0.0);
        assert_eq!(Level::Loud.gain(song(-20.0, 0.0)), 9.0, "the limiter does the rest");
        assert_eq!(Level::Loud.gain(song(-30.0, -15.0)), 12.0, "no further than the borrowed player");
    }

    #[test]
    fn the_fade_keeps_the_power() {
        assert_eq!((fade(0.0), fade(1.0).1), ((1.0, 0.0), 1.0));
        for i in 0..=100 {
            let (old, new) = fade(f64::from(i) / 100.0);
            assert!((old * old + new * new - 1.0).abs() < 1e-6);
        }
    }
}
