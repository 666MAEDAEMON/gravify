use crate::auth::AuthSession;
use crate::error::SpotifyError;
use gravify_audio::download::{download, Failure, Http};
use reqwest::header::{ACCEPT, ACCEPT_ENCODING, AUTHORIZATION, RETRY_AFTER, USER_AGENT};
use reqwest::Method;
use serde_json::Value;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const SPOTIFY_DESKTOP_VERSION: &str = "1.3.14.3042";
const SPOTIFY_USER_AGENT: &str = "Spotify/1.3.14.3042";

/// Thin authenticated HTTP client for Spotify spclient audio requests.
#[derive(Clone)]
pub struct ApiClient {
    http: reqwest::Client,
    files: Http,
    token: String,
    session: Option<AuthSession>,
    /// Answers that said no or asked for a pause, also those that nobody was told of.
    refusals: Arc<AtomicUsize>,
}

impl ApiClient {
    pub fn new(token: &str) -> Self {
        Self::with(token.to_string(), None)
    }

    fn with(token: String, session: Option<AuthSession>) -> Self {
        let proxy = crate::proxy::current();
        let build = move || proxy.client_builder().user_agent(SPOTIFY_USER_AGENT).build();
        let http = build().expect("build reqwest client");
        // Requests and files share connections until one of them falls silent.
        let files = Http::new(http.clone(), move || build().ok());
        Self { http, files, token, session, refusals: Default::default() }
    }

    pub fn from_session(session: &AuthSession) -> Self {
        Self::with(String::new(), Some(session.clone()))
    }

    async fn bearer(&self) -> Result<String, SpotifyError> {
        if let Some(session) = &self.session {
            return session.token().await;
        }
        if self.token.is_empty() {
            return Err(SpotifyError::MissingToken);
        }
        Ok(self.token.clone())
    }

    /// How often a server answered with 403 or 429 so far.
    pub fn refusals(&self) -> usize {
        self.refusals.load(Ordering::Relaxed)
    }

    fn note(&self, status: u16) {
        if matches!(status, 403 | 429) {
            self.refusals.fetch_add(1, Ordering::Relaxed);
        }
    }

    async fn send_auth<F>(&self, build: F) -> Result<reqwest::Response, SpotifyError>
    where
        F: Fn(&str) -> reqwest::RequestBuilder,
    {
        let resp = self.send_with_token(build).await?;
        self.note(resp.status().as_u16());
        Ok(resp)
    }

    async fn send_with_token<F>(&self, build: F) -> Result<reqwest::Response, SpotifyError>
    where
        F: Fn(&str) -> reqwest::RequestBuilder,
    {
        let token = self.bearer().await?;
        let resp = build(&token).send().await?;
        if resp.status().as_u16() == 401 {
            if let Some(session) = &self.session {
                if let Ok(new_token) = session.refresh_after_unauthorized(&token).await {
                    if new_token != token {
                        return Ok(build(&new_token).send().await?);
                    }
                }
            }
        }
        Ok(resp)
    }

    /// Forces a fresh access token from the backing session. Used when a
    /// PlayPlay license call returns 403 for every format.
    pub async fn force_refresh(&self) -> bool {
        match &self.session {
            Some(session) => session.refresh().await.is_ok(),
            None => false,
        }
    }

    pub async fn get_json(&self, url: &str) -> Result<Value, SpotifyError> {
        let resp = self
            .send_auth(|token| {
                self.http
                    .get(url)
                    .header(AUTHORIZATION, format!("Bearer {token}"))
                    .header(ACCEPT, "application/json")
                    .header(USER_AGENT, SPOTIFY_USER_AGENT)
                    .header("App-Platform", "Win32")
                    .header("Spotify-App-Version", SPOTIFY_DESKTOP_VERSION)
            })
            .await?;
        decode_json(resp).await
    }

