//! Network fetch trait, DNS pinning, and URL/IP/redirect validation.
//!
//! `gravify-ext` never opens sockets or HTTP connections itself. Instead, the host
//! application provides an [`HttpFetcher`] implementation.
//!
//! # What the type system enforces vs. what [`HttpFetcher`] must still guarantee
//!
//! Enforced structurally by `gravify-ext` types before and after [`HttpFetcher::fetch`]:
//! - [`ValidatedUrl`] (private constructor) guarantees `https://`, port 443, no userinfo,
//!   no IP literal, no local/Spotify hostname, and explicit manifest permission.
//! - [`SafeFetcher`] resolves DNS **once** per hop via [`DnsResolver`], rejects the hop if
//!   **any** resolved address fails [`is_forbidden_ip`], and hands only non-empty
//!   [`VerifiedSocketAddr`] targets (`request.pinned_addrs()`) to [`HttpFetcher::fetch`].
//! - [`HttpResponse::peer_ip`] is a non-optional [`VerifiedIp`], and [`SafeFetcher`] checks
//!   that it matches one of `request.pinned_addrs()` and that `final_url` (if set) matches
//!   `request.url()`.
//! - Redirects are followed hop-by-hop inside [`SafeFetcher`] under one total wall-clock
//!   deadline, stripping `Authorization` cross-host and body headers when downgrading to `GET`.
//!
//! Must still be guaranteed by the [`HttpFetcher`] implementation in the host application:
//! 1. **Connect only to `request.pinned_addrs()`** without re-resolving DNS, using
//!    `request.host()` for TLS SNI and certificate hostname verification.
//! 2. **Disable automatic redirects** and return raw `3xx` responses with their `Location` header.
//! 3. **Disable ambient/environment HTTP proxies** and never attach Spotify tokens, cookies,
//!    or proxy credentials (an ambient proxy would bypass `pinned_addrs` and could reach LAN/loopback).
//! 4. **Enforce `request.timeout()`, `request.is_cancelled()`, and `request.max_response_bytes()`**
//!    while streaming the response body (never buffer unbounded bytes before checking size).
//! 5. **Keep standard TLS certificate verification enabled.**

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use url::{Host, Url};

/// Maximum number of HTTP redirects followed by [`SafeFetcher`].
pub const MAX_REDIRECTS: usize = 5;

/// Default maximum request body size accepted from an extension (1 MiB).
pub const DEFAULT_MAX_REQUEST_BODY_BYTES: usize = 1024 * 1024;

/// Default maximum response body size accepted for an extension fetch (2 MiB).
pub const DEFAULT_MAX_RESPONSE_BODY_BYTES: usize = 2 * 1024 * 1024;

/// Default total timeout across an entire fetch (including redirects).
pub const DEFAULT_FETCH_TIMEOUT: Duration = Duration::from_secs(10);

/// Maximum number of custom headers an extension may send on one request.
pub const MAX_REQUEST_HEADERS: usize = 32;

/// Maximum combined byte length of all request header names and values.
pub const MAX_REQUEST_HEADERS_BYTES: usize = 8 * 1024;

/// Spotify-owned domain suffixes that extensions are NEVER allowed to fetch.
const FORBIDDEN_SPOTIFY_DOMAINS: &[&str] = &[
    "spotify.com",
    "scdn.co",
    "pscdn.co",
    "spotifycdn.com",
    "spotifycdn.net",
    "spotilocal.com",
    "spotify.net",
    "spoti.fi",
    "spotify.app.link",
    "byspotify.com",
    "tospotify.com",
];

/// Local / internal / reserved host suffixes that extensions are NEVER allowed to fetch.
const FORBIDDEN_LOCAL_SUFFIXES: &[&str] = &[
    "localhost",
    "local",
    "localdomain",
    "internal",
    "home.arpa",
    "lan",
    "intranet",
    "corp",
    "invalid",
    "test",
];

/// HTTP headers that an extension is never allowed to set directly.
const FORBIDDEN_REQUEST_HEADERS: &[&str] = &[
    "host",
    "cookie",
    "proxy-authorization",
    "connection",
    "transfer-encoding",
    "content-length",
    "upgrade",
    "te",
    "origin",
    "referer",
    "keep-alive",
    "trailer",
    "expect",
    "http2-settings",
    "dnt",
    "via",
    "forwarded",
];

