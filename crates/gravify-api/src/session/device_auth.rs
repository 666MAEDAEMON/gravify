//! OAuth 2.0 Device Authorization flow matching Spotify's desktop/page flow.

use crate::error::{redact_text, ApiError, DeviceAuthFailure, SecretString};
use crate::session::{now_unix_ms, SessionConfig, SessionManager, StoredSession, FORM_ENCODE_SET};
use percent_encoding::utf8_percent_encode;
use serde_json::Value;
use std::fmt;
use std::time::Duration;

/// Default OAuth scopes requested for full desktop client functionality.
pub const DEFAULT_DEVICE_SCOPES: &str = concat!(
    "streaming ",
    "playlist-read-private playlist-modify-private playlist-modify-public ",
    "ugc-image-upload user-read-private user-read-email ",
    "user-library-read user-library-modify ",
    "user-follow-read user-follow-modify ",
    "user-read-playback-state user-modify-playback-state app-remote-control"
);

/// RFC 8628 section 3.5 increment after a `slow_down` response.
pub const SLOW_DOWN_INCREMENT: Duration = Duration::from_secs(5);

/// Pending device authorization returned by [`start_device_login`].
/// `device_code` is redacted in `Debug`.
#[derive(Clone)]
pub struct DeviceAuthorization {
    pub device_code: SecretString,
    pub user_code: String,
    pub verification_uri: String,
    pub verification_uri_complete: String,
    pub expires_in: u64,
    pub interval: u64,
}

impl fmt::Debug for DeviceAuthorization {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DeviceAuthorization")
            .field("device_code", &self.device_code)
            .field("user_code", &self.user_code)
            .field("verification_uri", &self.verification_uri)
            .field("verification_uri_complete", &self.verification_uri_complete)
            .field("expires_in", &self.expires_in)
            .field("interval", &self.interval)
            .finish()
    }
}

#[derive(Clone, Debug)]
pub enum DevicePollOutcome {
    Pending,
    SlowDown,
    Approved(StoredSession),
    Expired,
    Denied,
}

fn form_encode(input: &str) -> String {
    utf8_percent_encode(input, FORM_ENCODE_SET).to_string()
}

/// Initiates Spotify's OAuth 2.0 device authorization flow.
pub async fn start_device_login(config: &SessionConfig, scope: &str) -> Result<DeviceAuthorization, ApiError> {
    let client = config.http_client()?;
    let url = format!("{}/oauth2/device/authorize", config.accounts_base.trim_end_matches('/'));
    let body = format!("client_id={}&scope={}", form_encode(&config.client_id), form_encode(scope));
    let resp = client
        .post(&url)
        .header("User-Agent", &config.user_agent)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .await
        .map_err(|e| crate::transport::live::classify_reqwest_error(e, &[]))?;

    let status = resp.status().as_u16();
    let bytes = resp.bytes().await.map_err(|e| ApiError::Network(redact_text(&e.to_string(), &[])))?;

    if status != 200 {
        let msg = redact_text(&String::from_utf8_lossy(&bytes), &[]);
        return Err(ApiError::HttpStatus { status, message: msg });
    }

    let v: Value =
        serde_json::from_slice(&bytes).map_err(|e| ApiError::Decode(format!("invalid device authorize JSON: {e}")))?;

    let device_code = v
        .get("device_code")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ApiError::DeviceAuth(DeviceAuthFailure::InvalidResponse("missing device_code".into())))?;

    Ok(DeviceAuthorization {
        device_code: SecretString::new(device_code),
        user_code: v.get("user_code").and_then(Value::as_str).unwrap_or_default().to_string(),
        verification_uri: v
            .get("verification_uri")
            .and_then(Value::as_str)
            .unwrap_or("https://spotify.com/pair")
            .to_string(),
        verification_uri_complete: v
            .get("verification_uri_complete")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        expires_in: v.get("expires_in").and_then(Value::as_u64).unwrap_or(300),
        interval: v.get("interval").and_then(Value::as_u64).unwrap_or(5),
    })
}

