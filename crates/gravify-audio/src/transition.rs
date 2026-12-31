//! How a song of a mixed playlist goes over into the next one: the plan for a pair of songs, and what is done to the
//! sound of each of the two while both are heard. What the numbers mean: `docs/spec/audio.md`, section 11.
//!
//! All of it is a function of the frame and of the sound before it, so the same place can be made again.

use std::collections::VecDeque;
use std::f64::consts::{FRAC_PI_2, PI};
use std::time::Duration;

/// Seconds in which a volume goes from silent to full at most, and the same for a band and for a filter. No edge of a
/// curve is steeper, so none is heard as a click.
const VOLUME: f64 = 0.010;
const BAND: f64 = 0.080;
const SWEEP: f64 = 0.040;
/// Seconds in which the new song gets back what a curve still kept from it at the end.
const RELEASE: f64 = 0.5;
/// Where the bass ends and where the high tones begin: half of what is taken away is gone there.
const BASS: f64 = 150.0;
const HIGH: f64 = 4000.0;
/// The middle, and how wide it is.
const MIDDLE: f64 = 775.0;
const WIDTH: f64 = 1.0;
/// A band that is taken away is 48 dB quieter.
const GONE: f32 = 0.004;
/// The ways of the two filters.
const HIGH_PASS: [f64; 2] = [20.0, 6000.0];
const LOW_PASS: [f64; 2] = [20_000.0, 200.0];
/// Below this part of its way a filter is mixed with the sound as it is, because even an open one changes something.
const OPEN: f32 = 0.05;
/// Frames for which the settings of the filters stay.
const STEP: usize = 8;
/// An overlap that is shorter is not worth it.
const LEAST: Duration = Duration::from_millis(50);
/// Echoes and phrases outside of this are no beat of music.
const BEATS: std::ops::RangeInclusive<Duration> = Duration::from_millis(50)..=Duration::from_millis(2500);
/// How far another tempo may be from that of the song before.
const PACES: std::ops::RangeInclusive<f64> = 0.9..=1.1;
/// Echoes fall this far before they count as gone, and never take longer than this.
const SILENT: f32 = 0.001;
const LONGEST_TAIL: f64 = 6.0;
/// Frames of the echo or reverb that are kept, so that the same ones are heard when the last moments are made again.
const KEPT: usize = (1 << 16) + (1 << 14);
/// The loudest noise.
const NOISE: f32 = 0.05;
/// Seconds in which the reverb falls by 60 dB.
const ROOM: f64 = 2.2;

/// A value from 0 to 1 for each place of the transition, which are from 0 to 1 too.
#[derive(Clone, Debug, PartialEq)]
pub struct Curve {
    points: Vec<(f32, f32)>,
    round: bool,
}

impl Curve {
    pub fn flat(value: f32) -> Self {
        Self { points: vec![(0.0, value)], round: false }
    }

    /// Straight lines between points, and the first and the last value outside of them. Two points at one place are an
    /// edge. `None` if there is nothing to go by.
    pub fn new(points: impl IntoIterator<Item = (f32, f32)>) -> Option<Self> {
        let mut points: Vec<(f32, f32)> = points.into_iter().collect();
        if points.is_empty() || points.iter().any(|(at, value)| !at.is_finite() || !value.is_finite()) {
            return None;
        }
        points.iter_mut().for_each(|p| *p = (p.0.clamp(0.0, 1.0), p.1.clamp(0.0, 1.0)));
        points.sort_by(|a, b| a.0.total_cmp(&b.0));
        Some(Self { points, round: false })
    }

    /// From one value to another between two places.
    pub fn line(from: (f32, f32), to: (f32, f32)) -> Self {
        Self { points: vec![from, to], round: false }
    }

    /// Bent so that two songs that cross each other are together as loud as one.
    pub fn round(self) -> Self {
        Self { round: true, ..self }
    }

    fn at(&self, place: f64) -> f32 {
        let place = place as f32;
        let next = self.points.partition_point(|p| p.0 <= place);
        let value = match (next.checked_sub(1).map(|i| self.points[i]), self.points.get(next)) {
            (Some(a), Some(b)) => a.1 + (b.1 - a.1) * (place - a.0) / (b.0 - a.0),
            (Some(a), None) => a.1,
            (None, b) => b.map_or(0.0, |b| b.1),
        };
        if self.round {
            (f64::from(value) * FRAC_PI_2).sin() as f32
        } else {
            value
        }
    }

