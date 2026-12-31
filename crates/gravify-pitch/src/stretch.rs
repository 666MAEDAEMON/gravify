//! Plays faster or slower without another pitch.
//!
//! Short pieces of the sound are laid over each other at the usual pace, but taken from the song at another one. Each
//! piece may move by a few milliseconds so that it continues the wave of the piece before.

/// Seconds between two pieces, and the length of the overlap.
const STEP: f64 = 0.015;
/// How far a piece may move to either side.
const PLAY: f64 = 0.010;
/// Only every so many-th frame is compared at first.
const COARSE: usize = 4;

pub struct Stretch {
    speed: f64,
    step: usize,
    play: usize,
    /// Left and right by turns, from frame `base` of the song on.
    input: Vec<f32>,
    /// The mean of both sides, for comparing.
    mean: Vec<f32>,
    base: usize,
    /// Pieces that were made.
    pieces: u64,
    /// Where the last piece came from.
    last: usize,
    given: u64,
    taken: u64,
    window: Vec<f32>,
}

impl Stretch {
    pub fn new(speed: f64, rate: u32) -> Self {
        let step = (STEP * f64::from(rate)) as usize;
        let window = (0..step).map(|i| {
            let x = (i as f64 + 0.5) / step as f64 * std::f64::consts::FRAC_PI_2;
            x.sin().powi(2) as f32
        });
        Self {
            speed,
            step,
            play: (PLAY * f64::from(rate)) as usize,
            input: Vec::new(),
            mean: Vec::new(),
            base: 0,
            pieces: 0,
            last: 0,
            given: 0,
            taken: 0,
            window: window.collect(),
        }
    }

    pub fn push(&mut self, frames: &[f32], out: &mut Vec<f32>) {
        self.input.extend_from_slice(frames);
        self.mean.extend(frames.as_chunks::<2>().0.iter().map(|f| f[0] + f[1]));
        self.taken += frames.len() as u64 / 2;
        self.make(out);
    }

    /// The rest of the song. Its length is exactly the one of the song divided by the speed.
    pub fn finish(&mut self, out: &mut Vec<f32>) {
        let want = (self.taken as f64 / self.speed).round() as u64;
        let silence = vec![0.0; (2 * self.step + 2 * self.play) * 2];
        while self.given < want {
            self.input.extend_from_slice(&silence);
            self.mean.extend(silence.as_chunks::<2>().0.iter().map(|_| 0.0));
            self.make(out);
        }
        out.truncate(out.len() - (self.given - want) as usize * 2);
    }

    /// A piece takes `2 * step` frames of the song: the first half fades in over the last half of the piece before.
    fn make(&mut self, out: &mut Vec<f32>) {
        loop {
            let ideal = (self.pieces as f64 * self.step as f64 * self.speed) as usize;
            if ideal + self.play + 2 * self.step > self.base + self.mean.len() {
                break;
            }
            let from = if self.pieces == 0 { 0 } else { self.best(ideal) };
            let new = (from - self.base) * 2;
            if self.pieces == 0 {
                out.extend_from_slice(&self.input[new..new + self.step * 2]);
            } else {
                let old = (self.last + self.step - self.base) * 2;
                for i in 0..self.step {
                    let up = self.window[i];
                    for side in 0..2 {
                        let (a, b) = (self.input[old + i * 2 + side], self.input[new + i * 2 + side]);
                        out.push(a * (1.0 - up) + b * up);
                    }
                }
            }
            self.last = from;
            self.pieces += 1;
            self.given += self.step as u64;
            let next = (self.pieces as f64 * self.step as f64 * self.speed) as usize;
            let keep = next.saturating_sub(self.play).min(self.last + self.step);
            let gone = keep.saturating_sub(self.base).min(self.mean.len());
            self.input.drain(..gone * 2);
            self.mean.drain(..gone);
            self.base += gone;
        }
    }

