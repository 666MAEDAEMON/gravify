//! Carries frames from the decoding thread to the output. The output side never allocates, locks or waits.
//!
//! Both ends count frames from the start of the program. Between them lies what will be heard next.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::*};
use std::sync::Arc;
use std::time::Duration;

/// Length of the fades on pause, resume and jump.
const FADE: f32 = 0.030;
/// Time in which the volume goes from silent to full.
const VOLUME: f32 = 0.050;

struct Shared {
    /// Two samples in each cell.
    cells: Box<[AtomicU64]>,
    /// Behind the last frame that can be read.
    write: AtomicU64,
    /// The next frame to be heard.
    read: AtomicU64,
    /// Everything before this is to be left out.
    skip: AtomicU64,
    /// Counts the skips, as one can also leave out nothing.
    skips: AtomicU32,
    /// What comes behind the skipped part starts at full level.
    sharp: AtomicBool,
    playing: AtomicBool,
    volume: AtomicU32,
    /// The frame that comes out of the speakers now. The largest number for an output that does not tell.
    sounding: AtomicU64,
    /// For so many blocks the output still measures how loud it is.
    asked: AtomicU32,
    level: AtomicU32,
}

/// The side of the decoding thread.
pub struct Feeder(Arc<Shared>);

/// Anybody may look and turn the knobs.
#[derive(Clone)]
pub struct Knobs(Arc<Shared>);

/// The side of the output.
pub struct Feed {
    shared: Arc<Shared>,
    fade: f32,
    fade_step: f32,
    volume: f32,
    volume_step: f32,
    /// Skips that are done.
    seen: u32,
    /// Frames came since the last skip.
    flowing: bool,
    rate: u32,
    /// Frames of silence that were given since the last sound.
    quiet: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fed {
    Sound,
    /// It plays, but nothing is there.
    Empty,
    /// Paused, and the fade is over. The output can sleep until it is woken.
    Resting,
}

pub fn ring(frames: usize, rate: u32, volume: f32) -> (Feeder, Knobs, Feed) {
    let shared = Arc::new(Shared {
        cells: (0..frames.next_power_of_two()).map(|_| AtomicU64::new(0)).collect(),
        write: AtomicU64::new(0),
        read: AtomicU64::new(0),
        skip: AtomicU64::new(0),
        skips: AtomicU32::new(0),
        sharp: AtomicBool::new(true),
        playing: AtomicBool::new(false),
        volume: AtomicU32::new(volume.to_bits()),
        sounding: AtomicU64::new(u64::MAX),
        asked: AtomicU32::new(0),
        level: AtomicU32::new(0),
    });
    let step = |seconds: f32| 1.0 / (seconds * rate as f32);
    let feed = Feed {
        shared: shared.clone(),
        fade: 0.0,
        fade_step: step(FADE),
        volume,
        volume_step: step(VOLUME),
        seen: 0,
        flowing: false,
        rate,
        quiet: 0,
    };
    (Feeder(shared.clone()), Knobs(shared), feed)
}

impl Knobs {
    pub fn play(&self, on: bool) {
        self.0.playing.store(on, Relaxed);
    }

    pub fn set_volume(&self, gain: f32) {
        self.0.volume.store(gain.to_bits(), Relaxed);
    }

    /// The peak of the last block as it was heard, with the volume. It is measured only while somebody asks, so the first
    /// answer can be an old one.
    pub fn level(&self) -> f32 {
        self.0.asked.store(64, Relaxed);
        f32::from_bits(self.0.level.load(Relaxed))
    }

    /// The next frame to be heard. What is about to be skipped does not count.
    pub fn heard(&self) -> u64 {
        self.0.read.load(Acquire).max(self.0.skip.load(Acquire))
    }

    /// Frames that will still be heard.
    pub fn waiting(&self) -> usize {
        self.0.write.load(Acquire).saturating_sub(self.heard()) as usize
    }

    /// The frame that comes out of the speakers, as far as the output tells. Otherwise the one it took last. It never
    /// goes back.
    pub fn sounding(&self) -> u64 {
        self.0.read.load(Acquire).min(self.0.sounding.load(Acquire))
    }
}

impl Feeder {
    pub fn capacity(&self) -> usize {
        self.0.cells.len()
    }

    /// Where the next frame goes.
    pub fn end(&self) -> u64 {
        self.0.write.load(Relaxed)
    }