    fn end(&self) -> f32 {
        self.at(1.0)
    }

    fn only(&self, value: f32) -> bool {
        self.points.iter().all(|p| p.1 == value)
    }
}

/// What happens to one of the two songs.
#[derive(Clone, Debug, PartialEq)]
pub struct Lane {
    pub volume: Curve,
    pub low: Curve,
    pub mid: Curve,
    pub high: Curve,
    /// How far each filter is closed.
    pub high_pass: Curve,
    pub low_pass: Curve,
}

impl Default for Lane {
    fn default() -> Self {
        let (on, off) = (Curve::flat(1.0), Curve::flat(0.0));
        Self { volume: on.clone(), low: on.clone(), mid: on.clone(), high: on, high_pass: off.clone(), low_pass: off }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Room {
    /// Comes again after this time of the song, each time so many times as loud.
    Echo {
        every: Duration,
        again: f32,
    },
    Reverb,
}

/// Echo or reverb of the old song.
#[derive(Clone, Debug, PartialEq)]
pub struct Effect {
    pub room: Room,
    pub level: f32,
    /// How much of the song goes in.
    pub send: Curve,
    /// It fades away over the new song. Otherwise it ends with the old one.
    pub rings: bool,
}

/// The old song repeats its first moments of the transition.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Phrase {
    pub every: Duration,
    /// Towards the end the phrase gets shorter, always by half.
    pub halves: bool,
}

/// From one song into the next. All times are places and lengths of the songs, whatever tempo they are played at.
#[derive(Clone, Debug, PartialEq)]
pub struct Transition {
    /// Where the overlap starts in the old and in the new song, and how much of the old one it takes.
    pub leave: Duration,
    pub enter: Duration,
    pub length: Duration,
    pub old: Lane,
    pub new: Lane,
    pub effect: Option<Effect>,
    /// How loud the noise over both songs is.
    pub noise: Option<Curve>,
    pub phrase: Option<Phrase>,
    /// The beats go together: seconds of the new song in one second of the old one during the overlap. Afterwards it
    /// glides to its own tempo.
    pub pace: Option<f64>,
}

impl Transition {
    /// A plain fade.
    pub fn new(leave: Duration, enter: Duration, length: Duration) -> Self {
        let fade = |from, to| Curve::line((0.0, from), (1.0, to)).round();
        Self {
            leave,
            enter,
            length,
            old: Lane { volume: fade(1.0, 0.0), ..Lane::default() },
            new: Lane { volume: fade(0.0, 1.0), ..Lane::default() },
            effect: None,
            noise: None,
            phrase: None,
            pace: None,
        }
    }

    /// How much of the old song it can take when the songs are so long. `None` if nothing is left of it.
    pub(crate) fn room(&self, old: Duration, new: Duration) -> Option<Duration> {
        let new = new.checked_sub(self.enter)?.div_f64(self.pace.filter(|p| PACES.contains(p)).unwrap_or(1.0));
        let length = self.length.min(old.checked_sub(self.leave)?).min(new);
        (length >= LEAST).then_some(length)
    }

    /// Without what makes no sense, for an overlap of this length.
    pub(crate) fn made_for(&self, length: Duration) -> Self {
        let effect = self.effect.clone().filter(|e| match &e.room {
            Room::Echo { every, again } => BEATS.contains(every) && (0.0..=0.9).contains(again),
            Room::Reverb => true,
        });
        let effect = effect.filter(|e| (0.0..=1.0).contains(&e.level));
        let phrase = self.phrase.filter(|p| p.every >= *BEATS.start() && p.every < length);
        let pace = self.pace.filter(|p| PACES.contains(p));
        Self { length, pace, effect, phrase, ..self.clone() }
    }
}

/// How fast the new song goes by for the beats to stay together, against its own tempo. 1 if that is too far off.
pub(crate) fn bend(beat: f64, old: f64, new: f64) -> f64 {
    Some(beat * old / new).filter(|b| PACES.contains(b)).unwrap_or(1.0)
}

/// The lengths of the phrases, one after the other.
pub(crate) fn passes(phrase: Phrase, length: Duration, rate: u32) -> Vec<u64> {
    let frames = |d: Duration| (d.as_secs_f64() * f64::from(rate)).round() as u64;
    let (mut left, mut every) = (frames(length), frames(phrase.every).max(1));
    let (least, mut all) = ((every / 8).max(1), Vec::new());
    while left > 0 {
        while phrase.halves && 2 * every > left && every / 2 >= least {
            every /= 2;
        }
        all.push(every);
        left = left.saturating_sub(every);
    }
    all
}

/// Which place of the transition belongs to a frame of the ring.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Span {
    pub at: u64,
    pub place: f64,
    /// How much of it goes by in one frame.
    pub step: f64,
}

