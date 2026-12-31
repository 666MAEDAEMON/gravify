//! Integration tests for fetch, change, 429 host pause + probe, 403 no-retry,
//! forget cancellation, online/offline transitions, remote changes, and session lifecycle.
//! Uses only `ReplayTransport` or local in-process mock transports and local HTTP servers.

use async_trait::async_trait;
use gravify_api::session::{
    InMemoryKeyStore, PersistStage, SecretKeyStore, SessionConfig, SessionManager, StoredSession,
};
use gravify_api::transport::{AuthMode, Transport, TransportRequest, TransportResponse};
use gravify_api::{ApiError, SecretString};
use gravify_model::*;
use gravify_runtime::fetch::{failure_from_api, local_time_zone};
use gravify_runtime::session::SignInUpdate;
use gravify_runtime::{RemoteChange, Runtime, RuntimeBackend, RuntimeConfig};
use gravify_state::{Answer, Change, Effect, Event, Failure, LibraryView, Query};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::Notify;

// ---------------------------------------------------------------------------
// Helpers

fn temp_config(dir: &TempDir, transport: Arc<dyn Transport>, signed_in: bool) -> RuntimeConfig {
    let mut cfg = RuntimeConfig::custom(transport, signed_in);
    cfg.settings_path = dir.path().join("settings.json");
    cfg.settings_debounce = Duration::from_millis(50);
    cfg.pictures.cache_dir = dir.path().join("pictures");
    cfg.time_zone = Some("UTC".to_string());
    cfg
}

fn wait_for_event(rt: &Runtime, timeout: Duration, pred: impl Fn(&Event) -> bool) -> Event {
    let deadline = Instant::now() + timeout;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        assert!(!left.is_zero(), "timed out waiting for expected event");
        let ev = rt.events.recv_timeout(left).expect("event channel closed before expected event");
        if pred(&ev) {
            return ev;
        }
    }
}

fn pb_varint(buf: &mut Vec<u8>, mut v: u64) {
    loop {
        let b = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            buf.push(b);
            break;
        }
        buf.push(b | 0x80);
    }
}
fn pb_num(buf: &mut Vec<u8>, field: u32, v: u64) {
    pb_varint(buf, (field as u64) << 3);
    pb_varint(buf, v);
}
fn pb_bytes(buf: &mut Vec<u8>, field: u32, data: &[u8]) {
    pb_varint(buf, ((field as u64) << 3) | 2);
    pb_varint(buf, data.len() as u64);
    buf.extend_from_slice(data);
}
fn pb_str(buf: &mut Vec<u8>, field: u32, s: &str) {
    pb_bytes(buf, field, s.as_bytes());
}

fn encode_person_msg(uri: &str, name: &str) -> Vec<u8> {
    let mut b = Vec::new();
    pb_str(&mut b, 1, uri);
    pb_str(&mut b, 2, name);
    b
}

fn encode_people_list_msg(people: &[(&str, &str)]) -> Vec<u8> {
    let mut b = Vec::new();
    for (uri, name) in people {
        pb_bytes(&mut b, 1, &encode_person_msg(uri, name));
    }
    b
}

fn encode_profile_proto() -> Vec<u8> {
    let mut b = Vec::new();
    pb_str(&mut b, 1, "spotify:user:alice");
    pb_str(&mut b, 2, "Alice");
    pb_num(&mut b, 4, 10);
    pb_num(&mut b, 5, 5);
    let mut pl = Vec::new();
    pb_str(&mut pl, 1, "spotify:playlist:pub1");
    pb_str(&mut pl, 2, "Public One");
    pb_num(&mut pl, 4, 3);
    pb_str(&mut pl, 5, "Alice");
    pb_str(&mut pl, 6, "spotify:user:alice");
    pb_bytes(&mut b, 8, &pl);
    pb_num(&mut b, 9, 1);
    b
}

fn sample_track_json(id: &str, name: &str) -> Value {
    json!({
        "__typename": "Track",
        "uri": format!("spotify:track:{id}"),
        "name": name,
        "artists": { "items": [{ "uri": "spotify:artist:a1", "profile": { "name": "Band" } }] },
        "albumOfTrack": { "uri": "spotify:album:alb1", "name": "Record" },
        "duration": { "totalMilliseconds": 180_000 },
        "playability": { "playable": true }
    })
}

// ---------------------------------------------------------------------------
// All-queries mock transport

type RecordedOp = (Option<String>, String, Option<Value>);

struct MockSpotifyTransport {
    ops_seen: Mutex<Vec<RecordedOp>>,
}

impl MockSpotifyTransport {
    fn new() -> Self {
        Self { ops_seen: Mutex::new(Vec::new()) }
    }

    fn take_ops(&self) -> Vec<RecordedOp> {
        std::mem::take(&mut *self.ops_seen.lock().unwrap())
    }
}

