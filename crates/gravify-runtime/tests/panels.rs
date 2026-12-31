//! Desktop bridge payloads are rewrapped in the HTTP envelopes in memory.
use async_trait::async_trait;
use gravify_api::{ApiError, ReplayTransport, SnapshotSource, Transport, TransportRequest, TransportResponse};
use gravify_model::Uri;
use gravify_runtime::{Runtime, RuntimeConfig};
use gravify_state::{Answer, Effect, Event, Query};
use prost::Message;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tempfile::TempDir;

#[derive(Message)]
struct Bridge {
    #[prost(message, repeated, tag = "1")]
    entries: Vec<Extension>,
}
#[derive(Message)]
struct Extension {
    #[prost(string, tag = "1")]
    uri: String,
    #[prost(uint32, tag = "2")]
    kind: u32,
    #[prost(bytes, tag = "3")]
    any: Vec<u8>,
}

#[derive(Message)]
struct MetadataRequest {
    #[prost(message, repeated, tag = "2")]
    items: Vec<Item>,
}
#[derive(Message)]
struct Item {
    #[prost(string, tag = "1")]
    uri: String,
    #[prost(message, repeated, tag = "2")]
    queries: Vec<Kind>,
}
#[derive(Message)]
struct Kind {
    #[prost(uint32, tag = "1")]
    kind: u32,
}

#[derive(Message)]
struct CanvasRequest {
    #[prost(message, required, tag = "1")]
    item: Item,
}

fn blob(tag: u32, bytes: impl AsRef<[u8]>) -> Vec<u8> {
    let mut buf = Vec::new();
    prost::encoding::bytes::encode(tag, &bytes.as_ref().to_vec(), &mut buf);
    buf
}
fn num(tag: u32, value: u32) -> Vec<u8> {
    let mut buf = Vec::new();
    prost::encoding::uint32::encode(tag, &value, &mut buf);
    buf
}
fn part(bytes: &[u8], path: &[u32]) -> Option<Vec<u8>> {
    use prost::encoding::{decode_key, skip_field, DecodeContext, WireType};
    let mut current = bytes.to_vec();
    for &target in path {
        let mut reader = current.as_slice();
        loop {
            let (tag, ty) = decode_key(&mut reader).ok()?;
            if tag == target && ty == WireType::LengthDelimited {
                let mut next = Vec::new();
                prost::encoding::bytes::merge(ty, &mut next, &mut reader, DecodeContext::default()).ok()?;
                current = next;
                break;
            }
            skip_field(ty, tag, &mut reader, DecodeContext::default()).ok()?;
        }
    }
    Some(current)
}

#[derive(Default)]
struct Panels {
    metadata: HashMap<(String, u32), Vec<u8>>,
    canvas: Option<(String, String)>,
    replay: Option<ReplayTransport>,
}

fn response(body: Vec<u8>) -> Result<TransportResponse, ApiError> {
    Ok(TransportResponse { status: 200, content_type: None, headers: Vec::new(), body })
}

