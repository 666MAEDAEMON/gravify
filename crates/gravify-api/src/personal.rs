//! What the account decides about people, songs and its playlists: blocking, hiding, the taste profile, played
//! episodes, playlist covers, mixed playlists, and the account's own list of playlists and folders.

use crate::client::{
    encode_segment, encode_uri_component, ensure_http_ok, random_hex_8, strip_user_prefix, SpotifyClient,
};
use crate::error::ApiError;
use crate::session::now_unix_ms;
use crate::transport::{HttpMethod, TransportRequest};
use crate::wire::{decode_fields, first_bytes, first_string, first_varint, write_bytes_field, write_string_field};
use crate::wire::{write_varint_field, WireField};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use gravify_model::{RootlistItem, RootlistPosition, Uri, UriKind};
use percent_encoding::percent_decode_str;
use serde_json::{json, Map, Value};
use std::sync::Arc;
use std::time::Duration;

const COLLECTION_TYPE: &str = "application/vnd.collection-v2.spotify.proto";
/// What the desktop client asks the server to say about each playlist.
const ROOTLIST_FIELDS: &str = "revision%2Cattributes%2Clength%2Cowner%2Ccapabilities%2Cstatus_code%2Ctimestamp";
/// A list that needs more requests than this is broken.
const ROOTLIST_PAGES: usize = 50;
/// Entries of a set in one request, and the most requests for one set.
const SET_PAGE: u64 = 300;
const SET_PAGES: usize = 100;
/// A cover may have 10 MB.
pub(crate) const UPLOAD_TIME: Duration = Duration::from_secs(180);
/// The name of the part of the playlist service that mixes songs into each other.
const MIX: &str = "mix";

/// The lists of the collection service this client reads or writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CollectionSet {
    /// Saved songs and albums.
    Saved,
    /// Left out of the taste profile.
    IgnoredInRecommendations,
    BannedArtists,
    BannedSongs,
    /// Hidden in one playlist, album or other context.
    BannedInContext,
    Finished,
}

/// Something in a set.
pub(crate) struct Entry {
    pub uri: Uri,
    /// Unix seconds.
    pub added: u64,
    pub context: Option<Uri>,
}

impl CollectionSet {
    fn name(self) -> &'static str {
        match self {
            Self::Saved => "collection",
            Self::IgnoredInRecommendations => "ignoreinrecs",
            Self::BannedArtists => "artistban",
            Self::BannedSongs => "ban",
            Self::BannedInContext => "playcontextbans",
            Self::Finished => "markedasfinished",
        }
    }
}

impl SpotifyClient {
    /// Blocks a person, or lifts the block.
    pub async fn set_user_blocked(&self, username: &str, user: &Uri, blocked: bool) -> Result<(), ApiError> {
        let (me, them) = (plain_name(username)?, plain_name(user.as_str())?);
        let base = self.endpoints().spclient_base.trim_end_matches('/');
        let mut request = TransportRequest::get(format!(
            "{base}/socialgraph/v4/{}/is-blocking/{}?market=from_token",
            encode_uri_component(&me),
            encode_uri_component(&them)
        ))
        .with_coalesce(false);
        request.method = if blocked { HttpMethod::Post } else { HttpMethod::Delete };
        self.send_write(request).await.map(drop)
    }

    /// Takes something out of what recommendations are made from, or puts it back in.
    pub async fn set_excluded_from_taste(&self, username: &str, uri: &Uri, excluded: bool) -> Result<(), ApiError> {
        self.write_collection(username, CollectionSet::IgnoredInRecommendations, uri, None, excluded).await
    }

    /// Hides a song in `context`. Without a context an artist or a song is never played anywhere.
    pub async fn set_hidden(
        &self,
        username: &str,
        uri: &Uri,
        context: Option<&Uri>,
        hidden: bool,
    ) -> Result<(), ApiError> {
        let set = match (context, uri.kind()) {
            (Some(_), _) => CollectionSet::BannedInContext,
            (None, UriKind::Artist) => CollectionSet::BannedArtists,
            (None, _) => CollectionSet::BannedSongs,
        };
        self.write_collection(username, set, uri, context, hidden).await
    }