/// HTTP header prefixes that an extension is never allowed to set.
const FORBIDDEN_REQUEST_HEADER_PREFIXES: &[&str] = &["proxy-", "sec-", "x-forwarded-"];

/// Supported HTTP methods for `gravify.net.fetch`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum HttpMethod {
    Get,
    Post,
    Put,
    Patch,
    Delete,
    Head,
}

impl HttpMethod {
    /// Parses an HTTP method string (case-insensitive).
    pub fn parse(raw: &str) -> Result<Self, NetError> {
        match raw.trim().to_ascii_uppercase().as_str() {
            "GET" => Ok(Self::Get),
            "POST" => Ok(Self::Post),
            "PUT" => Ok(Self::Put),
            "PATCH" => Ok(Self::Patch),
            "DELETE" => Ok(Self::Delete),
            "HEAD" => Ok(Self::Head),
            other => Err(NetError::UnsupportedMethod(other.to_owned())),
        }
    }
}

/// Sealed IP address proven to be publicly routable (passes `!is_forbidden_ip`).
///
/// Can only be constructed via [`VerifiedIp::new`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct VerifiedIp(IpAddr);

impl VerifiedIp {
    /// Validates `ip` against [`is_forbidden_ip`] and wraps it if publicly routable.
    pub fn new(ip: IpAddr) -> Result<Self, NetError> {
        if is_forbidden_ip(ip) {
            Err(NetError::ForbiddenIp(ip))
        } else {
            Ok(Self(ip))
        }
    }

    /// Returns the underlying verified [`IpAddr`].
    pub fn addr(self) -> IpAddr {
        self.0
    }
}

/// Sealed HTTPS socket address (always port 443 on a [`VerifiedIp`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct VerifiedSocketAddr(SocketAddr);

impl VerifiedSocketAddr {
    /// Constructs a verified HTTPS socket address on standard port 443.
    pub fn https(ip: VerifiedIp) -> Self {
        Self(SocketAddr::new(ip.addr(), 443))
    }

    /// Returns the underlying [`SocketAddr`] (always port 443).
    pub fn addr(self) -> SocketAddr {
        self.0
    }

    /// Returns the verified IP component.
    pub fn ip(self) -> VerifiedIp {
        VerifiedIp(self.0.ip())
    }
}

/// Cooperative cancellation token passed to [`HttpFetcher::fetch`].
#[derive(Debug, Clone, Default)]
pub struct FetchCancelToken {
    flag: Arc<AtomicBool>,
}

impl FetchCancelToken {
    /// Creates an active (non-cancelled) token.
    pub fn new() -> Self {
        Self::default()
    }

    /// Wraps an existing cancellation flag.
    pub fn from_flag(flag: Arc<AtomicBool>) -> Self {
        Self { flag }
    }

    /// Marks the fetch as cancelled.
    pub fn cancel(&self) {
        self.flag.store(true, Ordering::Release);
    }

    /// Returns `true` if the host has cancelled this fetch (e.g. extension disabled/reloaded).
    pub fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::Acquire)
    }
}

/// Validated HTTPS URL ready for transport execution.
///
/// Fields are private so instances can only be obtained via [`validate_fetch_url`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedUrl {
    url: Url,
    host: String,
}

impl ValidatedUrl {
    /// Returns the parsed HTTPS [`Url`].
    pub fn url(&self) -> &Url {
        &self.url
    }

    /// Returns the canonical URL string.
    pub fn as_str(&self) -> &str {
        self.url.as_str()
    }

    /// Returns the validated lowercase ASCII hostname.
    pub fn host(&self) -> &str {
        &self.host
    }
}

/// Outbound validated and DNS-pinned HTTP request handed to an [`HttpFetcher`] implementation.
///
/// Can only be constructed by [`SafeFetcher`], guaranteeing URL validation, header sanitization,
/// and DNS-pinned public IP addresses.
#[derive(Debug, Clone)]
pub struct HttpRequest {
    method: HttpMethod,
    url: ValidatedUrl,
    pinned_addrs: Vec<VerifiedSocketAddr>,
    headers: BTreeMap<String, String>,
    body: Option<Vec<u8>>,
    timeout: Duration,
    max_response_bytes: usize,
    cancel: FetchCancelToken,
}

