//! People and what they may see: whether someone is blocked or hidden, reporting a profile, the own profile and its
//! privacy, the artists somebody played lately, and the rating of a show.

use crate::client::{encode_segment, encode_uri_component, SpotifyClient};
use crate::error::ApiError;
use crate::parsers::parse_profile_people_proto;
use crate::personal::{plain_name, text_field, UPLOAD_TIME};
use crate::transport::{HttpMethod, TransportRequest};
use crate::wire::{decode_fields, first_varint, write_bytes_field, write_string_field, write_varint_field};
use gravify_model::{ProfilePerson, Uri, UriKind};
use serde_json::{json, Value};

const HIDDEN_CAN_UNHIDE: u64 = 2;
const VISIBLE_CAN_HIDE: u64 = 1;

impl SpotifyClient {
    pub async fn is_user_blocked(&self, username: &str, user: &Uri) -> Result<bool, ApiError> {
        let (me, them) = (plain_name(username)?, plain_name(user.as_str())?);
        let path = format!(
            "/socialgraph/v4/{}/is-blocking/{}?market=from_token",
            encode_uri_component(&me),
            encode_uri_component(&them)
        );
        let bytes = self.spclient_get_proto(&path).await?;
        Ok(first_varint(&decode_fields(&bytes)?, 1).unwrap_or(0) != 0)
    }

    /// Whether what this person listens to is hidden from the friend activity. `None` when that cannot be chosen.
    pub async fn is_activity_hidden(&self, user: &Uri) -> Result<Option<bool>, ApiError> {
        let body = json!({ "username": plain_name(user.as_str())? });
        let answer = self.spclient_post_json("/listening-activity/v1/hidden/state", &body).await?;
        let state = answer.get("state").unwrap_or(&Value::Null);
        Ok(match (state.as_str(), state.as_u64()) {
            (Some("VISIBLE_CAN_HIDE"), _) | (_, Some(VISIBLE_CAN_HIDE)) => Some(false),
            (Some("HIDDEN_CAN_UNHIDE"), _) | (_, Some(HIDDEN_CAN_UNHIDE)) => Some(true),
            _ => None,
        })
    }

    /// How many people can see what is listened to when not all followers can. `None` when the answer does not say.
    pub async fn activity_audience(&self) -> Result<Option<u64>, ApiError> {
        let answer = self.spclient_post_json("/listening-activity/v1/audience", &json!({ "unused": true })).await?;
        let shut_out = |user: &&Value| user.get("restricted").and_then(Value::as_bool) == Some(true);
        Ok(match answer.get("users") {
            Some(Value::Array(users)) => Some((users.len() - users.iter().filter(shut_out).count()) as u64),
            // An empty list is left out.
            None if answer.is_object() => Some(0),
            _ => None,
        })
    }

    pub async fn set_activity_hidden(&self, user: &Uri, hidden: bool) -> Result<(), ApiError> {
        let base = self.endpoints().spclient_base.trim_end_matches('/');
        let body = json!({ "username": plain_name(user.as_str())?, "hide": hidden });
        let mut request = TransportRequest::post_json(format!("{base}/listening-activity/v1/hide"), &body)?;
        request.method = HttpMethod::Put;
        self.send_write(request).await.map(drop)
    }

    /// The page to report a person on. `None` when this profile cannot be reported.
    pub async fn profile_report_page(&self, user: &Uri) -> Result<Option<String>, ApiError> {
        let name = plain_name(user.as_str())?;
        let path = format!(
            "/user-profile-view/v3/profile/{}?playlist_limit=0&artist_limit=0&episode_limit=0&market=from_token",
            encode_uri_component(&name)
        );
        let bytes = self.spclient_get_proto(&path).await?;
        let refused = first_varint(&decode_fields(&bytes)?, 13).unwrap_or(0) != 0;
        Ok((!refused).then(|| user.report_page()))
    }

