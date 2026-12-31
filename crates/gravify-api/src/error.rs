//! Error types, redacted secret wrappers, and token-scrubbing utilities.

use serde_json::Value;
use std::fmt;
use std::time::Duration;
use thiserror::Error;
use zeroize::Zeroizing;

/// Opaque secret string (access token, refresh token, device code, client token).
///
/// Memory is zeroed on drop and both `Debug` and `Display` always emit `<redacted>`.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretString(Zeroizing<String>);

impl SecretString {
    pub fn new(value: impl Into<String>) -> Self {
        Self(Zeroizing::new(value.into()))
    }

    pub fn expose(&self) -> &str {
        self.0.as_str()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }
}

impl Default for SecretString {
    fn default() -> Self {
        Self::new(String::new())
    }
}

impl From<String> for SecretString {
    fn from(value: String) -> Self {
        Self::new(value)
    }
}

impl From<&str> for SecretString {
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

impl fmt::Debug for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

impl fmt::Display for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeviceAuthFailure {
    Expired,
    Denied,
    InvalidResponse(String),
}

impl fmt::Display for DeviceAuthFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Expired => f.write_str("device login code expired"),
            Self::Denied => f.write_str("device login was denied"),
            Self::InvalidResponse(msg) => write!(f, "unexpected device auth response: {msg}"),
        }
    }
}

/// Typed error surface for `gravify-api`. Error text is sanitized so tokens never appear in it.
#[derive(Clone, Debug, Error)]
pub enum ApiError {
    #[error("no session is available; sign in first")]
    MissingSession,

    /// Spotify no longer accepts the refresh token. Only a new sign-in helps.
    #[error("the session was ended by Spotify; sign in again")]
    SessionRevoked,

    #[error("unauthorized (HTTP 401)")]
    Unauthorized,

    #[error("forbidden (HTTP 403): {message}")]
    Forbidden { message: String },

    #[error("rate limited (HTTP 429){}", format_retry_after(*.retry_after))]
    RateLimited { retry_after: Option<Duration> },

    #[error("HTTP {status}: {message}")]
    HttpStatus { status: u16, message: String },

    #[error("GraphQL error in {operation}: {}", messages.join("; "))]
    GraphQl { operation: String, messages: Vec<String> },

    #[error("replay snapshot has no matching entry for {method} {url}{}", format_replay_op(.operation))]
    ReplayMiss { method: String, url: String, operation: Option<String>, variables: Option<Value> },

    #[error("invalid replay snapshot: {0}")]
    ReplayCorrupt(String),

    #[error("failed to acquire session refresh lock: {0}")]
    SessionLock(String),

    #[error("session storage error: {0}")]
    SessionStorage(String),

    #[error("secure session storage is unavailable: {0}")]
    NoSecureStorage(String),

    #[error("{0}")]
    DeviceAuth(DeviceAuthFailure),

    #[error("network error: {0}")]
    Network(String),

    /// The host could not be reached because the network or DNS is unavailable.
    #[error("offline: {0}")]
    Offline(String),

    #[error("failed to decode response: {0}")]
    Decode(String),

    #[error("invalid input: {0}")]
    InvalidInput(String),

    #[error("I/O error: {0}")]
    Io(String),
}

fn format_retry_after(d: Option<Duration>) -> String {
    match d {
        Some(dur) => format!(" (retry after {}s)", dur.as_secs()),
        None => String::new(),
    }
}

fn format_replay_op(op: &Option<String>) -> String {
    match op {
        Some(name) => format!(" (operation={name})"),
        None => String::new(),
    }
}

const MAX_ERROR_BODY_CHARS: usize = 512;

/// Scrubs known secrets, `Bearer` credentials, token JSON/form fields, and Spotify-shaped tokens
/// from diagnostic strings so errors never leak secrets.
pub fn redact_text(input: &str, known_secrets: &[&str]) -> String {
    let mut out = input.to_string();
    for secret in known_secrets {
        if !secret.is_empty() && out.contains(secret) {
            out = out.replace(secret, "<redacted>");
        }
    }
    out = scrub_bearer(&out);
    out = scrub_json_secret_fields(&out);
    out = scrub_form_secret_fields(&out);
    out = scrub_spotify_token_prefixes(&out);

    if out.chars().count() > MAX_ERROR_BODY_CHARS {
        let truncated: String = out.chars().take(MAX_ERROR_BODY_CHARS).collect();
        format!("{truncated}...")
    } else {
        out
    }
}

fn is_token_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'+' | b'/' | b'=')
}

