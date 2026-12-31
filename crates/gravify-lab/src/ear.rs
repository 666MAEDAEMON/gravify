//! Listens to a song as the players do: they decode up to so many seconds ahead of what is heard, and the beat is looked for
//! in that. So Grave nods in a film as he would in the program.

use gravify_beat::{Heard, Stage};
use std::sync::Arc;

const RATE: u32 = 44_100;
/// Seconds that our player decodes ahead. It goes on when a quarter of that is gone.
const AHEAD: f64 = 1.5;
const PIECE: usize = RATE as usize / 10;

pub struct Ear {
    sound: Vec<f32>,
    /// As in the players: it hears only while somebody wants to nod.
    stage: Arc<Stage>,
    ear: gravify_beat::Ear,
    done: usize,
    full: bool,
    /// The place that was heard last, and when that was.
    last: (f64, f64),
}

impl Ear {
    pub fn new(sound: Vec<f32>) -> Self {
        let stage = Arc::<Stage>::default();
        let ear = stage.ear();
        Self { sound, stage, ear, done: 0, full: false, last: (0., 0.) }
    }

    /// What is heard at this place of the song, in seconds. `asks` is what the interface wants, see
    /// [`gravify_ui::Interface::nods_to`].
    pub fn heard(&mut self, place: f64, now: f64, asks: Option<Option<f64>>) -> Option<Heard> {
        match asks {
            Some(hint) => self.stage.ask(hint),
            None => self.stage.leave(),
        }
        // The song goes on while no frame is drawn. Anything else is a jump.
        let passed = (now - self.last.1).max(0.);
        if !(-0.05 - passed..0.3).contains(&(place - self.last.0 - passed)) {
            (self.done, self.full) = ((place * f64::from(RATE)) as usize, false);
        }
        self.last = (place, now);
        let ahead = self.done as f64 / f64::from(RATE) - place;
        self.full = ahead >= AHEAD || self.full && ahead > AHEAD * 0.75;
        for _ in 0..if self.full { 0 } else { 4 + (passed * 10.) as usize } {
            let end = (self.done + PIECE).min(self.sound.len());
            if self.done < end {
                self.ear.hear(self.done as u64, &self.sound[self.done..end], 1, RATE, 1.);
                self.done = end;
            }
        }
        asks.and_then(|_| self.stage.heard_at(self.ear.song(), place, 1.))
    }

    pub fn listened(&mut self, from: f64, to: f64) {
        let mut place = from;
        while place < to {
            self.heard(place, self.last.1 + 1. / 60., Some(None));
            place += 1. / 60.;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn he_finds_the_beat_of_what_is_heard_and_starts_again_after_a_jump() {
        // A kick twice in a second.
        let kick = |at: usize| {
            let since = (at % (RATE as usize / 2)) as f32 / RATE as f32;
            (since * 55. * std::f32::consts::TAU).sin() * (-since * 18.).exp()
        };
        let mut ear = Ear::new((0..RATE as usize * 40).map(kick).collect());
        ear.listened(0., 15.);
        let heard = ear.heard(15., 15., Some(None)).unwrap();
        assert!((heard.plan.period - 0.5).abs() < 0.02 || (heard.plan.period - 1.).abs() < 0.04, "{heard:?}");
        // Nothing is known there yet. The rhythm from before goes on for a while and ends.
        let heard = ear.heard(30., 15.1, Some(None)).unwrap();
        assert!(heard.plan.nods().iter().all(|n| n.at < 20.), "{heard:?}");
        assert!(heard.plan.around(30.).1.is_none_or(|n| n.force == 0.), "{heard:?}");
        // Two seconds later he is on the beat again.
        ear.listened(30., 32.);
        let next = ear.heard(32., ear.last.1, Some(None)).unwrap().plan.around(32.).1.unwrap();
        assert!(((next.at * 2.).round() / 2. - next.at).abs() < 0.03 && next.force > 0.3, "{next:?}");
        assert_eq!(ear.heard(32.1, ear.last.1 + 0.1, None), None);
    }
}
