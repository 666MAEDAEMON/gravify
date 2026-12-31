//! The requests that tell Spotify what was heard, field by field. Everything here is invented.

mod common;

use common::*;
use gravify_api::plays::{EventAnswer, EventContext, EventRejection, PlayEvent};
use gravify_api::wire::{
    decode_fields, first_bytes, first_string, first_varint, write_bytes_field, write_varint_field,
};
use gravify_api::{ApiError, HttpMethod, SpotifyClient, Transport, TransportRequest, TransportResponse};
use ring::digest::{digest, SHA1_FOR_LEGACY_USE_ONLY};
use std::collections::BTreeMap;
use std::sync::Arc;

const TRACK: &str = "spotify:track:1111111111111111111111";
const LIST: &str = "spotify:playlist:2222222222222222222222";

const BOTH: [bool; 2] = [true; 2];

fn event() -> PlayEvent {
    PlayEvent {
        track_uri: TRACK.into(),
        context_uri: LIST.into(),
        context_index: 4,
        provider: "context",
        reason_start: "clickrow",
        reason_end: "trackdone",
        start_position_ms: 1_500,
        end_position_ms: 198_840,
        ms_played: 190_000,
        ms_played_nominal: 191_000,
        ms_played_post_seek: 180_000,
        playback_speed: 1.0,
        started_ms: 1_800_000_000_549,
        ended_ms: 1_800_000_200_889,
        paused_ms: 60_000,
        started_mono_ms: 10_000,
        ended_mono_ms: 210_340,
        shuffle: true,
        repeating_track: false,
        repeating_context: true,
        playback_id: [0x11; 16],
        stream_id: [0x22; 16],
        player_session_id: "session".into(),
    }
}

fn sender() -> EventContext {
    EventContext {
        username: "somebody".into(),
        device_id: "device".into(),
        installation_id: [0xaa; 16],
        app_session_id: [0xbb; 16],
        sequence_number: 7,
        monotonic_clock_id: 42,
    }
}

/// Field numbers with their values as text.
fn read(bytes: &[u8]) -> BTreeMap<u32, String> {
    let fields = decode_fields(bytes).unwrap();
    let value = |f: &gravify_api::wire::WireField| match f.wire_type {
        0 => f.varint.to_string(),
        _ => String::from_utf8(f.bytes.to_vec()).unwrap_or_else(|_| format!("{:?}", f.bytes)),
    };
    fields.iter().map(|f| (f.number, value(f))).collect()
}

fn fragments(envelope: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let fields = decode_fields(envelope).unwrap();
    let parts = fields.iter().filter(|f| f.number == 3).map(|f| decode_fields(f.bytes).unwrap());
    parts.map(|p| (first_string(&p, 1), first_bytes(&p, 2).unwrap().to_vec())).collect()
}

#[tokio::test]
async fn both_events_say_what_happened_and_nothing_that_is_not_known() {
    let (client, script) = script([(200, vec![])]);
    assert_eq!(client.publish_play_events(&event(), &sender(), BOTH).await.unwrap(), EventAnswer::default());
    let asked = script.asked().remove(0);
    assert_eq!(
        (asked.method, &*asked.url),
        (HttpMethod::Post, &*format!("{SPCLIENT}/gabo-receiver-service/v3/events/"))
    );
    assert_eq!(header(&asked, "content-type"), ["application/x-protobuf"]);
    assert!(!asked.coalesce, "nothing below repeats it");
    let batch = decode_fields(asked.body.as_ref().unwrap()).unwrap();
    let [segment, stream] = &batch[..] else { panic!("{} events", batch.len()) };

    let known = |v: &[(u32, &str)]| v.iter().map(|(n, v)| (*n, v.to_string())).collect::<BTreeMap<_, _>>();
    for (envelope, name) in [(segment.bytes, "RawCoreStreamSegment"), (stream.bytes, "RawCoreStream")] {
        let e = decode_fields(envelope).unwrap();
        let id = digest(&SHA1_FOR_LEGACY_USE_ONLY, &[&[0xaa; 16][..], b"_somebody"].concat());
        // Spotify counts the events of each name for themselves, so both have the same number.
        assert_eq!((&*first_string(&e, 2), first_varint(&e, 5)), (name, Some(7)));
        assert_eq!(first_bytes(&e, 4), Some(id.as_ref()));
        let mut parts = fragments(envelope);
        parts.remove("message");
        let names: Vec<&str> = parts.keys().map(|k| &**k).collect();
        let all = [
            "context_application_desktop",
            "context_client_id",
            "context_device_desktop",
            "context_installation_id",
            "context_monotonic_clock",
            "context_sdk",
            "context_time",
        ];
        assert_eq!(names, all);
        let device = read(&parts["context_device_desktop"]);
        assert_eq!(device.keys().collect::<Vec<_>>(), [&1, &4], "no name of the computer, no invented maker");
        assert_eq!(read(&parts["context_monotonic_clock"]), known(&[(1, "42"), (2, "270340")]));
        assert_eq!(read(&parts["context_time"]), known(&[(1, "1800000260889")]));
    }

    let mut s = read(&fragments(segment.bytes)["message"]);
    assert_eq!((s.remove(&1).unwrap().len(), s.remove(&7).is_some()), (16, true));
    let want = known(&[
        (2, "1500"),
        (3, "198840"),
        (4, "190000"),
        (5, "clickrow"),
        (6, "trackdone"),
        (8, "1800000000549"),
        (9, "1800000200889"),
        (10, "0"),
        (11, "0"),
        (12, "0"),
        (13, "audio"),
        (15, TRACK),
        (16, "10000"),
        (17, "210340"),
        (18, "1"),
        (19, "context"),
        (22, &"\"".repeat(16)),
        (25, LIST),
        (29, "1"),
        (30, "0"),
        (33, "190000"),
        (34, "191000"),
        (36, "0"),
        (54, "180000"),
        (64, "session"),
        (70, "1"),
        (71, "0"),
        (72, "1"),
        (73, "1800000000549"),
    ]);
    assert_eq!(s, want);

    let mut s = read(&fragments(stream.bytes)["message"]);
    assert_eq!(s.remove(&1).unwrap().len(), 16);
    let want = known(&[
        (5, "audio"),
        (10, "clickrow"),
        (12, "trackdone"),
        (13, "1800000000549"),
        (14, "190000"),
        (15, "191000"),
        (20, "0"),
        (21, "1"),
        (23, LIST),
        (24, TRACK),
        (27, "0"),
        (28, "context"),
        (53, &"\"".repeat(16)),
        (54, "0"),
        (55, "1"),
        (56, "1800000200889"),
        (57, "180000"),
        (59, "session"),
    ]);
    assert_eq!(s, want);
}

