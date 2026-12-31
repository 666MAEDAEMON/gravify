//! Notices which songs are really heard on this device and tells Spotify about them, once each.
//! Rules and evidence: `docs/spec/plays.md`.

use crate::connect::publish::provider;
use gravify_api::plays::{random_id, EventAnswer, EventContext, Parts, PlayEvent};
use gravify_api::{ApiError, SpotifyClient};
use gravify_model::{Uri, UriKind};
use gravify_state::{QueueSource, Repeat, Shuffle};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard};

/// So long a song has to be heard, or half of it.
const LONG_ENOUGH_MS: u64 = 30_000;
/// And never less than this.
const AT_LEAST_MS: u64 = 1_000;
/// Time that the position cannot prove, after the last look at the player or around a jump. Looks come every second.
const UNPROVEN_MS: u64 = 2_000;
/// The position jumped when it is so far from where it should be.
const JUMP_BACK_MS: u64 = 500;
const JUMP_AHEAD_MS: u64 = 3_000;
/// Plays that wait for the network.
const WAITING: usize = 32;
/// A play that got no clear answer so often is given up.
const TRIES: u8 = 5;
/// The friend activity says "now". Later than this it would be wrong.
const PRESENCE_FRESH_MS: u64 = 60_000;
/// After 403, 429 without a time, and when the event service asks for it.
const REST_MS: u64 = 30_000;

/// Whether so much of a song counts as having heard it.
pub fn qualifies(played_ms: u64, duration_ms: u64) -> bool {
    played_ms >= LONG_ENOUGH_MS || (duration_ms > 0 && played_ms >= AT_LEAST_MS && played_ms * 2 >= duration_ms)
}

/// Our own player at one moment.
#[derive(Clone)]
pub struct Moment<'a> {
    pub track: Option<&'a Uri>,
    pub uid: &'a str,
    /// Counters of the deck: songs started, and how often it ran out of songs.
    pub starts: u64,
    pub ends: u64,
    pub context: Option<&'a Uri>,
    pub context_index: u32,
    pub source: QueueSource,
    /// It can be heard: not paused, nothing loads.
    pub audible: bool,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub speed: f32,
    pub shuffle: Shuffle,
    pub repeat: Repeat,
    pub reason_start: &'static str,
    /// Why the song before was left.
    pub reason_end: &'static str,
    pub session_id: &'a str,
    /// The one that Connect tells, 32 hex digits.
    pub playback_id: Option<&'a str>,
    /// Another device plays.
    pub elsewhere: bool,
    pub mono_ms: u64,
    pub wall_ms: u64,
}

/// A play without jumps, pauses or changes of the speed. The clock and the position both have to agree to it.
#[derive(Clone, Copy)]
struct Stretch {
    from_ms: u64,
    elapsed_ms: u64,
}

impl Stretch {
    fn played(&self, position_ms: u64, speed: f64) -> u64 {
        self.elapsed_ms.min((position_ms.saturating_sub(self.from_ms) as f64 / speed).round() as u64)
    }
}

struct Current {
    track: Uri,
    uid: String,
    starts: u64,
    ends: u64,
    event: PlayEvent,
    duration_ms: u64,
    /// What came before the stretch.
    before_ms: u64,
    before_nominal: f64,
    before_jump_ms: u64,
    stretch: Option<Stretch>,
    position_ms: u64,
    /// When that was.
    looked_ms: u64,
    speed: f64,
    heard: bool,
    /// It counts already, or must not count any more.
    settled: bool,
}

impl Current {
    fn is(&self, m: &Moment) -> bool {
        // A song that ran out and is left standing is over, although nothing followed it.
        let over = self.ends != m.ends && !m.audible;
        m.track == Some(&self.track) && self.uid == m.uid && self.starts == m.starts && !over
    }

    fn played(&self) -> u64 {
        self.before_ms + self.stretch.map_or(0, |s| s.played(self.position_ms, self.speed))
    }

    fn close(&mut self) {
        let Some(stretch) = self.stretch.take() else { return };
        let played = stretch.played(self.position_ms, self.speed);
        self.before_ms += played;
        self.before_nominal += played as f64 * self.speed;
    }