#[async_trait]
impl Transport for MockSpotifyTransport {
    async fn send(&self, req: TransportRequest) -> Result<TransportResponse, ApiError> {
        let op = req.operation.clone();
        let url = req.url.clone();
        let vars = req.variables.clone();
        self.ops_seen.lock().unwrap().push((op.clone(), url.clone(), vars.clone()));

        if url.contains("/user-profile-view/v3/profile/") {
            let bytes = if url.contains("/followers") || url.contains("/following") {
                encode_people_list_msg(&[("spotify:user:u2", "Bob")])
            } else {
                encode_profile_proto()
            };
            return Ok(TransportResponse {
                status: 200,
                content_type: Some("application/x-protobuf".into()),
                headers: Vec::new(),
                body: bytes,
            });
        }

        if url.contains("/color-lyrics/v2/track/") {
            let body = json!({
                "lyrics": {
                    "syncType": "LINE_SYNCED",
                    "lines": [{ "startTimeMs": "1000", "words": "Hello" }]
                }
            });
            return Ok(TransportResponse {
                status: 200,
                content_type: Some("application/json".into()),
                headers: Vec::new(),
                body: serde_json::to_vec(&body).unwrap(),
            });
        }

        if url.ends_with("/playlist/v2/playlist") {
            let body = json!({ "uri": "spotify:playlist:created1", "revision": "r1" });
            return Ok(TransportResponse {
                status: 200,
                content_type: Some("application/json".into()),
                headers: Vec::new(),
                body: serde_json::to_vec(&body).unwrap(),
            });
        }

        if url.contains("/rootlist?format=json") {
            let body = json!({
                "revision": "rev1",
                "contents": {
                    "items": [
                        { "uri": "spotify:playlist:p2" },
                        { "uri": "spotify:start-group:12345678:Work" },
                        { "uri": "spotify:end-group:12345678" }
                    ]
                }
            });
            return Ok(TransportResponse {
                status: 200,
                content_type: Some("application/json".into()),
                headers: Vec::new(),
                body: serde_json::to_vec(&body).unwrap(),
            });
        }

        let body = match op.as_deref() {
            Some("profileAttributes") => json!({
                "data": { "me": { "profile": { "uri": "spotify:user:alice", "username": "alice", "name": "Alice" } } }
            }),
            Some("accountAttributes") => json!({
                "data": { "me": { "account": { "product": "premium", "country": "US" } } }
            }),
            Some("home") => json!({
                "data": { "home": { "greeting": { "transformedLabel": "Hello" }, "homeChips": [], "sectionContainer": { "sections": { "items": [] } } } }
            }),
            Some("homeSection") => json!({
                "data": { "homeSections": { "sections": [{ "uri": "spotify:section:s1", "data": { "title": { "transformedLabel": "Mixes" } }, "sectionItems": { "totalCount": 0, "items": [] } }] } }
            }),
            Some("browseAll") => json!({
                "data": { "browseStart": { "sections": { "items": [] } } }
            }),
            Some("browsePage") => json!({
                "data": { "browse": { "header": { "title": { "transformedLabel": "Rock" } }, "sections": { "totalCount": 0, "items": [] } } }
            }),
            Some("searchSuggestions") => json!({
                "data": { "searchV2": { "topResultsV2": { "itemsV2": [] } } }
            }),
            Some("recentSearches") => json!({
                "data": { "recentSearches": { "recentSearchesItems": { "items": [] } } }
            }),
            Some(name) if name.starts_with("search") => json!({
                "data": { "searchV2": { "topResultsV2": { "itemsV2": [] }, "tracksV2": { "totalCount": 1, "items": [{ "item": { "data": sample_track_json("t1", "Song") } }] } } }
            }),
            Some("getTrack") => json!({
                "data": { "trackUnion": sample_track_json("t1", "Song") }
            }),
            Some("getAlbum" | "queryAlbumTracks") => json!({
                "data": { "albumUnion": { "uri": "spotify:album:alb1", "name": "Record", "tracksV2": { "totalCount": 1, "items": [{ "track": sample_track_json("t1", "Song") }] } } }
            }),
            Some("queryArtistOverview") => json!({
                "data": { "artistUnion": { "uri": "spotify:artist:a1", "profile": { "name": "Band" }, "stats": { "followers": 100, "monthlyListeners": 500 } } }
            }),
            Some(name) if name.starts_with("queryArtistDiscography") => json!({
                "data": { "artistUnion": { "discography": { "all": { "totalCount": 0, "items": [] }, "albums": { "totalCount": 0, "items": [] }, "singles": { "totalCount": 0, "items": [] }, "compilations": { "totalCount": 0, "items": [] } } } }
            }),
            Some("queryArtistAppearsOn") | Some("queryArtistRelated") | Some("queryArtistFeaturing") => json!({
                "data": { "artistUnion": { "relatedContent": { "appearsOn": { "items": [] }, "relatedArtists": { "items": [] }, "featuringV2": { "items": [] } } } }
            }),
            Some("fetchPlaylist") => json!({
                "data": { "playlistV2": { "__typename": "Playlist", "uri": "spotify:playlist:p1", "name": "Mix", "content": { "totalCount": 0, "items": [] } } }
            }),
            Some("fetchLibraryTracks") => json!({
                "data": { "me": { "library": { "tracks": { "totalCount": 0, "items": [] } } } }
            }),
            Some("libraryV3") => json!({
                "data": { "me": { "libraryV3": { "totalCount": 0, "availableFilters": [], "items": [] } } }
            }),
            Some("userTopContent") => json!({
                "data": { "me": { "profile": { "topArtists": { "totalCount": 0, "items": [] }, "topTracks": { "totalCount": 0, "items": [] } } } }
            }),
            Some("queryShowMetadataV2") => {
                let uri = vars.as_ref().and_then(|v| v.get("uri")).and_then(Value::as_str).unwrap_or("");
                if uri.contains("audiobook") {
                    json!({ "data": { "podcastUnionV2": { "__typename": "Audiobook", "uri": uri, "name": "Book", "publisher": { "name": "Pub" } } } })
                } else {
                    json!({ "data": { "podcastUnionV2": { "__typename": "Podcast", "uri": uri, "name": "Show", "publisher": { "name": "Pub" } } } })
                }
            }
            Some("queryPodcastEpisodes") => json!({
                "data": { "podcastUnionV2": { "episodesV2": { "totalCount": 60, "items": [{ "entity": { "data": { "__typename": "Episode", "uri": "spotify:episode:e1", "name": "Ep1" } } }] } } }
            }),
            Some("queryBookChapters") => json!({
                "data": { "podcastUnionV2": { "chaptersV2": { "totalCount": 60, "items": [{ "entity": { "data": { "__typename": "Chapter", "uri": "spotify:chapter:c1", "name": "Ch1" } } }] } } }
            }),
            Some("getEpisodeOrChapter") => json!({
                "data": { "episodeUnionV2": { "__typename": "Episode", "uri": "spotify:episode:e1", "name": "Ep1" } }
            }),
            Some("queryTrackCreditsGroupedModal") => json!({
                "data": { "trackUnion": { "creditsTrait": { "contributors": { "items": [] }, "sources": { "items": [] } } } }
            }),
            Some("areEntitiesInLibrary") => {
                let count = vars.as_ref().and_then(|v| v.get("uris")).and_then(Value::as_array).map_or(0, Vec::len);
                let lookup: Vec<Value> = (0..count).map(|_| json!({ "data": { "saved": true } })).collect();
                json!({ "data": { "lookup": lookup } })
            }
            Some("isFollowingUsers") => {
                let users: Vec<Value> = vars
                    .as_ref()
                    .and_then(|v| v.get("uris"))
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(|u| json!({ "uri": u, "following": true }))
                    .collect();
                json!({ "data": { "users": users } })
            }
            Some("saveRecentSearches") => json!({"data":{"saveToRecentSearches":true}}),
            Some("removeRecentSearches") => json!({"data":{"removeFromRecentSearches":true}}),
            Some(name) if !req.coalesce => json!({"data":{(name):true}}),
            _ => json!({"data":{}}),
        };

        Ok(TransportResponse {
            status: 200,
            content_type: Some("application/json".into()),
            headers: Vec::new(),
            body: serde_json::to_vec(&body).unwrap(),
        })
    }
}

