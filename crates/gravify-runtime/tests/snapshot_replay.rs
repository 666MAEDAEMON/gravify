//! Offline decoding check. Replay uses the recording's feature flags and profile limits.
//! Playlists were recorded as bridge messages, not as fetchPlaylist responses.

use async_trait::async_trait;
use gravify_api::transport::{ReplayTransport, SnapshotSource, Transport, TransportRequest, TransportResponse};
use gravify_api::ApiError;
use gravify_model::{SearchTab, Uri};
use gravify_runtime::{Runtime, RuntimeConfig};
use gravify_state::{Answer, Effect, Event, Query};
use prost::Message;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tempfile::TempDir;

#[derive(Message)]
struct Get {
    #[prost(message, optional, tag = "2")]
    page: Option<Page>,
}
#[derive(Message)]
struct Page {
    #[prost(message, repeated, tag = "1")]
    rows: Vec<Row>,
    #[prost(message, optional, tag = "2")]
    header: Option<Header>,
}
#[derive(Message)]
struct Header {
    #[prost(message, optional, tag = "1")]
    meta: Option<Meta>,
}
#[derive(Message)]
struct Meta {
    #[prost(string, tag = "1")]
    uri: String,
    #[prost(string, tag = "2")]
    name: String,
}
#[derive(Message)]
struct Row {
    #[prost(string, tag = "18")]
    uri: String,
}

fn bridge_page(replay: &ReplayTransport) -> Option<(Uri, TransportResponse)> {
    for entry in replay.entries().iter().filter(|e| {
        e.source == SnapshotSource::Bridge
            && e.operation.as_deref() == Some("spotify.playlist_esperanto.proto.PlaylistDataService.Get")
    }) {
        let Ok(mut response) = replay.replay_bridge(&entry.url) else { continue };
        let Some(page) = Get::decode(response.body.as_slice()).ok().and_then(|get| get.page) else { continue };
        let Some(meta) = page.header.and_then(|h| h.meta) else { continue };
        if !meta.uri.starts_with("spotify:playlist:") {
            continue;
        }
        let items: Vec<_> = page
            .rows
            .iter()
            .filter(|row| row.uri.starts_with("spotify:track:"))
            .map(|row| json!({"itemV2":{"data":{"__typename":"Track","uri":row.uri}}}))
            .collect();
        if items.is_empty() {
            continue;
        }
        let uri = Uri::from_api(&meta.uri)?;
        response.body = serde_json::to_vec(&json!({"data":{"playlistV2":{
            "__typename":"Playlist","uri":meta.uri,"name":meta.name,
            "content":{"totalCount":items.len(),"items":items}
        }}}))
        .ok()?;
        response.content_type = Some("application/json".into());
        return Some((uri, response));
    }
    None
}

struct Snapshot {
    replay: ReplayTransport,
    playlist: Uri,
    page: TransportResponse,
    profile: url::Url,
}

#[async_trait]
impl Transport for Snapshot {
    async fn send(&self, mut req: TransportRequest) -> Result<TransportResponse, ApiError> {
        if let Some(vars) = &req.variables {
            if req.operation.as_deref() == Some("fetchPlaylist") && vars["uri"] == self.playlist.as_str() {
                return Ok(self.page.clone());
            }
            // Keep the requested operation, entity and pagination. Match recorded flags only in this test.
            if let Some(recorded) = self
                .replay
                .entries()
                .iter()
                .filter(|e| e.status == 200 && e.operation == req.operation)
                .filter_map(|e| e.variables.as_ref())
                .find(|v| ["uri", "searchTerm", "offset", "limit", "timeZone", "facet"].iter().all(|k| v[k] == vars[k]))
            {
                req.variables = Some(recorded.clone());
            }
        } else if url::Url::parse(&req.url).is_ok_and(|u| u.path() == self.profile.path()) {
            req.url = self.profile.to_string();
        }
        self.replay.send(req).await
    }
}

#[test]
#[ignore = "requires the local offline snapshot"]
fn loads_core_pages_from_offline_snapshot_counts_only() {
    let path = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join("GravifyLab/snapshot/2026-12-29");
    let replay = ReplayTransport::open(path).unwrap_or_else(|_| panic!("snapshot unavailable"));
    let (playlist, page) = bridge_page(&replay).expect("no recorded playlist with tracks");
    let vars = |op: &str| -> &Value {
        replay
            .entries()
            .iter()
            .filter(|e| e.status == 200 && e.operation.as_deref() == Some(op))
            .filter_map(|e| e.variables.as_ref())
            .find(|v| v["offset"].as_u64().unwrap_or_default() == 0)
            .expect("missing recorded operation")
    };
    let home = vars("home");
    let timezone = home["timeZone"].as_str().map(String::from);
    let profile = replay
        .entries()
        .iter()
        .filter(|e| e.status == 200)
        .filter_map(|e| url::Url::parse(&e.url).ok())
        .find(|url| {
            url.path().strip_prefix("/user-profile-view/v3/profile/").is_some_and(|p| !p.is_empty() && !p.contains('/'))
                && url.query_pairs().any(|(k, v)| k == "playlist_limit" && v == "10")
        })
        .expect("missing profile");
    let name =
        percent_encoding::percent_decode_str(profile.path().rsplit('/').next().unwrap()).decode_utf8().ok().unwrap();
    let queries = [
        Query::Home(home["facet"].as_str().filter(|s| !s.is_empty()).map(Into::into)),
        Query::Playlist(playlist.clone(), 0),
        Query::Album(Uri::from_api(vars("getAlbum")["uri"].as_str().unwrap()).unwrap(), 0),
        Query::Artist(Uri::from_api(vars("queryArtistOverview")["uri"].as_str().unwrap()).unwrap()),
        Query::Search(vars("searchTracks")["searchTerm"].as_str().unwrap().into(), SearchTab::Tracks, 0),
        Query::Profile(name.as_ref().into()),
    ];
    let dir = TempDir::new().unwrap();
    let mut cfg = RuntimeConfig::custom(Arc::new(Snapshot { replay, playlist, page, profile }), true);
    cfg.settings_path = dir.path().join("settings.json");
    cfg.pictures.cache_dir = dir.path().join("pictures");
    cfg.time_zone = timezone;
    let rt = Runtime::start(cfg, || {}).unwrap();
    assert!(matches!(rt.events.recv_timeout(Duration::from_secs(2)), Ok(Event::SignedIn)));
    for query in queries {
        rt.send(Effect::Fetch(query.clone()));
        let Ok(Event::Answer(q, Ok(answer))) = rt.events.recv_timeout(Duration::from_secs(10)) else {
            panic!("snapshot answer missing")
        };
        assert!(q == query);
        match answer {
            Answer::Home(h) => println!("home sections={}", h.sections.len()),
            Answer::Playlist(p) => println!("playlist rows={}", p.items.len()),
            Answer::AlbumPage(a) => println!("album tracks={}", a.tracks.len()),
            Answer::ArtistDetails(a) => println!("artist top tracks={}", a.top_tracks.len()),
            Answer::Search(s) => println!("search tracks={}", s.tracks.items.len()),
            Answer::Profile(p) => println!("profile public playlists={}", p.public_playlists.items.len()),
            _ => panic!("wrong answer"),
        }
    }
}