fn scrub_bearer(input: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let mut result = String::with_capacity(input.len());
    let mut pos = 0;
    while let Some(rel) = lower[pos..].find("bearer ") {
        let start = pos + rel;
        let tok_start = start + "bearer ".len();
        result.push_str(&input[pos..tok_start]);
        let bytes = input.as_bytes();
        let mut end = tok_start;
        while end < bytes.len() && is_token_char(bytes[end]) {
            end += 1;
        }
        if end > tok_start {
            result.push_str("<redacted>");
            pos = end;
        } else {
            pos = tok_start;
        }
    }
    result.push_str(&input[pos..]);
    result
}

fn scrub_json_secret_fields(input: &str) -> String {
    let mut current = input.to_string();
    for key in ["access_token", "refresh_token", "device_code", "client_token", "client-token", "authorization"] {
        let needle = format!("\"{key}\"");
        let lower = current.to_ascii_lowercase();
        let mut next = String::with_capacity(current.len());
        let mut pos = 0;
        while let Some(rel) = lower[pos..].find(&needle) {
            let start = pos + rel;
            let after_key = start + needle.len();
            let rest = &current[after_key..];
            let trimmed = rest.trim_start();
            if let Some(after_colon) = trimmed.strip_prefix(':') {
                let after_ws = after_colon.trim_start();
                if let Some(val_rest) = after_ws.strip_prefix('"') {
                    // Find closing quote (respecting escapes)
                    let mut chars = val_rest.char_indices();
                    let mut escaped = false;
                    let mut close_idx = None;
                    for (idx, ch) in chars.by_ref() {
                        if escaped {
                            escaped = false;
                        } else if ch == '\\' {
                            escaped = true;
                        } else if ch == '"' {
                            close_idx = Some(idx);
                            break;
                        }
                    }
                    if let Some(end_rel) = close_idx {
                        let value_offset = current.len() - val_rest.len();
                        next.push_str(&current[pos..value_offset]);
                        next.push_str("<redacted>");
                        pos = value_offset + end_rel;
                        continue;
                    }
                }
            }
            next.push_str(&current[pos..after_key]);
            pos = after_key;
        }
        next.push_str(&current[pos..]);
        current = next;
    }
    current
}

fn scrub_form_secret_fields(input: &str) -> String {
    let mut current = input.to_string();
    for key in ["access_token=", "refresh_token=", "device_code=", "client_token="] {
        let lower = current.to_ascii_lowercase();
        let mut next = String::with_capacity(current.len());
        let mut pos = 0;
        while let Some(rel) = lower[pos..].find(key) {
            let start = pos + rel;
            let val_start = start + key.len();
            next.push_str(&current[pos..val_start]);
            let bytes = current.as_bytes();
            let mut end = val_start;
            while end < bytes.len() && !matches!(bytes[end], b'&' | b' ' | b'\r' | b'\n' | b'"' | b'\'' | b'}' | b']') {
                end += 1;
            }
            if end > val_start {
                next.push_str("<redacted>");
                pos = end;
            } else {
                pos = val_start;
            }
        }
        next.push_str(&current[pos..]);
        current = next;
    }
    current
}

fn scrub_spotify_token_prefixes(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < bytes.len() {
        let boundary = i == 0 || !is_token_char(bytes[i - 1]);
        if boundary && i + 24 <= bytes.len() && (bytes[i..].starts_with(b"BQ") || bytes[i..].starts_with(b"AQ")) {
            let mut end = i;
            while end < bytes.len() && is_token_char(bytes[end]) {
                end += 1;
            }
            if end - i >= 24 {
                out.push_str("<redacted>");
                i = end;
                continue;
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_string_redacts_debug_and_display() {
        let s = SecretString::new("super-secret-refresh-token");
        assert_eq!(format!("{s:?}"), "<redacted>");
        assert_eq!(format!("{s}"), "<redacted>");
        assert_eq!(s.expose(), "super-secret-refresh-token");
    }

    #[test]
    fn redact_text_strips_all_token_formats() {
        let raw = r#"Authorization: Bearer secret123 {"access_token":"tok_abc","refresh_token":"ref_xyz"} refresh_token=form_tok&other=1 BQabcdefghijklmnopqrstuvwxyz012345"#;
        let cleaned = redact_text(raw, &["explicit-token"]);
        for leaked in ["secret123", "tok_abc", "ref_xyz", "form_tok", "BQabcdefghijklmnopqrstuvwxyz012345"] {
            assert!(!cleaned.contains(leaked), "leaked {leaked} in {cleaned}");
        }
        assert!(cleaned.contains("other=1"));
    }
}