#[test]
fn every_query_variant_maps_to_its_answer_and_paged_shows_skip_header_after_offset_zero() {
    let dir = TempDir::new().unwrap();
    let mock = Arc::new(MockSpotifyTransport::new());
    let wakes = Arc::new(AtomicUsize::new(0));
    let w = wakes.clone();
    let rt = Runtime::start(temp_config(&dir, mock.clone(), true), move || {
        w.fetch_add(1, Ordering::Relaxed);
    })
    .unwrap();

    // Consume initial SignedIn.
    assert!(matches!(rt.events.recv_timeout(Duration::from_secs(2)).unwrap(), Event::SignedIn));

    let queries: Vec<Query> = vec![
        Query::Account,
        Query::Home(None),
        Query::HomeSection(Uri::parse("spotify:section:s1").unwrap(), 0),
        Query::Browse,
        Query::BrowsePage(Uri::parse("spotify:page:rock").unwrap()),
        Query::Suggestions("synth".into()),
        Query::RecentSearches,
        Query::SearchAll("synth".into()),
        Query::Search("synth".into(), SearchTab::Tracks, 0),
        Query::Track(Uri::track("t1")),
        Query::Album(Uri::album("alb1"), 0),
        Query::Artist(Uri::artist("a1")),
        Query::Discography(Uri::artist("a1"), DiscographyKind::Albums, 0),
        Query::Shelf(Uri::artist("a1"), ArtistShelfKind::Related),
        Query::Playlist(Uri::playlist("p1"), 0),
        Query::LikedSongs(0),
        Query::Library(LibraryView::default(), 0),
        Query::Profile("alice".into()),
        Query::Followers("alice".into(), 0),
        Query::Following("alice".into(), 0),
        Query::PublicPlaylists("alice".into(), 0),
        Query::TopContent(TimeRange::ShortTerm),
        Query::Show(Uri::show("sh1"), 0),
        Query::Audiobook(Uri::audiobook("ab1"), 0),
        Query::Episode(Uri::episode("e1")),
        Query::Lyrics(Uri::track("t1")),
        Query::Credits(Uri::track("t1")),
        Query::Saved([Uri::track("t1"), Uri::user("bob")].into()),
    ];

    for q in &queries {
        rt.send(Effect::Fetch(q.clone()));
    }

    let mut received: HashMap<Query, Answer> = HashMap::new();
    for _ in 0..queries.len() {
        match wait_for_event(&rt, Duration::from_secs(5), |e| matches!(e, Event::Answer(..))) {
            Event::Answer(q, Ok(a)) => {
                received.insert(q, a);
            }
            Event::Answer(q, Err(e)) => panic!("query {q:?} failed: {e:?}"),
            _ => unreachable!(),
        }
    }

    assert!(matches!(received[&queries[0]], Answer::Account(_)));
    assert!(matches!(received[&queries[1]], Answer::Home(_)));
    assert!(matches!(received[&queries[2]], Answer::HomeSection(_)));
    assert!(matches!(received[&queries[3]], Answer::Browse(_)));
    assert!(matches!(received[&queries[4]], Answer::BrowsePage(_)));
    assert!(matches!(received[&queries[5]], Answer::Suggestions(_)));
    assert!(matches!(received[&queries[6]], Answer::RecentSearches(_)));
    assert!(matches!(received[&queries[7]], Answer::Search(_)));
    assert!(matches!(received[&queries[8]], Answer::Search(_)));
    assert!(matches!(received[&queries[9]], Answer::Track(_)));
    assert!(matches!(received[&queries[10]], Answer::AlbumPage(_)));
    assert!(matches!(received[&queries[11]], Answer::ArtistDetails(_)));
    assert!(matches!(received[&queries[12]], Answer::Discography(_)));
    assert!(matches!(received[&queries[13]], Answer::Cards(_)));
    assert!(matches!(received[&queries[14]], Answer::Playlist(_)));
    assert!(matches!(received[&queries[15]], Answer::Tracks(_)));
    assert!(matches!(received[&queries[16]], Answer::Library(_)));
    assert!(matches!(received[&queries[17]], Answer::Profile(_)));
    assert!(matches!(received[&queries[18]], Answer::People(_)));
    assert!(matches!(received[&queries[19]], Answer::People(_)));
    assert!(matches!(received[&queries[20]], Answer::Playlists(_)));
    assert!(matches!(received[&queries[21]], Answer::TopContent(_)));
    assert!(matches!(received[&queries[22]], Answer::Show(_)));
    assert!(matches!(received[&queries[23]], Answer::Audiobook(_)));
    assert!(matches!(received[&queries[24]], Answer::Episode(_)));
    assert!(matches!(received[&queries[25]], Answer::Lyrics(_)));
    assert!(matches!(received[&queries[26]], Answer::Credits(_)));
    match &received[&queries[27]] {
        Answer::Saved(list) => {
            assert_eq!(list.len(), 2);
            assert!(list.contains(&(Uri::track("t1"), true)));
            assert!(list.contains(&(Uri::user("bob"), true)));
        }
        other => panic!("unexpected Saved answer: {other:?}"),
    }

    // Offset > 0 for Show and Audiobook must NOT re-fetch queryShowMetadataV2.
    mock.take_ops();
    rt.send(Effect::Fetch(Query::Album(Uri::album("alb1"), 50)));
    rt.send(Effect::Fetch(Query::Show(Uri::show("sh1"), 50)));
    rt.send(Effect::Fetch(Query::Audiobook(Uri::audiobook("ab1"), 50)));
    for _ in 0..3 {
        match wait_for_event(&rt, Duration::from_secs(5), |e| matches!(e, Event::Answer(..))) {
            Event::Answer(_, Ok(_)) => {}
            other => panic!("unexpected event: {other:?}"),
        }
    }
    let ops: Vec<String> = mock.take_ops().into_iter().filter_map(|(op, _, _)| op).collect();
    assert!(!ops.iter().any(|o| o == "getAlbum") && ops.iter().any(|o| o == "queryAlbumTracks"));
    assert!(!ops.iter().any(|o| o == "queryShowMetadataV2"), "offset > 0 must skip header: {ops:?}");
    assert!(ops.iter().any(|o| o == "queryPodcastEpisodes"));
    assert!(ops.iter().any(|o| o == "queryBookChapters"));
    assert!(wakes.load(Ordering::Relaxed) >= queries.len());

    // The time zone of the system must be a name of the IANA list. Servers often use one without a place.
    let tz = local_time_zone();
    assert!(!tz.is_empty() && (tz.contains('/') || tz == "UTC" || tz == "GMT"), "unexpected tz: {tz}");
}

#[test]
fn api_error_to_failure_mapping() {
    assert_eq!(failure_from_api(&ApiError::MissingSession), Failure::SignedOut);
    assert_eq!(failure_from_api(&ApiError::SessionRevoked), Failure::SignedOut);
    assert_eq!(failure_from_api(&ApiError::Unauthorized), Failure::SignedOut);
    assert_eq!(failure_from_api(&ApiError::Offline("down".into())), Failure::Offline);
    assert_eq!(failure_from_api(&ApiError::Network("reset".into())), Failure::Other);
    assert_eq!(failure_from_api(&ApiError::HttpStatus { status: 404, message: "nope".into() }), Failure::NotFound);
    assert_eq!(
        failure_from_api(&ApiError::RateLimited { retry_after: Some(Duration::from_secs(7)) }),
        Failure::Busy(Some(7))
    );
    assert_eq!(failure_from_api(&ApiError::Forbidden { message: "denied".into() }), Failure::Other);
}

#[test]
fn changes_route_by_kind_batch_at_50_create_playlist_with_items_and_never_retry_writes() {
    let dir = TempDir::new().unwrap();
    let mock = Arc::new(MockSpotifyTransport::new());
    let rt = Runtime::start(temp_config(&dir, mock.clone(), true), || {}).unwrap();
    assert!(matches!(rt.events.recv_timeout(Duration::from_secs(2)).unwrap(), Event::SignedIn));

    // Save 60 tracks + 55 users -> 2 addToLibrary batches (50+10) and 2 followUsers batches (50+5).
    let mut mixed: Vec<Uri> = (0..60).map(|i| Uri::track(&format!("t{i}"))).collect();
    mixed.extend((0..55).map(|i| Uri::user(&format!("u{i}"))));
    rt.send(Effect::Change(Change::Save { uris: mixed.into(), to: true }));
    match wait_for_event(&rt, Duration::from_secs(5), |e| matches!(e, Event::Changed(..))) {
        Event::Changed(_, Ok(None)) => {}
        other => panic!("unexpected: {other:?}"),
    }

    let ops = mock.take_ops();
    let lib_batches: Vec<usize> = ops
        .iter()
        .filter(|(op, _, _)| op.as_deref() == Some("addToLibrary"))
        .map(|(_, _, v)| v.as_ref().unwrap()["libraryItemUris"].as_array().unwrap().len())
        .collect();
    let follow_batches: Vec<usize> = ops
        .iter()
        .filter(|(op, _, _)| op.as_deref() == Some("followUsers"))
        .map(|(_, _, v)| v.as_ref().unwrap()["usernames"].as_array().unwrap().len())
        .collect();
    assert_eq!(lib_batches, vec![50, 10]);
    assert_eq!(follow_batches, vec![50, 5]);

    // CreatePlaylist returns new uri and adds items.
    let items: Arc<[Uri]> = [Uri::track("x1"), Uri::track("x2")].into();
    rt.send(Effect::Change(Change::CreatePlaylist { name: "Road".into(), items, folder: None, private: false }));
    match wait_for_event(&rt, Duration::from_secs(5), |e| matches!(e, Event::Changed(..))) {
        Event::Changed(_, Ok(Some(uri))) => assert_eq!(uri, Uri::playlist("created1")),
        other => panic!("unexpected: {other:?}"),
    }
    let ops = mock.take_ops();
    assert!(ops.iter().any(|(_, url, _)| url.ends_with("/playlist/v2/playlist")));
    assert!(ops.iter().any(|(op, _, _)| op.as_deref() == Some("addToPlaylist")));

    let other_changes = vec![
        Change::Pin { uri: Uri::playlist("p1"), to: true },
        Change::AddToPlaylist {
            playlist: Uri::playlist("p1"),
            name: "Mix".into(),
            items: [Uri::track("a")].into(),
            at: PlaylistPosition::Top,
        },
        Change::RemoveFromPlaylist { playlist: Uri::playlist("p1"), uids: ["u1".into()].into() },
        Change::MoveInPlaylist {
            playlist: Uri::playlist("p1"),
            uids: ["u1".into()].into(),
            to: PlaylistPosition::Bottom,
        },
        Change::EditPlaylist {
            playlist: Uri::playlist("p1"),
            update: PlaylistMetadataUpdate { name: Some("Mix 2".into()), ..Default::default() },
        },
        Change::PublishPlaylist { playlist: Uri::playlist("p1"), public: false },
        Change::DeletePlaylist(Uri::playlist("p1")),
        Change::CreateFolder { name: "Work".into(), folder: None, items: [Uri::playlist("p2")].into() },
        Change::RenameFolder { folder: Uri::folder("alice", "12345678"), name: "Focus".into() },
        Change::DeleteFolder(Uri::folder("alice", "12345678")),
        Change::MoveToFolder { items: [Uri::playlist("p2")].into(), folder: Some(Uri::folder("alice", "12345678")) },
        Change::RememberSearch(Uri::artist("a1")),
        Change::ForgetSearches(Some(Uri::artist("a1"))),
    ];
    for c in &other_changes {
        rt.send(Effect::Change(c.clone()));
    }
    for _ in 0..other_changes.len() {
        match wait_for_event(&rt, Duration::from_secs(5), |e| matches!(e, Event::Changed(..))) {
            Event::Changed(_, Ok(_)) => {}
            other => panic!("unexpected failure: {other:?}"),
        }
    }
}

