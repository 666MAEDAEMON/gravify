//! Session persistence, cross-process refresh-token rotation, DPAPI protection, and device login.
//!
//! Never reads or touches `%LOCALAPPDATA%\Spotify\dbrts` or any official Spotify installation files.

pub mod device_auth;
pub(crate) mod dpapi;
pub use dpapi::{decode_protected, encode_protected, InMemoryKeyStore, SecretKeyStore, UnavailableKeyStore};
mod mutex;

use crate::error::{redact_text, ApiError, SecretString};
use percent_encoding::{utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};

/// RFC 3986 unreserved characters remain unencoded in OAuth form bodies.
pub(crate) const FORM_ENCODE_SET: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'_').remove(b'.').remove(b'~');
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub use device_auth::{
    complete_device_login, poll_device_authorization, start_device_login, DeviceAuthorization, DevicePollOutcome,
    DEFAULT_DEVICE_SCOPES, SLOW_DOWN_INCREMENT,
};

pub const SPOTIFY_CLIENT_ID: &str = "65b708073fc0480ea92a077233ca87bd";
pub const DEFAULT_ACCOUNTS_BASE: &str = "https://accounts.spotify.com";
pub const DEFAULT_USER_AGENT: &str = "Spotify/1.3.14.3042";

/// Default cross-process mutex name for the gravify desktop product.
pub const PRODUCT_MUTEX_NAME: &str = "Local\\GravifySessionRefresh";

/// Cross-process mutex name required when operating on the GravifyLab session.
pub const LAB_MUTEX_NAME: &str = "Local\\GravifyLabSessionRefresh";

/// Long, because giving up on a slow answer can cost the new refresh token. Shorter than the time other
/// processes wait for the lock.
const REFRESH_TIMEOUT: Duration = Duration::from_secs(45);

const SESSION_FILE_NAME: &str = "session.json";
const STAGED_FILE_NAME: &str = "session.json.new";
const BACKUP_FILE_NAME: &str = "session.json.prev";

/// Product default data directory:
/// - Windows: `%LOCALAPPDATA%\gravify`
/// - macOS: `~/Library/Application Support/gravify`
/// - Linux: `$XDG_DATA_HOME/gravify` or `~/.local/share/gravify`
pub fn default_data_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            return PathBuf::from(local).join("gravify");
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join("Library").join("Application Support").join("gravify");
        }
    }
    if let Some(xdg) = std::env::var_os("XDG_DATA_HOME") {
        return PathBuf::from(xdg).join("gravify");
    }
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        return PathBuf::from(home).join(".local").join("share").join("gravify");
    }
    PathBuf::from("gravify-data")
}

/// Persisted session credentials. All secret fields are redacted in `Debug`.
#[derive(Clone, Default)]
pub struct StoredSession {
    pub access_token: SecretString,
    pub refresh_token: SecretString,
    pub expires_at_ms: u64,
    pub scope: Option<String>,
    pub username: Option<String>,
}

impl StoredSession {
    pub fn is_valid_at(&self, now_ms: u64, margin: Duration) -> bool {
        if self.access_token.is_empty() {
            return false;
        }
        let cutoff = now_ms.saturating_add(margin.as_millis() as u64);
        self.expires_at_ms > cutoff
    }
}

impl fmt::Debug for StoredSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StoredSession")
            .field("access_token", &self.access_token)
            .field("refresh_token", &self.refresh_token)
            .field("expires_at_ms", &self.expires_at_ms)
            .field("scope", &self.scope)
            .field("username", &self.username.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

/// Exact JSON payload encrypted inside the `dpapi_v1` blob.
#[derive(Serialize, Deserialize)]
struct StoredSessionWire {
    access_token: String,
    refresh_token: String,
    expires_at_ms: u64,
    #[serde(default)]
    scope: Option<String>,
    #[serde(default)]
    username: Option<String>,
}

impl From<&StoredSession> for StoredSessionWire {
    fn from(s: &StoredSession) -> Self {
        Self {
            access_token: s.access_token.expose().to_string(),
            refresh_token: s.refresh_token.expose().to_string(),
            expires_at_ms: s.expires_at_ms,
            scope: s.scope.clone(),
            username: s.username.clone(),
        }
    }
}

impl From<StoredSessionWire> for StoredSession {
    fn from(w: StoredSessionWire) -> Self {
        Self {
            access_token: SecretString::new(w.access_token),
            refresh_token: SecretString::new(w.refresh_token),
            expires_at_ms: w.expires_at_ms,
            scope: w.scope,
            username: w.username,
        }
    }
}

/// Optional fault-injection hook for testing crash/write-failure behavior around atomic persistence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PersistStage {
    BeforeStageWrite,
    AfterStageVerifiedBeforeReplace,
    AfterReplaceBeforeBackupDelete,
}

