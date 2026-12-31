//! What is told to Spotify about songs that were heard, and above all what is not. Everything here is invented.

#[path = "../../gravify-audio/tests/common/mod.rs"]
#[allow(clippy::all)]
mod common;

use gravify_api::plays::{EventAnswer, EventContext, EventRejection, Parts, PlayEvent};
use gravify_api::ApiError;
use gravify_engine::deck::{Deck, DeckState};
use gravify_engine::engine::{Answer, Waker};
use gravify_engine::own::{OwnDeck, Shelf, ShelfOpen};
use gravify_engine::plays::{qualifies, Moment, Sender, Sending, Sent, Setup, Sink, Tracker};
use gravify_engine::queue::Item;
use gravify_engine::{Engine, Session, Songs, Source};
use gravify_model::{PlaylistItemContent, Track, TransitionOverlap, TransitionRecipe, Uri};
use gravify_state::{Command, QueueSource, Repeat, Shuffle};
use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A player whose time only passes when the test says so.
struct Bench {
    tracker: Tracker,
    song: Uri,
    context: Option<Uri>,
    now: Moment<'static>,
}

impl Bench {
    fn new(private: bool) -> Self {
        let now = Moment {
            track: None,
            uid: "u1",
            starts: 1,
            ends: 0,
            context: None,
            context_index: 4,
            source: QueueSource::Context,
            audible: true,
            position_ms: 0,
            duration_ms: 200_000,
            speed: 1.0,
            shuffle: Shuffle::Off,
            repeat: Repeat::Off,
            reason_start: "clickrow",
            reason_end: "endplay",
            session_id: "s",
            playback_id: None,
            elsewhere: false,
            mono_ms: 5_000,
            wall_ms: 1_000_000,
        };
        let context = Some(Uri::album("aaaaaaaaaaaaaaaaaaaaaa"));
        Self { tracker: Tracker::new(private), song: Uri::track("1111111111111111111111"), context, now }
    }

    fn look(&mut self) -> Option<PlayEvent> {
        let (track, context) = (Some(&self.song), self.context.as_ref());
        self.tracker.observe(&Moment { track, context, ..self.now.clone() })
    }

    /// Time passes and the song goes on for as long, unless it is paused.
    fn listen(&mut self, seconds: u64) {
        assert!(self.look().is_none());
        for _ in 0..seconds {
            self.pass(1_000, if self.now.audible { 1_000 } else { 0 });
        }
    }

    fn pass(&mut self, ms: u64, played: u64) {
        self.now.mono_ms += ms;
        self.now.wall_ms += ms;
        self.now.position_ms += played;
        assert!(self.look().is_none(), "nothing was left");
    }

    fn next(&mut self) -> Option<PlayEvent> {
        self.now.starts += 1;
        self.now.position_ms = 0;
        self.look()
    }
}

#[test]
fn a_song_counts_after_half_a_minute_or_half_of_it() {
    assert!(qualifies(30_000, 200_000) && !qualifies(29_999, 200_000));
    assert!(qualifies(10_000, 20_000) && !qualifies(9_999, 20_000));
    assert!(!qualifies(0, 0) && !qualifies(500, 500));
}

#[test]
fn a_song_is_told_once_with_the_time_it_was_heard_and_its_real_place() {
    let mut b = Bench::new(false);
    b.now.position_ms = 7_000;
    b.listen(35);
    b.now.audible = false;
    b.listen(20);
    b.now.audible = true;
    b.listen(10);
    b.now.reason_end = "fwdbtn";
    let play = b.next().expect("it was heard for 45 s");
    assert_eq!((play.ms_played, play.ms_played_nominal), (45_000, 45_000), "a pause is no listening");
    assert_eq!((play.start_position_ms, play.end_position_ms), (7_000, 52_000));
    assert_eq!((play.started_ms, play.ended_ms), (1_000_000, 1_065_000));
    assert_eq!((play.reason_start, play.reason_end, play.provider), ("clickrow", "fwdbtn", "context"));
    assert_eq!((&*play.context_uri, play.context_index), ("spotify:album:aaaaaaaaaaaaaaaaaaaaaa", 4));
    assert!(b.tracker.leave("endplay", b.now.mono_ms).is_none(), "the next one was not heard");
}

#[test]
fn a_pause_before_it_is_left_does_not_belong_to_it() {
    let mut b = Bench::new(false);
    b.listen(40);
    b.now.audible = false;
    b.listen(3_600);
    let play = b.next().unwrap();
    assert_eq!((play.ms_played, play.ended_ms), (40_000, 1_040_000));
    assert_eq!((play.started_mono_ms, play.ended_mono_ms, play.paused_ms), (5_000, 45_000, 3_600_000));
}