#[async_trait]
impl Transport for Panels {
    async fn send(&self, req: TransportRequest) -> Result<TransportResponse, ApiError> {
        assert_eq!(req.method.as_str(), "POST");
        let body = req.body.as_deref().unwrap();
        if req.url.ends_with("/extended-metadata/v0/extended-metadata") {
            let query = MetadataRequest::decode(body).unwrap();
            let mut result = Vec::new();
            for item in query.items {
                let keys = item.queries.iter().map(|k| k.kind).collect::<Vec<_>>();
                if item.uri.starts_with("spotify:playlist:") {
                    assert_eq!(keys, [205])
                } else {
                    assert!(matches!(keys.as_slice(), [179, 216] | [178, 179] | [178, 179, 216] | [237]));
                }
                for kind in keys {
                    if let Some(any) = self.metadata.get(&(item.uri.clone(), kind)) {
                        let entry = [blob(2, &item.uri), blob(3, any)].concat();
                        result.extend(blob(2, [num(2, kind), blob(3, entry)].concat()));
                    }
                }
            }
            return response(result);
        }
        if req.url.ends_with("/canvaz-cache/v0/canvases") {
            assert!(req
                .headers
                .iter()
                .any(|(k, v)| k.eq_ignore_ascii_case("content-type") && v == "application/x-protobuf"));
            let entity = CanvasRequest::decode(body).unwrap().item.uri;
            let Some((uri, url)) = &self.canvas else { return response(Vec::new()) };
            assert!(&entity == uri);
            let mut out =
                blob(1, [blob(2, "https://example.invalid/other.mp4"), blob(5, "spotify:track:other")].concat());
            out.extend(blob(1, [blob(2, url), blob(5, uri)].concat()));
            return response(out);
        }
        if req.url.ends_with("/listening-activity/v1/feed") {
            assert!(serde_json::from_slice::<Value>(body).unwrap() == json!({"unused":true,"resultLimit":100}));
            if let Some(r) = &self.replay {
                return r.send(req).await;
            }
            return response(serde_json::to_vec(&json!({"entities":[
                {"followEntity":{"uri":"spotify:user:one","activity":{"entityUri":"spotify:track:song","contextUri":"spotify:playlist:hidden","isPlaying":false,"timestamp":"2026-10-12T12:30:00.100Z"}}},
                {"userEntity":{"uri":"spotify:user:two","activity":{"entityUri":"spotify:track:song","contextUri":"spotify:playlist:allowed","isPlaying":true,"timestamp":"2026-10-11T12:30:00Z"}}},
                {"followEntity":{"uri":"spotify:user:invalid","activity":{}}}
            ]})).unwrap());
        }
        if req.operation.as_deref() == Some("fetchExtractedColors") {
            if let Some(r) = &self.replay {
                return r.send(req).await;
            }
            return response(
                serde_json::to_vec(&json!({"data":{"extractedColors":[
                    {"colorRaw":{"hex":"#383030"},"colorDark":{"hex":"#101010"},"colorLight":{"hex":"#f0f0f0"}}]}}))
                .unwrap(),
            );
        }
        if req.operation.as_deref() == Some("getDynamicColorsByUris") {
            if let Some(r) = &self.replay {
                return r.send(req).await;
            }
            assert_eq!(req.variables, Some(json!({"imageUris":["https://example.invalid/cover"]})));
            let set = json!({
                "backgroundBase":{"red":40,"green":50,"blue":60},
                "textBase":{"red":255,"green":255,"blue":255},
                "textSubdued":{"red":170,"green":180,"blue":190}
            });
            return response(
                serde_json::to_vec(&json!({"data":{"dynamicColors":[{"bestFit":"DARK","dark":{
                        "minContrast":{"backgroundBase":{"red":90,"green":91,"blue":92}},"higherContrast":set}}]}}))
                .unwrap(),
            );
        }
        assert!(req.operation.as_deref() == Some("npvV2TrackSupplementalSections"));
        if let Some(r) = &self.replay {
            return r.send(req).await;
        }
        assert!(
            req.variables
                == Some(json!({"trackUri":"spotify:track:song","enableRelatedVideos":true,"enableAiDisclosure":false}))
        );
        response(serde_json::to_vec(&json!({"data":{"trackUnion":{
            "relatedVideos":{"items":[{"trackOfVideo":{"data":{"uri":"spotify:track:video"}}}]},
            "artists":{"items":[{"id":"onstage","goods":{"concerts":{"items":[{"data":{"title":"Live","uri":"spotify:concert:example","startDateIsoString":"2030-04-23T20:00+02:00","location":{"city":"City","name":"Venue"}}}]}}}]},
            "merch":{"items":[{"uri":"spotify:merch:example","nameV2":"Shirt","url":"https://example.invalid/shirt"}]}
        }}})).unwrap())
    }
}

fn run(panels: Panels, dir: &TempDir) -> Runtime {
    let mut cfg = RuntimeConfig::custom(Arc::new(panels), true);
    cfg.settings_path = dir.path().join("settings.json");
    cfg.pictures.cache_dir = dir.path().join("pictures");
    let rt = Runtime::start(cfg, || {}).unwrap();
    assert!(matches!(rt.events.recv(), Ok(Event::SignedIn)));
    rt
}

fn fetch(rt: &Runtime, query: Query) -> Answer {
    rt.send(Effect::Fetch(query.clone()));
    let Ok(Event::Answer(q, Ok(answer))) = rt.events.recv_timeout(Duration::from_secs(10)) else {
        panic!("missing panel answer")
    };
    assert!(q == query);
    answer
}

