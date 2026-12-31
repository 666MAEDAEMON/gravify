use crate::{file::File, Result, INVALID};
pub type Row = Vec<f32>;
pub struct Matrix {
    values: Vec<i8>,
    width: usize,
    scale: f32,
    bias: Row,
}
pub struct Quant {
    values: Vec<i8>,
    scale: f32,
}
impl Quant {
    pub fn new(x: &[f32]) -> Self {
        let scale = x.iter().fold(1e-8f32, |a, b| a.max(b.abs())) / 127.;
        Self { values: x.iter().map(|v| (v / scale).round().clamp(-127., 127.) as i8).collect(), scale }
    }
}
impl Matrix {
    pub fn load(f: &File, key: &str, bias: &str, n: usize, m: usize, embedding: bool) -> Result<Self> {
        let t = f.get(key)?;
        if t.shape != [n, m] || t.kind != 16641 || t.raw.len() < n * m + 4 {
            return Err(INVALID);
        }
        let scale = f32::from_le_bytes(t.raw[n * m..n * m + 4].try_into().unwrap());
        if !scale.is_finite() || scale <= 0. {
            return Err(INVALID);
        }
        let width = if embedding { m } else { n };
        let values = t.raw[..n * m].iter().map(|&b| (b as i8).max(-127)).collect::<Vec<_>>();
        let bias = if bias.is_empty() { vec![0.; m] } else { f.vector(bias, m)? };
        Ok(Self { values, width, scale: 1. / scale, bias })
    }
    pub fn embedding(&self, index: usize) -> Row {
        let s = self.scale * (self.width as f32).sqrt();
        self.values[index * self.width..][..self.width].iter().map(|&x| x as f32 * s).collect()
    }
    pub fn score(&self, x: &Quant, i: usize) -> f32 {
        dot(&self.values[i * self.width..][..self.width], &x.values) as f32 * (x.scale * self.scale)
    }
    pub fn apply(&self, x: &[f32]) -> Row {
        let q = Quant::new(x);
        let scale = q.scale * self.scale;
        self.values
            .chunks_exact(self.width)
            .zip(&self.bias)
            .map(|(w, &b)| dot(w, &q.values) as f32 * scale + b)
            .collect()
    }
}

fn scalar(a: &[i8], b: &[i8]) -> i32 {
    a.iter().zip(b).map(|(&x, &y)| x as i32 * y as i32).sum()
}
fn dot(a: &[i8], b: &[i8]) -> i32 {
    #[cfg(target_arch = "x86_64")]
    if a.len() == b.len() && a.len().is_multiple_of(32) && is_x86_feature_detected!("avx2") {
        // SAFETY: both slices have the same number of complete 32-byte vectors.
        return unsafe { avx2(a, b) };
    }
    scalar(a, b)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
unsafe fn avx2(a: &[i8], b: &[i8]) -> i32 {
    use std::arch::x86_64::*;
    let mut acc = _mm256_setzero_si256();
    for i in (0..a.len()).step_by(32) {
        let x = _mm256_loadu_si256(a.as_ptr().add(i).cast());
        let y = _mm256_loadu_si256(b.as_ptr().add(i).cast());
        // Both inputs exclude -128, so two products fit in signed 16 bits.
        let pairs = _mm256_maddubs_epi16(_mm256_abs_epi8(x), _mm256_sign_epi8(y, x));
        acc = _mm256_add_epi32(acc, _mm256_madd_epi16(pairs, _mm256_set1_epi16(1)));
    }
    let mut lanes = [0i32; 8];
    _mm256_storeu_si256(lanes.as_mut_ptr().cast(), acc);
    lanes.iter().sum()
}

pub struct Norm {
    scale: Row,
    bias: Row,
}
impl Norm {
    pub fn load(f: &File, p: &str, d: usize) -> Result<Self> {
        Ok(Self { scale: f.vector(&format!("{p}_ln_scale"), d)?, bias: f.vector(&format!("{p}_ln_bias"), d)? })
    }
    pub fn residual(&self, mut x: Row, skip: &[f32]) -> Row {
        let n = x.len() as f32;
        for (v, b) in x.iter_mut().zip(skip) {
            *v += b;
        }
        let mean = x.iter().sum::<f32>() / n;
        let inv = (x.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / n + 1e-6).sqrt().recip();
        for ((v, s), b) in x.iter_mut().zip(&self.scale).zip(&self.bias) {
            *v = (*v - mean) * inv * s + b;
        }
        x
    }
}
#[test]
fn vector_dot_matches_scalar() {
    let a = (0..1536).map(|i| ((i * 67) % 255 - 127) as i8).collect::<Vec<_>>();
    let b = a.iter().copied().rev().collect::<Vec<_>>();
    assert_eq!(dot(&a, &b), scalar(&a, &b));
}
