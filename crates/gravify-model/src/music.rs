//! Tracks, albums, artists, discography, and track credits.

use crate::browse::EntityCard;
use crate::media::{HeaderColors, ImageSet, RgbColor};
use crate::paging::PageCursor;
use crate::uri::Uri;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Compact reference to an artist.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ArtistRef {
    pub uri: Uri,
    pub name: Arc<str>,
}

/// Compact reference to an album.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AlbumRef {
    pub uri: Uri,
    pub name: Arc<str>,
}

/// What the service says about an artist, such as since when there is music.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArtistFact {
    pub kind: ArtistFactKind,
    /// In the language of the user. Empty for [`ArtistFactKind::Verified`].
    pub text: Arc<str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ArtistFactKind {
    Verified,
    Releases,
    EditorialPlaylists,
    Tours,
    Registered,
    FreshFinds,
}

/// A music track row. Uses `Arc<str>` and `Arc<[_]>` so large playlists clone cheaply.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Track {
    pub uri: Uri,
    pub name: Arc<str>,
    pub artists: Arc<[ArtistRef]>,
    #[serde(default)]
    pub album: Option<AlbumRef>,
    pub duration_ms: u64,
    #[serde(default)]
    pub images: ImageSet,
    #[serde(default)]
    pub color: Option<RgbColor>,
    pub playable: bool,
    #[serde(default)]
    pub explicit_disabled: bool,
    pub explicit: bool,
    /// There is a music video of this song.
    #[serde(default)]
    pub has_video: bool,
    /// This is a music video itself.
    #[serde(default)]
    pub is_video: bool,
    pub track_number: u32,
    pub disc_number: u32,
    #[serde(default)]
    pub playcount: Option<u64>,
    #[serde(default)]
    pub added_at: Option<Arc<str>>,
    /// The service could not describe the song this time. It has not gone away.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub incomplete: bool,
}

impl Default for Track {
    fn default() -> Self {
        Self {
            uri: Uri::default(),
            name: Arc::from(""),
            artists: Arc::from([]),
            album: None,
            duration_ms: 0,
            images: ImageSet::default(),
            color: None,
            playable: true,
            explicit_disabled: false,
            explicit: false,
            has_video: false,
            is_video: false,
            track_number: 0,
            disc_number: 0,
            playcount: None,
            added_at: None,
            incomplete: false,
        }
    }
}

impl Track {
    /// Formats comma-separated artist names on demand without storing a duplicate string per row.
    pub fn artist_names(&self) -> String {
        if self.artists.is_empty() {
            return String::new();
        }
        let mut out = String::new();
        for (i, a) in self.artists.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            out.push_str(&a.name);
        }
        out
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ReleaseKind {
    #[default]
    Album,
    Single,
    Ep,
    Compilation,
}

impl ReleaseKind {
    pub fn from_api(value: &str) -> Self {
        match value.to_ascii_uppercase().as_str() {
            "SINGLE" => Self::Single,
            "EP" => Self::Ep,
            "COMPILATION" => Self::Compilation,
            _ => Self::Album,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Album => "Album",
            Self::Single => "Single",
            Self::Ep => "EP",
            Self::Compilation => "Compilation",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ReleaseDate {
    pub year: Option<u32>,
    pub month: Option<u8>,
    pub day: Option<u8>,
    pub iso: Option<Arc<str>>,
}

/// Summary card for an album or discography entry.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlbumSummary {
    pub uri: Uri,
    pub name: Arc<str>,
    pub artists: Arc<[ArtistRef]>,
    pub release_kind: ReleaseKind,
    pub release_date: ReleaseDate,
    pub images: ImageSet,
    pub color: Option<RgbColor>,
    pub track_count: Option<u64>,
}

/// Full album page with a page of tracks.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Album {
    pub uri: Uri,
    pub name: Arc<str>,
    pub artists: Arc<[ArtistRef]>,
    pub release_kind: ReleaseKind,
    pub release_date: ReleaseDate,
    pub images: ImageSet,
    pub color: Option<RgbColor>,
    #[serde(default)]
    pub shades: Option<HeaderColors>,
    /// Picture of the button for short clips. Without clips there is none.
    #[serde(default)]
    pub feed: ImageSet,
    /// Watch feed URI (`watchFeedEntrypoint.entrypointUri`).
    #[serde(default)]
    pub feed_uri: Option<Uri>,
    pub tracks: Vec<Track>,
    pub total_tracks: u64,
    pub total_duration_ms: u64,
    pub label: Option<Arc<str>>,
    pub copyrights: Vec<Arc<str>>,
    pub saved: Option<bool>,
    pub next_cursor: Option<PageCursor>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtistExternalLink {
    pub name: Arc<str>,
    pub url: Arc<str>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtistCity {
    pub city: Arc<str>,
    pub country: Arc<str>,
    pub listeners: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DiscographyKind {
    All,
    Albums,
    Singles,
    Compilations,
}

/// Sort order for `queryArtistDiscography*` queries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DiscographyOrder {
    #[default]
    DateDesc,
    DateAsc,
    NameAsc,
    NameDesc,
}

impl DiscographyOrder {
    pub const fn as_api_str(self) -> &'static str {
        match self {
            Self::DateDesc => "DATE_DESC",
            Self::DateAsc => "DATE_ASC",
            Self::NameAsc => "NAME_ASC",
            Self::NameDesc => "NAME_DESC",
        }
    }
}

/// Discography tab counts returned by `queryArtistDiscographyOverview`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtistDiscographyOverview {
    pub uri: Uri,
    pub name: Arc<str>,
    pub all_count: u64,
    pub albums_count: u64,
    pub singles_count: u64,
    pub compilations_count: u64,
}

/// Merch item attached to an album or track.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MerchItem {
    pub uri: Uri,
    pub name: Arc<str>,
    pub description: Arc<str>,
    pub url: Option<Arc<str>>,
    pub price: Option<Arc<str>>,
    pub images: ImageSet,
}

/// Merch response returned by `queryAlbumMerch`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlbumMerch {
    pub album_name: Arc<str>,
    pub items: Vec<MerchItem>,
    pub total_count: u64,
}

