//! Places in the song that plays: a part that is played again and again, and marks with a name.

use super::BuiltIn;
use crate::{App, Effect, PlayingKind};
use gravify_model::Uri;
use serde::{Deserialize, Serialize};

/// A shorter part would only be a noise, and one seek after the other.
const SHORTEST_MS: u64 = 1_000;
/// The part ends this long before the next song can be heard, so that it never begins first. A window that is hidden
/// hears from the player once a second. At a higher tempo more of the song goes by in that time.
const BEFORE_THE_END_MS: u64 = 1_500;

/// The part of a song that is repeated. Without an end it is still being chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loop {
    pub song: Uri,
    pub from_ms: u64,
    pub to_ms: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Intent {
    /// The button: the first press begins the part here, the second ends it here, the third is the end of all this.
    Step,
    From(u64),
    To(u64),
    Off,
}

/// Songs with marks, the one that was marked last at the end.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Marks(Vec<(Uri, Vec<(u64, String)>)>);

/// Letters in the name of a mark.
pub const NAME: usize = 60;
/// Marks closer than this are the same one.
const APART_MS: u64 = 500;
const PER_SONG: usize = 30;
const SONGS: usize = 1_000;

impl Marks {
    /// In the order they are played.
    pub fn of(&self, song: &Uri) -> &[(u64, String)] {
        self.0.iter().find(|(uri, _)| uri == song).map_or(&[], |(_, marks)| marks)
    }

    pub fn is_full(&self, song: &Uri) -> bool {
        let marks = self.of(song).len();
        marks >= PER_SONG || marks == 0 && self.0.len() >= SONGS
    }

    pub(super) fn set(&mut self, song: Uri, at_ms: u64, name: Option<&str>) {
        let mut marks = match self.0.iter().position(|(uri, _)| *uri == song) {
            Some(at) => self.0.remove(at).1,
            None => Vec::new(),
        };
        let near = marks.iter().position(|(ms, _)| ms.abs_diff(at_ms) < APART_MS);
        let at_ms = near.map_or(at_ms, |i| marks.remove(i).0);
        if let Some(name) = name.filter(|_| marks.len() < PER_SONG && self.0.len() < SONGS) {
            let name = name.trim().chars().filter(|c| !c.is_control()).take(NAME).collect();
            marks.insert(marks.partition_point(|(ms, _)| *ms < at_ms), (at_ms, name));
        }
        if !marks.is_empty() {
            self.0.push((song, marks));
        }
    }
}

impl App {
    /// The song a part or a mark can be in. An advertisement has neither.
    pub fn song_with_places(&self) -> Option<&Uri> {
        let playing = self.player.playing.as_ref().filter(|p| p.kind != PlayingKind::Ad)?;
        (self.player.allowed.seek && self.player.duration_ms > 0).then(|| playing.item.uri())
    }

    /// A part is only repeated here: on another device every round would be an order over the network.
    pub fn can_loop(&self) -> bool {
        self.player.plays_here() && self.jam.session.is_none() && self.song_with_places().is_some()
    }

    /// The last place where a part may end. A crossfade or a mix brings the next song in before this one is over.
    fn latest_ms(&self) -> u64 {
        let player = &self.player;
        let fast = |ms: u64| (ms as f64 * f64::from(player.speed.get().max(1.))) as u64;
        let mut end = player.duration_ms;
        if self.settings.crossfade_enabled {
            end = end.saturating_sub(fast(self.settings.crossfade_ms.into())).max(end / 2);
        }
        let mix = self.next_transition().and_then(|(_, _, recipe)| recipe?.overlap);
        if let Some(leaves) = mix.and_then(|overlap| u64::try_from(overlap.start_a_ms).ok()) {
            end = end.min(leaves);
        }
        end.saturating_sub(fast(BEFORE_THE_END_MS))
    }

    pub(crate) fn loop_part(&mut self, intent: Intent, now: f64) {
        let Some(song) = self.song_with_places().filter(|_| self.has(BuiltIn::LoopPart) && self.can_loop()) else {
            self.looping = None;
            return;
        };
        let song = song.clone();
        let latest = self.latest_ms();
        let here = self.player.position_ms(now);
        let was = self.looping.take().filter(|l| l.song == song);
        let from = |ms: u64| ms.min(latest.saturating_sub(SHORTEST_MS));
        self.looping = match (intent, was) {
            (Intent::Off, _) => None,
            (Intent::Step, Some(Loop { to_ms: Some(_), .. })) => None,
            (Intent::Step, None) => Some(Loop { song, from_ms: from(here), to_ms: None }),
            (Intent::From(ms), was) => {
                let from_ms = from(ms);
                let to_ms = was.and_then(|l| l.to_ms).filter(|to| *to >= from_ms + SHORTEST_MS);
                Some(Loop { song, from_ms, to_ms })
            }
            (Intent::Step | Intent::To(_), was) => {
                let to = if let Intent::To(ms) = intent { ms } else { here }.min(latest);
                // The end may come first. Then what was the beginning is the end.
                let start = was.map_or(0, |l| l.from_ms);
                let (from_ms, to) = if to < start { (to, start) } else { (start, to) };
                Some(Loop { song, from_ms: from(from_ms), to_ms: Some(to.max(from(from_ms) + SHORTEST_MS)) })
            }
        };
        if latest < SHORTEST_MS {
            self.looping = None;
        }
    }