#[test]
fn the_clock_alone_proves_nothing() {
    // The computer slept for two hours, and the song went on for two seconds.
    let mut b = Bench::new(false);
    b.listen(1);
    b.pass(7_200_000, 2_000);
    assert!(b.next().is_none());

    // The sound stands still although the player says that it plays.
    let mut b = Bench::new(false);
    b.listen(10);
    (0..60).for_each(|_| b.pass(1_000, 0));
    assert!(b.next().is_none());

    // It slept while the song was the last thing that was looked at.
    let mut b = Bench::new(false);
    b.listen(27);
    b.now.mono_ms += 7_200_000;
    assert!(b.next().is_none());

    // Paused for a minute, never heard.
    let mut b = Bench::new(false);
    b.now.audible = false;
    b.listen(60);
    assert!(b.next().is_none());
}

#[test]
fn the_position_alone_proves_nothing_either() {
    let mut b = Bench::new(false);
    b.listen(1);
    // Small jumps ahead, each too short to be noticed as one.
    for _ in 0..20 {
        b.pass(1_000, 3_000);
    }
    assert!(b.next().is_none(), "over a minute of the song in 21 seconds");
}

#[test]
fn a_jump_adds_no_time() {
    let mut b = Bench::new(false);
    b.listen(10);
    b.pass(1_000, 150_000);
    b.listen(5);
    assert!(b.next().is_none(), "16 s were heard");

    let mut b = Bench::new(false);
    b.listen(30);
    b.now.position_ms = 1_000;
    b.pass(1_000, 0);
    b.listen(20);
    let play = b.next().unwrap();
    assert!((50_000..=52_000).contains(&play.ms_played), "{}", play.ms_played);
    assert_eq!((play.ms_played_post_seek, play.end_position_ms), (20_000, 21_000));
}

#[test]
fn a_faster_episode_counts_the_time_and_not_the_content() {
    let mut b = Bench::new(false);
    b.now.speed = 2.0;
    assert!(b.look().is_none());
    (0..40).for_each(|_| b.pass(1_000, 2_000));
    let play = b.next().unwrap();
    assert_eq!((play.ms_played, play.ms_played_nominal, play.end_position_ms), (40_000, 80_000, 80_000));
}

/// The next song of a mix takes over before the end of this one, and this one came in behind its own start. What counts
/// is the time from where it came in to where the next one did, on both sides of the limit.
#[test]
fn a_song_of_a_mix_counts_from_where_it_came_in_to_where_the_next_one_did() {
    for (what, long, enter, leave, counts) in [
        ("short, left early", 8_000, 0, 4_000, true),
        ("short, left too early", 8_000, 0, 3_999, false),
        ("short, entered late", 8_000, 2_000, 6_000, true),
        ("short, entered too late", 8_000, 2_001, 6_000, false),
        ("short, both", 8_000, 1_000, 5_000, true),
        ("short, both and too little", 8_000, 1_000, 4_999, false),
        ("long, left early", 200_000, 0, 30_000, true),
        ("long, left too early", 200_000, 0, 29_999, false),
        ("long, entered late", 200_000, 40_000, 70_000, true),
        ("long, entered too late", 200_000, 40_001, 70_000, false),
        ("what gravify chooses", 200_000, 40_000, 160_000, true),
    ] {
        let mut b = Bench::new(false);
        (b.now.duration_ms, b.now.position_ms) = (long, enter);
        assert!(b.look().is_none());
        while b.now.position_ms < leave {
            let step = (leave - b.now.position_ms).min(1_000);
            b.pass(step, step);
        }
        let told = b.next();
        assert_eq!(told.is_some(), counts, "{what}");
        if let Some(play) = told {
            let (from, to, heard) = (play.start_position_ms, play.end_position_ms, play.ms_played);
            assert_eq!((from, to, heard), (enter, leave, leave - enter), "{what}");
        }
        assert!(b.next().is_none(), "{what}: told once");
    }
}

/// The place in the song goes by at the tempo of the moment, and a new tempo comes somewhere between two looks.
#[test]
fn a_song_counts_the_time_also_when_its_tempo_is_turned() {
    let mut b = Bench::new(false);
    assert!(b.look().is_none());
    (0..20).for_each(|_| b.pass(1_000, 1_000));
    for (tempo, during) in [(1.5, 1_250), (0.5, 1_000)] {
        b.now.speed = tempo;
        b.pass(1_000, during);
        (0..19).for_each(|_| b.pass(1_000, (1_000.0 * tempo) as u64));
    }
    let play = b.next().unwrap();
    assert!(play.ms_played.abs_diff(60_000) <= 500, "{} ms", play.ms_played);
    assert_eq!(play.end_position_ms, 60_250);
}

#[test]
fn nothing_of_a_private_session_is_told() {
    let mut b = Bench::new(true);
    b.listen(100);
    assert!(b.next().is_none(), "it was on from the start");

    let mut b = Bench::new(false);
    b.listen(40);
    b.tracker.set_private(true);
    b.listen(40);
    assert!(b.next().is_none(), "it was turned on during the song");

    b.listen(50);
    b.tracker.set_private(false);
    b.listen(20);
    assert!(b.next().is_none(), "20 s were not private");
    b.tracker.set_private(true);
    b.listen(50);
    b.tracker.set_private(false);
    b.listen(32);
    let play = b.next().unwrap();
    assert_eq!((play.ms_played, play.start_position_ms), (32_000, 50_000));
}

