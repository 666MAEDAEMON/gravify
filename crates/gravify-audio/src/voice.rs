//! One song on its way to the mix: opened, decoded, at its own speed and in the rate of the output.

use crate::effects::Loudness;
use crate::player::Request;
use crate::resample::Resampler;
use crate::stream::{Reader, START};
use crate::transition::{bend, passes, Phrase, Strip};
use crate::{Decoder, Step};
use gravify_beat::{Ear, Stage};
use gravify_pitch::{Course, Shifter, Stretch, Tune};
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

const REFILL: u64 = 192 * 1024;
/// How much of its tempo a song may lose or gain in a second when it glides back to its own, and how long each step takes.
const GLIDE: f64 = 0.01;
const LEG: f64 = 0.25;
/// Seconds in which the end of a phrase goes over into its beginning.
const SEAM: f64 = 0.005;
/// Samples that are worked on at once. A page of an Ogg file can be more than a second, which is more than a phrase, and
/// everything after the decoder would keep room for the most it got at once.
const PART: usize = 8192;

/// An attempt to open a file. It ends when nobody wants the file any more.
pub(crate) struct Attempt(pub u64, pub tokio::task::JoinHandle<()>);

impl Drop for Attempt {
    fn drop(&mut self) {
        self.1.abort();
    }
}

pub(crate) enum Slot {
    Idle,
    Asked(Attempt),
    /// The beginning is still on its way.
    Opened(Reader),
    Ready(Box<Decoder>),
    Failed(Arc<str>),
}

/// What is known of how loud the song is.
pub(crate) enum Loud {
    Known(Option<Loudness>),
    /// Nobody knows, but it can be measured.
    Unknown(Reader),
    /// The measurement with this number is running.
    Asked(u64),
}

pub(crate) struct Track {
    pub ticket: u64,
    pub request: Request,
    pub slot: Slot,
    pub loud: Loud,
    /// Album loudness from metadata, used when album normalization is active.
    pub album_loud: Option<Loudness>,
    /// Where to go before anything is decoded.
    pub seek: Option<Duration>,
    /// What was decoded, from the start of the song.
    pub decoded: Duration,
    /// The same in frames of the file, exact once there is no jump on its way.
    pub frame: u64,
    /// The decoder was brought here before its turn came.
    pub primed: Option<Duration>,
    pub total: Option<Duration>,
    /// All of it is decoded, or it failed.
    pub done: bool,
    /// Bytes that have to be ahead before it goes on, after it had to wait. Otherwise a slow connection would leave a
    /// hole in every second instead of a pause now and then.
    pub refill: u64,
    /// The jump had to wait.
    pub waited: bool,
    /// See [`crate::Media::damaged`].
    pub damaged: Option<Arc<dyn Fn() -> bool + Send + Sync>>,
    /// It failed before its turn came and was asked for again.
    pub tried: bool,
    /// Finds the beat of it. Nobody nods to a podcast.
    pub ear: Option<Ear>,
}

impl Track {
    pub fn new(ticket: u64, request: Request) -> Self {
        let (slot, loud) = (Slot::Idle, Loud::Known(None));
        Self {
            ticket,
            request,
            slot,
            loud,
            album_loud: None,
            seek: None,
            decoded: Duration::ZERO,
            frame: 0,
            primed: None,
            total: None,
            done: false,
            refill: 0,
            waited: false,
            damaged: None,
            tried: false,
            ear: None,
        }
    }

    pub fn heard_by(self, stage: &Arc<Stage>) -> Self {
        let ear = (!self.request.spoken).then(|| stage.ear_for(self.ticket));
        Self { ear, ..self }
    }

    /// Its turn has come. What failed when it was loaded ahead may work by now.
    pub fn try_again(&mut self) {
        if self.failed() && !std::mem::replace(&mut self.tried, true) {
            self.slot = Slot::Idle;
        }
    }

    /// Whether all of the file is on this PC.
    pub fn whole(&self) -> bool {
        matches!(&self.slot, Slot::Ready(decoder) if decoder.whole())
    }

    /// Stage and byte-progress pair used to detect stalled loads.
    pub fn progress(&self) -> Option<(u8, u64)> {
        match &self.slot {
            Slot::Idle | Slot::Asked(_) => Some((0, 0)),
            Slot::Opened(reader) => Some((1, reader.progress())),
            Slot::Ready(decoder) => Some((2, decoder.progress())),
            Slot::Failed(_) => None,
        }
    }

