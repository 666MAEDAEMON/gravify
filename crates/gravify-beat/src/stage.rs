//! Between a player, which decodes and knows what is heard, and the interface, which wants to nod to it.

use crate::{Heard, Plan, Tracker};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

/// A player that was not heard of for so long is late, and the song stands still.
const LATE: f64 = 0.3;
/// Beats of so many songs are kept.
const SONGS: usize = 4;

/// What the output says each time it takes sound: at which moment which place of the song will be heard.
#[derive(Clone, Copy, Debug)]
pub struct Clock {
    /// The number of the [`Ear`] of the song.
    pub song: u64,
    pub at: Instant,
    /// The place in seconds, and the first one after a jump. Nothing before that is heard.
    pub place: f64,
    pub from: f64,
    pub speed: f64,
}

impl Clock {
    fn place(&self, now: Instant) -> f64 {
        let ahead = self.at.saturating_duration_since(now).as_secs_f64();
        let late = now.saturating_duration_since(self.at).as_secs_f64().min(LATE);
        (self.place + (late - ahead) * self.speed).max(self.from)
    }
}

/// Shared by both sides. Nobody waits here for longer than it takes to copy a few numbers.
#[derive(Debug)]
pub struct Stage {
    /// Somebody may want to nod, now or later.
    asked: AtomicBool,
    /// Beats in a minute as the bits of an f32, or 0.
    hint: AtomicU32,
    /// The song that is heard, and the last number that was given to one.
    song: AtomicU64,
    songs: AtomicU64,
    clock: Mutex<Option<Clock>>,
    plans: Mutex<Vec<(u64, Plan)>>,
    /// Frames that were looked at, for tests and measurements.
    taken: AtomicU64,
}

impl Default for Stage {
    fn default() -> Self {
        Self {
            asked: AtomicBool::new(false),
            hint: AtomicU32::new(0),
            song: AtomicU64::new(0),
            songs: AtomicU64::new(0),
            clock: Mutex::new(None),
            plans: Mutex::new(Vec::new()),
            taken: AtomicU64::new(0),
        }
    }
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(|e| e.into_inner())
}

impl Stage {
    /// Somebody nods, or will when they can be seen again. Without this nothing is looked at, and from now on everything
    /// is until [`Self::leave`]: a beat takes seconds to be found, and whoever comes back to the window should not have to
    /// wait for it. `hint` is the tempo of the song, if somebody knows it.
    pub fn ask(&self, hint: Option<f64>) {
        self.hint.store(hint.map_or(0.0, |h| h as f32).to_bits(), Relaxed);
        if !self.is_asked() {
            // Nobody was told where the song is since then.
            *lock(&self.clock) = None;
            self.asked.store(true, Relaxed);
        }
    }

    /// Nobody nods any more, whatever is played.
    pub fn leave(&self) {
        self.asked.store(false, Relaxed);
    }

    pub fn is_asked(&self) -> bool {
        self.asked.load(Relaxed)
    }

    pub fn taken(&self) -> u64 {
        self.taken.load(Relaxed)
    }

    /// For the audio callback: it never waits, and what does not fit in now is told the next time. While nobody asks
    /// there is nothing to do.
    pub fn tell(&self, clock: impl FnOnce() -> Clock) {
        if !self.is_asked() {
            return;
        }
        let clock = clock();
        self.song.store(clock.song, Relaxed);
        if let Ok(mut mine) = self.clock.try_lock() {
            *mine = Some(clock);
        }
    }

    /// What is heard now, by the clock of the output.
    pub fn heard(&self) -> Option<Heard> {
        let clock = (*lock(&self.clock))?;
        self.heard_at(clock.song, clock.place(Instant::now()), clock.speed)
    }

    /// The same for a player that knows the place itself.
    pub fn heard_at(&self, song: u64, place: f64, speed: f64) -> Option<Heard> {
        self.song.store(song, Relaxed);
        let plan = lock(&self.plans).iter().find(|p| p.0 == song).map_or(Plan::default(), |p| p.1);
        Some(Heard { song, place, speed, plan })
    }

    /// One for each song that is decoded.
    pub fn ear(self: &Arc<Self>) -> Ear {
        self.ear_for(self.songs.fetch_add(1, Relaxed) + 1)
    }

    /// The same for a player whose songs have numbers already.
    pub fn ear_for(self: &Arc<Self>, song: u64) -> Ear {
        Ear { stage: self.clone(), song, tracker: None }
    }
}

/// Listens to one song where it is decoded.
pub struct Ear {
    stage: Arc<Stage>,
    song: u64,
    tracker: Option<Tracker>,
}

