//! Made-up signals, and how far what comes out of a converter is from what they are at the other rate.
#![allow(dead_code)]

use rustify_audio::{Converter, StreamDecoder, Way};
use std::f64::consts::{PI, TAU};
use std::sync::Arc;

/// What the song starts and ends with is not compared: more than half the filter at every rate.
pub const EDGE: usize = 2_000;

/// A song of floats, so that nothing is rounded and full scale is no limit.
pub fn song(rate: u32, channels: usize, samples: &[f32]) -> StreamDecoder {
    let bytes = samples.len() as u32 * 4;
    let mut wav = b"RIFF".to_vec();
    wav.extend((bytes + 36).to_le_bytes());
    wav.extend(b"WAVEfmt \x10\0\0\0\x03\0");
    wav.extend((channels as u16).to_le_bytes());
    wav.extend([rate, rate * 4 * channels as u32].map(u32::to_le_bytes).concat());
    wav.extend((channels as u16 * 4).to_le_bytes());
    wav.extend(b"\x20\0data");
    wav.extend(bytes.to_le_bytes());
    wav.extend(samples.iter().flat_map(|x| x.to_le_bytes()));
    StreamDecoder::bytes(Arc::new(wav), "wav").expect("a song of floats")
}

/// The borrowed converter, in blocks of 100 ms as the player asks for them.
pub fn borrowed(from: u32, to: u32, channels: usize, samples: &[f32]) -> Vec<f32> {
    let mut converter = Converter::new(song(from, channels, samples), Way::PLAIN, to, channels);
    let mut out = Vec::new();
    while !converter.render(to as usize / 10 * channels, &mut out) {}
    out
}

/// The one of our own player, which is always stereo.
pub fn own(from: u32, to: u32, samples: &[f32]) -> Vec<f32> {
    let mut converter = gravify_audio::resample::Resampler::new(from, to);
    let mut out = Vec::new();
    samples.chunks(2 * 1024).for_each(|part| converter.push(part, &mut out));
    converter.finish(&mut out);
    out
}

/// The same on both channels.
pub fn both(wave: impl Fn(usize) -> f64, frames: usize) -> Vec<f32> {
    (0..frames).flat_map(|n| [wave(n) as f32; 2]).collect()
}

pub fn left(samples: &[f32]) -> Vec<f64> {
    samples.iter().step_by(2).map(|x| f64::from(*x)).collect()
}

pub fn db(x: f64) -> f64 {
    20. * x.max(1e-12).log10()
}

pub fn rms(x: &[f64]) -> f64 {
    (x.iter().map(|x| x * x).sum::<f64>() / x.len() as f64).sqrt()
}

pub fn inner(x: &[f64]) -> &[f64] {
    &x[EDGE..x.len() - EDGE]
}

/// How loud a tone still is, how far it was moved in frames of the output, and what else is there, all of it together.
pub struct Heard {
    pub gain: f64,
    pub late: f64,
    pub rest: Vec<f64>,
}

/// Takes a tone of `hz` out of `x`, whose first sample is frame `first`. Exact, since the frequency is known.
pub fn without(x: &[f64], first: usize, rate: u32, hz: f64) -> Heard {
    let turn = |i: usize| (TAU * hz * (first + i) as f64 / f64::from(rate)).sin_cos();
    let (mut ss, mut cc, mut sc, mut xs, mut xc) = (0., 0., 0., 0., 0.);
    for (i, x) in x.iter().enumerate() {
        let (s, c) = turn(i);
        (ss, cc, sc, xs, xc) = (ss + s * s, cc + c * c, sc + s * c, xs + x * s, xc + x * c);
    }
    let det = ss * cc - sc * sc;
    let (a, b) = ((xs * cc - xc * sc) / det, (xc * ss - xs * sc) / det);
    let rest = x.iter().enumerate().map(|(i, x)| x - a * turn(i).0 - b * turn(i).1).collect();
    Heard { gain: a.hypot(b), late: -b.atan2(a) / TAU / hz * f64::from(rate), rest }
}