#[test]
fn other_devices_tell_for_themselves() {
    let mut b = Bench::new(false);
    b.now.elsewhere = true;
    b.listen(60);
    assert!(b.next().is_none());

    b.now.elsewhere = false;
    b.listen(35);
    b.now.elsewhere = true;
    let play = b.look().expect("what was heard here before counts");
    assert_eq!((play.ms_played, play.reason_end), (35_000, "remote"));
    b.listen(60);
    assert!(b.next().is_none());
}

#[test]
fn files_of_this_computer_are_nobodys_business() {
    let mut b = Bench::new(false);
    let song = b.song.clone();
    b.song = Uri::parse("spotify:local:Artist:Album:Song:180").unwrap();
    b.listen(100);
    b.song = song;
    assert!(b.next().is_none());
    // A song of the service among them does not carry the name of a file along.
    b.context = Some(Uri::parse("spotify:local:Artist:Album:Song:180").unwrap());
    b.now.starts += 1;
    b.listen(40);
    let play = b.next().unwrap();
    assert_eq!(play.context_uri, play.track_uri);
}

#[test]
fn every_round_of_a_repeated_song_counts_under_an_id_of_its_own() {
    let mut b = Bench::new(false);
    b.now.repeat = Repeat::Track;
    b.now.playback_id = Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
    b.listen(40);
    let first = b.next().unwrap();
    assert!(first.repeating_track && first.playback_id == [0xaa; 16]);
    b.listen(40);
    let second = b.next().unwrap();
    assert_ne!(second.playback_id, first.playback_id, "also when Connect does not give out a new one");
}

#[test]
fn the_last_song_of_a_list_is_told_when_it_ends_and_not_when_the_user_comes_back() {
    let mut b = Bench::new(false);
    b.now.position_ms = 160_000;
    b.listen(40);
    (b.now.audible, b.now.ends, b.now.reason_end) = (false, 1, "trackdone");
    let play = b.look().expect("nothing follows");
    assert_eq!((play.ms_played, play.end_position_ms, play.reason_end), (40_000, 200_000, "trackdone"));
    b.listen(600);
    assert!(b.next().is_none());
}

#[test]
fn a_restart_in_the_middle_of_a_song_makes_one_play_of_it() {
    // Long enough before: this one tells of it, the next one does not.
    let mut b = Bench::new(false);
    b.listen(40);
    assert!(b.tracker.hand_on());
    assert!(b.tracker.leave("endplay", b.now.mono_ms).is_some());
    let mut next = Bench::new(false);
    next.tracker.told_before(next.song.clone());
    // The song is there before the player has started it.
    next.now.audible = false;
    next.look();
    next.now.starts += 1;
    next.now.audible = true;
    next.listen(100);
    assert!(next.tracker.hand_on(), "also after another restart");
    assert!(next.next().is_none());
    next.listen(100);
    assert!(next.next().is_some(), "a new round is a new play");

    // Too short before: the next one counts for itself, and this one keeps quiet even if it takes a while to end.
    let mut b = Bench::new(false);
    b.listen(29);
    assert!(!b.tracker.hand_on());
    b.listen(5);
    assert!(b.tracker.leave("endplay", b.now.mono_ms).is_none());

    let mut hidden = Bench::new(true);
    hidden.listen(100);
    assert!(!hidden.tracker.hand_on());

    // Another song than the one that was told.
    let mut other = Bench::new(false);
    other.tracker.told_before(Uri::track("2222222222222222222222"));
    other.listen(40);
    assert!(other.next().is_some());
}

/// Answers as it was told to, then always well.
#[derive(Default)]
struct Script {
    answers: Mutex<VecDeque<Sent<EventAnswer>>>,
    calls: Mutex<Vec<(&'static str, u64)>>,
    plays: Mutex<Vec<PlayEvent>>,
    parts: Mutex<Vec<Parts>>,
    username: Option<&'static str>,
}

impl Script {
    fn new(answers: impl IntoIterator<Item = Sent<EventAnswer>>) -> Arc<Self> {
        let answers = Mutex::new(answers.into_iter().collect());
        Arc::new(Self { answers, username: Some("somebody"), ..Self::default() })
    }

    fn next(&self, what: &'static str, number: u64) -> Sent<EventAnswer> {
        self.calls.lock().unwrap().push((what, number));
        self.answers.lock().unwrap().pop_front().unwrap_or(Sent::Ok(EventAnswer::default()))
    }

    fn calls(&self) -> Vec<&'static str> {
        self.calls.lock().unwrap().drain(..).map(|c| c.0).collect()
    }
}

fn plain(sent: Sent<EventAnswer>) -> Sent {
    match sent {
        Sent::Ok(_) => Sent::Ok(()),
        Sent::Later { rest_ms } => Sent::Later { rest_ms },
        Sent::Unsure => Sent::Unsure,
        Sent::Refused { status } => Sent::Refused { status },
    }
}