#[test]
fn activity_orders_friends_and_falls_back_to_the_album_for_unviewable_contexts() {
    let mut panels = Panels::default();
    let data = &mut panels.metadata;
    for (uri, name) in [("spotify:user:one", "One"), ("spotify:user:two", "Two")] {
        data.insert((uri.into(), 178), blob(2, blob(2, name)));
    }
    let album = [blob(1, "Record"), blob(2, "spotify:album:record")].concat();
    let artist = [blob(1, "Band"), blob(2, "spotify:artist:band")].concat();
    data.insert(
        ("spotify:track:song".into(), 178),
        blob(2, [blob(2, "Song"), blob(4, album), blob(5, artist)].concat()),
    );
    let image = blob(1, blob(1, "https://example.invalid/image"));
    data.insert(("spotify:track:song".into(), 179), blob(2, blob(1, blob(1, image))));
    for (uri, can_view) in [("spotify:playlist:allowed", 1), ("spotify:playlist:hidden", 0)] {
        data.insert(
            (uri.into(), 205),
            blob(2, [blob(3, "Playlist"), blob(9, num(1, can_view)), blob(23, "chart")].concat()),
        );
    }
    let dir = TempDir::new().unwrap();
    let rt = run(panels, &dir);
    let Answer::FriendActivity(rows) = fetch(&rt, Query::FriendActivity) else { panic!() };
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].playing, Some(true));
    assert_eq!(rows[0].user.name.as_ref(), "Two");
    assert_eq!(rows[0].track.artist_names(), "Band");
    assert_eq!(rows[0].track.images.len(), 1);
    assert_eq!(rows[0].context.as_ref().unwrap().uri, Uri::playlist("allowed"));
    assert_eq!(rows[1].context.as_ref().unwrap().uri, Uri::album("record"));
    assert!(rows[0].age_ms > rows[1].age_ms);
}

#[test]
fn the_shape_of_a_song_comes_from_its_waveform_and_some_songs_have_none() {
    let mut panels = Panels::default();
    let bands = |loud: u32| [3, 4, 5].map(|band| num(band, loud)).concat();
    let wave = [num(1, 44_100), num(2, 1000), bands(10).repeat(60), bands(90).repeat(60)].concat();
    panels.metadata.insert(("spotify:track:known".into(), 237), blob(2, wave));
    let dir = TempDir::new().unwrap();
    let rt = run(panels, &dir);
    let Answer::Shape(Some(shape)) = fetch(&rt, Query::Shape(Uri::track("known"))) else { panic!() };
    assert_eq!((shape.len(), shape[50], shape[350]), (400, 0, 255));
    assert!(matches!(fetch(&rt, Query::Shape(Uri::track("unknown"))), Answer::Shape(None)));
}

#[test]
fn now_playing_cards_and_canvas_media_are_returned_without_downloading_media() {
    let mut panels = Panels {
        canvas: Some(("spotify:track:song".into(), "https://canvaz.scdn.co/path/test.cnvs.mp4".into())),
        ..Default::default()
    };
    let image = blob(1, blob(1, "https://example.invalid/cover"));
    panels.metadata.insert(("spotify:track:song".into(), 179), blob(2, blob(1, blob(1, image))));
    let relation = [blob(1, "spotify:track:audio"), blob(2, blob(5, []))].concat();
    panels.metadata.insert(("spotify:track:song".into(), 216), blob(2, blob(1, relation)));
    panels.metadata.insert(("spotify:track:audio".into(), 178), blob(2, blob(2, "Audio")));
    let author = [blob(1, "Writer"), blob(2, "spotify:author:writer")].concat();
    panels.metadata.insert(("spotify:chapter:one".into(), 178), blob(2, blob(5, author)));
    panels.metadata.insert(("spotify:track:video".into(), 178), blob(2, blob(2, "Video")));
    let dir = TempDir::new().unwrap();
    let rt = run(panels, &dir);
    let Answer::NowPlaying(np) = fetch(&rt, Query::NowPlaying(Uri::track("song"))) else { panic!() };
    assert_eq!(np.related_videos[0].title.as_ref(), "Video");
    assert_eq!(np.related_audio[0].title.as_ref(), "Audio");
    assert_eq!(np.alternate, Some(Uri::track("audio")));
    let palette = np.palette.unwrap();
    assert_eq!((palette.background.r, palette.text.g, palette.subdued.b), (40, 255, 190));
    let Answer::NowPlaying(book) = fetch(&rt, Query::NowPlaying(Uri::parse("spotify:chapter:one").unwrap())) else {
        panic!()
    };
    assert_eq!(book.author.unwrap().title.as_ref(), "Writer");
    assert_eq!(&*np.tour.as_ref().unwrap().concerts[0].title, "Live");
    assert_eq!(np.merch[0].title.as_ref(), "Shirt");
    assert_eq!(np.merch_links[&np.merch[0].uri].as_ref(), "https://example.invalid/shirt");
    let Answer::Shades(Some(header)) = fetch(&rt, Query::Shades("https://example.invalid/cover".into())) else {
        panic!()
    };
    assert_eq!([header.top.r, header.bottom.g, header.quiet.unwrap().b], [90, 50, 190]);
    let Answer::Tint(Some(tint)) = fetch(&rt, Query::Tint("https://example.invalid/cover".into())) else { panic!() };
    assert_eq!([tint.r, tint.g, tint.b], [56, 48, 48]);
    let Answer::Canvas(Some(c)) = fetch(&rt, Query::Canvas(Uri::track("song"))) else { panic!() };
    assert_eq!(c.url.as_ref(), "https://canvaz.scdn.co/path/test.cnvs.mp4");
    assert!(c.poster.is_empty(), "a clip URL alone must not create a poster request");
    assert!(matches!(fetch(&rt, Query::Canvas(Uri::episode("episode"))), Answer::Canvas(None)));
}

