//! What our player asks the service for before a song can be heard. Each request is sent once, and once more after
//! [`PAUSE`] when it failed for a reason that passes. The requests, their order and what the answers mean are in
//! `docs/spec/audio.md`, section 3.1. [`crate::LiveTransport`] is not used here: it repeats more, and a player that is
//! told to wait has to wait.

use crate::client::encode_uri_component;
use crate::error::{ApiError, SecretString};
use crate::files::{address_path, parse_addresses, AudioFile, AudioFormat, Loudness, Offer};
use crate::session::{SessionManager, DEFAULT_USER_AGENT, SPOTIFY_CLIENT_ID};
use crate::transport::live::{
    build_client_token_request, parse_client_token_response, parse_retry_after_header, DEFAULT_CLIENT_TOKEN_URL,
    DEFAULT_DESKTOP_VERSION,
};
use crate::wire::{
    decode_fields, first_bytes, first_varint, write_bytes_field, write_string_field, write_varint_field,
};
use crate::{parsers, wire::WireField};
use gravify_model::Uri;
use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, RETRY_AFTER, USER_AGENT};
use reqwest::{RequestBuilder, Response};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const FILES: u64 = 5;
const RECORDING: u64 = 10;
const CLIENT_TOKEN_AGE: Duration = Duration::from_secs(6 * 3600);
/// All songs wait for the client token, so nobody may wait for it without an end.
const PATIENCE: Duration = Duration::from_secs(30);
/// Between a request that failed for a reason that passes and the second try. As between two tries for a file.
pub const PAUSE: Duration = Duration::from_millis(300);
/// Two releases of one recording can end a little earlier or later.
const CLOSE_MS: u64 = 10_000;

/// Who has the access token.
#[async_trait::async_trait]
pub trait AccessTokens: Send + Sync + 'static {
    async fn token(&self) -> Result<SecretString, ApiError>;
    /// A newer one, as `refused` was not accepted.
    async fn replace(&self, refused: &SecretString) -> Result<SecretString, ApiError>;
}

#[async_trait::async_trait]
impl AccessTokens for SessionManager {
    async fn token(&self) -> Result<SecretString, ApiError> {
        self.access_token().await
    }

    async fn replace(&self, refused: &SecretString) -> Result<SecretString, ApiError> {
        self.refresh_after_unauthorized(refused).await
    }
}

/// Where the requests go.
#[derive(Clone, Debug)]
pub struct Servers {
    pub spclient: String,
    pub client_token: String,
}

impl Default for Servers {
    fn default() -> Self {
        Self { spclient: crate::DEFAULT_SPCLIENT_BASE.into(), client_token: DEFAULT_CLIENT_TOKEN_URL.into() }
    }
}

type ClientToken = Arc<tokio::sync::Mutex<Option<(SecretString, Instant)>>>;

/// A player that starts again, after another sign-in, goes on with the token of this device.
fn client_token_of(device_id: &str) -> ClientToken {
    static ALL: OnceLock<Mutex<HashMap<String, ClientToken>>> = OnceLock::new();
    let mut all = ALL.get_or_init(Mutex::default).lock().unwrap_or_else(|e| e.into_inner());
    all.entry(device_id.to_owned()).or_default().clone()
}

#[derive(Clone)]
pub struct SongRequests {
    http: reqwest::Client,
    /// The proxy it goes through.
    proxy: crate::proxy::Proxy,
    tokens: Arc<dyn AccessTokens>,
    servers: Servers,
    device_id: Arc<str>,
    client_token: ClientToken,
    patience: Duration,
}

impl SongRequests {
    /// Goes through the proxy that is chosen now.
    pub fn new(tokens: Arc<dyn AccessTokens>, device_id: &str, servers: Servers) -> Result<Self, ApiError> {
        let proxy = crate::proxy::chosen();
        let http = proxy.client().user_agent(DEFAULT_USER_AGENT).build();
        let http = http.map_err(|e| ApiError::Network(format!("no HTTP client: {e}")))?;
        let (device_id, client_token) = (device_id.into(), client_token_of(device_id));
        Ok(Self { http, proxy, tokens, servers, device_id, client_token, patience: PATIENCE })
    }

    /// For the files themselves, so that they come through the same proxy.
    pub fn http(&self) -> &reqwest::Client {
        &self.http
    }