    /// Frames that will still be heard.
    pub fn waiting(&self) -> usize {
        let heard = self.0.read.load(Acquire).max(self.0.skip.load(Relaxed));
        (self.end() - heard) as usize
    }

    /// Frames that fit in. What is to be skipped takes up room until the output has passed it.
    pub fn room(&self) -> usize {
        self.capacity() - (self.end() - self.0.read.load(Acquire)) as usize
    }

    /// Writes what fits and tells how many frames that were.
    pub fn write(&mut self, frames: &[f32]) -> usize {
        let n = (frames.len() / 2).min(self.room());
        let (end, mask) = (self.end(), self.capacity() - 1);
        for (i, f) in frames.as_chunks::<2>().0.iter().take(n).enumerate() {
            let both = u64::from(f[0].to_bits()) << 32 | u64::from(f[1].to_bits());
            self.0.cells[(end as usize + i) & mask].store(both, Relaxed);
        }
        self.0.write.store(end + n as u64, Release);
        n
    }

    /// Reads again what was written from `at` on. It must not have been heard yet.
    pub fn look(&self, at: u64, frames: usize) -> Vec<f32> {
        let mask = self.capacity() - 1;
        let cells = (at..self.end().min(at + frames as u64)).map(|i| self.0.cells[i as usize & mask].load(Relaxed));
        cells.flat_map(|both| [f32::from_bits((both >> 32) as u32), f32::from_bits(both as u32)]).collect()
    }

    /// Leaves out everything that was written and not heard. The next frame starts at full level if `sharp`.
    pub fn skip(&mut self, sharp: bool) {
        self.0.sharp.store(sharp, Relaxed);
        self.0.skip.store(self.end(), Release);
        self.0.skips.fetch_add(1, Release);
    }

    /// Takes back frames from `end` on. Not possible when the output may be reading them already.
    pub fn take_back(&mut self, end: u64, margin: u64) -> bool {
        let safe = end >= self.0.read.load(Acquire) + margin && end >= self.0.skip.load(Relaxed);
        if safe {
            self.0.write.store(end.min(self.end()), Release);
        }
        safe
    }
}

impl Feed {
    /// Goes past what is to be left out, as far as it was not done yet. Only for an output without a clock: a real one
    /// lets the old place fade away meanwhile.
    pub fn pass(&mut self) {
        let s = self.shared.clone();
        while self.seen != s.skips.load(Acquire) {
            let read = s.read.load(Relaxed);
            if self.fade > 0.0 && read < s.skip.load(Acquire) {
                self.fill(&mut [0.0; 2]);
            } else {
                s.read.store(self.leave_out(read), Release);
            }
        }
    }

    /// Does what [`Feeder::skip`] asked for. Gives the next frame to read.
    fn leave_out(&mut self, read: u64) -> u64 {
        let s = &*self.shared;
        self.seen = s.skips.load(Acquire);
        let sharp = s.sharp.load(Relaxed) && s.playing.load(Relaxed);
        self.fade = if sharp { 1.0 } else { 0.0 };
        self.flowing = false;
        read.max(s.skip.load(Acquire))
    }

    pub fn playing(&self) -> bool {
        self.shared.playing.load(Relaxed)
    }

    /// Frames that are there.
    pub fn waiting(&self) -> usize {
        let s = &*self.shared;
        s.write.load(Acquire).saturating_sub(s.read.load(Relaxed).max(s.skip.load(Acquire))) as usize
    }

    /// From now on [`Feed::set_latency`] decides what counts as heard.
    pub fn follow_latency(&mut self) {
        self.shared.sounding.store(self.shared.read.load(Relaxed), Release);
    }

    /// Tells how long the frame that was taken last still waits before it is heard. Without
    /// [`Feed::follow_latency`] it changes nothing.
    pub fn set_latency(&mut self, latency: Duration) {
        let s = &*self.shared;
        let before = s.sounding.load(Relaxed);
        if before == u64::MAX {
            return;
        }
        // The silence at the end belongs to no frame of the ring.
        let behind = ((latency.as_secs_f64() * f64::from(self.rate)) as u64).saturating_sub(self.quiet);
        // One number in one step: nobody sees a new frame together with an old latency.
        s.sounding.store(before.max(s.read.load(Relaxed).saturating_sub(behind)), Release);
    }

