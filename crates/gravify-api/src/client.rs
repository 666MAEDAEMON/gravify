//! Typed high-level Spotify API client built over any [`Transport`] (`LiveTransport` or `ReplayTransport`).

mod library;
pub mod social;

use crate::error::ApiError;
use crate::operations::*;
use crate::parsers;
use crate::session::now_unix_ms;
use crate::transport::{Transport, TransportRequest};
use crate::wire::write_string_field;
use gravify_model::*;
use percent_encoding::{utf8_percent_encode, AsciiSet, CONTROLS};
use ring::rand::{SecureRandom, SystemRandom};
use serde_json::{json, Map, Value};
use std::sync::Arc;

pub const DEFAULT_API_PARTNER_BASE: &str = "https://api-partner.spotify.com";
pub const DEFAULT_SPCLIENT_BASE: &str = "https://spclient.wg.spotify.com";
pub const DEFAULT_IMAGE_UPLOAD_BASE: &str = "https://image-upload.spotify.com";

const TOP_RESULTS: [&str; 2] = ["/data/searchV2/topResultsV2/itemsV2", "/data/searchV2/topResults/itemsV2"];
const PATH_SEGMENT_ENCODE: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'/')
    .add(b'?')
    .add(b'\\')
    .add(b'<')
    .add(b'>')
    .add(b'`')
    .add(b'{')
    .add(b'}');

/// Configurable service base URLs (defaults point to Spotify; tests point to a local mock server).
#[derive(Clone, Debug)]
pub struct EndpointConfig {
    pub api_partner_base: String,
    pub spclient_base: String,
    pub image_upload_base: String,
}

impl Default for EndpointConfig {
    fn default() -> Self {
        Self {
            api_partner_base: DEFAULT_API_PARTNER_BASE.to_string(),
            spclient_base: DEFAULT_SPCLIENT_BASE.to_string(),
            image_upload_base: DEFAULT_IMAGE_UPLOAD_BASE.to_string(),
        }
    }
}

/// Typed Spotify client backed by an injected [`Transport`].
#[derive(Clone)]
pub struct SpotifyClient {
    transport: Arc<dyn Transport>,
    endpoints: EndpointConfig,
    pub(crate) mixing_sent: Arc<crate::mixing::Sent>,
}

impl SpotifyClient {
    pub fn new(transport: Arc<dyn Transport>) -> Self {
        Self::with_endpoints(transport, EndpointConfig::default())
    }

    pub fn with_endpoints(transport: Arc<dyn Transport>, endpoints: EndpointConfig) -> Self {
        Self { transport, endpoints, mixing_sent: Default::default() }
    }

    pub fn transport(&self) -> &Arc<dyn Transport> {
        &self.transport
    }

    pub fn endpoints(&self) -> &EndpointConfig {
        &self.endpoints
    }

    // -----------------------------------------------------------------------
    // Low-level GraphQL and spclient helpers

    /// Executes a persisted GraphQL query/mutation against `/pathfinder/v2/query`.
    pub async fn graphql(&self, op: PersistedOperation, variables: Value) -> Result<Value, ApiError> {
        self.graphql_with_headers(op, variables, &[]).await
    }

    async fn graphql_with_headers(
        &self,
        op: PersistedOperation,
        variables: Value,
        extra_headers: &[(&str, &str)],
    ) -> Result<Value, ApiError> {
        let url = format!("{}/pathfinder/v2/query", self.endpoints.api_partner_base.trim_end_matches('/'));
        let payload = json!({
            "variables": variables,
            "operationName": op.name,
            "extensions": {
                "persistedQuery": {
                    "version": 1,
                    "sha256Hash": op.sha256
                }
            }
        });
        let mut req = TransportRequest::post_json(url, &payload)?
            .with_operation(op.name, variables)
            .with_coalesce(op.is_query())
            .with_client_token(true);
        for &(k, v) in extra_headers {
            req = req.with_header(k, v);
        }
        let resp = self.transport.send(req).await?;
        ensure_http_ok(&resp.status, &resp.body)?;
        let value = resp.json()?;
        validate_graphql_response(op, &value)?;
        Ok(value)
    }

    pub(crate) async fn spclient_get_json(&self, path_and_query: &str) -> Result<Value, ApiError> {
        let url = format!("{}{path_and_query}", self.endpoints.spclient_base.trim_end_matches('/'));
        let req = TransportRequest::get(url)
            .with_header("Accept", "application/json")
            .with_coalesce(true)
            .with_client_token(true);
        let resp = self.transport.send(req).await?;
        ensure_http_ok(&resp.status, &resp.body)?;
        resp.json()
    }

    pub(crate) async fn spclient_get_proto(&self, path_and_query: &str) -> Result<Vec<u8>, ApiError> {
        let url = format!("{}{path_and_query}", self.endpoints.spclient_base.trim_end_matches('/'));
        let req = TransportRequest::get(url)
            .with_header("Accept", "application/x-protobuf")
            .with_coalesce(true)
            .with_client_token(true);
        let resp = self.transport.send(req).await?;
        ensure_http_ok(&resp.status, &resp.body)?;
        Ok(resp.body)
    }

    pub(crate) async fn spclient_post_json(&self, path: &str, body: &Value) -> Result<Value, ApiError> {
        let url = format!("{}{path}", self.endpoints.spclient_base.trim_end_matches('/'));
        let req = TransportRequest::post_json(url, body)?.with_coalesce(false).with_client_token(true);
        let resp = self.transport.send(req).await?;
        ensure_http_ok(&resp.status, &resp.body)?;
        if resp.body.is_empty() {
            return Ok(Value::Null);
        }
        let value = resp.json()?;
        if is_error_result(&value) {
            return Err(ApiError::Decode("playlist change failed".into()));
        }
        Ok(value)
    }

    pub(crate) async fn spclient_post_proto(&self, path: &str, body: Vec<u8>) -> Result<Vec<u8>, ApiError> {
        let url = format!("{}{path}", self.endpoints.spclient_base.trim_end_matches('/'));
        let req = TransportRequest::post_proto(url, body).with_coalesce(false).with_client_token(true);
        let resp = self.transport.send(req).await?;
        ensure_http_ok(&resp.status, &resp.body)?;
        Ok(resp.body)
    }

    // -----------------------------------------------------------------------
    // Home

    pub async fn home(&self, facet: Option<&str>, time_zone: &str) -> Result<HomePage, ApiError> {
        let vars = json!({
            "includeHomeChapterVideoCards": false,
            "homeEndUserIntegration": "INTEGRATION_DESKTOP",
            "timeZone": time_zone,
            "sp_t": "",
            "facet": facet.unwrap_or(""),
            "sectionItemsLimit": 10,
            "includeEpisodeContentRatingsV2": true
        });
        let v = self.graphql(OP_HOME, vars).await?;
        if !v["data"]["home"]["sectionContainer"]["sections"]["items"].is_array() {
            return Err(ApiError::Decode("home missing sections".into()));
        }
        Ok(parsers::parse_home(&v))
    }

    pub async fn home_section(&self, uri: &Uri, time_zone: &str, cursor: PageCursor) -> Result<HomeSection, ApiError> {
        let vars = json!({
            "includeHomeChapterVideoCards": false,
            "uri": uri.as_str(),
            "homeEndUserIntegration": "INTEGRATION_DESKTOP",
            "timeZone": time_zone,
            "sp_t": "",
            "sectionItemsOffset": cursor.offset,
            "sectionItemsLimit": cursor.limit,
            "includeEpisodeContentRatingsV2": true
        });
        let v = self.graphql(OP_HOME_SECTION, vars).await?;
        parsers::has_rows(
            &v,
            &["/data/homeSections/sections/0/sectionItems/items", "/data/homeSection/sectionItems/items"],
        )?;
        Ok(parsers::parse_home_section(&v, cursor))
    }

    pub async fn feed_baseline_lookup(&self, uris: &[Uri]) -> Result<Vec<FeedBaselineEntry>, ApiError> {
        if uris.is_empty() {
            return Ok(Vec::new());
        }
        let raw: Vec<&str> = uris.iter().map(Uri::as_str).collect();
        let v = self.graphql(OP_FEED_BASELINE_LOOKUP, json!({ "uris": raw })).await?;
        Ok(parsers::parse_feed_baseline_lookup(&v))
    }