    pub fn go_to(&mut self, at: Duration) {
        self.seek = (at > Duration::ZERO || matches!(self.slot, Slot::Ready(_))).then_some(at);
        (self.decoded, self.primed) = (at, None);
        (self.done, self.refill, self.waited) = (false, 0, false);
    }

    /// Brings the decoder to a place of a song whose turn has not come. `true` when it can start there and will not run
    /// dry soon after.
    pub fn prime(&mut self, at: Duration) -> bool {
        let Slot::Ready(decoder) = &mut self.slot else { return false };
        if self.primed == Some(at) || self.primed.is_none() && at.is_zero() {
            return true;
        }
        (self.primed, self.seek, self.decoded) = (Some(at), None, at);
        let frame = (at.as_secs_f64() * f64::from(decoder.rate())).round() as u64;
        self.frame = frame;
        let there = decoder.seek(frame) == Step::Done && (decoder.whole() || decoder.grown(REFILL));
        if !there {
            // It is somewhere, but not where it should be.
            self.primed = Some(Duration::MAX);
        }
        there
    }

    /// It starts where it was brought to, or from its beginning.
    pub fn starting(mut self, at: Duration) -> Self {
        if self.primed != Some(at) {
            return self.rewound();
        }
        self.primed = None;
        self
    }

    fn rewound(mut self) -> Self {
        if self.primed.is_some() {
            self.go_to(Duration::ZERO);
        }
        self
    }

    /// Nothing of it is left to be heard. `true` if somebody `asks` and there is enough to go on at once.
    pub fn run_dry(&mut self, asks: bool) -> bool {
        self.refill = REFILL;
        asks && matches!(&self.slot, Slot::Ready(decoder) if decoder.grown(REFILL))
    }

    /// Whether another request can use what is already here.
    pub fn serves(&self, request: &Request) -> bool {
        self.request.id == request.id && !self.failed()
    }

    pub fn failed(&self) -> bool {
        matches!(self.slot, Slot::Failed(_))
    }

    pub fn ready(&self) -> bool {
        matches!(self.slot, Slot::Ready(_))
    }

    pub fn try_open(&mut self) -> bool {
        let Slot::Opened(reader) = &self.slot else { return false };
        self.slot = match Decoder::open(reader) {
            Ok(None) => return false,
            Ok(Some(decoder)) => Slot::Ready(Box::new(decoder)),
            Err(reason) => {
                // The file has to be closed before it can be removed.
                (self.slot, self.loud) = (Slot::Idle, Loud::Known(None));
                if self.damaged.take().is_some_and(|removed| removed()) {
                    return true;
                }
                Slot::Failed(reason.into())
            }
        };
        self.look_at_total();
        true
    }

    pub fn look_at_total(&mut self) -> bool {
        if let (Slot::Ready(decoder), None) = (&mut self.slot, self.total) {
            let rate = f64::from(decoder.rate().max(1));
            self.total = decoder.total().map(|n| Duration::from_secs_f64(n as f64 / rate));
            return self.total.is_some();
        }
        false
    }

    pub fn rate(&self) -> Option<u32> {
        match &self.slot {
            Slot::Ready(d) => Some(d.rate()),
            _ => None,
        }
    }
}

pub(crate) enum Supply {
    /// As much as was asked for, or the last of the song.
    Enough,
    Dry,
    /// Nothing comes any more.
    End,
}

/// The new song keeps to the beat of the old one and goes back to its own tempo afterwards.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Glide {
    /// Seconds of the new song in a second of the old one.
    beat: f64,
    /// Against its own tempo, up to `from`.
    pub bend: f64,
    from: u64,
    pub to: u64,
}

impl Glide {
    /// `None` if it goes at its own tempo anyway. The speeds are those of both songs, and `end` is that of the overlap.
    pub fn new(beat: f64, old: f64, new: f64, end: u64, rate: u32) -> Option<Self> {
        let bend = bend(beat, old, new);
        let length = ((bend - 1.0).abs() / GLIDE * f64::from(rate)) as u64;
        ((bend - 1.0).abs() > 1e-4).then_some(Self { beat, bend, from: end, to: end + length })
    }

    /// The same when the songs go at other speeds from this frame on, or when the overlap ends elsewhere.
    pub fn again(self, at: u64, old: Option<(f64, u64)>, new: f64, rate: u32) -> Option<Self> {
        match old {
            Some((old, end)) if at < self.from => Self::new(self.beat, old, new, end, rate),
            _ => (at < self.to).then_some(self),
        }
    }