pub type PersistHook = Arc<dyn Fn(PersistStage) -> Result<(), ApiError> + Send + Sync>;

/// Configuration for [`SessionManager`].
#[derive(Clone)]
pub struct SessionConfig {
    pub data_dir: PathBuf,
    pub mutex_name: String,
    pub accounts_base: String,
    pub client_id: String,
    pub user_agent: String,
    pub refresh_margin: Duration,
    pub lock_timeout: Duration,
    pub http: Option<reqwest::Client>,
    pub persist_hook: Option<PersistHook>,
    /// Optional key store override (for tests without a system keyring). `None` uses the OS store.
    pub key_store: Option<Arc<dyn SecretKeyStore>>,
}

impl fmt::Debug for SessionConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SessionConfig")
            .field("data_dir", &self.data_dir)
            .field("mutex_name", &self.mutex_name)
            .field("accounts_base", &self.accounts_base)
            .field("client_id", &self.client_id)
            .field("refresh_margin", &self.refresh_margin)
            .field("lock_timeout", &self.lock_timeout)
            .finish()
    }
}

impl SessionConfig {
    /// Product defaults using `%LOCALAPPDATA%\gravify` and `Local\GravifySessionRefresh`.
    pub fn product_default() -> Self {
        Self::new(default_data_dir(), PRODUCT_MUTEX_NAME)
    }

    /// Creates a config with explicit data directory and cross-process mutex name.
    pub fn new(data_dir: impl Into<PathBuf>, mutex_name: impl Into<String>) -> Self {
        Self {
            data_dir: data_dir.into(),
            mutex_name: mutex_name.into(),
            accounts_base: DEFAULT_ACCOUNTS_BASE.to_string(),
            client_id: SPOTIFY_CLIENT_ID.to_string(),
            user_agent: DEFAULT_USER_AGENT.to_string(),
            refresh_margin: Duration::from_secs(60),
            lock_timeout: Duration::from_secs(60),
            http: None,
            persist_hook: None,
            key_store: None,
        }
    }

    pub fn session_path(&self) -> PathBuf {
        self.data_dir.join(SESSION_FILE_NAME)
    }

    pub fn staged_path(&self) -> PathBuf {
        self.data_dir.join(STAGED_FILE_NAME)
    }

    pub fn backup_path(&self) -> PathBuf {
        self.data_dir.join(BACKUP_FILE_NAME)
    }

    pub(crate) fn http_client(&self) -> Result<reqwest::Client, ApiError> {
        if let Some(client) = &self.http {
            return Ok(client.clone());
        }
        crate::proxy::client()
            .user_agent(&self.user_agent)
            .build()
            .map_err(|e| ApiError::Network(format!("failed to build HTTP client: {e}")))
    }
}

struct SessionState {
    session: Option<StoredSession>,
    /// True if a refresh rotated the token in memory but disk persistence failed.
    /// Ensures the rotated token is never discarded and is retried on disk next chance.
    pending_persist: bool,
}

const NAME_LOCK_TIMEOUT: Duration = Duration::from_secs(1);

impl SessionState {
    /// Whether `disk` has other tokens than the ones that were in use.
    fn is_not(&self, disk: Option<&StoredSession>) -> bool {
        self.session.as_ref().is_some_and(|s| disk.is_none_or(|d| d.refresh_token != s.refresh_token))
    }
}

struct SessionInner {
    config: SessionConfig,
    http: reqwest::Client,
    state: tokio::sync::Mutex<SessionState>,
    /// See [`SessionManager::sign_in_number`]. Changes only while `state` is locked.
    sign_in: AtomicU64,
}

/// Manages a rotating Spotify OAuth session with DPAPI encryption and cross-process locking.
#[derive(Clone)]
pub struct SessionManager {
    inner: Arc<SessionInner>,
}