    pub async fn lookup_child_entities(&self, uris: &[Uri]) -> Result<Vec<EntityVisualIdentity>, ApiError> {
        if uris.is_empty() {
            return Ok(Vec::new());
        }
        let raw: Vec<&str> = uris.iter().map(Uri::as_str).collect();
        let v = self.graphql(OP_LOOKUP_CHILD_ENTITIES, json!({ "uris": raw })).await?;
        Ok(parsers::parse_lookup_child_entities(&v))
    }

    pub async fn watch_feed_entity(&self, watch_feed_uri: &Uri, cursor: PageCursor) -> Result<WatchFeedPage, ApiError> {
        let vars = json!({
            "watchFeedUri": watch_feed_uri.as_str(),
            "limit": cursor.limit,
            "offset": cursor.offset,
        });
        let v = self.graphql(OP_WATCH_FEED_ENTITY, vars).await?;
        parsers::parse_watch_feed_entity(&v, cursor)
    }

    // -----------------------------------------------------------------------
    // Search (all tabs, suggestions, recent)

    pub async fn search(&self, query: &str, tab: SearchTab, cursor: PageCursor) -> Result<SearchResults, ApiError> {
        let (op, vars) = match tab {
            SearchTab::All => (
                OP_SEARCH_TOP_RESULTS_LIST,
                json!({
                    "query": query,
                    "offset": cursor.offset,
                    "limit": cursor.limit,
                    "numberOfTopResults": 50,
                    "includeAudiobooks": true,
                    "includeArtistHasConcertsField": false,
                    "includePreReleases": true,
                    "includeAlbumPreReleases": false,
                    "includeAuthors": true,
                    "includeEpisodeContentRatingsV2": true,
                    "isPrefix": Value::Null,
                    "sectionFilters": ["GENERIC", "VIDEO_CONTENT"]
                }),
            ),
            SearchTab::Episodes => (
                OP_SEARCH_FULL_EPISODES,
                json!({
                    "searchTerm": query,
                    "offset": cursor.offset,
                    "limit": cursor.limit,
                    "includeEpisodeContentRatingsV2": true
                }),
            ),
            other => {
                let op = match other {
                    SearchTab::Tracks => OP_SEARCH_TRACKS,
                    SearchTab::Albums => OP_SEARCH_ALBUMS,
                    SearchTab::Artists => OP_SEARCH_ARTISTS,
                    SearchTab::Playlists => OP_SEARCH_PLAYLISTS,
                    SearchTab::Profiles => OP_SEARCH_USERS,
                    SearchTab::Podcasts => OP_SEARCH_PODCASTS,
                    SearchTab::Audiobooks => OP_SEARCH_AUDIOBOOKS,
                    SearchTab::Authors => OP_SEARCH_AUTHORS,
                    SearchTab::Genres => OP_SEARCH_GENRES,
                    SearchTab::All | SearchTab::Episodes => unreachable!(),
                };
                (
                    op,
                    json!({
                        "searchTerm": query,
                        "offset": cursor.offset,
                        "limit": cursor.limit,
                        "numberOfTopResults": 20,
                        "includeAudiobooks": true,
                        "includePreReleases": other == SearchTab::Audiobooks,
                        "includeAlbumPreReleases": false,
                        "includeAuthors": true,
                        "includeEpisodeContentRatingsV2": true
                    }),
                )
            }
        };
        let v = self.graphql(op, vars).await?;
        let list = match tab {
            SearchTab::All => {
                parsers::has_rows(&v, &TOP_RESULTS)?;
                return Ok(parsers::parse_search(&v, query, cursor));
            }
            SearchTab::Tracks => "tracksV2",
            SearchTab::Albums => "albumsV2",
            SearchTab::Artists => "artists",
            SearchTab::Playlists => "playlists",
            SearchTab::Profiles => "users",
            SearchTab::Podcasts => "podcasts",
            SearchTab::Audiobooks => "audiobooks",
            SearchTab::Episodes => "episodes",
            SearchTab::Authors => "authors",
            SearchTab::Genres => "genres",
        };
        parsers::has_rows(&v, &[&format!("/data/searchV2/{list}/items")])?;
        Ok(parsers::parse_search(&v, query, cursor))
    }

    pub async fn search_suggestions(&self, query: &str) -> Result<SearchSuggestions, ApiError> {
        let vars = json!({
            "query": query,
            "offset": 0,
            "limit": 30,
            "numberOfTopResults": 30,
            "includeAuthors": true,
            "includeAlbumPreReleases": false,
            "includeEpisodeContentRatingsV2": true
        });
        let v = self.graphql(OP_SEARCH_SUGGESTIONS, vars).await?;
        parsers::has_rows(&v, &TOP_RESULTS)?;
        Ok(parsers::parse_search_suggestions(&v, query))
    }

    pub async fn recent_searches(&self, limit: u64) -> Result<Vec<RecentSearchItem>, ApiError> {
        let vars = json!({
            "limit": limit.max(1),
            "includeAuthors": true,
            "includeEpisodeContentRatingsV2": true
        });
        let v = self.graphql(OP_RECENT_SEARCHES, vars).await?;
        parsers::has_rows(&v, &["/data/recentSearches/recentSearchesItems/items"])?;
        Ok(parsers::parse_recent_searches(&v))
    }

    pub async fn save_recent_searches(&self, uris: &[Uri]) -> Result<(), ApiError> {
        if uris.is_empty() {
            return Ok(());
        }
        let raw: Vec<&str> = uris.iter().map(Uri::as_str).collect();
        self.graphql(OP_SAVE_RECENT_SEARCHES, json!({ "uris": raw })).await?;
        Ok(())
    }

    pub async fn remove_recent_searches(&self, uris: &[Uri]) -> Result<(), ApiError> {
        if uris.is_empty() {
            return Ok(());
        }
        let raw: Vec<&str> = uris.iter().map(Uri::as_str).collect();
        self.graphql(OP_REMOVE_RECENT_SEARCHES, json!({ "uris": raw })).await?;
        Ok(())
    }

    // -----------------------------------------------------------------------
    // Browse

    pub async fn browse_categories(&self) -> Result<Vec<BrowseCategory>, ApiError> {
        let vars = json!({
            "pagePagination": { "offset": 0, "limit": 10 },
            "sectionPagination": { "offset": 0, "limit": 99 },
            "browseEndUserIntegration": "INTEGRATION_DESKTOP"
        });
        let v = self.graphql(OP_BROWSE_ALL, vars).await?;
        parsers::has_rows(&v, &["/data/browseStart/sections/items"])?;
        Ok(parsers::parse_browse_categories(&v))
    }

    pub async fn browse_page(&self, uri: &Uri, cursor: PageCursor) -> Result<BrowsePage, ApiError> {
        // A genre shelf opens in the same page cache but has its own operation.
        if uri.kind() == UriKind::Section {
            let section = self.browse_section(uri, cursor).await?;
            return Ok(BrowsePage {
                uri: uri.clone(),
                title: section.title.clone(),
                sections: vec![section],
                ..Default::default()
            });
        }
        let vars = json!({
            "pagePagination": { "offset": cursor.offset, "limit": cursor.limit },
            "sectionPagination": { "offset": 0, "limit": 10 },
            "uri": uri.as_str(),
            "browseEndUserIntegration": "INTEGRATION_DESKTOP",
            "includeEpisodeContentRatingsV2": true
        });
        let v = self.graphql(OP_BROWSE_PAGE, vars).await?;
        parsers::has_rows(&v, &["/data/browse/sections/items"])?;
        Ok(parsers::parse_browse_page(&v, uri, cursor))
    }

    pub async fn browse_section(&self, uri: &Uri, cursor: PageCursor) -> Result<BrowseSection, ApiError> {
        let vars = json!({
            "pagination": { "offset": cursor.offset, "limit": cursor.limit },
            "uri": uri.as_str(),
            "browseEndUserIntegration": "INTEGRATION_DESKTOP",
            "includeEpisodeContentRatingsV2": true
        });
        let v = self.graphql(OP_BROWSE_SECTION, vars).await?;
        parsers::has_rows(&v, &["/data/browseSection/sectionItems/items"])?;
        Ok(parsers::parse_browse_section(&v, cursor))
    }

