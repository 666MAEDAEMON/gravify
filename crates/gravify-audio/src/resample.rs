//! Changes the sampling rate with a windowed sinc. Goes on from one song to the next without a seam.

/// Input frames on each side of an output frame.
const HALF: usize = 24;
const TAPS: usize = HALF * 2;
/// Of the lower of both rates. What is above would come back as other tones.
const PASS: f64 = 0.93;
/// The shape of the window: about 90 dB down.
const BETA: f64 = 9.0;

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

fn bessel(x: f64) -> f64 {
    let (mut sum, mut term) = (1.0, 1.0);
    for k in 1..40 {
        term *= (x / 2.0 / f64::from(k)).powi(2);
        sum += term;
    }
    sum
}

#[derive(Clone)]
pub struct Resampler {
    from: u32,
    to: u32,
    /// One set of weights for each place between two input frames.
    weights: std::sync::Arc<[f32]>,
    up: usize,
    down: usize,
    taps: usize,
    /// Input that is still needed.
    left: Vec<f32>,
    right: Vec<f32>,
    /// The place between two input frames, in parts of `up`.
    phase: usize,
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Self {
        let (from, to) = (from.max(1), to.max(1));
        let d = gcd(from, to);
        let (up, down) = ((to / d) as usize, (from / d) as usize);
        // Fewer frames come out than go in: the filter has to be longer.
        let stretch = (f64::from(from) / f64::from(to)).max(1.0);
        let taps = if from == to { 0 } else { (TAPS as f64 * stretch).ceil() as usize / 2 * 2 };
        let mut weights = Vec::with_capacity(up * taps);
        let cut = PASS / stretch;
        for phase in 0..if from == to { 0 } else { up } {
            let at = phase as f64 / up as f64 + (taps / 2 - 1) as f64;
            let row: Vec<f64> = (0..taps)
                .map(|i| {
                    let x = i as f64 - at;
                    let sinc = if x == 0.0 {
                        1.0
                    } else {
                        (std::f64::consts::PI * x * cut).sin() / (std::f64::consts::PI * x * cut)
                    };
                    let w = (1.0 - (x / (taps / 2) as f64).powi(2)).max(0.0);
                    sinc * bessel(BETA * w.sqrt())
                })
                .collect();
            let sum: f64 = row.iter().sum();
            weights.extend(row.iter().map(|w| (w / sum) as f32));
        }
        let mut new = Self { from, to, weights: weights.into(), up, down, taps, left: vec![], right: vec![], phase: 0 };
        new.reset();
        new
    }

    pub fn from(&self) -> u32 {
        self.from
    }

    pub fn to(&self) -> u32 {
        self.to
    }

    /// Forgets what came before. The first frame out is the first frame in.
    pub fn reset(&mut self) {
        self.phase = 0;
        let before = (self.taps / 2).saturating_sub(1);
        for side in [&mut self.left, &mut self.right] {
            side.clear();
            side.resize(before, 0.0);
        }
    }

    /// Takes frames and appends as many as can be made from them.
    pub fn push(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if self.from == self.to {
            out.extend_from_slice(input);
            return;
        }
        for f in input.as_chunks::<2>().0 {
            self.left.push(f[0]);
            self.right.push(f[1]);
        }
        let mut at = 0;
        while at + self.taps <= self.left.len() {
            let weights = &self.weights[self.phase * self.taps..(self.phase + 1) * self.taps];
            for side in [&self.left, &self.right] {
                out.push(dot(weights, &side[at..at + self.taps]));
            }
            self.phase += self.down;
            at += self.phase / self.up;
            self.phase %= self.up;
        }
        let at = at.min(self.left.len());
        self.left.drain(..at);
        self.right.drain(..at);
    }

    /// Frames that will come out later for input that is already here.
    pub fn delay(&self) -> usize {
        self.taps / 2 * self.up / self.down.max(1)
    }

    /// What is left when nothing follows.
    pub fn finish(&mut self, out: &mut Vec<f32>) {
        let silence = vec![0.0; self.taps / 2 * 2];
        self.push(&silence, out);
        self.reset();
    }
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    // Eight sums at a time, which the compiler turns into one instruction.
    let mut sums = [0.0f32; 8];
    let ((x, x_rest), (y, y_rest)) = (a.as_chunks::<8>(), b.as_chunks::<8>());
    let rest: f32 = x_rest.iter().zip(y_rest).map(|(a, b)| a * b).sum();
    for (a, b) in x.iter().zip(y) {
        for i in 0..8 {
            sums[i] += a[i] * b[i];
        }
    }
    sums.iter().sum::<f32>() + rest
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(rate: u32, hz: f64, n: usize) -> Vec<f32> {
        let wave = |i: usize| (std::f64::consts::TAU * hz * i as f64 / f64::from(rate)).sin() as f32 * 0.5;
        (0..n).flat_map(|i| [wave(i), -wave(i)]).collect()
    }

    #[test]
    fn a_tone_stays_the_same_tone() {
        for (from, to) in [(48000, 44100), (22050, 44100), (44100, 48000), (96000, 44100), (44100, 44100)] {
            for hz in [100.0, 1000.0, 8000.0] {
                let mut r = Resampler::new(from, to);
                let mut out = Vec::new();
                for part in tone(from, hz, from as usize).chunks(2 * 777) {
                    r.push(part, &mut out);
                }
                r.finish(&mut out);
                assert!((out.len() as i64 / 2 - i64::from(to)).abs() <= 1, "{from} {to}: {}", out.len() / 2);
                let want = tone(to, hz, to as usize);
                let far = |i: usize| (out[i] - want[i]).abs();
                let worst = (2000..want.len() - 2000).map(far).fold(0.0, f32::max);
                assert!(worst < 0.001, "{from} {to} {hz}: {worst}");
            }
        }
    }

    #[test]
    fn what_does_not_fit_is_gone() {
        let mut r = Resampler::new(48000, 44100);
        let mut out = Vec::new();
        r.push(&tone(48000, 23500.0, 48000), &mut out);
        let worst = out[2000..].iter().fold(0.0f32, |a, b| a.max(b.abs()));
        assert!(worst < 0.001, "{worst}");
    }
}