impl Sink for Script {
    fn events<'a>(&'a self, play: &'a PlayEvent, from: &'a EventContext, parts: Parts) -> Sending<'a, EventAnswer> {
        self.parts.lock().unwrap().push(parts);
        self.plays.lock().unwrap().push(play.clone());
        let answer = self.next("events", from.sequence_number);
        Box::pin(async { answer })
    }
    fn history<'a>(&'a self, _: &'a PlayEvent) -> Sending<'a> {
        let answer = plain(self.next("history", 0));
        Box::pin(async { answer })
    }
    fn presence<'a>(&'a self, _: &'a str, _: &'a PlayEvent) -> Sending<'a> {
        let answer = plain(self.next("presence", 0));
        Box::pin(async { answer })
    }
    fn username(&self) -> Pin<Box<dyn Future<Output = Option<String>> + Send + '_>> {
        Box::pin(async { self.username.map(Into::into) })
    }
}

const OK: Sent<EventAnswer> = Sent::Ok(EventAnswer { rejected: Vec::new(), backoff: false });
const ALL: [&str; 3] = ["events", "history", "presence"];

fn setup(sink: &Arc<Script>) -> Setup {
    let sink = sink.clone();
    Setup { sink, folder: None, username: None, device_id: "d".into(), private: false, share: true }
}

fn play() -> PlayEvent {
    PlayEvent { track_uri: "spotify:track:1111111111111111111111".into(), ms_played: 40_000, ..PlayEvent::default() }
}

#[tokio::test]
async fn without_a_network_a_play_waits_and_its_presence_does_not() {
    let sink = Script::new([Sent::Later { rest_ms: 0 }]);
    let sender = Sender::new(setup(&sink));
    sender.add(play(), 0, 0);
    sender.flush(0).await;
    assert_eq!((sink.calls(), sender.waiting()), (vec!["events"], 1), "one attempt, no loop");
    sender.flush(600_000).await;
    assert_eq!(sink.calls(), ["events", "history"], "ten minutes later nobody is listening to it any more");
    sender.flush(700_000).await;
    assert!(sink.calls().is_empty() && sender.waiting() == 0);
}

#[tokio::test]
async fn an_event_that_may_have_arrived_goes_out_again_as_the_same_one() {
    let sink = Script::new([Sent::Unsure]);
    let sender = Sender::new(setup(&sink));
    sender.add(play(), 0, 0);
    sender.flush(0).await;
    sender.flush(1_000).await;
    sender.add(play(), 0, 2_000);
    sender.flush(2_000).await;
    let events: Vec<u64> = sink.calls.lock().unwrap().iter().filter(|c| c.0 == "events").map(|c| c.1).collect();
    assert_eq!(events, [1, 1, 2], "the number tells Spotify that it knows it already, and none is left out");
}

#[tokio::test]
async fn history_and_presence_that_may_have_arrived_are_not_repeated() {
    let sink = Script::new([OK, Sent::Unsure, Sent::Unsure]);
    let sender = Sender::new(setup(&sink));
    sender.add(play(), 0, 0);
    sender.flush(0).await;
    assert_eq!(sink.calls(), ALL);
    sender.flush(1_000).await;
    assert!(sink.calls().is_empty(), "nothing in them tells a second one from a second play");
}

#[tokio::test]
async fn what_was_done_is_not_done_again_and_a_rest_is_kept() {
    let sink = Script::new([OK, Sent::Later { rest_ms: 30_000 }]);
    let sender = Sender::new(setup(&sink));
    sender.add(play(), 0, 0);
    sender.flush(0).await;
    assert_eq!(sink.calls(), ["events", "history"]);
    sender.flush(29_999).await;
    assert!(sink.calls().is_empty());
    sender.flush(30_000).await;
    assert_eq!(sink.calls(), ["history", "presence"]);
}

#[tokio::test]
async fn a_refusal_ends_it_and_holds_up_nobody_else() {
    let refused = || Sent::Refused { status: 403 };
    let sink = Script::new([refused()]);
    let sender = Sender::new(setup(&sink));
    sender.add(play(), 0, 0);
    sender.flush(0).await;
    assert_eq!(sink.calls(), ALL);
    sender.add(play(), 0, 1_000);
    sender.flush(1_000).await;
    assert!(sink.calls().is_empty(), "a refusal asks for a rest");
    sender.flush(30_000).await;
    assert_eq!(sink.calls(), ALL);
    let counts = sender.counts();
    assert_eq!((counts.events_ok, counts.refused, counts.refused_status, counts.history_ok), (1, 1, 403, 2));
}

#[tokio::test]
async fn an_event_that_is_never_answered_is_given_up() {
    let sink = Script::new(std::iter::repeat_n(Sent::Unsure, 5));
    let sender = Sender::new(setup(&sink));
    sender.add(play(), 0, 0);
    for _ in 0..10 {
        sender.flush(0).await;
    }
    assert_eq!((sink.calls().len(), sender.waiting(), sender.counts().given_up), (5, 0, 1));
}