    // -----------------------------------------------------------------------
    // Album and track

    pub async fn track(&self, uri: &Uri) -> Result<Track, ApiError> {
        let v = self
            .graphql(
                OP_GET_TRACK,
                json!({
                    "uri": uri.as_str(),
                    "includeVideoAssociationItems": true,
                    "includeMusicVideoPreviews": false
                }),
            )
            .await?;
        let data = v
            .pointer("/data/trackUnion")
            .filter(|x| !x.is_null())
            .ok_or_else(|| ApiError::Decode("getTrack missing trackUnion".into()))?;
        let mut track = parsers::parse_track(data, Some(uri.as_str()));
        if track.is_video {
            // A video belongs to the album of the song it was made for.
            let song = data.pointer("/associationsV3/audioAssociations/items/0/trackAudio/data");
            track.album = song.and_then(|song| parsers::parse_track(song, None).album);
        }
        Ok(track)
    }

    pub async fn track_metadata(&self, track_uri: &Uri) -> Result<TrackMetadata, ApiError> {
        let id = track_uri.id();
        let hex_gid = parsers::base62_to_hex_gid(id)
            .ok_or_else(|| ApiError::InvalidInput("invalid track id for metadata/4".into()))?;
        let path = format!("/metadata/4/track/{}?market=from_token", encode_uri_component(&hex_gid));
        let v = self.spclient_get_json(&path).await?;
        parsers::parse_track_metadata_v4(&v)
    }

    pub async fn npv_track_supplemental_sections(
        &self,
        track_uri: &Uri,
    ) -> Result<TrackSupplementalSections, ApiError> {
        let vars = json!({
            "trackUri": track_uri.as_str(),
            "enableRelatedVideos": true,
            "enableAiDisclosure": false
        });
        let v = self.graphql(OP_NPV_TRACK_SUPPLEMENTAL, vars).await?;
        parsers::parse_track_supplemental_sections(&v)
    }

    pub async fn album(&self, uri: &Uri, cursor: PageCursor) -> Result<Album, ApiError> {
        Ok(self.album_page(uri, cursor).await?.album)
    }

    pub async fn album_page(&self, uri: &Uri, cursor: PageCursor) -> Result<AlbumPage, ApiError> {
        if uri.as_str().starts_with("spotify:prerelease:") {
            let (op, vars) = if cursor.offset == 0 {
                (OP_ALBUM_PRERELEASE, json!({"uri":uri.as_str()}))
            } else {
                (OP_ALBUM_PRERELEASE_TRACKS, json!({"uri":uri.as_str(),"offset":cursor.offset,"limit":cursor.limit}))
            };
            let reply = self.graphql(op, vars).await?;
            return parsers::prerelease(&reply, uri, cursor, now_unix_ms());
        }
        let vars = json!({
            "uri": uri.as_str(),
            "locale": "",
            "offset": cursor.offset,
            "limit": cursor.limit
        });
        let v = self.graphql_with_headers(OP_GET_ALBUM, vars, &[("spotify-app-version", "896000000")]).await?;
        parsers::album_page(&v, cursor, now_unix_ms())
    }

    pub async fn album_tracks(&self, uri: &Uri, cursor: PageCursor) -> Result<Page<Track>, ApiError> {
        let vars = json!({
            "uri": uri.as_str(),
            "offset": cursor.offset,
            "limit": cursor.limit
        });
        let v = self.graphql(OP_QUERY_ALBUM_TRACKS, vars).await?;
        parsers::parse_album_tracks(&v, cursor)
    }

    pub async fn album_merch(&self, uri: &Uri) -> Result<AlbumMerch, ApiError> {
        let v = self.graphql(OP_QUERY_ALBUM_MERCH, json!({ "uri": uri.as_str() })).await?;
        parsers::parse_album_merch(&v)
    }

    // -----------------------------------------------------------------------
    // Artist and discography

    pub async fn artist(&self, uri: &Uri) -> Result<Artist, ApiError> {
        Ok(self.artist_details(uri).await?.artist)
    }

    pub async fn artist_details(&self, uri: &Uri) -> Result<ArtistDetails, ApiError> {
        let vars = json!({
            "uri": uri.as_str(),
            "locale": "",
            "preReleaseV2": true,
            "includeMusicVideoPreviews": false
        });
        let v = self.graphql_with_headers(OP_ARTIST_OVERVIEW, vars, &[("spotify-app-version", "896000000")]).await?;
        let part = |name: &str| format!("/data/artistUnion/{name}");
        let parts = ["profile", "discography", "discography/topTracks", "relatedContent"].map(part);
        parsers::no_errors(&v, &parts.each_ref().map(String::as_str))?;
        parsers::artist_details(&v, now_unix_ms())
    }

    pub async fn artist_discography_overview(&self, uri: &Uri) -> Result<ArtistDiscographyOverview, ApiError> {
        let v = self.graphql(OP_ARTIST_DISCOGRAPHY_OVERVIEW, json!({ "uri": uri.as_str() })).await?;
        parsers::parse_artist_discography_overview(&v)
    }

    pub async fn artist_discography(
        &self,
        uri: &Uri,
        kind: DiscographyKind,
        cursor: PageCursor,
    ) -> Result<Page<AlbumSummary>, ApiError> {
        self.artist_discography_ordered(uri, kind, DiscographyOrder::DateDesc, cursor).await
    }

    pub async fn artist_discography_ordered(
        &self,
        uri: &Uri,
        kind: DiscographyKind,
        order: DiscographyOrder,
        cursor: PageCursor,
    ) -> Result<Page<AlbumSummary>, ApiError> {
        let op = match kind {
            DiscographyKind::All => OP_ARTIST_DISCOGRAPHY_ALL,
            DiscographyKind::Albums => OP_ARTIST_DISCOGRAPHY_ALBUMS,
            DiscographyKind::Singles => OP_ARTIST_DISCOGRAPHY_SINGLES,
            DiscographyKind::Compilations => OP_ARTIST_DISCOGRAPHY_COMPILATIONS,
        };
        let vars = json!({
            "uri": uri.as_str(),
            "offset": cursor.offset,
            "limit": cursor.limit,
            "order": order.as_api_str()
        });
        let v = self.graphql(op, vars).await?;
        let list = parsers::discography_field(kind);
        parsers::has_rows(&v, &[&format!("/data/artistUnion/discography/{list}/items")])?;
        Ok(parsers::parse_artist_discography(&v, kind, cursor))
    }

    pub async fn artist_shelf(&self, uri: &Uri, shelf: ArtistShelfKind) -> Result<Vec<EntityCard>, ApiError> {
        let op = match shelf {
            ArtistShelfKind::AppearsOn => OP_ARTIST_APPEARS_ON,
            ArtistShelfKind::Related => OP_ARTIST_RELATED,
            ArtistShelfKind::Featuring => OP_ARTIST_FEATURING,
        };
        let v = self.graphql(op, json!({ "uri": uri.as_str() })).await?;
        parsers::has_rows(&v, &[parsers::shelf_items(shelf)])?;
        Ok(parsers::parse_artist_shelf(&v, shelf))
    }

    // -----------------------------------------------------------------------
    // Playlist with paging and Liked Songs

    pub async fn playlist(&self, uri: &Uri, cursor: PageCursor) -> Result<Playlist, ApiError> {
        let canonical = uri.canonical_playlist();
        let vars = json!({
            "uri": canonical.as_str(),
            "offset": cursor.offset,
            "limit": cursor.limit,
            "enableWatchFeedEntrypoint": true,
            "includeEpisodeContentRatingsV2": true
        });
        let v = self.graphql(OP_FETCH_PLAYLIST, vars).await?;
        parsers::parse_playlist(&v, &canonical, cursor)
    }