    /// Makes clients like that one, each with connections of its own.
    pub fn more_http(&self) -> impl Fn() -> Option<reqwest::Client> + Send + Sync + 'static {
        let proxy = self.proxy.clone();
        move || proxy.client().user_agent(DEFAULT_USER_AGENT).build().ok()
    }

    async fn send(&self, build: impl Fn(String) -> RequestBuilder) -> Result<Vec<u8>, ApiError> {
        let once = async |token: &SecretString| {
            body(build(format!("Bearer {}", token.expose())).send().await.map_err(broken)?).await
        };
        let ask = async |token: &SecretString| {
            let began = Instant::now();
            match once(token).await {
                // Whoever waited until the time was over does not wait for the same once more.
                Err(e) if passes(&e) && began.elapsed() < self.patience => {
                    tokio::time::sleep(PAUSE).await;
                    once(token).await
                }
                end => end,
            }
        };
        let first = self.tokens.token().await?;
        match ask(&first).await {
            Err(ApiError::Unauthorized) => {}
            end => return end,
        }
        match self.tokens.replace(&first).await {
            Ok(second) if second != first => ask(&second).await,
            _ => Err(ApiError::Unauthorized),
        }
    }

    async fn json(&self, path: &str) -> Result<Value, ApiError> {
        let url = format!("{}{path}", self.servers.spclient);
        let build = |bearer| {
            let request = self.http.get(&url).header(AUTHORIZATION, bearer).header(ACCEPT, "application/json");
            let request = request.header(USER_AGENT, DEFAULT_USER_AGENT).header("App-Platform", "Win32");
            request.header("Spotify-App-Version", DEFAULT_DESKTOP_VERSION)
        };
        serde_json::from_slice(&self.send(build).await?).map_err(|e| ApiError::Decode(e.to_string()))
    }

    async fn metadata(&self, uri: &str, kind: u64) -> Result<Vec<u8>, ApiError> {
        let url = format!("{}/extended-metadata/v0/extended-metadata", self.servers.spclient);
        let (mut query, mut item, mut all) = (Vec::new(), Vec::new(), Vec::new());
        write_varint_field(&mut query, 1, kind);
        write_string_field(&mut item, 1, uri);
        write_bytes_field(&mut item, 2, &query);
        write_bytes_field(&mut all, 2, &item);
        let build = |bearer| {
            let request = self.http.post(&url).header(AUTHORIZATION, bearer);
            let request = request.header(CONTENT_TYPE, "application/protobuf").header(ACCEPT, "application/protobuf");
            request.header("App-Platform", "Win32").header(USER_AGENT, DEFAULT_USER_AGENT).body(all.clone())
        };
        self.send(build).await
    }

    /// The token of this program for the service. Asked for at most every six hours.
    pub async fn client_token(&self) -> Result<SecretString, ApiError> {
        self.client_token_but(None).await
    }

    /// A new one, unless somebody already replaced `refused`.
    pub async fn replace_client_token(&self, refused: &SecretString) -> Result<SecretString, ApiError> {
        self.client_token_but(Some(refused)).await
    }

    async fn client_token_but(&self, refused: Option<&SecretString>) -> Result<SecretString, ApiError> {
        // Whoever comes second waits here for the answer to the first.
        let mut kept = self.client_token.lock().await;
        let good = |(token, at): &&(SecretString, Instant)| at.elapsed() < CLIENT_TOKEN_AGE && Some(token) != refused;
        if let Some((token, _)) = kept.as_ref().filter(good) {
            return Ok(token.clone());
        }
        *kept = None;
        let ask = build_client_token_request(DEFAULT_DESKTOP_VERSION, SPOTIFY_CLIENT_ID, &self.device_id);
        let build = |bearer| {
            let request = self.http.post(&self.servers.client_token).header(AUTHORIZATION, bearer);
            let request = request.header(CONTENT_TYPE, "application/x-protobuf");
            let request = request.header(ACCEPT, "application/x-protobuf").header(USER_AGENT, DEFAULT_USER_AGENT);
            request.timeout(self.patience).body(ask.clone())
        };
        let (token, _) = parse_client_token_response(&self.send(build).await?)?;
        *kept = Some((token.clone(), Instant::now()));
        Ok(token)
    }

    /// The files of a song or an episode, and how loud it is. Without files the list is empty.
    pub async fn files(&self, uri: &str) -> Result<Offer, ApiError> {
        let mut offer = parse_files(&self.metadata(uri, FILES).await?)?;
        offer.uri = Uri::from_api(uri).unwrap_or_default();
        Ok(offer)
    }

    pub async fn addresses(&self, file: &AudioFile) -> Result<Vec<String>, ApiError> {
        Ok(parse_addresses(&self.json(&address_path(file)).await?)?.urls)
    }

    /// The release that plays in the place of this song, if it is another one.
    pub async fn stand_in(&self, uri: &str) -> Result<Option<String>, ApiError> {
        if !uri.starts_with("spotify:track:") {
            return Ok(None);
        }
        let uri_part = encode_uri_component(uri);
        let path = format!("/track-playback/v1/media/{uri_part}?manifestFileFormat=file_ids_mp3");
        let Some(other) = playing_release(&self.json(&path).await?, uri)? else { return Ok(None) };
        Ok(self.same_recording(uri, &other).await?.then_some(other))
    }

    pub async fn same_recording(&self, a: &str, b: &str) -> Result<bool, ApiError> {
        let (a, b) = tokio::join!(self.metadata(a, RECORDING), self.metadata(b, RECORDING));
        Ok(same(&recording(&a?)?, &recording(&b?)?))
    }

    /// The other releases that the service names for a song.
    pub async fn other_releases(&self, uri: &str) -> Result<Vec<String>, ApiError> {
        parse_releases(&self.metadata(uri, RECORDING).await?)
    }

    /// Asks for another access token when everything was refused.
    pub async fn renew_access(&self) -> bool {
        match self.tokens.token().await {
            Ok(token) => self.tokens.replace(&token).await.is_ok(),
            Err(_) => false,
        }
    }
}