/// A tone of `level` through a converter: its gain in dB, how late it is, and the rest in dB below the tone.
pub fn tone(convert: impl Fn(&[f32]) -> Vec<f32>, [from, to]: [u32; 2], hz: f64, level: f64) -> (f64, f64, f64) {
    let input = both(|n| level * (TAU * hz * n as f64 / f64::from(from)).sin(), from as usize);
    let out = left(&convert(&input));
    let heard = without(inner(&out), EDGE, to, hz);
    (db(heard.gain / level), heard.late, db(rms(&heard.rest) * 2f64.sqrt() / level))
}

/// A tone that does not fit into the output: what is left of it in dB.
pub fn foldback(convert: impl Fn(&[f32]) -> Vec<f32>, from: u32, hz: f64) -> f64 {
    let input = both(|n| 0.5 * (TAU * hz * n as f64 / f64::from(from)).sin(), from as usize);
    db(rms(inner(&left(&convert(&input)))) * 2f64.sqrt() / 0.5)
}

/// From 20 Hz to 20 kHz in one second, as the phase at a time.
pub fn sweep(t: f64) -> f64 {
    let k = (1000f64).ln();
    0.5 * (TAU * 20. / k * ((k * t).exp() - 1.)).sin()
}

/// Noise up to 19 kHz as a sum of tones, so that it is known at every rate.
pub fn hiss(t: f64) -> f64 {
    let mut dice = 7u64;
    let mut roll = || {
        dice = dice.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (dice >> 33) as f64 / (1u64 << 31) as f64
    };
    (0..200).map(|_| (TAU * (20. + 18_980. * roll()) * t + TAU * roll()).sin()).sum::<f64>() / 40.
}

/// Noise that differs from sample to sample.
pub fn noise(frames: usize) -> Vec<f32> {
    let mut dice = 11u64;
    let next = |_| {
        dice = dice.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        ((dice >> 33) as f64 / (1u64 << 30) as f64 - 1.) as f32 * 0.5
    };
    (0..frames * 2).map(next).collect()
}

/// How far the converter is from the same wave made at the other rate, in dB below that.
pub fn error(convert: impl Fn(&[f32]) -> Vec<f32>, [from, to]: [u32; 2], wave: impl Fn(f64) -> f64) -> f64 {
    let out = left(&convert(&both(|n| wave(n as f64 / f64::from(from)), from as usize)));
    let want: Vec<f64> = (0..out.len()).map(|n| wave(n as f64 / f64::from(to))).collect();
    let far: Vec<f64> = out.iter().zip(&want).map(|(a, b)| a - b).collect();
    db(rms(inner(&far)) / rms(inner(&want)))
}

/// The strongest tone in the first 32,768 samples, in dB of full scale, and where it is. For the rest behind a tone.
pub fn strongest(x: &[f64], rate: u32) -> (f64, f64) {
    const N: usize = 1 << 15;
    let window = |i: usize| {
        let a = TAU * i as f64 / N as f64;
        0.35875 - 0.48829 * a.cos() + 0.14128 * (2. * a).cos() - 0.01168 * (3. * a).cos()
    };
    let mut re: Vec<f64> = (0..N).map(|i| x[i] * window(i)).collect();
    let mut im = vec![0.; N];
    for i in 0..N {
        let j = i.reverse_bits() >> (usize::BITS - N.trailing_zeros());
        if i < j {
            re.swap(i, j);
        }
    }
    let mut half = 1;
    while half < N {
        for start in (0..N).step_by(2 * half) {
            for k in 0..half {
                let (s, c) = (-PI * k as f64 / half as f64).sin_cos();
                let (a, b) = (start + k, start + k + half);
                let (r, i) = (re[b] * c - im[b] * s, re[b] * s + im[b] * c);
                (re[b], im[b]) = (re[a] - r, im[a] - i);
                (re[a], im[a]) = (re[a] + r, im[a] + i);
            }
        }
        half *= 2;
    }
    let size = |i: usize| re[i].hypot(im[i]) * 2. / N as f64 / 0.35875;
    let best = (1..N / 2).max_by(|a, b| size(*a).total_cmp(&size(*b))).unwrap();
    (db(size(best)), best as f64 * f64::from(rate) / N as f64)
}