    fn at(&self, frame: f64) -> f64 {
        let way = (frame - self.from as f64) / (self.to - self.from).max(1) as f64;
        self.bend + (1.0 - self.bend) * way.clamp(0.0, 1.0)
    }

    /// How a song goes by that starts at this frame.
    fn course(&self, start: u64, speed: f64, rate: f64) -> Course {
        let leg = LEG * rate;
        let first = ((start as f64 - self.from as f64) / leg).floor().max(-1.0);
        let middle = |n: f64| self.at(if n < 0.0 { 0.0 } else { self.from as f64 + (n + 0.5) * leg }) * speed;
        let (mut course, mut n) = (Course::steady(middle(first)), first + 1.0);
        loop {
            let at = self.from as f64 + n * leg;
            if at >= self.to as f64 {
                return course.then((self.to as f64 - start as f64).max(1.0) / rate, speed);
            }
            course = course.then((at - start as f64) / rate, middle(n));
            n += 1.0;
        }
    }
}

/// The old song goes back to the start of the phrase again and again.
struct Repeat {
    first: u64,
    /// Phrases that are still to come after this one.
    passes: VecDeque<u64>,
    /// Frames until the end of this one.
    left: u64,
    seam: usize,
    /// What followed the phrase that was heard last, and how much of it is faded out already.
    tail: Vec<f32>,
    faded: usize,
    next: Vec<f32>,
}

impl Repeat {
    /// `at` is where the song would be without it. Tells also where it is with it.
    fn new(first: u64, all: &[u64], at: u64, rate: u32) -> (Self, u64) {
        let mut passes: VecDeque<u64> = all.iter().copied().collect();
        let mut into = at as i64 - first as i64;
        while passes.len() > 1 && into >= passes[0] as i64 {
            into -= passes.pop_front().unwrap_or(1) as i64;
        }
        let left = (passes.pop_front().unwrap_or(0) as i64 - into).max(0) as u64;
        let seam = (SEAM * f64::from(rate)) as usize;
        let repeat = Self { first, passes, left, seam, tail: Vec::new(), faded: 0, next: Vec::new() };
        (repeat, (first as i64 + into) as u64)
    }

    /// Takes what was decoded and leaves what is heard of it. `true` when the decoder has to go back to the start.
    fn pass(&mut self, raw: &mut Vec<f32>, end: bool) -> bool {
        let keep = if self.passes.is_empty() { raw.len() } else { raw.len().min(self.left as usize * 2) };
        if keep < raw.len() || end && !self.passes.is_empty() || self.left == 0 && !self.passes.is_empty() {
            let more = (self.seam * 2 - self.next.len()).min(raw.len() - keep);
            self.next.extend(&raw[keep..keep + more]);
        }
        raw.truncate(keep);
        self.left = self.left.saturating_sub(keep as u64 / 2);
        let length = (self.tail.len() / 2) as f32;
        for (new, old) in raw.as_chunks_mut::<2>().0.iter_mut().zip(self.tail[self.faded * 2..].as_chunks::<2>().0) {
            let up = (self.faded as f32 + 0.5) / length;
            for (new, old) in new.iter_mut().zip(old) {
                *new = old + (*new - old) * up;
            }
            self.faded += 1;
        }
        if self.passes.is_empty() || !(end || self.left == 0 && self.next.len() == self.seam * 2) {
            return false;
        }
        self.next.resize(self.seam * 2, 0.0);
        (self.tail, self.faded) = (std::mem::take(&mut self.next), 0);
        self.left = self.passes.pop_front().unwrap_or(0);
        true
    }
}

pub(crate) struct Voice {
    pub track: Track,
    /// This frame of the ring belongs to the place `from` of the song.
    pub start: u64,
    pub from: Duration,
    /// Its own speed.
    pub speed: f64,
    pub glide: Option<Glide>,
    course: Course,
    pub tune: Tune,
    /// The factor that makes it as loud as the others. `None` as long as nothing of it was mixed.
    pub gain: Option<f32>,
    /// What a transition does to it.
    pub strip: Option<Strip>,
    /// The first frame at which it was heard, if a transition brought it in. It must not be heard before.
    pub born: Option<u64>,
    /// From this frame of the ring on nothing of it is heard.
    pub out: Option<u64>,
    /// The phrase that a transition repeats, with its place in the song and all of its lengths.
    phrase: Option<(u64, Vec<u64>)>,
    repeat: Option<Repeat>,
    pub stretch: Option<Stretch>,
    pub resampler: Option<Resampler>,
    pub shifter: Option<Shifter>,
    /// What is ready came out of the shifter, which may have let go already.
    pub tuned: bool,
    /// Nothing is left in the processors above.
    pub flushed: bool,
    pub ready: Vec<f32>,
    /// The rest of what the decoder gave at once, the last sample first.
    held: Vec<f32>,
}

