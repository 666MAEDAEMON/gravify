//! Another key and another tempo for sound that is already decoded. Behavior: `docs/spec/key-and-tempo.md`.
//!
//! Nothing here opens a file or a device, starts a thread or knows about songs. [`Shifter`] changes music, [`Stretch`]
//! the speed of speech, and [`Tuner`] does either for any number of channels.

mod course;
mod fft;
mod limiter;
mod resample;
mod stretch;
mod vocoder;

pub use course::Course;
pub use limiter::Limiter;
pub use stretch::Stretch;

use resample::Resampler;
use vocoder::Vocoder;

/// Maximum pitch shift in semitones in either direction.
pub const MAX_SEMITONES: i8 = 12;
/// Maximum fine tuning in cents in either direction.
pub const MAX_CENTS: i8 = 50;
/// Allowed music tempo multiplier range (50% to 200%).
pub const TEMPO_RANGE: std::ops::RangeInclusive<f32> = 0.5..=2.0;

/// Pitch and tempo adjustment for a music track.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tune {
    /// Pitch shift in whole semitones (`-12..=12`).
    pub semitones: i8,
    /// Fine tuning in cents (`-50..=50`).
    pub cents: i8,
    /// Playback tempo multiplier (`0.5..=2.0`, where `1.0` is original tempo).
    pub tempo: f32,
    /// When true, pitch follows tempo like a turntable (combined with any semitone/cent offset).
    pub vinyl: bool,
}

impl Default for Tune {
    fn default() -> Self {
        Self::NEUTRAL
    }
}

impl Tune {
    pub const NEUTRAL: Self = Self { semitones: 0, cents: 0, tempo: 1.0, vinyl: false };

    pub fn clamped(self) -> Self {
        let tempo =
            if self.tempo.is_finite() { self.tempo.clamp(*TEMPO_RANGE.start(), *TEMPO_RANGE.end()) } else { 1.0 };
        Self {
            semitones: self.semitones.clamp(-MAX_SEMITONES, MAX_SEMITONES),
            cents: self.cents.clamp(-MAX_CENTS, MAX_CENTS),
            tempo,
            vinyl: self.vinyl,
        }
    }

    /// True when no pitch or tempo change is active and audio must pass untouched.
    pub fn is_neutral(self) -> bool {
        let t = self.clamped();
        t.semitones == 0 && t.cents == 0 && (t.tempo - 1.0).abs() < 1e-5
    }

    /// Total pitch shift in semitones from `semitones` and `cents` (excluding vinyl linkage).
    pub fn total_semitones(self) -> f64 {
        let t = self.clamped();
        f64::from(t.semitones) + f64::from(t.cents) / 100.0
    }

    /// Effective tempo ratio (song seconds per wall second).
    pub fn tempo_ratio(self) -> f64 {
        f64::from(self.clamped().tempo)
    }

    /// Effective pitch ratio (output frequency divided by input frequency).
    pub fn pitch_ratio(self) -> f64 {
        let t = self.clamped();
        let shift = 2.0f64.powf((f64::from(t.semitones) + f64::from(t.cents) / 100.0) / 12.0);
        if t.vinyl {
            shift * f64::from(t.tempo)
        } else {
            shift
        }
    }
}

/// Global default and per-track pitch/tempo overrides for [`crate::Player`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tunes {
    pub default: Tune,
    pub songs: std::collections::HashMap<std::sync::Arc<str>, Tune>,
}

impl Tunes {
    pub fn of(&self, id: &str) -> Tune {
        self.songs.get(id).copied().unwrap_or(self.default).clamped()
    }
}

/// Below this nobody hears anything. Numbers that are much smaller slow a processor down.
const FLOOR: f32 = 1e-9;
/// No decoder gives more than a little above 1. What does is broken and must not break what comes after it.
const CEILING: f32 = 16.0;

fn clean(x: f32) -> f32 {
    // Not a number is not above the floor either.
    if x.abs() > FLOOR {
        x.clamp(-CEILING, CEILING)
    } else {
        0.0
    }
}

/// Changes the key and the tempo of stereo sound, and its rate on the way.
pub struct Shifter {
    tune: Tune,
    course: Course,
    rates: [u32; 2],
    vocoder: Option<Vocoder>,
    resampler: Resampler,
    stretched: Vec<f32>,
    taken: u64,
    given: u64,
}