impl fmt::Debug for SessionManager {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SessionManager")
            .field("data_dir", &self.inner.config.data_dir)
            .field("mutex_name", &self.inner.config.mutex_name)
            .finish()
    }
}

impl SessionManager {
    pub fn new(config: SessionConfig) -> Self {
        let http = config.http_client().expect("SessionManager HTTP client construction");
        Self {
            inner: Arc::new(SessionInner {
                config,
                http,
                state: tokio::sync::Mutex::new(SessionState { session: None, pending_persist: false }),
                sign_in: AtomicU64::new(0),
            }),
        }
    }

    /// Loads any existing session from `config.data_dir` (running crash recovery if needed).
    pub async fn open(config: SessionConfig) -> Result<Self, ApiError> {
        let mgr = Self::new(config);
        {
            let _guard = mgr.acquire_lock().await?;
            let loaded = read_session_with_recovery(&mgr.inner.config)?;
            let mut state = mgr.inner.state.lock().await;
            state.session = loaded;
            state.pending_persist = false;
        }
        Ok(mgr)
    }

    pub fn config(&self) -> &SessionConfig {
        &self.inner.config
    }

    /// Goes up whenever the session may belong to somebody else than before: after a sign-in or a sign-out, and when
    /// another program has changed the file.
    pub fn sign_in_number(&self) -> u64 {
        self.inner.sign_in.load(Ordering::Acquire)
    }

    fn may_be_another(&self) {
        self.inner.sign_in.fetch_add(1, Ordering::AcqRel);
    }

    /// Keeps the name of the account with the session, so that the next start knows whose pages it may show. The server
    /// gave `name` to the session of `sign_in`; the session of any other sign-in stays as it is, and so do the tokens.
    /// Answers whether something was written. Gives up soon when another program holds the lock: every request waits
    /// meanwhile, and the next start tries again.
    pub async fn name_account(&self, sign_in: u64, name: &str) -> Result<bool, ApiError> {
        let mut state = self.inner.state.lock().await;
        let named = |s: &StoredSession| s.username.as_deref() == Some(name);
        if name.is_empty() || sign_in != self.sign_in_number() || state.session.as_ref().is_none_or(named) {
            return Ok(false);
        }
        let config = &self.inner.config;
        let patience = config.lock_timeout.min(NAME_LOCK_TIMEOUT);
        let _guard = mutex::acquire_named_mutex(config.mutex_name.clone(), patience).await?;
        let current = if state.pending_persist {
            state.session.clone()
        } else {
            // Not over tokens that another program has written since.
            let ours = state.session.as_ref().map(|s| &s.refresh_token);
            read_session_with_recovery(&self.inner.config)?.filter(|disk| Some(&disk.refresh_token) == ours)
        };
        let Some(mut session) = current else { return Ok(false) };
        session.username = Some(name.into());
        persist_session_atomic(&self.inner.config, &session)?;
        state.session = Some(session);
        state.pending_persist = false;
        Ok(true)
    }

    /// Saves a session atomically under the cross-process lock.
    pub async fn save_session(&self, session: StoredSession) -> Result<(), ApiError> {
        let mut state = self.inner.state.lock().await;
        self.may_be_another();
        let _guard = self.acquire_lock().await?;
        state.session = Some(session.clone());
        match persist_session_atomic(&self.inner.config, &session) {
            Ok(()) => {
                state.pending_persist = false;
                Ok(())
            }
            Err(err) => {
                state.pending_persist = true;
                Err(err)
            }
        }
    }

    /// Reads the current session from disk (with crash recovery) under the cross-process lock.
    pub async fn load_session(&self) -> Result<Option<StoredSession>, ApiError> {
        let mut state = self.inner.state.lock().await;
        let _guard = self.acquire_lock().await?;
        if state.pending_persist {
            if let Some(mem) = state.session.clone() {
                if persist_session_atomic(&self.inner.config, &mem).is_ok() {
                    state.pending_persist = false;
                }
                return Ok(Some(mem));
            }
        }
        let disk = read_session_with_recovery(&self.inner.config)?;
        if state.is_not(disk.as_ref()) {
            self.may_be_another();
        }
        state.session = disk.clone();
        Ok(disk)
    }