    fn jump(&mut self) {
        self.close();
        self.before_jump_ms = self.before_ms;
    }

    fn follow(&mut self, m: &Moment) {
        let elapsed = m.mono_ms.saturating_sub(self.looked_ms);
        let speed = f64::from(m.speed);
        let speed = if speed.is_finite() && speed > 0.0 { speed } else { 1.0 };
        let expected = self.stretch.map_or(0.0, |_| elapsed as f64 * self.speed) as u64;
        let jumped = m.position_ms + JUMP_BACK_MS < self.position_ms
            || m.position_ms > self.position_ms + expected + JUMP_AHEAD_MS;
        let was_audible = self.stretch.is_some();
        if self.heard && jumped {
            self.guess(elapsed);
            self.jump();
        } else if let Some(stretch) = &mut self.stretch {
            stretch.elapsed_ms += elapsed;
        }
        if was_audible || m.audible {
            // A pause does not belong to it.
            (self.event.ended_ms, self.event.ended_mono_ms) = (m.wall_ms, m.mono_ms);
        }
        self.position_ms = m.position_ms;
        if was_audible && (!m.audible || speed != self.speed) {
            self.close();
        }
        self.speed = speed;
        self.looked_ms = m.mono_ms;
        if m.audible {
            if !self.heard {
                self.heard = true;
                (self.event.start_position_ms, self.event.playback_speed) = (m.position_ms, speed);
                (self.event.started_ms, self.event.started_mono_ms) = (m.wall_ms, m.mono_ms);
            }
            self.stretch.get_or_insert(Stretch { from_ms: m.position_ms, elapsed_ms: 0 });
        }
        if m.duration_ms > 0 {
            self.duration_ms = m.duration_ms;
        }
        self.event.shuffle = m.shuffle != Shuffle::Off;
        self.event.repeating_track = m.repeat == Repeat::Track;
        self.event.repeating_context = m.repeat != Repeat::Off;
    }

    /// Time since the last look, of which only the clock tells.
    fn guess(&mut self, elapsed: u64) -> u64 {
        let Some(stretch) = &mut self.stretch else { return 0 };
        let mut more = elapsed.min(UNPROVEN_MS);
        if self.duration_ms > 0 {
            more = more.min((self.duration_ms.saturating_sub(self.position_ms) as f64 / self.speed) as u64);
        }
        stretch.elapsed_ms += more;
        self.position_ms += (more as f64 * self.speed).round() as u64;
        more
    }
}

/// Follows our own player and says when a song that counts was left. It has no clock and sends nothing.
#[derive(Default)]
pub struct Tracker {
    private: bool,
    current: Option<Current>,
    /// Two plays never share an id.
    told: Option<[u8; 16]>,
    /// The program before this one has told of the song that goes on.
    told_before: Option<Uri>,
    pub too_short: u64,
}

impl Tracker {
    pub fn new(private: bool) -> Self {
        Self { private, ..Self::default() }
    }

    /// A song that is on when this changes is forgotten: what was heard of it before stays untold, and the rest counts
    /// for itself.
    pub fn set_private(&mut self, on: bool) {
        if std::mem::replace(&mut self.private, on) != on {
            self.current = None;
        }
    }

    /// Another program goes on with the song in a moment. Answers whether this one tells of it. What is too short until
    /// now stays untold here, because the other one counts anew.
    pub fn hand_on(&mut self) -> bool {
        let Some(c) = &mut self.current else { return false };
        let counts = !c.settled && qualifies(c.played(), c.duration_ms);
        let told = counts || c.settled;
        c.settled |= !counts;
        told
    }

    /// The program before this one has told of the song that goes on here.
    pub fn told_before(&mut self, song: Uri) {
        self.told_before = Some(song);
    }