impl HttpRequest {
    pub fn method(&self) -> HttpMethod {
        self.method
    }

    pub fn url(&self) -> &ValidatedUrl {
        &self.url
    }

    pub fn url_str(&self) -> &str {
        self.url.as_str()
    }

    pub fn host(&self) -> &str {
        self.url.host()
    }

    /// Non-empty list of DNS-resolved, IP-validated HTTPS socket addresses (`port 443`).
    ///
    /// [`HttpFetcher`] implementations MUST connect exclusively to one of these addresses
    /// without performing a second DNS lookup.
    pub fn pinned_addrs(&self) -> &[VerifiedSocketAddr] {
        &self.pinned_addrs
    }

    pub fn headers(&self) -> &BTreeMap<String, String> {
        &self.headers
    }

    pub fn body(&self) -> Option<&[u8]> {
        self.body.as_deref()
    }

    /// Remaining wall-clock timeout budget for this hop.
    pub fn timeout(&self) -> Duration {
        self.timeout
    }

    pub fn max_response_bytes(&self) -> usize {
        self.max_response_bytes
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }

    pub fn cancel_token(&self) -> &FetchCancelToken {
        &self.cancel
    }
}

/// Response returned by an [`HttpFetcher`] implementation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: BTreeMap<String, String>,
    pub body: Vec<u8>,
    /// Required remote IP address the transport actually connected to.
    ///
    /// Wrapped in [`VerifiedIp`] so a forbidden IP cannot be represented, and checked by
    /// [`SafeFetcher`] against `request.pinned_addrs()`.
    pub peer_ip: VerifiedIp,
    /// Optional final URL observed by the transport. If present, [`SafeFetcher`] verifies
    /// it matches the requested URL (rejecting silent redirects inside the HTTP client).
    pub final_url: Option<String>,
}

/// Validation and policy errors for extension network access.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum NetError {
    #[error("network host cannot be empty")]
    EmptyHost,

    #[error("network host '{0}' is invalid; use a lowercase DNS hostname like 'api.example.com' (no scheme, path, port, wildcard, or IP address)")]
    InvalidHost(String),

    #[error("IP address literals are not allowed in net.fetch: '{0}'")]
    IpLiteralNotAllowed(String),

    #[error("loopback or local host '{0}' is forbidden")]
    ForbiddenLocalHost(String),

    #[error("Spotify host '{0}' is forbidden for extensions")]
    ForbiddenSpotifyHost(String),

    #[error("invalid URL '{url}': {reason}")]
    InvalidUrl { url: String, reason: String },

    #[error("only https:// URLs are allowed (got scheme '{0}')")]
    HttpsRequired(String),

    #[error("URLs with embedded credentials are not allowed")]
    CredentialsInUrl,

    #[error("only standard HTTPS port 443 is allowed (got port {0})")]
    NonStandardPort(u16),

    #[error("host '{host}' is not granted by manifest permissions (add 'net.fetch:{host}')")]
    HostNotAllowed { host: String },

    #[error("connection to forbidden IP address {0} was refused")]
    ForbiddenIp(IpAddr),

    #[error("transport connected to unpinned peer IP {0}")]
    UnpinnedPeerIp(IpAddr),

    #[error("transport followed an unexpected redirect from '{expected}' to '{actual}'")]
    UnexpectedRedirect { expected: String, actual: String },

    #[error("unsupported HTTP method '{0}'")]
    UnsupportedMethod(String),

    #[error("request header '{0}' is not allowed")]
    ForbiddenHeader(String),

    #[error("too many request headers (maximum {max})")]
    TooManyHeaders { max: usize },

    #[error("request headers exceed maximum total size of {max_bytes} bytes")]
    HeadersTooLarge { max_bytes: usize },

    #[error("request body exceeds maximum size of {max_bytes} bytes")]
    RequestBodyTooLarge { max_bytes: usize },

    #[error("response body exceeds maximum size of {max_bytes} bytes")]
    ResponseBodyTooLarge { max_bytes: usize },

    #[error("too many redirects (maximum {max})")]
    TooManyRedirects { max: usize },

    #[error("redirect response {status} had invalid Location header '{location}'")]
    InvalidRedirectLocation { status: u16, location: String },

    #[error("request timed out")]
    Timeout,

    #[error("request cancelled")]
    Cancelled,

    #[error("fetch failed: {0}")]
    Transport(String),
}