    /// Lets the user open a locked keyring. To be called after [`ApiError::NoSecureStorage`], and what failed can be
    /// tried again after `Ok`. It may take as long as `limit`; other calls go on in the meantime.
    pub async fn unlock_keyring(&self, limit: Duration) -> Result<(), ApiError> {
        dpapi::unlock(self.inner.config.key_store.as_deref(), limit).await
    }

    /// Attempts to flush an in-memory rotated session whose previous disk write failed.
    pub async fn flush_pending(&self) -> Result<bool, ApiError> {
        let mut state = self.inner.state.lock().await;
        if !state.pending_persist {
            return Ok(false);
        }
        let Some(mem) = state.session.clone() else {
            state.pending_persist = false;
            return Ok(false);
        };
        let _guard = self.acquire_lock().await?;
        persist_session_atomic(&self.inner.config, &mem)?;
        state.pending_persist = false;
        Ok(true)
    }

    /// Returns true if the manager holds a rotated token in memory awaiting a successful write.
    pub async fn has_pending_persist(&self) -> bool {
        self.inner.state.lock().await.pending_persist
    }

    /// Removes the stored session files under the cross-process lock.
    pub async fn logout(&self) -> Result<(), ApiError> {
        let mut state = self.inner.state.lock().await;
        self.may_be_another();
        let _guard = self.acquire_lock().await?;
        state.session = None;
        state.pending_persist = false;
        for path in [self.inner.config.session_path(), self.inner.config.staged_path(), self.inner.config.backup_path()]
        {
            match fs::remove_file(&path) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    return Err(ApiError::SessionStorage(format!("failed to remove {}: {e}", path.display())));
                }
            }
        }
        Ok(())
    }

    /// Returns a valid access token, refreshing under the cross-process lock if needed.
    pub async fn access_token(&self) -> Result<SecretString, ApiError> {
        {
            let state = self.inner.state.lock().await;
            if let Some(s) = &state.session {
                if !state.pending_persist && s.is_valid_at(now_unix_ms(), self.inner.config.refresh_margin) {
                    return Ok(s.access_token.clone());
                }
            }
        }
        self.refresh_locked(None).await
    }

    /// Called when an HTTP 401 is observed for `failed_access_token`.
    ///
    /// Takes the cross-process lock, re-reads disk, and returns another process's fresh token
    /// if one already exists; otherwise performs exactly one rotating refresh.
    pub async fn refresh_after_unauthorized(
        &self,
        failed_access_token: &SecretString,
    ) -> Result<SecretString, ApiError> {
        self.refresh_locked(Some(failed_access_token.expose())).await
    }

    async fn acquire_lock(&self) -> Result<mutex::NamedMutexGuard, ApiError> {
        mutex::acquire_named_mutex(self.inner.config.mutex_name.clone(), self.inner.config.lock_timeout).await
    }

    /// Runs the refresh as a task of its own. Spotify replaces the refresh token as soon as it sees the
    /// request, so a caller that is cancelled must not stop the answer from being read and stored.
    /// Before the runtime ends, call [`Self::flush_pending`]: it waits for a refresh that is under way.
    async fn refresh_locked(&self, failed_access_token: Option<&str>) -> Result<SecretString, ApiError> {
        let this = self.clone();
        let failed = failed_access_token.map(SecretString::new);
        tokio::spawn(async move { this.refresh_now(failed.as_ref().map(SecretString::expose)).await })
            .await
            .map_err(|e| ApiError::SessionStorage(format!("token refresh did not finish: {e}")))?
    }

    async fn refresh_now(&self, failed_access_token: Option<&str>) -> Result<SecretString, ApiError> {
        let mut state = self.inner.state.lock().await;
        let guard = self.acquire_lock().await?;
        let _was_abandoned = guard.was_abandoned();

        // If an earlier write failed after a server-side rotation, keep using our in-memory
        // rotated session and retry persisting it before considering disk.
        if state.pending_persist {
            if let Some(mem) = state.session.clone() {
                if persist_session_atomic(&self.inner.config, &mem).is_ok() {
                    state.pending_persist = false;
                }
                let matches_failed = failed_access_token.is_some_and(|bad| bad == mem.access_token.expose());
                if !matches_failed && mem.is_valid_at(now_unix_ms(), self.inner.config.refresh_margin) {
                    return Ok(mem.access_token);
                }
            }
        }

        // Always re-read disk inside the cross-process mutex so we see tokens rotated by other processes.
        let disk = read_session_with_recovery(&self.inner.config)?;
        if !state.pending_persist && disk.is_some() && state.is_not(disk.as_ref()) {
            self.may_be_another();
        }
        let current =
            if state.pending_persist { state.session.clone().or(disk) } else { disk.or_else(|| state.session.clone()) };

        let Some(mut session) = current else {
            return Err(ApiError::MissingSession);
        };

        let now = now_unix_ms();
        let another_process_refreshed = match failed_access_token {
            Some(bad) => {
                session.access_token.expose() != bad && session.is_valid_at(now, self.inner.config.refresh_margin)
            }
            None => session.is_valid_at(now, self.inner.config.refresh_margin),
        };

        if another_process_refreshed {
            state.session = Some(session.clone());
            return Ok(session.access_token);
        }

        if session.refresh_token.is_empty() {
            return Err(ApiError::MissingSession);
        }

        let refreshed = self.exchange_refresh_token(&session.refresh_token).await?;

        session.access_token = refreshed.access_token;
        if let Some(rotated) = refreshed.refresh_token {
            if !rotated.is_empty() {
                session.refresh_token = rotated;
            }
        }
        if let Some(scope) = refreshed.scope {
            session.scope = Some(scope);
        }
        let lifetime_ms = refreshed.expires_in.saturating_mul(1000).max(60_000);
        session.expires_at_ms = now_unix_ms().saturating_add(lifetime_ms);

        // Immediately record the rotated token in memory BEFORE touching disk so a failed write
        // can never lose the new refresh token.
        state.session = Some(session.clone());
        state.pending_persist = true;

        // The new token is valid either way. A failed write is repeated on the next call.
        state.pending_persist = persist_session_atomic(&self.inner.config, &session).is_err();

        Ok(session.access_token)
    }

    async fn exchange_refresh_token(&self, refresh_token: &SecretString) -> Result<TokenRefreshReply, ApiError> {
        let url = format!("{}/api/token", self.inner.config.accounts_base.trim_end_matches('/'));
        let encoded_rt = utf8_percent_encode(refresh_token.expose(), FORM_ENCODE_SET).to_string();
        let encoded_cid = utf8_percent_encode(&self.inner.config.client_id, FORM_ENCODE_SET).to_string();
        let body = format!("grant_type=refresh_token&refresh_token={encoded_rt}&client_id={encoded_cid}");

        let resp = self
            .inner
            .http
            .post(&url)
            .header("User-Agent", &self.inner.config.user_agent)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .timeout(REFRESH_TIMEOUT)
            .body(body)
            .send()
            .await
            .map_err(|e| crate::transport::live::classify_reqwest_error(e, &[refresh_token.expose()]))?;

        let status = resp.status().as_u16();
        let retry_after = resp
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse().ok())
            .map(Duration::from_secs);
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| ApiError::Network(redact_text(&e.to_string(), &[refresh_token.expose()])))?;

        if status != 200 {
            let text = String::from_utf8_lossy(&bytes);
            let sanitized = redact_text(&text, &[refresh_token.expose()]);
            let refused = serde_json::from_slice::<Value>(&bytes)
                .is_ok_and(|v| v.get("error").and_then(Value::as_str) == Some("invalid_grant"));
            return match status {
                400 if refused => Err(ApiError::SessionRevoked),
                401 => Err(ApiError::Unauthorized),
                403 => Err(ApiError::Forbidden { message: sanitized }),
                429 => Err(ApiError::RateLimited { retry_after }),
                _ => Err(ApiError::HttpStatus { status, message: sanitized }),
            };
        }

        let v: Value =
            serde_json::from_slice(&bytes).map_err(|e| ApiError::Decode(format!("invalid refresh token JSON: {e}")))?;
        let access_token = v
            .get("access_token")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| ApiError::Decode("token refresh response missing access_token".into()))?;
        let rotated = v.get("refresh_token").and_then(Value::as_str).filter(|s| !s.is_empty()).map(SecretString::new);
        let expires_in = v.get("expires_in").and_then(Value::as_u64).unwrap_or(3600);
        let scope = v.get("scope").and_then(Value::as_str).map(String::from);

        Ok(TokenRefreshReply {
            access_token: SecretString::new(access_token),
            refresh_token: rotated,
            expires_in,
            scope,
        })
    }
}

