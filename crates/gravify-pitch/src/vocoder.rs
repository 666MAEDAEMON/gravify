//! Plays music faster or slower without another pitch.
//!
//! The sound is taken apart into pieces that overlap by three quarters, and put together again at another distance. For
//! the waves of two pieces to go on into each other, every partial is turned until it continues what would have come
//! after the last piece in the song (Puckette, "Phase-locked vocoder", 1995). A partial is a peak of the spectrum, and
//! everything around the peak turns with it, which keeps the shape of the sound (Laroche and Dolson, "Improved phase
//! vocoder time-scale modification of audio", 1999).
//!
//! No length of a piece suits everything. Deep tones that go on need long ones to be told apart, and high tones short
//! ones to stay sharp. So there are three lengths at once, each for its part of the hearing. All of them come from the
//! same place in the song, and where two parts meet the higher one turns as the lower one does, so that a tone between
//! them stays one tone. The long pieces are only heard where single tones go on evenly. Everything else in the deep
//! comes from those of middle length.
//!
//! The partials of a voice belong together. Turned one by one they lose their step, and the voice sounds as if it came
//! out of a pipe. So a piece may come from up to 8 ms beside its place if a whole number of waves fits in between:
//! then almost nothing has to be turned.
//!
//! Left and right are the two parts of one complex signal. Both get the same turn, so the difference between them, and
//! with it the place of each instrument, is exactly the one of the recording. It also takes one transform instead of
//! two.
//!
//! A beat has no partials that go on. Pieces laid at another distance would sound it several times, a few milliseconds
//! apart, and take its edge. So while a beat goes through the pieces, the song goes by at its own speed, and makes up
//! for it afterwards.
//!
//! All numbers below were chosen with `examples/quality.rs`.

use crate::{clean, course::Course, fft::Fft};
use std::collections::VecDeque;
use std::f64::consts::TAU;

/// A partial that is so many times as strong as a frame before is new. It starts as it was recorded.
const ONSET: f32 = 8.0;

/// A beat is where the sound of 6 ms is so many times as strong as what was before it.
const BEAT: f32 = 6.0;
/// Frames that are compared to find one.
const GRAIN: usize = 256;
/// The part of a piece to either side of its middle in which a beat stays whole. Outside of it, it is too quiet.
const WHOLE: f64 = 0.4;
/// How fast the song goes back to its place after a beat, at most.
const BACK: f64 = 0.5;
/// Overlapping pieces.
const LAPS: usize = 4;
/// Bins to either side that are looked at together.
const AROUND: usize = 8;
/// Where the long pieces hand over to the middle ones, and those to the short ones. In Hz, from here to there.
const DEEP: (f64, f64) = (600.0, 720.0);
const HIGH: (f64, f64) = (3000.0, 3600.0);
/// A beat that makes the deep tones so many times as strong is one of them too.
const THUMP: f32 = 2.5;
/// The part of a long piece to either side of its middle that has to be free of those.
const CALM: f64 = 0.4;
/// How far from its place a piece may come from, in seconds, and how much that has to be worth.
const REACH: f64 = 0.008;
const COST: f32 = 0.3;
/// Only every so many-th place is looked at. The best one lies on the curve between them.
const COARSE: usize = 4;
/// Where the partials of a voice are looked for, in Hz.
const VOICE: (f64, f64) = (200.0, 2500.0);
/// How alike the sound has to be a wave further on: from here on it may be a voice, and from there on it is one.
const ALIKE: (f64, f64) = (0.65, 0.85);
/// A voice comes back to its recorded shape by so much of a turn with each piece, in radians.
const PULL: f32 = 0.2;
/// Loudness that is given back where pieces do not fit together. A little more than the pieces next to each other tell.
const BACKUP: f32 = -0.5 * 1.25;
/// What part of the loudness comes from each piece itself, and from it together with the next three.
const SHARED: [f32; 4] = [0.4861, 0.4720, 0.0417, 0.0002];

/// Frames of one piece: about 90 ms at any rate.
fn size(rate: u32) -> usize {
    let size = (f64::from(rate.max(8000)) * 0.0929).round() as usize;
    // 48 kHz has the size of 44.1 kHz.
    (size * 3 / 4).next_power_of_two()
}

