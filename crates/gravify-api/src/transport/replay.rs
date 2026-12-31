//! Deterministic offline transport reading recorded snapshots (`manifest.jsonl` + `bodies/`).
//!
//! Never performs network I/O; any unmatched request returns [`ApiError::ReplayMiss`] with
//! token-redacted request metadata.

use crate::error::ApiError;
use crate::transport::{canonical_json_string, Transport, TransportRequest, TransportResponse};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SnapshotSource {
    Http,
    Bridge,
}

/// One line in `manifest.jsonl`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ManifestEntry {
    pub seq: u64,
    pub source: SnapshotSource,
    pub method: String,
    pub url: String,
    #[serde(default)]
    pub operation: Option<String>,
    #[serde(default)]
    pub variables: Option<Value>,
    #[serde(default)]
    pub request_body_file: Option<String>,
    pub status: u16,
    #[serde(default)]
    pub content_type: Option<String>,
    #[serde(default)]
    pub body_file: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct OperationKey {
    operation: String,
    variables_canonical: String,
}

/// Normalized HTTP match key: method (UPPERCASE), host (lowercase), path, and sorted query pairs.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct HttpKey {
    method: String,
    host: String,
    path: String,
    sorted_query: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct BridgeKey {
    service_method: String,
}

fn parse_http_key(method: &str, raw_url: &str) -> Option<HttpKey> {
    let parsed = url::Url::parse(raw_url).ok()?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    let path = parsed.path().to_string();
    let mut sorted_query: Vec<(String, String)> =
        parsed.query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
    sorted_query.sort();
    Some(HttpKey { method: method.trim().to_ascii_uppercase(), host, path, sorted_query })
}

fn redact_json_value(value: &Value) -> Value {
    // Keep the variable names for debugging. Even ordinary strings and integers may be IDs.
    match value.as_object() {
        Some(map) => Value::Object(map.keys().map(|key| (key.clone(), Value::String("<redacted>".into()))).collect()),
        None => Value::Null,
    }
}

struct ReplayIndex {
    entries: Vec<ManifestEntry>,
    by_operation: HashMap<OperationKey, Vec<usize>>,
    by_http: HashMap<HttpKey, Vec<usize>>,
    by_bridge: HashMap<BridgeKey, Vec<usize>>,
}

/// Offline replay transport backed by a snapshot directory (`manifest.jsonl` + `bodies/`).
pub struct ReplayTransport {
    root: PathBuf,
    index: ReplayIndex,
    /// Per-key sequence cursors: advance in `seq` order and then repeat the last recorded entry.
    op_cursors: Mutex<HashMap<OperationKey, usize>>,
    http_cursors: Mutex<HashMap<HttpKey, usize>>,
    bridge_cursors: Mutex<HashMap<BridgeKey, usize>>,
    language_code: Option<String>,
}

impl ReplayTransport {
    /// Opens a snapshot directory containing `manifest.jsonl` and `bodies/`.
    pub fn open(snapshot_dir: impl AsRef<Path>) -> Result<Self, ApiError> {
        let root = snapshot_dir.as_ref().to_path_buf();
        let manifest_path = root.join("manifest.jsonl");
        let raw = fs::read_to_string(&manifest_path)
            .map_err(|e| ApiError::ReplayCorrupt(format!("failed to read snapshot manifest: {e}")))?;

        let mut entries = Vec::new();
        for (line_idx, line) in raw.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let entry: ManifestEntry = serde_json::from_str(trimmed)
                .map_err(|_| ApiError::ReplayCorrupt(format!("invalid manifest.jsonl line {}", line_idx + 1)))?;
            entries.push(entry);
        }
        entries.sort_by_key(|e| e.seq);

        let mut by_operation: HashMap<OperationKey, Vec<usize>> = HashMap::new();
        let mut by_http: HashMap<HttpKey, Vec<usize>> = HashMap::new();
        let mut by_bridge: HashMap<BridgeKey, Vec<usize>> = HashMap::new();

        for (idx, entry) in entries.iter().enumerate() {
            match entry.source {
                SnapshotSource::Http => {
                    if let Some(op) = entry.operation.as_deref().filter(|s| !s.is_empty()) {
                        let vars = entry.variables.as_ref().unwrap_or(&Value::Null);
                        let key = OperationKey {
                            operation: op.to_string(),
                            variables_canonical: canonical_json_string(vars),
                        };
                        by_operation.entry(key).or_default().push(idx);
                    }
                    if let Some(http_key) = parse_http_key(&entry.method, &entry.url) {
                        by_http.entry(http_key).or_default().push(idx);
                    }
                }
                SnapshotSource::Bridge => {
                    let target = entry.url.trim();
                    if !target.is_empty() {
                        let key = BridgeKey { service_method: target.to_string() };
                        by_bridge.entry(key).or_default().push(idx);
                    }
                }
            }
        }