struct TokenRefreshReply {
    access_token: SecretString,
    refresh_token: Option<SecretString>,
    expires_in: u64,
    scope: Option<String>,
}

/// Persists `session` using a staged temp file, fsync, read-back verification, backup of the
/// previous file, atomic replacement, post-replace verification, and cleanup of the backup.
fn persist_session_atomic(config: &SessionConfig, session: &StoredSession) -> Result<(), ApiError> {
    fs::create_dir_all(&config.data_dir).map_err(|e| {
        ApiError::SessionStorage(format!("failed to create session directory {}: {e}", config.data_dir.display()))
    })?;

    let wire = StoredSessionWire::from(session);
    let encoded = dpapi::encode_protected_with(&wire, config.key_store.as_deref())?;

    // Self-verify the encoded bytes before touching disk.
    verify_encoded_matches(&encoded, session, config.key_store.as_deref())?;

    run_hook(config, PersistStage::BeforeStageWrite)?;

    let staged_path = config.staged_path();
    let live_path = config.session_path();
    let backup_path = config.backup_path();

    // 1. Write to temp/staged file, flush, and sync to disk.
    write_and_sync_private(&staged_path, &encoded)?;

    // 2. Read back from disk and verify the staged file decodes identically.
    let staged_read = fs::read(&staged_path)
        .map_err(|e| ApiError::SessionStorage(format!("failed to read back staged session: {e}")))?;
    verify_encoded_matches(&staged_read, session, config.key_store.as_deref())?;

    run_hook(config, PersistStage::AfterStageVerifiedBeforeReplace)?;

    // 3. Preserve the previous live file until the replaced file is verified.
    if live_path.exists() {
        let prev_bytes = fs::read(&live_path)
            .map_err(|e| ApiError::SessionStorage(format!("failed to read existing session for backup: {e}")))?;
        write_and_sync_private(&backup_path, &prev_bytes)?;
    }

    // 4. Atomically replace live session file with the verified staged file.
    atomic_replace(&staged_path, &live_path)?;

    // 5. Verify the replaced live file on disk before discarding the backup.
    let live_read = fs::read(&live_path)
        .map_err(|e| ApiError::SessionStorage(format!("failed to verify replaced session file: {e}")))?;
    verify_encoded_matches(&live_read, session, config.key_store.as_deref())?;

    run_hook(config, PersistStage::AfterReplaceBeforeBackupDelete)?;

    // 6. Remove backup only after the new live file is verified.
    let _ = fs::remove_file(&backup_path);
    Ok(())
}

