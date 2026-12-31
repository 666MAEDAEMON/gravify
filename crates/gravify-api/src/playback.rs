//! Requests the player needs: the songs of a context, what goes on after it, and names for many songs at once.

use crate::client::ensure_http_ok;
use crate::error::ApiError;
use crate::operations::{OperationKind, PersistedOperation};
use crate::{parsers, wire, SpotifyClient, TransportRequest};
use gravify_model::{PlaylistItemContent, Track, Uri, UriKind};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::Arc;

const DECORATE: &str = "383de00240775c39a6afe0b1055dc562b2a3930894201f9762f3fc32a74971c7";
pub const OP_DECORATE_TRACKS: PersistedOperation =
    PersistedOperation { name: "decorateContextTracks", kind: OperationKind::Query, sha256: DECORATE };
pub const OP_DECORATE_EPISODES: PersistedOperation =
    PersistedOperation { name: "decorateContextEpisodesOrChapters", kind: OperationKind::Query, sha256: DECORATE };

/// The songs of a context in the order it lists them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ContextSongs {
    pub uri: Option<Uri>,
    pub name: Arc<str>,
    /// Each song with the id of its row. Playlists have ids, albums do not.
    pub songs: Vec<(Uri, Option<Arc<str>>)>,
    /// Addresses of pages that have to be asked for one by one.
    pub more: Vec<Arc<str>>,
}

/// Reads an answer of `context-resolve`: a whole context, or one page of it.
pub fn parse_context(v: &Value) -> ContextSongs {
    let mut out = ContextSongs {
        uri: v.get("uri").and_then(Value::as_str).and_then(Uri::from_api),
        name: v.pointer("/metadata/context_description").and_then(Value::as_str).unwrap_or("").into(),
        ..Default::default()
    };
    let single;
    let pages = match v.get("pages").and_then(Value::as_array) {
        Some(pages) => &pages[..],
        None => {
            single = [v.clone()];
            &single
        }
    };
    let address =
        |page: &Value, key: &str| page.get(key).and_then(Value::as_str).filter(|u| !u.is_empty()).map(Arc::<str>::from);
    for page in pages {
        let songs = page.get("tracks").and_then(Value::as_array);
        for song in songs.into_iter().flatten() {
            // Rows without an address are separators or gone.
            let Some(uri) = song.get("uri").and_then(Value::as_str).and_then(Uri::from_api) else { continue };
            if !matches!(uri.kind(), UriKind::Track | UriKind::Episode | UriKind::Chapter | UriKind::Local) {
                continue;
            }
            let uid = song.get("uid").and_then(Value::as_str).filter(|u| !u.is_empty()).map(Arc::from);
            out.songs.push((uri, uid));
        }
        // A page that names its address but has no songs has to be loaded.
        if songs.is_none_or(|s| s.is_empty()) {
            out.more.extend(address(page, "page_url"));
        }
        out.more.extend(address(page, "next_page_url"));
    }
    let mut seen = HashSet::new();
    out.more.retain(|url| seen.insert(url.clone()));
    out
}

/// Reads the answers of both decorating queries. What Spotify does not know is left out.
pub fn parse_decorated(v: &Value) -> Vec<PlaylistItemContent> {
    let rows = |key: &str| v.pointer(key).and_then(Value::as_array).into_iter().flatten();
    let tracks = rows("/data/tracks")
        .filter(|t| t.get("__typename").and_then(Value::as_str) == Some("Track"))
        .map(|t| PlaylistItemContent::Track(Box::new(parsers::parse_track(t, None))));
    let episodes = rows("/data/episodes")
        .filter_map(parsers::parse_episode_node)
        .map(|e| PlaylistItemContent::Episode(Box::new(e)));
    tracks.chain(episodes).collect()
}

/// The rows, and a place for each that may be behind an error. An error does not say what it is about, so with one in the
/// answer that is everything that did not come.
fn with_places(v: &Value, list: &str, asked: &[&str]) -> Vec<PlaylistItemContent> {
    let mut found = parse_decorated(v);
    let rows = v.pointer(list).and_then(Value::as_array);
    if rows.is_none_or(|rows| rows.iter().any(|row| row["__typename"] == "GenericError")) {
        let here: HashSet<Uri> = found.iter().map(|item| item.uri().clone()).collect();
        let lost = asked.iter().filter_map(|uri| Uri::from_api(uri)).filter(|uri| !here.contains(uri));
        let place = |uri| PlaylistItemContent::Track(Box::new(Track { uri, incomplete: true, ..Track::default() }));
        found.extend(lost.map(place));
    }
    found
}

impl SpotifyClient {
    async fn context(&self, path: &str) -> Result<ContextSongs, ApiError> {
        let base = self.endpoints().spclient_base.trim_end_matches('/');
        let request = TransportRequest::get(format!("{base}{path}"))
            .with_header("Accept", "application/json")
            .with_coalesce(true);
        let response = self.transport().send(request).await?;
        ensure_http_ok(&response.status, &response.body)?;
        Ok(parse_context(&response.json()?))
    }