    /// Authenticated POST with raw bytes and caller-provided headers.
    pub async fn post_bytes_with_headers(
        &self,
        url: &str,
        body: Vec<u8>,
        headers: &[(&str, &str)],
    ) -> Result<Vec<u8>, SpotifyError> {
        let has_ua = headers
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("user-agent"));
        let body = std::sync::Arc::new(body);
        let resp = self
            .send_auth(|token| {
                let mut req = self
                    .http
                    .request(Method::POST, url)
                    .header(AUTHORIZATION, format!("Bearer {token}"));
                req = with_headers(req, headers);
                if !has_ua {
                    req = req.header(USER_AGENT, SPOTIFY_USER_AGENT);
                }
                req.body((*body).clone())
            })
            .await?;
        decode_bytes(resp).await
    }

    /// A public file from its first byte to its last, also over a connection that breaks or falls silent.
    pub async fn download<T: std::future::Future<Output = bool>>(
        &self,
        urls: &[String],
        give: impl FnMut(Vec<u8>) -> T,
    ) -> Result<(), SpotifyError> {
        let began = std::time::Instant::now();
        let done = download(&self.files, urls, give).await.map_err(|e| match e {
            Failure::Busy(until) => {
                self.note(429);
                SpotifyError::RateLimited {
                    retry_after: until.and_then(|s| parse_retry_after(&s, SystemTime::now())),
                    body: "the server of the file wants a rest".into(),
                }
            }
            Failure::Status(status) => {
                self.note(status);
                SpotifyError::Status { status, body: String::new() }
            }
            Failure::WrongPart => SpotifyError::Status {
                status: 206,
                body: "server returned the wrong byte range".into(),
            },
            Failure::Broken(why) => SpotifyError::Io(std::io::Error::other(why)),
            Failure::NoAddress => SpotifyError::Status { status: 404, body: "no CDN URL worked".into() },
        });
        let end = done.as_ref().map_or_else(|e| e.to_string(), |()| "is complete".into());
        gravify_log::note!("loading", "the file: {end}, after {} ms", began.elapsed().as_millis());
        done
    }
}

fn with_headers(
    mut request: reqwest::RequestBuilder,
    headers: &[(&str, &str)],
) -> reqwest::RequestBuilder {
    let range = headers
        .iter()
        .any(|(key, _)| key.eq_ignore_ascii_case("range"));
    for &(key, value) in headers {
        if !range || !key.eq_ignore_ascii_case("accept-encoding") {
            request = request.header(key, value);
        }
    }
    if range {
        request.header(ACCEPT_ENCODING, "identity")
    } else {
        request
    }
}

/// Parses an HTTP `Retry-After` header value (delay-seconds or IMF-fixdate).
fn parse_retry_after(value: &str, now: SystemTime) -> Option<Duration> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(secs) = trimmed.parse::<u64>() {
        return Some(Duration::from_secs(secs));
    }
    let target = parse_http_date(trimmed)?;
    Some(target.duration_since(now).unwrap_or(Duration::ZERO))
}

pub(crate) fn retry_after_header(headers: &reqwest::header::HeaderMap) -> Option<Duration> {
    headers
        .get(RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| parse_retry_after(s, SystemTime::now()))
}

fn parse_http_date(value: &str) -> Option<SystemTime> {
    let parts: Vec<&str> = value.split_whitespace().collect();
    if parts.len() != 6 || !parts[5].eq_ignore_ascii_case("GMT") {
        return None;
    }
    let day: i64 = parts[1].parse().ok()?;
    let month: i64 = match parts[2] {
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
    if !(1970..=9999).contains(&year) {
        return None;
    }
    let max_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 {
                29
            } else {
                28
            }
        }
        _ => return None,
    };
    if !(1..=max_day).contains(&day) {
        return None;
    }
    let mut hms = parts[4].split(':');
    let hour: u64 = hms.next()?.parse().ok()?;
    let min: u64 = hms.next()?.parse().ok()?;
    let sec: u64 = hms.next()?.parse().ok()?;
    if hms.next().is_some() || hour > 23 || min > 59 || sec > 60 {
        return None;
    }
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let days = u64::try_from(days).ok()?;
    let secs = days
        .checked_mul(86_400)?
        .checked_add(hour * 3600 + min * 60 + sec.min(59))?;
    Some(UNIX_EPOCH + Duration::from_secs(secs))
}