fn run_hook(config: &SessionConfig, stage: PersistStage) -> Result<(), ApiError> {
    if let Some(hook) = &config.persist_hook {
        hook(stage)?;
    }
    Ok(())
}

fn verify_encoded_matches(
    bytes: &[u8],
    expected: &StoredSession,
    key_store: Option<&dyn SecretKeyStore>,
) -> Result<(), ApiError> {
    let decoded: StoredSessionWire = dpapi::decode_protected_with(bytes.to_vec(), key_store)?;
    if decoded.access_token != expected.access_token.expose()
        || decoded.refresh_token != expected.refresh_token.expose()
        || decoded.expires_at_ms != expected.expires_at_ms
        || decoded.username != expected.username
    {
        return Err(ApiError::SessionStorage("session verification mismatch after encoding".into()));
    }
    Ok(())
}

/// Reads the session file, recovering cleanly from an interrupted write:
/// - If a verified staged `session.json.new` exists (crash after staging before atomic replace),
///   promotes it if `session.json` is missing/corrupt or older.
/// - If `session.json` is missing/corrupt and `session.json.prev` is valid, restores the backup.
fn read_session_with_recovery(config: &SessionConfig) -> Result<Option<StoredSession>, ApiError> {
    let live_path = config.session_path();
    let staged_path = config.staged_path();
    let backup_path = config.backup_path();
    let key_store = config.key_store.as_deref();

    let live = try_read_session_file(&live_path, key_store)?;
    let staged = try_read_session_file(&staged_path, key_store)?;
    let backup = try_read_session_file(&backup_path, key_store)?;

    if let Some(staged_sess) = staged {
        let should_promote = match &live {
            None => true,
            Some(cur) => {
                let tokens_differ =
                    staged_sess.refresh_token != cur.refresh_token || staged_sess.access_token != cur.access_token;
                let staged_not_older = match (
                    fs::metadata(&staged_path).and_then(|m| m.modified()).ok(),
                    fs::metadata(&live_path).and_then(|m| m.modified()).ok(),
                ) {
                    (Some(st), Some(lt)) => st >= lt,
                    _ => staged_sess.expires_at_ms >= cur.expires_at_ms,
                };
                tokens_differ && (staged_not_older || staged_sess.expires_at_ms >= cur.expires_at_ms)
            }
        };
        if should_promote {
            // Promote the verified staged session into place.
            if atomic_replace(&staged_path, &live_path).is_ok() {
                let _ = fs::remove_file(&backup_path);
            }
            return Ok(Some(staged_sess));
        } else {
            let _ = fs::remove_file(&staged_path);
        }
    } else if staged_path.exists() {
        // Corrupt/partial temp file from a crash before staging completed: remove it, live stays untouched.
        let _ = fs::remove_file(&staged_path);
    }

    if let Some(live_sess) = live {
        if backup_path.exists() {
            let _ = fs::remove_file(&backup_path);
        }
        return Ok(Some(live_sess));
    }

    if let Some(backup_sess) = backup {
        if let Ok(bytes) = fs::read(&backup_path) {
            let _ = write_and_sync_private(&live_path, &bytes);
        }
        return Ok(Some(backup_sess));
    }

    Ok(None)
}

