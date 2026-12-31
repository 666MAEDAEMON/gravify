//! Live HTTP transport with connection pooling, compression, request coalescing,
//! concurrency limiting, jittered backoff with `Retry-After`, 401 single-refresh,
//! client-token handling, and configurable `Accept-Language`.

use crate::error::{redact_text, ApiError, SecretString};
use crate::session::{SessionManager, DEFAULT_USER_AGENT, SPOTIFY_CLIENT_ID};
use crate::transport::line::{Lines, Try};
use crate::transport::{canonical_json_string, AuthMode, HttpMethod, Transport, TransportRequest, TransportResponse};
use crate::wire::{
    decode_fields, first_bytes, first_varint, write_bytes_field, write_string_field, write_varint_field,
};
use async_trait::async_trait;
use flate2::read::{DeflateDecoder, GzDecoder};
use ring::digest::{digest, SHA256};
use ring::rand::{SecureRandom, SystemRandom};
use std::collections::HashMap;
use std::fmt;
use std::io::Read;
use std::sync::{Arc, PoisonError, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::{watch, Mutex, Semaphore};

pub const DEFAULT_DESKTOP_VERSION: &str = gravify_model::DESKTOP_VERSION;
pub const DEFAULT_CLIENT_TOKEN_URL: &str = "https://clienttoken.spotify.com/v1/clienttoken";

pub fn default_app_platform() -> &'static str {
    if cfg!(target_arch = "x86_64") {
        "Win32_x86_64"
    } else if cfg!(target_arch = "aarch64") {
        "Win32_ARM64"
    } else {
        "Win32"
    }
}

/// Safety cap for decompressed response bodies (64 MiB).
const MAX_DECOMPRESSED_BYTES: u64 = 64 * 1024 * 1024;

/// Configuration for [`LiveTransport`].
#[derive(Clone, Debug)]
pub struct LiveConfig {
    pub user_agent: String,
    pub app_platform: String,
    pub desktop_version: String,
    pub client_id: String,
    pub device_id: String,
    pub accept_language: Option<String>,
    /// URL to fetch Spotify's `client-token`. Set to `None` to disable client-token headers.
    pub client_token_url: Option<String>,
    pub max_concurrent_requests: usize,
    /// Maximum retries for transient network / 5xx / 408 errors on idempotent requests.
    pub max_transient_retries: usize,
    /// Maximum retries for HTTP 429 (never tight-loops; honors Retry-After up to `max_retry_after`).
    pub max_rate_limit_retries: usize,
    pub base_backoff: Duration,
    pub max_backoff: Duration,
    /// Upper bound on how long a `Retry-After` sleep will wait before returning `RateLimited`.
    pub max_retry_after: Duration,
    /// Minimum floor when a 429 arrives without a `Retry-After` header or with `0`.
    pub min_rate_limit_wait: Duration,
    pub request_timeout: Duration,
    /// Nothing was heard on a connection for this long while somebody waited: it may be dead.
    pub silence: Duration,
    /// For tests, whose server has no certificate. The real ones are asked for HTTP/2 while the connection is secured.
    pub http2_without_tls: bool,
}

impl Default for LiveConfig {
    fn default() -> Self {
        Self {
            user_agent: DEFAULT_USER_AGENT.to_string(),
            app_platform: default_app_platform().to_string(),
            desktop_version: DEFAULT_DESKTOP_VERSION.to_string(),
            client_id: SPOTIFY_CLIENT_ID.to_string(),
            device_id: generate_device_id(),
            accept_language: Some("en".to_string()),
            client_token_url: Some(DEFAULT_CLIENT_TOKEN_URL.to_string()),
            max_concurrent_requests: 8,
            max_transient_retries: 2,
            max_rate_limit_retries: 1,
            base_backoff: Duration::from_millis(250),
            max_backoff: Duration::from_secs(10),
            max_retry_after: Duration::from_secs(30),
            min_rate_limit_wait: Duration::from_millis(500),
            request_timeout: Duration::from_secs(30),
            silence: Duration::from_secs(10),
            http2_without_tls: false,
        }
    }
}

impl LiveConfig {
    /// Whether a request that failed after so long says how the next one would go. A quick failure can be the only one,
    /// and none takes much longer than its limit unless the PC slept.
    fn says_something(&self, took: Duration) -> bool {
        (self.silence..self.request_timeout + self.silence).contains(&took)
    }
}