#[tokio::test]
async fn an_event_that_spotify_does_not_take_is_not_counted_as_delivered() {
    let answer = |transient| {
        let rejected = vec![EventRejection { index: 1, transient, reason: 7 }];
        Sent::Ok(EventAnswer { rejected, backoff: transient })
    };
    let sink = Script::new([answer(true), answer(false)]);
    let sender = Sender::new(setup(&sink));
    sender.add(play(), 0, 0);
    sender.flush(0).await;
    assert_eq!((sink.calls(), sender.waiting()), (vec!["events"], 1));
    sender.flush(1_000).await;
    assert!(sink.calls().is_empty(), "the service asked for a rest");
    sender.flush(31_000).await;
    assert_eq!(sink.calls(), ALL);
    let counts = sender.counts();
    assert_eq!((counts.events_ok, counts.events_rejected, counts.reject_reason), (0, 2, 7));
    assert_eq!(*sink.parts.lock().unwrap(), [[true, true], [false, true]], "what was taken is not told twice");
}

#[tokio::test]
async fn during_a_private_session_nothing_goes_out_that_waited_from_before() {
    let sink = Script::new([Sent::Later { rest_ms: 0 }]);
    let sender = Sender::new(setup(&sink));
    sender.add(play(), 0, 0);
    sender.flush(0).await;
    sink.calls();
    sender.set_private(true);
    sender.flush(1_000).await;
    assert!(sink.calls().is_empty() && sender.waiting() == 1);
    sender.set_private(false);
    sender.flush(2_000).await;
    assert_eq!(sink.calls(), ALL);
}

#[tokio::test]
async fn friends_see_nothing_unless_the_account_allows_it() {
    let sink = Script::new([]);
    let sender = Sender::new(Setup { share: false, ..setup(&sink) });
    sender.add(play(), 0, 0);
    sender.flush(0).await;
    assert_eq!(sink.calls(), ["events", "history"]);
    // Turned on afterwards: this one was heard before.
    sender.add(play(), 0, 0);
    sender.set_share(true);
    sender.flush(0).await;
    assert_eq!(sink.calls(), ["events", "history"]);
    sender.add(play(), 0, 0);
    sender.set_share(false);
    sender.flush(0).await;
    assert_eq!(sink.calls(), ["events", "history"], "turned off before it went out");
}

#[tokio::test]
async fn numbers_and_counts_go_on_after_a_restart_and_the_clock_gets_a_new_name() {
    let folder = tempfile::tempdir().unwrap();
    let sink = Script::new([]);
    let mut kept = Vec::new();
    for _ in 0..2 {
        let sender = Sender::new(Setup { folder: Some(folder.path().into()), ..setup(&sink) });
        sender.add(play(), 3, 0);
        sender.flush(0).await;
        let text = std::fs::read(folder.path().join("play_events.json")).unwrap();
        kept.push(serde_json::from_slice::<serde_json::Value>(&text).unwrap());
    }
    let numbers: Vec<u64> = sink.calls.lock().unwrap().iter().filter(|c| c.0 == "events").map(|c| c.1).collect();
    assert_eq!(numbers, [1, 2]);
    assert_eq!(kept[0]["installation_id"], kept[1]["installation_id"]);
    assert_ne!(kept[0]["monotonic_clock_id"], kept[1]["monotonic_clock_id"], "the clock started over");
    assert_eq!((&kept[1]["counts"]["events_ok"], &kept[1]["counts"]["too_short"]), (&2.into(), &6.into()));
    assert!(!kept[1].to_string().contains("spotify:") && !kept[1].to_string().contains("somebody"));
}

#[test]
fn only_what_surely_did_not_arrive_may_be_repeated() {
    let of = |e| Sent::<()>::from(Err(e));
    assert_eq!(of(ApiError::Offline(String::new())), Sent::Later { rest_ms: 0 });
    assert_eq!(of(ApiError::RateLimited { retry_after: None }), Sent::Later { rest_ms: 30_000 });
    let long = Some(Duration::from_secs(90));
    assert_eq!(of(ApiError::RateLimited { retry_after: long }), Sent::Later { rest_ms: 90_000 });
    assert_eq!(of(ApiError::Network(String::new())), Sent::Unsure);
    assert_eq!(of(ApiError::HttpStatus { status: 502, message: String::new() }), Sent::Unsure);
    assert_eq!(of(ApiError::HttpStatus { status: 400, message: String::new() }), Sent::Refused { status: 400 });
    assert_eq!(of(ApiError::Forbidden { message: String::new() }), Sent::Refused { status: 403 });
}

/// Knows one album with two short songs.
struct Album(Uri);

impl Source for Album {
    fn resolve(&self, _: Uri) -> Answer<Songs> {
        let songs = vec![(self.0.clone(), Some("u1".into())), (Uri::track("next"), Some("u2".into()))];
        Box::pin(async { Some(Songs { name: "Album".into(), songs, ..Songs::default() }) })
    }
    fn page(&self, _: Arc<str>) -> Answer<Songs> {
        Box::pin(async { None })
    }
    fn similar(&self, _: Uri, _: Vec<Uri>) -> Answer<Vec<Uri>> {
        Box::pin(async { None })
    }
    fn names(&self, uris: Vec<Uri>) -> Answer<Vec<PlaylistItemContent>> {
        let name = |uri| PlaylistItemContent::Track(Box::new(Track { uri, name: "Song".into(), ..Track::default() }));
        Box::pin(async move { Some(uris.into_iter().map(name).collect()) })
    }
}