/// Polls Spotify's token endpoint once for a pending [`DeviceAuthorization`].
pub async fn poll_device_authorization(
    config: &SessionConfig,
    device_code: &SecretString,
) -> Result<DevicePollOutcome, ApiError> {
    let client = config.http_client()?;
    let url = format!("{}/api/token", config.accounts_base.trim_end_matches('/'));
    let body = format!(
        "grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Adevice_code&device_code={}&client_id={}",
        form_encode(device_code.expose()),
        form_encode(&config.client_id)
    );
    let resp = client
        .post(&url)
        .header("User-Agent", &config.user_agent)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(body)
        .send()
        .await
        .map_err(|e| crate::transport::live::classify_reqwest_error(e, &[device_code.expose()]))?;

    let status = resp.status().as_u16();
    let bytes =
        resp.bytes().await.map_err(|e| ApiError::Network(redact_text(&e.to_string(), &[device_code.expose()])))?;

    let v: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    if status != 200 {
        return match v.get("error").and_then(Value::as_str) {
            Some("authorization_pending") => Ok(DevicePollOutcome::Pending),
            Some("slow_down") => Ok(DevicePollOutcome::SlowDown),
            Some("expired_token") => Ok(DevicePollOutcome::Expired),
            Some("access_denied") => Ok(DevicePollOutcome::Denied),
            _ => Err(ApiError::HttpStatus {
                status,
                message: redact_text(&String::from_utf8_lossy(&bytes), &[device_code.expose()]),
            }),
        };
    }

    let access_token = v
        .get("access_token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ApiError::DeviceAuth(DeviceAuthFailure::InvalidResponse("missing access_token".into())))?;
    let refresh_token = v
        .get("refresh_token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ApiError::DeviceAuth(DeviceAuthFailure::InvalidResponse("missing refresh_token".into())))?;
    let expires_in = v.get("expires_in").and_then(Value::as_u64).unwrap_or(3600);
    let scope = v.get("scope").and_then(Value::as_str).map(String::from);

    Ok(DevicePollOutcome::Approved(StoredSession {
        access_token: SecretString::new(access_token),
        refresh_token: SecretString::new(refresh_token),
        expires_at_ms: now_unix_ms().saturating_add(expires_in.saturating_mul(1000)),
        scope,
        username: None,
    }))
}

fn is_retryable_poll_error(err: &ApiError) -> bool {
    match err {
        ApiError::Network(_) | ApiError::Offline(_) | ApiError::RateLimited { .. } => true,
        ApiError::HttpStatus { status, .. } => matches!(status, 408 | 429 | 500..=599),
        _ => false,
    }
}

/// Runs the full device login flow, polling until approved/expired/denied, and persists the
/// resulting session through [`SessionManager`].
pub async fn complete_device_login(
    config: SessionConfig,
    scope: &str,
    mut on_code: impl FnMut(&DeviceAuthorization),
) -> Result<SessionManager, ApiError> {
    let auth = start_device_login(&config, scope).await?;
    on_code(&auth);

    let deadline_ms = now_unix_ms().saturating_add(auth.expires_in.saturating_mul(1000));
    let mut interval = Duration::from_secs(auth.interval.clamp(1, 60));

    loop {
        if now_unix_ms() >= deadline_ms {
            return Err(ApiError::DeviceAuth(DeviceAuthFailure::Expired));
        }
        tokio::time::sleep(interval).await;
        let outcome = match poll_device_authorization(&config, &auth.device_code).await {
            Err(err) if is_retryable_poll_error(&err) => DevicePollOutcome::Pending,
            other => other?,
        };
        match outcome {
            DevicePollOutcome::Pending => {}
            DevicePollOutcome::SlowDown => {
                interval += SLOW_DOWN_INCREMENT;
            }
            DevicePollOutcome::Approved(session) => {
                let manager = SessionManager::new(config);
                manager.save_session(session).await?;
                return Ok(manager);
            }
            DevicePollOutcome::Expired => {
                return Err(ApiError::DeviceAuth(DeviceAuthFailure::Expired));
            }
            DevicePollOutcome::Denied => {
                return Err(ApiError::DeviceAuth(DeviceAuthFailure::Denied));
            }
        }
    }
}