    pub fn observe(&mut self, m: &Moment) -> Option<PlayEvent> {
        if self.private {
            return None;
        }
        if m.elsewhere {
            return self.leave("remote", m.mono_ms);
        }
        if let Some(current) = self.current.as_mut().filter(|c| c.is(m)) {
            current.follow(m);
            return None;
        }
        let done = self.leave(m.reason_end, m.mono_ms);
        let track = m.track.filter(|u| matches!(u.kind(), UriKind::Track | UriKind::Episode))?;
        let context = m.context.filter(|c| c.kind() != UriKind::Local).unwrap_or(track);
        let event = PlayEvent {
            track_uri: track.as_str().into(),
            context_uri: context.as_str().into(),
            context_index: m.context_index,
            provider: provider(m.source),
            reason_start: m.reason_start,
            playback_id: m.playback_id.and_then(read_hex).filter(|id| self.told != Some(*id)).unwrap_or_else(random_id),
            stream_id: random_id(),
            player_session_id: m.session_id.into(),
            ..PlayEvent::default()
        };
        // It may be set anew before it can be heard, so the note stays until then.
        self.told_before = self.told_before.take().filter(|song| song == track);
        let mut current = Current {
            track: track.clone(),
            uid: m.uid.into(),
            starts: m.starts,
            ends: m.ends,
            event,
            duration_ms: 0,
            before_ms: 0,
            before_nominal: 0.0,
            before_jump_ms: 0,
            stretch: None,
            position_ms: m.position_ms,
            looked_ms: m.mono_ms,
            speed: 1.0,
            heard: false,
            settled: self.told_before.as_ref() == Some(track),
        };
        current.follow(m);
        self.current = Some(current);
        done
    }

    /// The song is left. Whoever calls it again gets nothing.
    pub fn leave(&mut self, reason: &'static str, mono_ms: u64) -> Option<PlayEvent> {
        let mut c = self.current.take()?;
        if c.heard {
            self.told_before = None;
        }
        if c.settled {
            return None;
        }
        let more = c.guess(mono_ms.saturating_sub(c.looked_ms));
        c.close();
        if !qualifies(c.played(), c.duration_ms) {
            self.too_short += u64::from(c.heard);
            return None;
        }
        self.told = Some(c.event.playback_id);
        let ended_mono_ms = c.event.ended_mono_ms + more;
        Some(PlayEvent {
            reason_end: reason,
            end_position_ms: c.position_ms,
            ms_played: c.before_ms,
            ms_played_nominal: c.before_nominal.round() as u64,
            ms_played_post_seek: c.before_ms - c.before_jump_ms,
            ended_ms: c.event.ended_ms + more,
            ended_mono_ms,
            paused_ms: mono_ms.saturating_sub(ended_mono_ms),
            ..c.event
        })
    }
}

fn read_hex(text: &str) -> Option<[u8; 16]> {
    let mut out = [0u8; 16];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(text.get(i * 2..i * 2 + 2)?, 16).ok()?;
    }
    (text.len() == 32).then_some(out)
}

/// What became of a request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sent<T = ()> {
    Ok(T),
    /// Spotify did not take it, and it may be sent again.
    Later {
        rest_ms: u64,
    },
    /// The answer got lost or was an error of the server: it may have arrived.
    Unsure,
    Refused {
        status: u16,
    },
}

impl<T> From<Result<T, ApiError>> for Sent<T> {
    fn from(answer: Result<T, ApiError>) -> Self {
        match answer {
            Ok(value) => Self::Ok(value),
            Err(ApiError::RateLimited { retry_after }) => {
                Self::Later { rest_ms: retry_after.map_or(0, |d| d.as_millis() as u64).max(REST_MS) }
            }
            // No bytes left this computer, or nobody was signed in.
            Err(
                ApiError::Offline(_)
                | ApiError::Unauthorized
                | ApiError::MissingSession
                | ApiError::SessionRevoked
                | ApiError::SessionLock(_)
                | ApiError::SessionStorage(_),
            ) => Self::Later { rest_ms: 0 },
            Err(ApiError::Network(_)) => Self::Unsure,
            Err(ApiError::HttpStatus { status, .. }) if status >= 500 || status == 408 => Self::Unsure,
            Err(ApiError::HttpStatus { status, .. }) => Self::Refused { status },
            Err(ApiError::Forbidden { .. }) => Self::Refused { status: 403 },
            Err(_) => Self::Refused { status: 0 },
        }
    }
}