    /// The songs behind anything that can be played.
    pub async fn resolve_context(&self, uri: &Uri) -> Result<ContextSongs, ApiError> {
        self.context(&format!("/context-resolve/v1/{}", uri.as_str())).await
    }

    /// A further page, as named by [`ContextSongs::more`].
    pub async fn context_page(&self, url: &str) -> Result<ContextSongs, ApiError> {
        let path = url
            .strip_prefix("hm://")
            .ok_or_else(|| ApiError::InvalidInput("a page address that is not a hm:// one".into()))?;
        self.context(&format!("/{path}")).await
    }

    /// What goes on after `context`, seen from the songs played last. The newest is last.
    pub async fn similar_to(&self, context: &Uri, recent: &[Uri]) -> Result<ContextSongs, ApiError> {
        let mut body = Vec::new();
        wire::write_string_field(&mut body, 1, context.as_str());
        for uri in recent {
            wire::write_string_field(&mut body, 2, uri.as_str());
        }
        let base = self.endpoints().spclient_base.trim_end_matches('/');
        let mut request = TransportRequest::post_proto(format!("{base}/context-resolve/v1/autoplay"), body);
        request.headers.retain(|(name, _)| name != "Accept");
        let response = self.transport().send(request.with_header("Accept", "application/json")).await?;
        ensure_http_ok(&response.status, &response.body)?;
        Ok(parse_context(&response.json()?))
    }

    /// Names, covers and lengths of songs and episodes from anywhere. The answer has its own order. What Spotify does not
    /// have is left out, and what it could not describe this time comes as a [`Track::incomplete`] with nothing but its
    /// address, episodes too.
    pub async fn decorate(&self, uris: &[Uri]) -> Result<Vec<PlaylistItemContent>, ApiError> {
        let of = |wanted: fn(UriKind) -> bool| -> Vec<&str> {
            uris.iter().filter(|u| wanted(u.kind())).map(Uri::as_str).collect()
        };
        let tracks = of(|k| k == UriKind::Track);
        let episodes = of(|k| matches!(k, UriKind::Episode | UriKind::Chapter));
        let mut out = Vec::new();
        if !tracks.is_empty() {
            let answer = self.graphql(OP_DECORATE_TRACKS, json!({ "uris": tracks })).await?;
            out.extend(with_places(&answer, "/data/tracks", &tracks));
        }
        if !episodes.is_empty() {
            let asked = json!({ "uris": episodes, "includeEpisodeContentRatingsV2": true });
            let answer = self.graphql(OP_DECORATE_EPISODES, asked).await?;
            out.extend(with_places(&answer, "/data/episodes", &episodes));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_playlist_context_keeps_the_ids_of_its_rows() {
        let c = parse_context(&json!({
            "uri": "spotify:playlist:p", "metadata": {"context_description": "Mine"},
            "pages": [
                {"tracks": [{"uri": "spotify:track:a", "uid": "1f"}, {"uri": "spotify:meta:page:1"}, {"uid": "x"}]},
                {"page_url": "hm://artistplaycontext/v1/page/2"},
                {"tracks": [{"uri": "spotify:episode:e", "uid": ""}], "next_page_url": "hm://next"},
                {"next_page_url": "hm://next"}
            ]
        }));
        assert_eq!((&*c.name, c.uri), ("Mine", Some(Uri::playlist("p"))));
        assert_eq!(c.songs, [(Uri::track("a"), Some("1f".into())), (Uri::episode("e"), None)]);
        assert_eq!(c.more, [Arc::from("hm://artistplaycontext/v1/page/2"), Arc::from("hm://next")]);
    }

    #[test]
    fn a_single_page_has_no_frame() {
        let c = parse_context(&json!({"tracks": [{"uri": "spotify:track:b"}], "next_page_url": "hm://n"}));
        assert_eq!((c.songs.len(), c.more.len()), (1, 1));
        assert_eq!(parse_context(&json!({})), ContextSongs::default());
    }

    #[test]
    fn decorated_rows_leave_out_what_is_gone() {
        let found = parse_decorated(&json!({"data": {"tracks": [
            {"__typename": "NotFound"},
            {"__typename": "Track", "uri": "spotify:track:a", "name": "A", "duration": {"totalMilliseconds": 5}}
        ]}}));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].uri(), &Uri::track("a"));
    }

    #[test]
    fn a_song_that_could_not_be_described_is_told_from_one_that_is_gone() {
        let song = json!({"__typename": "Track", "uri": "spotify:track:a", "name": "A"});
        let read = |other: &str| {
            let answer = json!({"data": {"tracks": [{"__typename": other}, song]}});
            let asked = ["spotify:track:b", "spotify:track:a"];
            let rows = with_places(&answer, "/data/tracks", &asked);
            rows.iter().map(|i| (i.uri().clone(), i.as_track().unwrap().incomplete)).collect::<Vec<_>>()
        };
        assert_eq!(read("NotFound"), [(Uri::track("a"), false)]);
        assert_eq!(read("GenericError"), [(Uri::track("a"), false), (Uri::track("b"), true)]);
    }
}