/// Error returned by an [`HttpFetcher`] or [`DnsResolver`] implementation.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum HttpFetchError {
    #[error("network fetching is disabled by the host")]
    Unavailable,

    #[error("request timed out")]
    Timeout,

    #[error("response body exceeded limit")]
    ResponseTooLarge,

    #[error("blocked by transport policy: {0}")]
    Blocked(String),

    #[error("transport error: {0}")]
    Transport(String),
}

/// DNS resolver used by [`SafeFetcher`] to resolve and pin addresses once per hop.
pub trait DnsResolver: Send + Sync + 'static {
    /// Resolves `host` to candidate IP addresses.
    fn resolve(&self, host: &str) -> Result<Vec<IpAddr>, HttpFetchError>;
}

/// Default [`DnsResolver`] backed by `std::net::ToSocketAddrs`.
#[derive(Debug, Default)]
pub struct SystemDnsResolver;

impl DnsResolver for SystemDnsResolver {
    fn resolve(&self, host: &str) -> Result<Vec<IpAddr>, HttpFetchError> {
        let addrs = (host, 443)
            .to_socket_addrs()
            .map_err(|e| HttpFetchError::Transport(format!("DNS resolution failed: {e}")))?;
        Ok(addrs.map(|sa| sa.ip()).collect())
    }
}

/// Deterministic in-memory [`DnsResolver`] for offline tests (zero live network).
#[derive(Debug, Default, Clone)]
pub struct StaticDnsResolver {
    records: BTreeMap<String, Vec<IpAddr>>,
}

impl StaticDnsResolver {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_host(mut self, host: impl Into<String>, ips: Vec<IpAddr>) -> Self {
        self.records
            .insert(host.into().to_ascii_lowercase(), ips);
        self
    }
}

impl DnsResolver for StaticDnsResolver {
    fn resolve(&self, host: &str) -> Result<Vec<IpAddr>, HttpFetchError> {
        self.records
            .get(&host.to_ascii_lowercase())
            .cloned()
            .ok_or_else(|| HttpFetchError::Transport(format!("no static DNS record for '{host}'")))
    }
}

/// Application-supplied HTTPS transport used by extensions with `net.fetch:<host>`.
///
/// See the module-level documentation for type-enforced and transport-enforced invariants.
pub trait HttpFetcher: Send + Sync + 'static {
    /// Executes a single HTTPS request without following redirects automatically.
    fn fetch(&self, request: &HttpRequest) -> Result<HttpResponse, HttpFetchError>;

    /// Returns `true` if this fetcher is disabled (lets [`SafeFetcher`] short-circuit
    /// before performing DNS resolution).
    fn is_disabled(&self) -> bool {
        false
    }
}

/// Default [`HttpFetcher`] used when the host application does not supply one.
#[derive(Debug, Default)]
pub struct DisabledFetcher;

impl HttpFetcher for DisabledFetcher {
    fn fetch(&self, _request: &HttpRequest) -> Result<HttpResponse, HttpFetchError> {
        Err(HttpFetchError::Unavailable)
    }

    fn is_disabled(&self) -> bool {
        true
    }
}