#[test]
fn only_the_video_with_the_correct_audio_relation_is_an_alternate() {
    for (target, expected) in [("other", None), ("song", Some(Uri::track("video")))] {
        let mut panels = Panels::default();
        let relation = [blob(1, format!("spotify:track:{target}")), blob(2, blob(5, []))].concat();
        panels.metadata.insert(("spotify:track:video".into(), 216), blob(2, blob(1, relation)));
        let dir = TempDir::new().unwrap();
        let rt = run(panels, &dir);
        let Answer::NowPlaying(np) = fetch(&rt, Query::NowPlaying(Uri::track("song"))) else { panic!() };
        assert!(np.palette.is_none());
        assert_eq!(np.alternate, expected);
    }
}

#[test]
#[ignore = "requires local recording"]
fn panel_replay_counts_only() {
    let path =
        std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join("GravifyLab/snapshot/2026-12-29");
    let replay = ReplayTransport::open(path).unwrap_or_else(|_| panic!("recording unavailable"));
    let target = replay
        .entries()
        .iter()
        .find(|e| e.operation.as_deref() == Some("npvV2TrackSupplementalSections") && e.status == 200)
        .unwrap();
    let track = Uri::from_api(target.variables.as_ref().unwrap()["trackUri"].as_str().unwrap()).unwrap();
    let mut panels = Panels::default();
    // Only retain metadata extensions. The bridge and HTTP use the same Any payload.
    for entry in replay.entries().iter().filter(|e| {
        e.source == SnapshotSource::Bridge
            && e.operation.as_deref() == Some("spotify.mdata_esperanto.proto.MetadataService.Observe")
    }) {
        let Ok(data) = replay.replay_bridge(&entry.url) else { continue };
        let Ok(batch) = Bridge::decode(data.body.as_slice()) else { continue };
        for row in batch.entries {
            if !matches!(row.kind, 178 | 179 | 205) || row.any.is_empty() {
                continue;
            }
            if panels.canvas.is_none() && row.kind == 179 && row.uri.starts_with("spotify:track:") {
                if let Some(video) = part(&row.any, &[2, 4, 1, 1, 1]).and_then(|b| String::from_utf8(b).ok()) {
                    if video.starts_with("https://") && video.ends_with(".mp4") {
                        panels.canvas = Some((row.uri.clone(), video));
                    }
                }
            }
            panels.metadata.insert((row.uri, row.kind), row.any);
        }
    }
    let canvas = Uri::from_api(&panels.canvas.as_ref().expect("missing recorded visual metadata").0).unwrap();
    panels.replay = Some(replay);
    let dir = TempDir::new().unwrap();
    let rt = run(panels, &dir);
    let Answer::FriendActivity(rows) = fetch(&rt, Query::FriendActivity) else { panic!() };
    let named = rows.iter().filter(|r| !r.track.name.is_empty() && !r.user.name.is_empty()).count();
    println!("activity rows={} named={named}", rows.len());
    assert!(named > 0);
    let Answer::NowPlaying(np) = fetch(&rt, Query::NowPlaying(track)) else { panic!() };
    println!(
        "related videos={} concerts={} merch={}",
        np.related_videos.len(),
        np.tour.as_ref().map_or(0, |t| t.concerts.len()),
        np.merch.len()
    );
    assert!(!np.related_videos.is_empty());
    let Answer::Canvas(Some(c)) = fetch(&rt, Query::Canvas(canvas)) else { panic!() };
    assert!(c.poster.is_empty());
    println!("canvas posters={}", c.poster.len());
}