    /// Saves songs of a PC, or removes them. They go to the collection itself, as from the core of the official client.
    pub async fn set_in_collection(&self, username: &str, uris: &[Uri], saved: bool) -> Result<(), ApiError> {
        self.write_into_collection(username, CollectionSet::Saved, uris, None, saved).await
    }

    /// Marks an episode or audiobook as played, or as not played. Audiobooks are stored under their `spotify:show:` URI.
    pub async fn set_finished(&self, username: &str, uri: &Uri, finished: bool) -> Result<(), ApiError> {
        let canonical = if uri.kind() == UriKind::Audiobook { Uri::show(uri.id()) } else { uri.clone() };
        self.write_collection(username, CollectionSet::Finished, &canonical, None, finished).await
    }

    /// Episodes and audiobooks that were marked as played. What the server says about an episode does not include it.
    pub async fn finished(&self, username: &str) -> Result<Vec<Uri>, ApiError> {
        let marked = self.read_collection(username, CollectionSet::Finished).await?;
        Ok(marked.into_iter().map(|(uri, _)| uri).collect())
    }

    /// Songs hidden in one playlist, album or other context: the context and the song.
    pub async fn hidden_in_contexts(&self, username: &str) -> Result<Vec<(Uri, Uri)>, ApiError> {
        let hidden = self.read_collection(username, CollectionSet::BannedInContext).await?;
        Ok(hidden.into_iter().filter_map(|(uri, context)| Some((context?, uri))).collect())
    }

    /// Artists that are never played.
    pub async fn hidden_artists(&self, username: &str) -> Result<Vec<Uri>, ApiError> {
        let hidden = self.read_collection(username, CollectionSet::BannedArtists).await?;
        Ok(hidden.into_iter().map(|(uri, _)| uri).collect())
    }

    /// What does not count for the taste profile.
    pub async fn excluded_from_taste(&self, username: &str) -> Result<Vec<Uri>, ApiError> {
        let excluded = self.read_collection(username, CollectionSet::IgnoredInRecommendations).await?;
        Ok(excluded.into_iter().map(|(uri, _)| uri).collect())
    }

    /// Everything in a set, with the context of each entry.
    pub(crate) async fn read_collection(
        &self,
        username: &str,
        set: CollectionSet,
    ) -> Result<Vec<(Uri, Option<Uri>)>, ApiError> {
        let entries = self.read_entries(username, set, |_| true).await?;
        Ok(entries.into_iter().map(|e| (e.uri, e.context)).collect())
    }

    /// The entries of a set, page by page as long as `goes_on` says so about the last one.
    pub(crate) async fn read_entries(
        &self,
        username: &str,
        set: CollectionSet,
        goes_on: impl Fn(&[Entry]) -> bool,
    ) -> Result<Vec<Entry>, ApiError> {
        let me = plain_name(username)?;
        let base = self.endpoints().spclient_base.trim_end_matches('/');
        let (mut found, mut token) = (Vec::new(), String::new());
        for _ in 0..SET_PAGES {
            let mut body = Vec::new();
            write_string_field(&mut body, 1, &me);
            write_string_field(&mut body, 2, set.name());
            if !token.is_empty() {
                write_string_field(&mut body, 3, &token);
            }
            write_varint_field(&mut body, 4, SET_PAGE);
            let mut request = TransportRequest::post_proto(format!("{base}/collection/v2/paging"), body);
            request.headers =
                vec![("Content-Type".into(), COLLECTION_TYPE.into()), ("Accept".into(), COLLECTION_TYPE.into())];
            let bytes = self.send_write(request).await?;
            let page = decode_fields(&bytes)?;
            let before = found.len();
            for item in page.iter().filter(|f| f.number == 1 && f.wire_type == 2) {
                let item = decode_fields(item.bytes)?;
                let removed = first_varint(&item, 3).unwrap_or(0) != 0;
                if let Some(uri) = Uri::from_api(&first_string(&item, 1)).filter(|_| !removed) {
                    let context = Uri::from_api(&first_string(&item, 4));
                    found.push(Entry { uri, added: first_varint(&item, 2).unwrap_or(0), context });
                }
            }
            let next = first_string(&page, 2);
            if next.is_empty() || next == token || !goes_on(&found[before..]) {
                break;
            }
            token = next;
        }
        Ok(found)
    }