/// Validates a host declared in `net.fetch:<host>` and returns its canonical lowercase ASCII form.
pub fn validate_declared_host(raw: &str) -> Result<String, NetError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(NetError::EmptyHost);
    }
    if !trimmed.is_ascii() {
        return Err(NetError::InvalidHost(trimmed.to_owned()));
    }
    if trimmed.contains("://")
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains('?')
        || trimmed.contains('#')
        || trimmed.contains('@')
        || trimmed.contains(':')
        || trimmed.contains('*')
        || trimmed.contains(char::is_whitespace)
    {
        // Check if it looks like an IPv6 literal like `[::1]` or `::1`.
        let stripped = trimmed.trim_start_matches('[').trim_end_matches(']');
        if stripped.parse::<IpAddr>().is_ok() {
            return Err(NetError::IpLiteralNotAllowed(trimmed.to_owned()));
        }
        return Err(NetError::InvalidHost(trimmed.to_owned()));
    }

    if trimmed.parse::<IpAddr>().is_ok() {
        return Err(NetError::IpLiteralNotAllowed(trimmed.to_owned()));
    }

    // Parse through WHATWG URL parser to catch obfuscated IPv4 literals
    // (decimal `2130706433`, hex `0x7f.0x00.0x00.0x01`, octal `0177.0.0.1`, short `127.1`).
    let probe = Url::parse(&format!("https://{trimmed}/"))
        .map_err(|_| NetError::InvalidHost(trimmed.to_owned()))?;
    let canonical = match probe.host() {
        Some(Host::Domain(d)) => d.to_ascii_lowercase(),
        Some(Host::Ipv4(_)) | Some(Host::Ipv6(_)) => {
            return Err(NetError::IpLiteralNotAllowed(trimmed.to_owned()));
        }
        None => return Err(NetError::EmptyHost),
    };

    if canonical.len() > 253 || canonical.starts_with('.') || canonical.ends_with('.') {
        return Err(NetError::InvalidHost(trimmed.to_owned()));
    }

    let labels: Vec<&str> = canonical.split('.').collect();
    // Reject single-label hostnames (e.g. `localhost`, `router`, `intranet`).
    if labels.len() < 2 {
        if canonical == "localhost" {
            return Err(NetError::ForbiddenLocalHost(canonical));
        }
        return Err(NetError::InvalidHost(trimmed.to_owned()));
    }

    for label in &labels {
        if label.is_empty() || label.len() > 63 {
            return Err(NetError::InvalidHost(trimmed.to_owned()));
        }
        if label.starts_with('-') || label.ends_with('-') {
            return Err(NetError::InvalidHost(trimmed.to_owned()));
        }
        if !label
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return Err(NetError::InvalidHost(trimmed.to_owned()));
        }
    }

    // Numeric-only or 0x-prefixed TLD can be an obfuscated IPv4 form.
    if labels.last().is_some_and(|tld| {
        tld.bytes().all(|b| b.is_ascii_digit())
            || tld
                .strip_prefix("0x")
                .is_some_and(|hex| !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit()))
    }) {
        return Err(NetError::IpLiteralNotAllowed(trimmed.to_owned()));
    }

    if is_forbidden_local_host(&canonical) {
        return Err(NetError::ForbiddenLocalHost(canonical));
    }
    if is_spotify_host(&canonical) {
        return Err(NetError::ForbiddenSpotifyHost(canonical));
    }

    Ok(canonical)
}

/// Returns `true` if `host` (lowercase) is a Spotify-owned domain.
pub fn is_spotify_host(host: &str) -> bool {
    let lower = host.trim_end_matches('.').to_ascii_lowercase();
    FORBIDDEN_SPOTIFY_DOMAINS
        .iter()
        .any(|d| lower == *d || lower.ends_with(&format!(".{d}")))
}

/// Returns `true` if `host` (lowercase) is loopback or a local/private DNS suffix.
pub fn is_forbidden_local_host(host: &str) -> bool {
    let lower = host.trim_end_matches('.').to_ascii_lowercase();
    FORBIDDEN_LOCAL_SUFFIXES
        .iter()
        .any(|s| lower == *s || lower.ends_with(&format!(".{s}")))
}

/// Returns `true` if `ip` is loopback, private, link-local, CGNAT, ULA, 6to4, Teredo,
/// unspecified, multicast, documentation, or otherwise non-publicly-routable.
pub fn is_forbidden_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_forbidden_ipv4(v4),
        IpAddr::V6(v6) => is_forbidden_ipv6(v6),
    }
}

fn is_forbidden_ipv4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _d] = ip.octets();
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_documentation()
        || ip.is_unspecified()
        || ip.is_multicast()
        // 0.0.0.0/8 ("this host on this network")
        || a == 0
        // 100.64.0.0/10 (RFC 6598 CGNAT / shared address space)
        || (a == 100 && (64..=127).contains(&b))
        // 192.0.0.0/24 (IETF protocol assignments)
        || (a == 192 && b == 0 && c == 0)
        // 192.88.99.0/24 (deprecated 6to4 relay anycast, RFC 7526)
        || (a == 192 && b == 88 && c == 99)
        // 198.18.0.0/15 (benchmarking)
        || (a == 198 && (b == 18 || b == 19))
        // 240.0.0.0/4 (reserved)
        || a >= 240
}