/// 40 hexadecimal digits, as Spotify's own clients name a device.
pub fn generate_device_id() -> String {
    let mut bytes = [0u8; 20];
    let _ = SystemRandom::new().fill(&mut bytes);
    hex::encode(bytes)
}

#[derive(Clone)]
struct CachedClientToken {
    token: SecretString,
    refresh_at: Instant,
}

#[derive(Default)]
struct ClientToken {
    cached: Option<CachedClientToken>,
    /// When the last request for one failed, and why.
    failed: Option<(Instant, ApiError)>,
}

type InFlightOutcome = Option<Result<TransportResponse, ApiError>>;
type InFlightMap = HashMap<String, watch::Receiver<InFlightOutcome>>;

struct LiveInner {
    lines: Lines<reqwest::Client>,
    config: LiveConfig,
    session: Option<SessionManager>,
    accept_language: RwLock<Option<String>>,
    semaphore: Arc<Semaphore>,
    in_flight: Mutex<InFlightMap>,
    client_token: Mutex<ClientToken>,
    /// Addresses that asked everybody to wait after a 429, and until when.
    paused: std::sync::Mutex<HashMap<String, Instant>>,
    rng: SystemRandom,
}

/// Production HTTP transport backed by a single pooled `reqwest::Client`.
#[derive(Clone)]
pub struct LiveTransport {
    inner: Arc<LiveInner>,
}

impl fmt::Debug for LiveTransport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LiveTransport")
            .field("max_concurrent_requests", &self.inner.config.max_concurrent_requests)
            .field("has_session", &self.inner.session.is_some())
            .field("client_token_enabled", &self.inner.config.client_token_url.is_some())
            .finish()
    }
}

impl LiveTransport {
    pub fn new(config: LiveConfig, session: Option<SessionManager>) -> Result<Self, ApiError> {
        // A new connection keeps to what was chosen for the first. If that was the proxy of the system, it is the one that is
        // set there by then.
        let (proxy, settings) = (crate::proxy::chosen(), config.clone());
        let make = move || {
            let mut http = proxy.client();
            if settings.http2_without_tls {
                http = http.http2_prior_knowledge();
            }
            http.user_agent(&settings.user_agent)
                .pool_idle_timeout(Duration::from_secs(90))
                .pool_max_idle_per_host(settings.max_concurrent_requests.max(4))
                .tcp_keepalive(Duration::from_secs(30))
                .timeout(settings.request_timeout)
                .build()
        };
        let first = make().map_err(|e| ApiError::Network(format!("failed to construct HTTP client: {e}")))?;
        let lines = Lines::new(first, move || make().ok(), config.silence, config.request_timeout);

        let permits = config.max_concurrent_requests.max(1);
        let lang = config.accept_language.clone();

        Ok(Self {
            inner: Arc::new(LiveInner {
                lines,
                config,
                session,
                accept_language: RwLock::new(lang),
                semaphore: Arc::new(Semaphore::new(permits)),
                in_flight: Mutex::new(HashMap::new()),
                client_token: Mutex::default(),
                paused: std::sync::Mutex::default(),
                rng: SystemRandom::new(),
            }),
        })
    }

    pub fn set_accept_language(&self, value: Option<String>) {
        if let Ok(mut guard) = self.inner.accept_language.write() {
            *guard = value;
        }
    }

    pub fn accept_language(&self) -> Option<String> {
        self.inner.accept_language.read().ok().and_then(|g| g.clone())
    }

    pub fn primary_language_code(&self) -> Option<String> {
        let full = self.accept_language()?;
        extract_language_code(&full)
    }

    fn coalesce_key(&self, req: &TransportRequest) -> String {
        let lang = self.accept_language().unwrap_or_default();
        // Nobody gets the answer that another account is waiting for.
        let sign_in = self.inner.session.as_ref().map_or(0, SessionManager::sign_in_number);
        // Header overrides, including Accept and desktop version, affect the response.
        let variant = format!("{:?}|{}|{:?}|{lang}|{sign_in}", req.auth, req.needs_client_token, req.headers);
        let variant = hex::encode(digest(&SHA256, variant.as_bytes()).as_ref());
        if let Some(op) = &req.operation {
            let vars = req.variables.as_ref().map(canonical_json_string).unwrap_or_default();
            format!("OP|{}|{}|{}|{}", req.method, req.url, op, vars) + "|" + &variant
        } else {
            let body_sig = req.body.as_deref().map(|b| hex::encode(digest(&SHA256, b).as_ref())).unwrap_or_default();
            format!("HTTP|{}|{}|{}|{}", req.method, req.url, body_sig, variant)
        }
    }

