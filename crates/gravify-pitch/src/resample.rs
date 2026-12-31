//! Takes sound at another pace, which moves pitch and speed together, as on a turntable.

use crate::clean;
use std::f64::consts::PI;

/// Zero crossings of the filter to either side, when nothing has to be left out.
const REACH: usize = 64;
const PHASES: usize = 256;
const BETA: f64 = 9.0;
/// What part of the band stays, so that nothing audible folds back.
const PASS: f64 = 0.96;

pub(crate) struct Resampler {
    /// Frames of the song for one frame of the output.
    step: f64,
    half: usize,
    /// One row of `2 * half` weights for each place between two frames, and the first one again at the end.
    table: Vec<f32>,
    /// The row for the place of one frame.
    row: Vec<f32>,
    left: Vec<f32>,
    right: Vec<f32>,
    /// Where the next frame of the output lies, from the first of its weights on.
    at: f64,
}

fn bessel(x: f64) -> f64 {
    let (mut sum, mut term, mut k) = (1.0, 1.0, 1.0);
    while term > 1e-9 * sum {
        term *= (x / (2.0 * k)).powi(2);
        sum += term;
        k += 1.0;
    }
    sum
}

impl Resampler {
    pub fn new(step: f64) -> Self {
        // To leave out more, the filter has to be longer. Multiples of eight make it fit the lanes of the processor.
        let half = (REACH as f64 * step.max(1.0) / 8.0).ceil() as usize * 8;
        let cut = PASS / step.max(1.0);
        let top = bessel(BETA);
        let mut table = Vec::with_capacity((PHASES + 1) * 2 * half);
        for phase in 0..=PHASES {
            let middle = (half - 1) as f64 + phase as f64 / PHASES as f64;
            let start = table.len();
            let mut sum = 0.0;
            for i in 0..2 * half {
                let x = i as f64 - middle;
                let sinc = if x == 0.0 { cut } else { (PI * x * cut).sin() / (PI * x) };
                let edge = 1.0 - (x / half as f64).powi(2);
                let weight = if edge > 0.0 { sinc * bessel(BETA * edge.sqrt()) / top } else { 0.0 };
                sum += weight;
                table.push(weight as f32);
            }
            table[start..].iter_mut().for_each(|w| *w = (f64::from(*w) / sum) as f32);
        }
        let lead = || vec![0.0; half - 1];
        Self { step, half, table, row: vec![0.0; 2 * half], left: lead(), right: lead(), at: 0.0 }
    }

    pub fn push(&mut self, frames: &[f32], out: &mut Vec<f32>) {
        self.left.extend(frames.as_chunks::<2>().0.iter().map(|f| clean(f[0])));
        self.right.extend(frames.as_chunks::<2>().0.iter().map(|f| clean(f[1])));
        let taps = 2 * self.half;
        while self.at as usize + taps <= self.left.len() {
            let from = self.at as usize;
            let place = (self.at - from as f64) * PHASES as f64;
            let row = place as usize * taps;
            let part = (place - place.floor()) as f32;
            let (a, b) = (&self.table[row..row + taps], &self.table[row + taps..row + 2 * taps]);
            for (row, (a, b)) in self.row.iter_mut().zip(a.iter().zip(b)) {
                *row = a + (b - a) * part;
            }
            for side in [&self.left, &self.right] {
                out.push(weigh(&self.row, &side[from..from + taps]));
            }
            self.at += self.step;
        }
        let gone = (self.at as usize).min(self.left.len());
        if gone >= 2048 {
            self.left.drain(..gone);
            self.right.drain(..gone);
            self.at -= gone as f64;
        }
    }

    /// What still lies in the filter.
    pub fn finish(&mut self, out: &mut Vec<f32>) {
        let silence = vec![0.0; 2 * (self.half + self.step.ceil() as usize)];
        self.push(&silence, out);
    }
}

fn weigh(row: &[f32], x: &[f32]) -> f32 {
    let mut sum = [0.0f32; 16];
    for (row, x) in row.as_chunks::<16>().0.iter().zip(x.as_chunks::<16>().0) {
        for i in 0..16 {
            sum[i] += row[i] * x[i];
        }
    }
    sum.iter().sum()
}