fn is_forbidden_ipv6(ip: Ipv6Addr) -> bool {
    if ip.is_loopback() || ip.is_unspecified() || ip.is_multicast() {
        return true;
    }

    // Check IPv4-mapped (::ffff:0:0/96).
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_forbidden_ipv4(v4);
    }

    let segs = ip.segments();

    // Always reject deprecated IPv4-compatible ::/96 addresses.
    if segs[0..6] == [0, 0, 0, 0, 0, 0] {
        return true;
    }

    // NAT64 well-known prefix 64:ff9b::/96 and local-use 64:ff9b:1::/48.
    if segs[0] == 0x0064 && segs[1] == 0xff9b {
        if segs[2] == 0 && segs[3] == 0 && segs[4] == 0 && segs[5] == 0 {
            let v4 = Ipv4Addr::new(
                (segs[6] >> 8) as u8,
                (segs[6] & 0xff) as u8,
                (segs[7] >> 8) as u8,
                (segs[7] & 0xff) as u8,
            );
            return is_forbidden_ipv4(v4);
        }
        return true;
    }

    // Discard-only 100::/64.
    if segs[0] == 0x0100 && segs[1] == 0 && segs[2] == 0 && segs[3] == 0 {
        return true;
    }

    // Teredo (2001:0000::/32), Benchmarking (2001:0002::/48), ORCHID/ORCHIDv2 (2001:0010::/28, 2001:0020::/28),
    // Documentation (2001:db8::/32).
    if segs[0] == 0x2001
        && (segs[1] == 0x0000
            || (segs[1] == 0x0002 && segs[2] == 0x0000)
            || (segs[1] & 0xfff0) == 0x0010
            || (segs[1] & 0xfff0) == 0x0020
            || segs[1] == 0x0db8)
    {
        return true;
    }

    // 6to4 (2002::/16) — embeds arbitrary IPv4 addresses (classic SSRF vector).
    if segs[0] == 0x2002 {
        return true;
    }

    // Documentation (3fff::/20, RFC 9637).
    if segs[0] == 0x3fff && (segs[1] & 0xf000) == 0x0000 {
        return true;
    }

    // SRv6 SIDs (5f00::/16, RFC 9602).
    if segs[0] == 0x5f00 {
        return true;
    }

    // Unique Local Addresses fc00::/7.
    if (segs[0] & 0xfe00) == 0xfc00 {
        return true;
    }

    // Link-local fe80::/10 and deprecated site-local fec0::/10.
    if (segs[0] & 0xffc0) == 0xfe80 || (segs[0] & 0xffc0) == 0xfec0 {
        return true;
    }

    // Only global unicast 2000::/3 is publicly routable.
    (segs[0] & 0xe000) != 0x2000
}

/// Validates a URL (initial request or redirect target) against HTTPS-only,
/// non-Spotify, non-private/loopback, and `allowed_hosts` rules.
pub fn validate_fetch_url(url_str: &str, allowed_hosts: &[String]) -> Result<ValidatedUrl, NetError> {
    let url = Url::parse(url_str).map_err(|e| NetError::InvalidUrl {
        url: url_str.to_owned(),
        reason: e.to_string(),
    })?;

    if url.scheme() != "https" {
        return Err(NetError::HttpsRequired(url.scheme().to_owned()));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(NetError::CredentialsInUrl);
    }
    if let Some(port) = url.port() {
        if port != 443 {
            return Err(NetError::NonStandardPort(port));
        }
    }

    let domain = match url.host() {
        Some(Host::Domain(d)) => d,
        Some(Host::Ipv4(ip)) => return Err(NetError::IpLiteralNotAllowed(ip.to_string())),
        Some(Host::Ipv6(ip)) => return Err(NetError::IpLiteralNotAllowed(ip.to_string())),
        None => return Err(NetError::EmptyHost),
    };

    let host = validate_declared_host(domain)?;
    if !allowed_hosts
        .iter()
        .any(|allowed| allowed.eq_ignore_ascii_case(&host))
    {
        return Err(NetError::HostNotAllowed { host });
    }

    Ok(ValidatedUrl { url, host })
}