    async fn send_coalesced(&self, req: TransportRequest) -> Result<TransportResponse, ApiError> {
        let key = self.coalesce_key(&req);
        let mut rx_existing = None;
        let tx_leader = {
            let mut map = self.inner.in_flight.lock().await;
            if let Some(rx) = map.get(&key) {
                rx_existing = Some(rx.clone());
                None
            } else {
                let (tx, rx) = watch::channel(None);
                map.insert(key.clone(), rx);
                Some(tx)
            }
        };

        if let Some(mut rx) = rx_existing {
            loop {
                if let Some(outcome) = rx.borrow().clone() {
                    return outcome;
                }
                if rx.changed().await.is_err() {
                    // Leader was cancelled before publishing; execute directly.
                    return self.execute_with_retries(req).await;
                }
            }
        }

        let tx = tx_leader.expect("leader sender");
        let cleanup = InFlightCleanup { inner: self.inner.clone(), key: Some(key) };
        let result = self.execute_with_retries(req).await;
        let _ = tx.send(Some(result.clone()));
        cleanup.remove().await;
        result
    }

    async fn execute_with_retries(&self, req: TransportRequest) -> Result<TransportResponse, ApiError> {
        let place = || async {
            let place = self.inner.semaphore.acquire().await;
            place.map_err(|_| ApiError::Network("transport concurrency semaphore closed".into()))
        };
        let mut permit = Some(place().await?);
        let most = match (req.coalesce, req.once) {
            (false, _) => 1,
            (true, false) => self.inner.config.max_transient_retries + 1,
            // No quick tries, but a connection that says nothing is left all the same.
            (true, true) => 2,
        };
        let server = server_of(&req.url);

        // The address of GraphQL is the same for every question, so there it says nothing about the next one.
        let address = req.operation.is_none().then(|| req.url.split('?').next().unwrap_or_default());
        let mut refreshed_on_401 = false;
        let mut rate_limit_attempts = 0usize;
        let mut transient_attempts = 0usize;

        loop {
            if let Some(address) = address {
                self.wait_for(address).await;
            }
            // It gave its place away, and the server refused the token or asked for a pause.
            if permit.is_none() {
                permit = Some(place().await?);
            }
            let bearer = match req.auth {
                AuthMode::Required => {
                    let mgr = self.inner.session.as_ref().ok_or(ApiError::MissingSession)?;
                    Some(mgr.access_token().await?)
                }
                AuthMode::None => None,
            };

            let client_token = if req.needs_client_token { self.get_client_token(false).await? } else { None };

            let left = most.saturating_sub(transient_attempts).max(1);
            let (req_ref, bearer_ref, client_token_ref) = (&req, bearer.as_ref(), client_token.as_ref());
            let send = |http, on| self.execute_once(http, on, req_ref, bearer_ref, client_token_ref);
            let lost = || {
                permit = None;
                if let Some(lost) = &req_ref.lost {
                    lost.notify_one();
                }
            };
            let (attempt, sent) = self.inner.lines.ask(server, left, send, lost).await;
            transient_attempts += sent.saturating_sub(1);

            match attempt {
                Ok(resp) => match resp.status {
                    401 => {
                        if !refreshed_on_401 {
                            if let (Some(mgr), Some(used_token)) = (&self.inner.session, bearer.as_ref()) {
                                refreshed_on_401 = true;
                                mgr.refresh_after_unauthorized(used_token).await?;
                                continue;
                            }
                        }
                        return Err(ApiError::Unauthorized);
                    }
                    403 => {
                        // Never retry 403 in a loop.
                        return Err(ApiError::Forbidden { message: "request denied".into() });
                    }
                    429 => {
                        let retry_after = parse_retry_after_header(&resp.headers);
                        if req.once || rate_limit_attempts >= self.inner.config.max_rate_limit_retries {
                            return Err(ApiError::RateLimited { retry_after });
                        }
                        let wait = match retry_after {
                            Some(d) if d > self.inner.config.max_retry_after => {
                                return Err(ApiError::RateLimited { retry_after });
                            }
                            Some(d) => d.max(self.inner.config.min_rate_limit_wait),
                            None => {
                                self.jittered_backoff(rate_limit_attempts).max(self.inner.config.min_rate_limit_wait)
                            }
                        };
                        rate_limit_attempts += 1;
                        if let Some(address) = address {
                            self.pause(address, wait);
                        }
                        tokio::time::sleep(wait).await;
                        continue;
                    }
                    408 | 500 | 502 | 503 | 504 => {
                        if req.coalesce && !req.once && transient_attempts < self.inner.config.max_transient_retries {
                            let wait = self.jittered_backoff(transient_attempts);
                            transient_attempts += 1;
                            tokio::time::sleep(wait).await;
                            continue;
                        }
                        return Err(ApiError::HttpStatus { status: resp.status, message: "request failed".into() });
                    }
                    _ => return Ok(resp),
                },
                Err(err @ (ApiError::Network(_) | ApiError::Offline(_))) => {
                    if req.coalesce && !req.once && transient_attempts < self.inner.config.max_transient_retries {
                        let wait = self.jittered_backoff(transient_attempts);
                        transient_attempts += 1;
                        tokio::time::sleep(wait).await;
                        continue;
                    }
                    return Err(err);
                }
                Err(other) => return Err(other),
            }
        }
    }