    /// Convenience helper that pages through all items of a playlist (capped at 100,000 items).
    pub async fn playlist_all(&self, uri: &Uri) -> Result<Playlist, ApiError> {
        let mut cursor = PageCursor::first(500);
        let mut combined = self.playlist(uri, cursor.clone()).await?;
        let mut seen = std::collections::HashSet::new();
        seen.extend(combined.items.iter().filter(|row| !row.uid.is_empty()).map(|row| row.uid.clone()));
        while let Some(next) = combined.next_cursor.take() {
            if next.offset >= 100_000 || next.offset <= cursor.offset {
                break;
            }
            cursor = next;
            let page = self.playlist(uri, cursor.clone()).await?;
            let repeated_anonymous_page = !page.items.is_empty()
                && page.items.iter().all(|row| row.uid.is_empty())
                && combined.items.ends_with(&page.items);
            if repeated_anonymous_page
                || page.uri != combined.uri
                || page.revision != combined.revision
                || page.items.iter().any(|row| !row.uid.is_empty() && !seen.insert(row.uid.clone()))
            {
                return Err(ApiError::Decode("playlist changed or repeated rows during paging".into()));
            }
            combined.total_count = combined.total_count.max(page.total_count);
            combined.total_duration_ms = combined.total_duration_ms.saturating_add(page.total_duration_ms);
            combined.items.extend(page.items);
            combined.next_cursor = page.next_cursor;
        }
        Ok(combined)
    }

    pub async fn playlist_recommendations(
        &self,
        playlist: &Uri,
        skip: &[Uri],
        count: usize,
    ) -> Result<Page<Track>, ApiError> {
        if playlist.kind() != UriKind::Playlist || !(1..=20).contains(&count) {
            return Err(ApiError::InvalidInput("invalid playlist extender request".into()));
        }
        let ids: Vec<_> = skip.iter().filter(|u| u.kind() == UriKind::Track).map(Uri::id).collect();
        let body = json!({"playlistURI":playlist.canonical_playlist().as_str(),"trackSkipIDs":ids,"numResults":count});
        let reply = self.spclient_post_json("/playlistextender/extendp/", &body).await?;
        let mut page = parsers::playlist_recommendations(&reply)?;
        let mut seen: std::collections::HashSet<Uri> = skip.iter().cloned().collect();
        page.items.retain(|t| seen.insert(t.uri.clone()));
        page.items.truncate(count);
        (page.limit, page.total) = (page.items.len() as u64, Some(page.items.len() as u64));
        Ok(page)
    }

    pub async fn liked_songs(&self, cursor: PageCursor) -> Result<Page<Track>, ApiError> {
        let vars = json!({
            "offset": cursor.offset,
            "limit": cursor.limit
        });
        let v = self.graphql(OP_FETCH_LIBRARY_TRACKS, vars).await?;
        parsers::parse_liked_songs(&v, cursor)
    }

    // -----------------------------------------------------------------------
    // Library v3 with folders and filters

    pub async fn library(&self, query: &LibraryQuery) -> Result<LibraryPage, ApiError> {
        let mut page = self.library_places(query).await?;
        parsers::drop_gone(&mut page.items);
        Ok(page)
    }

    async fn library_places(&self, query: &LibraryQuery) -> Result<LibraryPage, ApiError> {
        let filters: Value = if query.filters.is_empty() {
            Value::Null
        } else {
            json!(query.filters.iter().map(|f| f.as_api_str()).collect::<Vec<_>>())
        };
        let order: Value = match query.order {
            Some(o) => json!(o.as_api_str()),
            None => Value::Null,
        };
        let text_filter: Value = match &query.text_filter {
            Some(t) if !t.is_empty() => json!(t),
            _ => Value::Null,
        };
        let expanded: Value = if query.expanded_folders.is_empty() {
            Value::Null
        } else {
            json!(query.expanded_folders.iter().map(Uri::as_str).collect::<Vec<_>>())
        };
        let folder_uri: Value = match &query.folder_uri {
            Some(u) => json!(u.as_str()),
            None => Value::Null,
        };
        let vars = json!({
            "filters": filters,
            "order": order,
            "textFilter": text_filter,
            "features": ["LIKED_SONGS", "YOUR_EPISODES_V2", "PRERELEASES", "PRERELEASES_V2", "EVENTS"],
            "limit": query.cursor.limit,
            "offset": query.cursor.offset,
            "flatten": query.flatten,
            "expandedFolders": expanded,
            "folderUri": folder_uri,
            "includeFoldersWhenFlattening": true
        });
        let v = self.graphql(OP_LIBRARY_V3, vars).await?;
        parsers::library_places(&v, query.cursor.clone())
    }

    pub async fn folder(&self, uri: &Uri, cursor: PageCursor) -> Result<Folder, ApiError> {
        let page = self.library(&LibraryQuery { folder_uri: Some(uri.clone()), cursor, ..Default::default() }).await?;
        Ok(Folder {
            uri: uri.clone(),
            name: Arc::from(""),
            playlist_count: Some(page.total_count),
            items: page.items,
            next_cursor: page.next_cursor,
        })
    }

    // -----------------------------------------------------------------------
    // Profile with paged followers, following, public playlists, top artists & tracks

    pub async fn account_profile(&self) -> Result<AccountProfile, ApiError> {
        let (prof, acct) = tokio::join!(
            self.graphql(OP_PROFILE_ATTRIBUTES, json!({})),
            self.graphql(OP_ACCOUNT_ATTRIBUTES, json!({}))
        );
        parsers::parse_account_profile(&prof?, Some(&acct?))
    }

    pub async fn profile(&self, username: &str, playlist_limit: u32, artist_limit: u32) -> Result<Profile, ApiError> {
        let episode_limit = if playlist_limit == 0 && artist_limit == 0 { 0 } else { 10 };
        self.profile_with_limits(username, playlist_limit, artist_limit, episode_limit).await
    }

    pub async fn profile_with_limits(
        &self,
        username: &str,
        playlist_limit: u32,
        artist_limit: u32,
        episode_limit: u32,
    ) -> Result<Profile, ApiError> {
        let name = strip_user_prefix(username);
        let path = format!(
            "/user-profile-view/v3/profile/{}?playlist_limit={playlist_limit}&artist_limit={artist_limit}&episode_limit={episode_limit}&market=from_token",
            encode_uri_component(name)
        );
        let bytes = self.spclient_get_proto(&path).await?;
        parsers::parse_profile_view_proto(&bytes, name)
    }

    pub async fn profile_followers(&self, username: &str, cursor: PageCursor) -> Result<Page<ProfilePerson>, ApiError> {
        let name = strip_user_prefix(username);
        let path = format!("/user-profile-view/v3/profile/{}/followers?market=from_token", encode_uri_component(name));
        let bytes = self.spclient_get_proto(&path).await?;
        let people = parsers::parse_profile_people_proto(&bytes)?;
        Ok(slice_or_page_list(people, cursor))
    }

    pub async fn profile_following(&self, username: &str, cursor: PageCursor) -> Result<Page<ProfilePerson>, ApiError> {
        let name = strip_user_prefix(username);
        let path = format!("/user-profile-view/v3/profile/{}/following?market=from_token", encode_uri_component(name));
        let bytes = self.spclient_get_proto(&path).await?;
        let people = parsers::parse_profile_people_proto(&bytes)?;
        Ok(slice_or_page_list(people, cursor))
    }

    pub async fn profile_public_playlists(
        &self,
        username: &str,
        cursor: PageCursor,
    ) -> Result<Page<PlaylistSummary>, ApiError> {
        let name = strip_user_prefix(username);
        let path = format!(
            "/user-profile-view/v3/profile/{}/playlists?offset={}&limit={}&market=from_token",
            encode_uri_component(name),
            cursor.offset,
            cursor.limit
        );
        let bytes = self.spclient_get_proto(&path).await?;
        parsers::parse_profile_playlists_proto(&bytes, cursor)
    }

    pub async fn profile_privacy_settings(&self, username: &str) -> Result<ProfilePrivacySettings, ApiError> {
        let name = strip_user_prefix(username);
        let mut req_body = Vec::new();
        if !name.is_empty() {
            write_string_field(&mut req_body, 1, name);
        }
        let bytes = self.spclient_post_proto("/profile-privacy/v2/read-settings", req_body).await?;
        parsers::parse_profile_privacy_proto(&bytes)
    }