/// Validates and normalizes request headers supplied by an extension.
pub fn validate_request_headers(
    headers: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, NetError> {
    if headers.len() > MAX_REQUEST_HEADERS {
        return Err(NetError::TooManyHeaders {
            max: MAX_REQUEST_HEADERS,
        });
    }

    let mut clean = BTreeMap::new();
    let mut total_bytes = 0usize;
    for (k, v) in headers {
        let lower = k.trim().to_ascii_lowercase();
        if lower.is_empty()
            || lower.bytes().any(|b| b <= 0x20 || b >= 0x7f || b == b':')
            || v.bytes().any(|b| b == b'\r' || b == b'\n' || b == 0)
        {
            return Err(NetError::ForbiddenHeader(k.clone()));
        }
        if FORBIDDEN_REQUEST_HEADERS.contains(&lower.as_str())
            || FORBIDDEN_REQUEST_HEADER_PREFIXES
                .iter()
                .any(|prefix| lower.starts_with(prefix))
        {
            return Err(NetError::ForbiddenHeader(k.clone()));
        }
        total_bytes = total_bytes.saturating_add(lower.len()).saturating_add(v.len());
        if total_bytes > MAX_REQUEST_HEADERS_BYTES {
            return Err(NetError::HeadersTooLarge {
                max_bytes: MAX_REQUEST_HEADERS_BYTES,
            });
        }
        clean.insert(lower, v.clone());
    }
    Ok(clean)
}

/// Wrapper around an [`HttpFetcher`] that enforces URL, host, DNS-pinning, IP, size,
/// total-timeout, cancellation, and redirect rules.
#[derive(Clone)]
pub struct SafeFetcher {
    inner: Arc<dyn HttpFetcher>,
    resolver: Arc<dyn DnsResolver>,
    max_request_bytes: usize,
    max_response_bytes: usize,
    timeout: Duration,
}

impl SafeFetcher {
    /// Creates a new `SafeFetcher` with default limits and [`SystemDnsResolver`].
    pub fn new(inner: Arc<dyn HttpFetcher>) -> Self {
        Self {
            inner,
            resolver: Arc::new(SystemDnsResolver),
            max_request_bytes: DEFAULT_MAX_REQUEST_BODY_BYTES,
            max_response_bytes: DEFAULT_MAX_RESPONSE_BODY_BYTES,
            timeout: DEFAULT_FETCH_TIMEOUT,
        }
    }

    /// Overrides the [`DnsResolver`] (useful for deterministic offline tests).
    pub fn with_dns_resolver(mut self, resolver: Arc<dyn DnsResolver>) -> Self {
        self.resolver = resolver;
        self
    }

    /// Overrides the total timeout across all hops.
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Overrides the maximum request and response body sizes.
    pub fn with_body_limits(mut self, max_request_bytes: usize, max_response_bytes: usize) -> Self {
        self.max_request_bytes = max_request_bytes;
        self.max_response_bytes = max_response_bytes;
        self
    }

    /// Executes a validated, DNS-pinned HTTPS fetch with no external cancellation token.
    pub fn execute(
        &self,
        method: HttpMethod,
        url_str: &str,
        headers: BTreeMap<String, String>,
        body: Option<Vec<u8>>,
        allowed_hosts: &[String],
    ) -> Result<HttpResponse, NetError> {
        self.execute_with_cancel(
            method,
            url_str,
            headers,
            body,
            allowed_hosts,
            FetchCancelToken::new(),
        )
    }

    /// Executes a validated, DNS-pinned HTTPS fetch, checking every redirect hop against
    /// `allowed_hosts`, pinning verified public IPs, and enforcing one total timeout and
    /// cooperative cancellation across all hops.
    pub fn execute_with_cancel(
        &self,
        method: HttpMethod,
        url_str: &str,
        headers: BTreeMap<String, String>,
        body: Option<Vec<u8>>,
        allowed_hosts: &[String],
        cancel: FetchCancelToken,
    ) -> Result<HttpResponse, NetError> {
        if let Some(ref bytes) = body {
            if bytes.len() > self.max_request_bytes {
                return Err(NetError::RequestBodyTooLarge {
                    max_bytes: self.max_request_bytes,
                });
            }
        }

        let mut current = validate_fetch_url(url_str, allowed_hosts)?;
        let mut current_method = method;
        let mut current_headers = validate_request_headers(&headers)?;
        let mut current_body = body;

        if self.inner.is_disabled() {
            return Err(NetError::Transport(HttpFetchError::Unavailable.to_string()));
        }

        let deadline = Instant::now() + self.timeout;

        for redirect_count in 0..=MAX_REDIRECTS {
            if cancel.is_cancelled() {
                return Err(NetError::Cancelled);
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(NetError::Timeout);
            }

            // Resolve DNS once per hop and validate EVERY returned IP before connecting.
            let pinned_addrs = self.resolve_and_pin(current.host())?;

            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(NetError::Timeout);
            }
            let req = HttpRequest {
                method: current_method,
                url: current.clone(),
                pinned_addrs: pinned_addrs.clone(),
                headers: current_headers.clone(),
                body: current_body.clone(),
                timeout: remaining,
                max_response_bytes: self.max_response_bytes,
                cancel: cancel.clone(),
            };

            let resp = self.inner.fetch(&req).map_err(|e| match e {
                HttpFetchError::Timeout => NetError::Timeout,
                HttpFetchError::ResponseTooLarge => NetError::ResponseBodyTooLarge {
                    max_bytes: self.max_response_bytes,
                },
                other => NetError::Transport(other.to_string()),
            })?;

            if cancel.is_cancelled() {
                return Err(NetError::Cancelled);
            }

            // Verify the transport actually connected to one of the DNS-pinned addresses.
            if !pinned_addrs.iter().any(|pinned| pinned.ip() == resp.peer_ip) {
                return Err(NetError::UnpinnedPeerIp(resp.peer_ip.addr()));
            }

            // Verify the transport did not silently follow a redirect internally.
            if let Some(ref final_url) = resp.final_url {
                let parsed_final = validate_fetch_url(final_url, allowed_hosts)?;
                if parsed_final.url() != current.url() {
                    return Err(NetError::UnexpectedRedirect {
                        expected: current.as_str().to_owned(),
                        actual: parsed_final.as_str().to_owned(),
                    });
                }
            }

            if resp.body.len() > self.max_response_bytes {
                return Err(NetError::ResponseBodyTooLarge {
                    max_bytes: self.max_response_bytes,
                });
            }

            if is_redirect_status(resp.status) {
                if let Some(location) = find_header_case_insensitive(&resp.headers, "location") {
                    if redirect_count >= MAX_REDIRECTS {
                        return Err(NetError::TooManyRedirects { max: MAX_REDIRECTS });
                    }
                    if Instant::now() >= deadline {
                        return Err(NetError::Timeout);
                    }
                    let next_url = current.url().join(location).map_err(|_| {
                        NetError::InvalidRedirectLocation {
                            status: resp.status,
                            location: location.to_owned(),
                        }
                    })?;
                    let validated_next = validate_fetch_url(next_url.as_str(), allowed_hosts)?;
                    if validated_next.host() != current.host() {
                        current_headers.remove("authorization");
                    }
                    let should_switch_to_get = (resp.status == 303
                        && current_method != HttpMethod::Head)
                        || ((resp.status == 301 || resp.status == 302)
                            && current_method == HttpMethod::Post);
                    if should_switch_to_get {
                        current_method = HttpMethod::Get;
                        current_body = None;
                        current_headers.remove("content-type");
                        current_headers.remove("content-encoding");
                        current_headers.remove("content-language");
                        current_headers.remove("content-location");
                    }
                    current = validated_next;
                    continue;
                }
            }

            return Ok(resp);
        }

        Err(NetError::TooManyRedirects { max: MAX_REDIRECTS })
    }

    fn resolve_and_pin(&self, host: &str) -> Result<Vec<VerifiedSocketAddr>, NetError> {
        let ips = self
            .resolver
            .resolve(host)
            .map_err(|e| NetError::Transport(e.to_string()))?;
        if ips.is_empty() {
            return Err(NetError::Transport(format!(
                "DNS resolution returned no addresses for '{host}'"
            )));
        }
        let mut pinned = Vec::with_capacity(ips.len());
        for ip in ips {
            // Reject the ENTIRE hop if any resolved IP is forbidden (prevents dual-record bypass).
            let verified = VerifiedIp::new(ip)?;
            let sock = VerifiedSocketAddr::https(verified);
            if !pinned.contains(&sock) {
                pinned.push(sock);
            }
        }
        Ok(pinned)
    }
}

fn is_redirect_status(status: u16) -> bool {
    matches!(status, 301 | 302 | 303 | 307 | 308)
}

fn find_header_case_insensitive<'a>(
    headers: &'a BTreeMap<String, String>,
    name: &str,
) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}
