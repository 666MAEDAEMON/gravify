use crate::{AlbumSummary, Episode};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// One entry of the What's New page.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NewsItem {
    pub id: Arc<str>,
    /// The account has not opened the page since this came.
    pub unseen: bool,
    /// Seen at this time, in milliseconds since 1970.
    pub seen_at_ms: Option<u64>,
    pub content: NewsContent,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum NewsContent {
    Release(Box<AlbumSummary>),
    Episode(Box<Episode>),
}

impl NewsItem {
    /// Whether it stands under "New" and not under "Earlier": it does until an hour after it was seen.
    pub fn is_new(&self, now_ms: u64) -> bool {
        self.seen_at_ms.map_or(self.unseen, |seen| now_ms.saturating_sub(seen) <= 3_600_000)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NewsKind {
    #[default]
    All,
    Music,
    Episodes,
}