    pub async fn user_top_content(
        &self,
        include_artists: bool,
        artists_cursor: PageCursor,
        include_tracks: bool,
        tracks_cursor: PageCursor,
        time_range: TimeRange,
    ) -> Result<TopContent, ApiError> {
        let range = time_range.as_api_str();
        let vars = json!({
            "includeTopArtists": include_artists,
            "topArtistsInput": {
                "offset": artists_cursor.offset,
                "limit": artists_cursor.limit,
                "sortBy": "AFFINITY",
                "timeRange": range
            },
            "includeTopTracks": include_tracks,
            "topTracksInput": {
                "offset": tracks_cursor.offset,
                "limit": tracks_cursor.limit,
                "sortBy": "AFFINITY",
                "timeRange": range
            }
        });
        let v = self.graphql(OP_USER_TOP_CONTENT, vars).await?;
        parsers::no_errors(&v, &["/data/me/profile", "/data/me/profile/topArtists", "/data/me/profile/topTracks"])?;
        Ok(parsers::parse_user_top_content(&v, artists_cursor, tracks_cursor))
    }

    // -----------------------------------------------------------------------
    // Show, Episode, Audiobook

    pub async fn show(&self, uri: &Uri, episodes_cursor: PageCursor) -> Result<Show, ApiError> {
        let meta_vars = json!({
            "uri": uri.as_str(),
            "includeContentCapabilityTrait": false,
            "includeEpisodeContentRatingsV2": true
        });
        let meta_json = self.graphql(OP_SHOW_METADATA_V2, meta_vars).await?;
        let mut show = parsers::parse_show_metadata(&meta_json)?;
        if episodes_cursor.limit > 0 {
            let eps = self.show_episodes(uri, false, episodes_cursor).await?;
            show.total_episodes = eps.total.unwrap_or(eps.items.len() as u64);
            show.episodes = eps.items;
            show.next_cursor = eps.next;
        }
        Ok(show)
    }

    pub async fn audiobook(&self, uri: &Uri, chapters_cursor: PageCursor) -> Result<Audiobook, ApiError> {
        let meta_vars = json!({
            "uri": uri.as_str(),
            "includeContentCapabilityTrait": false,
            "includeEpisodeContentRatingsV2": true
        });
        let meta_json = self.graphql(OP_SHOW_METADATA_V2, meta_vars).await?;
        let mut book = parsers::parse_audiobook_metadata(&meta_json)?;
        if chapters_cursor.limit > 0 {
            let chapters = self.show_episodes(uri, true, chapters_cursor).await?;
            book.total_chapters = chapters.total.unwrap_or(chapters.items.len() as u64);
            book.chapters = chapters.items;
            book.next_cursor = chapters.next;
        }
        Ok(book)
    }

    pub async fn show_episodes(
        &self,
        uri: &Uri,
        is_audiobook: bool,
        cursor: PageCursor,
    ) -> Result<Page<Episode>, ApiError> {
        let op = if is_audiobook { OP_BOOK_CHAPTERS } else { OP_PODCAST_EPISODES };
        let vars = json!({
            "uri": uri.as_str(),
            "offset": cursor.offset,
            "limit": cursor.limit,
            "includeEpisodeContentRatingsV2": true
        });
        let v = self.graphql(op, vars).await?;
        parsers::parse_episode_page(&v, is_audiobook, cursor)
    }

    pub async fn episode(&self, uri: &Uri) -> Result<Episode, ApiError> {
        let vars = json!({
            "uri": uri.as_str(),
            "includeEpisodeContentRatingsV2": true
        });
        let v = self.graphql(OP_GET_EPISODE_OR_CHAPTER, vars).await?;
        parsers::parse_episode(&v)
    }

    // -----------------------------------------------------------------------
    // Lyrics, Credits, Extracted & Dynamic colors

    pub async fn lyrics(&self, track_uri: &Uri, image_url: &str) -> Result<Lyrics, ApiError> {
        self.lyrics_with_options(track_uri, image_url, false, None).await
    }

    pub async fn lyrics_with_options(
        &self,
        track_uri: &Uri,
        image_url: &str,
        vocal_removal: bool,
        client_language: Option<&str>,
    ) -> Result<Lyrics, ApiError> {
        let track_id = track_uri.id();
        if track_id.is_empty() {
            return Err(ApiError::InvalidInput("empty track id for lyrics".into()));
        }
        let mut path = format!("/color-lyrics/v2/track/{}", encode_uri_component(track_id));
        if !image_url.is_empty() {
            path.push_str("/image/");
            path.push_str(&encode_uri_component(image_url));
        }
        path.push_str(&format!("?format=json&vocalRemoval={vocal_removal}&market=from_token"));
        if let Some(lang) = client_language.filter(|s| !s.is_empty()) {
            path.push_str("&clientLanguage=");
            path.push_str(&encode_uri_component(lang));
        }
        let v = self.spclient_get_json(&path).await?;
        parsers::parse_lyrics(&v)
    }

    pub async fn track_credits(&self, track_uri: &Uri) -> Result<TrackCredits, ApiError> {
        let v = self
            .graphql(
                OP_TRACK_CREDITS,
                json!({
                    "trackUri": track_uri.as_str(),
                    "contributorsLimit": 100,
                    "contributorsOffset": 0,
                    "enableAiDisclosure": false
                }),
            )
            .await?;
        Ok(parsers::parse_track_credits(&v))
    }

    pub async fn extracted_colors(&self, image_uris: &[&str]) -> Result<Vec<Option<ExtractedColor>>, ApiError> {
        if image_uris.is_empty() {
            return Ok(Vec::new());
        }
        let v = self.graphql(OP_FETCH_EXTRACTED_COLORS, json!({ "imageUris": image_uris })).await?;
        Ok(parsers::parse_extracted_colors_batch(&v))
    }

    pub async fn dynamic_colors(&self, image_uris: &[&str]) -> Result<Vec<Option<DynamicColors>>, ApiError> {
        if image_uris.is_empty() {
            return Ok(Vec::new());
        }
        let v = self.graphql(OP_DYNAMIC_COLORS_BY_URIS, json!({ "imageUris": image_uris })).await?;
        Ok(parsers::parse_dynamic_colors_batch(&v))
    }

    pub async fn entity_extracted_color(&self, uri: &Uri) -> Result<Option<ExtractedColor>, ApiError> {
        let op = match uri.kind() {
            UriKind::Track => OP_EXTRACTED_COLOR_TRACK,
            UriKind::Album => OP_EXTRACTED_COLOR_ALBUM,
            UriKind::Artist => OP_EXTRACTED_COLOR_ARTIST,
            UriKind::Playlist => OP_EXTRACTED_COLOR_PLAYLIST,
            UriKind::Show => OP_EXTRACTED_COLOR_PODCAST,
            UriKind::Episode => OP_EXTRACTED_COLOR_EPISODE,
            _ => {
                return Err(ApiError::InvalidInput("unsupported entity kind for color extraction".into()));
            }
        };
        let v = self.graphql(op, json!({ "uri": uri.as_str() })).await?;
        Ok(parsers::parse_entity_extracted_color(&v))
    }

    // -----------------------------------------------------------------------
    // Follow / Like / Pin

    pub async fn are_in_library(&self, uris: &[Uri]) -> Result<Vec<(Uri, bool)>, ApiError> {
        if uris.is_empty() {
            return Ok(Vec::new());
        }
        let raw: Vec<&str> = uris.iter().map(Uri::as_str).collect();
        let v = self.graphql(OP_ARE_ENTITIES_IN_LIBRARY, json!({ "uris": raw })).await?;
        let invalid = || ApiError::Decode("incomplete library membership response".into());
        let lookups = v
            .pointer("/data/lookup")
            .and_then(Value::as_array)
            .filter(|rows| rows.len() == uris.len())
            .ok_or_else(invalid)?;
        uris.iter()
            .zip(lookups)
            .filter_map(|(uri, row)| {
                if row.get("_uri").and_then(Value::as_str).is_some_and(|id| id != uri.as_str()) {
                    return Some(Err(invalid()));
                }
                // Something Spotify does not give out here, such as an episode that is gone. The others still count.
                let saved = row.pointer("/data/saved").and_then(Value::as_bool)?;
                Some(Ok((uri.clone(), saved)))
            })
            .collect()
    }