impl Ear {
    pub fn song(&self) -> u64 {
        self.song
    }

    /// Takes sound as it comes from the file, which begins at a frame of the song. `speed` is the one it is heard at.
    pub fn hear(&mut self, frame: u64, samples: &[f32], channels: usize, rate: u32, speed: f64) {
        if !self.stage.is_asked() || samples.is_empty() {
            return;
        }
        let tracker = match &mut self.tracker {
            Some(tracker) if tracker.rate() == rate => tracker,
            other => other.insert(Tracker::new(rate)),
        };
        let hint = f32::from_bits(self.stage.hint.load(Relaxed));
        tracker.hint = (hint > 0.0 && self.stage.song.load(Relaxed) == self.song).then_some(f64::from(hint));
        tracker.speed = speed;
        let before = tracker.taken;
        let new = tracker.push(frame, samples, channels);
        self.stage.taken.fetch_add(tracker.taken - before, Relaxed);
        if new {
            let plan = tracker.plan();
            let mut plans = lock(&self.stage.plans);
            match plans.iter_mut().find(|p| p.0 == self.song) {
                Some(mine) => mine.1 = plan,
                None => {
                    // The end of a song is still heard when all of it is decoded.
                    if plans.len() == SONGS {
                        plans.remove(0);
                    }
                    plans.push((self.song, plan));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// A kick twice in a second.
    fn kicks(rate: u32, seconds: u32) -> Vec<f32> {
        let kick = |t: f32| (std::f32::consts::TAU * 50.0 * t).sin() * (-t / 0.1).exp();
        (0..rate * seconds).map(|i| kick((i % (rate / 2)) as f32 / rate as f32)).collect()
    }

    #[test]
    fn nothing_is_looked_at_while_nobody_asks() {
        let stage = Arc::new(Stage::default());
        let mut ear = stage.ear();
        let sound = kicks(48_000, 6);
        let mut play = |from: usize, to: usize| {
            for n in (from..to).step_by(4800) {
                ear.hear(n as u64, &sound[n..n + 4800], 1, 48_000, 1.0);
            }
        };
        play(0, 96_000);
        assert_eq!(stage.taken(), 0);
        stage.ask(None);
        play(96_000, 288_000);
        assert_eq!(stage.taken(), 192_000);
        let plan = stage.heard_at(1, 4.2, 1.0).unwrap().plan;
        let next = plan.around(4.2).1.unwrap();
        assert!((next.at - 4.5).abs() < 0.01 && next.force > 0.5, "{next:?}");
        assert_eq!(stage.heard_at(1, 4.2, 1.0).unwrap().plan, plan, "its end is still heard");
        stage.leave();
        ear.hear(288_000, &sound[..4800], 1, 48_000, 1.0);
        assert_eq!(stage.taken(), 192_000, "nobody nods any more");
        stage.ask(None);
        for _ in 0..5 {
            let mut other = stage.ear();
            sound.chunks(4800).enumerate().for_each(|(n, part)| other.hear(n as u64 * 4800, part, 1, 48_000, 1.0));
        }
        assert_eq!(lock(&stage.plans).len(), SONGS);
        assert!(stage.heard_at(1, 4.2, 1.0).unwrap().plan.nods().is_empty(), "long gone");
    }

    #[test]
    fn the_output_has_nothing_to_do_while_nobody_asks() {
        let stage = Stage::default();
        stage.tell(|| panic!("nobody asked"));
        stage.ask(None);
        let clock = Clock { song: 1, at: Instant::now(), place: 10.0, from: 0.0, speed: 1.0 };
        stage.tell(|| clock);
        stage.ask(None);
        assert!(stage.heard().is_some_and(|h| h.song == 1 && h.place >= 10.0));
        // He was away for a while, and the song went on.
        stage.leave();
        stage.tell(|| panic!("nobody asks any more"));
        stage.ask(None);
        assert_eq!(stage.heard(), None, "what was heard before is long over");
    }

    #[test]
    fn the_place_is_what_is_heard_and_not_what_was_sent() {
        let now = Instant::now();
        let clock = Clock { song: 1, at: now + Duration::from_millis(100), place: 10.0, from: 9.95, speed: 0.5 };
        let place = |ms: u64| clock.place(now + Duration::from_millis(ms));
        assert_eq!(place(0), 9.95, "nothing before the jump");
        assert!((place(50) - 9.975).abs() < 1e-6 && (place(200) - 10.05).abs() < 1e-6);
        assert!((place(5000) - 10.15).abs() < 1e-6, "the output stands still");
    }
}