    /// Others that ask the same address wait too, instead of each finding out for itself.
    fn pause(&self, address: &str, wait: Duration) {
        let now = Instant::now();
        let mut paused = self.inner.paused.lock().unwrap_or_else(PoisonError::into_inner);
        paused.retain(|_, until| *until > now);
        let until = paused.entry(address.into()).or_insert(now);
        *until = (*until).max(now + wait);
    }

    async fn wait_for(&self, address: &str) {
        loop {
            let paused = self.inner.paused.lock().unwrap_or_else(PoisonError::into_inner).get(address).copied();
            match paused.map(|until| until.saturating_duration_since(Instant::now())) {
                Some(wait) if !wait.is_zero() => tokio::time::sleep(wait).await,
                _ => return,
            }
        }
    }

    async fn execute_once(
        &self,
        shared: reqwest::Client,
        on: Arc<Try<reqwest::Client>>,
        req: &TransportRequest,
        bearer: Option<&SecretString>,
        client_token: Option<&SecretString>,
    ) -> Result<TransportResponse, ApiError> {
        let has_header = |name: &str| req.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case(name));

        // A short Jam link is inspected for its Location. Never follow an untrusted redirect.
        let http = if req.url.starts_with("https://spotify.link/") {
            if bearer.is_some() || client_token.is_some() {
                return Err(ApiError::InvalidInput("authenticated short link".into()));
            }
            crate::proxy::client()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(self.inner.config.request_timeout)
                .build()
                .map_err(|_| ApiError::Network("cannot inspect short link".into()))?
        } else {
            shared
        };
        let mut builder = http.request(req.method.to_reqwest(), &req.url).header("Accept-Encoding", "gzip, deflate");

        if req.global_headers && !has_header("App-Platform") {
            builder = builder.header("App-Platform", &self.inner.config.app_platform);
        }
        if req.global_headers && !has_header("Spotify-App-Version") {
            builder = builder.header("Spotify-App-Version", &self.inner.config.desktop_version);
        }

        if let Some(tok) = bearer {
            builder = builder.header("Authorization", format!("Bearer {}", tok.expose()));
        }
        if let Some(ct) = client_token {
            builder = builder.header("client-token", ct.expose());
        }
        if !has_header("Accept-Language") {
            if let Some(lang) = self.accept_language() {
                builder = builder.header("Accept-Language", lang);
            }
        }
        for (k, v) in &req.headers {
            builder = builder.header(k.as_str(), v.as_str());
        }
        if let Some(body) = &req.body {
            builder = builder.body(body.clone());
        } else if matches!(req.method, HttpMethod::Post | HttpMethod::Put) && !has_header("Content-Length") {
            // Some servers refuse a write that does not say how long it is.
            builder = builder.header("Content-Length", "0");
        }
        if let Some(limit) = req.timeout {
            builder = builder.timeout(limit);
        }

        let secrets = collect_secrets(bearer, client_token);
        let mut resp = builder.send().await.map_err(|e| classify_reqwest_error(e, &secrets))?;

        let status = resp.status().as_u16();
        let mut headers = Vec::new();
        let mut content_type = None;
        let mut content_encoding = None;

        for (name, val) in resp.headers() {
            if let Ok(text) = val.to_str() {
                let lower = name.as_str().to_ascii_lowercase();
                if lower == "content-type" {
                    content_type = Some(text.to_string());
                } else if lower == "content-encoding" {
                    content_encoding = Some(text.to_ascii_lowercase());
                }
                headers.push((lower, text.to_string()));
            }
        }

