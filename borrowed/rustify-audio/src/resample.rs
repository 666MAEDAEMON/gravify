//! Band-limited interpolation for fixed-rate conversion on the decoder worker.

pub(crate) const RADIUS: usize = 80;
const TAPS: usize = RADIUS * 2;
/// So many places between two frames are told apart. Between usual rates there are fewer, up to these from 22.05 to
/// 192 kHz, and then each place is exact.
const MOST_PHASES: u64 = 1280;

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

pub(crate) struct Sinc {
    /// The weights for each place between two frames, and those for the next frame at the end.
    rows: Vec<[f32; TAPS]>,
    /// What is converted now, one channel after the other, with the frames that the filter needs on both sides.
    lanes: Vec<Vec<f32>>,
    /// One frame of the output, still in the channels of the song.
    frame: Vec<f32>,
}

impl Sinc {
    pub(crate) fn new(source: u64, output: u64, channels: usize) -> Self {
        let phases = (output / gcd(source, output)).min(MOST_PHASES);
        let cutoff = 0.94 * (output as f64 / source as f64).min(1.);
        let row = |phase: u64| {
            let fraction = phase as f64 / phases as f64;
            let row: [f64; TAPS] = std::array::from_fn(|tap| {
                let x = tap as f64 - (RADIUS - 1) as f64 - fraction;
                let angle = std::f64::consts::PI * x / RADIUS as f64;
                let window = 0.42 + 0.5 * angle.cos() + 0.08 * (2. * angle).cos();
                let t = std::f64::consts::PI * cutoff * x;
                cutoff * window * if t.abs() < 1e-12 { 1. } else { t.sin() / t }
            });
            // Rounded only now: rows that are not equally loud are heard as another tone.
            let sum: f64 = row.iter().sum();
            row.map(|value| (value / sum) as f32)
        };
        Self { rows: (0..=phases).map(row).collect(), lanes: vec![Vec::new(); channels], frame: vec![0.; channels] }
    }

    /// Lays out `count` frames of `sound` from frame `first` on. Before its first and after its last frame it stands still.
    pub(crate) fn load(&mut self, sound: &[f32], first: usize, count: usize) {
        let channels = self.lanes.len();
        let frames = sound.len() / channels;
        let from = first.saturating_sub(RADIUS - 1);
        let to = (first + count + RADIUS).min(frames);
        for (c, lane) in self.lanes.iter_mut().enumerate() {
            lane.clear();
            lane.resize(RADIUS - 1 - (first - from), sound[c]);
            lane.extend(sound[from * channels..to * channels].chunks_exact(channels).map(|frame| frame[c]));
            lane.resize(count + TAPS - 1, sound[(frames - 1) * channels + c]);
        }
    }

    /// The sound `fraction` of a frame behind the frame `at` of those that were laid out.
    pub(crate) fn sample(&mut self, at: usize, fraction: f64) -> &[f32] {
        let row = &self.rows[(fraction * (self.rows.len() - 1) as f64 + 0.5) as usize];
        for (out, lane) in self.frame.iter_mut().zip(&self.lanes) {
            *out = weigh(row, lane[at..].first_chunk().expect("as many frames as were laid out"));
        }
        &self.frame
    }
}

fn weigh(row: &[f32; TAPS], sound: &[f32; TAPS]) -> f32 {
    // Eight sums side by side, which the compiler turns into a few wide instructions.
    let mut sums = [0f32; 8];
    for (row, sound) in row.as_chunks::<8>().0.iter().zip(sound.as_chunks::<8>().0) {
        for i in 0..8 {
            sums[i] += row[i] * sound[i];
        }
    }
    sums.iter().sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gain(source: u64, output: u64, hz: f64) -> f64 {
        let mut sinc = Sinc::new(source, output, 1);
        let tone: Vec<f32> =
            (0..source).map(|i| (std::f64::consts::TAU * hz * i as f64 / source as f64).sin() as f32).collect();
        sinc.load(&tone, 0, tone.len());
        let mut power = 0.;
        for n in 256..4096 {
            let position = n * source;
            let y = sinc.sample((position / output) as usize, (position % output) as f64 / output as f64)[0];
            power += f64::from(y).powi(2);
        }
        10. * (power * 2. / (4096. - 256.)).log10()
    }

    #[test]
    fn preserves_high_frequencies_and_rejects_foldback() {
        assert!(gain(44_100, 48_000, 15_000.).abs() < 0.2);
        assert!(gain(96_000, 48_000, 30_000.) < -75.);
    }
}
