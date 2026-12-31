//! The energy of two pieces of sound with one Fourier transform: one piece is the real part, the other the imaginary one.

use std::f32::consts::TAU;

pub(crate) struct Two {
    window: Vec<f32>,
    /// Where each point goes before the first step.
    place: Vec<u32>,
    /// The turns of every step, one after the other.
    turns: [Vec<f32>; 2],
    re: Vec<f32>,
    im: Vec<f32>,
}

impl Two {
    /// `size` is a power of two.
    pub fn new(size: usize) -> Self {
        let shift = u32::BITS - size.trailing_zeros();
        let halves = std::iter::successors(Some(1), |half| Some(half * 2)).take_while(|half| *half < size);
        let angles = halves.flat_map(|half| (0..half).map(move |i| -TAU * i as f32 / (2 * half) as f32));
        let (re, im) = angles.map(|a| (a.cos(), a.sin())).unzip();
        Self {
            window: (0..size).map(|i| 0.5 - 0.5 * (TAU * (i as f32 + 0.5) / size as f32).cos()).collect(),
            place: (0..size as u32).map(|i| i.reverse_bits() >> shift).collect(),
            turns: [re, im],
            re: vec![0.0; size],
            im: vec![0.0; size],
        }
    }

    pub fn size(&self) -> usize {
        self.window.len()
    }

    /// Puts the energy at each frequency from 0 to half the rate into `out`. A full tone gives about 1.
    pub fn run(&mut self, sound: [&[f32]; 2], out: &mut [Vec<f32>; 2]) {
        let n = self.window.len();
        for (((a, b), w), to) in sound[0][..n].iter().zip(&sound[1][..n]).zip(&self.window).zip(&self.place) {
            (self.re[*to as usize], self.im[*to as usize]) = (a * w, b * w);
        }
        let mut half = 1;
        while half < n {
            let turns = [&self.turns[0][half - 1..][..half], &self.turns[1][half - 1..][..half]];
            for (re, im) in self.re.chunks_exact_mut(2 * half).zip(self.im.chunks_exact_mut(2 * half)) {
                let ((ar, br), (ai, bi)) = (re.split_at_mut(half), im.split_at_mut(half));
                let low = ar.iter_mut().zip(ai);
                let high = br.iter_mut().zip(bi);
                for (((ar, ai), (br, bi)), (tr, ti)) in low.zip(high).zip(turns[0].iter().zip(turns[1])) {
                    let (r, i) = (*br * tr - *bi * ti, *br * ti + *bi * tr);
                    (*br, *bi) = (*ar - r, *ai - i);
                    (*ar, *ai) = (*ar + r, *ai + i);
                }
            }
            half *= 2;
        }
        let scale = 4.0 / (n * n) as f32;
        let [first, second] = out;
        first.clear();
        second.clear();
        for k in 0..=n / 2 {
            let other = (n - k) % n;
            let (r, i, or, oi) = (self.re[k], self.im[k], self.re[other], self.im[other]);
            first.push(((r + or).powi(2) + (i - oi).powi(2)) * scale);
            second.push(((i + oi).powi(2) + (or - r).powi(2)) * scale);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_tones_do_not_mix() {
        let tone = |k: f32| (0..1024).map(|i| (TAU * k * i as f32 / 1024.0).sin()).collect::<Vec<_>>();
        let mut out = [Vec::new(), Vec::new()];
        Two::new(1024).run([&tone(50.0), &tone(200.0)], &mut out);
        let top = |v: &[f32]| (0..v.len()).max_by(|a, b| v[*a].total_cmp(&v[*b])).unwrap();
        assert_eq!((top(&out[0]), top(&out[1]), out[0].len()), (50, 200, 513));
        assert!((out[0][50] - 1.0).abs() < 0.01 && out[0][200] < 1e-6 && out[1][50] < 1e-6);
    }
}
