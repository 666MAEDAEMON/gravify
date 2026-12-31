//! Tells Spotify about songs that were heard here: stream events, the list behind Recents, the friend activity.
//! Which fields are sent, where each comes from and what is not confirmed: `docs/spec/plays.md`.

use crate::client::{ensure_http_ok, SpotifyClient};
use crate::error::ApiError;
use crate::session::SPOTIFY_CLIENT_ID;
use crate::transport::live::DEFAULT_DESKTOP_VERSION;
use crate::transport::{HttpMethod, TransportRequest};
use crate::wire::{
    decode_fields, first_varint, write_bytes_field, write_fixed64_field, write_string_field, write_varint_field,
};
use ring::digest::{digest, SHA1_FOR_LEGACY_USE_ONLY};
use ring::rand::{SecureRandom, SystemRandom};

/// How the event sender of the official client names itself.
const EVENT_SENDER: &str =
    "0.9.4-rl-essopt-loginsend-onlinesend-bcdsend-heartbeat300.0s/30.0s-modern-payload125kB-batch100";
const PLAY_HISTORY: &str = "spotify:list:play-history:v1";

/// One stay with a song or an episode on this device.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlayEvent {
    pub track_uri: String,
    pub context_uri: String,
    pub context_index: u32,
    pub provider: &'static str,
    pub reason_start: &'static str,
    pub reason_end: &'static str,
    pub start_position_ms: u64,
    pub end_position_ms: u64,
    /// Time in which it was heard, without pauses.
    pub ms_played: u64,
    /// The same at normal speed.
    pub ms_played_nominal: u64,
    pub ms_played_post_seek: u64,
    pub playback_speed: f64,
    /// Unix time.
    pub started_ms: u64,
    pub ended_ms: u64,
    /// How long it stood paused before it was left.
    pub paused_ms: u64,
    /// Time since the program started.
    pub started_mono_ms: u64,
    pub ended_mono_ms: u64,
    pub shuffle: bool,
    pub repeating_track: bool,
    pub repeating_context: bool,
    pub playback_id: [u8; 16],
    pub stream_id: [u8; 16],
    pub player_session_id: String,
}

/// Who sends events.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventContext {
    pub username: String,
    pub device_id: String,
    /// Random, made once and kept.
    pub installation_id: [u8; 16],
    /// Random, new at every start.
    pub app_session_id: [u8; 16],
    /// The number of this event among all of its name from this installation, starting with 1. Whoever sends an event
    /// again keeps its number: that is how Spotify can tell it from a new one.
    pub sequence_number: u64,
    /// A new one whenever the monotonic clock starts over.
    pub monotonic_clock_id: u64,
}

/// An event that Spotify did not take although the request went well.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EventRejection {
    /// Its place in [`Parts`].
    pub index: usize,
    /// It may be sent again.
    pub transient: bool,
    pub reason: u64,
}

/// Which of the two events of a play to send: `RawCoreStreamSegment`, `RawCoreStream`.
pub type Parts = [bool; 2];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EventAnswer {
    pub rejected: Vec<EventRejection>,
    /// Spotify wants a rest.
    pub backoff: bool,
}

pub fn random_id() -> [u8; 16] {
    let mut id = [0; 16];
    SystemRandom::new().fill(&mut id).expect("system RNG");
    id
}

/// A message under construction. Empty texts are left out: they would say nothing.
#[derive(Default)]
struct Message(Vec<u8>);

impl Message {
    fn text(mut self, field: u32, value: &str) -> Self {
        if !value.is_empty() {
            write_string_field(&mut self.0, field, value);
        }
        self
    }
    fn bytes(mut self, field: u32, value: &[u8]) -> Self {
        write_bytes_field(&mut self.0, field, value);
        self
    }
    fn number(mut self, field: u32, value: u64) -> Self {
        write_varint_field(&mut self.0, field, value);
        self
    }
    fn flag(self, field: u32, value: bool) -> Self {
        self.number(field, value.into())
    }
    fn message(self, field: u32, value: Self) -> Self {
        self.bytes(field, &value.0)
    }
}