    /// Fills `out` with the next frames, or with silence.
    pub fn fill(&mut self, out: &mut [f32]) -> Fed {
        let s = self.shared.clone();
        let (playing, target) = (s.playing.load(Relaxed), f32::from_bits(s.volume.load(Relaxed)));
        let mask = s.cells.len() - 1;
        let mut read = s.read.load(Relaxed);
        let mut skips = s.skips.load(Acquire);
        let mut skip = s.skip.load(Acquire);
        let mut write = s.write.load(Acquire);
        let mut fed = Fed::Sound;
        let asked = s.asked.load(Relaxed);
        let mut peak = 0.0f32;
        for frame in out.as_chunks_mut::<2>().0 {
            if skips != self.seen && (self.fade <= 0.0 || read >= skip) {
                read = self.leave_out(read);
                // More may have been written since.
                skips = s.skips.load(Acquire);
                skip = s.skip.load(Acquire);
                write = s.write.load(Acquire);
            }
            let up = playing && skips == self.seen;
            if !up && self.fade <= 0.0 {
                fed = Fed::Resting;
                self.quiet += 1;
                frame.fill(0.0);
                continue;
            }
            if read >= write {
                fed = Fed::Empty;
                // It ran dry in the middle. When it goes on it must not start with a crack.
                if self.flowing {
                    self.fade = 0.0;
                    self.flowing = false;
                }
                self.quiet += 1;
                frame.fill(0.0);
                continue;
            }
            self.fade = (self.fade + if up { self.fade_step } else { -self.fade_step }).clamp(0.0, 1.0);
            self.volume += (target - self.volume).clamp(-self.volume_step, self.volume_step);
            let both = s.cells[read as usize & mask].load(Relaxed);
            let gain = self.fade * self.volume;
            let [left, right] = [f32::from_bits((both >> 32) as u32), f32::from_bits(both as u32)];
            frame.copy_from_slice(&[left * gain, right * gain]);
            if asked > 0 {
                peak = peak.max(frame[0].abs()).max(frame[1].abs());
            }
            read += 1;
            self.quiet = 0;
            self.flowing = true;
        }
        s.read.store(read, Release);
        if asked > 0 {
            s.level.store(peak.to_bits(), Relaxed);
            // Somebody who asks at this moment starts the count again.
            let _ = s.asked.compare_exchange(asked, asked - 1, Relaxed, Relaxed);
        }
        fed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 1000;

    fn setup() -> (Feeder, Knobs, Feed) {
        ring(256, RATE, 1.0)
    }

    fn take(feed: &mut Feed, n: usize) -> (Vec<f32>, Fed) {
        let mut out = vec![9.0; n * 2];
        let fed = feed.fill(&mut out);
        (out.as_chunks::<2>().0.iter().map(|f| f[0]).collect(), fed)
    }

    #[test]
    fn a_song_starts_at_full_level_and_exactly() {
        let (mut feeder, knobs, mut feed) = setup();
        feeder.skip(true);
        knobs.play(true);
        assert_eq!(take(&mut feed, 5), (vec![0.0; 5], Fed::Empty));
        assert_eq!(feeder.write(&[0.5; 20]), 10);
        assert_eq!(take(&mut feed, 12), ([vec![0.5; 10], vec![0.0; 2]].concat(), Fed::Empty));
        assert_eq!((knobs.heard(), feeder.room()), (10, 256));
    }

    #[test]
    fn pause_and_resume_fade_for_30_ms() {
        let (mut feeder, knobs, mut feed) = setup();
        feeder.write(&[1.0; 400]);
        feeder.0.sharp.store(true, Relaxed);
        knobs.play(true);
        take(&mut feed, 40);
        knobs.play(false);
        let (out, fed) = take(&mut feed, 40);
        assert!(out.windows(2).all(|w| w[0] >= w[1] && w[0] - w[1] < 0.04));
        assert!(out[27] > 0.0 && out[31] == 0.0 && fed == Fed::Resting);
        let paused = knobs.heard();
        assert_eq!(take(&mut feed, 40).0, vec![0.0; 40]);
        assert_eq!(knobs.heard(), paused, "nothing gets lost");
        knobs.play(true);
        let (out, _) = take(&mut feed, 40);
        assert!(out[0] < 0.05 && out[31] == 1.0);
    }

    #[test]
    fn a_skip_fades_out_and_leaves_out_the_rest() {
        let (mut feeder, knobs, mut feed) = setup();
        knobs.play(true);
        feeder.write(&[0.5; 400]);
        take(&mut feed, 40);
        feeder.skip(false);
        feeder.write(&[-0.5; 100]);
        assert_eq!(knobs.heard(), 200, "the new place counts at once");
        let (out, _) = take(&mut feed, 40);
        assert!(out[..29].iter().all(|s| *s > 0.0) && out[32..].iter().all(|s| *s < 0.0));
        assert!(out[32] > -0.1, "{}", out[32]);
    }

    #[test]
    fn a_skip_with_nothing_left_costs_nothing() {
        let (mut feeder, knobs, mut feed) = setup();
        knobs.play(true);
        feeder.write(&[1.0; 100]);
        take(&mut feed, 50);
        feeder.skip(true);
        feeder.write(&[0.5; 100]);
        assert_eq!(take(&mut feed, 50), (vec![0.5; 50], Fed::Sound));
    }

    #[test]
    fn the_volume_does_not_jump() {
        let (mut feeder, knobs, mut feed) = setup();
        knobs.play(true);
        feeder.write(&[1.0; 500]);
        take(&mut feed, 40);
        knobs.set_volume(0.0);
        let (out, _) = take(&mut feed, 60);
        assert!(out.windows(2).all(|w| w[0] - w[1] < 0.021) && out[59] == 0.0);
    }

    #[test]
    fn the_level_is_what_is_heard_and_only_while_somebody_asks() {
        let (mut feeder, knobs, mut feed) = setup();
        feeder.0.sharp.store(true, Relaxed);
        knobs.play(true);
        feeder.write(&[-0.5; 500]);
        take(&mut feed, 60);
        assert_eq!(knobs.level(), 0.0, "nobody had asked");
        take(&mut feed, 10);
        assert_eq!(knobs.level(), 0.5);
        knobs.set_volume(0.5);
        take(&mut feed, 60);
        take(&mut feed, 10);
        assert_eq!(knobs.level(), 0.25, "after the volume");
        knobs.play(false);
        take(&mut feed, 40);
        take(&mut feed, 1);
        assert_eq!(knobs.level(), 0.0, "a pause is silent");
        (0..64).for_each(|_| drop(take(&mut feed, 1)));
        assert_eq!(feed.shared.asked.load(Relaxed), 0);
    }

    #[test]
    fn frames_can_be_taken_back_until_the_output_is_near() {
        let (mut feeder, knobs, mut feed) = setup();
        knobs.play(true);
        feeder.write(&[1.0; 200]);
        assert!(feeder.take_back(50, 10));
        assert_eq!((feeder.end(), feeder.waiting()), (50, 50));
        take(&mut feed, 45);
        assert!(!feeder.take_back(50, 10));
    }

    #[test]
    fn what_sounds_never_goes_back_and_reaches_the_last_frame_in_a_pause() {
        let (mut feeder, knobs, mut feed) = setup();
        feeder.write(&[1.0; 500]);
        knobs.play(true);
        take(&mut feed, 10);
        feed.set_latency(Duration::from_millis(100));
        assert_eq!(knobs.sounding(), 10, "this output does not tell, so the last frame counts");
        feed.follow_latency();
        let mut last = 10;
        let mut step = |knobs: &Knobs, to: u64| {
            assert!(knobs.sounding() >= last);
            last = knobs.sounding();
            assert_eq!(last, to);
        };
        for (n, latency, to) in [(40, 100, 10), (80, 100, 30), (1, 120, 30), (9, 20, 120)] {
            take(&mut feed, n);
            feed.set_latency(Duration::from_millis(latency));
            step(&knobs, to);
        }
        // The fade out is heard, and then only silence is left in the device.
        knobs.play(false);
        take(&mut feed, 30 + 5);
        feed.set_latency(Duration::from_millis(20));
        let end = knobs.heard();
        assert!((end - 16..=end - 14).contains(&knobs.sounding()), "{} {end}", knobs.sounding());
        take(&mut feed, 20);
        feed.set_latency(Duration::from_millis(20));
        assert_eq!(knobs.sounding(), end);
        // After the pause the first frame has yet to come out.
        knobs.play(true);
        take(&mut feed, 15);
        feed.set_latency(Duration::from_millis(100));
        assert_eq!(knobs.sounding(), end);
    }
}
