//! Playlists, playlist rows, folders, and editing positions.

use crate::library::LibraryItem;
use crate::media::{ImageSet, RgbColor};
use crate::mixing::{PlaylistItemMix, PlaylistMix};
use crate::music::Track;
use crate::paging::PageCursor;
use crate::podcast::Episode;
use crate::uri::Uri;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Owner, collaborator, or user who added an item to a playlist.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaylistMember {
    pub username: Arc<str>,
    pub display_name: Arc<str>,
    #[serde(default)]
    pub uri: Option<Uri>,
    #[serde(default)]
    pub images: ImageSet,
}

/// Lightweight summary of a playlist (cards, profile shelves, search).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaylistSummary {
    pub uri: Uri,
    pub name: Arc<str>,
    pub description: Arc<str>,
    pub owner: PlaylistMember,
    pub images: ImageSet,
    pub color: Option<RgbColor>,
    pub track_count: Option<u64>,
    pub followers: Option<u64>,
}

/// Content inside one playlist row.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlaylistItemContent {
    Track(Box<Track>),
    Episode(Box<Episode>),
}

impl PlaylistItemContent {
    pub fn uri(&self) -> &Uri {
        match self {
            Self::Track(t) => &t.uri,
            Self::Episode(e) => &e.uri,
        }
    }

    pub fn duration_ms(&self) -> u64 {
        match self {
            Self::Track(t) => t.duration_ms,
            Self::Episode(e) => e.duration_ms,
        }
    }

    pub fn as_track(&self) -> Option<&Track> {
        match self {
            Self::Track(t) => Some(t),
            Self::Episode(_) => None,
        }
    }
}

/// One row of a playlist, preserving its server-assigned row `uid` for remove/move edits.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaylistItem {
    pub uid: Arc<str>,
    pub added_at: Option<Arc<str>>,
    pub added_by: Option<PlaylistMember>,
    pub content: PlaylistItemContent,
    #[serde(default)]
    pub mix: PlaylistItemMix,
}

/// Playlist metadata and one page (or full list) of rows.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Playlist {
    #[serde(default)]
    pub header_image: ImageSet,
    pub uri: Uri,
    pub name: Arc<str>,
    pub description: Arc<str>,
    pub owner: PlaylistMember,
    /// The listener a list was made for. They are named in place of the owner.
    #[serde(default)]
    pub made_for: Option<PlaylistMember>,
    pub images: ImageSet,
    pub color: Option<RgbColor>,
    /// Picture of the button for short clips (`watchFeedEntrypoint.thumbnailImage`).
    #[serde(default)]
    pub feed: ImageSet,
    /// Watch feed URI (`watchFeedEntrypoint.entrypointUri`).
    #[serde(default)]
    pub feed_uri: Option<Uri>,
    pub items: Vec<PlaylistItem>,
    pub collaborators: Vec<PlaylistMember>,
    pub total_count: u64,
    pub total_duration_ms: u64,
    pub followers: Option<u64>,
    pub public: Option<bool>,
    pub collaborative: bool,
    /// Whether the current account may report this playlist for abuse (`currentUserCapabilities.canAbuseReport`
    /// and not a chart). `None` when not supplied by the server.
    #[serde(default)]
    pub can_report: Option<bool>,
    /// Somebody else shared the list with the account, which may give that up (`canCancelMembership`).
    #[serde(default)]
    pub can_leave: Option<bool>,
    pub revision: Option<Arc<str>>,
    pub next_cursor: Option<PageCursor>,
    #[serde(default)]
    pub mix: PlaylistMix,
}

/// Insertion or move target inside a playlist.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlaylistPosition {
    Top,
    Bottom,
    BeforeUid(Arc<str>),
    AfterUid(Arc<str>),
}

/// Metadata update fields for a playlist.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaylistMetadataUpdate {
    pub name: Option<String>,
    pub description: Option<String>,
    pub clear_description: bool,
}

/// Insertion or move target inside the account rootlist.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RootlistPosition {
    Top,
    Bottom,
    BeforeUri(Uri),
    AfterUri(Uri),
}

/// A playlist or folder in the account's own list, in the order of that list.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RootlistItem {
    pub uri: Uri,
    pub name: Arc<str>,
    /// The folder it is in, `None` at the top.
    pub parent: Option<Uri>,
    /// Songs can be added to it. Always false for a folder.
    pub writable: bool,
    pub owner: Arc<str>,
    pub length: Option<u64>,
    pub updated_at_ms: Option<u64>,
    /// Changes with every edit of the playlist.
    pub revision: Option<Arc<str>>,
}

/// A folder in the user's library.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Folder {
    pub uri: Uri,
    pub name: Arc<str>,
    pub playlist_count: Option<u64>,
    pub items: Vec<LibraryItem>,
    pub next_cursor: Option<PageCursor>,
}

/// Permission level for playlist sharing and collaboration (`40074`, `92704`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PermissionLevel {
    #[default]
    Unknown,
    Blocked,
    Viewer,
    Contributor,
    MadeFor,
    Admin,
}

impl PermissionLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "UNKNOWN",
            Self::Blocked => "BLOCKED",
            Self::Viewer => "VIEWER",
            Self::Contributor => "CONTRIBUTOR",
            Self::MadeFor => "MADE_FOR",
            Self::Admin => "ADMIN",
        }
    }

    pub fn from_proto(value: u64) -> Self {
        match value {
            1 => Self::Blocked,
            2 => Self::Viewer,
            3 => Self::Contributor,
            4 => Self::MadeFor,
            5 => Self::Admin,
            _ => Self::Unknown,
        }
    }

    pub fn from_str_name(name: &str) -> Self {
        match name {
            "BLOCKED" => Self::Blocked,
            "VIEWER" => Self::Viewer,
            "CONTRIBUTOR" => Self::Contributor,
            "MADE_FOR" => Self::MadeFor,
            "ADMIN" => Self::Admin,
            _ => Self::Unknown,
        }
    }
}

/// Answer to `POST /playlist-permission/v1/playlist/{id}/permission-grant`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionGrant {
    pub token: Arc<str>,
    pub level: PermissionLevel,
    pub ttl_ms: u64,
    pub created_at_ms: Option<u64>,
}

impl Playlist {
    pub fn seed_mix(&self) -> bool {
        self.images.sources.iter().any(|source| source.url.starts_with("https://seed-mix-image.spotifycdn.com/"))
    }
    pub fn editorial(&self) -> bool {
        self.owner.username.as_ref() == "spotify"
            || self.owner.uri.as_ref().is_some_and(|u| u.as_str() == "spotify:user:spotify")
            || self.seed_mix()
    }
    pub fn banner(&self) -> bool {
        self.seed_mix() || (self.editorial() && !self.header_image.is_empty())
    }
}
