//! What was heard on this PC. It is counted here, kept in one file and sent nowhere.

use super::BuiltIn;
use crate::player::Playing;
use crate::{App, Effect, PlayingKind};
use gravify_model::{Track, Uri, UriKind};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

/// A song counts after this time, a shorter one after half of it.
const A_PLAY_MS: f64 = 30_000.;
/// What is heard is written down this often, so that only little is lost when the PC is switched off.
const EVERY: f64 = 30.;
/// Nobody listened through a gap that is longer than this. The PC slept.
const LONGEST: f64 = 120.;
const SONGS: usize = 2_000;
const DAYS: usize = 400;
const ACCOUNTS: usize = 8;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Heard {
    pub uri: Uri,
    pub name: Arc<str>,
    pub artist: Option<(Uri, Arc<str>)>,
    pub cover: Option<Arc<str>>,
    pub plays: u32,
    pub ms: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Numbers {
    /// Days since 1970 and what was heard on them.
    pub days: BTreeMap<i64, u64>,
    /// The one that was heard last at the end.
    pub songs: Vec<Heard>,
    /// The first day.
    pub since: i64,
    /// Of all songs, also of those that are not in the list anymore.
    pub plays: u64,
    pub ms: u64,
}

/// By a number made from the account, because its name has no business in this file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AllNumbers(BTreeMap<String, Numbers>);

/// What is counted right now.
#[derive(Clone, Debug, Default)]
pub struct Listening {
    pub all: Arc<AllNumbers>,
    /// Seconds. The host knows it.
    pub utc_offset: i64,
    since: Option<f64>,
    round: Option<Round>,
}

/// A song from its beginning, how much of it was heard, and whether that was a play already.
#[derive(Clone, Debug)]
struct Round {
    song: Arc<Playing>,
    ms: f64,
    counted: bool,
}

impl AllNumbers {
    /// Those of one account.
    pub fn of(account: &Uri, numbers: Numbers) -> Self {
        Self([(number_of(account), numbers)].into())
    }
}

impl Listening {
    /// What stays when somebody signs out.
    pub(crate) fn at_rest(&self) -> Self {
        Self { all: self.all.clone(), utc_offset: self.utc_offset, ..Self::default() }
    }
}

impl Numbers {
    pub fn add(&mut self, song: &Track, day: i64, ms: u64, plays: u32) {
        if self.days.is_empty() {
            self.since = day;
        }
        *self.days.entry(day).or_default() += ms;
        while self.days.len() > DAYS {
            self.days.pop_first();
        }
        self.ms += ms;
        self.plays += u64::from(plays);
        let mut heard = match self.songs.iter().position(|heard| heard.uri == song.uri) {
            Some(at) => self.songs.remove(at),
            None => Heard {
                uri: song.uri.clone(),
                name: song.name.clone(),
                artist: song.artists.first().map(|a| (a.uri.clone(), a.name.clone())),
                cover: song.images.smallest().map(Into::into),
                plays: 0,
                ms: 0,
            },
        };
        heard.ms += ms;
        heard.plays += plays;
        if self.songs.len() >= SONGS {
            // The first of those that were played least, which is the one that was not heard for the longest time.
            if let Some(least) = (0..self.songs.len()).min_by_key(|&at| self.songs[at].plays) {
                self.songs.remove(least);
            }
        }
        self.songs.push(heard);
    }

    /// The time of the last `days` days, today included.
    pub fn recent(&self, today: i64, days: i64) -> u64 {
        self.days.range(today - days + 1..=today).map(|(_, ms)| ms).sum()
    }
}

/// FNV-1a, which stays the same in every version, unlike the one of the standard library.
fn number_of(account: &Uri) -> String {
    let hash = |h: u64, b: u8| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
    format!("{:016x}", account.as_str().bytes().fold(0xcbf2_9ce4_8422_2325, hash))
}

fn today(utc_offset: i64) -> i64 {
    let unix = std::time::UNIX_EPOCH.elapsed().map_or(0, |t| i64::try_from(t.as_secs()).unwrap_or(0));
    unix.saturating_add(utc_offset).div_euclid(86_400)
}

impl App {
    /// The numbers of the account that is signed in. `None` before there are any.
    pub fn numbers(&self) -> Option<&Numbers> {
        self.listening.all.0.get(&self.listener()?)
    }

    fn listener(&self) -> Option<String> {
        self.store.account.view(&()).ready().map(|account| number_of(&account.uri))
    }

    /// The song that is heard now, if it counts: not on another device, not an advertisement, not in private.
    fn heard_now(&self) -> Option<&Arc<Playing>> {
        let song = self.player.playing.as_ref().filter(|p| p.kind != PlayingKind::Ad && p.item.as_track().is_some())?;
        let heard = self.has(BuiltIn::Numbers)
            && self.player.is_playing.get()
            && !self.player.is_buffering
            && self.player.plays_here()
            && !self.settings.private_session
            && matches!(song.item.uri().kind(), UriKind::Track | UriKind::Local);
        heard.then_some(song)
    }

    /// Writes down what was heard since the last time.
    pub(crate) fn count_listening(&mut self, now: f64, out: &mut Vec<Effect>) {
        if self.listening.since.is_none() && !self.has(BuiltIn::Numbers) {
            return;
        }
        let heard = self.heard_now();
        let same = match (heard, &self.listening.round) {
            (Some(song), Some(round)) => song.item.uri() == round.song.item.uri(),
            _ => false,
        };
        let heard = heard.cloned();
        if self.listening.since.is_some_and(|since| !same || now - since >= EVERY) {
            self.write_down(now, !same, out);
        }
        if heard.is_some() {
            self.listening.since.get_or_insert(now);
        }
        if let Some(song) = heard.filter(|_| !same) {
            self.listening.round = Some(Round { song, ms: 0., counted: false });
        }
    }

    fn write_down(&mut self, now: f64, ended: bool, out: &mut Vec<Effect>) {
        let account = self.listener();
        let Some(since) = self.listening.since.take() else { return };
        // A part that is repeated is heard, but it is one play, however often it comes.
        let repeats = self.looping.as_ref().is_some_and(|part| part.to_ms.is_some());
        let Some(round) = &mut self.listening.round else { return };
        let Some(song) = round.song.item.as_track() else { return };
        let ms = (now - since).clamp(0., LONGEST) * 1_000.;
        let whole = song.duration_ms as f64;
        let enough = if whole > 0. { A_PLAY_MS.min(whole / 2.) } else { A_PLAY_MS };
        let before = round.ms;
        round.ms += ms;
        if repeats {
            round.ms = round.ms.min(before.max(enough));
        }
        let play = !round.counted && round.ms >= enough;
        round.counted |= play;
        if whole > 0. && round.ms >= whole {
            // It began again.
            (round.ms, round.counted) = (round.ms % whole, false);
        }
        let Some(account) = account.filter(|_| ms >= 1.) else { return };
        let all = Arc::make_mut(&mut self.listening.all);
        if all.0.len() >= ACCOUNTS && !all.0.contains_key(&account) {
            return;
        }
        let day = today(self.listening.utc_offset);
        all.0.entry(account).or_default().add(song, day, ms as u64, play.into());
        if ended || play {
            out.push(Effect::SaveNumbers { forget: false });
        }
    }

    /// When a song has been heard for long enough to count.
    pub(crate) fn writes_down(&self) -> Option<f64> {
        self.listening.since.map(|since| since + EVERY)
    }

    pub(crate) fn forget_numbers(&mut self, now: f64, out: &mut Vec<Effect>) {
        let Some(account) = self.listener() else { return };
        // What was heard until now and is not written down yet goes too.
        self.listening.since = self.listening.since.map(|_| now);
        if let Some(round) = &mut self.listening.round {
            round.ms = 0.;
        }
        Arc::make_mut(&mut self.listening.all).0.remove(&account);
        out.push(Effect::SaveNumbers { forget: true });
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{app, plays, song, turn};
    use super::super::{Change, Intent};
    use super::*;
    use crate::store::Answer;
    use crate::{Action, Event};

    fn account(app: &mut App, name: &str) {
        let profile = gravify_model::AccountProfile { uri: Uri::user(name), ..Default::default() };
        app.act(Action::Want(crate::Query::Account), 0.);
        app.handle(Event::Answer(crate::Query::Account, Ok(Answer::Account(profile))), 0.);
    }

    fn listener() -> App {
        let mut app = app();
        account(&mut app, "somebody");
        turn(&mut app, Change::Turn(BuiltIn::Numbers, true));
        app
    }

    fn first(app: &App) -> (u32, u64) {
        app.numbers().map_or((0, 0), |n| (n.songs[0].plays, n.songs[0].ms))
    }

    #[test]
    fn a_song_counts_after_half_a_minute_and_again_when_it_begins_again() {
        let mut app = listener();
        plays(&mut app, song("1", "Song"), 0.);
        assert_eq!(app.writes_down(), Some(30.));
        plays(&mut app, song("1", "Song"), 20.);
        assert_eq!(app.numbers(), None);
        let effects = plays(&mut app, song("1", "Song"), 30.);
        assert!(effects.contains(&Effect::SaveNumbers { forget: false }));
        assert_eq!(first(&app), (1, 30_000));
        for i in 2..=8 {
            plays(&mut app, song("1", "Song"), f64::from(i) * 30.);
        }
        assert_eq!(first(&app), (2, 240_000), "it is 200 seconds long");
        plays(&mut app, song("2", "Other"), 245.);
        plays(&mut app, song("3", "Third"), 250.);
        let numbers = app.numbers().unwrap();
        assert_eq!((numbers.plays, numbers.ms, numbers.songs.len()), (2, 250_000, 2));
        assert_eq!(numbers.songs[1].plays, 0, "five seconds are no play");
    }

    #[test]
    fn a_part_that_is_repeated_is_one_play() {
        let mut app = listener();
        turn(&mut app, Change::Turn(BuiltIn::LoopPart, true));
        plays(&mut app, song("1", "Song"), 0.);
        let part = crate::builtin::Loop { song: Uri::track("1"), from_ms: 10_000, to_ms: Some(20_000) };
        app.looping = Some(part);
        for i in 1..=60 {
            app.act(Action::Scrolled, f64::from(i) * 10.);
        }
        assert_eq!(first(&app), (1, 600_000), "ten minutes of a song that is 200 seconds long");
    }

    #[test]
    fn what_was_heard_just_before_is_forgotten_too() {
        let mut app = listener();
        plays(&mut app, song("1", "Song"), 0.);
        plays(&mut app, song("1", "Song"), 29.);
        app.act(Action::BuiltIn(Intent::ForgetNumbers), 29.);
        plays(&mut app, song("2", "Other"), 31.);
        assert_eq!(first(&app), (0, 2_000));
    }

    #[test]
    fn nothing_is_counted_in_private_elsewhere_or_while_it_is_off() {
        let mut app = listener();
        app.settings.private_session = true;
        plays(&mut app, song("1", "Song"), 0.);
        plays(&mut app, song("1", "Song"), 60.);
        app.settings.private_session = false;
        let device = |local| crate::Device { local, active: true, ..Default::default() };
        app.handle(Event::Devices([device(false)].into()), 60.);
        plays(&mut app, song("1", "Song"), 120.);
        app.handle(Event::Devices([device(true)].into()), 120.);
        turn(&mut app, Change::Turn(BuiltIn::Numbers, false));
        plays(&mut app, song("1", "Song"), 180.);
        plays(&mut app, song("1", "Song"), 240.);
        assert_eq!((app.numbers(), app.writes_down()), (None, None));
    }

    #[test]
    fn another_account_sees_nothing_of_it_and_only_forgets_its_own() {
        let mut app = listener();
        plays(&mut app, song("1", "Song"), 0.);
        plays(&mut app, song("1", "Song"), 30.);
        app.handle(Event::SignedOut, 31.);
        assert_eq!(app.numbers(), None);
        app.handle(Event::SignedIn, 32.);
        account(&mut app, "another");
        assert_eq!(app.numbers(), None);
        app.act(Action::BuiltIn(Intent::ForgetNumbers), 33.);
        app.handle(Event::SignedOut, 33.);
        app.handle(Event::SignedIn, 33.);
        account(&mut app, "somebody");
        assert_eq!(first(&app).0, 1);
        assert!(app.act(Action::BuiltIn(Intent::ForgetNumbers), 34.).contains(&Effect::SaveNumbers { forget: true }));
        assert_eq!(app.numbers(), None);
        let text = serde_json::to_string(&*listener().listening.all).unwrap();
        assert!(!text.contains("somebody"));
    }

    #[test]
    fn a_full_list_lets_go_of_what_was_played_least_and_longest_ago() {
        let mut numbers = Numbers::default();
        for i in 0..SONGS {
            numbers.add(&song(&i.to_string(), "Song"), 7, 1_000, u32::from(i != 1));
        }
        numbers.add(&song("new", "Song"), 8, 1_000, 0);
        assert_eq!(numbers.songs.len(), SONGS);
        assert!(!numbers.songs.iter().any(|h| h.uri == Uri::track("1")));
        assert_eq!((numbers.recent(8, 1), numbers.recent(8, 7)), (1_000, (SONGS as u64 + 1) * 1_000));
    }
}
