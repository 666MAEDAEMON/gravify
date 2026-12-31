//! "Your Updates" in the menu of the account.

use crate::client::SpotifyClient;
use crate::error::ApiError;
use crate::transport::TransportRequest;
use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
use serde_json::{json, Value};
use std::sync::Arc;
use time::{format_description::well_known::Rfc3339, OffsetDateTime};

/// The only host this service is asked at.
const BASE: &str = "https://spclient.wg.spotify.com/gander/v2";
const PAGE: u32 = 20;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Notification {
    pub title: Arc<str>,
    /// Where a click leads.
    pub target: Option<Arc<str>>,
    pub created_ms: Option<u64>,
    pub unread: bool,
    /// The picture of a thing.
    pub cover: Option<Arc<str>>,
    /// The pictures of people. An empty address is a person without a picture.
    pub people: Vec<Arc<str>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NotificationPage {
    pub items: Vec<Notification>,
    /// Asks for older ones.
    pub next: Option<Arc<str>>,
    /// Tells the server how far the account has read.
    pub latest: Option<Arc<str>>,
}

fn text(v: &Value, at: &str) -> Option<Arc<str>> {
    v.pointer(at).and_then(Value::as_str).filter(|s| !s.is_empty()).map(Into::into)
}

/// A date in words or a number of milliseconds.
fn time(v: &Value) -> Option<u64> {
    if let Some(at) = v.as_str().and_then(|s| OffsetDateTime::parse(s, &Rfc3339).ok()) {
        return u64::try_from(at.unix_timestamp_nanos() / 1_000_000).ok();
    }
    crate::parsers::parse_u64_loose(v)
}

fn notification(v: &Value) -> Option<Notification> {
    let person = |v: &Value| text(v, "/imageUrl").unwrap_or_default();
    let (mut cover, mut people) = (None, Vec::new());
    // The first of these that is there decides.
    if let Some(several) = v.get("multiUserImage").filter(|v| v.is_object()) {
        people.extend(several.get("userImages").and_then(Value::as_array).into_iter().flatten().map(person));
    } else if let Some(thing) = v.get("entityImage").filter(|v| v.is_object()) {
        cover = text(thing, "/imageUrl");
    } else if let Some(both) = v.get("userAndEntityImage").filter(|v| v.is_object()) {
        cover = text(both, "/entityImage/imageUrl");
        people.extend(both.get("userImage").map(person));
    }
    Some(Notification {
        title: v.get("title")?.as_str()?.trim().into(),
        target: text(v, "/action/uri"),
        created_ms: v.get("createdTimestamp").and_then(time),
        unread: v.get("isNew").and_then(Value::as_bool).unwrap_or(false),
        cover,
        people,
    })
}

impl SpotifyClient {
    /// The newest notifications, or the ones after `cursor`.
    pub async fn notifications(&self, cursor: Option<&str>) -> Result<NotificationPage, ApiError> {
        let mut url = format!("{BASE}/GetNotifications?locale=&limit={PAGE}");
        if let Some(cursor) = cursor {
            url += &format!("&cursor={}", utf8_percent_encode(cursor, NON_ALPHANUMERIC));
        }
        let page = self.ask_notifications(url).await?;
        let items = page.get("notifications").and_then(Value::as_array);
        Ok(NotificationPage {
            items: items.into_iter().flatten().filter_map(notification).collect(),
            next: text(&page, "/forwardCursor"),
            latest: text(&page, "/latestCursor"),
        })
    }

    pub async fn has_unread_notifications(&self) -> Result<bool, ApiError> {
        let answer = self.ask_notifications(format!("{BASE}/GetUserHasUnreadNotification?postFix=a")).await?;
        Ok(answer.get("userHasUnreadNotification").and_then(Value::as_bool).unwrap_or(false))
    }

    /// Everything up to `latest` has been read.
    pub async fn read_notifications(&self, latest: &str) -> Result<(), ApiError> {
        let request = TransportRequest::post_json(format!("{BASE}/ResetLatestCursor"), &json!({ "cursor": latest }))?;
        self.send_write(request.with_coalesce(false).with_client_token(true)).await.map(drop)
    }

    async fn ask_notifications(&self, url: String) -> Result<Value, ApiError> {
        let request = TransportRequest::get(url)
            .with_header("Accept", "application/json")
            .with_header("Content-Type", "application/json")
            .with_client_token(true);
        let body = self.send_write(request).await?;
        serde_json::from_slice(&body).map_err(|_| ApiError::Decode("not an answer about notifications".into()))
    }
}