impl Shifter {
    pub fn new(tune: Tune, from: u32, to: u32) -> Self {
        Self::along(tune, Course::steady(tune.tempo_ratio()), from, to)
    }

    /// The song goes by like this, whatever the tempo of the tune is. The pitch stays the one of the tune.
    pub fn along(tune: Tune, course: Course, from: u32, to: u32) -> Self {
        let (tune, rates) = (tune.clamped(), [from.max(1), to.max(1)]);
        let pitch = tune.pitch_ratio();
        // The vocoder makes it longer or shorter, and the resampler undoes that together with the pitch.
        let pieces = course.scaled(pitch * f64::from(rates[0]), f64::from(rates[0]));
        let (slowest, fastest) = pieces.range();
        let even = (slowest - 1.0).abs().max((fastest - 1.0).abs()) <= 1e-6;
        Self {
            tune,
            course,
            rates,
            vocoder: (!even).then(|| Vocoder::new(pieces, rates[0])),
            resampler: Resampler::new(pitch * f64::from(rates[0]) / f64::from(rates[1])),
            stretched: Vec::new(),
            taken: 0,
            given: 0,
        }
    }

    pub fn rate_in(&self) -> u32 {
        self.rates[0]
    }

    pub fn tune(&self) -> Tune {
        self.tune
    }

    /// Takes frames of the song and adds what is ready to `out`.
    pub fn push(&mut self, frames: &[f32], out: &mut Vec<f32>) {
        let before = out.len();
        self.taken += frames.len() as u64 / 2;
        match &mut self.vocoder {
            Some(vocoder) => {
                self.stretched.clear();
                vocoder.push(frames, &mut self.stretched);
                self.resampler.push(&self.stretched, out);
            }
            None => self.resampler.push(frames, out),
        }
        self.given += (out.len() - before) as u64 / 2;
    }

    /// The rest of the song. All together is exactly as long as the song at this tempo.
    pub fn finish(&mut self, out: &mut Vec<f32>) {
        let before = out.len();
        if let Some(vocoder) = &mut self.vocoder {
            self.stretched.clear();
            vocoder.finish(&mut self.stretched);
            self.resampler.push(&self.stretched, out);
        }
        self.resampler.finish(out);
        let rest = self.expected_frames(self.taken).saturating_sub(self.given);
        out.resize(before + rest as usize * 2, 0.0);
        self.given += rest;
    }

    /// Frames that so many frames of the song become.
    pub fn expected_frames(&self, frames: u64) -> u64 {
        let [from, to] = self.rates.map(f64::from);
        (self.course.at(frames as f64 / from) * to).round() as u64
    }
}

/// What is done to a song.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Way {
    Music(Tune),
    /// Somebody talks. Only the speed changes.
    Speech(f32),
}

impl Way {
    /// Music as it is.
    pub const PLAIN: Self = Self::Music(Tune::NEUTRAL);

    /// Within the bounds, so that it also equals itself.
    pub fn clamped(self) -> Self {
        match self {
            Self::Music(tune) => Self::Music(tune.clamped()),
            Self::Speech(speed) if speed.is_finite() => Self::Speech(speed.clamp(0.5, 3.0)),
            Self::Speech(_) => Self::Speech(1.0),
        }
    }

    /// Nothing is to be changed, and the samples should not come here at all.
    pub fn is_neutral(self) -> bool {
        match self {
            Self::Music(tune) => tune.is_neutral(),
            Self::Speech(speed) => (speed - 1.0).abs() < 1e-5,
        }
    }

    /// Seconds of the song that go by in a second.
    pub fn speed(self) -> f64 {
        match self {
            _ if self.is_neutral() => 1.0,
            Self::Music(tune) => tune.tempo_ratio(),
            Self::Speech(speed) => f64::from(speed),
        }
    }

    /// Seconds of the song that have to be taken before a place until it sounds as if it had played all along.
    pub fn lead(self) -> f64 {
        if self.is_neutral() {
            0.0
        } else {
            0.15 * self.speed().max(1.0)
        }
    }
}

enum Pair {
    Music(Box<Shifter>),
    Speech(Stretch),
}

/// The peaks that a change moves are few and short. Letting go quickly costs the least loudness, and much quicker would
/// be heard in the bass.
const ATTACK: f64 = 0.003;
const RELEASE: f64 = 0.040;

