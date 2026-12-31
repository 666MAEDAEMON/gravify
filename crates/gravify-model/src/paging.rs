//! Pagination cursors, paged collections, and UI load states.

use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Cursor for offset-based or opaque-token-based paging.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PageCursor {
    pub offset: u64,
    pub limit: u64,
    #[serde(default)]
    pub token: Option<Arc<str>>,
}

impl PageCursor {
    pub const fn new(offset: u64, limit: u64) -> Self {
        Self { offset, limit, token: None }
    }

    pub const fn first(limit: u64) -> Self {
        Self::new(0, limit)
    }

    pub fn with_token(mut self, token: impl Into<Arc<str>>) -> Self {
        self.token = Some(token.into());
        self
    }

    pub const fn advance(&self, received: u64) -> Self {
        Self { offset: self.offset.saturating_add(received), limit: self.limit, token: None }
    }
}

impl Default for PageCursor {
    fn default() -> Self {
        Self::first(50)
    }
}

/// One page of items along with paging metadata.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub offset: u64,
    pub limit: u64,
    #[serde(default)]
    pub total: Option<u64>,
    #[serde(default)]
    pub next: Option<PageCursor>,
}

impl<T> Default for Page<T> {
    fn default() -> Self {
        Self { items: Vec::new(), offset: 0, limit: 0, total: None, next: None }
    }
}

impl<T> Page<T> {
    pub fn empty(cursor: PageCursor) -> Self {
        Self { items: Vec::new(), offset: cursor.offset, limit: cursor.limit, total: Some(0), next: None }
    }

    pub fn has_more(&self) -> bool {
        self.next.is_some()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }
}

/// Lifecycle state for an asynchronously loaded resource in the UI.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LoadState<T> {
    #[default]
    Idle,
    Loading,
    /// Showing previously loaded data while refreshing in the background.
    Refreshing(T),
    Ready(T),
    Failed(Arc<str>),
}

impl<T> LoadState<T> {
    pub fn is_loading(&self) -> bool {
        matches!(self, Self::Loading | Self::Refreshing(_))
    }

    pub fn data(&self) -> Option<&T> {
        match self {
            Self::Ready(v) | Self::Refreshing(v) => Some(v),
            Self::Idle | Self::Loading | Self::Failed(_) => None,
        }
    }

    pub fn data_mut(&mut self) -> Option<&mut T> {
        match self {
            Self::Ready(v) | Self::Refreshing(v) => Some(v),
            Self::Idle | Self::Loading | Self::Failed(_) => None,
        }
    }

    pub fn error(&self) -> Option<&str> {
        match self {
            Self::Failed(msg) => Some(msg.as_ref()),
            _ => None,
        }
    }

    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> LoadState<U> {
        match self {
            Self::Idle => LoadState::Idle,
            Self::Loading => LoadState::Loading,
            Self::Refreshing(v) => LoadState::Refreshing(f(v)),
            Self::Ready(v) => LoadState::Ready(f(v)),
            Self::Failed(e) => LoadState::Failed(e),
        }
    }
}