        let raw_bytes = self.read_body(&mut resp, &on, &secrets).await?;

        let body = decompress_body(&raw_bytes, content_encoding.as_deref())?;

        Ok(TransportResponse { status, content_type, headers, body })
    }

    async fn get_client_token(&self, force_refresh: bool) -> Result<Option<SecretString>, ApiError> {
        let Some(url) = self.inner.config.client_token_url.clone() else {
            return Ok(None);
        };

        let waits_since = Instant::now();
        let mut known = self.inner.client_token.lock().await;
        if !force_refresh {
            if let Some(entry) = &known.cached {
                if Instant::now() < entry.refresh_at {
                    return Ok(Some(entry.token.clone()));
                }
            }
        }
        // Somebody waited long for nothing while this one waited too. The next one would only wait as long for the same.
        if let Some((_, why)) = known.failed.as_ref().filter(|(at, _)| *at >= waits_since) {
            return Err(why.clone());
        }
        let asked_at = Instant::now();
        let got = self.fetch_client_token(&url).await;
        match got {
            Ok(entry) => {
                let token = entry.token.clone();
                *known = ClientToken { cached: Some(entry), failed: None };
                Ok(Some(token))
            }
            Err(why) => {
                if self.inner.config.says_something(asked_at.elapsed()) {
                    known.failed = Some((Instant::now(), why.clone()));
                }
                Err(why)
            }
        }
    }

    async fn fetch_client_token(&self, url: &str) -> Result<CachedClientToken, ApiError> {
        let body = build_client_token_request(
            &self.inner.config.desktop_version,
            &self.inner.config.client_id,
            &self.inner.config.device_id,
        );
        let body = &body;
        let send = |http: reqwest::Client, on: Arc<Try<reqwest::Client>>| async move {
            let mut resp = http
                .post(url)
                .header("Content-Type", "application/x-protobuf")
                .header("Accept", "application/x-protobuf")
                .header("Accept-Encoding", "gzip, deflate")
                .body(body.clone())
                .send()
                .await
                .map_err(|e| classify_reqwest_error(e, &[]))?;
            let encoding =
                resp.headers().get("content-encoding").and_then(|v| v.to_str().ok()).map(|s| s.to_ascii_lowercase());
            let raw = self.read_body(&mut resp, &on, &[]).await?;
            Ok((resp.status().as_u16(), decompress_body(&raw, encoding.as_deref())?))
        };
        // Everybody waits for it, so all tries together may take as long as one request.
        let asked = self.inner.lines.ask(server_of(url), 2, send, || ());
        let asked = tokio::time::timeout(self.inner.config.request_timeout, asked).await;
        let (status, bytes) = asked.map_err(|_| ApiError::Network("no answer about the client token".into()))?.0?;
        if status != 200 {
            return Err(ApiError::HttpStatus { status, message: "client token request failed".into() });
        }

        let (token, refresh_at) = parse_client_token_response(&bytes)?;
        Ok(CachedClientToken { token, refresh_at })
    }

    /// The body of an answer. `on` hears about every part of it.
    async fn read_body(
        &self,
        resp: &mut reqwest::Response,
        on: &Try<reqwest::Client>,
        secrets: &[&str],
    ) -> Result<Vec<u8>, ApiError> {
        if matches!(resp.status().as_u16(), 408 | 429 | 500..=599) {
            let wait = resp.headers().get("retry-after").and_then(|v| parse_retry_after(v.to_str().ok()?));
            on.turned_away(wait.unwrap_or_default().max(self.inner.config.silence));
        }
        let shared = resp.version() == reqwest::Version::HTTP_2;
        on.heard(shared);
        let mut body = Vec::with_capacity(resp.content_length().unwrap_or(0).min(1 << 20) as usize);
        let failed = |e: reqwest::Error| ApiError::Network(redact_text(&e.without_url().to_string(), secrets));
        while let Some(part) = resp.chunk().await.map_err(failed)? {
            on.heard(shared);
            body.extend_from_slice(&part);
        }
        Ok(body)
    }

    fn jittered_backoff(&self, attempt: usize) -> Duration {
        let shift = attempt.min(10) as u32;
        let factor = 1u32.checked_shl(shift).unwrap_or(u32::MAX);
        let base_ms = self
            .inner
            .config
            .base_backoff
            .as_millis()
            .saturating_mul(u128::from(factor))
            .min(self.inner.config.max_backoff.as_millis()) as u64;
        if base_ms == 0 {
            return Duration::ZERO;
        }
        // Full jitter in [base_ms / 2, base_ms].
        let mut rnd = [0u8; 8];
        let _ = self.inner.rng.fill(&mut rnd);
        let sample = u64::from_le_bytes(rnd);
        let half = (base_ms / 2).max(1);
        let extra = sample % (base_ms - half + 1);
        Duration::from_millis(half + extra)
    }
}