    pub async fn add_to_library(&self, uris: &[Uri]) -> Result<(), ApiError> {
        if uris.is_empty() {
            return Ok(());
        }
        let raw: Vec<&str> = uris.iter().map(Uri::as_str).collect();
        self.graphql(OP_ADD_TO_LIBRARY, json!({ "libraryItemUris": raw, "interactionId": Value::Null })).await?;
        Ok(())
    }

    pub async fn remove_from_library(&self, uris: &[Uri]) -> Result<(), ApiError> {
        if uris.is_empty() {
            return Ok(());
        }
        let raw: Vec<&str> = uris.iter().map(Uri::as_str).collect();
        self.graphql(OP_REMOVE_FROM_LIBRARY, json!({ "libraryItemUris": raw })).await?;
        Ok(())
    }

    pub async fn pin_library_item(&self, uri: &Uri) -> Result<(), ApiError> {
        self.graphql(OP_PIN_LIBRARY_ITEM, json!({ "pinnableItemUri": uri.as_str() })).await?;
        Ok(())
    }

    pub async fn unpin_library_item(&self, uri: &Uri) -> Result<(), ApiError> {
        self.graphql(OP_UNPIN_LIBRARY_ITEM, json!({ "pinnableItemUri": uri.as_str() })).await?;
        Ok(())
    }

    pub async fn is_following_users(&self, uris: &[Uri]) -> Result<Vec<(Uri, bool)>, ApiError> {
        if uris.is_empty() {
            return Ok(Vec::new());
        }
        let raw: Vec<&str> = uris.iter().map(Uri::as_str).collect();
        let v = self.graphql(OP_IS_FOLLOWING_USERS, json!({ "uris": raw })).await?;
        let invalid = || ApiError::Decode("incomplete following response".into());
        let users = v
            .pointer("/data/users")
            .and_then(Value::as_array)
            .filter(|rows| rows.len() == uris.len())
            .ok_or_else(invalid)?;
        users
            .iter()
            // The others still count, like in the library.
            .filter(|user| user["__typename"] != "GenericError" && user["__typename"] != "NotFound")
            .map(|user| {
                let uri = user.get("uri").and_then(Value::as_str).and_then(Uri::from_api).ok_or_else(invalid)?;
                let following = user.get("following").and_then(Value::as_bool).ok_or_else(invalid)?;
                Ok((uri, following))
            })
            .collect()
    }

    pub async fn follow_users(&self, usernames: &[&str]) -> Result<(), ApiError> {
        if usernames.is_empty() {
            return Ok(());
        }
        let names: Vec<&str> = usernames.iter().map(|u| strip_user_prefix(u)).collect();
        self.graphql(OP_FOLLOW_USERS, json!({ "usernames": names })).await?;
        Ok(())
    }

    pub async fn unfollow_users(&self, usernames: &[&str]) -> Result<(), ApiError> {
        if usernames.is_empty() {
            return Ok(());
        }
        let names: Vec<&str> = usernames.iter().map(|u| strip_user_prefix(u)).collect();
        self.graphql(OP_UNFOLLOW_USERS, json!({ "usernames": names })).await?;
        Ok(())
    }

    // -----------------------------------------------------------------------
    // Playlist editing & rootlist/folder management

    pub async fn add_to_playlist(
        &self,
        playlist_uri: &Uri,
        item_uris: &[Uri],
        position: PlaylistPosition,
    ) -> Result<(), ApiError> {
        if item_uris.is_empty() {
            return Ok(());
        }
        let place = playlist_position_json(&position)?;
        if item_uris.iter().any(|uri| uri.kind() == UriKind::Local) {
            return self.add_rows(playlist_uri, item_uris, position).await;
        }
        let items: Vec<&str> = item_uris.iter().map(Uri::as_str).collect();
        self.graphql(
            OP_ADD_TO_PLAYLIST,
            json!({
                "playlistUri": playlist_uri.canonical_playlist().as_str(),
                "playlistItemUris": items,
                "newPosition": place,
                "interactionId": Value::Null
            }),
        )
        .await?;
        Ok(())
    }

    /// Adds to the list itself, as the core of the official client does with every row. Songs of a PC go this way.
    async fn add_rows(&self, playlist: &Uri, uris: &[Uri], position: PlaylistPosition) -> Result<(), ApiError> {
        let timestamp = now_unix_ms().to_string();
        let item = |uri: &Uri| json!({ "uri": uri.as_str(), "attributes": { "timestamp": timestamp } });
        let items: Vec<_> = uris.iter().map(item).collect();
        let end = if position == PlaylistPosition::Top { "addFirst" } else { "addLast" };
        self.change_list(playlist, vec![json!({ "kind": "ADD", "add": { "items": items, (end): true } })]).await?;
        if matches!(position, PlaylistPosition::Top | PlaylistPosition::Bottom) {
            return Ok(());
        }
        // A place in the middle was refused here, so the new rows are moved there. They are in the list by now, and
        // when they cannot be moved they stay at its end: a failure would make the user add them twice.
        if let Ok(rows) = self.playlist_all(playlist).await.map(|list| list.items) {
            let new = &rows[rows.len().saturating_sub(uris.len())..];
            if new.iter().map(|row| row.content.uri()).eq(uris) {
                let uids: Vec<&str> = new.iter().map(|row| row.uid.as_ref()).collect();
                let _ = self.move_playlist_items(playlist, &uids, position).await;
            }
        }
        Ok(())
    }

    async fn change_list(&self, playlist: &Uri, ops: Vec<Value>) -> Result<(), ApiError> {
        let path = format!("/playlist/v2/playlist/{}/changes", encode_segment(playlist.canonical_playlist().id()));
        self.spclient_post_json(&path, &list_changes_payload(ops)).await.map(drop)
    }

    pub async fn remove_from_playlist(&self, playlist_uri: &Uri, uids: &[&str]) -> Result<(), ApiError> {
        if uids.iter().any(|uid| uid.trim().is_empty()) {
            return Err(ApiError::InvalidInput("missing playlist row uid".into()));
        }
        if uids.is_empty() {
            return Ok(());
        }
        self.graphql(
            OP_REMOVE_FROM_PLAYLIST,
            json!({
                "playlistUri": playlist_uri.canonical_playlist().as_str(),
                "uids": uids
            }),
        )
        .await?;
        Ok(())
    }

    pub async fn move_playlist_items(
        &self,
        playlist_uri: &Uri,
        uids: &[&str],
        position: PlaylistPosition,
    ) -> Result<(), ApiError> {
        if uids.iter().any(|uid| uid.trim().is_empty()) {
            return Err(ApiError::InvalidInput("missing playlist row uid".into()));
        }
        if uids.is_empty() {
            return Ok(());
        }
        self.graphql(
            OP_MOVE_ITEMS_IN_PLAYLIST,
            json!({
                "playlistUri": playlist_uri.canonical_playlist().as_str(),
                "uids": uids,
                "newPosition": playlist_position_json(&position)?
            }),
        )
        .await?;
        Ok(())
    }

    pub async fn create_playlist(
        &self,
        username: &str,
        name: &str,
        position: RootlistPosition,
    ) -> Result<Uri, ApiError> {
        self.new_playlist(username, name, position).await.map(|(uri, _)| uri)
    }

    /// Creates a playlist and says at which revision it is, when the server does.
    pub(crate) async fn new_playlist(
        &self,
        username: &str,
        name: &str,
        position: RootlistPosition,
    ) -> Result<(Uri, Option<String>), ApiError> {
        if name.trim().is_empty() {
            return Err(ApiError::InvalidInput("playlist name cannot be empty".into()));
        }
        let body = json!({
            "ops": [{
                "kind": "UPDATE_LIST_ATTRIBUTES",
                "updateListAttributes": {
                    "newAttributes": { "values": { "name": name } }
                }
            }]
        });
        let resp = self.spclient_post_json("/playlist/v2/playlist", &body).await?;
        let uri_str = resp
            .get("uri")
            .and_then(Value::as_str)
            .ok_or_else(|| ApiError::Decode("create playlist response missing uri".into()))?;
        let uri =
            Uri::from_api(uri_str).ok_or_else(|| ApiError::Decode("create playlist returned empty uri".into()))?;
        self.add_to_rootlist(username, std::slice::from_ref(&uri), position).await?;
        let revision = resp.get("revision").and_then(Value::as_str).filter(|r| !r.is_empty()).map(str::to_owned);
        Ok((uri, revision))
    }