pub type Sending<'a, T = ()> = Pin<Box<dyn Future<Output = Sent<T>> + Send + 'a>>;

/// Where plays are told.
pub trait Sink: Send + Sync + 'static {
    fn events<'a>(&'a self, play: &'a PlayEvent, from: &'a EventContext, parts: Parts) -> Sending<'a, EventAnswer>;
    fn history<'a>(&'a self, play: &'a PlayEvent) -> Sending<'a>;
    fn presence<'a>(&'a self, username: &'a str, play: &'a PlayEvent) -> Sending<'a>;
    fn username(&self) -> Pin<Box<dyn Future<Output = Option<String>> + Send + '_>>;
}

impl Sink for SpotifyClient {
    fn events<'a>(&'a self, play: &'a PlayEvent, from: &'a EventContext, parts: Parts) -> Sending<'a, EventAnswer> {
        Box::pin(async move { self.publish_play_events(play, from, parts).await.into() })
    }
    fn history<'a>(&'a self, play: &'a PlayEvent) -> Sending<'a> {
        Box::pin(async move { self.record_play_history(&play.track_uri, play.ended_ms).await.into() })
    }
    fn presence<'a>(&'a self, username: &'a str, play: &'a PlayEvent) -> Sending<'a> {
        Box::pin(async move {
            self.publish_presence(username, &play.track_uri, &play.context_uri, play.context_index).await.into()
        })
    }
    fn username(&self) -> Pin<Box<dyn Future<Output = Option<String>> + Send + '_>> {
        Box::pin(async move { self.account_profile().await.ok().map(|p| p.username.to_string()) })
    }
}

/// What happened so far, in numbers only. Kept over restarts, so that it can be looked up without a console.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Counts {
    /// Songs that were heard long enough, and those that were not.
    pub plays: u64,
    pub too_short: u64,
    pub events_ok: u64,
    /// The request went well, but Spotify did not take the event. The reason is the one of the last time.
    pub events_rejected: u64,
    pub reject_reason: u64,
    pub history_ok: u64,
    pub presence_ok: u64,
    /// Requests that Spotify refused, and with what the last time.
    pub refused: u64,
    pub refused_status: u16,
    /// Requests that did not arrive, and those that got no clear answer.
    pub later: u64,
    pub unsure: u64,
    pub given_up: u64,
}

/// What the event service needs to know again after a restart.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    installation_id: String,
    /// The last number that was given out.
    sequence_number: u64,
    monotonic_clock_id: u64,
    counts: Counts,
}

impl Kept {
    fn open(file: Option<&Path>) -> Self {
        let read = file.and_then(|f| serde_json::from_slice(&std::fs::read(f).ok()?).ok());
        let mut kept: Self = read.unwrap_or_default();
        if read_hex(&kept.installation_id).is_none() {
            kept.installation_id = random_id().iter().map(|b| format!("{b:02x}")).collect();
            kept.sequence_number = 0;
        }
        // The clock starts over with the program.
        kept.monotonic_clock_id += 1;
        kept
    }

    fn save(&self, file: Option<&Path>) {
        let Some((file, text)) = file.zip(serde_json::to_vec(self).ok()) else { return };
        let new = file.with_extension("new");
        let _ = std::fs::write(&new, text).and_then(|()| std::fs::rename(&new, file));
    }
}

struct Waiting {
    play: PlayEvent,
    left_at: u64,
    /// Given out once, before the first attempt.
    number: Option<u64>,
    /// Those that Spotify does not have yet.
    events: Parts,
    /// It did not want one of them.
    lost: bool,
    history: bool,
    presence: bool,
    tries: u8,
}

struct Inner {
    kept: Kept,
    username: Option<String>,
    waiting: VecDeque<Waiting>,
    rest_until: u64,
    busy: bool,
    private: bool,
    share: bool,
}

