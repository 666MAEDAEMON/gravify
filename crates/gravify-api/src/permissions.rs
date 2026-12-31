//! Invitations to a playlist (`40074`, `92799`).
//! Confirmed live on 30 December 2026: `permission-grant` returns protobuf even when JSON is requested.

use crate::client::SpotifyClient;
use crate::error::ApiError;
use crate::transport::TransportRequest;
use crate::wire::{decode_fields, first_bytes, first_string, first_varint};
use gravify_model::{PermissionGrant, PermissionLevel, Uri, UriKind};
use serde_json::{json, Value};

/// Default collaborator link lifetime sent by the desktop client (7 days, module `40074`).
pub const DEFAULT_PERMISSION_GRANT_TTL_MS: u64 = 604_800_000;

fn permission_path(playlist: &Uri) -> Result<String, ApiError> {
    if playlist.kind() != UriKind::Playlist || playlist.id().is_empty() {
        return Err(ApiError::InvalidInput(format!("expected playlist URI, got {}", playlist.as_str())));
    }
    Ok(format!("/playlist-permission/v1/playlist/{}", playlist.id()))
}

/// Decodes the response of `POST /playlist-permission/v1/playlist/{id}/permission-grant`.
///
/// Observed wire format (30 December 2026):
/// - field `1` (bytes): grant token string
/// - field `2` (message): grant details (`1`: permission message with level enum varint in `2`; `2`: `ttl_ms` varint)
/// - field `3` (message): `google.protobuf.Timestamp` (`1`: seconds, `2`: nanos)
///
/// Also accepts a JSON object fallback (`{ "token": ... }`).
pub fn parse_permission_grant(body: &[u8]) -> Result<PermissionGrant, ApiError> {
    let trimmed = body.iter().position(|b| !b.is_ascii_whitespace()).map_or(&[][..], |i| &body[i..]);
    if trimmed.starts_with(b"{") {
        let v: Value =
            serde_json::from_slice(trimmed).map_err(|e| ApiError::Decode(format!("invalid grant JSON: {e}")))?;
        let token = v
            .get("token")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| ApiError::Decode("missing permission grant token".into()))?;
        let level = v
            .pointer("/permission/permissionLevel")
            .or_else(|| v.pointer("/permissionGrant/permission/permissionLevel"))
            .and_then(Value::as_str)
            .map(PermissionLevel::from_str_name)
            .unwrap_or(PermissionLevel::Unknown);
        let ttl_ms =
            v.get("ttlMs").or_else(|| v.pointer("/permissionGrant/ttlMs")).and_then(Value::as_u64).unwrap_or(0);
        return Ok(PermissionGrant { token: token.into(), level, ttl_ms, created_at_ms: None });
    }

    let fields = decode_fields(body)?;
    let token = first_string(&fields, 1);
    if token.is_empty() {
        return Err(ApiError::Decode("missing permission grant token".into()));
    }
    let mut level = PermissionLevel::Unknown;
    let mut ttl_ms = 0;
    if let Some(grant_bytes) = first_bytes(&fields, 2) {
        let grant_fields = decode_fields(grant_bytes)?;
        if let Some(perm_bytes) = first_bytes(&grant_fields, 1) {
            let perm_fields = decode_fields(perm_bytes)?;
            if let Some(raw_level) = first_varint(&perm_fields, 2) {
                level = PermissionLevel::from_proto(raw_level);
            }
        }
        if let Some(ttl) = first_varint(&grant_fields, 2) {
            ttl_ms = ttl;
        }
    }
    let created_at_ms = first_bytes(&fields, 3).and_then(|ts_bytes| {
        let ts = decode_fields(ts_bytes).ok()?;
        let seconds = first_varint(&ts, 1)?;
        let nanos = first_varint(&ts, 2).unwrap_or(0);
        seconds.checked_mul(1000)?.checked_add(nanos / 1_000_000)
    });
    Ok(PermissionGrant { token: token.into(), level, ttl_ms, created_at_ms })
}