// ---------------------------------------------------------------------------
// 429 pause + single probe release, 403 no retry, per-host limit, and no write retry

struct RateLimitTransport {
    calls: AtomicUsize,
    probe_in_flight: AtomicUsize,
    max_during_probe: AtomicUsize,
    probe_started: Notify,
    release_probe: Notify,
    pause_ms: u64,
}

#[async_trait]
impl Transport for RateLimitTransport {
    async fn send(&self, req: TransportRequest) -> Result<TransportResponse, ApiError> {
        let host = req.url.contains("spclient");
        if host {
            // Different host (spclient): completes immediately even while api-partner is paused.
            return Ok(TransportResponse {
                status: 200,
                content_type: Some("application/json".into()),
                headers: Vec::new(),
                body: Vec::new(),
            });
        }

        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        if n == 0 {
            return Err(ApiError::RateLimited { retry_after: Some(Duration::from_millis(self.pause_ms)) });
        }
        if n == 1 {
            // Probe request: hold it briefly so we can prove no second request enters concurrently.
            let active = self.probe_in_flight.fetch_add(1, Ordering::SeqCst) + 1;
            self.max_during_probe.fetch_max(active, Ordering::SeqCst);
            self.probe_started.notify_one();
            self.release_probe.notified().await;
            self.probe_in_flight.fetch_sub(1, Ordering::SeqCst);
        } else {
            let active = self.probe_in_flight.fetch_add(1, Ordering::SeqCst) + 1;
            self.max_during_probe.fetch_max(active, Ordering::SeqCst);
            self.probe_in_flight.fetch_sub(1, Ordering::SeqCst);
        }

        Ok(TransportResponse {
            status: 200,
            content_type: Some("application/json".into()),
            headers: Vec::new(),
            body: serde_json::to_vec(&json!({ "data": { "trackUnion": sample_track_json("t", "Song") } })).unwrap(),
        })
    }
}

#[test]
fn rate_limit_429_pauses_host_then_lets_one_probe_through_first() {
    let dir = TempDir::new().unwrap();
    let transport = Arc::new(RateLimitTransport {
        calls: AtomicUsize::new(0),
        probe_in_flight: AtomicUsize::new(0),
        max_during_probe: AtomicUsize::new(0),
        probe_started: Notify::new(),
        release_probe: Notify::new(),
        pause_ms: 250,
    });
    let rt = Runtime::start(temp_config(&dir, transport.clone(), true), || {}).unwrap();
    assert!(matches!(rt.events.recv_timeout(Duration::from_secs(2)).unwrap(), Event::SignedIn));

    let t0 = Instant::now();
    // 1. Trigger 429 on api-partner.
    rt.send(Effect::Fetch(Query::Track(Uri::track("t0"))));
    match wait_for_event(&rt, Duration::from_secs(3), |e| matches!(e, Event::Answer(..))) {
        Event::Answer(_, Err(Failure::Busy(Some(1)))) => {}
        other => panic!("expected Busy(Some(1)), got {other:?}"),
    }

    // 2. Queue 3 more requests on api-partner and 1 on spclient (different host).
    rt.send(Effect::Fetch(Query::Track(Uri::track("t1"))));
    rt.send(Effect::Fetch(Query::Track(Uri::track("t2"))));
    rt.send(Effect::Fetch(Query::Track(Uri::track("t3"))));
    rt.send(Effect::Fetch(Query::Canvas(Uri::track("t1"))));

    // Different host (Canvas -> spclient) completes immediately without waiting for the 250 ms pause.
    let ev = wait_for_event(&rt, Duration::from_secs(2), |e| matches!(e, Event::Answer(..)));
    assert!(matches!(ev, Event::Answer(Query::Canvas(_), Ok(Answer::Canvas(None)))));
    assert!(t0.elapsed() < Duration::from_millis(200), "other host was blocked by api-partner pause");

    // Wait until the pause expires and the single probe enters the transport.
    while transport.calls.load(Ordering::SeqCst) < 2 {
        std::thread::sleep(Duration::from_millis(10));
    }
    let elapsed_at_probe = t0.elapsed();
    assert!(elapsed_at_probe >= Duration::from_millis(220), "probe fired too early: {elapsed_at_probe:?}");

    // Give extra time while the probe is held: NO third request may enter until the probe completes!
    std::thread::sleep(Duration::from_millis(120));
    assert_eq!(transport.calls.load(Ordering::SeqCst), 2, "only one probe request may pass before it succeeds");
    assert_eq!(transport.max_during_probe.load(Ordering::SeqCst), 1);

    // Release probe -> remaining 2 requests proceed and finish.
    transport.release_probe.notify_waiters();
    let mut ok_tracks = 0;
    while ok_tracks < 3 {
        if let Event::Answer(Query::Track(_), Ok(Answer::Track(_))) =
            wait_for_event(&rt, Duration::from_secs(3), |e| matches!(e, Event::Answer(..)))
        {
            ok_tracks += 1;
        }
    }
    assert_eq!(transport.calls.load(Ordering::SeqCst), 4);
}

struct StatusCountingTransport {
    status: u16,
    calls: AtomicUsize,
}

#[async_trait]
impl Transport for StatusCountingTransport {
    async fn send(&self, _req: TransportRequest) -> Result<TransportResponse, ApiError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(TransportResponse {
            status: self.status,
            content_type: Some("application/json".into()),
            headers: Vec::new(),
            body: b"{}".to_vec(),
        })
    }
}

#[test]
fn forbidden_403_and_writes_are_never_retried() {
    let dir = TempDir::new().unwrap();
    let transport = Arc::new(StatusCountingTransport { status: 403, calls: AtomicUsize::new(0) });
    let rt = Runtime::start(temp_config(&dir, transport.clone(), true), || {}).unwrap();
    assert!(matches!(rt.events.recv_timeout(Duration::from_secs(2)).unwrap(), Event::SignedIn));

    rt.send(Effect::Fetch(Query::Track(Uri::track("t1"))));
    match wait_for_event(&rt, Duration::from_secs(3), |e| matches!(e, Event::Answer(..))) {
        // The interface leaves it alone for minutes, too.
        Event::Answer(_, Err(Failure::Refused)) => {}
        other => panic!("expected Failure::Refused, got {other:?}"),
    }
    assert_eq!(transport.calls.load(Ordering::SeqCst), 1, "403 must never retry");

    rt.send(Effect::Change(Change::Pin { uri: Uri::playlist("p1"), to: true }));
    match wait_for_event(&rt, Duration::from_secs(3), |e| matches!(e, Event::Changed(..))) {
        Event::Changed(_, Err(Failure::Other)) => {}
        other => panic!("expected Failure::Other, got {other:?}"),
    }
    assert_eq!(transport.calls.load(Ordering::SeqCst), 2, "failed write must never retry");
}

