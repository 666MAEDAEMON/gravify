//! The list behind the page "Recents".

use crate::client::SpotifyClient;
use crate::error::ApiError;
use crate::wire::{decode_fields, first_varint};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use gravify_model::Uri;
use serde_json::Value;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecentContent {
    Music,
    Podcasts,
    Audiobooks,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecentReason {
    Played,
    Saved,
    Shared,
}

/// One line of the list. It only names things, so the names come from [`SpotifyClient::identities`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecentEntry {
    pub uri: String,
    pub at_ms: u64,
    pub content: Vec<RecentContent>,
    pub reason: Option<RecentReason>,
    /// How many songs or episodes the line stands for.
    pub count: u64,
    /// The group this line opens.
    pub opens: Option<Arc<str>>,
    /// The group this line belongs to.
    pub inside: Option<Arc<str>>,
}

impl RecentEntry {
    pub fn thing(&self) -> Option<Uri> {
        Uri::from_api(&self.uri)
    }
}

fn entry(item: &Value) -> Option<RecentEntry> {
    let attributes = item.get("attributes")?;
    let mut out = RecentEntry {
        uri: item.get("uri")?.as_str()?.into(),
        // The page leaves out lines without a time.
        at_ms: attributes.get("timestamp").and_then(crate::parsers::parse_u64_loose).filter(|at| *at > 0)?,
        ..RecentEntry::default()
    };
    let words = attributes.get("formatAttributes").and_then(Value::as_array);
    for word in words.into_iter().flatten() {
        let value = word.get("value").and_then(Value::as_str).unwrap_or_default();
        match word.get("key").and_then(Value::as_str).unwrap_or_default() {
            "content_type_music" => out.content.push(RecentContent::Music),
            "content_type_podcasts" => out.content.push(RecentContent::Podcasts),
            "content_type_audiobooks" => out.content.push(RecentContent::Audiobooks),
            "recent_type_shared" => out.reason = Some(RecentReason::Shared),
            "recent_type_saved" if out.reason != Some(RecentReason::Shared) => out.reason = Some(RecentReason::Saved),
            "recent_type_played" if out.reason.is_none() => out.reason = Some(RecentReason::Played),
            "children_group_id" => out.opens = Some(value.into()),
            "group_metadata" => {
                let data = BASE64.decode(value).unwrap_or_default();
                out.count = decode_fields(&data).ok().and_then(|f| first_varint(&f, 1)).unwrap_or(0);
            }
            key => {
                if let Some(group) = key.strip_prefix("group_id_").filter(|g| !g.is_empty() && *g != "0") {
                    out.inside.get_or_insert_with(|| group.into());
                }
            }
        }
    }
    Some(out)
}

impl SpotifyClient {
    /// What was played, saved and shared lately, newest first.
    pub async fn recents(&self) -> Result<Vec<RecentEntry>, ApiError> {
        let list = self.spclient_get_json("/playlist/v2/list/recents/page?format=json").await?;
        // An empty list has no items at all, but it always has a revision.
        if list.get("revision").is_none() {
            return Err(ApiError::Decode("not a list".into()));
        }
        let items = list.pointer("/contents/items").and_then(Value::as_array);
        Ok(items.into_iter().flatten().filter_map(entry).collect())
    }
}