struct InFlightCleanup {
    inner: Arc<LiveInner>,
    key: Option<String>,
}

impl InFlightCleanup {
    async fn remove(mut self) {
        if let Some(key) = self.key.take() {
            let mut map = self.inner.in_flight.lock().await;
            map.remove(&key);
        }
    }
}

impl Drop for InFlightCleanup {
    fn drop(&mut self) {
        if let Some(key) = self.key.take() {
            let removed = if let Ok(mut map) = self.inner.in_flight.try_lock() {
                map.remove(&key);
                true
            } else {
                false
            };
            if !removed {
                let inner = self.inner.clone();
                tokio::spawn(async move {
                    let mut map = inner.in_flight.lock().await;
                    map.remove(&key);
                });
            }
        }
    }
}

#[async_trait]
impl Transport for LiveTransport {
    async fn send(&self, request: TransportRequest) -> Result<TransportResponse, ApiError> {
        if request.coalesce {
            self.send_coalesced(request).await
        } else {
            self.execute_with_retries(request).await
        }
    }

    fn language_code(&self) -> Option<String> {
        self.primary_language_code()
    }

    fn set_language(&self, code: &str) {
        self.set_accept_language(Some(code.to_owned()));
    }
}

/// Everything up to the path.
fn server_of(url: &str) -> &str {
    let host = url.find("://").map_or(0, |at| at + 3);
    &url[..url[host..].find(['/', '?']).map_or(url.len(), |len| host + len)]
}

fn collect_secrets<'a>(bearer: Option<&'a SecretString>, client_token: Option<&'a SecretString>) -> Vec<&'a str> {
    let mut out = Vec::new();
    if let Some(b) = bearer {
        out.push(b.expose());
    }
    if let Some(c) = client_token {
        out.push(c.expose());
    }
    out
}

pub(crate) fn classify_reqwest_error(err: reqwest::Error, secrets: &[&str]) -> ApiError {
    let offline = err.is_connect() && !err.is_timeout() && is_offline_error_chain(&err);
    let msg = redact_text(&err.without_url().to_string(), secrets);
    if offline {
        ApiError::Offline(msg)
    } else {
        ApiError::Network(msg)
    }
}

fn is_offline_io_error(err: &std::io::Error) -> bool {
    use std::io::ErrorKind;
    if matches!(
        err.kind(),
        ErrorKind::NetworkUnreachable
            | ErrorKind::HostUnreachable
            | ErrorKind::NetworkDown
            | ErrorKind::AddrNotAvailable
    ) {
        return true;
    }
    // Winsock: WSAEADDRNOTAVAIL, WSAENETDOWN, WSAENETUNREACH, WSAEHOSTDOWN, WSAEHOSTUNREACH,
    // and DNS lookup errors WSAHOST_NOT_FOUND..=WSANO_DATA.
    if matches!(err.raw_os_error(), Some(10049 | 10050 | 10051 | 10064 | 10065 | 11001..=11004)) {
        return true;
    }
    let lower = err.to_string().to_ascii_lowercase();
    lower.contains("dns error")
        || lower.contains("failed to lookup address")
        || lower.contains("no such host")
        || lower.contains("temporary failure in name resolution")
}