impl Span {
    pub fn place(&self, frame: u64) -> f64 {
        self.place + (frame as f64 - self.at as f64) * self.step
    }

    /// The first frame after it.
    pub fn end(&self) -> u64 {
        self.at + ((1.0 - self.place).max(0.0) / self.step).round() as u64
    }
}

/// A filter of second order for two channels whose settings may change at any time.
#[derive(Clone, Copy, Debug, Default)]
struct Sweep {
    a: [f64; 3],
    m: [f64; 3],
    z: [[f64; 2]; 2],
}

impl Sweep {
    fn set(&mut self, g: f64, k: f64, m: [f64; 3]) {
        let a = 1.0 / (1.0 + g * (g + k));
        (self.a, self.m) = ([a, g * a, g * g * a], m);
    }

    #[inline]
    fn run(&mut self, side: usize, x: f64) -> f64 {
        let ([a, b, c], z) = (self.a, &mut self.z[side]);
        let over = x - z[1];
        let band = a * z[0] + b * over;
        let low = z[1] + b * z[0] + c * over;
        *z = [2.0 * band - z[0], 2.0 * low - z[1]];
        self.m[0] * x + self.m[1] * band + self.m[2] * low
    }
}

fn warp(hz: f64, rate: f64) -> f64 {
    (PI * (hz / rate).min(0.49)).tan()
}

/// Takes away the bass, the middle and the high tones. Two filters for each, so that a band ends sharply. None of them ever
/// makes a tone louder: that would ring when it changes quickly.
struct Bands {
    parts: [[Sweep; 2]; 3],
    warps: [f64; 3],
}

impl Bands {
    fn new(rate: f64) -> Self {
        Self { parts: Default::default(), warps: [BASS, MIDDLE, HIGH].map(|hz| warp(hz, rate)) }
    }

    /// How much is left of each.
    fn set(&mut self, left: [f32; 3]) {
        let ([a, b, c], k) = (left.map(|l| f64::from(l).powf(0.25)), 2f64.sqrt());
        let wide = 1.0 / (WIDTH * b);
        for i in 0..2 {
            self.parts[0][i].set(self.warps[0] / a.sqrt(), k, [1.0, k * (a - 1.0), a * a - 1.0]);
            self.parts[1][i].set(self.warps[1], wide, [1.0, wide * (b * b - 1.0), 0.0]);
            self.parts[2][i].set(self.warps[2] * c.sqrt(), k, [c * c, k * (1.0 - c) * c, 1.0 - c * c]);
        }
    }

    fn run(&mut self, side: usize, x: f64) -> f64 {
        self.parts.iter_mut().flatten().fold(x, |x, f| f.run(side, x))
    }
}

/// A filter that closes, 24 dB for each octave.
struct Pass {
    parts: [Sweep; 2],
    high: bool,
    rate: f64,
    wet: f64,
}

impl Pass {
    fn new(high: bool, rate: f64) -> Self {
        Self { parts: Default::default(), high, rate, wet: 0.0 }
    }

    fn set(&mut self, closed: f32) {
        let [from, to] = if self.high { HIGH_PASS } else { LOW_PASS };
        let g = warp(from * (to / from).powf(f64::from(closed)), self.rate);
        for (part, q) in self.parts.iter_mut().zip([0.541, 1.307]) {
            let k = 1.0 / q;
            part.set(g, k, if self.high { [1.0, -k, -1.0] } else { [0.0, 0.0, 1.0] });
        }
        self.wet = f64::from((closed / OPEN).min(1.0));
    }

    fn run(&mut self, side: usize, x: f64) -> f64 {
        let y = self.parts.iter_mut().fold(x, |x, f| f.run(side, x));
        x + (y - x) * self.wet
    }
}