/// A request that goes well although the event at this place was not taken.
struct Picky(u64);

#[async_trait::async_trait]
impl Transport for Picky {
    async fn send(&self, _: TransportRequest) -> Result<TransportResponse, ApiError> {
        let (mut error, mut body) = (Vec::new(), Vec::new());
        write_varint_field(&mut error, 1, self.0);
        write_varint_field(&mut error, 2, 1);
        write_varint_field(&mut error, 3, 9);
        write_bytes_field(&mut body, 1, &error);
        let headers = vec![("Backoff".into(), "true".into())];
        Ok(TransportResponse { status: 200, headers, body, content_type: None })
    }
}

#[tokio::test]
async fn an_event_that_was_not_taken_is_noticed() {
    // The answer counts within the request. Alone in it, the stream event is the first.
    for (place, parts, index) in [(1, BOTH, 1), (0, BOTH, 0), (0, [false, true], 1)] {
        let client = SpotifyClient::new(Arc::new(Picky(place)));
        let answer = client.publish_play_events(&event(), &sender(), parts).await.unwrap();
        let rejected = vec![EventRejection { index, transient: true, reason: 9 }];
        assert_eq!(answer, EventAnswer { rejected, backoff: true });
    }
    let (client, _script) = script([(500, vec![])]);
    assert!(client.publish_play_events(&event(), &sender(), BOTH).await.is_err());
}

#[tokio::test]
async fn an_event_can_go_out_again_without_the_other() {
    let (client, script) = script([(200, vec![])]);
    client.publish_play_events(&event(), &sender(), [false, true]).await.unwrap();
    let asked = script.asked().remove(0);
    let batch = decode_fields(asked.body.as_ref().unwrap()).unwrap();
    let [only] = &batch[..] else { panic!("{} events", batch.len()) };
    let e = decode_fields(only.bytes).unwrap();
    assert_eq!((&*first_string(&e, 2), first_varint(&e, 5)), ("RawCoreStream", Some(7)));
}

#[tokio::test]
async fn the_list_behind_recents_gets_the_song_and_its_time() {
    let (client, script) = script([(200, vec![])]);
    client.record_play_history(TRACK, 1_800_000_200_889).await.unwrap();
    let asked = script.asked().remove(0);
    let service = "herodotus/spotify.resumption.v1.ResumePointRevisionService/CreateResumePointRevision";
    assert_eq!((asked.method, &*asked.url), (HttpMethod::Post, &*format!("{SPCLIENT}/{service}")));
    let root = decode_fields(asked.body.as_ref().unwrap()).unwrap();
    assert_eq!(first_string(&root, 2), "spotify:list:play-history:v1");
    let revision = decode_fields(first_bytes(&root, 4).unwrap()).unwrap();
    assert_eq!(read(first_bytes(&revision, 2).unwrap()), BTreeMap::from([(6, TRACK.to_owned())]));
    let time = decode_fields(first_bytes(&revision, 3).unwrap()).unwrap();
    assert_eq!((first_varint(&time, 1), first_varint(&time, 2)), (Some(1_800_000_200), Some(889_000_000)));
}

#[tokio::test]
async fn friends_get_the_song_its_list_and_the_place_in_it() {
    let (client, script) = script([(200, vec![])]);
    client.publish_presence("somebody", TRACK, LIST, 4).await.unwrap();
    let asked = script.asked().remove(0);
    assert_eq!((asked.method, &*asked.url), (HttpMethod::Put, &*format!("{SPCLIENT}/presence2/publish/user/somebody")));
    let state = decode_fields(asked.body.as_ref().unwrap()).unwrap();
    let want = BTreeMap::from([(1, TRACK.to_owned()), (2, LIST.to_owned()), (5, "4".to_owned())]);
    assert_eq!(read(first_bytes(&state, 6).unwrap()), want);
    for name in ["", "a/b"] {
        assert!(matches!(client.publish_presence(name, TRACK, LIST, 0).await, Err(ApiError::InvalidInput(_))));
    }
}