/// Keeps time but makes no sound.
struct Silent {
    state: DeckState,
    since: Instant,
    waker: Waker,
}

impl Deck for Silent {
    fn load(&mut self, item: &Item, _: Option<&PlaylistItemContent>, _: u64, play: bool) {
        self.since = Instant::now();
        self.state.starts += 1;
        self.state.uri = Some(item.uri.clone());
        (self.state.playing, self.state.duration_ms) = (play, 6_000);
        self.waker.wake();
    }
    fn follow(&mut self, _: Option<(&Item, Option<&PlaylistItemContent>)>) {}
    fn play(&mut self) {}
    fn pause(&mut self) {
        self.state.playing = false;
    }
    fn seek(&mut self, _: u64) {}
    fn set_volume(&mut self, _: f32) {}
    fn set_speed(&mut self, _: f32) {}
    fn state(&mut self) -> DeckState {
        if self.state.playing {
            self.state.position_ms = self.since.elapsed().as_millis() as u64;
        }
        self.state.clone()
    }
}

/// A player that knows an album of songs of 6 s.
fn silent(song: Uri, plays: Setup) -> Engine {
    let deck = |waker| Silent { state: DeckState { speed: 1.0, ..DeckState::default() }, since: Instant::now(), waker };
    let tokio = tokio::runtime::Handle::current();
    Engine::start_with_plays(Arc::new(Album(song)), tokio, deck, None, Some(plays), |_| {}).unwrap()
}

fn start(song: Uri, plays: Setup) -> Engine {
    let engine = silent(song, plays);
    engine.command(Command::PlayContext { uri: Uri::album("a"), start: None, shuffle: None });
    engine
}

/// More than half of a song, with a second and a half to spare for a start on a busy computer.
const LONG_ENOUGH: u64 = 5_500;

async fn wait(ms: u64) {
    tokio::time::sleep(Duration::from_millis(ms)).await;
}

/// The next calls, `count` of them unless they take ten seconds. A busy computer needs its time.
async fn next_calls(sink: &Script, count: usize) -> Vec<&'static str> {
    let mut calls = sink.calls();
    for _ in 0..1_000 {
        if calls.len() >= count {
            break;
        }
        wait(10).await;
        calls.extend(sink.calls());
    }
    calls
}

/// Hears a song for more than 4 s, does something in between, and goes on to the next. A private session is over before
/// the program closes.
async fn heard(song: Uri, change: impl Fn(&mut Setup), during: impl Fn(&Engine)) -> Arc<Script> {
    let sink = Script::new([]);
    let mut plays = setup(&sink);
    change(&mut plays);
    let engine = start(song, plays);
    wait(500).await;
    during(&engine);
    wait(4_000).await;
    engine.command(Command::Next);
    wait(300).await;
    engine.private_session(false);
    wait(300).await;
    // Waits for what is on its way.
    tokio::task::spawn_blocking(move || drop(engine)).await.unwrap();
    sink
}

