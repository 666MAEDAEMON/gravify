//! Moves a head to the beat: down quickly so that it is lowest on the beat, back up slower, and still until the next one.

use crate::tracker::{Nod, Plan};
use std::f64::consts::PI;

/// What is heard at a moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Heard {
    /// A number for each time that a song starts.
    pub song: u64,
    /// Where in it, in seconds, and how many seconds of it go by in one.
    pub place: f64,
    pub speed: f64,
    pub plan: Plan,
}

/// Seconds for the way down and up, and how much of the time between two nods they may take.
const DOWN: (f64, f64) = (0.17, 0.36);
const UP: (f64, f64) = (0.52, 0.62);
/// Seconds in which half of a jump of the beat is made up for.
const EASES: f64 = 0.06;
/// So much further down he can get in a second. A nod that is known too late for that is a smaller one.
const FALLS: f64 = 7.0;
/// Seconds until the clock follows what the player says, and how far off that may be before it is another place.
const CLOCK: f64 = 0.35;
const JUMP: f64 = 0.09;
/// Seconds of one swing while there is no beat.
const SWING: f64 = 6.5;
/// The lines below the head are so many seconds behind it.
const TRAILS: f64 = 0.055;

/// How he is at one moment.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bow {
    /// How far his head is down, up to 1. A little below 0 while he swings back too far.
    pub down: f32,
    /// The same a moment ago.
    pub trail: f32,
    /// To which side he leans, -1 to 1.
    pub side: f32,
    /// How much of this nod is something else than the usual: he leans further and looks there.
    pub more: f32,
    /// Where he swings to while there is no beat.
    pub sway: f32,
}

impl Bow {
    fn plus(&self, b: &Bow, part: f32) -> Bow {
        Bow {
            down: self.down + b.down * part,
            trail: self.trail + b.trail * part,
            side: self.side + b.side * part,
            more: self.more + b.more * part,
            sway: self.sway + b.sway * part,
        }
    }
}

