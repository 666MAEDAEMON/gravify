//! Podcasts (shows), episodes, and audiobooks.

use crate::media::{HeaderColors, ImageSet, RgbColor};
use crate::paging::PageCursor;
use crate::uri::Uri;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ShowRating {
    pub average: f32,
    pub total_ratings: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TopicTag {
    pub title: Arc<str>,
    pub uri: Uri,
}

/// A part of a text that leads to a page in the web. Bytes of the text it belongs to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextLink {
    pub from: usize,
    pub end: usize,
    pub to: Arc<str>,
}

/// A podcast episode or audiobook chapter.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Episode {
    pub uri: Uri,
    pub name: Arc<str>,
    pub show_uri: Option<Uri>,
    pub show_name: Arc<str>,
    pub publisher: Arc<str>,
    /// With its lines and paragraphs.
    pub description: Arc<str>,
    #[serde(default)]
    pub links: Vec<TextLink>,
    pub duration_ms: u64,
    pub release_date: Option<Arc<str>>,
    pub images: ImageSet,
    pub color: Option<RgbColor>,
    pub explicit: bool,
    pub playable: bool,
    pub is_video: bool,
    pub is_chapter: bool,
    #[serde(default)]
    pub locked: bool,
    pub played_ms: u64,
    pub finished: bool,
    pub transcript_url: Option<Arc<str>>,
    /// The 16:9 picture, which not every episode has.
    #[serde(default)]
    pub wide_images: ImageSet,
    /// What stands beside its square cover in a wider box.
    #[serde(default)]
    pub shades: Option<HeaderColors>,
}

/// Podcast show metadata and a page of episodes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Show {
    pub uri: Uri,
    pub name: Arc<str>,
    pub publisher: Arc<str>,
    pub description: Arc<str>,
    #[serde(default)]
    pub links: Vec<TextLink>,
    pub images: ImageSet,
    pub color: Option<RgbColor>,
    pub media_type: Arc<str>,
    pub playable: bool,
    pub rating: Option<ShowRating>,
    pub topics: Vec<TopicTag>,
    pub trailer: Option<Box<Episode>>,
    pub episodes: Vec<Episode>,
    pub total_episodes: u64,
    pub next_cursor: Option<PageCursor>,
}

/// Audiobook metadata and a page of chapters.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Audiobook {
    pub uri: Uri,
    pub name: Arc<str>,
    pub authors: Vec<Arc<str>>,
    pub narrators: Vec<Arc<str>>,
    pub publisher: Arc<str>,
    pub description: Arc<str>,
    pub images: ImageSet,
    pub color: Option<RgbColor>,
    pub playable: bool,
    pub rating: Option<ShowRating>,
    pub chapters: Vec<Episode>,
    pub total_chapters: u64,
    pub next_cursor: Option<PageCursor>,
    /// Only for a book that is not out yet.
    #[serde(default)]
    pub coming: Option<Box<ComingBook>>,
}

/// What a book says about itself before it is out. It has no chapters and no rating then.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComingBook {
    pub release: Arc<str>,
    pub release_unix: i64,
    pub duration_ms: u64,
    pub explicit: bool,
    pub topics: Vec<TopicTag>,
    /// The pages of the first authors. It ends at one who has none.
    pub author_uris: Vec<Uri>,
}