    pub async fn delete_playlist(&self, username: &str, playlist_uri: &Uri) -> Result<(), ApiError> {
        self.remove_from_rootlist(username, std::slice::from_ref(playlist_uri)).await
    }

    pub async fn update_playlist_metadata(
        &self,
        playlist_uri: &Uri,
        update: &PlaylistMetadataUpdate,
    ) -> Result<(), ApiError> {
        let mut values = Map::new();
        if let Some(name) = &update.name {
            if name.trim().is_empty() {
                return Err(ApiError::InvalidInput("playlist name cannot be empty".into()));
            }
            values.insert("name".into(), json!(name));
        }
        if let Some(desc) = &update.description {
            values.insert("description".into(), json!(desc));
        }
        let mut no_value = Vec::new();
        if update.clear_description {
            no_value.push("LIST_DESCRIPTION");
        }
        self.change_playlist_attributes(playlist_uri, values, &no_value).await
    }

    /// Sets some attributes of a playlist and clears others.
    pub(crate) async fn change_playlist_attributes(
        &self,
        playlist_uri: &Uri,
        values: Map<String, Value>,
        no_value: &[&str],
    ) -> Result<(), ApiError> {
        if values.is_empty() && no_value.is_empty() {
            return Ok(());
        }
        let mut attrs = Map::new();
        // The server refuses a change without it, even if everything is taken away.
        attrs.insert("values".into(), Value::Object(values));
        if !no_value.is_empty() {
            attrs.insert("noValue".into(), json!(no_value));
        }
        let ops = vec![json!({
            "kind": "UPDATE_LIST_ATTRIBUTES",
            "updateListAttributes": { "newAttributes": Value::Object(attrs) }
        })];
        self.change_list(playlist_uri, ops).await
    }

    /// The playlist behind "Go to song radio" and "Go to artist radio".
    pub async fn radio(&self, seed: &Uri) -> Result<Uri, ApiError> {
        let path = format!("/inspiredby-mix/v2/seed_to_playlist/{}?response-format=json", seed.as_str());
        let answer = self.spclient_get_json(&path).await?;
        let uri = answer.pointer("/mediaItems/0/uri").and_then(Value::as_str).unwrap_or_default();
        Uri::parse(uri).map_err(|_| ApiError::Decode("radio without a playlist".into()))
    }

    pub async fn set_playlist_public(&self, username: &str, playlist_uri: &Uri, public: bool) -> Result<(), ApiError> {
        let ops = vec![json!({
            "kind": "UPDATE_ITEM_ATTRIBUTES",
            "updateItemAttributes": {
                "newAttributes": { "values": { "public": public } },
                "item": { "uri": playlist_uri.canonical_playlist().as_str() }
            }
        })];
        self.rootlist_changes(username, &list_changes_payload(ops)).await
    }

    pub async fn add_to_rootlist(
        &self,
        username: &str,
        uris: &[Uri],
        position: RootlistPosition,
    ) -> Result<(), ApiError> {
        if uris.is_empty() {
            return Ok(());
        }
        let ts = now_unix_ms().to_string();
        let mut add = Map::new();
        apply_rootlist_position(&position, &mut add);
        let items: Vec<Value> =
            uris.iter().map(|u| json!({ "uri": u.as_str(), "attributes": { "timestamp": ts } })).collect();
        add.insert("items".into(), Value::Array(items));
        let ops = vec![json!({ "kind": "ADD", "add": Value::Object(add) })];
        self.rootlist_changes(username, &list_changes_payload(ops)).await
    }

    pub async fn remove_from_rootlist(&self, username: &str, uris: &[Uri]) -> Result<(), ApiError> {
        if uris.is_empty() {
            return Ok(());
        }
        let items: Vec<Value> = uris.iter().map(|u| json!({ "uri": u.as_str() })).collect();
        let ops = vec![json!({
            "kind": "REM",
            "rem": { "itemsAsKey": true, "items": items }
        })];
        self.rootlist_changes(username, &list_changes_payload(ops)).await
    }

    pub async fn move_in_rootlist(
        &self,
        username: &str,
        uris: &[Uri],
        position: RootlistPosition,
    ) -> Result<(), ApiError> {
        if uris.is_empty() {
            return Ok(());
        }
        let mut mov = Map::new();
        let items: Vec<Value> = uris.iter().map(|u| json!({ "uri": u.as_str(), "attributes": {} })).collect();
        mov.insert("items".into(), Value::Array(items));
        apply_rootlist_position(&position, &mut mov);
        let ops = vec![json!({ "kind": "MOV", "mov": Value::Object(mov) })];
        self.rootlist_changes(username, &list_changes_payload(ops)).await
    }

    pub async fn create_folder(&self, username: &str, name: &str, position: RootlistPosition) -> Result<Uri, ApiError> {
        if name.trim().is_empty() {
            return Err(ApiError::InvalidInput("folder name cannot be empty".into()));
        }
        let user = strip_user_prefix(username);
        let hash = random_hex_8();
        let folder_uri = Uri::folder(user, &hash);
        let start = format!("spotify:start-group:{hash}:{}", encode_folder_name(name));
        let end = format!("spotify:end-group:{hash}");
        let ts = now_unix_ms().to_string();
        let mut add = Map::new();
        apply_rootlist_position(&position, &mut add);
        add.insert(
            "items".into(),
            json!([
                { "uri": start, "attributes": { "timestamp": ts } },
                { "uri": end, "attributes": { "timestamp": ts } }
            ]),
        );
        let ops = vec![json!({ "kind": "ADD", "add": Value::Object(add) })];
        self.rootlist_changes(user, &list_changes_payload(ops)).await?;
        Ok(folder_uri)
    }

    pub async fn rename_folder(&self, username: &str, folder_uri: &Uri, new_name: &str) -> Result<(), ApiError> {
        if new_name.trim().is_empty() {
            return Err(ApiError::InvalidInput("folder name cannot be empty".into()));
        }
        let hash = folder_uri.folder_hash().ok_or_else(|| ApiError::InvalidInput("not a folder URI".into()))?;
        let baseline = format!("spotify:start-group:{hash}");
        let encoded = encode_folder_name(new_name);
        let new_start = format!("spotify:start-group:{hash}:{encoded}");
        let temp_start = format!("spotify:start-group:{}:{encoded}", random_hex_8());
        let ts = now_unix_ms().to_string();
        let ops = vec![
            json!({
                "kind": "ADD",
                "add": {
                    "addBeforeItem": { "uri": baseline, "attributes": {} },
                    "items": [{ "uri": temp_start, "attributes": { "timestamp": ts } }]
                }
            }),
            json!({
                "kind": "REM",
                "rem": { "itemsAsKey": true, "items": [{ "uri": baseline }] }
            }),
            json!({
                "kind": "ADD",
                "add": {
                    "addBeforeItem": { "uri": temp_start, "attributes": {} },
                    "items": [{ "uri": new_start, "attributes": { "timestamp": ts } }]
                }
            }),
            json!({
                "kind": "REM",
                "rem": { "itemsAsKey": true, "items": [{ "uri": temp_start }] }
            }),
        ];
        self.rootlist_changes(username, &list_changes_payload(ops)).await
    }