fn is_offline_error_chain(err: &(dyn std::error::Error + 'static)) -> bool {
    let mut cur: Option<&(dyn std::error::Error + 'static)> = Some(err);
    while let Some(e) = cur {
        if let Some(io_err) = e.downcast_ref::<std::io::Error>() {
            if is_offline_io_error(io_err) {
                return true;
            }
        }
        cur = e.source();
    }
    false
}

pub(crate) fn extract_language_code(accept_language: &str) -> Option<String> {
    let first = accept_language.split([',', ';']).next()?.trim();
    if first.is_empty() {
        return None;
    }
    let primary = first.split('-').next().unwrap_or(first);
    if matches!(primary, "pt" | "zh") {
        Some(first.to_string())
    } else {
        Some(primary.to_string())
    }
}

fn decompress_body(raw: &[u8], encoding: Option<&str>) -> Result<Vec<u8>, ApiError> {
    let Some(enc) = encoding.map(str::trim) else {
        return Ok(raw.to_vec());
    };
    if enc.is_empty() || enc == "identity" || raw.is_empty() {
        return Ok(raw.to_vec());
    }
    if enc.contains("gzip") {
        let mut decoder = GzDecoder::new(raw).take(MAX_DECOMPRESSED_BYTES + 1);
        let mut out = Vec::new();
        decoder.read_to_end(&mut out).map_err(|e| ApiError::Decode(format!("gzip decompression failed: {e}")))?;
        if out.len() as u64 > MAX_DECOMPRESSED_BYTES {
            return Err(ApiError::Decode("decompressed response exceeded size limit".into()));
        }
        Ok(out)
    } else if enc.contains("deflate") {
        let mut decoder = DeflateDecoder::new(raw).take(MAX_DECOMPRESSED_BYTES + 1);
        let mut out = Vec::new();
        decoder.read_to_end(&mut out).map_err(|e| ApiError::Decode(format!("deflate decompression failed: {e}")))?;
        if out.len() as u64 > MAX_DECOMPRESSED_BYTES {
            return Err(ApiError::Decode("decompressed response exceeded size limit".into()));
        }
        Ok(out)
    } else {
        Ok(raw.to_vec())
    }
}

/// Parses HTTP `Retry-After` as delta-seconds or RFC 7231 IMF-fixdate.
pub(crate) fn parse_retry_after_header(headers: &[(String, String)]) -> Option<Duration> {
    headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("retry-after")).and_then(|(_, v)| parse_retry_after(v))
}

fn parse_retry_after(raw: &str) -> Option<Duration> {
    let raw = raw.trim();
    if let Ok(secs) = raw.parse::<u64>() {
        return Some(Duration::from_secs(secs));
    }
    parse_imf_fixdate(raw).and_then(|target_unix| {
        let now_unix = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
        Some(Duration::from_secs(target_unix.saturating_sub(now_unix)))
    })
}

/// Parses `Wed, 21 Oct 2015 07:28:00 GMT` into Unix timestamp seconds.
fn parse_imf_fixdate(input: &str) -> Option<u64> {
    let parts: Vec<&str> = input.split_whitespace().collect();
    if parts.len() != 6 || !parts[5].eq_ignore_ascii_case("GMT") {
        return None;
    }
    let day: u32 = parts[1].parse().ok()?;
    let month: u32 = match parts[2] {
        "Jan" => 1,
        "Feb" => 2,
        "Mar" => 3,
        "Apr" => 4,
        "May" => 5,
        "Jun" => 6,
        "Jul" => 7,
        "Aug" => 8,
        "Sep" => 9,
        "Oct" => 10,
        "Nov" => 11,
        "Dec" => 12,
        _ => return None,
    };
    let year: i64 = parts[3].parse().ok()?;
    let mut hms = parts[4].split(':');
    let hour: u64 = hms.next()?.parse().ok()?;
    let min: u64 = hms.next()?.parse().ok()?;
    let sec: u64 = hms.next()?.parse().ok()?;
    if day == 0 || day > 31 || hour >= 24 || min >= 60 || sec >= 60 || !(1970..=9999).contains(&year) {
        return None;
    }
    let days = days_from_civil(year, month, day)?;
    let total = (days as u64).checked_mul(86_400)?.checked_add(hour * 3600 + min * 60 + sec)?;
    Some(total)
}

/// Howard Hinnant's civil-to-days algorithm (days since 1970-01-01).
fn days_from_civil(year: i64, month: u32, day: u32) -> Option<i64> {
    let y = year - if month <= 2 { 1 } else { 0 };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400) as u64;
    let m = u64::from(month);
    let d = u64::from(day);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + (doe as i64) - 719_468;
    (days >= 0).then_some(days)
}

pub(crate) fn build_client_token_request(desktop_version: &str, client_id: &str, device_id: &str) -> Vec<u8> {
    // PlatformSpecificData.desktop_windows
    let mut win = Vec::new();
    write_varint_field(&mut win, 1, 10);
    write_varint_field(&mut win, 3, 22631);
    write_varint_field(&mut win, 4, 2);
    write_varint_field(&mut win, 6, 9);
    write_varint_field(&mut win, 7, 34404);
    write_varint_field(&mut win, 8, 34404);
    write_varint_field(&mut win, 10, 1);

    let mut platform = Vec::new();
    write_bytes_field(&mut platform, 4, &win);

    let mut connectivity = Vec::new();
    write_bytes_field(&mut connectivity, 1, &platform);
    write_string_field(&mut connectivity, 2, device_id);

    let mut client_data = Vec::new();
    write_string_field(&mut client_data, 1, desktop_version);
    write_string_field(&mut client_data, 2, client_id);
    write_bytes_field(&mut client_data, 3, &connectivity);

    let mut request = Vec::new();
    write_varint_field(&mut request, 1, 1); // REQUEST_CLIENT_DATA_REQUEST
    write_bytes_field(&mut request, 2, &client_data);
    request
}