/// Eight ways of different length through a room, each of which goes on into all others.
struct Reverb {
    lines: Vec<Vec<f32>>,
    at: Vec<usize>,
    /// How much is left after each way, and what the walls have swallowed of the high tones.
    keep: [f32; 8],
    dull: [f32; 8],
    level: f32,
}

impl Reverb {
    fn new(rate: f64) -> Self {
        let ms = [29.7, 37.1, 41.1, 43.7, 53.0, 59.3, 67.9, 73.1];
        let keep = ms.map(|ms| 10f64.powf(-3.0 * ms / 1000.0 / ROOM));
        let power: f64 = keep.iter().map(|k| 1.0 / (1.0 - k * k)).sum::<f64>() / 8.0;
        Self {
            lines: ms.iter().map(|ms| vec![0.0; (ms / 1000.0 * rate).max(1.0) as usize]).collect(),
            at: vec![0; 8],
            keep: keep.map(|k| k as f32),
            dull: [0.0; 8],
            level: (1.0 / (4.0 * power)).sqrt() as f32,
        }
    }

    fn run(&mut self, x: [f32; 2]) -> [f32; 2] {
        let mut ends = [0.0f32; 8];
        for (i, end) in ends.iter_mut().enumerate() {
            let out = self.lines[i][self.at[i]] * self.keep[i];
            self.dull[i] += (out - self.dull[i]) * 0.7;
            *end = self.dull[i];
        }
        let all = ends.iter().sum::<f32>() / 4.0;
        let mut out = [0.0; 2];
        for (i, end) in ends.into_iter().enumerate() {
            let side = i % 2;
            // Turned around by turns, so that they do not add up at one tone.
            let sign = if i % 4 < 2 { 1.0 } else { -1.0 };
            out[side] += end * sign * self.level;
            self.lines[i][self.at[i]] = tiny(end - all + x[side] * sign);
            self.at[i] = (self.at[i] + 1) % self.lines[i].len();
        }
        out
    }
}