/// Reads the value of a `Retry-After` header: seconds, or the time when to come back.
pub fn retry_after(value: &str) -> Option<Duration> {
    parse_retry_after_header(&[("retry-after".into(), value.into())])
}

/// Whether the same request may work a moment later: the connection broke, or the server has a trouble of its own.
fn passes(e: &ApiError) -> bool {
    match e {
        ApiError::Network(_) => true,
        ApiError::HttpStatus { status, .. } => status_passes(*status),
        _ => false,
    }
}

/// The same for the number of an answer.
pub fn status_passes(status: u16) -> bool {
    matches!(status, 408 | 500 | 502 | 503 | 504)
}

fn broken(e: reqwest::Error) -> ApiError {
    ApiError::Network(e.without_url().to_string())
}

async fn body(answer: Response) -> Result<Vec<u8>, ApiError> {
    let status = answer.status();
    let rest = answer.headers().get(RETRY_AFTER).and_then(|v| v.to_str().ok()).and_then(retry_after);
    let bytes = answer.bytes().await;
    // A refusal is one, also when the connection broke behind it.
    match status.as_u16() {
        200..300 => Ok(bytes.map_err(broken)?.into()),
        401 => Err(ApiError::Unauthorized),
        403 => Err(ApiError::Forbidden { message: "request denied".into() }),
        429 => Err(ApiError::RateLimited { retry_after: rest }),
        status => Err(ApiError::HttpStatus { status, message: "request failed".into() }),
    }
}

/// The value for the one item and the one kind that were asked for.
fn value(answer: &[u8]) -> Result<&[u8], ApiError> {
    [2, 3, 3, 2].into_iter().try_fold(answer, |bytes, number| {
        let found = first_bytes(&decode_fields(bytes)?, number);
        found.ok_or_else(|| ApiError::Decode("the service sent nothing about the item".into()))
    })
}

fn parts<'a>(fields: &[WireField<'a>], number: u32) -> impl Iterator<Item = &'a [u8]> {
    let wanted = move |f: &&WireField<'a>| f.number == number && f.wire_type == 2;
    fields.iter().filter(wanted).map(|f| f.bytes).collect::<Vec<_>>().into_iter()
}

/// Without a number for the loudness there is none. A missing peak is 0.
fn loudness(bytes: &[u8]) -> Option<Loudness> {
    let (mut loud, mut peak) = (None, 0.0);
    for field in decode_fields(bytes).ok()?.iter().rev() {
        // Only the numbers have four bytes.
        match (field.number, <[u8; 4]>::try_from(field.bytes)) {
            (1, Ok(four)) if field.wire_type == 5 => loud = Some(f32::from_le_bytes(four)),
            (2, Ok(four)) if field.wire_type == 5 => peak = f32::from_le_bytes(four),
            _ => {}
        }
    }
    Some(Loudness { loudness_db: loud?, true_peak_db: peak })
}