struct ParallelismTransport {
    active: AtomicUsize,
    max_active: AtomicUsize,
}

#[async_trait]
impl Transport for ParallelismTransport {
    async fn send(&self, _req: TransportRequest) -> Result<TransportResponse, ApiError> {
        let now = self.active.fetch_add(1, Ordering::SeqCst) + 1;
        self.max_active.fetch_max(now, Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(40)).await;
        self.active.fetch_sub(1, Ordering::SeqCst);
        Ok(TransportResponse {
            status: 200,
            content_type: Some("application/json".into()),
            headers: Vec::new(),
            body: serde_json::to_vec(&json!({ "data": { "trackUnion": sample_track_json("t", "Song") } })).unwrap(),
        })
    }
}

#[test]
fn per_host_parallelism_is_bounded() {
    let dir = TempDir::new().unwrap();
    let transport = Arc::new(ParallelismTransport { active: AtomicUsize::new(0), max_active: AtomicUsize::new(0) });
    let mut cfg = temp_config(&dir, transport.clone(), true);
    cfg.max_parallel_per_host = 2;
    let rt = Runtime::start(cfg, || {}).unwrap();
    assert!(matches!(rt.events.recv_timeout(Duration::from_secs(2)).unwrap(), Event::SignedIn));

    for i in 0..6 {
        rt.send(Effect::Fetch(Query::Track(Uri::track(&format!("p{i}")))));
    }
    for _ in 0..6 {
        assert!(matches!(
            wait_for_event(&rt, Duration::from_secs(3), |e| matches!(e, Event::Answer(..))),
            Event::Answer(_, Ok(Answer::Track(_)))
        ));
    }
    assert_eq!(transport.max_active.load(Ordering::SeqCst), 2);
}

// ---------------------------------------------------------------------------
// Dropped / forgotten requests

struct BlockingTransport {
    entered: Notify,
    release: Notify,
    started: AtomicUsize,
    finished: AtomicUsize,
}

#[async_trait]
impl Transport for BlockingTransport {
    async fn send(&self, _req: TransportRequest) -> Result<TransportResponse, ApiError> {
        self.started.fetch_add(1, Ordering::SeqCst);
        self.entered.notify_waiters();
        self.release.notified().await;
        self.finished.fetch_add(1, Ordering::SeqCst);
        Ok(TransportResponse {
            status: 200,
            content_type: Some("application/json".into()),
            headers: Vec::new(),
            body: serde_json::to_vec(&json!({ "data": { "trackUnion": sample_track_json("t", "Song") } })).unwrap(),
        })
    }
}

#[test]
fn forgotten_query_stops_and_settles_once() {
    let dir = TempDir::new().unwrap();
    let transport = Arc::new(BlockingTransport {
        entered: Notify::new(),
        release: Notify::new(),
        started: AtomicUsize::new(0),
        finished: AtomicUsize::new(0),
    });
    let rt = Runtime::start(temp_config(&dir, transport.clone(), true), || {}).unwrap();
    assert!(matches!(rt.events.recv_timeout(Duration::from_secs(2)).unwrap(), Event::SignedIn));

    let q1 = Query::Track(Uri::track("drop_me"));
    let q2 = Query::Track(Uri::track("keep_me"));
    rt.send(Effect::Fetch(q1.clone()));
    rt.send(Effect::Fetch(q2.clone()));

    while transport.started.load(Ordering::SeqCst) < 2 {
        std::thread::sleep(Duration::from_millis(5));
    }

    rt.forget(&q1);
    std::thread::sleep(Duration::from_millis(30));
    transport.release.notify_waiters();

    assert!(
        matches!(rt.events.recv_timeout(Duration::from_secs(2)), Ok(Event::Answer(q, Err(Failure::Other))) if q == q1)
    );
    let ev = wait_for_event(&rt, Duration::from_secs(3), |e| matches!(e, Event::Answer(..)));
    assert!(matches!(ev, Event::Answer(ref q, Ok(_)) if *q == q2));
    assert!(
        rt.events.recv_timeout(Duration::from_millis(120)).is_err(),
        "forgotten query must not emit another answer"
    );
}

// ---------------------------------------------------------------------------
// Online/offline via request failure & recovery + RemoteChange entry point

struct FlakyNetworkTransport {
    offline: AtomicBool,
}

#[async_trait]
impl Transport for FlakyNetworkTransport {
    async fn send(&self, _req: TransportRequest) -> Result<TransportResponse, ApiError> {
        if self.offline.load(Ordering::SeqCst) {
            return Err(ApiError::Offline("network unreachable".into()));
        }
        Ok(TransportResponse {
            status: 200,
            content_type: Some("application/json".into()),
            headers: Vec::new(),
            body: serde_json::to_vec(&json!({ "data": { "trackUnion": sample_track_json("t", "Song") } })).unwrap(),
        })
    }
}

#[test]
fn connection_loss_return_and_remote_changes_emit_events() {
    let dir = TempDir::new().unwrap();
    let transport = Arc::new(FlakyNetworkTransport { offline: AtomicBool::new(true) });
    let rt = Runtime::start(temp_config(&dir, transport.clone(), true), || {}).unwrap();
    assert!(matches!(rt.events.recv_timeout(Duration::from_secs(2)).unwrap(), Event::SignedIn));

    rt.send(Effect::Fetch(Query::Track(Uri::track("t1"))));
    let mut saw_offline = false;
    let mut saw_err = false;
    for _ in 0..2 {
        match rt.events.recv_timeout(Duration::from_secs(3)).unwrap() {
            Event::Online(false) => saw_offline = true,
            Event::Answer(_, Err(Failure::Offline)) => saw_err = true,
            other => panic!("unexpected: {other:?}"),
        }
    }
    assert!(saw_offline && saw_err);

    transport.offline.store(false, Ordering::SeqCst);
    rt.send(Effect::Fetch(Query::Track(Uri::track("t2"))));
    let mut saw_online = false;
    let mut saw_ok = false;
    for _ in 0..2 {
        match rt.events.recv_timeout(Duration::from_secs(3)).unwrap() {
            Event::Online(true) => saw_online = true,
            Event::Answer(_, Ok(_)) => saw_ok = true,
            other => panic!("unexpected: {other:?}"),
        }
    }
    assert!(saw_online && saw_ok);

    let sink = rt.remote_change_sink();
    sink.notify(RemoteChange::LibraryChanged);
    sink.notify(RemoteChange::PlaylistChanged(Uri::playlist("p9")));
    assert!(matches!(rt.events.recv_timeout(Duration::from_secs(1)).unwrap(), Event::LibraryChanged));
    assert!(matches!(
        rt.events.recv_timeout(Duration::from_secs(1)).unwrap(),
        Event::PlaylistChanged(u) if u == Uri::playlist("p9")
    ));
}

// ---------------------------------------------------------------------------
// Session startup, device login, sign-out, and shutdown flush_pending