/// Changes sound with any number of channels at a rate that stays.
pub struct Tuner {
    channels: usize,
    /// Left and right, and so on. A single channel at the end counts for both.
    pairs: Vec<Pair>,
    /// One for each pair, once there is a ceiling.
    limiters: Vec<Limiter>,
    ceiling: f32,
    rate: u32,
    from: Vec<f32>,
    to: Vec<f32>,
}

impl Tuner {
    pub fn new(way: Way, channels: usize, rate: u32) -> Self {
        let pair = |_| match way {
            Way::Music(tune) => Pair::Music(Box::new(Shifter::new(tune, rate, rate))),
            Way::Speech(speed) => Pair::Speech(Stretch::new(f64::from(speed), rate)),
        };
        let channels = channels.max(1);
        Self {
            channels,
            pairs: (0..channels.div_ceil(2)).map(pair).collect(),
            limiters: Vec::new(),
            ceiling: f32::INFINITY,
            rate,
            from: Vec::new(),
            to: Vec::new(),
        }
    }

    /// Nothing gets louder than this. The partials of a song that is pressed against full scale come together in other
    /// places than before, so without a ceiling its peaks get up to twice as high.
    pub fn limit(&mut self, ceiling: f32) {
        if matches!(self.pairs[0], Pair::Speech(_)) {
            return;
        }
        if self.limiters.is_empty() {
            self.limiters.extend(self.pairs.iter().map(|_| Limiter::new(f64::from(self.rate), ATTACK, RELEASE)));
        }
        self.ceiling = ceiling;
    }

    pub fn push(&mut self, samples: &[f32], out: &mut Vec<f32>) {
        let start = out.len();
        self.run(Some(samples), out);
        self.hold(start, out);
    }

    /// The rest of the song.
    pub fn finish(&mut self, out: &mut Vec<f32>) {
        let start = out.len();
        self.run(None, out);
        if let Some(limiter) = self.limiters.first() {
            // It still keeps the last moment.
            out.resize(out.len() + limiter.delay() * self.channels, 0.0);
        }
        self.hold(start, out);
    }

    /// Everything from `start` on goes through the limiters, which keep the last moment until more comes.
    fn hold(&mut self, start: usize, out: &mut Vec<f32>) {
        let mut end = out.len();
        for (n, limiter) in self.limiters.iter_mut().enumerate() {
            let (left, right) = (2 * n, (2 * n + 1).min(self.channels - 1));
            let mut to = start;
            for from in (start..out.len()).step_by(self.channels) {
                if let Some([l, r]) = limiter.run([out[from + left], out[from + right]], self.ceiling) {
                    (out[to + right], out[to + left]) = (r, l);
                    to += self.channels;
                }
            }
            end = to;
        }
        out.truncate(end);
    }