/// `RawCoreStreamSegment`: how a stretch of the stream was heard. gravify sends one for the whole stay.
fn segment(e: &PlayEvent) -> Message {
    let mut m = Message::default()
        .bytes(1, &e.playback_id)
        .number(2, e.start_position_ms)
        .number(3, e.end_position_ms)
        .number(4, e.ms_played)
        .text(5, e.reason_start)
        .text(6, e.reason_end);
    write_fixed64_field(&mut m.0, 7, e.playback_speed.to_bits());
    m.number(8, e.started_ms)
        .number(9, e.ended_ms)
        .flag(10, false) // is_seek
        .flag(11, false) // is_pause
        .number(12, 0) // sequence_id
        .text(13, "audio")
        .text(15, &e.track_uri)
        .number(16, e.started_mono_ms)
        .number(17, e.ended_mono_ms)
        .flag(18, true) // is_last
        .text(19, e.provider)
        .bytes(22, &e.stream_id)
        .text(25, &e.context_uri)
        .flag(29, true) // is_audio_on
        .flag(30, false) // is_video_on
        .number(33, e.ms_played)
        .number(34, e.ms_played_nominal)
        .flag(36, false) // incognito_mode: nothing at all is sent during a private session
        .number(54, e.ms_played_post_seek)
        .text(64, &e.player_session_id)
        .flag(70, e.shuffle)
        .flag(71, e.repeating_track)
        .flag(72, e.repeating_context)
        .number(73, e.started_ms)
}

/// `RawCoreStream`: the stay as a whole.
fn stream(e: &PlayEvent) -> Message {
    Message::default()
        .bytes(1, &e.playback_id)
        .text(5, "audio")
        .text(10, e.reason_start)
        .text(12, e.reason_end)
        .number(13, e.started_ms)
        .number(14, e.ms_played)
        .number(15, e.ms_played_nominal)
        .flag(20, false) // live
        .flag(21, e.shuffle)
        .text(23, &e.context_uri)
        .text(24, &e.track_uri)
        .flag(27, false) // incognito_mode
        .text(28, e.provider)
        .bytes(53, &e.stream_id)
        .flag(54, e.repeating_track)
        .flag(55, e.repeating_context)
        .number(56, e.ended_ms)
        .number(57, e.ms_played_post_seek)
        .text(59, &e.player_session_id)
}

fn client_id() -> Vec<u8> {
    let byte = |i: usize| u8::from_str_radix(&SPOTIFY_CLIENT_ID[i..i + 2], 16).unwrap_or(0);
    (0..SPOTIFY_CLIENT_ID.len()).step_by(2).map(byte).collect()
}

fn envelope(name: &str, message: Message, e: &PlayEvent, from: &EventContext) -> Message {
    let platform = if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    };
    let new = Message::default;
    let fragments = [
        ("message", message),
        ("context_client_id", new().bytes(1, &client_id())),
        ("context_installation_id", new().bytes(1, &from.installation_id)),
        ("context_application_desktop", new().text(1, DEFAULT_DESKTOP_VERSION).bytes(3, &from.app_session_id)),
        ("context_device_desktop", new().text(1, platform).text(4, &from.device_id)),
        ("context_monotonic_clock", new().number(1, from.monotonic_clock_id).number(2, e.ended_mono_ms + e.paused_ms)),
        ("context_sdk", new().text(1, EVENT_SENDER).text(2, "cpp")),
        ("context_time", new().number(1, e.ended_ms + e.paused_ms)),
    ];
    let sender = [&from.installation_id[..], b"_", from.username.as_bytes()].concat();
    let mut out = new().text(2, name);
    for (name, data) in fragments {
        out = out.message(3, new().text(1, name).bytes(2, &data.0));
    }
    out.bytes(4, digest(&SHA1_FOR_LEGACY_USE_ONLY, &sender).as_ref()).number(5, from.sequence_number)
}