impl SpotifyClient {
    /// Creates a collaborator or viewer invite token (`POST /playlist-permission/v1/playlist/{id}/permission-grant`).
    pub async fn create_permission_grant(
        &self,
        playlist: &Uri,
        level: PermissionLevel,
        ttl_ms: u64,
    ) -> Result<PermissionGrant, ApiError> {
        let base = permission_path(playlist)?;
        let url = format!("{}{base}/permission-grant", self.endpoints().spclient_base.trim_end_matches('/'));
        let body = json!({
            "permission": { "permissionLevel": level.as_str() },
            "ttlMs": ttl_ms
        });
        let req = TransportRequest::post_json(url, &body)?
            .with_header("Accept", "application/json")
            .with_coalesce(false)
            .with_client_token(true);
        let resp = self.transport().send(req).await?;
        if !(200..300).contains(&resp.status) {
            return Err(ApiError::HttpStatus {
                status: resp.status,
                message: String::from_utf8_lossy(&resp.body).into(),
            });
        }
        parse_permission_grant(&resp.body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::{HttpMethod, Transport, TransportResponse};
    use crate::wire::{write_bytes_field, write_string_field, write_varint_field};
    use async_trait::async_trait;
    use std::sync::{Arc, Mutex};

    struct MockTransport {
        reply: Vec<u8>,
        seen: Mutex<Vec<TransportRequest>>,
    }

    #[async_trait]
    impl Transport for MockTransport {
        async fn send(&self, request: TransportRequest) -> Result<TransportResponse, ApiError> {
            self.seen.lock().unwrap().push(request);
            Ok(TransportResponse { status: 200, headers: Vec::new(), body: self.reply.clone(), content_type: None })
        }
    }

    fn sample_grant_proto() -> Vec<u8> {
        let mut perm = Vec::new();
        write_varint_field(&mut perm, 2, 3); // CONTRIBUTOR

        let mut details = Vec::new();
        write_bytes_field(&mut details, 1, &perm);
        write_varint_field(&mut details, 2, DEFAULT_PERMISSION_GRANT_TTL_MS);

        let mut ts = Vec::new();
        write_varint_field(&mut ts, 1, 1_767_000_000);
        write_varint_field(&mut ts, 2, 250_000_000);

        let mut msg = Vec::new();
        write_string_field(&mut msg, 1, "abcdef0123456789abcdef0123456789");
        write_bytes_field(&mut msg, 2, &details);
        write_bytes_field(&mut msg, 3, &ts);
        msg
    }

    #[test]
    fn parses_protobuf_permission_grant() {
        let grant = parse_permission_grant(&sample_grant_proto()).unwrap();
        assert_eq!(grant.token.as_ref(), "abcdef0123456789abcdef0123456789");
        assert_eq!(grant.level, PermissionLevel::Contributor);
        assert_eq!(grant.ttl_ms, DEFAULT_PERMISSION_GRANT_TTL_MS);
        assert_eq!(grant.created_at_ms, Some(1_767_000_000_250));
    }

    #[test]
    fn parses_json_permission_grant_and_rejects_empty_token() {
        let body = br#"{"token":"tok123","permission":{"permissionLevel":"VIEWER"},"ttlMs":3600000}"#;
        let grant = parse_permission_grant(body).unwrap();
        assert_eq!(grant.token.as_ref(), "tok123");
        assert_eq!(grant.level, PermissionLevel::Viewer);
        assert_eq!(grant.ttl_ms, 3_600_000);
        assert!(parse_permission_grant(&[]).is_err());
        assert!(parse_permission_grant(br#"{"token":""}"#).is_err());
    }

    #[tokio::test]
    async fn an_invitation_asks_for_a_contributor_for_a_week() {
        let transport = Arc::new(MockTransport { reply: sample_grant_proto(), seen: Mutex::new(Vec::new()) });
        let client = SpotifyClient::new(transport.clone());
        let playlist = Uri::playlist("pl42");

        let grant = client
            .create_permission_grant(&playlist, PermissionLevel::Contributor, DEFAULT_PERMISSION_GRANT_TTL_MS)
            .await
            .unwrap();
        assert_eq!(grant.token.as_ref(), "abcdef0123456789abcdef0123456789");

        {
            let seen = transport.seen.lock().unwrap();
            assert_eq!(seen.len(), 1);
            assert_eq!(seen[0].method, HttpMethod::Post);
            assert_eq!(
                seen[0].url,
                "https://spclient.wg.spotify.com/playlist-permission/v1/playlist/pl42/permission-grant"
            );
            let sent_body: Value = serde_json::from_slice(seen[0].body.as_ref().unwrap()).unwrap();
            assert_eq!(sent_body, json!({ "permission": { "permissionLevel": "CONTRIBUTOR" }, "ttlMs": 604_800_000 }));
        }
    }
}