impl Voice {
    pub fn new(track: Track, start: u64, from: Duration, speed: f64, tune: Tune) -> Self {
        Self {
            track,
            start,
            from,
            speed,
            glide: None,
            course: Course::steady(speed),
            tune: tune.clamped(),
            gain: None,
            strip: None,
            born: None,
            out: None,
            phrase: None,
            repeat: None,
            stretch: None,
            resampler: None,
            shifter: None,
            tuned: false,
            flushed: false,
            ready: Vec::new(),
            held: Vec::new(),
        }
    }

    pub fn set_glide(&mut self, glide: Option<Glide>, rate: f64) {
        self.glide = glide;
        self.course = glide.map_or(Course::steady(self.speed), |g| g.course(self.start, self.speed, rate));
    }

    /// The seconds of the song that belong to a frame of the ring.
    pub fn time(&self, frame: u64, rate: f64) -> f64 {
        let passed = self.course.place((frame as f64 - self.start as f64) / rate);
        (self.from.as_secs_f64() + passed).max(0.0)
    }

    /// The frame of the ring at which a place of the song is heard.
    pub fn frame(&self, time: f64, rate: f64) -> u64 {
        let left = time - self.from.as_secs_f64();
        self.start + (self.course.at(left.max(0.0)) * rate).round() as u64
    }

    /// The frame of the ring at which the song ends, as far as its length is known.
    pub fn end(&self, rate: f64) -> Option<u64> {
        Some(self.frame(self.track.total?.as_secs_f64(), rate))
    }

    pub fn speed_at(&self, frame: u64, rate: f64) -> f64 {
        self.course.speed((frame as f64 - self.start as f64) / rate)
    }

    /// The first change of the speed after this frame.
    pub fn turn(&self, frame: u64, rate: f64) -> Option<(u64, f64)> {
        let (at, speed) = self.course.next((frame as f64 - self.start as f64 + 0.5) / rate)?;
        Some((self.start + (at * rate).round() as u64, speed))
    }

    /// The frame of the ring from which on nothing of this song is heard any more.
    pub fn until(&self) -> u64 {
        self.out.unwrap_or(u64::MAX)
    }

    /// Where it began to be heard. Since then it may have been made again from a little before.
    pub fn begun(&self) -> u64 {
        self.born.unwrap_or(self.start)
    }

    /// Goes on so that a frame of the ring belongs to a place of the song. What comes from `start` on is made for that.
    pub fn place(
        &mut self,
        start: u64,
        (at, time): (u64, f64),
        (speed, tune): (f64, Tune),
        glide: Option<Glide>,
        rate: f64,
    ) {
        (self.start, self.speed, self.tune) = (start, speed, tune.clamped());
        self.set_glide(glide, rate);
        self.from = Duration::from_secs_f64((time - self.course.place((at - start) as f64 / rate)).max(0.0));
        self.track.go_to(self.from);
        self.held.clear();
        self.aim();
        (self.stretch, self.resampler, self.shifter, self.flushed) = (None, None, None, false);
        self.tuned = false;
        self.ready.clear();
    }

    /// From its place `first` on it repeats a phrase of the transition, until the transition is over.
    pub fn repeat(&mut self, phrase: Phrase, first: Duration, length: Duration) {
        let Some(rate) = self.track.rate().filter(|_| self.phrase.is_none()) else { return };
        let mut first = (first.as_secs_f64() * f64::from(rate)).round() as u64;
        let all = passes(phrase, length, rate);
        if self.track.seek.is_none() {
            // The first of them has gone by already when the next song came late.
            while self.track.frame > first + all[0] {
                first += all[0];
            }
        }
        self.phrase = Some((first, all));
        self.aim();
    }

    /// It goes on alone. What was decoded for the transition is of no use then.
    pub fn stay(&mut self) {
        (self.strip, self.out, self.phrase, self.repeat) = (None, None, None, None);
    }

    /// Finds out in which phrase it is.
    fn aim(&mut self) {
        let Some(((first, all), rate)) = self.phrase.as_ref().zip(self.track.rate()) else { return };
        let frames = |d: Duration| (d.as_secs_f64() * f64::from(rate)).round() as u64;
        let (repeat, at) = Repeat::new(*first, all, self.track.seek.map_or(self.track.frame, frames), rate);
        self.repeat = Some(repeat);
        if let Some(seek) = &mut self.track.seek {
            *seek = Duration::from_secs_f64(at as f64 / f64::from(rate));
        }
    }