/// Sends plays, one after the other. It never tries again by itself: only the next play or a new connection does.
#[derive(Clone)]
pub struct Sender {
    sink: Arc<dyn Sink>,
    file: Option<Arc<PathBuf>>,
    device_id: Arc<str>,
    app_session_id: [u8; 16],
    log: bool,
    inner: Arc<Mutex<Inner>>,
}

/// `share`: whether the account shows its listening activity to all followers.
pub struct Setup {
    pub sink: Arc<dyn Sink>,
    /// `None` keeps nothing.
    pub folder: Option<PathBuf>,
    pub username: Option<String>,
    pub device_id: String,
    pub private: bool,
    pub share: bool,
}

impl Sender {
    pub fn new(setup: Setup) -> Self {
        let file = setup.folder.map(|f| Arc::new(f.join("play_events.json")));
        if let Some(folder) = file.as_ref().and_then(|f| f.parent()) {
            let _ = std::fs::create_dir_all(folder);
        }
        let kept = Kept::open(file.as_ref().map(|f| f.as_path()));
        kept.save(file.as_ref().map(|f| f.as_path()));
        let inner = Inner {
            kept,
            username: setup.username.filter(|u| !u.is_empty()),
            waiting: VecDeque::new(),
            rest_until: 0,
            busy: false,
            private: setup.private,
            share: setup.share,
        };
        Self {
            sink: setup.sink,
            file,
            device_id: setup.device_id.into(),
            app_session_id: random_id(),
            log: std::env::var_os("GRAVIFY_PLAYS_LOG").is_some_and(|v| v == "1"),
            inner: Arc::new(Mutex::new(inner)),
        }
    }

    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn counts(&self) -> Counts {
        self.inner().kept.counts
    }

    pub fn waiting(&self) -> usize {
        self.inner().waiting.len()
    }

    /// During a private session nothing goes out, not even what was heard before it.
    pub fn set_private(&self, on: bool) {
        self.inner().private = on;
    }

    pub fn set_share(&self, on: bool) {
        self.inner().share = on;
    }

    pub fn add(&self, play: PlayEvent, too_short: u64, now: u64) {
        self.say(|| {
            let (ms, from, to) = (play.ms_played, play.start_position_ms, play.end_position_ms);
            format!("heard {ms} ms, {from} to {to}, {} to {}", play.reason_start, play.reason_end)
        });
        let mut inner = self.inner();
        inner.kept.counts.plays += 1;
        inner.kept.counts.too_short += too_short;
        if inner.waiting.len() == WAITING {
            inner.waiting.pop_front();
            inner.kept.counts.given_up += 1;
        }
        let presence = inner.share;
        inner.waiting.push_back(Waiting {
            play,
            left_at: now,
            number: None,
            events: [true; 2],
            lost: false,
            history: true,
            presence,
            tries: 0,
        });
    }

    /// Goes through what waits, until Spotify or the network does not want any more.
    pub async fn flush(&self, now: u64) {
        {
            let mut inner = self.inner();
            if inner.busy || inner.private || inner.waiting.is_empty() || now < inner.rest_until {
                return;
            }
            inner.busy = true;
        }
        let username = self.username().await;
        while let Some(username) = &username {
            let next = {
                let mut inner = self.inner();
                if inner.private || now < inner.rest_until {
                    break;
                }
                // Under the same lock, so that whoever adds a play now also gets to send it.
                inner.busy = !inner.waiting.is_empty();
                inner.waiting.pop_front()
            };
            let Some(mut next) = next else { return self.settle() };
            let done = self.send(&mut next, username, now).await;
            let mut inner = self.inner();
            if done {
                continue;
            }
            if next.tries < TRIES {
                inner.waiting.push_front(next);
            } else {
                inner.kept.counts.given_up += 1;
            }
            break;
        }
        self.inner().busy = false;
        self.settle();
    }

    fn settle(&self) {
        let inner = self.inner();
        inner.kept.save(self.file.as_ref().map(|f| f.as_path()));
        let (counts, waiting, private, share) = (inner.kept.counts, inner.waiting.len(), inner.private, inner.share);
        drop(inner);
        self.say(|| format!("waiting {waiting}, private {private}, share {share}, {counts:?}"));
    }