/// Two numbers from -1 to 1 that look as if by chance, always the same for a frame.
fn hiss(frame: u64) -> [f32; 2] {
    let x = (frame + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let x = (x ^ x >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let x = (x ^ x >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
    [x as i32, (x >> 32) as i32].map(|x| x as f32 / 2f32.powi(31))
}

/// Numbers that are much smaller slow a processor down.
fn tiny(x: f32) -> f32 {
    if x.abs() > 1e-15 {
        x
    } else {
        0.0
    }
}

enum Sounds {
    Echo { line: Vec<[f32; 2]>, at: usize, again: f32 },
    Reverb(Box<Reverb>),
}

struct Ringing {
    effect: Effect,
    sounds: Sounds,
    sent: f32,
    /// Frames until nothing is left of it.
    tail: u64,
    /// What came back last, up to this frame of the ring.
    kept: VecDeque<[f32; 2]>,
    until: u64,
}

impl Ringing {
    /// `pace` is how fast the song is played.
    fn new(effect: &Effect, rate: f64, pace: f64, begun: u64) -> Self {
        let (sounds, tail) = match effect.room {
            Room::Echo { every, again } => {
                let every = every.as_secs_f64() / pace;
                let line = vec![[0.0; 2]; ((every * rate).round() as usize).max(1)];
                let times = if again > 0.0 { (SILENT.ln() / again.ln()).ceil() } else { 0.0 };
                (Sounds::Echo { line, at: 0, again }, every * f64::from(1.0 + times))
            }
            Room::Reverb => (Sounds::Reverb(Box::new(Reverb::new(rate))), ROOM),
        };
        let tail = (tail.min(LONGEST_TAIL) * rate) as u64;
        Self { effect: effect.clone(), sounds, sent: 0.0, tail, kept: VecDeque::with_capacity(KEPT), until: begun }
    }

    #[inline]
    fn run(&mut self, frame: u64, x: [f32; 2]) -> [f32; 2] {
        if frame < self.until {
            let back = (self.until - frame) as usize;
            return self.kept.len().checked_sub(back).map_or([0.0; 2], |i| self.kept[i]);
        }
        let x = x.map(|x| x * self.sent);
        let out = match &mut self.sounds {
            Sounds::Echo { line, at, again } => {
                let out = line[*at];
                line[*at] = [tiny(x[0] + out[0] * *again), tiny(x[1] + out[1] * *again)];
                *at = (*at + 1) % line.len();
                out
            }
            Sounds::Reverb(reverb) => reverb.run(x),
        };
        if self.kept.len() == KEPT {
            self.kept.pop_front();
        }
        self.kept.push_back(out);
        self.until = frame + 1;
        out
    }
}

/// Where a value is on its way.
#[derive(Clone, Copy)]
struct Knob(f32);

impl Knob {
    fn go(&mut self, to: f32, most: f64) {
        let most = most as f32;
        self.0 += (to - self.0).clamp(-most, most);
    }
}

/// Does to one song what the plan says.
pub(crate) struct Strip {
    lane: Lane,
    pub span: Span,
    /// The frame at which it began.
    begun: u64,
    old: bool,
    rate: f64,
    volume: Knob,
    bands: [Knob; 3],
    passes: [Knob; 2],
    equalizer: Option<Bands>,
    filters: [Option<Pass>; 2],
    ringing: Option<Ringing>,
    noise: Option<(Curve, Knob)>,
    /// From this frame on the new song sounds as it was recorded again.
    rests: Option<u64>,
}

impl Strip {
    /// The old song was heard before it, and the new one starts with it. `pace` is how fast the old one is played.
    pub fn new(plan: &Transition, old: bool, span: Span, rate: u32, pace: f64) -> Self {
        let lane = if old { &plan.old } else { &plan.new }.clone();
        let noise = plan.noise.clone().filter(|_| old).map(|c| (c, Knob(0.0)));
        let ringing = plan.effect.as_ref().filter(|_| old).map(|e| Ringing::new(e, f64::from(rate), pace, span.at));
        Self { noise, ..Self::from(lane, ringing, old, span, span.at, span.at, f64::from(rate)) }
    }

    /// The same from another frame on. The sound before that is not known.
    pub fn again(self, from: u64, span: Span) -> Self {
        let noise = self
            .noise
            .map(|(curve, _)| (curve.clone(), Knob(if from < self.begun { 0.0 } else { curve.at(span.place(from)) })));
        Self { noise, ..Self::from(self.lane, self.ringing, self.old, span, self.begun, from, self.rate) }
    }

    fn from(lane: Lane, ringing: Option<Ringing>, old: bool, span: Span, begun: u64, from: u64, rate: f64) -> Self {
        let place = span.place(from);
        // How much of the way back is done, see `step`.
        let back = if old { 0.0 } else { (from as f64 - span.end() as f64) / (RELEASE * rate) };
        let start = |curve: &Curve, rest: f32| {
            let at = curve.at(place);
            Knob(if from <= begun && old { rest } else { at + (rest - at) * back.clamp(0.0, 1.0) as f32 })
        };
        let filter = |curve: &Curve, high| (!curve.only(0.0)).then(|| Pass::new(high, rate));
        let level = [&lane.low, &lane.mid, &lane.high];
        Self {
            volume: if from <= begun && !old { Knob(0.0) } else { start(&lane.volume, 1.0) },
            bands: level.map(|c| start(c, 1.0)),
            passes: [&lane.high_pass, &lane.low_pass].map(|c| start(c, 0.0)),
            equalizer: level.iter().any(|c| !c.only(1.0)).then(|| Bands::new(rate)),
            filters: [filter(&lane.high_pass, true), filter(&lane.low_pass, false)],
            ringing,
            noise: None,
            rests: None,
            lane,
            span,
            begun,
            old,
            rate,
        }
    }

    /// The first frame from which on nothing is heard of the old song.
    pub fn until(&self) -> u64 {
        self.span.end() + self.tail()
    }

    /// How long something is heard of what went in.
    fn tail(&self) -> u64 {
        self.ringing.as_ref().filter(|r| r.effect.rings).map_or(0, |r| r.tail)
    }

    fn done(&self, frame: u64) -> bool {
        let rest =
            self.volume.0 == 1.0 && self.bands.iter().all(|b| b.0 == 1.0) && self.passes.iter().all(|p| p.0 == 0.0);
        !self.old && self.span.place(frame) >= 1.0 && rest
    }

    /// Nothing is left to do. As long as somebody hears what is before that, it may have to be made again.
    pub fn rests(&self, frame: u64) -> bool {
        self.rests.is_some_and(|at| at <= frame)
    }

    /// Changes sound that starts at this frame of the ring.
    pub fn run(&mut self, frame: u64, sound: &mut [f32]) {
        self.work(frame, sound);
        let end = frame + sound.len() as u64 / 2;
        if self.done(end) {
            self.rests = Some(end);
        }
    }

    fn work(&mut self, frame: u64, sound: &mut [f32]) {
        for (n, part) in sound.chunks_mut(STEP * 2).enumerate() {
            self.step(frame + (n * STEP) as u64, part);
        }
    }

    fn step(&mut self, frame: u64, part: &mut [f32]) {
        let (place, end) = (self.span.place(frame), self.span.end());
        let (over, frames) = (place >= 1.0, (part.len() / 2) as f64);
        // Every value gets to where it should be right after these frames.
        let next = self.span.place(frame + part.len() as u64 / 2);
        // What is still kept at the end comes back slowly. The old song has nothing to come back to.
        let aim = |curve: &Curve, rest: f32, time: f64| {
            let back = over && !self.old;
            let time = if back && curve.end() != rest { RELEASE } else { time };
            (if back { rest } else { curve.at(next) }, frames / (time * self.rate))
        };
        // The last moment of the old song, so that it does not end with a click.
        let last = ((end.saturating_sub(frame) as f64 - frames) / (VOLUME * self.rate)).clamp(0.0, 1.0) as f32;
        let last = if self.old { last } else { 1.0 };
        let (volume, most) = aim(&self.lane.volume, 1.0, VOLUME);
        let before = self.volume.0;
        let bands = [&self.lane.low, &self.lane.mid, &self.lane.high].map(|c| aim(c, 1.0, BAND));
        let passes = [&self.lane.high_pass, &self.lane.low_pass].map(|c| aim(c, 0.0, SWEEP));
        self.volume.go(volume.min(last), most);
        self.bands.iter_mut().zip(bands).for_each(|(knob, (to, most))| knob.go(to, most));
        self.passes.iter_mut().zip(passes).for_each(|(knob, (to, most))| knob.go(to, most));
        let bands = self.bands.map(|b| b.0.max(GONE));
        let top = bands.into_iter().fold(GONE, f32::max);
        if let Some(equalizer) = &mut self.equalizer {
            equalizer.set(bands.map(|b| b / top));
        }
        for (filter, knob) in self.filters.iter_mut().zip(self.passes) {
            if let Some(filter) = filter {
                filter.set(knob.0);
            }
        }
        let mut wet = 0.0;
        if let Some(ringing) = &mut self.ringing {
            let send = if over { 0.0 } else { ringing.effect.send.at(next) };
            let mut sent = Knob(ringing.sent);
            sent.go(send, frames / (VOLUME * self.rate));
            ringing.sent = sent.0;
            wet = if ringing.effect.rings { ringing.effect.level } else { ringing.effect.level * last };
        }
        let noise = self.noise.as_mut().map(|(curve, knob)| {
            let before = knob.0;
            knob.go(if over { 0.0 } else { curve.at(next).min(last) }, frames / (VOLUME * self.rate));
            (before * NOISE, knob.0 * NOISE)
        });
        let top = f64::from(top);
        let steady = before == 1.0 && self.volume.0 == 1.0;
        for (i, f) in part.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let mut out = [0.0; 2];
            for (side, (to, from)) in out.iter_mut().zip(f.iter()).enumerate() {
                let mut x = f64::from(*from);
                if let Some(equalizer) = &mut self.equalizer {
                    x = equalizer.run(side, x) * top;
                }
                x = self.filters.iter_mut().flatten().fold(x, |x, filter| filter.run(side, x));
                *to = x as f32;
            }
            let rings = self.ringing.as_mut().map_or([0.0; 2], |r| r.run(frame + i as u64, out)).map(|r| r * wet);
            let up = i as f32 / frames as f32;
            let volume = if steady { 1.0 } else { before + (self.volume.0 - before) * up };
            *f = [out[0] * volume + rings[0], out[1] * volume + rings[1]];
            if let Some((from, to)) = noise {
                let hiss = hiss(frame + i as u64).map(|h| h * (from + (to - from) * up));
                *f = [f[0] + hiss[0], f[1] + hiss[1]];
            }
        }
    }
}