    /// Decodes until `frames` are ready.
    pub fn supply(&mut self, frames: usize, rate: u32, raw: &mut Vec<f32>) -> Supply {
        while self.ready.len() < frames * 2 {
            if self.track.done {
                return if self.ready.is_empty() { Supply::End } else { Supply::Enough };
            }
            if !self.decode(rate, raw) {
                return Supply::Dry;
            }
        }
        Supply::Enough
    }

    /// `false` when data is missing.
    fn decode(&mut self, to: u32, raw: &mut Vec<f32>) -> bool {
        let Track { slot: Slot::Ready(decoder), seek, decoded, frame, refill, waited, ear, .. } = &mut self.track
        else {
            return false;
        };
        if *refill > 0 && !decoder.grown(*refill) {
            return false;
        }
        *refill = 0;
        let rate = decoder.rate().max(1);
        let step = if let Some(at) = *seek {
            *frame = (at.as_secs_f64() * f64::from(rate)).round() as u64;
            let step = decoder.seek(*frame);
            *waited |= step == Step::Dry;
            if step == Step::Done {
                *seek = None;
                *refill = if std::mem::take(waited) { START } else { 0 };
            }
            step
        } else {
            raw.clear();
            let mut step = Step::Done;
            if self.held.is_empty() {
                step = decoder.next(&mut self.held);
                self.held.reverse();
            }
            let rest = if step == Step::Done { self.held.len().saturating_sub(PART) } else { 0 };
            raw.extend(self.held.drain(rest..).rev());
            if let Some(ear) = ear {
                ear.hear(*frame, raw, 2, rate, self.speed);
            }
            *decoded += Duration::from_secs_f64((raw.len() / 2) as f64 / f64::from(rate));
            *frame += raw.len() as u64 / 2;
            step
        };
        let fresh = self.track.seek.is_none() && !raw.is_empty() || step == Step::End;
        let repeat = self.repeat.as_mut().filter(|_| fresh);
        let back = repeat.and_then(|r| r.pass(raw, step == Step::End).then_some(r.first));
        let step = if let Some(first) = back {
            self.track.seek = Some(Duration::from_secs_f64(first as f64 / f64::from(rate)));
            self.held.clear();
            Step::Done
        } else {
            step
        };
        match &step {
            Step::Done => {}
            Step::Dry => {}
            Step::End => self.track.done = true,
            Step::Failed(reason) => {
                self.track.done = true;
                self.track.slot = Slot::Failed(reason.as_str().into());
                if let Some(damaged) = self.track.damaged.take() {
                    damaged();
                }
            }
        }
        if !raw.is_empty() {
            self.pass(rate, to, raw);
            raw.clear();
        }
        step != Step::Dry
    }

    fn pass(&mut self, rate: u32, to: u32, raw: &[f32]) {
        if !self.tune.is_neutral() || self.glide.is_some() {
            if self.shifter.as_ref().is_some_and(|s| s.rate_in() != rate || s.tune() != self.tune) {
                self.flush();
                self.flushed = false;
            }
            let along = || Shifter::along(self.tune, self.course.clone(), rate, to);
            let shifter = self.shifter.get_or_insert_with(along);
            self.tuned = true;
            return shifter.push(raw, &mut self.ready);
        }
        if self.resampler.as_ref().is_some_and(|r| r.from() != rate) {
            self.flush();
            self.flushed = false;
        }
        let resampler = self.resampler.get_or_insert_with(|| Resampler::new(rate, to));
        if (self.speed - 1.0).abs() < 0.001 {
            return resampler.push(raw, &mut self.ready);
        }
        let mut other = Vec::new();
        self.stretch.get_or_insert_with(|| Stretch::new(self.speed, rate)).push(raw, &mut other);
        resampler.push(&other, &mut self.ready);
    }

    /// Gets out what is left when nothing follows.
    pub fn flush(&mut self) {
        if let Some(mut shifter) = self.shifter.take() {
            shifter.finish(&mut self.ready);
        }
        if let Some(mut resampler) = self.resampler.take() {
            if let Some(mut stretch) = self.stretch.take() {
                let mut other = Vec::new();
                stretch.finish(&mut other);
                resampler.push(&other, &mut self.ready);
            }
            resampler.finish(&mut self.ready);
        }
        self.flushed = true;
    }
}