fn parse_files(answer: &[u8]) -> Result<Offer, ApiError> {
    let fields = decode_fields(value(answer)?)?;
    let mut offer = Offer::default();
    for entry in parts(&fields, 1) {
        let Some(file) = first_bytes(&decode_fields(entry)?, 1) else { continue };
        let file = decode_fields(file)?;
        let Some(id) = first_bytes(&file, 1) else { continue };
        let format = AudioFormat::from_number(first_varint(&file, 2).unwrap_or(0) as u32);
        offer.files.push(AudioFile { id: hex::encode(id), format });
    }
    let level = |n| first_bytes(&fields, n).and_then(loudness);
    (offer.track_loudness, offer.album_loudness) = (level(2), level(3));
    Ok(offer)
}

fn parse_releases(answer: &[u8]) -> Result<Vec<String>, ApiError> {
    let mut found = Vec::new();
    for release in parts(&decode_fields(value(answer)?)?, 13) {
        let id = first_bytes(&decode_fields(release)?, 1).and_then(|id| parsers::hex_gid_to_base62(&hex::encode(id)));
        found.extend(id.map(|id| format!("spotify:track:{id}")));
    }
    Ok(found)
}

/// What tells whether two releases are the same recording. All text in small letters.
#[derive(Debug, Default)]
struct Recording {
    title: String,
    /// The title without "(Remastered)" or "- Live".
    name: String,
    artists: Vec<String>,
    isrc: Option<String>,
    ms: u64,
}

fn recording(answer: &[u8]) -> Result<Recording, ApiError> {
    let small = |bytes: &[u8]| String::from_utf8_lossy(bytes).trim().to_lowercase();
    let mut found = Recording::default();
    for field in decode_fields(value(answer)?)? {
        let within = || decode_fields(field.bytes).unwrap_or_default();
        match (field.number, field.wire_type) {
            (2, 2) => found.title = small(field.bytes),
            (4, 2) => found.artists.extend(first_bytes(&within(), 2).map(small)),
            // A signed number of protobuf, and lengths are never below zero.
            (7, 0) => found.ms = field.varint / 2,
            (10, 2) if found.isrc.is_none() && first_bytes(&within(), 1) == Some(b"isrc") => {
                found.isrc = first_bytes(&within(), 2).map(small);
            }
            _ => {}
        }
    }
    if found.title.is_empty() {
        return Err(ApiError::Decode("a song without a title".into()));
    }
    let cut = |name, mark| str::split(name, mark).next().unwrap_or_default();
    found.name = [" - ", " (", " ["].into_iter().fold(&*found.title, cut).trim().to_owned();
    Ok(found)
}

fn same(a: &Recording, b: &Recording) -> bool {
    if a.isrc.as_ref().is_some_and(|code| b.isrc.as_ref() == Some(code)) {
        return true;
    }
    if a.name != b.name || !a.artists.iter().any(|name| b.artists.contains(name)) {
        return false;
    }
    // What is added to the name may stand for another version, unless it is as long. A video has a length of its own.
    a.title == b.title || a.ms.abs_diff(b.ms) <= CLOSE_MS || [a, b].iter().any(|r| r.title.contains("video"))
}