fn events_body(e: &PlayEvent, from: &EventContext, parts: Parts) -> Vec<u8> {
    let mut m = Message::default();
    if parts[0] {
        m = m.message(1, envelope("RawCoreStreamSegment", segment(e), e, from));
    }
    if parts[1] {
        m = m.message(1, envelope("RawCoreStream", stream(e), e, from));
    }
    m.0
}

fn history_body(track_uri: &str, ended_ms: u64) -> Vec<u8> {
    let new = Message::default;
    let time = new().number(1, ended_ms / 1000).number(2, ended_ms % 1000 * 1_000_000);
    let revision = new().message(2, new().text(6, track_uri)).message(3, time);
    new().text(2, PLAY_HISTORY).message(4, revision).0
}

fn presence_body(track_uri: &str, context_uri: &str, context_index: u32) -> Vec<u8> {
    let finished = Message::default().text(1, track_uri).text(2, context_uri).number(5, context_index.into());
    Message::default().message(6, finished).0
}

/// `PublishEventsResponse`, which counts the events of the request. What cannot be read counts as no complaint.
fn rejections(body: &[u8], parts: Parts) -> Vec<EventRejection> {
    let sent: Vec<usize> = (0..parts.len()).filter(|i| parts[*i]).collect();
    let errors = decode_fields(body).unwrap_or_default();
    let read = |bytes| {
        let error = decode_fields(bytes).ok()?;
        let number = |field| first_varint(&error, field).unwrap_or(0);
        let index = *sent.get(usize::try_from(number(1)).ok()?)?;
        Some(EventRejection { index, transient: number(2) != 0, reason: number(3) })
    };
    errors.iter().filter(|f| f.number == 1 && f.wire_type == 2).filter_map(|f| read(f.bytes)).collect()
}

impl SpotifyClient {
    fn spclient(&self, path: &str) -> String {
        format!("{}{path}", self.endpoints().spclient_base.trim_end_matches('/'))
    }

    /// Sends the stream events of one stay.
    pub async fn publish_play_events(
        &self,
        event: &PlayEvent,
        from: &EventContext,
        parts: Parts,
    ) -> Result<EventAnswer, ApiError> {
        let url = self.spclient("/gabo-receiver-service/v3/events/");
        let answer = self.transport().send(TransportRequest::post_proto(url, events_body(event, from, parts))).await?;
        ensure_http_ok(&answer.status, &answer.body)?;
        let backoff =
            answer.headers.iter().any(|(k, v)| k.eq_ignore_ascii_case("backoff") && v.eq_ignore_ascii_case("true"));
        Ok(EventAnswer { rejected: rejections(&answer.body, parts), backoff })
    }

    /// Adds a song or an episode to the list behind Recents.
    pub async fn record_play_history(&self, track_uri: &str, ended_ms: u64) -> Result<(), ApiError> {
        let url =
            self.spclient("/herodotus/spotify.resumption.v1.ResumePointRevisionService/CreateResumePointRevision");
        self.send_write(TransportRequest::post_proto(url, history_body(track_uri, ended_ms))).await.map(drop)
    }

    /// Tells the friend activity what was heard. There is no time in it, so it has to go out at once or not at all.
    pub async fn publish_presence(
        &self,
        username: &str,
        track_uri: &str,
        context_uri: &str,
        context_index: u32,
    ) -> Result<(), ApiError> {
        if username.is_empty() || username.contains(['/', '?', '#', '\\']) {
            return Err(ApiError::InvalidInput("invalid username for presence".into()));
        }
        let url = self.spclient(&format!("/presence2/publish/user/{username}"));
        let body = presence_body(track_uri, context_uri, context_index);
        let request = TransportRequest { method: HttpMethod::Put, ..TransportRequest::post_proto(url, body) };
        self.send_write(request).await.map(drop)
    }
}