    async fn write_collection(
        &self,
        username: &str,
        set: CollectionSet,
        uri: &Uri,
        context: Option<&Uri>,
        add: bool,
    ) -> Result<(), ApiError> {
        self.write_into_collection(username, set, std::slice::from_ref(uri), context, add).await
    }

    async fn write_into_collection(
        &self,
        username: &str,
        set: CollectionSet,
        uris: &[Uri],
        context: Option<&Uri>,
        add: bool,
    ) -> Result<(), ApiError> {
        let mut body = Vec::new();
        write_string_field(&mut body, 1, &plain_name(username)?);
        write_string_field(&mut body, 2, set.name());
        for uri in uris {
            let mut item = Vec::new();
            write_string_field(&mut item, 1, uri.as_str());
            write_varint_field(&mut item, 2, now_unix_ms() / 1000);
            if !add {
                write_varint_field(&mut item, 3, 1);
            }
            if let Some(context) = context {
                write_string_field(&mut item, 4, context.canonical_playlist().as_str());
            }
            write_bytes_field(&mut body, 3, &item);
        }
        write_string_field(&mut body, 4, &random_hex_8());

        let base = self.endpoints().spclient_base.trim_end_matches('/');
        let mut request = TransportRequest::post_proto(format!("{base}/collection/v2/write"), body);
        request.headers =
            vec![("Content-Type".into(), COLLECTION_TYPE.into()), ("Accept".into(), COLLECTION_TYPE.into())];
        self.send_write(request).await.map(drop)
    }

    pub(crate) async fn send_write(&self, request: TransportRequest) -> Result<Vec<u8>, ApiError> {
        let response = self.transport().send(request).await?;
        ensure_http_ok(&response.status, &response.body)?;
        Ok(response.body)
    }

    /// There is no request that clears the list, so this removes what it shows, at most `limit` entries.
    pub async fn clear_recent_searches(&self, limit: u64) -> Result<(), ApiError> {
        let shown = self.recent_searches(limit).await?.into_iter().map(|item| item.uri);
        // An entry that the server cannot describe may come without its address.
        let shown: Vec<Uri> = shown.filter(|uri| *uri != Uri::default()).collect();
        self.remove_recent_searches(&shown).await
    }

    /// Gives a playlist a cover: the encoded JPEG or PNG file goes up first, then the playlist gets its id.
    pub async fn set_playlist_cover(&self, playlist: &Uri, image: Vec<u8>) -> Result<(), ApiError> {
        let playlist = playlist.canonical_playlist();
        let base = self.endpoints().image_upload_base.trim_end_matches('/');
        let mut upload = TransportRequest::post_proto(format!("{base}/v4/playlist"), image)
            .without_global_headers()
            .with_timeout(UPLOAD_TIME);
        // The official client says JPEG for PNG files too.
        upload.headers =
            vec![("Content-Type".into(), "image/jpeg".into()), ("Accept".into(), "application/json".into())];
        let uploaded = self.send_write(upload).await?;
        let token = text_field(&serde_json::from_slice(&uploaded).unwrap_or_default(), "uploadToken")?;

        let path = format!("/playlist/v2/playlist/{}/register-image", encode_segment(playlist.id()));
        let registered = self.spclient_post_json(&path, &json!({ "uploadToken": token })).await?;
        let picture = text_field(&registered, "picture")?;

        let values = Map::from_iter([("picture".to_owned(), Value::String(picture))]);
        self.change_playlist_attributes(&playlist, values, &[]).await
    }

    /// Creates a playlist whose songs are mixed into each other. The playlist stays when only the mixing is refused:
    /// the second result says how that went.
    pub async fn create_mixed_playlist(
        &self,
        username: &str,
        name: &str,
        position: RootlistPosition,
    ) -> Result<(Uri, Result<(), ApiError>), ApiError> {
        let (playlist, revision) = self.new_playlist(username, name, position).await?;
        let mixed = match revision {
            Some(revision) => self.turn_on_mixing(&playlist, &revision).await,
            None => Err(ApiError::Decode("the new playlist has no revision".into())),
        };
        Ok((playlist, mixed))
    }

