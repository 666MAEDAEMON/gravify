//! Transport abstraction (`LiveTransport` and `ReplayTransport`) and JSON canonicalization.

mod line;
pub mod live;
pub mod replay;

use crate::error::ApiError;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::fmt;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Notify;

pub use live::{LiveConfig, LiveTransport};
pub use replay::{ManifestEntry, ReplayTransport, SnapshotSource};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum HttpMethod {
    Get,
    Post,
    Put,
    Delete,
}

impl HttpMethod {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
            Self::Put => "PUT",
            Self::Delete => "DELETE",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_uppercase().as_str() {
            "GET" => Some(Self::Get),
            "POST" => Some(Self::Post),
            "PUT" => Some(Self::Put),
            "DELETE" => Some(Self::Delete),
            _ => None,
        }
    }

    pub(crate) fn to_reqwest(self) -> reqwest::Method {
        match self {
            Self::Get => reqwest::Method::GET,
            Self::Post => reqwest::Method::POST,
            Self::Put => reqwest::Method::PUT,
            Self::Delete => reqwest::Method::DELETE,
        }
    }
}

impl fmt::Display for HttpMethod {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AuthMode {
    #[default]
    Required,
    None,
}

/// Outbound request handed to a [`Transport`].
#[derive(Clone)]
pub struct TransportRequest {
    pub method: HttpMethod,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
    /// GraphQL operation name, used for replay matching and coalescing.
    pub operation: Option<String>,
    /// GraphQL variables, used for replay matching and coalescing.
    pub variables: Option<Value>,
    pub auth: AuthMode,
    /// True for idempotent reads that may be coalesced when identical calls overlap in flight.
    pub coalesce: bool,
    /// It failed a moment ago and is asked again after a pause: no quick tries if it fails once more.
    pub once: bool,
    /// True for endpoints that expect Spotify's `client-token` header.
    pub needs_client_token: bool,
    /// False for the few requests the official client sends without `App-Platform` and `Spotify-App-Version`.
    pub global_headers: bool,
    /// Replaces the usual time limit, for bodies that take long to send.
    pub timeout: Option<Duration>,
    /// Told when an answer has become unlikely because the connection says nothing. The request goes on, but whoever
    /// counts those on their way may let another one go.
    pub lost: Option<Arc<Notify>>,
}

impl fmt::Debug for TransportRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TransportRequest").field("method", &self.method).finish_non_exhaustive()
    }
}

impl TransportRequest {
    pub fn get(url: impl Into<String>) -> Self {
        Self {
            method: HttpMethod::Get,
            url: url.into(),
            headers: Vec::new(),
            body: None,
            operation: None,
            variables: None,
            auth: AuthMode::Required,
            coalesce: true,
            once: false,
            needs_client_token: true,
            global_headers: true,
            timeout: None,
            lost: None,
        }
    }

    pub fn post_json(url: impl Into<String>, body: &Value) -> Result<Self, ApiError> {
        let bytes = serde_json::to_vec(body)
            .map_err(|e| ApiError::InvalidInput(format!("failed to encode request JSON: {e}")))?;
        Ok(Self {
            method: HttpMethod::Post,
            url: url.into(),
            headers: vec![
                ("Content-Type".into(), "application/json".into()),
                ("Accept".into(), "application/json".into()),
            ],
            body: Some(bytes),
            operation: None,
            variables: None,
            auth: AuthMode::Required,
            coalesce: false,
            once: false,
            needs_client_token: true,
            global_headers: true,
            timeout: None,
            lost: None,
        })
    }

    pub fn post_proto(url: impl Into<String>, body: Vec<u8>) -> Self {
        Self {
            method: HttpMethod::Post,
            url: url.into(),
            headers: vec![
                ("Content-Type".into(), "application/x-protobuf".into()),
                ("Accept".into(), "application/x-protobuf".into()),
            ],
            body: Some(body),
            operation: None,
            variables: None,
            auth: AuthMode::Required,
            coalesce: false,
            once: false,
            needs_client_token: true,
            global_headers: true,
            timeout: None,
            lost: None,
        }
    }

    pub fn with_header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    pub fn with_operation(mut self, operation: impl Into<String>, variables: Value) -> Self {
        self.operation = Some(operation.into());
        self.variables = Some(variables);
        self
    }

    pub fn with_coalesce(mut self, coalesce: bool) -> Self {
        self.coalesce = coalesce;
        self
    }

    pub fn with_auth(mut self, auth: AuthMode) -> Self {
        self.auth = auth;
        self
    }

    pub fn with_client_token(mut self, needed: bool) -> Self {
        self.needs_client_token = needed;
        self
    }

    pub fn without_global_headers(mut self) -> Self {
        self.global_headers = false;
        self
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }
}

/// Response returned by a [`Transport`].
#[derive(Clone)]
pub struct TransportResponse {
    pub status: u16,
    pub content_type: Option<String>,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl fmt::Debug for TransportResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TransportResponse").field("status", &self.status).finish_non_exhaustive()
    }
}

impl TransportResponse {
    pub fn json(&self) -> Result<Value, ApiError> {
        serde_json::from_slice(&self.body).map_err(|e| ApiError::Decode(format!("invalid JSON response: {e}")))
    }

    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }
}

/// Core async transport trait implemented by [`LiveTransport`] and [`ReplayTransport`].
#[async_trait]
pub trait Transport: Send + Sync {
    async fn send(&self, request: TransportRequest) -> Result<TransportResponse, ApiError>;

    /// Optional runtime language code (`"en"`, `"pt-BR"`, etc.) for GraphQL locale fields.
    fn language_code(&self) -> Option<String> {
        None
    }

    /// The language for all requests from now on.
    fn set_language(&self, _code: &str) {}
}

/// Recursively sorts JSON object keys so semantically identical variable payloads compare equal.
pub fn normalize_json(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut entries: Vec<(&String, &Value)> = map.iter().collect();
            entries.sort_by_key(|(a, _)| *a);
            let mut sorted = Map::with_capacity(entries.len());
            for (k, v) in entries {
                sorted.insert(k.clone(), normalize_json(v));
            }
            Value::Object(sorted)
        }
        Value::Array(items) => Value::Array(items.iter().map(normalize_json).collect()),
        other => other.clone(),
    }
}

/// Produces a deterministic compact JSON string with sorted keys.
pub fn canonical_json_string(value: &Value) -> String {
    serde_json::to_string(&normalize_json(value)).unwrap_or_else(|_| "null".into())
}

/// Normalizes a URL's query parameter ordering for fallback matching.
pub fn normalize_url(raw: &str) -> String {
    let Ok(mut parsed) = url::Url::parse(raw) else {
        return raw.to_string();
    };
    let mut pairs: Vec<(String, String)> =
        parsed.query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
    if pairs.is_empty() {
        return raw.to_string();
    }
    pairs.sort();
    parsed.query_pairs_mut().clear().extend_pairs(pairs);
    parsed.to_string()
}