/// Which of the releases in the answer plays, if it is not the one that was asked for.
fn playing_release(answer: &Value, uri: &str) -> Result<Option<String>, ApiError> {
    let unclear = || ApiError::Decode("the service did not say which release plays".into());
    let Some(Value::Object(media)) = answer.get("media") else { return Err(unclear()) };
    let (mut clips, mut offered) = (HashSet::new(), Vec::new());
    for (key, entry) in media {
        clips.extend(entry["video_version_uri"].as_str());
        let about = match entry.get("item") {
            Some(item) => item,
            None => entry,
        };
        if about.as_object().is_none_or(|fields| fields.is_empty()) {
            return Err(unclear());
        }
        let address = match about["metadata"]["uri"].as_str() {
            None | Some("") => key,
            Some(address) => address,
        };
        // The smallest number plays: a song before what may be one, and the wanted one before others of its kind.
        let place = match about["track_type"].as_str() {
            Some("VIDEO") => continue,
            Some("AUDIO") => 1,
            _ => 3,
        };
        offered.push((place - i32::from(address == uri), key.as_str(), address));
    }
    offered.retain(|(_, key, address)| !clips.contains(key) && !clips.contains(address));
    let plays = offered.iter().min_by_key(|offer| offer.0).map(|offer| offer.2);
    Ok(plays.filter(|address| *address != uri).map(str::to_owned))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn wrap(value: &[u8]) -> Vec<u8> {
        [2, 3, 3, 2].into_iter().rev().fold(value.to_vec(), |inner, number| {
            let mut out = Vec::new();
            write_bytes_field(&mut out, number, &inner);
            out
        })
    }

    fn song(title: &str, artist: &str, isrc: &str, ms: u64) -> Recording {
        let texts = |texts: &[(u32, &str)]| {
            texts.iter().fold(Vec::new(), |mut out, (number, text)| {
                write_string_field(&mut out, *number, text);
                out
            })
        };
        let mut about = texts(&[(2, title)]);
        write_bytes_field(&mut about, 4, &texts(&[(2, artist)]));
        write_varint_field(&mut about, 7, ms * 2);
        write_bytes_field(&mut about, 10, &texts(&[(1, "isrc"), (2, isrc)]));
        recording(&wrap(&about)).unwrap()
    }

    #[test]
    fn only_the_same_recording_plays_for_another() {
        let asked = song("River", "Mara", "X1", 200_000);
        assert!(same(&asked, &song("Fluss", "Other", "x1", 1)), "the same ISRC");
        assert!(same(&asked, &song("River (Remaster)", " MARA ", "X2", 209_000)));
        assert!(same(&asked, &song("River [Video]", "Mara", "X2", 300_000)));
        assert!(same(&asked, &song("River", "Mara", "X2", 300_000)));
        assert!(!same(&asked, &song("River - Live", "Mara", "X2", 300_000)));
        assert!(!same(&asked, &song("Lake", "Mara", "X2", 200_000)));
        assert!(!same(&asked, &song("River", "Other", "X2", 200_000)));
        assert!(recording(&wrap(&[])).is_err() && recording(b"").is_err());
    }

    struct Always;

    #[async_trait::async_trait]
    impl AccessTokens for Always {
        async fn token(&self) -> Result<SecretString, ApiError> {
            Ok("one".into())
        }

        async fn replace(&self, _: &SecretString) -> Result<SecretString, ApiError> {
            Err(ApiError::SessionRevoked)
        }
    }

    /// The first song and all after it need this token, so a server that says nothing must not hold them up for good.
    #[tokio::test]
    async fn a_client_token_that_never_comes_does_not_block_the_next_song() {
        let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        crate::proxy::choose(crate::proxy::Proxy { kind: crate::proxy::ProxyKind::Direct, ..Default::default() });
        let client_token = format!("http://{}/", silent.local_addr().unwrap());
        let servers = Servers { client_token, ..Servers::default() };
        let mut requests = SongRequests::new(Arc::new(Always), "nobody", servers).unwrap();
        requests.patience = Duration::from_millis(100);
        let both = async { tokio::join!(requests.client_token(), requests.client_token()) };
        let (first, second) = tokio::time::timeout(Duration::from_secs(20), both).await.expect("it waits for ever");
        for end in [first, second] {
            let why = end.unwrap_err();
            assert!(matches!(why, ApiError::Network(_)) && !why.to_string().contains("127.0.0.1"), "{why}");
        }
    }

    /// Answers with these numbers, one after the other, and 0 is a connection that ends. With 1000 more it ends within
    /// the answer. Tells what came of a request and how many were sent.
    async fn answered(numbers: &'static [u16]) -> (Result<Vec<u8>, ApiError>, usize) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let door = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", door.local_addr().unwrap());
        let count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let asked = count.clone();
        tokio::spawn(async move {
            loop {
                let (mut line, _) = door.accept().await.unwrap();
                let mut head = Vec::new();
                while !head.ends_with(b"\r\n\r\n") {
                    head.push(line.read_u8().await.unwrap());
                }
                let n = asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let number = numbers.get(n).copied().unwrap_or(200);
                if number != 0 {
                    let (number, length) = if number > 1000 { (number - 1000, 9) } else { (number, 2) };
                    let head = format!("HTTP/1.1 {number} X\r\ncontent-length: {length}\r\nretry-after: 7\r\n");
                    let answer = head + "connection: close\r\n\r\nok";
                    line.write_all(answer.as_bytes()).await.unwrap();
                }
            }
        });
        crate::proxy::choose(crate::proxy::Proxy { kind: crate::proxy::ProxyKind::Direct, ..Default::default() });
        let requests = SongRequests::new(Arc::new(Always), "nobody else", Servers::default()).unwrap();
        let end = requests.send(|_| requests.http.get(&url)).await;
        (end, count.load(std::sync::atomic::Ordering::SeqCst))
    }

    #[tokio::test]
    async fn a_failure_that_passes_gets_a_second_try_and_no_third() {
        for first in [&[0][..], &[408], &[500], &[502], &[503], &[504]] {
            let began = Instant::now();
            let (end, asked) = answered(first).await;
            assert_eq!((end.unwrap(), asked), (b"ok".to_vec(), 2), "{first:?}");
            assert!(began.elapsed() >= PAUSE);
        }
        for both in [&[0, 0][..], &[503, 500]] {
            let (end, asked) = answered(both).await;
            assert!(end.is_err() && asked == 2, "{both:?}: {asked}");
        }
        for last in [&[400][..], &[401], &[403], &[404], &[429]] {
            let (end, asked) = answered(last).await;
            assert!(end.is_err() && asked == 1, "{last:?}: {asked}");
        }
        for cut in [&[1401][..], &[1403], &[1404], &[1429]] {
            let (end, asked) = answered(cut).await;
            assert!(end.is_err() && asked == 1, "{cut:?}, and the connection broke: {asked}");
        }
        let (end, _) = answered(&[1429]).await;
        assert!(matches!(end, Err(ApiError::RateLimited { retry_after: Some(rest) }) if rest.as_secs() == 7));
        assert_eq!(answered(&[1200]).await.1, 2);
    }

    #[test]
    fn the_release_that_plays() {
        let of = |v: Value| playing_release(&json!({ "media": v }), "a").map_err(|_| ());
        let song = |at: &str| json!({"item": {"track_type": "AUDIO", "metadata": {"uri": at}}});
        let video = |at: &str| json!({"item": {"track_type": "VIDEO", "metadata": {"uri": at}}});
        assert_eq!(of(json!({})), Ok(None));
        assert_eq!(of(json!({"x": song("b"), "y": song("a")})), Ok(None), "it is there itself");
        assert_eq!(of(json!({"a": song("b")})), Ok(Some("b".into())));
        assert_eq!(of(json!({"b": {"track_type": "AUDIO"}})), Ok(Some("b".into())), "an entry without an item");
        assert_eq!(of(json!({"a": video("a")})), Ok(None));
        assert_eq!(of(json!({"1": {"x": 1}, "2": song("c")})), Ok(Some("c".into())), "one that is surely a song");
        assert_eq!(of(json!({"1": {"x": 1}, "a": {"x": 1}})), Ok(None));
        let clip = json!({"1": {"x": 1, "metadata": {"uri": "v"}}, "2": {"x": 1, "video_version_uri": "v"}});
        assert_eq!(of(clip), Ok(Some("2".into())));
        for broken in [json!({"a": null}), json!({"a": {}}), json!({"a": {"item": {}}}), json!(null)] {
            assert!(of(broken.clone()).is_err(), "{broken}");
        }
    }

    #[test]
    fn files_and_what_is_wrong_with_them() {
        let (mut file, mut entry, mut level, mut list) = (vec![], vec![], vec![], vec![]);
        write_bytes_field(&mut file, 1, &[0xab; 20]);
        write_bytes_field(&mut entry, 1, &file);
        level.extend([1 << 3 | 5]);
        level.extend((-7.5f32).to_le_bytes());
        write_bytes_field(&mut list, 1, &entry);
        write_bytes_field(&mut list, 1, &[]);
        write_bytes_field(&mut list, 3, &level);
        write_bytes_field(&mut list, 2, &[]);
        let offer = parse_files(&wrap(&list)).unwrap();
        assert_eq!(offer.files, [AudioFile { id: "ab".repeat(20), format: AudioFormat::OggVorbis96 }]);
        assert_eq!(offer.track_loudness, None, "no number is not a loudness of 0");
        assert_eq!(offer.album_loudness, Some(Loudness { loudness_db: -7.5, true_peak_db: 0.0 }));
        assert!(parse_files(&wrap(&[])).unwrap().files.is_empty());
        assert!(parse_files(&[]).is_err() && parse_files(&[0x12, 9]).is_err());
    }

    #[test]
    fn other_releases_have_an_id_of_16_bytes() {
        let (mut good, mut short, mut track) = (vec![], vec![], vec![]);
        write_bytes_field(&mut good, 1, &[0; 16]);
        write_bytes_field(&mut short, 1, &[1, 2]);
        write_bytes_field(&mut track, 13, &short);
        write_bytes_field(&mut track, 13, &good);
        assert_eq!(parse_releases(&wrap(&track)).unwrap(), [format!("spotify:track:{}", "0".repeat(22))]);
    }
}