    async fn turn_on_mixing(&self, playlist: &Uri, revision: &str) -> Result<(), ApiError> {
        let (mut about, mut state) = (Vec::new(), Vec::new());
        write_string_field(&mut about, 1, MIX);
        write_varint_field(&mut state, 1, 1);
        let body = json!({
            "baseRevision": revision,
            "emittedSignals": [{
                "identifier": "mix-state",
                "data": BASE64.encode(about),
                "clientPayload": BASE64.encode(state),
            }],
        });
        let base = self.endpoints().spclient_base.trim_end_matches('/');
        let url = format!("{base}/playlist/v2/playlist/{}/signals", encode_segment(playlist.canonical_playlist().id()));
        let request = TransportRequest::post_json(url, &body)?.with_coalesce(false).with_client_token(true);
        self.send_write(request.with_header("spotify-apply-lenses", MIX)).await.map(drop)
    }

    /// Removes the chosen cover. The playlist shows the covers of its songs again.
    pub async fn remove_playlist_cover(&self, playlist: &Uri) -> Result<(), ApiError> {
        self.change_playlist_attributes(playlist, Map::new(), &["LIST_PICTURE"]).await
    }

    /// The account's playlists and folders in their order, with what may be done to them.
    pub async fn rootlist(&self, username: &str) -> Result<Vec<RootlistItem>, ApiError> {
        let me = plain_name(username)?;
        let mut rows: Vec<Row> = Vec::new();
        let mut revision = None;
        for _ in 0..ROOTLIST_PAGES {
            let path = format!(
                "/playlist/v2/user/{}/rootlist?decorate={ROOTLIST_FIELDS}&from={}",
                encode_segment(&me),
                rows.len()
            );
            let page = parse_rootlist_page(&self.spclient_get_proto(&path).await?)?;
            if *revision.get_or_insert_with(|| page.revision.clone()) != page.revision {
                return Err(ApiError::Decode("the list of playlists changed while it was read".into()));
            }
            if page.truncated && page.rows.is_empty() {
                return Err(ApiError::Decode("the list of playlists ends early".into()));
            }
            rows.extend(page.rows);
            if !page.truncated {
                return Ok(rootlist_tree(rows, &me));
            }
        }
        Err(ApiError::Decode("the list of playlists never ends".into()))
    }
}

pub(crate) fn plain_name(username: &str) -> Result<String, ApiError> {
    let name = percent_decode_str(strip_user_prefix(username)).decode_utf8_lossy().into_owned();
    if name.is_empty() || name.contains(':') {
        return Err(ApiError::InvalidInput("not a username".into()));
    }
    Ok(name)
}

pub(crate) fn text_field(value: &Value, key: &str) -> Result<String, ApiError> {
    let text = value.get(key).and_then(Value::as_str).filter(|s| !s.is_empty());
    text.map(str::to_owned).ok_or_else(|| ApiError::Decode(format!("the answer has no {key}")))
}

/// One raw line of the list: a playlist, or the start or end of a folder.
#[derive(Default)]
struct Row {
    uri: String,
    name: String,
    owner: String,
    can_edit: Option<bool>,
    length: Option<u64>,
    updated_at_ms: Option<u64>,
    revision: Option<Arc<str>>,
}

struct RootlistPage {
    revision: Vec<u8>,
    truncated: bool,
    rows: Vec<Row>,
}