async fn decode_json(resp: reqwest::Response) -> Result<Value, SpotifyError> {
    let bytes = decode_bytes(resp).await?;
    Ok(serde_json::from_slice(&bytes)?)
}

async fn decode_bytes(resp: reqwest::Response) -> Result<Vec<u8>, SpotifyError> {
    let status = resp.status().as_u16();
    let retry_after = (status == 429)
        .then(|| retry_after_header(resp.headers()))
        .flatten();
    let bytes = resp.bytes().await;
    if !(200..300).contains(&status) {
        // A refusal is one, also when the connection broke behind it.
        // What the server says beside the number can name the account, and errors are shown and written down.
        let body = String::new();
        if status == 429 {
            return Err(SpotifyError::RateLimited { retry_after, body });
        }
        return Err(SpotifyError::Status { status, body });
    }
    Ok(bytes?.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    fn serve_once(head: &'static str, body: Vec<u8>) -> (String, std::thread::JoinHandle<String>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut buf = [0; 4096];
            let n = s.read(&mut buf).unwrap();
            let reply = format!(
                "HTTP/1.1 200 OK\r\n{head}content-length: {}\r\nconnection: close\r\n\r\n",
                body.len()
            );
            s.write_all(reply.as_bytes()).unwrap();
            s.write_all(&body).unwrap();
            String::from_utf8_lossy(&buf[..n]).to_lowercase()
        });
        (url, server)
    }

    fn serve_status(
        status_line: &'static str,
        head: &'static str,
        body: Vec<u8>,
    ) -> (String, std::thread::JoinHandle<String>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut buf = [0; 4096];
            let n = s.read(&mut buf).unwrap();
            let reply = format!(
                "HTTP/1.1 {status_line}\r\n{head}content-length: {}\r\nconnection: close\r\n\r\n",
                body.len()
            );
            s.write_all(reply.as_bytes()).unwrap();
            s.write_all(&body).unwrap();
            // Closed with something unread, Windows takes the answer back.
            let _ = s.shutdown(std::net::Shutdown::Write);
            let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
            let _ = s.read_to_end(&mut Vec::new());
            String::from_utf8_lossy(&buf[..n]).to_lowercase()
        });
        (url, server)
    }

    async fn whole(url: &str) -> Result<Vec<u8>, SpotifyError> {
        let mut got = Vec::new();
        let give = |part: Vec<u8>| {
            got.extend(part);
            async { true }
        };
        ApiClient::new("t").download(&[url.to_owned()], give).await?;
        Ok(got)
    }

    #[tokio::test]
    async fn answers_from_spotify_come_compressed() {
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        gz.write_all(br#"{"data":"compressed"}"#).unwrap();
        let (url, server) = serve_once(
            "content-encoding: gzip\r\ncontent-type: application/json\r\n",
            gz.finish().unwrap(),
        );
        let v = ApiClient::new("t").get_json(&url).await.unwrap();
        assert_eq!(v["data"], "compressed");
        assert!(server.join().unwrap().contains("accept-encoding: gzip\r\n"));
    }

    #[tokio::test]
    async fn audio_is_downloaded_as_it_is_stored() {
        let (url, server) = serve_once("", b"ogg".to_vec());
        assert_eq!(whole(&url).await.unwrap(), b"ogg");
        assert!(server.join().unwrap().contains("accept-encoding: identity\r\n"));
    }

    #[tokio::test]
    async fn static_token_cannot_authorize_a_duplicate_request() {
        let session = AuthSession::from_access_token("test-only".into(), None);
        assert!(!ApiClient::from_session(&session).force_refresh().await);
    }

    #[tokio::test]
    async fn range_overrides_conflicting_encodings() {
        let api = ApiClient::new("test");
        let headers = &[("range", "bytes=0-"), ("accept-Encoding", "gzip")];
        let (url, server) = serve_once("", vec![]);
        api.post_bytes_with_headers(&url, vec![], headers)
            .await
            .unwrap();
        let req = server.join().unwrap();
        assert!(req.contains("accept-encoding: identity\r\n"));
        assert_eq!(req.matches("accept-encoding:").count(), 1);
    }

    #[tokio::test]
    async fn a_part_from_another_place_is_an_error() {
        let head = "content-range: bytes 2-5/6\r\n";
        let (url, _server) = serve_status("206 Partial Content", head, vec![0; 4]);
        // Nobody answers the tries after it.
        assert!(whole(&url).await.is_err());
    }

    #[tokio::test]
    async fn rate_limited_response_preserves_retry_after_header() {
        let (url, _server) = serve_status(
            "429 Too Many Requests",
            "retry-after: 17\r\n",
            b"slow down".to_vec(),
        );
        let err = ApiClient::new("t")
            .post_bytes_with_headers(&url, b"x".to_vec(), &[])
            .await
            .unwrap_err();
        assert_eq!(err.status_code(), Some(429));
        assert_eq!(err.retry_after(), Some(Duration::from_secs(17)));

        let (url, _server) = serve_status(
            "429 Too Many Requests",
            "retry-after: 9\r\n",
            b"busy".to_vec(),
        );
        let err = whole(&url).await.unwrap_err();
        assert_eq!(err.status_code(), Some(429));
        assert_eq!(err.retry_after(), Some(Duration::from_secs(9)));
    }

    /// The connection breaks within the answer. That is no trouble of the connection for which one asks again.
    #[tokio::test]
    async fn a_refusal_that_is_cut_off_is_still_one_and_is_counted() {
        let api = ApiClient::new("t");
        for (n, status) in ["403 Forbidden", "429 Too Many Requests", "503 Unavailable"].into_iter().enumerate() {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}/", listener.local_addr().unwrap());
            std::thread::spawn(move || {
                let (mut s, _) = listener.accept().unwrap();
                let _ = s.read(&mut [0; 4096]).unwrap();
                write!(s, "HTTP/1.1 {status}\r\nretry-after: 17\r\ncontent-length: 9\r\n\r\nno").unwrap();
            });
            let err = api.post_bytes_with_headers(&url, b"x".to_vec(), &[]).await.unwrap_err();
            assert_eq!(err.status_code().unwrap().to_string(), status[..3]);
            assert_eq!(err.retry_after(), (n == 1).then_some(Duration::from_secs(17)));
            assert_eq!(api.clone().refusals(), (n + 1).min(2));
        }
    }

    #[tokio::test]
    async fn an_error_does_not_repeat_what_the_server_said() {
        for (line, said) in [("403 Forbidden", "http status 403"), ("429 Too Many Requests", "http status 429")] {
            let (url, _server) = serve_status(line, "", br#"{"error":"somebody may not hear Some Song"}"#.to_vec());
            let err = ApiClient::new("t").get_json(&url).await.unwrap_err();
            assert_eq!(err.to_string(), said);
            assert!(!format!("{err:?}").contains("somebody"), "{err:?}");
        }
    }

    #[test]
    fn invalid_retry_year_is_ignored() {
        assert_eq!(
            parse_retry_after("Wed, 21 Oct 9223372036854775807 07:28:00 GMT", UNIX_EPOCH),
            None
        );
    }

    #[test]
    fn retry_after_parses_seconds_and_http_dates() {
        let now = UNIX_EPOCH + Duration::from_secs(1_445_412_400);
        assert_eq!(parse_retry_after("0", now), Some(Duration::ZERO));
        assert_eq!(parse_retry_after(" 42 ", now), Some(Duration::from_secs(42)));
        assert_eq!(
            parse_retry_after("Wed, 21 Oct 2015 07:28:00 GMT", now),
            Some(Duration::from_secs(80))
        );
        assert_eq!(
            parse_retry_after("Wed, 21 Oct 2015 07:20:00 GMT", now),
            Some(Duration::ZERO)
        );
        assert_eq!(parse_retry_after("not-a-date", now), None);
        assert_eq!(parse_retry_after("", now), None);
    }
}
