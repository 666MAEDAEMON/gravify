//! A Fourier transform of real sound that gives the energy of each frequency. It allocates nothing while it runs.

use std::f32::consts::TAU;

pub(crate) struct Spectrum {
    window: Vec<f32>,
    turns: Vec<[f32; 2]>,
    points: Vec<[f32; 2]>,
}

impl Spectrum {
    /// `size` is a power of two.
    pub fn new(size: usize) -> Self {
        let turn = |i: usize| -TAU * i as f32 / size as f32;
        Self {
            window: (0..size).map(|i| 0.5 - 0.5 * (TAU * (i as f32 + 0.5) / size as f32).cos()).collect(),
            turns: (0..size / 2).map(|i| [turn(i).cos(), turn(i).sin()]).collect(),
            points: vec![[0.0; 2]; size],
        }
    }

    pub fn size(&self) -> usize {
        self.window.len()
    }

    /// The energy at each frequency from 0 to half the rate. A full tone gives about 1.
    pub fn run(&mut self, sound: &[f32], out: &mut Vec<f32>) {
        let n = self.window.len();
        let shift = usize::BITS - n.trailing_zeros();
        for (i, (x, w)) in sound.iter().zip(&self.window).enumerate() {
            self.points[i.reverse_bits() >> shift] = [x * w, 0.0];
        }
        let mut half = 1;
        while half < n {
            let step = n / 2 / half;
            for block in self.points.chunks_exact_mut(2 * half) {
                let (low, high) = block.split_at_mut(half);
                for ((a, b), t) in low.iter_mut().zip(high).zip(self.turns.iter().step_by(step)) {
                    let by = [b[0] * t[0] - b[1] * t[1], b[0] * t[1] + b[1] * t[0]];
                    *b = [a[0] - by[0], a[1] - by[1]];
                    *a = [a[0] + by[0], a[1] + by[1]];
                }
            }
            half *= 2;
        }
        let scale = 16.0 / (n * n) as f32;
        out.clear();
        out.extend(self.points[..=n / 2].iter().map(|[re, im]| (re * re + im * im) * scale));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_is_where_it_belongs() {
        let mut spectrum = Spectrum::new(1024);
        let sound: Vec<f32> = (0..1024).map(|i| (TAU * 37.0 * i as f32 / 1024.0).sin()).collect();
        let mut out = Vec::new();
        spectrum.run(&sound, &mut out);
        assert!((out[37] - 1.0).abs() < 0.01, "{}", out[37]);
        assert!(out.iter().enumerate().all(|(i, e)| i.abs_diff(37) < 2 || *e < 1e-3));
    }
}
