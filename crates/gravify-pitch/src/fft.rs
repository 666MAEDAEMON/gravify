//! A complex Fourier transform of a fixed size, a power of two. It works in place and allocates nothing.

use std::f64::consts::TAU;

pub(crate) struct Fft {
    size: usize,
    /// Pairs of places that change their contents before the transform.
    swaps: Vec<(u32, u32)>,
    /// The turns of all stages behind each other: 1, 2, 4, … of them.
    cos: Vec<f32>,
    sin: Vec<f32>,
}

impl Fft {
    pub fn new(size: usize) -> Self {
        assert!(size.is_power_of_two() && size > 1);
        let shift = usize::BITS - size.trailing_zeros();
        let swaps = (0..size).map(|i| (i, i.reverse_bits() >> shift)).filter(|(i, j)| i < j);
        let swaps = swaps.map(|(i, j)| (i as u32, j as u32)).collect();
        let (mut cos, mut sin) = (Vec::with_capacity(size), Vec::with_capacity(size));
        let mut half = 1;
        while half < size {
            for k in 0..half {
                let (s, c) = (-TAU * k as f64 / (2 * half) as f64).sin_cos();
                cos.push(c as f32);
                sin.push(s as f32);
            }
            half *= 2;
        }
        Self { size, swaps, cos, sin }
    }

    /// Without a factor: there and back multiplies by the size. To go back, give the two parts in the other order.
    pub fn run(&self, re: &mut [f32], im: &mut [f32]) {
        let (re, im) = (&mut re[..self.size], &mut im[..self.size]);
        for &(i, j) in &self.swaps {
            re.swap(i as usize, j as usize);
            im.swap(i as usize, j as usize);
        }
        // The first stage only adds and subtracts.
        for (r, i) in re.as_chunks_mut::<2>().0.iter_mut().zip(im.as_chunks_mut::<2>().0) {
            *r = [r[0] + r[1], r[0] - r[1]];
            *i = [i[0] + i[1], i[0] - i[1]];
        }
        let mut half = 2;
        while half < self.size {
            let (cos, sin) = (&self.cos[half - 1..2 * half - 1], &self.sin[half - 1..2 * half - 1]);
            for (r, i) in re.chunks_exact_mut(2 * half).zip(im.chunks_exact_mut(2 * half)) {
                let ((ra, rb), (ia, ib)) = (r.split_at_mut(half), i.split_at_mut(half));
                let up = ra.iter_mut().zip(ia.iter_mut());
                let down = rb.iter_mut().zip(ib.iter_mut());
                for (((ra, ia), (rb, ib)), (c, s)) in up.zip(down).zip(cos.iter().zip(sin)) {
                    let (tr, ti) = (*rb * c - *ib * s, *rb * s + *ib * c);
                    (*rb, *ib) = (*ra - tr, *ia - ti);
                    (*ra, *ia) = (*ra + tr, *ia + ti);
                }
            }
            half *= 2;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_finds_a_turn_in_its_place_and_goes_back() {
        let n = 1024;
        let fft = Fft::new(n);
        let turn = |i: usize| TAU * 37.0 * i as f64 / n as f64;
        let start: (Vec<f32>, Vec<f32>) = (0..n).map(|i| (turn(i).cos() as f32, turn(i).sin() as f32)).unzip();
        let (mut re, mut im) = start.clone();
        fft.run(&mut re, &mut im);
        for k in 0..n {
            let want = if k == 37 { n as f32 } else { 0.0 };
            assert!((re[k] - want).abs() < 1e-2 && im[k].abs() < 1e-2, "{k}: {} {}", re[k], im[k]);
        }
        fft.run(&mut im, &mut re);
        for i in 0..n {
            assert!((re[i] / n as f32 - start.0[i]).abs() < 1e-5 && (im[i] / n as f32 - start.1[i]).abs() < 1e-5);
        }
    }
}
