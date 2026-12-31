//! What's New: releases and episodes of what the account follows.

use crate::client::SpotifyClient;
use crate::error::ApiError;
use crate::operations::{OP_WHATS_NEW, OP_WHATS_NEW_DOT, OP_WHATS_NEW_SEEN};
use crate::parsers::{parse_album_summary, parse_episode_node};
use gravify_model::{NewsContent, NewsItem, NewsKind};
use serde_json::{json, Value};
use std::sync::Arc;
use time::{format_description::well_known::Rfc3339, OffsetDateTime};

/// The page of the official client asks for this many and has no second request.
const NEWS: u64 = 50;

fn item(v: &Value) -> Option<NewsItem> {
    let data = v.pointer("/content/data")?;
    let content = match data.get("__typename")?.as_str()? {
        "Album" => {
            let mut album = parse_album_summary(data, None)?;
            if let Some(kind) = data.get("albumType").and_then(Value::as_str) {
                album.release_kind = gravify_model::ReleaseKind::from_api(kind);
            }
            NewsContent::Release(Box::new(album))
        }
        "Episode" => NewsContent::Episode(Box::new(parse_episode_node(data)?)),
        _ => return None,
    };
    let seen_at_ms = v.pointer("/state/timestamp/isoString").and_then(Value::as_str).and_then(|s| {
        let at = OffsetDateTime::parse(s, &Rfc3339).ok()?;
        u64::try_from(at.unix_timestamp_nanos() / 1_000_000).ok()
    });
    Some(NewsItem {
        id: v.get("id")?.as_str()?.into(),
        unseen: v.pointer("/state/state").and_then(Value::as_str) == Some("NEW"),
        seen_at_ms,
        content,
    })
}

impl SpotifyClient {
    pub async fn whats_new(&self, kind: NewsKind) -> Result<Vec<NewsItem>, ApiError> {
        let kinds: &[&str] = match kind {
            NewsKind::All => &[],
            NewsKind::Music => &["ALBUM"],
            NewsKind::Episodes => &["EPISODE"],
        };
        let vars = json!({
            "offset": 0,
            "limit": NEWS,
            "onlyUnPlayedItems": false,
            "includedContentTypes": kinds,
            "includeEpisodeContentRatingsV2": false
        });
        let answer = self.graphql(OP_WHATS_NEW, vars).await?;
        let items = answer.pointer("/data/whatsNewFeedItems/items").and_then(Value::as_array);
        let items = items.ok_or_else(|| ApiError::Decode("the feed has no items".into()))?;
        Ok(items.iter().filter_map(item).collect())
    }

    /// Whether the bell has a dot.
    pub async fn has_news(&self) -> Result<bool, ApiError> {
        let answer = self.graphql(OP_WHATS_NEW_DOT, json!({})).await?;
        Ok(answer.pointer("/data/whatsNewFeedHasNewItems").and_then(Value::as_bool).unwrap_or(false))
    }

    pub async fn mark_news_seen(&self, ids: &[Arc<str>]) -> Result<(), ApiError> {
        if ids.is_empty() {
            return Ok(());
        }
        let items: Vec<_> = ids.iter().map(|id| json!({ "id": id, "state": "SEEN" })).collect();
        self.graphql(OP_WHATS_NEW_SEEN, json!({ "items": { "items": items } })).await.map(drop)
    }
}