#[test]
fn session_lifecycle_sign_in_sign_out_and_shutdown_flush_pending() {
    let dir = TempDir::new().unwrap();
    let fail_persist = Arc::new(AtomicBool::new(true));
    let fail_flag = fail_persist.clone();

    let mut sess_cfg =
        SessionConfig::new(dir.path().join("session"), format!("Local\\GravifyRuntimeTest_{}", std::process::id()));
    #[cfg(not(windows))]
    {
        sess_cfg.key_store = Some(Arc::new(gravify_api::session::InMemoryKeyStore::new([0x42; 32])));
    }
    sess_cfg.persist_hook = Some(Arc::new(move |stage| {
        if stage == PersistStage::BeforeStageWrite && fail_flag.load(Ordering::SeqCst) {
            return Err(ApiError::SessionStorage("simulated write failure".into()));
        }
        Ok(())
    }));

    // Start with an empty session dir -> SignedOut.
    let mgr = SessionManager::new(sess_cfg.clone());
    let mut cfg = temp_config(&dir, Arc::new(MockSpotifyTransport::new()), false);
    cfg.backend = RuntimeBackend::Custom {
        transport: Arc::new(MockSpotifyTransport::new()),
        session: Some(mgr.clone()),
        initial_signed_in: false,
    };
    let rt = Runtime::start(cfg, || {}).unwrap();
    assert!(matches!(rt.events.recv_timeout(Duration::from_secs(2)).unwrap(), Event::SignedOut));

    // Simulate a rotated session whose disk persist failed once (pending_persist = true).
    let sample_sess = StoredSession {
        access_token: SecretString::new("tok_access"),
        refresh_token: SecretString::new("tok_refresh_rotated"),
        expires_at_ms: u64::MAX / 2,
        scope: None,
        username: Some("alice".into()),
    };
    let helper_rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    assert!(helper_rt.block_on(mgr.save_session(sample_sess)).is_err());
    assert!(helper_rt.block_on(rt.session_manager().unwrap().has_pending_persist()));

    // Now allow writes again; shutting down Runtime MUST call flush_pending and persist to disk!
    fail_persist.store(false, Ordering::SeqCst);
    rt.shutdown();
    assert!(!helper_rt.block_on(mgr.has_pending_persist()));

    // Restarting Runtime with the same session dir finds the persisted session -> SignedIn, then sign_out -> SignedOut.
    let mut cfg2 = temp_config(&dir, Arc::new(MockSpotifyTransport::new()), false);
    let mgr2 = helper_rt.block_on(SessionManager::open(sess_cfg)).unwrap();
    cfg2.backend = RuntimeBackend::Custom {
        transport: Arc::new(MockSpotifyTransport::new()),
        session: Some(mgr2),
        initial_signed_in: false,
    };
    let rt2 = Runtime::start(cfg2, || {}).unwrap();
    assert!(matches!(rt2.events.recv_timeout(Duration::from_secs(2)).unwrap(), Event::SignedIn));

    assert!(rt2.username().is_some());
    let client = rt2.client().clone();
    let task = rt2.handle().spawn(async move { client.account_profile().await.is_ok() });
    assert!(rt2.handle().block_on(task).unwrap());
    rt2.send(Effect::LogOut);
    assert!(matches!(rt2.events.recv_timeout(Duration::from_secs(2)).unwrap(), Event::SignedOut));
    assert!(rt2.username().is_none());
    rt2.shutdown();
}

#[test]
fn device_sign_in_against_local_mock_server() {
    let dir = TempDir::new().unwrap();
    let (addr_tx, addr_rx) = std::sync::mpsc::channel();
    let server_handle = std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async move {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            addr_tx.send(listener.local_addr().unwrap()).unwrap();
            let mut polls = 0u32;
            for _ in 0..3 {
                let Ok((mut sock, _)) = listener.accept().await else { break };
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let (status, body) = if req.contains("/oauth2/device/authorize") {
                    (
                        "200 OK",
                        json!({
                            "device_code": "dev_code_1",
                            "user_code": "ABCD-1234",
                            "verification_uri": "https://spotify.com/pair",
                            "verification_uri_complete": "https://spotify.com/pair?c=ABCD-1234",
                            "expires_in": 60,
                            "interval": 1
                        })
                        .to_string(),
                    )
                } else {
                    polls += 1;
                    if polls == 1 {
                        ("400 Bad Request", json!({ "error": "authorization_pending" }).to_string())
                    } else {
                        (
                            "200 OK",
                            json!({
                                "access_token": "acc_1",
                                "refresh_token": "ref_1",
                                "expires_in": 3600
                            })
                            .to_string(),
                        )
                    }
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });
    });
    let addr = addr_rx.recv().unwrap();

    let mut sess_cfg =
        SessionConfig::new(dir.path().join("session"), format!("Local\\GravifyDevLogin_{}", std::process::id()));
    #[cfg(not(windows))]
    {
        sess_cfg.key_store = Some(Arc::new(gravify_api::session::InMemoryKeyStore::new([0x42; 32])));
    }
    sess_cfg.accounts_base = format!("http://{addr}");
    let mgr = SessionManager::new(sess_cfg);

    let mut cfg = temp_config(&dir, Arc::new(MockSpotifyTransport::new()), false);
    cfg.backend = RuntimeBackend::Custom {
        transport: Arc::new(MockSpotifyTransport::new()),
        session: Some(mgr),
        initial_signed_in: false,
    };
    let rt = Runtime::start(cfg, || {}).unwrap();
    // Two seconds of this are waits that the server asks for. The rest is for a computer that is busy.
    let patience = Duration::from_secs(60);
    assert!(matches!(rt.events.recv_timeout(patience).unwrap(), Event::SignedOut));

    let updates = Arc::new(Mutex::new(Vec::<String>::new()));
    let u = updates.clone();
    rt.start_device_sign_in(None, move |upd| {
        let tag = match upd {
            SignInUpdate::Code(auth) => format!("code:{}", auth.user_code),
            SignInUpdate::Approved => "approved".into(),
            SignInUpdate::Failed(m) => format!("failed:{m:?}"),
        };
        u.lock().unwrap().push(tag);
    });

    assert!(matches!(rt.events.recv_timeout(patience).unwrap(), Event::SignedIn));
    let log = updates.lock().unwrap().clone();
    assert!(log.contains(&"code:ABCD-1234".to_string()), "{log:?}");
    assert!(log.contains(&"approved".to_string()), "{log:?}");
    rt.shutdown();
    let _ = server_handle.join();
}