pub(crate) fn parse_client_token_response(bytes: &[u8]) -> Result<(SecretString, Instant), ApiError> {
    let outer = decode_fields(bytes)?;
    let granted =
        first_bytes(&outer, 2).ok_or_else(|| ApiError::Decode("clienttoken response missing granted_token".into()))?;
    let fields = decode_fields(granted)?;
    let token_bytes =
        first_bytes(&fields, 1).ok_or_else(|| ApiError::Decode("clienttoken granted_token missing token".into()))?;
    let token_str = std::str::from_utf8(token_bytes)
        .map_err(|_| ApiError::Decode("clienttoken token is not valid UTF-8".into()))?;
    if token_str.is_empty() {
        return Err(ApiError::Decode("clienttoken token is empty".into()));
    }
    let refresh_after = first_varint(&fields, 3).or_else(|| first_varint(&fields, 2)).unwrap_or(7200);
    let refresh_at = Instant::now()
        .checked_add(Duration::from_secs(refresh_after.max(60)))
        .ok_or_else(|| ApiError::Decode("client token lifetime out of range".into()))?;
    Ok((SecretString::new(token_str), refresh_at))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_is_shared_when_it_took_long_and_the_pc_did_not_sleep() {
        let config = LiveConfig::default();
        let shared = [0.1, 9.9, 10., 30.1, 100., 3600.].map(|s| config.says_something(Duration::from_secs_f64(s)));
        assert_eq!(shared, [false, false, true, true, false, false]);
    }

    #[test]
    fn coalescing_distinguishes_explicit_headers_and_auth() {
        let live = LiveTransport::new(LiveConfig::default(), None).unwrap();
        let req = TransportRequest::get("https://example.invalid");
        let key = live.coalesce_key(&req);
        assert_ne!(key, live.coalesce_key(&req.clone().with_header("Spotify-App-Version", "override")));
        assert_ne!(key, live.coalesce_key(&req.with_auth(AuthMode::None)));
    }

    #[test]
    fn oversized_retry_year_is_invalid() {
        assert_eq!(parse_imf_fixdate("Wed, 21 Oct 9223372036854775807 07:28:00 GMT"), None);
    }

    #[test]
    fn client_token_lifetime_must_fit_the_clock() {
        let mut granted = Vec::new();
        write_string_field(&mut granted, 1, "fixture");
        write_varint_field(&mut granted, 3, u64::MAX);
        let mut response = Vec::new();
        write_bytes_field(&mut response, 2, &granted);
        assert!(parse_client_token_response(&response).is_err());
    }

    #[test]
    fn only_no_network_io_errors_classify_as_offline() {
        assert!(is_offline_io_error(&std::io::Error::from_raw_os_error(10051)));
        assert!(is_offline_io_error(&std::io::Error::from_raw_os_error(11001)));
        assert!(is_offline_io_error(&std::io::Error::other("failed to lookup address information")));
        assert!(!is_offline_io_error(&std::io::Error::from(std::io::ErrorKind::ConnectionRefused)));
        assert!(!is_offline_io_error(&std::io::Error::from(std::io::ErrorKind::ConnectionReset)));
        assert!(!is_offline_io_error(&std::io::Error::from(std::io::ErrorKind::TimedOut)));
    }

    #[tokio::test]
    async fn closed_connection_is_network_error_not_offline() {
        use tokio::io::AsyncWriteExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            if let Ok((mut s, _)) = listener.accept().await {
                let _ = s.shutdown().await;
            }
        });
        let cfg = LiveConfig { client_token_url: None, max_transient_retries: 0, ..Default::default() };
        let live = LiveTransport::new(cfg, None).unwrap();
        let req = TransportRequest::get(format!("http://{addr}/test"))
            .with_auth(AuthMode::None)
            .with_client_token(false)
            .with_coalesce(false);
        let err = live.send(req).await.unwrap_err();
        assert!(matches!(err, ApiError::Network(_)), "expected Network, got {err:?}");
    }
}