/// The coming concerts of an artist of the song that plays.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OnTour {
    pub artist: Uri,
    /// The first ones. The answer has no pictures of them.
    pub concerts: Vec<Concert>,
    /// How many there are.
    pub total: u64,
}

/// Supplemental Now Playing View sections returned by `npvV2TrackSupplementalSections`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackSupplementalSections {
    pub related_video_uris: Vec<Uri>,
    pub tour: Option<OnTour>,
    pub merch: Vec<MerchItem>,
}

/// Detailed track metadata returned by `GET /metadata/4/track/<hex_gid>`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackMetadata {
    pub track: Track,
    pub gid: Arc<str>,
    pub original_title: Option<Arc<str>>,
    pub popularity: Option<u32>,
    pub has_lyrics: bool,
    pub label: Option<Arc<str>>,
    pub release_date: ReleaseDate,
    pub media_type: Option<Arc<str>>,
    pub isrc: Option<Arc<str>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ArtistShelfKind {
    AppearsOn,
    Related,
    Featuring,
}

/// Full artist overview page.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Artist {
    pub uri: Uri,
    pub name: Arc<str>,
    pub verified: bool,
    pub monthly_listeners: u64,
    pub followers: u64,
    pub bio: Arc<str>,
    #[serde(default)]
    pub bio_links: Vec<crate::TextLink>,
    /// The artist wrote it.
    #[serde(default)]
    pub bio_own: bool,
    pub avatar: ImageSet,
    pub header_image: ImageSet,
    pub gallery: Vec<ImageSet>,
    pub color: Option<RgbColor>,
    #[serde(default)]
    pub shades: Option<HeaderColors>,
    /// Picture of the button for short clips. Without clips there is none.
    #[serde(default)]
    pub feed: ImageSet,
    /// Watch feed URI (`watchFeedEntrypoint.entrypointUri`).
    #[serde(default)]
    pub feed_uri: Option<Uri>,
    pub external_links: Vec<ArtistExternalLink>,
    pub top_cities: Vec<ArtistCity>,
    pub top_tracks: Vec<Track>,
    pub latest_release: Option<AlbumSummary>,
    pub popular_releases: Vec<AlbumSummary>,
    pub albums: Vec<AlbumSummary>,
    pub singles: Vec<AlbumSummary>,
    pub compilations: Vec<AlbumSummary>,
    pub appears_on: Vec<EntityCard>,
    pub featuring: Vec<EntityCard>,
    pub related_artists: Vec<EntityCard>,
    pub saved: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreditContributor {
    pub name: Arc<str>,
    pub role: Arc<str>,
    pub uri: Option<Uri>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreditGroup {
    pub name: Arc<str>,
    pub contributors: Vec<CreditContributor>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackCredits {
    pub groups: Vec<CreditGroup>,
    pub sources: Vec<Arc<str>>,
}

/// One artist listed on a Watch Feed card.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchFeedArtist {
    pub uri: Uri,
    pub name: Arc<str>,
    #[serde(default)]
    pub avatar: ImageSet,
    #[serde(default)]
    pub saved: Option<bool>,
    #[serde(default)]
    pub monthly_listeners: Option<u64>,
}

/// Hashtag pill attached to a Watch Feed card.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchFeedHashtag {
    pub title: Arc<str>,
    pub uri: Uri,
}

