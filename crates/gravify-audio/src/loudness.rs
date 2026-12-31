//! Measures how loud something is, after ITU-R BS.1770-4: for files that come without that number.

use crate::effects::{Biquad, Loudness};
use crate::{Decoder, Reader, Step};
use std::f64::consts::PI;

/// Longer files are not measured, as that would hold up their start.
const LONGEST: f64 = 15.0 * 60.0;

pub struct Meter {
    head: Biquad,
    low: Biquad,
    /// Frames in a tenth of a second.
    part: usize,
    filled: usize,
    sum: f64,
    parts: Vec<f32>,
    peak: f32,
}

impl Meter {
    pub fn new(rate: u32) -> Self {
        let rate = f64::from(rate.max(8000));
        // Both filters of the standard, computed for any rate.
        let k = (PI * 1681.974450955533 / rate).tan();
        let (vh, q) = (10f64.powf(3.999843853973347 / 20.0), 0.7071752369554196);
        let vb = vh.powf(0.4996667741545416);
        let head = Biquad::new(
            [vh + vb * k / q + k * k, 2.0 * (k * k - vh), vh - vb * k / q + k * k],
            [1.0 + k / q + k * k, 2.0 * (k * k - 1.0), 1.0 - k / q + k * k],
        );
        let (k, q) = ((PI * 38.13547087602444 / rate).tan(), 0.5003270373238773);
        let a0 = 1.0 + k / q + k * k;
        let low = Biquad::new([a0, -2.0 * a0, a0], [a0, 2.0 * (k * k - 1.0), 1.0 - k / q + k * k]);
        Self { head, low, part: (rate / 10.0) as usize, filled: 0, sum: 0.0, parts: Vec::new(), peak: 0.0 }
    }

    pub fn push(&mut self, frames: &[f32]) {
        for f in frames.as_chunks::<2>().0 {
            for (side, s) in f.iter().enumerate() {
                self.peak = self.peak.max(s.abs());
                let x = self.head.run(side, f64::from(*s));
                self.sum += self.low.run(side, x).powi(2);
            }
            self.filled += 1;
            if self.filled == self.part {
                self.parts.push((self.sum / self.part as f64) as f32);
                (self.filled, self.sum) = (0, 0.0);
            }
        }
    }

    /// `None` if there was nothing but silence, or less than 0.4 s.
    pub fn result(&self) -> Option<Loudness> {
        let lufs = |power: f64| -0.691 + 10.0 * power.log10();
        let blocks: Vec<f64> =
            self.parts.windows(4).map(|w| w.iter().map(|p| f64::from(*p)).sum::<f64>() / 4.0).collect();
        let mean = |above: f64| {
            let loud = blocks.iter().filter(|p| **p > 0.0 && lufs(**p) > above);
            let (n, sum) = loud.fold((0, 0.0), |(n, sum), p| (n + 1, sum + p));
            (n > 0).then(|| lufs(sum / f64::from(n)))
        };
        let integrated = mean(mean(-70.0)? - 10.0)? as f32;
        Some(Loudness { integrated, peak: 20.0 * self.peak.log10() })
    }
}

/// Decodes a whole file on this PC. Takes a thousandth of its length.
pub fn measure(file: &Reader) -> Option<Loudness> {
    let mut decoder = Decoder::open(file).ok()??;
    let rate = decoder.rate();
    if decoder.total().is_some_and(|n| n as f64 / f64::from(rate) > LONGEST) {
        return None;
    }
    let (mut meter, mut frames, mut out) = (Meter::new(rate), 0.0, Vec::new());
    while decoder.next(&mut out) == Step::Done && frames / f64::from(rate) < LONGEST {
        frames += (out.len() / 2) as f64;
        meter.push(&out);
        out.clear();
    }
    meter.result()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(rate: u32, db: f64, seconds: f64) -> Vec<f32> {
        let gain = 10f64.powf(db / 20.0);
        let wave = |i: usize| (gain * (2.0 * PI * 1000.0 * i as f64 / f64::from(rate)).sin()) as f32;
        (0..(f64::from(rate) * seconds) as usize).flat_map(|i| [wave(i); 2]).collect()
    }

    fn of(rate: u32, parts: &[(f64, f64)]) -> f32 {
        let mut meter = Meter::new(rate);
        for (db, seconds) in parts {
            meter.push(&sine(rate, *db, *seconds));
        }
        meter.result().unwrap().integrated
    }

    /// The first five signals with which the EBU checks meters (Tech 3341), each to be met within 0.1.
    #[test]
    fn signals_with_a_known_loudness() {
        for rate in [44100, 48000, 96000] {
            assert!((of(rate, &[(-23.0, 20.0)]) + 23.0).abs() < 0.1);
            assert!((of(rate, &[(-33.0, 20.0)]) + 33.0).abs() < 0.1);
        }
        assert!((of(48000, &[(-36.0, 10.0), (-23.0, 60.0), (-36.0, 10.0)]) + 23.0).abs() < 0.1);
        let quiet = [(-72.0, 10.0), (-36.0, 10.0), (-23.0, 60.0), (-36.0, 10.0), (-72.0, 10.0)];
        assert!((of(48000, &quiet) + 23.0).abs() < 0.1);
        assert!((of(48000, &[(-26.0, 20.0), (-20.0, 20.1), (-26.0, 20.0)]) + 23.0).abs() < 0.1);
    }

    #[test]
    fn silence_has_none() {
        let mut meter = Meter::new(44100);
        meter.push(&vec![0.0; 88200]);
        assert_eq!(meter.result(), None);
    }

    #[test]
    fn the_peak() {
        let mut meter = Meter::new(44100);
        meter.push(&sine(44100, -6.0, 1.0));
        assert!((meter.result().unwrap().peak + 6.0).abs() < 0.05);
    }
}