/// A nod in the time of the clock.
#[derive(Clone, Copy, Debug, Default)]
struct Turn {
    at: f64,
    force: f32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Head {
    /// When it heard something last, and what place that was.
    now: f64,
    place: f64,
    song: Option<u64>,
    speed: f64,
    last: Turn,
    next: Turn,
    /// Nods so far.
    count: u64,
    /// How far he was from where the nods put him when they changed, when that was, and until when it is made up for.
    off: (Bow, f64, f64),
    /// A nod that was known too late, with what is left of it.
    late: Option<Turn>,
    /// How much there is to nod to, 0 to 1, and whether that changes.
    pub groove: f32,
    changes: bool,
    /// The song stopped, so he does not swing either.
    stopped: bool,
}

fn smooth(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

impl Head {
    /// Takes what is heard now. Without a beat he swings slowly.
    pub fn hear(&mut self, heard: Option<&Heard>, now: f64) {
        self.stopped = false;
        self.take(heard, now);
    }

    /// Nothing is heard any more, and he comes to rest.
    pub fn rest(&mut self, now: f64) {
        self.stopped = true;
        self.take(None, now);
    }

    fn take(&mut self, heard: Option<&Heard>, now: f64) {
        let passed = now - self.now;
        let begins = self.song.is_none() && self.last.at == 0.0;
        let before = self.bow(now);
        let (last, next) = match heard {
            Some(h) => {
                let guess = self.place + passed * self.speed;
                let off = h.place - guess;
                let same = self.song == Some(h.song) && (0.0..3.0).contains(&passed) && off.abs() < JUMP;
                self.place = if same { guess + off * (1.0 - (-passed / CLOCK).exp()) } else { h.place };
                (self.song, self.speed) = (Some(h.song), h.speed.max(0.05));
                let turn =
                    |n: Option<Nod>| n.map(|n| Turn { at: now + (n.at - self.place) / self.speed, force: n.force });
                let (last, next) = h.plan.around(self.place);
                (turn(last), turn(next))
            }
            None => (None, None),
        };
        self.now = now;
        let far = now + 1e6;
        let next = next.unwrap_or(Turn { at: far, force: 0.0 });
        // The nod that was on its way is the last one now, or it is not for him any more.
        let last = last.unwrap_or(Turn { at: self.last.at.min(now), force: 0.0 });
        let left = |turn: Turn| match self.late.filter(|l| (l.at - turn.at).abs() < JUMP) {
            Some(late) => Turn { force: turn.force.min(late.force), ..turn },
            None => turn,
        };
        let (last, next) = (left(last), left(next));
        if (last.at - self.last.at).abs() > 0.2 {
            self.count += 1;
        }
        (self.last, self.next) = (last, next);
        let wanted = (last.force.max(if next.at < now + 2.5 { next.force } else { 0.0 }) * 4.0).min(1.0);
        let pace = if self.stopped { 0.07 } else { 0.4 };
        self.groove += (wanted - self.groove) * (1.0 - (-passed.clamp(0.0, 1.0) / pace).exp()) as f32;
        self.changes = (wanted - self.groove).abs() > 0.01;
        // What changed is made up for softly.
        let jump = before.plus(&self.bow(now), -1.0);
        if begins {
            self.off = (Bow::default(), now, now);
        } else if jump.down.abs() > 0.004
            || [jump.trail, jump.side, jump.more, jump.sway].iter().any(|j| j.abs() > 0.05)
        {
            self.catch_up(before.down, now);
            self.off = (before.plus(&self.led(now), -1.0), now, self.next.at);
        }
    }

    /// Makes the nods smaller for which it is too late, so that he does not go down when the beat is over.
    fn catch_up(&mut self, down: f32, now: f64) {
        let (way, back) = self.ways();
        let can = f64::from(down.max(0.0)) + FALLS * (self.next.at - now).max(0.0);
        if self.next.at - now < way && can < f64::from(self.next.force) {
            self.next.force = can as f32;
            self.late = Some(self.next);
        }
        let up = 1.0 - smooth((now - self.last.at) / back) as f32;
        if up > 0.05 && self.last.force * up > down.max(0.0) {
            self.last.force = down.max(0.0) / up;
            self.late = Some(self.last);
        }
    }

    /// Seconds between the two nods around now, and the lengths of the ways down and up.
    fn ways(&self) -> (f64, f64) {
        let apart = (self.next.at - self.last.at).clamp(0.2, 2.0);
        (DOWN.0.min(DOWN.1 * apart), UP.0.min(UP.1 * apart))
    }

    /// How far down the nods put his head at a moment up to the next one.
    fn down(&self, at: f64) -> f32 {
        let (down, up) = self.ways();
        if at < self.last.at {
            return (smooth(1.0 - (self.last.at - at) / down) * f64::from(self.last.force)) as f32;
        }
        let since = (at - self.last.at) / up;
        let back = (1.0 - smooth(since)) - 0.06 * (PI * ((since - 1.0) / 0.7).clamp(0.0, 1.0)).sin().powi(2);
        let comes = smooth(1.0 - (self.next.at - at).max(0.0) / down);
        (back * f64::from(self.last.force) + comes * f64::from(self.next.force)) as f32
    }

    /// How he is at a moment up to the next nod.
    pub fn bow(&self, at: f64) -> Bow {
        let (off, from, to) = &self.off;
        let since = (at - from).max(0.0);
        // On the beat nothing of it is left.
        let left = 1.0 - smooth(since / (to - from).max(1e-3));
        self.led(at).plus(off, (0.5f64.powf(since / EASES) * left) as f32)
    }

    /// The same as the nods alone want it.
    fn led(&self, at: f64) -> Bow {
        let (down, up) = self.ways();
        let comes = smooth(1.0 - (self.next.at - at).max(0.0) / down) as f32;
        let side = |n: u64| if n.is_multiple_of(2) { 1.0f32 } else { -1.0 };
        let more = |n: u64| [0.0f32, 0.0, 0.0, 0.5, 0.0, 0.0, 0.0, 1.0][(n % 8) as usize];
        let over = 1.0 - smooth((at - self.last.at - 0.5 * up) / up) as f32;
        let to = |a: f32, b: f32| a + (b - a) * comes;
        Bow {
            down: self.down(at),
            trail: self.down(at - TRAILS),
            side: to(side(self.count), side(self.count + 1)) * self.groove,
            more: to(more(self.count) * over * self.last.force, more(self.count + 1) * self.next.force),
            sway: if self.stopped { 0.0 } else { (2.0 * PI * at / SWING).sin() as f32 * (1.0 - self.groove) },
        }
    }

    /// When he looks different again, by what `same` says of two moments, but at the latest in half a second or on the
    /// next beat: by then there is more to know.
    pub fn next(&self, now: f64, same: impl Fn(&Bow, &Bow) -> bool) -> f64 {
        const STEP: f64 = 1.0 / 120.0;
        let is = self.bow(now);
        let most = if self.changes { 4 } else { 60 }.min(((self.next.at - now) / STEP).ceil().clamp(1.0, 60.0) as i32);
        let step = (1..most).find(|n| !same(&is, &self.bow(now + f64::from(*n) * STEP))).unwrap_or(most);
        now + f64::from(step) * STEP
    }

    /// Whether he has come to rest after [`Self::rest`].
    pub fn is_still(&self) -> bool {
        let b = self.bow(self.now);
        self.stopped && !self.changes && [b.down, b.trail, b.side, b.more, b.sway].iter().all(|x| x.abs() < 0.01)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(now: f64, period: f64) -> Heard {
        Heard { song: 1, place: now, speed: 1.0, plan: Plan::steady(0.0, period, 1.0) }
    }

    /// Runs a head at 60 frames a second and returns when and how he was.
    fn run(head: &mut Head, from: f64, to: f64, heard: impl Fn(f64) -> Option<Heard>) -> Vec<(f64, Bow)> {
        let frames = ((to - from) * 60.0) as usize;
        (0..frames)
            .map(|i| {
                let now = from + i as f64 / 60.0;
                head.hear(heard(now).as_ref(), now);
                (now, head.bow(now))
            })
            .collect()
    }

    #[test]
    fn he_is_lowest_on_the_beat_and_goes_down_faster_than_up() {
        for period in [0.55, 0.7, 1.0] {
            let all = run(&mut Head::default(), 0.0, 20.0, |now| Some(heard(now, period)));
            let all = &all[120..];
            let lowest: Vec<f64> = all
                .windows(3)
                .filter(|w| w[1].1.down > 0.9 && w[1].1.down > w[0].1.down && w[1].1.down >= w[2].1.down)
                .map(|w| w[1].0)
                .collect();
            assert!((lowest.len() as f64 - 18.0 / period).abs() < 2.0, "{period}: {lowest:?}");
            assert!(lowest.iter().all(|t| (t / period - (t / period).round()).abs() * period < 0.018), "{lowest:?}");
            let ways = |sign: f32| all.windows(2).filter(|w| (w[1].1.down - w[0].1.down) * sign > 0.01).count();
            assert!(ways(-1.0) * 10 > 17 * ways(1.0), "{period}: {} down, {} up", ways(1.0), ways(-1.0));
            assert!(period < 0.6 || all.iter().any(|b| b.1.down < -0.03), "a little too far back");
            assert!(all.windows(2).all(|w| (w[1].1.down - w[0].1.down).abs() < 0.2), "without a jump");
            assert!(all.windows(2).all(|w| (w[1].1.trail - w[0].1.trail).abs() < 0.2), "nor the lines");
        }
    }

    #[test]
    fn every_eighth_nod_is_another_one_and_every_fourth_a_little() {
        let all = run(&mut Head::default(), 0.0, 24.1, |now| Some(heard(now, 0.75)));
        let more: Vec<f32> = (1..32)
            .map(|n| {
                all.iter()
                    .min_by(|a, b| (a.0 - f64::from(n) * 0.75).abs().total_cmp(&(b.0 - f64::from(n) * 0.75).abs()))
                    .unwrap()
                    .1
                    .more
            })
            .collect();
        let far = more.iter().filter(|m| **m > 0.9).count();
        let half = more.iter().filter(|m| (0.4..0.6).contains(*m)).count();
        assert!((3..=4).contains(&far) && (3..=4).contains(&half) && far + half + 22 < 32, "{more:?}");
        assert!(more.iter().filter(|m| **m < 0.05).count() >= 22, "{more:?}");
    }

    #[test]
    fn another_beat_or_none_is_taken_without_a_jump() {
        let mut head = Head::default();
        let all = run(&mut head, 0.0, 12.0, |now| match now {
            ..3.21 => Some(heard(now, 0.6)),
            ..6.07 => Some(heard(now + 0.25, 0.8)),
            ..9.0 => None,
            _ => Some(heard(now, 0.55)),
        });
        for w in all.windows(2) {
            let (a, b) = (w[0].1, w[1].1);
            assert!((a.down - b.down).abs() < 0.25 && (a.side - b.side).abs() < 0.35, "{}: {a:?} {b:?}", w[1].0);
            assert!((a.trail - b.trail).abs() < 0.25 && (a.more - b.more).abs() < 0.25, "{}: {a:?} {b:?}", w[1].0);
            assert!((a.sway - b.sway).abs() < 0.06, "{}: {a:?} {b:?}", w[1].0);
        }
        assert!(all.iter().filter(|a| (7.5..9.0).contains(&a.0)).all(|a| a.1.down.abs() < 0.01), "he only swings");
        assert!(all.iter().any(|a| (7.5..9.0).contains(&a.0) && a.1.sway.abs() > 0.3));
        let mut now = 12.0;
        while !head.is_still() {
            now += 1.0 / 60.0;
            head.rest(now);
            assert!(now < 12.8, "he comes to rest soon");
        }
        assert!(head.bow(now).sway.abs() < 0.01);
    }

    /// The beat of a song may be found at any moment, also a little before it is due or a little after.
    #[test]
    fn a_beat_that_is_found_late_is_never_nodded_to_late() {
        for before in [None, Some(0.22), Some(0.41)] {
            for found in (100..160).map(|n| f64::from(n) / 100.0) {
                let mut head = Head::default();
                let all = run(&mut head, 0.0, 4.0, |now| match before {
                    _ if now >= found => Some(heard(now, 0.6)),
                    Some(off) => Some(heard(now + off, 0.6)),
                    None => Some(Heard { plan: Plan::default(), ..heard(now, 0.6) }),
                });
                let lows = all.windows(3).filter(|w| w[1].0 > found + 0.02 && w[1].1.down > 0.1);
                let lows = lows.filter(|w| w[1].1.down > w[0].1.down && w[1].1.down >= w[2].1.down).map(|w| w[1].0);
                let lows: Vec<f64> = lows.collect();
                let right = lows.iter().all(|t| (t / 0.6 - (t / 0.6).round()).abs() * 0.6 < 0.03);
                assert!(right && lows.len() >= 3, "{before:?}, found at {found}: {lows:?}");
                let jump = all.windows(2).map(|w| (w[1].1.down - w[0].1.down).abs()).fold(0.0, f32::max);
                assert!(jump < 0.25, "{before:?}, found at {found}: a jump by {jump}");
            }
        }
    }

    #[test]
    fn he_asks_for_the_next_moment_at_which_he_looks_different() {
        let mut head = Head::default();
        run(&mut head, 0.0, 4.95, |now| Some(heard(now, 1.0)));
        let same = |a: &Bow, b: &Bow| (a.down - b.down).abs() < 0.02 && (a.trail - b.trail).abs() < 0.02;
        let at = |head: &mut Head, now: f64| {
            head.hear(Some(&heard(now, 1.0)), now);
            head.next(now, same) - now
        };
        assert!(at(&mut head, 4.999) < 0.02, "on the beat he turns around");
        assert!(at(&mut head, 5.1) < 0.02);
        let rests = at(&mut head, 5.72);
        assert!((0.05..0.2).contains(&rests), "{rests}");
    }
}
