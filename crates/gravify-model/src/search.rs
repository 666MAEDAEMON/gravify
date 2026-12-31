//! Search tabs, search results, live suggestions, and recent searches.

use crate::browse::EntityCard;
use crate::media::{ImageSet, RgbColor};
use crate::music::Track;
use crate::paging::Page;
use crate::uri::{Uri, UriKind};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Search tab / result category.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SearchTab {
    #[default]
    All,
    Tracks,
    Albums,
    Artists,
    Playlists,
    Profiles,
    Podcasts,
    Audiobooks,
    Episodes,
    Authors,
    Genres,
}

impl SearchTab {
    pub const ALL_TABS: [Self; 11] = [
        Self::All,
        Self::Tracks,
        Self::Albums,
        Self::Artists,
        Self::Playlists,
        Self::Profiles,
        Self::Podcasts,
        Self::Audiobooks,
        Self::Episodes,
        Self::Authors,
        Self::Genres,
    ];

    /// Default page size used by the official desktop client for each search tab.
    pub const fn default_limit(self) -> u64 {
        match self {
            Self::All => 50,
            Self::Tracks => 20,
            _ => 30,
        }
    }
}

/// Top result highlight in an "All" search response.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SearchTopResult {
    Track(Box<Track>),
    Entity(Box<EntityCard>),
}

impl From<&EntityCard> for SearchTopResult {
    fn from(card: &EntityCard) -> Self {
        match &card.track {
            Some(track) => Self::Track(track.clone()),
            None => Self::Entity(Box::new(card.clone())),
        }
    }
}

/// Embedded shelf returned inside `searchTopResultsList` (`SearchSectionEntity`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchSection {
    /// Number of ordinary results before this shelf. Adjacent shelves have the same offset.
    #[serde(default)]
    pub after: usize,
    pub title: Arc<str>,
    pub section_type: Arc<str>,
    pub attribution_uri: Option<Uri>,
    pub items: Vec<EntityCard>,
}

/// Search response covering all tabs, each with its own paging metadata.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchResults {
    pub query: Arc<str>,
    pub top_result: Option<SearchTopResult>,
    #[serde(default)]
    pub top_results: Vec<EntityCard>,
    #[serde(default)]
    pub sections: Vec<SearchSection>,
    #[serde(default)]
    pub chip_order: Vec<Arc<str>>,
    pub tracks: Page<Track>,
    pub albums: Page<EntityCard>,
    pub artists: Page<EntityCard>,
    pub playlists: Page<EntityCard>,
    pub profiles: Page<EntityCard>,
    pub podcasts: Page<EntityCard>,
    pub audiobooks: Page<EntityCard>,
    pub episodes: Page<EntityCard>,
    pub authors: Page<EntityCard>,
    pub genres: Page<EntityCard>,
}

/// Autocomplete suggestions returned while typing a search query.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchSuggestions {
    pub query: Arc<str>,
    pub completions: Vec<Arc<str>>,
    pub entities: Vec<EntityCard>,
}

/// Entry from the user's server-stored recent searches.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentSearchItem {
    pub uri: Uri,
    pub kind: UriKind,
    pub title: Arc<str>,
    pub subtitle: Arc<str>,
    pub images: ImageSet,
    pub color: Option<RgbColor>,
    #[serde(default)]
    pub duration_ms: Option<u64>,
    /// Of an album: whether it is an album, a single or an EP.
    #[serde(default)]
    pub release: Option<crate::ReleaseKind>,
    /// See [`EntityCard::incomplete`].
    #[serde(skip)]
    pub incomplete: bool,
}