    fn run(&mut self, samples: Option<&[f32]>, out: &mut Vec<f32>) {
        let go = |pair: &mut Pair, samples: Option<&[f32]>, out: &mut Vec<f32>| match (pair, samples) {
            (Pair::Music(s), Some(samples)) => s.push(samples, out),
            (Pair::Music(s), None) => s.finish(out),
            (Pair::Speech(s), Some(samples)) => s.push(samples, out),
            (Pair::Speech(s), None) => s.finish(out),
        };
        if self.channels == 2 {
            return go(&mut self.pairs[0], samples, out);
        }
        let start = out.len();
        for (n, pair) in self.pairs.iter_mut().enumerate() {
            let (left, right) = (2 * n, (2 * n + 1).min(self.channels - 1));
            self.from.clear();
            self.to.clear();
            let frames = samples.unwrap_or_default().chunks_exact(self.channels);
            self.from.extend(frames.flat_map(|f| [f[left], f[right]]));
            go(pair, samples.map(|_| &*self.from), &mut self.to);
            // All pairs give the same number of frames.
            out.resize(start + self.to.len() / 2 * self.channels, 0.0);
            for (to, from) in out[start..].chunks_exact_mut(self.channels).zip(self.to.as_chunks::<2>().0) {
                to[right] = from[1];
                to[left] = from[0];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    const RATE: u32 = 44100;

    fn sine(hz: f64, frames: usize, amp: f32) -> Vec<f32> {
        (0..frames)
            .flat_map(|i| {
                let s = (TAU * hz * i as f64 / f64::from(RATE)).sin() as f32 * amp;
                [s, s]
            })
            .collect()
    }

    fn chord(freqs: &[f64], frames: usize, amp: f32) -> Vec<f32> {
        let scale = amp / freqs.len() as f32;
        (0..frames)
            .flat_map(|i| {
                let t = i as f64 / f64::from(RATE);
                let l: f32 = freqs.iter().map(|&f| (TAU * f * t).sin() as f32).sum::<f32>() * scale;
                let r: f32 = freqs.iter().map(|&f| (TAU * f * t + 0.3).sin() as f32).sum::<f32>() * scale;
                [l, r]
            })
            .collect()
    }

    /// Estimates fundamental frequency of a pure tone by interpolated zero crossings.
    fn measure_hz(samples: &[f32]) -> f64 {
        let left: Vec<f32> = samples.as_chunks::<2>().0.iter().map(|f| f[0]).collect();
        let ups: Vec<f64> = left
            .windows(2)
            .enumerate()
            .filter(|(_, w)| w[0] < 0.0 && w[1] >= 0.0)
            .map(|(i, w)| i as f64 + f64::from(-w[0] / (w[1] - w[0])))
            .collect();
        assert!(ups.len() >= 10, "too few cycles: {}", ups.len());
        (ups.len() - 1) as f64 / (ups[ups.len() - 1] - ups[0]) * f64::from(RATE)
    }

    fn run_shifter(input: &[f32], tune: Tune) -> Vec<f32> {
        let mut s = Shifter::new(tune, RATE, RATE);
        let mut out = Vec::new();
        for chunk in input.chunks(2 * 1152) {
            s.push(chunk, &mut out);
        }
        s.finish(&mut out);
        out
    }

    fn cents_err(got: f64, want: f64) -> f64 {
        (1200.0 * (got / want).log2()).abs()
    }

    #[test]
    fn pitch_moves_sine_within_three_cents_and_keeps_length() {
        let frames = 132_300; // 3 seconds
        for tone in [110.0, 440.0, 1760.0] {
            let input = sine(tone, frames, 0.5);
            for (semitones, cents, tempo) in [
                (-12, 0, 1.0),
                (-7, 0, 1.0),
                (-1, 0, 1.0),
                (1, 0, 1.0),
                (5, 0, 1.0),
                (12, 0, 1.0),
                (0, 35, 1.0),
                (3, -25, 1.0),
                (0, 0, 0.5),
                (0, 0, 1.5),
                (0, 0, 2.0),
                (4, 0, 1.25),
                (-5, 0, 0.75),
                (12, 0, 0.5),
                (-12, 0, 2.0),
            ] {
                let tune = Tune { semitones, cents, tempo, vinyl: false };
                let out = run_shifter(&input, tune);
                let expected = (frames as f64 / f64::from(tempo)).round() as isize;
                let got_frames = (out.len() / 2) as isize;
                assert!(
                    (got_frames - expected).abs() <= 32,
                    "length mismatch for {tune:?}: got {got_frames}, expected {expected}"
                );
                let body = &out[out.len() / 5..out.len() * 4 / 5];
                let want_hz = tone * tune.pitch_ratio();
                let got_hz = measure_hz(body);
                let err = cents_err(got_hz, want_hz);
                assert!(
                    err < 3.0,
                    "tone {tone} Hz with {tune:?}: got {got_hz:.3} Hz, want {want_hz:.3} Hz ({err:.2} cents)"
                );
            }
        }
    }

    #[test]
    fn vinyl_mode_links_pitch_to_tempo() {
        let frames = 88_200;
        let input = sine(440.0, frames, 0.5);
        for tempo in [0.5f32, 0.8, 1.25, 2.0] {
            let tune = Tune { semitones: 0, cents: 0, tempo, vinyl: true };
            let out = run_shifter(&input, tune);
            let expected = (frames as f64 / f64::from(tempo)).round() as isize;
            assert!(((out.len() / 2) as isize - expected).abs() <= 32);
            let body = &out[out.len() / 5..out.len() * 4 / 5];
            let got_hz = measure_hz(body);
            let err = cents_err(got_hz, 440.0 * f64::from(tempo));
            assert!(err < 1.0, "vinyl tempo {tempo}: got {got_hz:.3} Hz ({err:.2} cents)");
        }
    }

    /// From 8 % too fast back to its own tempo in 32 small steps.
    #[test]
    fn a_tempo_that_glides_leaves_the_pitch_alone() {
        let course =
            (1..=32).fold(Course::steady(1.08), |c, i| c.then(1.0 + 0.25 * f64::from(i), 1.08 - 0.0025 * f64::from(i)));
        for (hz, rate, tune) in [
            (440.0, RATE, Tune::NEUTRAL),
            (110.0, 48_000, Tune::NEUTRAL),
            (440.0, RATE, Tune { semitones: -3, ..Tune::NEUTRAL }),
        ] {
            let tone = |i: u32| (TAU * hz * f64::from(i) / f64::from(rate)).sin() as f32 * 0.5;
            let mut input: Vec<f32> = (0..rate * 12).flat_map(|i| [tone(i); 2]).collect();
            // A hit that has to be heard when the course says so.
            let hit = 6 * rate as usize;
            (0..200).for_each(|i| input[(hit + i) * 2] = if i % 2 == 0 { 0.95 } else { -0.95 });
            let (mut s, mut out) = (Shifter::along(tune, course.clone(), rate, RATE), Vec::new());
            input.chunks(2 * 1152).for_each(|c| s.push(c, &mut out));
            s.finish(&mut out);
            assert_eq!(out.len() / 2, (course.at(12.0) * f64::from(RATE)).round() as usize);
            for part in [2..4, 7..9, 9..11] {
                let got = measure_hz(&out[part.start * 2 * RATE as usize..part.end * 2 * RATE as usize]);
                let off = cents_err(got, hz * tune.pitch_ratio());
                assert!(off < 3.0, "{hz} Hz between {part:?} s: {off} cents");
            }
            let loudest =
                out.iter()
                    .step_by(2)
                    .enumerate()
                    .fold((0, 0.0f32), |a, (i, x)| if x.abs() > a.1 { (i, x.abs()) } else { a });
            let off = loudest.0 as f64 / f64::from(RATE) - course.at(6.0);
            assert!((-0.002..0.01).contains(&off), "the hit is {off} s off");
        }
    }

    #[test]
    fn silence_stays_bit_exact_zero() {
        let silence = vec![0.0f32; 44100 * 2 * 2];
        for tune in [
            Tune { semitones: 5, cents: 0, tempo: 1.0, vinyl: false },
            Tune { semitones: -7, cents: 20, tempo: 1.35, vinyl: false },
            Tune { semitones: 0, cents: 0, tempo: 0.65, vinyl: true },
        ] {
            let out = run_shifter(&silence, tune);
            assert!(out.iter().all(|&s| s == 0.0), "silence had non-zero output for {tune:?}");
        }
    }

    #[test]
    fn other_rates_and_single_cents_are_exact_too() {
        for rate in [22_050u32, 48_000, 96_000, 192_000] {
            let tone = |i: u32| (TAU * 440.0 * f64::from(i) / f64::from(rate)).sin() as f32 * 0.5;
            let input: Vec<f32> = (0..rate * 2).flat_map(|i| [tone(i); 2]).collect();
            for tune in [
                Tune { semitones: 0, cents: 1, ..Tune::NEUTRAL },
                Tune { semitones: -4, cents: -37, tempo: 1.3, vinyl: false },
            ] {
                let mut s = Shifter::new(tune, rate, 48_000);
                let mut out = Vec::new();
                input.chunks(3000).for_each(|c| s.push(c, &mut out));
                s.finish(&mut out);
                assert_eq!(out.len() / 2, (96_000.0 / tune.tempo_ratio()).round() as usize, "{rate} Hz, {tune:?}");
                let hz = measure_hz(&out[out.len() / 5..out.len() * 4 / 5]) * 48_000.0 / f64::from(RATE);
                let off = cents_err(hz, 440.0 * tune.pitch_ratio());
                assert!(off < 0.3, "{rate} Hz, {tune:?}: {off} cents");
            }
        }
    }

    #[test]
    fn it_does_not_matter_how_the_song_is_cut_up() {
        let input = chord(&[110.0, 277.2, 440.0], 30_000, 0.8);
        let tune = Tune { semitones: 3, cents: 20, tempo: 0.9, vinyl: false };
        let whole = run_shifter(&input, tune);
        let (mut s, mut out, mut rest, mut n) = (Shifter::new(tune, RATE, RATE), Vec::new(), &input[..], 1);
        while !rest.is_empty() {
            n = n * 7 % 4001;
            let (part, more) = rest.split_at((n * 2).min(rest.len()));
            s.push(part, &mut out);
            rest = more;
        }
        s.finish(&mut out);
        assert_eq!(whole.len(), out.len());
        let off = whole.iter().zip(&out).fold(0.0f32, |a, (x, y)| a.max((x - y).abs()));
        assert!(off < 1e-5, "{off}");
    }

    /// What is only on the left stays there, and two tones that are a quarter of a turn apart stay so.
    #[test]
    fn everything_stays_in_its_place_between_left_and_right() {
        let mut noise = 7u32;
        let mut hiss = || {
            noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            noise as f32 / u32::MAX as f32 * 0.04 - 0.02
        };
        let turn = |i: usize, hz: f64| TAU * hz * i as f64 / f64::from(RATE);
        let wide: Vec<f32> = (0..200_000)
            .flat_map(|i| {
                let sum = |f: fn(f64) -> f64| [200.0, 523.0, 997.0].map(|hz| f(turn(i, hz)) as f32 * 0.2).iter().sum();
                let (l, r): (f32, f32) = (sum(f64::sin), sum(f64::cos));
                [l + hiss(), r + hiss()]
            })
            .collect();
        for tune in [
            Tune { semitones: 5, ..Tune::NEUTRAL },
            Tune { semitones: 12, ..Tune::NEUTRAL },
            Tune { tempo: 0.5, ..Tune::NEUTRAL },
        ] {
            let left: Vec<f32> = wide.as_chunks::<2>().0.iter().flat_map(|f| [f[0], 0.0]).collect();
            let loudest = run_shifter(&left, tune).as_chunks::<2>().0.iter().fold(0.0f32, |a, f| a.max(f[1].abs()));
            assert!(loudest < 1e-5, "{tune:?}: {loudest} got over to the right");
            let turned: Vec<f32> = wide.as_chunks::<2>().0.iter().flat_map(|f| [f[0], -f[0]]).collect();
            let sum =
                run_shifter(&turned, tune).as_chunks::<2>().0.iter().fold(0.0f32, |a, f| a.max((f[0] + f[1]).abs()));
            assert!(sum < 1e-5, "{tune:?}: opposite sides leave {sum}");
            for part in run_shifter(&wide, tune)[40_000..].as_chunks::<20_000>().0 {
                let sum = |f: fn(&[f32; 2]) -> f32| part.as_chunks::<2>().0.iter().map(f).sum::<f32>();
                let alike = sum(|f| f[0] * f[1]) / (sum(|f| f[0] * f[0]) * sum(|f| f[1] * f[1])).sqrt();
                assert!(alike.abs() < 0.02, "{tune:?}: left and right have become alike by {alike}");
            }
        }
    }

    /// Hits on a drum over a chord. Pieces that overlap would sound them before their time and more than once.
    #[test]
    fn a_beat_keeps_its_edge() {
        let mut song = chord(&[110.0, 220.0, 330.0], 300_000, 0.4);
        let mut noise = 7u32;
        let hits: Vec<usize> = (1..13).map(|n| n * 22_050 + 777 * (n % 3)).collect();
        for hit in &hits {
            for i in 0..5000 {
                noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let x = (noise as f32 / u32::MAX as f32 - 0.5) * (-(i as f32) / 800.0).exp();
                song[(hit + i) * 2] += x;
                song[(hit + i) * 2 + 1] += x;
            }
        }
        // The chord has no part in the differences between samples.
        let sharp = |s: &[f32]| s.windows(5).step_by(2).map(|w| (w[4] - 2.0 * w[2] + w[0]).powi(2)).sum::<f32>();
        for tune in [
            Tune { semitones: 5, ..Tune::NEUTRAL },
            Tune { semitones: -5, ..Tune::NEUTRAL },
            Tune { tempo: 0.7, ..Tune::NEUTRAL },
            Tune { tempo: 1.6, ..Tune::NEUTRAL },
        ] {
            let out = run_shifter(&song, tune);
            for hit in &hits[1..11] {
                let at = (*hit as f64 / tune.tempo_ratio()) as usize;
                let (early, hit) =
                    (sharp(&out[(at - 3000) * 2..(at - 200) * 2]), sharp(&out[(at - 200) * 2..(at + 1500) * 2]));
                assert!(early < hit * 1e-3, "{tune:?}: {early} before the hit and {hit} in it");
            }
        }
    }

    const USUAL: [Tune; 4] = [
        Tune { semitones: 2, ..Tune::NEUTRAL },
        Tune { semitones: -3, ..Tune::NEUTRAL },
        Tune { tempo: 0.8, ..Tune::NEUTRAL },
        Tune { tempo: 1.2, ..Tune::NEUTRAL },
    ];

    fn power(s: &[f32]) -> f64 {
        s.iter().map(|x| f64::from(*x) * f64::from(*x)).sum::<f64>() / s.len() as f64
    }

    /// Two strings next to each other on a bass. Pieces of 90 ms cannot tell them apart: half of the sound was
    /// something else with those.
    #[test]
    fn deep_tones_next_to_each_other_stay_clean() {
        let input = chord(&[110.0, 123.0, 330.0, 346.0], 6 * RATE as usize, 0.8);
        for tune in USUAL {
            let out = run_shifter(&input, tune);
            for part in out[2 * RATE as usize..].as_chunks::<{ 2 * RATE as usize }>().0.iter().take(3) {
                let left: Vec<f64> = part.iter().step_by(2).map(|x| f64::from(*x)).collect();
                // Each tone has a line of its own in a window of one second.
                let window = |i: usize| 1.0 - (TAU * (i as f64 + 0.5) / left.len() as f64).cos();
                let all: f64 = left.iter().enumerate().map(|(i, x)| (x * window(i)).powi(2)).sum();
                let tones = [110.0, 123.0, 330.0, 346.0].map(|hz| {
                    let (mut c, mut s) = (0.0, 0.0);
                    for (i, x) in left.iter().enumerate() {
                        let turn = TAU * hz * tune.pitch_ratio() * i as f64 / f64::from(RATE);
                        (s, c) = (s + x * window(i) * turn.sin(), c + x * window(i) * turn.cos());
                    }
                    (s * s + c * c) * 3.0 / left.len() as f64
                });
                let rest = 1.0 - tones.iter().sum::<f64>() / all;
                assert!(rest < 0.12, "{tune:?}: {rest} of the sound is something else");
            }
        }
    }

    #[test]
    fn noise_is_as_loud_as_before() {
        let mut noise = 7u32;
        let input: Vec<f32> = (0..400_000)
            .map(|_| {
                noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                noise as f32 / u32::MAX as f32 * 0.5 - 0.25
            })
            .collect();
        // What gets past half of the rate, and what is missing below it, is no loss.
        for (tune, there) in USUAL.into_iter().zip([1.0, 2f64.powf(-0.25), 1.0, 1.0]) {
            let out = run_shifter(&input, tune);
            let off = 10.0 * (power(&out[20_000..out.len() - 20_000]) / power(&input) / there).log10();
            assert!(off.abs() < 0.75, "{tune:?}: {off} dB");
        }
    }

    /// The tones of a voice meet once in each wave. If they lose their step the peaks go, and it sounds hollow.
    #[test]
    fn a_voice_keeps_its_shape() {
        let mut turn = 0.0;
        let input: Vec<f32> = (0..6 * RATE)
            .flat_map(|i| {
                turn += 180.0 * (1.0 + 0.02 * (TAU * 5.5 * f64::from(i) / f64::from(RATE)).sin()) / f64::from(RATE);
                let sum: f64 = (1..=20).map(|k| (TAU * turn * f64::from(k)).cos() / f64::from(k).sqrt()).sum();
                [sum as f32 * 0.08; 2]
            })
            .collect();
        let crest = |s: &[f32]| {
            let each = s
                .as_chunks::<4000>()
                .0
                .iter()
                .map(|c| c.iter().fold(0.0f32, |a, b| a.max(b.abs())) / power(c).sqrt() as f32);
            each.clone().sum::<f32>() / each.count() as f32
        };
        for tune in USUAL {
            let out = run_shifter(&input, tune);
            let kept = crest(&out[40_000..out.len() - 40_000]) / crest(&input);
            assert!(kept > 0.85, "{tune:?}: {kept} of the peaks are left");
        }
    }

    #[test]
    fn a_song_at_full_scale_stays_below_it() {
        let mut input = chord(&[82.4, 164.8, 247.0, 392.0, 659.0, 988.0, 1318.0], 200_000, 5.0);
        input.iter_mut().for_each(|x| *x = x.clamp(-1.0, 1.0));
        let run = |ceiling: Option<f32>, channels: usize| {
            let (mut t, mut out) = (Tuner::new(Way::Music(USUAL[0]), channels, RATE), Vec::new());
            for part in input.chunks(2304) {
                ceiling.into_iter().for_each(|c| t.limit(c));
                t.push(part, &mut out);
            }
            t.finish(&mut out);
            out
        };
        let top = |s: &[f32]| s.iter().fold(0.0f32, |a, b| a.max(b.abs()));
        let free = run(None, 2);
        assert!(top(&free) > 1.2, "without a ceiling it gets to {}", top(&free));
        for (ceiling, channels) in [(1.0, 2), (1.0, 1), (1.3, 2)] {
            let out = run(Some(ceiling), channels);
            assert_eq!(out.len(), free.len());
            assert!(top(&out) <= ceiling * 1.0001, "{}", top(&out));
        }
        // Where nothing has to be held back not a bit is changed.
        assert_eq!(run(Some(10.0), 2), free);
    }

    #[test]
    fn it_starts_and_ends_as_loud_as_it_goes_on() {
        let input = sine(500.0, 60_000, 0.5);
        for tune in [Tune { semitones: 4, ..Tune::NEUTRAL }, Tune { tempo: 0.6, ..Tune::NEUTRAL }] {
            let out = run_shifter(&input, tune);
            let top = |s: &[f32]| s.iter().fold(0.0f32, |a, b| a.max(b.abs()));
            for part in [&out[..300], &out[1000..3000], &out[out.len() - 1200..out.len() - 200]] {
                assert!((top(part) - 0.5).abs() < 0.06, "{tune:?}: {}", top(part));
            }
        }
    }

    #[test]
    fn a_broken_file_is_not_heard_for_longer_than_it_is_broken() {
        let good = sine(440.0, 120_000, 0.5);
        for tune in [Tune { semitones: 3, ..Tune::NEUTRAL }, Tune { tempo: 1.5, vinyl: true, ..Tune::NEUTRAL }] {
            let clean = run_shifter(&good, tune);
            for bad in [f32::NAN, f32::INFINITY, 1e30] {
                let mut input = good.clone();
                input[60_000] = bad;
                let out = run_shifter(&input, tune);
                assert!(out.iter().all(|x| x.is_finite() && x.abs() < 20.0), "{tune:?}, {bad}");
                let late = clean.len() - 20_000;
                let level = |s: &[f32]| (s.iter().map(|x| x * x).sum::<f32>() / s.len() as f32).sqrt();
                assert!((level(&out[late..]) - level(&clean[late..])).abs() < 0.01, "{tune:?}, {bad}");
            }
        }
        // Numbers near nothing would take the processor many times as long.
        let faint: Vec<f32> = good.iter().map(|x| x * 1e-38).collect();
        assert!(run_shifter(&faint, Tune { semitones: 3, ..Tune::NEUTRAL }).iter().all(|x| *x == 0.0));
    }

    #[test]
    fn any_number_of_channels_is_changed_alike() {
        let way = Way::Music(Tune { semitones: 7, tempo: 0.8, ..Tune::NEUTRAL });
        let run = |samples: &[f32], channels, way| {
            let (mut t, mut out) = (Tuner::new(way, channels, RATE), Vec::new());
            samples.chunks(channels * 1000).for_each(|c| t.push(c, &mut out));
            t.finish(&mut out);
            out
        };
        let (a, b) = (sine(300.0, 30_000, 0.5), sine(700.0, 30_000, 0.4));
        let stereo = run(&a, 2, way);
        let one: Vec<f32> = a.iter().step_by(2).copied().collect();
        assert!(run(&one, 1, way).iter().eq(stereo.iter().step_by(2)));
        let three: Vec<f32> =
            a.as_chunks::<2>().0.iter().zip(b.as_chunks::<2>().0).flat_map(|(a, b)| [a[0], a[1], b[0]]).collect();
        let out = run(&three, 3, way);
        assert_eq!(out.len() / 3, stereo.len() / 2);
        assert!(out.as_chunks::<3>().0.iter().zip(stereo.as_chunks::<2>().0).all(|(o, s)| o[..2] == s[..]));
        assert!(out.as_chunks::<3>().0.iter().map(|o| o[2]).eq(run(&b, 2, way).iter().step_by(2).copied()));
        assert_eq!(run(&one, 1, Way::Speech(2.0)).len(), 15_000);
    }
}