fn pending_effects(dir: &TempDir) -> Runtime {
    let transport = Arc::new(BlockingTransport {
        entered: Notify::new(),
        release: Notify::new(),
        started: AtomicUsize::new(0),
        finished: AtomicUsize::new(0),
    });
    let rt = Runtime::start(temp_config(dir, transport.clone(), true), || {}).unwrap();
    assert!(matches!(rt.events.recv().unwrap(), Event::SignedIn));
    let fetch = Effect::Fetch(Query::Track(Uri::track("pending")));
    rt.send_all([fetch.clone(), fetch, Effect::Change(Change::Pin { uri: Uri::playlist("pending"), to: true })]);
    let deadline = Instant::now() + Duration::from_secs(3);
    while transport.started.load(Ordering::SeqCst) < 2 {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(transport.started.load(Ordering::SeqCst), 2);
    rt
}

fn assert_cancelled(events: &[Event], reason: Failure) {
    assert_eq!(events.iter().filter(|e| matches!(e, Event::Answer(_, Err(f)) if *f == reason)).count(), 2);
    assert_eq!(events.iter().filter(|e| matches!(e, Event::Changed(_, Err(f)) if *f == reason)).count(), 1);
}

#[test]
fn sign_out_settles_each_waiter_and_change_once() {
    let dir = TempDir::new().unwrap();
    let rt = pending_effects(&dir);
    rt.sign_out();
    let mut events = Vec::new();
    while !matches!(events.last(), Some(Event::SignedOut)) {
        events.push(rt.events.recv_timeout(Duration::from_secs(3)).unwrap());
    }
    assert_cancelled(&events, Failure::SignedOut);
    assert_eq!(events.len(), 4);
    rt.send(Effect::Fetch(Query::Account));
    assert!(matches!(rt.events.recv_timeout(Duration::from_secs(2)), Ok(Event::Answer(_, Err(Failure::SignedOut)))));
}

#[test]
fn shutdown_returns_unread_completions_including_cancelled_work() {
    let dir = TempDir::new().unwrap();
    let events = pending_effects(&dir).shutdown();
    assert_cancelled(&events, Failure::Other);
    assert_eq!(events.len(), 3);
}

#[test]
fn one_transfer_returns_a_result_to_each_duplicate_waiter() {
    let dir = TempDir::new().unwrap();
    let transport = Arc::new(BlockingTransport {
        entered: Notify::new(),
        release: Notify::new(),
        started: AtomicUsize::new(0),
        finished: AtomicUsize::new(0),
    });
    let rt = Runtime::start(temp_config(&dir, transport.clone(), true), || {}).unwrap();
    assert!(matches!(rt.events.recv().unwrap(), Event::SignedIn));
    let query = Query::Track(Uri::track("duplicate"));
    rt.send_all([Effect::Fetch(query.clone()), Effect::Fetch(query.clone()), Effect::Fetch(Query::Saved([].into()))]);
    assert!(matches!(rt.events.recv_timeout(Duration::from_secs(3)), Ok(Event::Answer(Query::Saved(_), Ok(_)))));
    transport.release.notify_one();
    for _ in 0..2 {
        assert!(matches!(rt.events.recv_timeout(Duration::from_secs(3)), Ok(Event::Answer(q, Ok(_))) if q == query));
    }
    assert_eq!(transport.started.load(Ordering::SeqCst), 1);
    assert!(rt.shutdown().is_empty());
}

#[test]
fn unauthorized_effect_closes_session_and_rejects_new_writes() {
    let dir = TempDir::new().unwrap();
    let transport = Arc::new(StatusCountingTransport { status: 401, calls: AtomicUsize::new(0) });
    let rt = Runtime::start(temp_config(&dir, transport.clone(), true), || {}).unwrap();
    assert!(matches!(rt.events.recv().unwrap(), Event::SignedIn));
    rt.send(Effect::Fetch(Query::Track(Uri::track("expired"))));
    assert!(matches!(rt.events.recv_timeout(Duration::from_secs(3)), Ok(Event::Answer(_, Err(Failure::SignedOut)))));
    assert!(matches!(rt.events.recv_timeout(Duration::from_secs(3)), Ok(Event::SignedOut)));
    rt.send(Effect::Change(Change::Pin { uri: Uri::playlist("pending"), to: false }));
    assert!(matches!(rt.events.recv_timeout(Duration::from_secs(3)), Ok(Event::Changed(_, Err(Failure::SignedOut)))));
    assert_eq!(transport.calls.load(Ordering::SeqCst), 1);
    assert!(rt.shutdown().is_empty());
}

#[test]
fn unavailable_operations_fail_once_without_sending_requests() {
    let dir = TempDir::new().unwrap();
    let transport = Arc::new(StatusCountingTransport { status: 403, calls: AtomicUsize::new(0) });
    let rt = Runtime::start(temp_config(&dir, transport.clone(), true), || {}).unwrap();
    assert!(matches!(rt.events.recv().unwrap(), Event::SignedIn));
    for change in [
        // Nobody knows the chosen file.
        Change::Cover { playlist: Uri::playlist("example"), handle: Some(1) },
        Change::Timer(gravify_state::dialogs::SleepTimer::Off),
    ] {
        rt.send(Effect::Change(change.clone()));
        assert!(
            matches!(rt.events.recv_timeout(Duration::from_secs(3)), Ok(Event::Changed(c, Err(Failure::Other))) if c == change)
        );
    }
    assert_eq!(transport.calls.load(Ordering::SeqCst), 0);
    assert!(rt.shutdown().is_empty());
}

#[test]
fn jam_status_can_finish_during_an_account_write_without_releasing_the_next_write() {
    use gravify_model::jam::{Reply, Request};
    #[derive(Default)]
    struct Overlap {
        started: AtomicBool,
        release: Notify,
        finished: AtomicBool,
        overlapped: AtomicBool,
    }
    #[async_trait]
    impl Transport for Overlap {
        async fn send(&self, request: TransportRequest) -> Result<TransportResponse, ApiError> {
            if request.url.ends_with("/jam_status") {
                return Ok(TransportResponse { status: 404, content_type: None, headers: Vec::new(), body: vec![] });
            }
            if request.url.contains("/social-connect/") {
                self.overlapped.store(!self.finished.load(Ordering::SeqCst), Ordering::SeqCst);
                return Ok(TransportResponse { status: 204, content_type: None, headers: Vec::new(), body: vec![] });
            }
            self.started.store(true, Ordering::SeqCst);
            self.release.notified().await;
            self.finished.store(true, Ordering::SeqCst);
            Err(ApiError::Decode("test".into()))
        }
    }
    let dir = TempDir::new().unwrap();
    let transport = Arc::new(Overlap::default());
    let rt = Runtime::start(temp_config(&dir, transport.clone(), true), || {}).unwrap();
    assert!(matches!(rt.events.recv().unwrap(), Event::SignedIn));
    rt.send_all([
        Effect::Change(Change::Pin { uri: Uri::playlist("one"), to: true }),
        Effect::Jam(1, Request::End("room".into())),
        Effect::Jam(2, Request::Status("desk".into())),
    ]);
    wait_for_event(&rt, Duration::from_secs(5), |e| matches!(e, Event::Jam(2, Ok(Reply::Status(None, _)))));
    transport.release.notify_one();
    let events = rt.shutdown();
    assert!(transport.started.load(Ordering::SeqCst));
    assert!(!transport.overlapped.load(Ordering::SeqCst));
    assert!(events.iter().any(|e| matches!(e, Event::Jam(1, Ok(Reply::Done)))));
}

/// Notes when each write starts and ends. The first one takes longest.
struct SlowFirstWrite {
    log: Mutex<Vec<String>>,
}

#[async_trait]
impl Transport for SlowFirstWrite {
    async fn send(&self, _: TransportRequest) -> Result<TransportResponse, ApiError> {
        let first = {
            let mut log = self.log.lock().unwrap();
            log.push("start".into());
            log.len() == 1
        };
        tokio::time::sleep(Duration::from_millis(if first { 150 } else { 1 })).await;
        self.log.lock().unwrap().push("end".into());
        Err(ApiError::Decode("not needed here".into()))
    }
}

#[test]
fn writes_go_out_one_after_another_and_are_finished_before_the_program_closes() {
    let dir = TempDir::new().unwrap();
    let transport = Arc::new(SlowFirstWrite { log: Mutex::default() });
    let rt = Runtime::start(temp_config(&dir, transport.clone(), true), || {}).unwrap();
    assert!(matches!(rt.events.recv().unwrap(), Event::SignedIn));
    let pin = |to| Change::Pin { uri: Uri::playlist("one"), to };
    rt.send_all([true, false, true].map(|to| Effect::Change(pin(to))));
    let answered: Vec<_> = rt
        .shutdown()
        .into_iter()
        .map(|e| if let Event::Changed(Change::Pin { to, .. }, _) = e { to } else { panic!("{e:?}") })
        .collect();
    assert_eq!(answered, [true, false, true]);
    assert_eq!(*transport.log.lock().unwrap(), ["start", "end", "start", "end", "start", "end"]);
}

#[test]
fn non_spotify_or_non_offline_network_error_does_not_put_app_offline() {
    struct FailTransport {
        offline: AtomicBool,
    }
    #[async_trait]
    impl Transport for FailTransport {
        async fn send(&self, _req: TransportRequest) -> Result<TransportResponse, ApiError> {
            if self.offline.load(Ordering::SeqCst) {
                Err(ApiError::Offline("network unreachable".into()))
            } else {
                Err(ApiError::Network("timed out".into()))
            }
        }
    }
    let dir = TempDir::new().unwrap();
    let transport = Arc::new(FailTransport { offline: AtomicBool::new(true) });
    let rt = Runtime::start(temp_config(&dir, transport.clone(), true), || {}).unwrap();
    assert!(matches!(rt.events.recv_timeout(Duration::from_secs(2)).unwrap(), Event::SignedIn));

    // Even an Offline error on a non-Spotify host must NOT put the app offline.
    let res = rt.handle().block_on(rt.client().transport().send(TransportRequest::get("https://spotify.link/abc")));
    assert!(matches!(res, Err(ApiError::Offline(_))));
    assert!(
        rt.events.recv_timeout(Duration::from_millis(100)).is_err(),
        "failed request to non-Spotify host must not emit Event::Online(false)"
    );

    // Non-offline network error (e.g. timeout/reset) to Spotify: must NOT put the app offline.
    transport.offline.store(false, Ordering::SeqCst);
    rt.send(Effect::Fetch(Query::Track(Uri::track("t1"))));
    let ev = rt.events.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(matches!(ev, Event::Answer(_, Err(Failure::Other))), "expected Failure::Other, got {ev:?}");
    assert!(
        rt.events.recv_timeout(Duration::from_millis(100)).is_err(),
        "non-offline network error must not emit Event::Online(false)"
    );
}

#[test]
fn offline_spotify_recovers_online_by_itself() {
    let dir = TempDir::new().unwrap();
    let transport = Arc::new(FlakyNetworkTransport { offline: AtomicBool::new(true) });
    let mut cfg = temp_config(&dir, transport.clone(), true);
    cfg.offline_probe_delay = Duration::from_millis(25);
    cfg.offline_probe_max_delay = Duration::from_millis(50);
    let rt = Runtime::start(cfg, || {}).unwrap();
    assert!(matches!(rt.events.recv_timeout(Duration::from_secs(2)).unwrap(), Event::SignedIn));

    rt.send(Effect::Fetch(Query::Track(Uri::track("t1"))));
    let mut saw_offline = false;
    let mut saw_err = false;
    for _ in 0..2 {
        match rt.events.recv_timeout(Duration::from_secs(2)).unwrap() {
            Event::Online(false) => saw_offline = true,
            Event::Answer(_, Err(Failure::Offline)) => saw_err = true,
            other => panic!("unexpected: {other:?}"),
        }
    }
    assert!(saw_offline && saw_err);

    // Network comes back; without any further user query, the runtime probes and emits Event::Online(true).
    transport.offline.store(false, Ordering::SeqCst);
    assert!(matches!(rt.events.recv_timeout(Duration::from_secs(2)).unwrap(), Event::Online(true)));
}

/// The address of the probe answers, the one of the songs cannot be reached.
#[derive(Default)]
struct HalfReachable {
    probes: AtomicUsize,
}

#[async_trait]
impl Transport for HalfReachable {
    async fn send(&self, req: TransportRequest) -> Result<TransportResponse, ApiError> {
        if matches!(req.auth, AuthMode::None) {
            self.probes.fetch_add(1, Ordering::SeqCst);
            return Ok(TransportResponse { status: 200, content_type: None, headers: vec![], body: vec![] });
        }
        Err(ApiError::Offline("no such host".into()))
    }
}

#[test]
fn an_address_that_never_answers_does_not_keep_the_probe_busy() {
    let dir = TempDir::new().unwrap();
    let transport = Arc::new(HalfReachable::default());
    let mut cfg = temp_config(&dir, transport.clone(), true);
    cfg.offline_probe_delay = Duration::from_millis(20);
    cfg.offline_probe_max_delay = Duration::from_millis(400);
    let rt = Runtime::start(cfg, || {}).unwrap();
    let query = Effect::Fetch(Query::Track(Uri::track("t1")));
    rt.send(query.clone());
    let end = Instant::now() + Duration::from_millis(1500);
    while let Ok(event) = rt.events.recv_timeout(end.saturating_duration_since(Instant::now())) {
        // The interface asks again as soon as it is told that the connection is back.
        if matches!(event, Event::Online(true)) {
            rt.send(query.clone());
        }
    }
    // 20, 40, 80, 160, 320 and then every 400 ms. With a rhythm that starts again it would be some seventy.
    let probes = transport.probes.load(Ordering::SeqCst);
    assert!((2..=8).contains(&probes), "{probes} probes");
}

/// A keyring that is locked until the person at the dialog answers.
struct LockedStore {
    inner: InMemoryKeyStore,
    open: AtomicBool,
    dialogs: AtomicUsize,
    answer: Mutex<Option<tokio::sync::oneshot::Receiver<bool>>>,
}

impl LockedStore {
    fn check(&self) -> Result<(), ApiError> {
        self.open.load(Ordering::SeqCst).then_some(()).ok_or(ApiError::NoSecureStorage("locked".into()))
    }
}

#[async_trait]
impl SecretKeyStore for LockedStore {
    fn load_key(&self) -> Result<Option<[u8; 32]>, ApiError> {
        self.check()?;
        self.inner.load_key()
    }

    fn load_or_create_key(&self) -> Result<[u8; 32], ApiError> {
        self.check()?;
        self.inner.load_or_create_key()
    }

    async fn unlock(&self, _: Duration) -> Result<(), ApiError> {
        self.dialogs.fetch_add(1, Ordering::SeqCst);
        let answer = self.answer.lock().unwrap().take().expect("one dialog");
        self.open.store(answer.await.unwrap_or(false), Ordering::SeqCst);
        self.check()
    }
}

#[test]
fn a_locked_keyring_does_not_hold_up_the_start() {
    for unlocks in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let (person, answer) = tokio::sync::oneshot::channel();
        let store = Arc::new(LockedStore {
            inner: InMemoryKeyStore::random(),
            open: AtomicBool::new(true),
            dialogs: AtomicUsize::new(0),
            answer: Mutex::new(Some(answer)),
        });
        let mut session =
            SessionConfig::new(dir.path(), format!("Local\\GravifyTestUnlock{unlocks}{}", std::process::id()));
        session.key_store = Some(store.clone());
        let stored = StoredSession {
            access_token: SecretString::new("made-up-access"),
            refresh_token: SecretString::new("made-up-refresh"),
            username: Some("somebody".into()),
            ..Default::default()
        };
        let tokio = tokio::runtime::Runtime::new().unwrap();
        tokio.block_on(SessionManager::new(session.clone()).save_session(stored)).unwrap();
        let file = std::fs::read(session.session_path()).unwrap();
        store.open.store(false, Ordering::SeqCst);

        let mut cfg = RuntimeConfig::live(session.clone());
        cfg.settings_path = dir.path().join("settings.json");
        cfg.pictures.cache_dir = dir.path().join("pictures");
        cfg.watch_network = false;
        // The start returns while the dialog is open, and nobody is called signed out yet.
        let rt = Runtime::start(cfg, || {}).unwrap();
        assert!(rt.events.recv_timeout(Duration::from_millis(300)).is_err());
        person.send(unlocks).unwrap();
        let first = rt.events.recv_timeout(Duration::from_secs(10)).unwrap();
        if unlocks {
            assert!(matches!(first, Event::SignedIn), "{first:?}");
            assert_eq!(rt.username().as_deref(), Some("somebody"));
        } else {
            assert!(matches!(first, Event::SignedOut), "{first:?}");
        }
        assert_eq!(store.dialogs.load(Ordering::SeqCst), 1);
        rt.shutdown();
        assert_eq!(std::fs::read(session.session_path()).unwrap(), file);
    }
}