fn parse_rootlist_page(bytes: &[u8]) -> Result<RootlistPage, ApiError> {
    let list = decode_fields(bytes)?;
    let contents = decode_fields(first_bytes(&list, 5).unwrap_or_default())?;
    let messages = |number| contents.iter().filter(move |f: &&WireField| f.number == number && f.wire_type == 2);
    let mut rows = Vec::new();
    for item in messages(3) {
        rows.push(Row { uri: first_string(&decode_fields(item.bytes)?, 1), ..Default::default() });
    }
    // The second list describes the lines of the first one by position.
    if messages(4).count() != rows.len() {
        return Err(ApiError::Decode("the list of playlists has no details".into()));
    }
    for (row, meta) in rows.iter_mut().zip(messages(4)) {
        let meta = decode_fields(meta.bytes)?;
        let attributes = decode_fields(first_bytes(&meta, 2).unwrap_or_default())?;
        row.name = first_string(&attributes, 1);
        row.owner = first_string(&meta, 5);
        row.length = first_varint(&meta, 3);
        row.updated_at_ms = first_varint(&meta, 4);
        row.revision = first_bytes(&meta, 1).map(|r| hex::encode(r).into());
        if let Some(capabilities) = first_bytes(&meta, 7) {
            row.can_edit = Some(first_varint(&decode_fields(capabilities)?, 5) == Some(1));
        }
    }
    let revision = first_bytes(&list, 1).filter(|r| !r.is_empty());
    let revision = revision.ok_or_else(|| ApiError::Decode("not a list of playlists".into()))?.to_vec();
    Ok(RootlistPage { revision, truncated: first_varint(&contents, 2) == Some(1), rows })
}

fn rootlist_tree(rows: Vec<Row>, me: &str) -> Vec<RootlistItem> {
    let mut open: Vec<Uri> = Vec::new();
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        if let Some(group) = row.uri.strip_prefix("spotify:start-group:") {
            let (hash, name) = group.split_once(':').unwrap_or((group, ""));
            let uri = Uri::folder(me, hash);
            let name = percent_decode_str(&name.replace('+', " ")).decode_utf8_lossy().into_owned().into();
            out.push(RootlistItem { uri: uri.clone(), name, parent: open.last().cloned(), ..Default::default() });
            open.push(uri);
        } else if let Some(hash) = row.uri.strip_prefix("spotify:end-group:") {
            let hash = hash.split(':').next();
            if let Some(at) = open.iter().rposition(|folder| folder.folder_hash() == hash) {
                open.truncate(at);
            }
        } else if let Some(uri) = Uri::from_api(&row.uri).filter(|u| u.kind() == UriKind::Playlist) {
            // Without a name it is gone or may not be seen.
            if row.name.is_empty() {
                continue;
            }
            out.push(RootlistItem {
                uri: uri.canonical_playlist(),
                name: row.name.into(),
                parent: open.last().cloned(),
                writable: row.can_edit.unwrap_or(row.owner == me),
                owner: row.owner.into(),
                length: row.length,
                updated_at_ms: row.updated_at_ms,
                revision: row.revision,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::{HttpMethod, Transport, TransportResponse};
    use async_trait::async_trait;
    use std::sync::{Arc, Mutex};

    struct Capture {
        requests: Mutex<Vec<TransportRequest>>,
    }

    #[async_trait]
    impl Transport for Capture {
        async fn send(&self, request: TransportRequest) -> Result<TransportResponse, ApiError> {
            self.requests.lock().unwrap().push(request);
            Ok(TransportResponse { status: 200, body: Vec::new(), content_type: None, headers: Vec::new() })
        }
    }

    #[tokio::test]
    async fn set_finished_uses_show_uri_for_audiobooks() {
        let capture = Arc::new(Capture { requests: Mutex::new(Vec::new()) });
        let client = SpotifyClient::new(capture.clone());
        client.set_finished("listener", &Uri::audiobook("book42"), true).await.unwrap();
        let reqs = capture.requests.lock().unwrap();
        assert_eq!(reqs.len(), 1);
        assert_eq!(reqs[0].method, HttpMethod::Post);
        assert!(reqs[0].url.ends_with("/collection/v2/write"));
        let body = decode_fields(reqs[0].body.as_ref().unwrap()).unwrap();
        assert_eq!(first_string(&body, 1), "listener");
        assert_eq!(first_string(&body, 2), "markedasfinished");
        let item = decode_fields(first_bytes(&body, 3).unwrap()).unwrap();
        assert_eq!(first_string(&item, 1), "spotify:show:book42");
        assert_eq!(first_varint(&item, 3), None);
    }
}