    /// The place near `ideal` that looks most like what would have followed the last piece.
    fn best(&self, ideal: usize) -> usize {
        let old = &self.mean[self.last + self.step - self.base..][..self.step];
        let likeness = |at: usize, every: usize| {
            let new = &self.mean[at - self.base..][..self.step];
            let (mut both, mut power) = (0.0f32, 1e-9f32);
            for (a, b) in old.iter().step_by(every).zip(new.iter().step_by(every)) {
                both += a * b;
                power += b * b;
            }
            both / power.sqrt()
        };
        let find = |places: &mut dyn Iterator<Item = usize>, every: usize| {
            let start = (ideal, likeness(ideal, every));
            places.map(|at| (at, likeness(at, every))).fold(start, |a, b| if b.1 > a.1 { b } else { a }).0
        };
        let low = ideal.saturating_sub(self.play).max(self.base);
        let rough = find(&mut (low..=ideal + self.play).step_by(COARSE), COARSE);
        let near = rough.saturating_sub(COARSE).max(low)..=(rough + COARSE).min(ideal + self.play);
        let start = (rough, likeness(rough, 1));
        near.map(|at| (at, likeness(at, 1))).fold(start, |a, b| if b.1 > a.1 { b } else { a }).0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    const RATE: u32 = 44100;

    fn all(input: &[f32], speed: f64) -> Vec<f32> {
        let (mut s, mut out) = (Stretch::new(speed, RATE), Vec::new());
        for part in input.chunks(2 * 1152) {
            s.push(part, &mut out);
        }
        s.finish(&mut out);
        out
    }

    /// Periods of a tone, counted by its way up through zero.
    fn hz(s: &[f32]) -> f64 {
        let left: Vec<f32> = s.as_chunks::<2>().0.iter().map(|f| f[0]).collect();
        let ups: Vec<f64> = left
            .windows(2)
            .enumerate()
            .filter(|(_, w)| w[0] < 0.0 && w[1] >= 0.0)
            .map(|(i, w)| i as f64 + f64::from(-w[0] / (w[1] - w[0])))
            .collect();
        (ups.len() - 1) as f64 / (ups[ups.len() - 1] - ups[0]) * f64::from(RATE)
    }

    #[test]
    fn the_pitch_stays_and_the_length_changes() {
        for tone in [110.0, 440.0, 2500.0] {
            let input: Vec<f32> = (0..200_000)
                .flat_map(|i| [(TAU * tone * f64::from(i) / f64::from(RATE)).sin() as f32 * 0.5; 2])
                .collect();
            for speed in [0.5, 0.8, 1.05, 1.5, 2.0, 3.5] {
                let out = all(&input, speed);
                assert_eq!(out.len() / 2, (200_000.0 / speed).round() as usize, "{speed}");
                let body = &out[4000..out.len() - 8000];
                let got = hz(body);
                assert!((got / tone - 1.0).abs() < 0.005, "{tone} Hz at {speed}: {got}");
                // Pieces that do not fit together would make it quieter in between.
                let quiet = body.chunks(2 * 882).map(|c| c.iter().fold(0.0f32, |a, b| a.max(b.abs())));
                assert!(quiet.fold(1.0, f32::min) > 0.45, "{tone} Hz at {speed}");
            }
        }
    }

    #[test]
    fn events_stay_in_their_place() {
        // A sound of 40 ms in every second, as long as a short syllable. At double speed half of everything has to be
        // left out, so something much shorter can get lost.
        let mut input = vec![0.0; 44100 * 2 * 10];
        for s in 0..10 {
            for i in 0..1764 {
                let wave = (TAU * 300.0 * i as f64 / f64::from(RATE)).sin() as f32;
                input[(s * 44100 + 22050 + i) * 2] = wave * 0.8;
            }
        }
        for speed in [0.7, 1.3, 2.0] {
            let out = all(&input, speed);
            for s in 0..10 {
                let want = (f64::from(s) + 0.5) / speed;
                let near = ((want - 0.03) * 44100.0) as usize..((want + 0.03) * 44100.0) as usize;
                let loud = out[near.start * 2..near.end * 2].iter().any(|v| *v > 0.4);
                assert!(loud, "the sound at {s}.5 s at speed {speed}");
                let before = ((want - 0.2) * 44100.0) as usize * 2..((want - 0.05) * 44100.0) as usize * 2;
                assert!(out[before].iter().all(|v| v.abs() < 0.01), "nothing comes early at {s}.5 s");
            }
        }
    }
}
