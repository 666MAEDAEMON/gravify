//! Home shelves, browse categories, genre pages, and generic entity cards.

use crate::media::{ImageSet, RgbColor};
use crate::music::Track;
use crate::paging::PageCursor;
use crate::uri::{Uri, UriKind};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Lightweight display card representing any Spotify entity in a shelf or grid.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntityCard {
    pub uri: Uri,
    pub kind: UriKind,
    pub title: Arc<str>,
    pub subtitle: Arc<str>,
    /// The user name of the owner of a playlist, where the service sends it. Often there is only the name to be shown.
    #[serde(default)]
    pub owner: Arc<str>,
    pub images: ImageSet,
    pub color: Option<RgbColor>,
    pub round: bool,
    pub explicit: bool,
    #[serde(default)]
    pub duration_ms: Option<u64>,
    #[serde(default)]
    pub track: Option<Box<Track>>,
    #[serde(default)]
    pub episode: Option<Box<crate::Episode>>,
    /// Stands in place of the owner where a playlist brings one.
    #[serde(default)]
    pub description: Arc<str>,
    /// Of an album, where the service sends it. It stands before the artists.
    #[serde(default)]
    pub year: Option<u16>,
    /// Single, EP and so on, of an album where the service sends it.
    #[serde(default)]
    pub release: Option<crate::ReleaseKind>,
    /// The day an audiobook comes out, while that is still ahead. It stands before the authors.
    #[serde(default)]
    pub releases: Option<Arc<str>>,
    /// What a card about live events shows beyond that.
    #[serde(default)]
    pub event: Option<Box<crate::EventCard>>,
    /// The service has it and could not describe it this time. Such a card has an address at most, and no page shows it.
    #[serde(skip)]
    pub incomplete: bool,
}

impl EntityCard {
    /// The day of a concert. It stands on the picture.
    pub fn when(&self) -> Option<&crate::When> {
        match self.event.as_deref() {
            Some(crate::EventCard::One(when)) => Some(when),
            _ => None,
        }
    }
}

/// Filter chip on the Home page (All, Music, Podcasts, Audiobooks, ...).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HomeChip {
    pub id: Arc<str>,
    pub label: Arc<str>,
    #[serde(default)]
    pub children: Vec<HomeChip>,
}

/// Optional entity metadata attached to the title of a shelf.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HomeHeader {
    pub uri: Option<Uri>,
    /// For a shelf about one entity, such as "More like {0}": the name, and the words around it.
    #[serde(default)]
    pub name: Option<(Arc<str>, Arc<str>)>,
    pub images: ImageSet,
    pub icon: Option<Arc<str>>,
}

/// One shelf on the Home page or a full expanded home section.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HomeSection {
    #[serde(default)]
    pub section_type: Arc<str>,
    #[serde(default)]
    pub header: Box<HomeHeader>,
    #[serde(default)]
    pub description: Option<Arc<str>>,
    pub uri: Option<Uri>,
    pub title: Arc<str>,
    pub subtitle: Option<Arc<str>>,
    pub items: Vec<EntityCard>,
    /// Places among the items, and addresses, of what the service could not describe this time.
    #[serde(skip)]
    pub missing: Vec<(usize, Uri)>,
    pub total_count: Option<u64>,
    pub next_cursor: Option<PageCursor>,
}

/// Parsed Home page payload.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HomePage {
    pub greeting: Arc<str>,
    pub chips: Vec<HomeChip>,
    pub sections: Vec<HomeSection>,
}

impl HomePage {
    /// Good enough for the first picture of the next start: the service could describe nine cards of ten.
    pub fn is_mostly_there(&self) -> bool {
        let count = |of: fn(&HomeSection) -> usize| self.sections.iter().map(of).sum::<usize>();
        count(|s| s.missing.len()) * 9 <= count(|s| s.items.len())
    }
}

/// A category tile on the Browse page.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowseCategory {
    pub uri: Uri,
    pub title: Arc<str>,
    pub color: Option<RgbColor>,
    pub images: ImageSet,
    /// See [`EntityCard::incomplete`].
    #[serde(skip)]
    pub incomplete: bool,
}

/// One section inside a Browse/genre page.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowseSection {
    pub uri: Option<Uri>,
    pub title: Arc<str>,
    pub items: Vec<EntityCard>,
    pub subcategories: Vec<BrowseCategory>,
    pub total_count: Option<u64>,
    pub next_cursor: Option<PageCursor>,
}

/// A Browse/genre/mood page.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowsePage {
    pub uri: Uri,
    pub title: Arc<str>,
    pub subtitle: Option<Arc<str>>,
    pub color: Option<RgbColor>,
    pub sections: Vec<BrowseSection>,
    pub next_cursor: Option<PageCursor>,
}

/// Preview track returned inside `feedBaselineLookup`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeedPreviewItem {
    pub uri: Uri,
    pub name: Arc<str>,
    pub images: ImageSet,
    pub color: Option<RgbColor>,
    pub audio_preview_url: Option<Arc<str>>,
    pub canvas_url: Option<Arc<str>>,
}

/// One entity entry returned by `feedBaselineLookup`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FeedBaselineEntry {
    pub uri: Uri,
    pub preview_items: Vec<FeedPreviewItem>,
}