    pub async fn delete_folder(&self, username: &str, folder_uri: &Uri) -> Result<(), ApiError> {
        let hash = folder_uri.folder_hash().ok_or_else(|| ApiError::InvalidInput("not a folder URI".into()))?;
        let user = strip_user_prefix(username);
        let root_path = format!("/playlist/v2/user/{}/rootlist?format=json", encode_segment(user));
        let root = self.spclient_get_json(&root_path).await?;
        let items = root.pointer("/contents/items").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
        let start_prefix = format!("spotify:start-group:{hash}");
        let start_idx = items
            .iter()
            .position(|it| {
                it.get("uri")
                    .and_then(Value::as_str)
                    .is_some_and(|u| u == start_prefix || u.starts_with(&format!("{start_prefix}:")))
            })
            .ok_or_else(|| ApiError::InvalidInput("folder start marker missing in rootlist".into()))?;
        let end_uri = format!("spotify:end-group:{hash}");
        let end_idx = items[start_idx..]
            .iter()
            .position(|it| it.get("uri").and_then(Value::as_str) == Some(end_uri.as_str()))
            .map(|rel| start_idx + rel)
            .ok_or_else(|| ApiError::InvalidInput("folder end marker missing in rootlist".into()))?;
        let revision = root
            .get("revision")
            .and_then(Value::as_str)
            .ok_or_else(|| ApiError::Decode("rootlist response missing revision".into()))?;
        let body = json!({
            "baseRevision": revision,
            "deltas": [{
                "ops": [{
                    "kind": "REM",
                    "rem": { "fromIndex": start_idx, "length": end_idx - start_idx + 1 }
                }],
                "info": { "source": { "client": "WEBPLAYER" } }
            }],
            "wantResultingRevisions": false,
            "wantSyncResult": false,
            "nonces": []
        });
        self.rootlist_changes(user, &body).await
    }

    async fn rootlist_changes(&self, username: &str, body: &Value) -> Result<(), ApiError> {
        let user = strip_user_prefix(username);
        let path = format!("/playlist/v2/user/{}/rootlist/changes", encode_segment(user));
        self.spclient_post_json(&path, body).await?;
        Ok(())
    }
}

pub(crate) fn ensure_http_ok(status: &u16, _body: &[u8]) -> Result<(), ApiError> {
    if (200..300).contains(status) {
        return Ok(());
    }
    let msg = "request failed".to_owned();
    match *status {
        401 => Err(ApiError::Unauthorized),
        403 => Err(ApiError::Forbidden { message: msg }),
        429 => Err(ApiError::RateLimited { retry_after: None }),
        other => Err(ApiError::HttpStatus { status: other, message: msg }),
    }
}

fn is_error_result(value: &Value) -> bool {
    value.is_null()
        || value.as_bool() == Some(false)
        || value.get("success").and_then(Value::as_bool) == Some(false)
        || value.get("error").is_some_and(|e| !e.is_null() && e.as_bool() != Some(false))
        || value.get("errors").is_some_and(|e| !e.is_null() && !e.as_array().is_some_and(Vec::is_empty))
        || value.get("__typename").and_then(Value::as_str).is_some_and(|name| {
            name.ends_with("Error")
                || name.ends_with("Denied")
                || name.ends_with("Failure")
                || matches!(name, "NotFound" | "RestrictedContent")
        })
}

fn validate_graphql_response(op: PersistedOperation, value: &Value) -> Result<(), ApiError> {
    // Never include server messages: they can echo request variables or credentials.
    let failed = || ApiError::GraphQl {
        operation: op.name.to_owned(),
        messages: vec!["request failed or result missing (<redacted>)".into()],
    };
    if is_error_result(value) {
        return Err(failed());
    }
    let data = value.get("data").and_then(Value::as_object).ok_or_else(failed)?;
    // A question may be answered with no.
    let bad = |result: &Value| {
        let fine = *result == Value::Bool(false) || (result.is_null() && crate::concerts::may_be_missing(op));
        is_error_result(result) && !(op.is_query() && fine)
    };
    if data.is_empty() || data.values().any(bad) {
        return Err(failed());
    }
    // What the server answers to this one is not known, and the official client does not look at it.
    if !op.is_query() && op != OP_WHATS_NEW_SEEN && !crate::concerts::checked_here(op) {
        // The server names the result as it likes (`addToLibrary` comes back under another name), so only what it says
        // counts. A write that went through must never be reported as failed.
        let mut results = data.iter().filter(|(name, _)| name.as_str() != "__typename").peekable();
        if results.peek().is_none() || !results.all(|(_, result)| mutation_succeeded(result)) {
            return Err(failed());
        }
    }
    Ok(())
}

fn mutation_succeeded(result: &Value) -> bool {
    match result {
        // Errors have been sorted out by their type before. Words alone are no confirmation.
        Value::Object(fields) => !is_error_result(result) && !fields.keys().all(|key| key == "message"),
        Value::Array(items) => !items.is_empty() && items.iter().all(mutation_succeeded),
        Value::Bool(ok) => *ok,
        _ => false,
    }
}

fn playlist_position_json(pos: &PlaylistPosition) -> Result<Value, ApiError> {
    Ok(match pos {
        PlaylistPosition::BeforeUid(uid) | PlaylistPosition::AfterUid(uid) if uid.trim().is_empty() => {
            return Err(ApiError::InvalidInput("missing playlist position uid".into()));
        }
        PlaylistPosition::Top => json!({ "moveType": "TOP_OF_PLAYLIST", "fromUid": Value::Null }),
        PlaylistPosition::Bottom => {
            json!({ "moveType": "BOTTOM_OF_PLAYLIST", "fromUid": Value::Null })
        }
        PlaylistPosition::BeforeUid(uid) => {
            json!({ "moveType": "BEFORE_UID", "fromUid": uid.as_ref() })
        }
        PlaylistPosition::AfterUid(uid) => {
            json!({ "moveType": "AFTER_UID", "fromUid": uid.as_ref() })
        }
    })
}

fn list_changes_payload(ops: Vec<Value>) -> Value {
    json!({
        "deltas": [{
            "ops": ops,
            "info": { "source": { "client": "WEBPLAYER" } }
        }],
        "wantResultingRevisions": false,
        "wantSyncResult": false,
        "nonces": []
    })
}

fn rootlist_ref_uri(uri: &Uri) -> String {
    if let Some(hash) = uri.folder_hash() {
        format!("spotify:start-group:{hash}")
    } else {
        uri.as_str().to_string()
    }
}

fn apply_rootlist_position(pos: &RootlistPosition, obj: &mut Map<String, Value>) {
    match pos {
        RootlistPosition::Top => {
            obj.insert("addFirst".into(), json!(true));
        }
        RootlistPosition::Bottom => {
            obj.insert("addLast".into(), json!(true));
        }
        RootlistPosition::BeforeUri(uri) => {
            obj.insert("addBeforeItem".into(), json!({ "uri": rootlist_ref_uri(uri), "attributes": {} }));
        }
        RootlistPosition::AfterUri(uri) => {
            obj.insert("addAfterItem".into(), json!({ "uri": rootlist_ref_uri(uri), "attributes": {} }));
        }
    }
}

pub(crate) fn strip_user_prefix(s: &str) -> &str {
    s.strip_prefix("spotify:user:").unwrap_or(s)
}

pub(crate) fn encode_segment(s: &str) -> String {
    utf8_percent_encode(s, PATH_SEGMENT_ENCODE).to_string()
}

/// Percent-encoding matching JavaScript `encodeURIComponent` (leaves `A-Za-z0-9-_.!~*'()` raw).
pub(crate) fn encode_uri_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn encode_folder_name(name: &str) -> String {
    let collapsed = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = String::with_capacity(collapsed.len());
    for b in collapsed.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')') {
            out.push(b as char);
        } else if b == b' ' {
            out.push('+');
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub(crate) fn random_hex_8() -> String {
    let mut bytes = [0u8; 8];
    let _ = SystemRandom::new().fill(&mut bytes);
    hex::encode(bytes)
}

/// Both people endpoints return the entire list and accept no offset parameter.
fn slice_or_page_list<T>(items: Vec<T>, cursor: PageCursor) -> Page<T> {
    let total = items.len() as u64;
    let start = cursor.offset.min(total) as usize;
    let end = cursor.offset.saturating_add(cursor.limit).min(total);
    let items = items.into_iter().skip(start).take(end as usize - start).collect();
    Page {
        items,
        offset: cursor.offset,
        limit: cursor.limit,
        total: Some(total),
        next: (cursor.limit > 0 && end < total).then(|| PageCursor::new(end, cursor.limit)),
    }
}