/// One card returned by `watchFeedEntity`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchFeedItem {
    pub uri: Uri,
    pub name: Arc<str>,
    #[serde(default)]
    pub album_uri: Option<Uri>,
    #[serde(default)]
    pub album_name: Arc<str>,
    #[serde(default)]
    pub album_cover: ImageSet,
    #[serde(default)]
    pub color: Option<RgbColor>,
    #[serde(default)]
    pub artists: Vec<WatchFeedArtist>,
    #[serde(default)]
    pub canvas_url: Option<Arc<str>>,
    #[serde(default)]
    pub canvas_thumbnail: ImageSet,
    #[serde(default)]
    pub explicit: bool,
    #[serde(default)]
    pub share_url: Option<Arc<str>>,
    #[serde(default)]
    pub hashtags: Vec<WatchFeedHashtag>,
}

/// One page returned by `watchFeedEntity`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchFeedPage {
    pub items: Vec<WatchFeedItem>,
    pub next_offset: Option<u64>,
    pub total_count: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtistSaved {
    pub tracks: Arc<[Uri]>,
    pub releases: Vec<EntityCard>,
}

#[derive(Clone, Debug, Default)]
pub struct ArtistDetails {
    pub artist: Artist,
    pub banned: bool,
    pub rank: Option<u32>,
    /// Its subtitle is empty unless the answer has one. The page then says what kind of entry it is.
    pub pick: Option<EntityCard>,
    /// The kind of a picked release, and whether it is still to come.
    pub pick_release: Option<(ReleaseKind, bool)>,
    /// What the artist wrote about the pick.
    pub pick_comment: Arc<str>,
    /// The picture behind the pick, when the artist chose one.
    pub pick_backdrop: ImageSet,
    /// The pick is a music video.
    pub pick_video: bool,
    pub upcoming: Option<AlbumSummary>,
    pub discovered: Vec<EntityCard>,
    pub playlists: Vec<EntityCard>,
    pub videos: Vec<EntityCard>,
    pub other_videos: Vec<EntityCard>,
    pub saved_tracks: Vec<Track>,
    pub saved_releases: Vec<EntityCard>,
    pub concerts: Vec<Concert>,
    pub merch: Vec<MerchItem>,
    pub location: Arc<str>,
}

impl std::ops::Deref for ArtistDetails {
    type Target = Artist;
    fn deref(&self) -> &Artist {
        &self.artist
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Concert {
    pub uri: Uri,
    /// Name of the event.
    pub title: Arc<str>,
    pub city: Arc<str>,
    pub venue: Arc<str>,
    /// `2030-04-23`
    pub date: Arc<str>,
    /// `14:00` at the place of the event.
    pub time: Arc<str>,
}

/// Fields of the full page that an offline or abbreviated answer may omit.
#[derive(Clone, Debug, Default)]
pub struct AlbumPage {
    pub album: Album,
    pub versions: Vec<AlbumRef>,
    pub artist_image: ImageSet,
    pub more: Vec<EntityCard>,
    pub courtesy: Option<Arc<str>>,
    /// Seconds relative to the answer. Store::answer translates this to the host clock.
    pub release: Option<f64>,
    pub released_album: Option<Uri>,
}

impl std::ops::Deref for AlbumPage {
    type Target = Album;
    fn deref(&self) -> &Album {
        &self.album
    }
}