    async fn username(&self) -> Option<String> {
        let known = self.inner().username.clone();
        if known.is_some() {
            return known;
        }
        let found = self.sink.username().await.filter(|u| !u.is_empty());
        self.inner().username.clone_from(&found);
        found
    }

    /// The answer is false when it has to wait. What was done is not done again.
    async fn send(&self, w: &mut Waiting, username: &str, now: u64) -> bool {
        if w.events != [false; 2] {
            let from = {
                let mut inner = self.inner();
                let number = *w.number.get_or_insert_with(|| {
                    inner.kept.sequence_number += 1;
                    inner.kept.sequence_number
                });
                inner.kept.save(self.file.as_ref().map(|f| f.as_path()));
                EventContext {
                    username: username.into(),
                    device_id: self.device_id.to_string(),
                    installation_id: read_hex(&inner.kept.installation_id).unwrap_or_default(),
                    app_session_id: self.app_session_id,
                    sequence_number: number,
                    monotonic_clock_id: inner.kept.monotonic_clock_id,
                }
            };
            let sent = self.sink.events(&w.play, &from, w.events).await;
            self.note("events", &sent, now);
            match sent {
                Sent::Ok(answer) => {
                    let mut inner = self.inner();
                    if answer.backoff {
                        inner.rest_until = now + REST_MS;
                    }
                    if let Some(last) = answer.rejected.last() {
                        inner.kept.counts.events_rejected += answer.rejected.len() as u64;
                        inner.kept.counts.reject_reason = last.reason;
                    }
                    w.lost |= answer.rejected.iter().any(|r| !r.transient);
                    // Only what was not taken goes out again.
                    let again = |i| answer.rejected.iter().any(|r| r.index == i && r.transient);
                    w.events = [again(0), again(1)];
                    if w.events != [false; 2] {
                        w.tries += 1;
                        return false;
                    }
                    inner.kept.counts.events_ok += u64::from(!w.lost);
                }
                Sent::Later { .. } => return false,
                // The number tells Spotify that it is the same event.
                Sent::Unsure => {
                    w.tries += 1;
                    return false;
                }
                Sent::Refused { .. } => w.events = [false; 2],
            }
        }
        // Nothing in this request tells a second one from a second play, so a doubtful one is not sent again.
        if w.history {
            if self.inner().private {
                return false;
            }
            let sent = self.sink.history(&w.play).await;
            self.note("history", &sent, now);
            if matches!(sent, Sent::Later { .. }) {
                return false;
            }
            self.inner().kept.counts.history_ok += u64::from(sent == Sent::Ok(()));
            w.history = false;
        }
        let presence = {
            let inner = self.inner();
            w.presence && inner.share && !inner.private && now.saturating_sub(w.left_at) < PRESENCE_FRESH_MS
        };
        if presence {
            let sent = self.sink.presence(username, &w.play).await;
            self.note("presence", &sent, now);
            self.inner().kept.counts.presence_ok += u64::from(sent == Sent::Ok(()));
        }
        true
    }

    fn note<T>(&self, what: &str, sent: &Sent<T>, now: u64) {
        let mut inner = self.inner();
        let answer = match sent {
            Sent::Ok(_) => "ok".into(),
            Sent::Later { rest_ms } => {
                inner.kept.counts.later += 1;
                inner.rest_until = inner.rest_until.max(now + rest_ms);
                "later".into()
            }
            Sent::Unsure => {
                inner.kept.counts.unsure += 1;
                "unsure".into()
            }
            Sent::Refused { status } => {
                inner.kept.counts.refused += 1;
                inner.kept.counts.refused_status = *status;
                if *status == 403 {
                    inner.rest_until = now + REST_MS;
                }
                format!("refused {status}")
            }
        };
        drop(inner);
        self.say(|| format!("{what}: {answer}"));
    }

    /// With `GRAVIFY_PLAYS_LOG=1`. Counts and states only, never what was heard or by whom.
    fn say(&self, text: impl FnOnce() -> String) {
        if self.log {
            eprintln!("[plays] {}", text());
        }
    }
}