/// Left and right are the two parts of one complex signal, so its bins from the end are the mirrored ones.
type Spectrum = [Vec<f32>; 2];

/// One part of the hearing, from the deep to the high tones, with pieces of the length that suits it.
struct Band {
    size: usize,
    hop: usize,
    fft: Fft,
    window: Vec<f32>,
    /// How much of each bin is taken from here.
    share: Vec<f32>,
    /// Bins from here to there matter.
    bins: std::ops::Range<usize>,
    /// Those and a few more to either side. Nothing is worked out for the others.
    scope: std::ops::Range<usize>,
    /// Up to this bin it follows the band below.
    tied: usize,
    /// The middle of the last piece in the song, unless that was silent.
    last: Option<usize>,
    now: Spectrum,
    goal: Spectrum,
    power: Vec<f32>,
    before_power: Vec<f32>,
    turn: Vec<f32>,
    peaks: Vec<usize>,
    pull: f32,
    sums: Vec<[f32; 3]>,
}

/// From 0 to 1 between two pitches.
fn slope(hz: f64, (from, to): (f64, f64)) -> f64 {
    let x = ((hz - from) / (to - from)).clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

impl Band {
    fn new(size: usize, rate: f64, low: Option<(f64, f64)>, high: Option<(f64, f64)>) -> Self {
        let half = size / 2;
        let both = || [vec![0.0; size], vec![0.0; size]];
        let hz = |k: usize| k as f64 * rate / size as f64;
        let share = |k| low.map_or(1.0, |l| slope(hz(k), l)) * high.map_or(1.0, |h| 1.0 - slope(hz(k), h));
        let share: Vec<f32> = (0..=half).map(|k| share(k) as f32).collect();
        let first = share.iter().position(|s| *s > 0.0).unwrap_or(0);
        let end = share.iter().rposition(|s| *s > 0.0).unwrap_or(half) + 1;
        Self {
            size,
            hop: size / LAPS,
            fft: Fft::new(size),
            window: (0..size).map(|i| (0.5 - 0.5 * (TAU * i as f64 / size as f64).cos()) as f32).collect(),
            share,
            bins: first..end,
            scope: first.saturating_sub(AROUND).max(1)..(end + 2 * AROUND).min(half),
            tied: low.map_or(0, |l| (l.1 / rate * size as f64) as usize),
            last: None,
            now: both(),
            goal: both(),
            // At a very low rate the bins that are looked at together go past the end.
            power: vec![0.0; half + 1 + AROUND],
            before_power: vec![0.0; half + 1 + AROUND],
            turn: vec![0.0; half + 1],
            peaks: Vec::with_capacity(half / 2),
            pull: 0.0,
            sums: vec![[0.0; 3]; half + 1 + AROUND],
        }
    }

    /// The spectrum of a piece whose first frame is the first one here. `false` if it is silent.
    fn load(&self, left: &[f32], right: &[f32], to: &mut Spectrum) -> bool {
        let (left, right) = (&left[..self.size], &right[..self.size]);
        if left.iter().chain(right).all(|x| *x == 0.0) {
            return false;
        }
        let [re, im] = to;
        for (to, (x, w)) in re.iter_mut().zip(left.iter().zip(&self.window)) {
            *to = x * w;
        }
        for (to, (x, w)) in im.iter_mut().zip(right.iter().zip(&self.window)) {
            *to = x * w;
        }
        self.fft.run(re, im);
        true
    }

    /// Finds where the sound consists of single tones that go on as they are, from the present piece and the next one.
    fn steady(&mut self, to: &mut [f32]) {
        let [re, im] = &self.goal;
        let end = self.bins.end;
        let power = |k: usize| {
            let m = (self.size - k) % self.size;
            re[k] * re[k] + im[k] * im[k] + re[m] * re[m] + im[m] * im[m]
        };
        let sums = &mut self.sums;
        let (mut a, mut b, mut c) = (power(0), power(1), power(2));
        sums[..end + AROUND].fill([0.0; 3]);
        for k in 2..end + AROUND - 2 {
            let peak = b > a && b >= c;
            if peak {
                (sums[k - 2][1], sums[k - 1][1], sums[k][1]) = (a, b, c);
            }
            sums[k - 1][0] = b;
            sums[k - 1][2] = (b.sqrt() - self.before_power[k - 1].sqrt()).powi(2);
            (a, b, c) = (b, c, power(k + 1));
        }
        let mut sum = [0.0f32; 3];
        for k in 0..end + AROUND {
            (0..3).for_each(|i| sum[i] += sums[k][i]);
            if k >= 2 * AROUND {
                (0..3).for_each(|i| sum[i] -= sums[k - 2 * AROUND][i]);
            }
            if k >= AROUND && k - AROUND < end {
                let all = f64::from(sum[0].max(1e-12));
                let pure = slope(f64::from(sum[1]) / all, (0.85, 0.95));
                let still = 1.0 - slope(f64::from(sum[2]) / all, (0.05, 0.2));
                to[k - AROUND] = (pure * still) as f32;
            }
        }
    }

    /// Turns what is in `goal` by what the last piece was turned.
    fn aim(&mut self) {
        let [re, im] = &mut self.goal;
        for k in self.scope.clone() {
            let (s, c) = self.turn[k].sin_cos();
            spin(re, im, k, self.size - k, s, c);
        }
    }

    /// Turns each partial so that the sound goes on. Where it is `tied`, as the band below does.
    fn follow(&mut self, below: Option<&Band>, fresh: bool, longer: f32, heard: Option<&[f32]>) {
        let size = self.size;
        let [re, im] = &mut self.now;
        let [gr, gi] = &self.goal;
        let (first, top) = (self.scope.start, self.scope.end - 1);
        for k in first..=top {
            let m = size - k;
            self.power[k] = re[k] * re[k] + im[k] * im[k] + re[m] * re[m] + im[m] * im[m];
        }
        if fresh {
            self.turn.fill(0.0);
            return;
        }
        // Peaks far below the strongest one only follow what lies next to them.
        let least = self.power[first..=top].iter().fold(0.0f32, |a, b| a.max(*b)) * 1e-12;
        self.peaks.clear();
        for (k, w) in self.power[first..=top].windows(5).enumerate() {
            if w[2] > least && w[2] >= w[1] && w[2] > w[3] && w[2] >= w[0] && w[2] > w[4] {
                self.peaks.push(first + k + 2);
            }
        }
        let mut start = first;
        for (n, &k) in self.peaks.iter().enumerate() {
            let end = self.peaks.get(n + 1).map_or(top, |next| {
                // The border is where it is quietest between the two.
                let between = &self.power[k..*next];
                let low = between.iter().enumerate().min_by(|a, b| a.1.total_cmp(b.1)).map_or(0, |(i, _)| i);
                k + low
            });
            let was = self.before_power[k - 1].max(self.before_power[k]).max(self.before_power[k + 1]);
            let turn = if let Some(below) = below.filter(|_| k <= self.tied && heard.is_none_or(|h| h[2 * k] > 0.5)) {
                let times = below.size / size;
                let (mut s, mut c) = (0.0, 0.0);
                for j in (k - 1) * times..=(k + 1) * times {
                    let (a, b) = below.turn[j].sin_cos();
                    (s, c) = (s + a * below.power[j], c + b * below.power[j]);
                }
                s.atan2(c)
            } else if self.power[k] > ONSET * was {
                0.0
            } else {
                let (mut c, mut s) = (0.0, 0.0);
                for k in k - 1..=k + 1 {
                    let m = size - k;
                    c += re[k] * gr[k] + im[k] * gi[k] + re[m] * gr[m] + im[m] * gi[m];
                    s += gi[k] * re[k] - gr[k] * im[k] - gi[m] * re[m] + gr[m] * im[m];
                }
                let turn = s.atan2(c);
                turn - turn.clamp(-self.pull, self.pull)
            };
            if longer.abs() < 1e-3 {
                self.turn[start..=end].fill(turn);
            } else {
                // What lies before or behind the middle of the piece gets further away from it.
                self.turn[k] = turn;
                let across = |a: usize, b: usize| {
                    let (m, n) = (size - a, size - b);
                    let c = re[b] * re[a] + im[b] * im[a] + re[n] * re[m] + im[n] * im[m];
                    let s = im[b] * re[a] - re[b] * im[a] - im[n] * re[m] + re[n] * im[m];
                    // The middle is half a piece from the start.
                    (-s).atan2(-c) * longer
                };
                for j in k + 1..=end {
                    self.turn[j] = self.turn[j - 1] + across(j - 1, j);
                }
                for j in (start..k).rev() {
                    self.turn[j] = self.turn[j + 1] - across(j, j + 1);
                }
            }
            let (mut both, mut old, mut new) = (0.0f32, 1e-20f32, 1e-20f32);
            for k in start..=end {
                let (s, c) = self.turn[k].sin_cos();
                let m = size - k;
                spin(re, im, k, m, s, c);
                both += re[k] * gr[k] + im[k] * gi[k] + re[m] * gr[m] + im[m] * gi[m];
                old += gr[k] * gr[k] + gi[k] * gi[k] + gr[m] * gr[m] + gi[m] * gi[m];
                new += re[k] * re[k] + im[k] * im[k] + re[m] * re[m] + im[m] * im[m];
            }
            // Where the pieces do not fit together, less than their loudness is left. That is given back.
            let fit = (both / (old * new).sqrt()).clamp(0.0, 1.0);
            let left = SHARED[0] + fit * (SHARED[1] + fit * (SHARED[2] + fit * SHARED[3]));
            let up = left.powf(BACKUP);
            for k in start..=end {
                let m = size - k;
                (re[k], im[k], re[m], im[m]) = (re[k] * up, im[k] * up, re[m] * up, im[m] * up);
            }
            start = end + 1;
        }
    }

    /// Back to sound, into the middle of what is there.
    fn add(&mut self, tail: &mut [Vec<f32>; 2], share: impl Fn(usize) -> f32) {
        let half = self.size / 2;
        let [re, im] = &mut self.now;
        let (from, to) = (self.scope.start, self.scope.end);
        for part in [&mut *re, &mut *im] {
            // The lowest bin has no partner, and the one at half of the rate no meaning.
            part[usize::from(from == 1)..from].fill(0.0);
            part[to..=self.size - to].fill(0.0);
            part[self.size - from + 1..].fill(0.0);
        }
        if from == 1 {
            (re[0], im[0]) = (re[0] * share(0), im[0] * share(0));
        }
        for k in from..to {
            let (s, m) = (share(k), self.size - k);
            (re[k], im[k], re[m], im[m]) = (re[k] * s, im[k] * s, re[m] * s, im[m] * s);
        }
        self.fft.run(im, re);
        // The squares of the windows add up to 3/8 of a piece per hop.
        let scale = 1.0 / (0.375 * LAPS as f32) / self.size as f32;
        for (tail, now) in tail.iter_mut().zip([re, im]) {
            let from = tail.len() / 2 - half;
            for (to, (x, w)) in tail[from..].iter_mut().zip(now.iter().zip(&self.window)) {
                *to += x * w * scale;
            }
        }
    }
}

fn spin(re: &mut [f32], im: &mut [f32], k: usize, m: usize, s: f32, c: f32) {
    (re[k], im[k]) = (re[k] * c - im[k] * s, re[k] * s + im[k] * c);
    (re[m], im[m]) = (re[m] * c + im[m] * s, im[m] * c - re[m] * s);
}

pub(crate) struct Vocoder {
    /// In frames of the output and of the song.
    course: Course,
    /// Frames of the song for one frame of the output, right now.
    speed: f64,
    size: usize,
    bands: [Band; 3],
    /// The spectrum at a place that was looked at, and how alike it is to what is expected, by distance.
    near: Spectrum,
    known: Option<usize>,
    likeness: Spectrum,
    likeness_fft: Fft,
    /// Left and right from frame `base` on. The song itself starts at `lead`.
    left: Vec<f32>,
    right: Vec<f32>,
    base: usize,
    lead: usize,
    /// Where the middle of the next piece would be if there were no beats, from the start of the song on.
    even: f64,
    /// The middle of the last piece.
    middle: Option<usize>,
    /// The last beat, those that come, how strong they are, and whether it is one of the deep tones too.
    beats: VecDeque<(usize, f32, Option<bool>)>,
    /// How strong the deep tones are in each grain, up to the last one that was heard.
    deep: VecDeque<f32>,
    pole: [f32; 2],
    heard: usize,
    level: f32,
    end: f32,
    back: f64,
    /// So many frames after the middle of a piece have to be known.
    ahead: usize,
    free: f64,
    /// How much longer the sound gets here, and the place that says so.
    longer: f64,
    before: f64,
    rate: f64,
    reach: f64,
    /// Bins of the middle pieces where a voice is looked for. Below 10 kHz there are fewer of them than it would take.
    range: std::ops::Range<usize>,
    /// How much of the deep tones the long pieces give, for the last few of them.
    deepness: [Vec<f32>; 3],
    /// What the pieces so far add to the output that is still to come.
    tail: [Vec<f32>; 2],
    step: usize,
    /// Steps that were made, the first of them before the song starts.
    steps: usize,
    skip: usize,
    taken: u64,
    given: u64,
}

impl Vocoder {
    pub fn new(course: Course, rate: u32) -> Self {
        let size = size(rate);
        let (slowest, fastest) = course.range();
        let hz = f64::from(rate);
        // It may get slower for that, but never by more than half.
        let back = if slowest < 1.0 { BACK.min(slowest / (2.0 - 2.0 * slowest)) } else { BACK };
        let (long, short) = (2 * size, size / 2);
        let (whole, reach) = (WHOLE * size as f64, REACH * hz);
        // As far as another beat matters, and until it is certain which of two it is.
        let beats = whole * (2.0 + 2.0 * back) / back * fastest + (size / 4 + GRAIN) as f64;
        // The next of the long pieces, and the beats around it.
        let shift = whole * (1.0 - slowest).max(fastest - 1.0).max(0.0);
        let next = (long / LAPS) as f64;
        let long_ones =
            (next + (long / 2) as f64).max(next * fastest + CALM * long as f64 + (size / 4 + 5 * GRAIN) as f64);
        let lead = (2 + fastest.ceil() as usize) * size;
        let start = || {
            let mut v = Vec::with_capacity(8 * size);
            v.resize(lead, 0.0);
            v
        };
        Self {
            speed: course.speed(0.0),
            course,
            size,
            bands: [
                Band::new(long, hz, None, Some(DEEP)),
                Band::new(size, hz, None, Some(HIGH)),
                Band::new(short, hz, Some(HIGH), None),
            ],
            near: [vec![0.0; size], vec![0.0; size]],
            known: None,
            likeness: [vec![0.0; size / COARSE], vec![0.0; size / COARSE]],
            likeness_fft: Fft::new(size / COARSE),
            left: start(),
            right: start(),
            base: 0,
            lead,
            even: 0.0,
            middle: None,
            // The start is one as well.
            beats: VecDeque::from([(lead, f32::MAX, Some(true))]),
            deep: VecDeque::from([0.0; 16]),
            pole: [0.0; 2],
            heard: lead,
            level: 0.0,
            end: 0.0,
            back,
            ahead: beats.max(shift + reach + long_ones) as usize + 2,
            free: 1.0,
            longer: 1.0,
            before: f64::MIN,
            rate: hz,
            reach,
            range: (VOICE.0 / hz * size as f64) as usize..((VOICE.1 / hz * size as f64) as usize).min(size / COARSE),
            deepness: [vec![0.0; size + 1], vec![0.0; size + 1], vec![0.0; size + 1]],
            tail: [vec![0.0; long], vec![0.0; long]],
            step: short / LAPS,
            steps: 0,
            skip: long,
            taken: 0,
            given: 0,
        }
    }

    pub fn push(&mut self, frames: &[f32], out: &mut Vec<f32>) {
        self.left.extend(frames.as_chunks::<2>().0.iter().map(|f| clean(f[0])));
        self.right.extend(frames.as_chunks::<2>().0.iter().map(|f| clean(f[1])));
        self.taken += frames.len() as u64 / 2;
        self.listen();
        self.make(out);
    }

    /// Notes where a beat begins.
    fn listen(&mut self) {
        while self.heard + GRAIN <= self.base + self.left.len() {
            let here = self.heard - self.base..self.heard - self.base + GRAIN;
            let (mut power, mut deep) = (0.0, 0.0);
            // Differences, because a beat is above all in the high tones.
            for (l, r) in self.left[here.clone()].iter().zip(&self.right[here]) {
                let x = l + r;
                power += (x - self.end) * (x - self.end);
                self.end = x;
                self.pole[0] += (x - self.pole[0]) * 0.05;
                self.pole[1] += (self.pole[0] - self.pole[1]) * 0.05;
                deep += self.pole[1] * self.pole[1];
            }
            if power > BEAT * self.level + 1e-6 {
                match self.beats.back_mut() {
                    // Two that are so near to each other cannot both be spared.
                    Some(last) if self.heard < last.0 + self.size / 4 => {
                        if power > 2.0 * last.1 {
                            *last = (self.heard, power, None);
                        }
                    }
                    _ => self.beats.push_back((self.heard, power, None)),
                }
            }
            self.level += (power - self.level) * if power > self.level { 0.5 } else { 0.1 };
            self.heard += GRAIN;
            self.deep.pop_front();
            self.deep.push_back(deep);
            if let Some(last) = self.beats.back_mut().filter(|b| b.2.is_none() && b.0 + 5 * GRAIN <= self.heard) {
                let n = self.deep.len();
                let (before, after) =
                    (self.deep.range(n - 10..n - 5).sum::<f32>(), self.deep.range(n - 5..).sum::<f32>());
                last.2 = Some(after > THUMP * before + 1e-4);
            }
        }
    }

    /// Where the middle of the piece comes from that belongs to `self.even`. The nearest beat has the same distance to
    /// it in the song as in the output.
    fn place(&mut self) -> f64 {
        while self.beats.get(1).is_some_and(|b| (b.0 as f64 - self.lead as f64) <= self.even) {
            self.beats.pop_front();
        }
        // Frames of the output from the middle of this piece to a beat.
        let far = |n: usize| self.beats.get(n).map(|b| (b.0 as f64 - self.lead as f64 - self.even) / self.speed);
        let (before, after) = match far(0) {
            Some(first) if first > 0.0 => (None, Some(first)),
            first => (first.map(|f| -f), far(1)),
        };
        let between = before.zip(after).map_or(f64::INFINITY, |(b, a)| b + a);
        let whole = (WHOLE * self.size as f64).min(self.back * between / (2.0 + 2.0 * self.back));
        let shift = |far: f64| if far < whole { far } else { (whole - (far - whole) * self.back).max(0.0) };
        let clear = before.unwrap_or(f64::INFINITY).min(after.unwrap_or(f64::INFINITY)) - whole;
        self.free = (clear / (0.25 * self.size as f64)).clamp(0.0, 1.0);
        let shift = before.map_or(0.0, shift) - after.map_or(0.0, shift);
        self.even + (1.0 - self.speed) * shift
    }

    /// The rest of the song. Its length is exactly the one of the song divided by the speed.
    pub fn finish(&mut self, out: &mut Vec<f32>) {
        let want = self.course.at(self.taken as f64).round() as u64;
        // The end goes by like a beat, or the pieces around it would let it fade.
        self.beats.push_back((self.lead + self.taken as usize, f32::MAX, Some(true)));
        while self.given < want {
            self.left.resize(self.left.len() + self.size, 0.0);
            self.right.resize(self.right.len() + self.size, 0.0);
            self.make(out);
        }
        out.truncate(out.len() - (self.given - want) as usize * 2);
        self.given = want;
    }

    fn make(&mut self, out: &mut Vec<f32>) {
        loop {
            // The middle of this piece lies here in the output.
            let now = self.steps as f64 * self.step as f64 - self.size as f64;
            (self.even, self.speed) = (self.course.place(now.max(0.0)), self.course.speed(now.max(0.0)));
            if now < 0.0 {
                self.even = now * self.speed;
            }
            if (self.even + self.lead as f64) as usize + self.ahead > self.base + self.left.len() {
                break;
            }
            self.piece();
            self.give(out);
            let gone = ((self.even + self.lead as f64) as usize)
                .saturating_sub(self.base + 2 * self.size + self.reach as usize);
            if gone >= self.size {
                self.left.drain(..gone);
                self.right.drain(..gone);
                self.base += gone;
            }
        }
    }

    fn piece(&mut self) {
        let whole = self.steps.is_multiple_of(self.bands[1].hop / self.step);
        let long = self.steps.is_multiple_of(self.bands[0].hop / self.step);
        let place = self.place() + self.lead as f64;
        self.longer = (self.step as f64 / (place - self.before).max(1.0)).clamp(0.2, 5.0);
        self.before = place;
        let at = match self.middle {
            // Between two whole pieces the sound just goes on.
            Some(last) if !whole => last + self.step,
            Some(_) => self.nearest(place.round() as usize),
            None => place as usize,
        };
        self.middle = Some(at);
        let mut next_deep = false;
        if long {
            // Whether the next of the long pieces may be heard has to be known before it is its turn.
            let next = at + (self.bands[0].hop as f64 * self.speed) as usize;
            let keep = (CALM * self.bands[0].size as f64) as usize;
            let beat = self.beats.iter().any(|b| b.2 != Some(false) && b.0.abs_diff(next) < keep);
            self.deepness.rotate_left(1);
            next_deep = !beat;
        }
        for n in 0..3 {
            if [!long, !whole, false][n] {
                continue;
            }
            let (below, rest) = self.bands.split_at_mut(n);
            let band = &mut rest[0];
            let start = band.size / 2 + self.base;
            let from = |middle: usize| middle - start;
            // Whether this place was looked at before, and as what.
            let goal = band.last.map(|l| l + band.hop).filter(|_| n == 2);
            let mut expected = goal.map(|goal| {
                let mut to = std::mem::take(&mut band.goal);
                let sounds = band.load(&self.left[from(goal)..], &self.right[from(goal)..], &mut to);
                band.goal = to;
                sounds
            });
            let sounds = if n == 1 && self.known == Some(at) {
                std::mem::swap(&mut band.now, &mut self.near);
                true
            } else if goal == Some(at) && expected == Some(true) {
                let Band { now, goal, .. } = band;
                now.iter_mut().zip(goal).for_each(|(to, from)| to.copy_from_slice(from));
                true
            } else {
                let mut to = std::mem::take(&mut band.now);
                let sounds = band.load(&self.left[from(at)..], &self.right[from(at)..], &mut to);
                band.now = to;
                sounds
            };
            if !sounds {
                band.last = None;
                if n == 0 {
                    self.deepness.iter_mut().skip(1).for_each(|d| d.fill(0.0));
                }
                continue;
            }
            // The one with whole pieces has its goal already.
            let mut fresh = band.last.is_none();
            if n != 1 && !fresh {
                fresh = expected.take() == Some(false);
                band.aim();
            }
            let lock = match n {
                1 => below.last().filter(|_| long),
                2 => below.last().filter(|_| whole),
                _ => None,
            };
            let lock = lock.filter(|b| b.last == Some(at));
            if n == 1 {
                band.tied = if long { below[0].bins.end / 2 } else { 0 };
            }
            band.follow(lock, fresh, (self.longer - 1.0) as f32, (n == 1).then_some(&self.deepness[1]));
            std::mem::swap(&mut band.before_power, &mut band.power);
            // What comes after it asks for the present one.
            band.power.copy_from_slice(&band.before_power);
            band.last = Some(at);
            if n == 1 && long {
                // They keep in step while they are not heard.
                for (k, turn) in below[0].turn.iter_mut().enumerate() {
                    if self.deepness[1][k] <= 0.5 {
                        *turn = band.turn[k / 2];
                    }
                }
            }
            let share = std::mem::take(&mut band.share);
            match n {
                0 => {
                    // The way on from here, for the next one. It also tells whether that one is worth it.
                    let (goal, mut to) = (at + band.hop, std::mem::take(&mut band.goal));
                    let sounds = band.load(&self.left[from(goal)..], &self.right[from(goal)..], &mut to);
                    band.goal = to;
                    self.deepness[2].fill(0.0);
                    if sounds && next_deep {
                        band.steady(&mut self.deepness[2]);
                    }
                    if !sounds {
                        band.last = None;
                    }
                    let much = &self.deepness[1];
                    if much.iter().any(|d| *d > 0.0) {
                        band.add(&mut self.tail, |k| share[k] * much[k]);
                    }
                }
                1 => {
                    // The long pieces take this much here, which is in the middle between two of them half of the time.
                    let d = &self.deepness;
                    let much = |k: usize| {
                        if long {
                            (d[1][k] * 4.0 + d[0][k] + d[2][k]) / 6.0
                        } else {
                            (d[1][k] + d[2][k]) / 2.0
                        }
                    };
                    let deep = &below[0].share;
                    band.add(&mut self.tail, |k| share[k] * (1.0 - much(2 * k) * deep[2 * k]));
                }
                _ => band.add(&mut self.tail, |k| share[k]),
            }
            self.bands[n].share = share;
        }
    }

    /// The place near this one from which the sound goes on best.
    fn nearest(&mut self, place: usize) -> usize {
        let band = &mut self.bands[1];
        band.pull = 0.0;
        self.known = None;
        let Some(last) = band.last else { return place };
        let place = place.max(last + 1);
        let size = band.size;
        let stay = last + band.hop;
        let from = |middle: usize| middle - size / 2 - self.base;
        let mut to = std::mem::take(&mut band.goal);
        let sounds = band.load(&self.left[from(stay)..], &self.right[from(stay)..], &mut to);
        band.goal = to;
        if !sounds {
            band.last = None;
            return place;
        }
        if stay == place {
            self.near.iter_mut().zip(&band.goal).for_each(|(to, from)| to.copy_from_slice(from));
            self.known = Some(place);
        }
        band.aim();
        let reach = (self.reach * self.free) as isize / COARSE as isize;
        if stay == place || !band.load(&self.left[from(place)..], &self.right[from(place)..], &mut self.near) {
            return place;
        }
        self.known = Some(place);
        if reach < 1 {
            return place;
        }
        // How alike they are, for each distance at once.
        let [gr, gi] = &band.goal;
        let [re, im] = &self.near;
        let [alike, other] = &mut self.likeness;
        alike.fill(0.0);
        other.fill(0.0);
        let mut all = 0.0f32;
        for k in self.range.clone() {
            let m = size - k;
            let c = gr[k] * re[k] + gi[k] * im[k] + gr[m] * re[m] + gi[m] * im[m];
            let s = gr[k] * im[k] - gi[k] * re[k] - gr[m] * im[m] + gi[m] * re[m];
            let p = (c * c + s * s).sqrt() + 1e-20;
            // The strongest ones do not decide alone.
            let w = p.powf(0.8);
            (alike[k], other[k]) = (c / p * w, s / p * w);
            all += w;
        }
        self.likeness_fft.run(other, alike);
        let alike = |d: isize| alike[d.rem_euclid(alike.len() as isize) as usize] / all;
        // The sound also fits where nothing has moved. Only one voice fits again a whole wave further on.
        let wave = (0.0015 * self.rate) as isize;
        let step = COARSE as isize;
        let far = (-reach..=reach).filter(|d| (place as isize + d * step - stay as isize).abs() > wave);
        let voiced = far.map(alike).fold(0.0, f32::max);
        band.pull = PULL * slope(f64::from(voiced), ALIKE) as f32;
        if voiced < ALIKE.0 as f32 {
            return place;
        }
        let worth = |d: isize| alike(d) - COST * ((d * step) as f32 / self.reach as f32).powi(2);
        let best = (-reach..=reach).map(|d| (d, worth(d))).fold((0, f32::MIN), |a, b| if b.1 > a.1 { b } else { a });
        let (a, b) = (worth(best.0 - 1), worth(best.0 + 1));
        let top = 0.5 * (a - b) / (a + b - 2.0 * best.1).min(-1e-9);
        let moved = ((best.0 as f32 + top.clamp(-0.5, 0.5)) * step as f32).round() as isize;
        // It never goes back.
        (place as isize + moved).max(last as isize + 1) as usize
    }

    /// The part of the output that no later piece adds to.
    fn give(&mut self, out: &mut Vec<f32>) {
        let skip = self.skip.min(self.step);
        self.skip -= skip;
        let [left, right] = &mut self.tail;
        for i in skip..self.step {
            out.push(left[i]);
            out.push(right[i]);
        }
        self.steps += 1;
        self.given += (self.step - skip) as u64;
        for tail in [left, right] {
            let end = tail.len() - self.step;
            tail.copy_within(self.step.., 0);
            tail[end..].fill(0.0);
        }
    }
}