#[tokio::test(flavor = "multi_thread")]
async fn the_player_does_not_tell_twice_of_a_song_that_went_on_after_an_update() {
    let sink = Script::new([]);
    let engine = start(Uri::track("one"), setup(&sink));
    wait(LONG_ENOUGH).await;
    let session = engine.session().unwrap();
    assert!(session.told);
    tokio::task::spawn_blocking(move || drop(engine)).await.unwrap();
    assert_eq!(sink.calls(), ALL);

    let goes_on = |told| {
        let (sink, session) = (Script::new([]), Session { told, ..session.clone() });
        async move {
            let engine = silent(Uri::track("one"), setup(&sink));
            engine.resume(session);
            wait(LONG_ENOUGH).await;
            engine.command(Command::Next);
            wait(300).await;
            next_calls(&sink, if told { 0 } else { ALL.len() }).await
        }
    };
    let (told, untold) = tokio::join!(goes_on(true), goes_on(false));
    assert!(told.is_empty());
    assert_eq!(untold, ALL, "nobody has told of it");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_player_holds_back_during_a_private_session_what_waited_from_before() {
    let sink = Script::new([Sent::Later { rest_ms: 0 }]);
    let engine = start(Uri::track("one"), setup(&sink));
    wait(LONG_ENOUGH).await;
    engine.command(Command::Next);
    assert_eq!(next_calls(&sink, 1).await, ["events"], "no network");
    engine.private_session(true);
    wait(300).await;
    assert!(sink.calls().is_empty());
    engine.private_session(false);
    assert_eq!(next_calls(&sink, ALL.len()).await, ALL);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_player_tells_what_was_heard() {
    let sink = heard(Uri::track("one"), |_| {}, |_| {}).await;
    assert_eq!(sink.calls(), ALL);
    let plays = sink.plays.lock().unwrap();
    let play = &plays[0];
    assert_eq!((&*play.track_uri, &*play.context_uri), ("spotify:track:one", "spotify:album:a"));
    assert_eq!((play.reason_start, play.reason_end), ("playbtn", "fwdbtn"));
    assert!((3_000..=6_000).contains(&play.ms_played), "{}", play.ms_played);
    assert!(play.start_position_ms < 1_500, "{}", play.start_position_ms);
    let way = play.end_position_ms - play.start_position_ms;
    assert!(way.abs_diff(play.ms_played) < 300, "from {} over {way}, {}", play.start_position_ms, play.ms_played);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_player_keeps_a_private_session_to_itself() {
    let (from_start, turned_on) = tokio::join!(
        heard(Uri::track("one"), |s| s.private = true, |_| {}),
        heard(Uri::track("one"), |_| {}, |e| e.private_session(true)),
    );
    assert!(from_start.calls().is_empty() && turned_on.calls().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_player_follows_the_setting_and_leaves_files_out() {
    let (shy, asked, file) = tokio::join!(
        heard(Uri::track("one"), |s| s.share = false, |_| {}),
        heard(Uri::track("one"), |_| {}, |e| e.share_activity(false)),
        heard(Uri::parse("spotify:local:Artist:Album:Song:6").unwrap(), |_| {}, |_| {}),
    );
    assert_eq!((shy.calls(), asked.calls()), (vec!["events", "history"], vec!["events", "history"]));
    assert!(file.calls().is_empty());
}

/// So many songs of 8 s. Each lies over the one before for 2 s, and `at` says from where on in both, in milliseconds.
#[derive(Clone, Copy)]
struct Mix {
    songs: usize,
    at: [i32; 2],
}

/// From the first second of a song and from the fifth of the one before it.
const USUAL: [i32; 2] = [5000, 1000];

impl Source for Mix {
    fn resolve(&self, _: Uri) -> Answer<Songs> {
        let songs: Vec<_> = ["one", "two", "three"][..self.songs]
            .iter()
            .enumerate()
            .map(|(i, id)| (Uri::track(id), Some(format!("u{i}").into())))
            .collect();
        let [start_a_ms, start_b_ms] = self.at;
        let pairs = songs.windows(2).map(|w| {
            let (a, b) = (w[0].0.clone(), w[1].0.clone());
            let overlap = TransitionOverlap {
                track_a_uri: a.as_str().into(),
                track_b_uri: b.as_str().into(),
                start_a_ms,
                start_b_ms,
                duration_ms: 2000,
                speed_b: Some(1.02),
                is_beatmatched: true,
                ..TransitionOverlap::default()
            };
            ((a, b), TransitionRecipe { overlap: Some(overlap), ..TransitionRecipe::default() })
        });
        let transitions = pairs.collect();
        Box::pin(async { Some(Songs { songs, mixed: true, transitions, ..Songs::default() }) })
    }
    fn page(&self, _: Arc<str>) -> Answer<Songs> {
        Box::pin(async { None })
    }
    fn similar(&self, _: Uri, _: Vec<Uri>) -> Answer<Vec<Uri>> {
        Box::pin(async { None })
    }
    fn names(&self, _: Vec<Uri>) -> Answer<Vec<PlaylistItemContent>> {
        Box::pin(async { None })
    }
}

struct Quiet;

impl Shelf for Quiet {
    fn open(
        &self,
        _: &Uri,
        _: gravify_audio::stream::Notify,
        _: Option<&gravify_api::Offer>,
    ) -> Option<gravify_audio::stream::Later<ShelfOpen>> {
        let song = common::wav(44_100, &vec![0; 44_100 * 2 * 8]);
        Some(Box::pin(async { ShelfOpen::Found(gravify_audio::Reader::memory(song).into()) }))
    }
}

fn mix(songs: usize, at: [i32; 2], sink: &Arc<Script>) -> Engine {
    let tokio = tokio::runtime::Handle::current();
    let handle = tokio.clone();
    let deck = move |waker: Waker| {
        let output = |feed| (gravify_audio::Silent::start(feed), None);
        let wake = move || waker.wake();
        OwnDeck::new(vec![Arc::new(Quiet)], handle, 1.0, gravify_audio::Silent::RATE, output, wake).unwrap()
    };
    let engine =
        Engine::start_with_plays(Arc::new(Mix { songs, at }), tokio, deck, None, Some(setup(sink)), |_| {}).unwrap();
    engine.command(Command::PlayContext { uri: Uri::playlist("p"), start: None, shuffle: Some(Shuffle::Off) });
    engine
}

/// Song, seconds heard, and where in it that began and ended.
type Told = (String, f64, f64, f64);

fn told(plays: &[PlayEvent]) -> Vec<Told> {
    let s = |ms: u64| ms as f64 / 1000.0;
    let song = |p: &PlayEvent| p.track_uri.trim_start_matches("spotify:track:").to_owned();
    plays.iter().map(|p| (song(p), s(p.ms_played), s(p.start_position_ms), s(p.end_position_ms))).collect()
}

/// `want` is what a PC without any delay would tell. A busy one notices later that a song came or went. Then the time
/// that was heard has to change by as much as the places did, and by up to `spare` more.
fn same(what: &str, got: &[Told], want: &[(&str, f64, f64, f64)], spare: f64) {
    let late = |got: f64, want: f64| (-0.45..2.0).contains(&(got - want));
    let fits = |(g, w): (&Told, &(&str, f64, f64, f64))| {
        let odd = (g.1 - w.1) - ((g.3 - g.2) - (w.3 - w.2));
        g.0 == w.0 && late(g.2, w.2) && late(g.3, w.3) && (-0.3..0.3 + spare).contains(&odd)
    };
    assert!(got.len() == want.len() && got.iter().zip(want).all(fits), "{what}: {got:?}, not {want:?}");
}

/// Each song of a mix counts for the time from where it came in to where the next one did.
#[tokio::test(flavor = "multi_thread")]
async fn songs_of_a_mix_are_told_with_the_time_they_were_shown() {
    let sink = Script::new([]);
    let engine = mix(2, USUAL, &sink);
    assert_eq!(next_calls(&sink, 3).await, ALL);
    // The second one has 7 s left, a little less at the tempo of the first.
    let mut calls = Vec::new();
    for _ in 0..3 {
        calls.extend(next_calls(&sink, 3 - calls.len()).await);
        if calls.len() >= 3 {
            break;
        }
    }
    assert_eq!(calls, ALL);
    tokio::task::spawn_blocking(move || drop(engine)).await.unwrap();
    let plays = sink.plays.lock().unwrap();
    let reasons: Vec<_> = plays.iter().map(|p| (&*p.track_uri, p.reason_start, p.reason_end)).collect();
    let songs = [("spotify:track:one", "playbtn", "trackdone"), ("spotify:track:two", "trackdone", "trackdone")];
    assert_eq!(reasons, songs);
    same("mix", &told(&plays), &[("one", 5.0, 0.0, 5.0), ("two", 7.0, 1.0, 8.0)], 0.0);
}

/// What somebody does while two songs are heard, `after` milliseconds from when the second one came in: what is told until
/// `seconds` later. A song counts from its fourth second on, so none may be near that at the end.
async fn in_the_middle(at: [i32; 2], after: u64, command: Command, seconds: u64) -> Vec<Told> {
    let sink = Script::new([]);
    let engine = mix(3, at, &sink);
    // The first one is told when the second one comes in.
    assert_eq!(next_calls(&sink, 3).await, ALL);
    wait(after).await;
    engine.command(command);
    wait(seconds * 1000).await;
    engine.command(Command::Pause);
    wait(300).await;
    tokio::task::spawn_blocking(move || drop(engine)).await.unwrap();
    let plays = sink.plays.lock().unwrap();
    told(&plays)
}

/// Each song is told at most once for each time it was started, with the time that it was really heard.
#[tokio::test(flavor = "multi_thread")]
async fn a_command_in_the_middle_of_two_songs_never_counts_one_twice() {
    let shuffled = |at, seconds| in_the_middle(at, 700, Command::SetShuffle(Shuffle::On), seconds);
    let (next, previous, back, ahead, early, late, enough, queue) = tokio::join!(
        in_the_middle(USUAL, 1700, Command::Next, 6),
        // After its third second a song only starts again.
        in_the_middle(USUAL, 700, Command::Previous, 7),
        // A jump back that is shorter than the time between two looks at the player is not noticed.
        in_the_middle(USUAL, 1700, Command::SeekTo(1000), 6),
        in_the_middle(USUAL, 1700, Command::SeekTo(7000), 7),
        // Three comes next in this order as well, with its transition. Two is heard from where it comes in to where
        // three does: for 2.5 s when it is left early, for 3 s when it comes in late, and once for more than half.
        shuffled([4500, 2000], 10),
        shuffled([6000, 3000], 10),
        shuffled([6000, 500], 8),
        in_the_middle(USUAL, 1700, Command::AddToQueue([Uri::track("queued")].into()), 11),
    );
    let one = ("one", 5.0, 0.0, 5.0);
    // Two was heard for less than half of it.
    same("next", &next, &[one, ("three", 6.0, 0.0, 6.0)], 0.0);
    // Started again it is another time.
    same("previous", &previous, &[one, one], 0.0);
    // Then two goes on to the start of three. How long it was heard before depends on when the command arrives.
    same("back", &back, &[one, ("two", 5.7, 1.0, 5.0)], 1.5);
    same("ahead", &ahead, &[one, ("three", 6.0, 0.0, 6.0)], 0.0);
    let until = |s: f64| ("one", s, 0.0, s);
    same("left early", &early, &[until(4.5), ("three", 6.0, 2.0, 8.0)], 0.0);
    same("entered late", &late, &[until(6.0), ("three", 5.0, 3.0, 8.0)], 0.0);
    same("long enough", &enough, &[until(6.0), ("two", 5.5, 0.5, 6.0)], 0.0);
    same("queue", &queue, &[one, ("two", 7.0, 1.0, 8.0), ("queued", 5.7, 0.0, 5.7)], 0.0);
}