        Ok(Self {
            root,
            index: ReplayIndex { entries, by_operation, by_http, by_bridge },
            op_cursors: Mutex::new(HashMap::new()),
            http_cursors: Mutex::new(HashMap::new()),
            bridge_cursors: Mutex::new(HashMap::new()),
            language_code: None,
        })
    }

    pub fn with_language_code(mut self, code: impl Into<String>) -> Self {
        self.language_code = Some(code.into());
        self
    }

    pub fn entries(&self) -> &[ManifestEntry] {
        &self.index.entries
    }

    /// Resets per-key sequence cursors back to the beginning of the snapshot.
    pub fn reset_cursors(&self) {
        if let Ok(mut g) = self.op_cursors.lock() {
            g.clear();
        }
        if let Ok(mut g) = self.http_cursors.lock() {
            g.clear();
        }
        if let Ok(mut g) = self.bridge_cursors.lock() {
            g.clear();
        }
    }

    /// Replays a recorded Esperanto `source: "bridge"` call identified by `"<service>.<method>"`.
    pub fn replay_bridge(&self, service_method: &str) -> Result<TransportResponse, ApiError> {
        let key = BridgeKey { service_method: service_method.trim().to_string() };
        let entry = self
            .index
            .by_bridge
            .get(&key)
            .map(|indices| {
                let mut cursors = self.bridge_cursors.lock().unwrap_or_else(|e| e.into_inner());
                let pos = cursors.entry(key).or_insert(0);
                let chosen = indices[(*pos).min(indices.len() - 1)];
                if *pos + 1 < indices.len() {
                    *pos += 1;
                }
                &self.index.entries[chosen]
            })
            .ok_or_else(|| ApiError::ReplayMiss {
                method: "BRIDGE".into(),
                url: "<redacted>".into(),
                operation: None,
                variables: None,
            })?;

        self.load_response(entry)
    }

    fn resolve_body_path(&self, body_file: &str) -> Result<PathBuf, ApiError> {
        let trimmed = body_file.trim();
        if trimmed.is_empty() {
            return Err(ApiError::ReplayCorrupt("empty body_file reference".into()));
        }
        let rel = Path::new(trimmed);
        if rel.is_absolute() || rel.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
            return Err(ApiError::ReplayCorrupt("unsafe body_file path in manifest".into()));
        }

        let under_bodies = self.root.join("bodies").join(rel);
        if under_bodies.is_file() {
            return Ok(under_bodies);
        }
        let direct = self.root.join(rel);
        if direct.is_file() {
            return Ok(direct);
        }
        Err(ApiError::ReplayCorrupt("snapshot body missing".into()))
    }

    fn load_response(&self, entry: &ManifestEntry) -> Result<TransportResponse, ApiError> {
        let body = match entry.body_file.as_deref().filter(|s| !s.is_empty()) {
            Some(file_ref) => {
                let path = self.resolve_body_path(file_ref)?;
                fs::read(&path).map_err(|e| ApiError::ReplayCorrupt(format!("failed to read snapshot body: {e}")))?
            }
            None => Vec::new(),
        };

        let mut headers = Vec::new();
        if let Some(ct) = &entry.content_type {
            headers.push(("content-type".to_string(), ct.clone()));
        }

        Ok(TransportResponse { status: entry.status, content_type: entry.content_type.clone(), headers, body })
    }

    fn pick_http_entry(&self, request: &TransportRequest) -> Option<&ManifestEntry> {
        // 1. GraphQL requests match by operation + canonicalized variables.
        if let Some(op) = request.operation.as_deref().filter(|s| !s.is_empty()) {
            let vars = request.variables.as_ref().unwrap_or(&Value::Null);
            let key = OperationKey { operation: op.to_string(), variables_canonical: canonical_json_string(vars) };
            let indices = self.index.by_operation.get(&key)?;
            let mut cursors = self.op_cursors.lock().unwrap_or_else(|e| e.into_inner());
            let pos = cursors.entry(key).or_insert(0);
            let chosen = indices[(*pos).min(indices.len() - 1)];
            if *pos + 1 < indices.len() {
                *pos += 1;
            }
            return Some(&self.index.entries[chosen]);
        }

        // 2. Non-GraphQL HTTP requests match by method + host + path + sorted query parameters.
        let http_key = parse_http_key(request.method.as_str(), &request.url)?;
        let indices = self.index.by_http.get(&http_key)?;
        let mut cursors = self.http_cursors.lock().unwrap_or_else(|e| e.into_inner());
        let pos = cursors.entry(http_key).or_insert(0);
        let chosen = indices[(*pos).min(indices.len() - 1)];
        if *pos + 1 < indices.len() {
            *pos += 1;
        }
        Some(&self.index.entries[chosen])
    }
}

#[async_trait]
impl Transport for ReplayTransport {
    async fn send(&self, request: TransportRequest) -> Result<TransportResponse, ApiError> {
        let Some(entry) = self.pick_http_entry(&request) else {
            return Err(ApiError::ReplayMiss {
                method: request.method.as_str().to_string(),
                url: "<redacted>".into(),
                operation: request.operation,
                variables: request.variables.as_ref().map(redact_json_value),
            });
        };
        self.load_response(entry)
    }

    fn language_code(&self) -> Option<String> {
        self.language_code.clone()
    }
}