/// `None` when the file is missing or its content is unusable. A file that exists but cannot be opened is an
/// error, so that nobody takes it for a sign-out or replaces it with an older copy.
fn try_read_session_file(
    path: &Path,
    key_store: Option<&dyn SecretKeyStore>,
) -> Result<Option<StoredSession>, ApiError> {
    let mut attempt = 0;
    let bytes = loop {
        match fs::read(path) {
            Ok(bytes) => break bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) if attempt < 5 => {
                attempt += 1;
                std::thread::sleep(Duration::from_millis(40));
            }
            Err(e) => {
                return Err(ApiError::SessionStorage(format!("cannot read {}: {e}", path.display())));
            }
        }
    };
    let wire = match dpapi::decode_protected_with::<StoredSessionWire>(bytes, key_store) {
        Ok(wire) => wire,
        Err(err @ ApiError::NoSecureStorage(_)) => return Err(err),
        Err(_) => return Ok(None),
    };
    if wire.refresh_token.is_empty() && wire.access_token.is_empty() {
        return Ok(None);
    }
    Ok(Some(StoredSession::from(wire)))
}

fn write_and_sync_private(path: &Path, data: &[u8]) -> Result<(), ApiError> {
    #[cfg(unix)]
    let mut file: File = {
        use std::os::unix::fs::OpenOptionsExt;
        let _ = fs::remove_file(path);
        OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)
            .map_err(|e| ApiError::SessionStorage(format!("open {} failed: {e}", path.display())))?
    };

    #[cfg(not(unix))]
    let mut file: File = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)
        .map_err(|e| ApiError::SessionStorage(format!("open {} failed: {e}", path.display())))?;

    file.write_all(data).map_err(|e| ApiError::SessionStorage(format!("write {} failed: {e}", path.display())))?;
    file.flush().map_err(|e| ApiError::SessionStorage(format!("flush {} failed: {e}", path.display())))?;
    file.sync_all().map_err(|e| ApiError::SessionStorage(format!("sync {} failed: {e}", path.display())))?;
    Ok(())
}

fn atomic_replace(src: &Path, dst: &Path) -> Result<(), ApiError> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH};
        let src_w: Vec<u16> = src.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
        let dst_w: Vec<u16> = dst.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
        let ok =
            unsafe { MoveFileExW(src_w.as_ptr(), dst_w.as_ptr(), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH) };
        if ok == 0 {
            let err = std::io::Error::last_os_error();
            return Err(ApiError::SessionStorage(format!(
                "MoveFileExW {} -> {} failed: {err}",
                src.display(),
                dst.display()
            )));
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        fs::rename(src, dst)
            .map_err(|e| ApiError::SessionStorage(format!("rename {} -> {} failed: {e}", src.display(), dst.display())))
    }
}

pub(crate) fn now_unix_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}