    /// Back to the beginning of the part when its end was reached.
    pub(crate) fn repeat_part(&mut self, now: f64, out: &mut Vec<Effect>) {
        let Some(part) = &self.looping else { return };
        // While the next one loads there may be nothing for a moment, but then it is another song anyway.
        if !self.has(BuiltIn::LoopPart) || !self.can_loop() || self.song_with_places() != Some(&part.song) {
            self.looping = None;
            return;
        }
        let from = part.from_ms;
        // The mix may have been planned after the part was chosen.
        let to = part.to_ms.map(|to| to.min(self.latest_ms()));
        if to.is_some_and(|to| to < from + SHORTEST_MS) {
            self.looping = None;
            return;
        }
        if to.is_some_and(|to| self.player.is_playing.get() && self.player.position_ms(now) >= to) {
            out.extend(self.player.seek_to(from, now).map(Effect::Player));
        }
    }

    /// When the end of the part is reached.
    pub(crate) fn part_ends(&self, now: f64) -> Option<f64> {
        let to = self.looping.as_ref()?.to_ms?.min(self.latest_ms());
        self.player.next_second(now)?;
        let left = to.saturating_sub(self.player.position_ms(now)) as f64 / 1000.;
        Some(now + left / f64::from(self.player.speed.get()))
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{app, plays, song, turn};
    use super::super::Change;
    use super::*;
    use crate::{Action, Command, Event};

    fn seeks(effects: &[Effect]) -> Vec<u64> {
        let to = |e: &Effect| if let Effect::Player(Command::SeekTo(ms)) = e { Some(*ms) } else { None };
        effects.iter().filter_map(to).collect()
    }

    /// The player says where it is.
    fn is_at(a: &mut App, position_ms: u64, now: f64) -> Vec<Effect> {
        let p = &a.player;
        let report = crate::player::Report {
            playing: p.playing.clone(),
            allowed: p.allowed,
            duration_ms: p.duration_ms,
            is_playing: true,
            position_ms,
            speed: 1.,
            ..Default::default()
        };
        a.handle(Event::Player(Box::new(report)), now)
    }

    fn step(a: &mut App, intent: Intent, now: f64) -> Vec<Effect> {
        a.act(Action::BuiltIn(super::super::Intent::Loop(intent)), now)
    }

    #[test]
    fn a_part_begins_ends_and_is_repeated() {
        let mut a = app();
        plays(&mut a, song("1", "One"), 0.);
        step(&mut a, Intent::Step, 1.);
        assert_eq!(a.looping, None, "it is off");
        turn(&mut a, Change::Turn(BuiltIn::LoopPart, true));
        step(&mut a, Intent::Step, 10.);
        assert_eq!(a.looping.as_ref().unwrap().from_ms, 10_000);
        step(&mut a, Intent::Step, 14.);
        assert_eq!(a.looping.as_ref().unwrap().to_ms, Some(14_000));
        assert_eq!(a.player.position_ms(14.), 10_000, "it begins at once");
        is_at(&mut a, 10_100, 14.1);
        assert!((a.next_change(14.1).unwrap() - 15.).abs() < 1.1);
        assert!(seeks(&a.act(Action::Scrolled, 17.9)).is_empty());
        assert!((a.part_ends(17.9).unwrap() - 18.).abs() < 0.01);
        assert_eq!(seeks(&a.act(Action::Scrolled, 18.01)), [10_000]);
        is_at(&mut a, 10_500, 18.5);
        // A window in the tray draws nothing. The news of the player are enough.
        assert_eq!(seeks(&is_at(&mut a, 14_700, 22.7)), [10_000]);
        step(&mut a, Intent::Step, 19.);
        assert_eq!((a.looping.as_ref(), a.part_ends(19.)), (None, None));
    }

    #[test]
    fn it_ends_with_the_song_and_never_touches_an_advertisement_or_another_device() {
        let mut a = app();
        turn(&mut a, Change::Turn(BuiltIn::LoopPart, true));
        plays(&mut a, song("1", "One"), 0.);
        step(&mut a, Intent::From(5_000), 1.);
        step(&mut a, Intent::To(900_000), 1.);
        assert_eq!(a.looping.as_ref().unwrap().to_ms, Some(200_000 - BEFORE_THE_END_MS));
        plays(&mut a, song("2", "Two"), 2.);
        assert_eq!(a.looping, None);
        let mut report = crate::player::Report { is_playing: true, duration_ms: 30_000, ..Default::default() };
        report.allowed.seek = true;
        report.playing = a.player.playing.clone().map(|p| {
            let mut p = (*p).clone();
            p.kind = PlayingKind::Ad;
            p.into()
        });
        a.handle(Event::Player(Box::new(report)), 3.);
        step(&mut a, Intent::Step, 3.);
        assert!(a.looping.is_none() && a.song_with_places().is_none());
        plays(&mut a, song("1", "One"), 4.);
        step(&mut a, Intent::Step, 5.);
        assert!(a.looping.is_some());
        let far = crate::Device { id: "phone".into(), active: true, ..Default::default() };
        a.handle(Event::Devices([far].into()), 6.);
        assert_eq!(a.looping, None);
    }

    #[test]
    fn a_part_ends_before_a_crossfade_or_a_mix_brings_the_next_song() {
        let mut a = app();
        turn(&mut a, Change::Turn(BuiltIn::LoopPart, true));
        (a.settings.crossfade_enabled, a.settings.crossfade_ms) = (true, 12_000);
        plays(&mut a, song("1", "One"), 0.);
        step(&mut a, Intent::From(150_000), 1.);
        step(&mut a, Intent::To(199_000), 1.);
        assert_eq!(a.looping.as_ref().unwrap().to_ms, Some(186_500), "the next one comes in at 188 s");
        // Chosen first and switched on then.
        a.settings.crossfade_enabled = false;
        step(&mut a, Intent::To(199_000), 1.);
        assert_eq!(a.looping.as_ref().unwrap().to_ms, Some(198_500));
        a.settings.crossfade_enabled = true;
        is_at(&mut a, 186_000, 2.);
        assert!((a.part_ends(2.).unwrap() - 2.5).abs() < 0.01);
        assert_eq!(seeks(&is_at(&mut a, 186_600, 2.6)), [150_000]);
        // At twice the speed twice as much of the song goes by while the other one fades in.
        let mut report = crate::player::Report {
            playing: a.player.playing.clone(),
            allowed: a.player.allowed,
            duration_ms: 200_000,
            is_playing: true,
            position_ms: 150_000,
            ..Default::default()
        };
        report.speed = 2.;
        a.handle(Event::Player(Box::new(report)), 10.);
        assert_eq!(a.latest_ms(), 173_000);
    }

    #[test]
    fn the_end_may_be_chosen_before_the_beginning() {
        let mut a = app();
        turn(&mut a, Change::Turn(BuiltIn::LoopPart, true));
        plays(&mut a, song("1", "One"), 0.);
        step(&mut a, Intent::From(50_000), 1.);
        step(&mut a, Intent::To(20_000), 1.);
        let part = a.looping.clone().unwrap();
        assert_eq!((part.from_ms, part.to_ms), (20_000, Some(50_000)));
        step(&mut a, Intent::From(60_000), 1.);
        assert_eq!(a.looping.as_ref().unwrap().to_ms, None, "it would end before it begins");
        step(&mut a, Intent::To(60_100), 1.);
        assert_eq!(a.looping.unwrap().to_ms, Some(61_000), "not shorter than a second");
    }

    #[test]
    fn marks_are_kept_in_order_renamed_and_removed() {
        let mut m = Marks::default();
        let one = Uri::track("1");
        m.set(one.clone(), 60_000, Some(" Solo\n"));
        m.set(one.clone(), 10_000, Some(""));
        assert_eq!(m.of(&one), [(10_000, String::new()), (60_000, "Solo".into())]);
        m.set(one.clone(), 60_200, Some("Outro"));
        assert_eq!(m.of(&one)[1], (60_000, "Outro".into()), "the same place");
        m.set(one.clone(), 10_000, None);
        m.set(one.clone(), 60_000, None);
        assert_eq!(m, Marks::default());
        for n in 0..PER_SONG as u64 + 5 {
            m.set(one.clone(), n * 1_000, Some("x"));
        }
        assert!(m.is_full(&one) && m.of(&one).len() == PER_SONG);
        let text = serde_json::to_string(&m).unwrap();
        assert_eq!(serde_json::from_str::<Marks>(&text).unwrap(), m);
    }
}