    pub async fn recently_played_artists(&self, user: &str, limit: u32) -> Result<Vec<ProfilePerson>, ApiError> {
        let name = encode_uri_component(&plain_name(user)?);
        let path = format!("/user-profile-view/v3/profile/{name}/artists?limit={limit}&market=from_token");
        parse_profile_people_proto(&self.spclient_get_proto(&path).await?)
    }

    /// Whom the account follows and its public playlists on the own profile. `None` leaves a choice as it is.
    pub async fn set_profile_privacy(
        &self,
        username: &str,
        show_follows: Option<bool>,
        show_playlists: Option<bool>,
    ) -> Result<(), ApiError> {
        let (mut mask, mut values) = (Vec::new(), Vec::new());
        for (name, field, value) in [("show_follows", 5, show_follows), ("show_published_playlists", 6, show_playlists)]
        {
            if let Some(value) = value {
                write_string_field(&mut mask, 1, name);
                write_varint_field(&mut values, field, value.into());
            }
        }
        if mask.is_empty() {
            return Ok(());
        }
        let mut body = Vec::new();
        write_string_field(&mut body, 1, &plain_name(username)?);
        write_bytes_field(&mut body, 3, &mask);
        body.extend(values);
        self.spclient_post_proto("/profile-privacy/v2/store-settings", body).await.map(drop)
    }

    pub async fn set_profile_name(&self, username: &str, name: &str) -> Result<(), ApiError> {
        if name.trim().is_empty() {
            return Err(ApiError::InvalidInput("a profile needs a name".into()));
        }
        let (mut mask, mut wrapped, mut profile, mut body) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        write_string_field(&mut mask, 1, "name");
        write_string_field(&mut wrapped, 1, name);
        write_bytes_field(&mut profile, 2, &wrapped);
        write_bytes_field(&mut body, 1, &mask);
        write_bytes_field(&mut body, 2, &profile);
        let path = format!("/identity/v3/user/username/{}", encode_uri_component(&plain_name(username)?));
        self.spclient_post_proto(&path, body).await.map(drop)
    }

    /// Gives the profile a picture, a whole JPEG or PNG file. `None` takes the picture away.
    pub async fn set_profile_picture(&self, username: &str, image: Option<Vec<u8>>) -> Result<(), ApiError> {
        let base = self.endpoints().spclient_base.trim_end_matches('/');
        let place = format!("{base}/identity/v3/profile-image/{}", encode_uri_component(&plain_name(username)?));
        let Some(image) = image else {
            let mut request = TransportRequest::get(place).with_coalesce(false);
            request.method = HttpMethod::Delete;
            return self.send_write(request).await.map(drop);
        };
        let kind = if image.starts_with(b"\x89PNG") { "image/png" } else { "image/jpeg" };
        let uploads = self.endpoints().image_upload_base.trim_end_matches('/');
        let mut upload = TransportRequest::post_proto(format!("{uploads}/v4/user-profile"), image)
            .without_global_headers()
            .with_timeout(UPLOAD_TIME);
        upload.headers = vec![("Content-Type".into(), kind.into()), ("Accept".into(), "application/json".into())];
        let uploaded = self.send_write(upload).await?;
        let token = text_field(&serde_json::from_slice(&uploaded).unwrap_or_default(), "uploadToken")?;
        let mut request = TransportRequest::get(format!("{place}/{}", encode_segment(&token))).with_coalesce(false);
        request.method = HttpMethod::Post;
        self.send_write(request).await.map(drop)
    }

    /// Rates a podcast or an audiobook with one to five stars.
    pub async fn rate_show(&self, show: &Uri, stars: u8) -> Result<(), ApiError> {
        if show.kind() != UriKind::Show || !(1..=5).contains(&stars) {
            return Err(ApiError::InvalidInput("a show takes one to five stars".into()));
        }
        let path = format!("/ratings/v1/rating/show/{}?market=from_token", encode_segment(show.id()));
        self.spclient_post_json(&path, &json!({ "rating": stars })).await.map(drop)
    }
}
