use crate::cache::AudioCache;
use crate::client::{ApiClient, SPOTIFY_DESKTOP_VERSION as DESKTOP_VERSION};
use crate::error::SpotifyError;
use crate::loudness::SongLoudness;
use crate::playplay::{PlayPlayEngine, PLAYPLAY_TOKEN, PLAYPLAY_VERSION};
use crate::proto::{
    field_bytes, field_string, field_varint, first_bytes, first_varint, parse_fields,
};
use rustify_audio::GrowingAudio;
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const CLIENT_ID: &str = "65b708073fc0480ea92a077233ca87bd";
const PLAYPLAY_APP_VERSION: &str = "130800620";
const PLAYPLAY_USER_AGENT: &str = "Spotify/130800620 Linux/0 (PC desktop)";
const SPCLIENT_BASE: &str = "https://spclient.wg.spotify.com";
const PATH_STORAGE_RESOLVE_AUDIO: &str = "/storage-resolve/v2/files/audio/";
const PATH_EXTENDED_METADATA_V0: &str = "/extended-metadata/v0/extended-metadata";
const PATH_TRACK_PLAYBACK_MEDIA: &str = "/track-playback/v1/media/";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum AudioQuality {
    #[default]
    Auto = 0,
    Lossless = 1,
    High = 2,
    Normal = 3,
    Low = 4,
    VeryHigh = 5,
}

impl AudioQuality {
    /// In the order Spotify's quality menus show them.
    pub const ALL: [Self; 6] = [
        Self::Auto,
        Self::Low,
        Self::Normal,
        Self::High,
        Self::VeryHigh,
        Self::Lossless,
    ];

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|q| *q == self).unwrap_or(0)
    }

    pub fn from_index(i: usize) -> Self {
        Self::ALL.get(i).copied().unwrap_or(Self::Auto)
    }

    pub fn cache_tag(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Lossless => "lossless",
            Self::VeryHigh => "very_high",
            Self::High => "high",
            Self::Normal => "normal",
            Self::Low => "low",
        }
    }

    /// What a connection that is too slow for this asks for instead.
    pub fn lower(self) -> Self {
        match self {
            Self::Lossless => Self::VeryHigh,
            Self::Auto | Self::VeryHigh => Self::High,
            Self::High | Self::Normal | Self::Low => Self::Normal,
        }
    }

    /// Audio file format ranks: 22 = FLAC 24-bit, 16 = FLAC, 2 = Ogg 320,
    /// 1 = Ogg 160, 0 = Ogg 96. Lower ranks are preferred, and every tier can
    /// fall back to a supported format below it.
    pub fn rank(self, format: u32) -> Option<u8> {
        match self {
            Self::Auto | Self::VeryHigh => match format {
                2 => Some(0),
                1 => Some(1),
                0 => Some(2),
                _ => None,
            },
            Self::Lossless => match format {
                22 => Some(0),
                16 => Some(1),
                2 => Some(2),
                1 => Some(3),
                0 => Some(4),
                _ => None,
            },
            Self::High => match format {
                1 => Some(0),
                0 => Some(1),
                2 => Some(2),
                _ => None,
            },
            Self::Normal | Self::Low => match format {
                0 => Some(0),
                1 => Some(1),
                2 => Some(2),
                _ => None,
            },
        }
    }
}

static AUDIO_QUALITY: AtomicU8 = AtomicU8::new(0);
/// How many steps below that songs are asked for, because the connection is slow.
static SLOWER: AtomicU8 = AtomicU8::new(0);

/// What the listener chose.
pub fn chosen_quality() -> AudioQuality {
    AudioQuality::from_index(AUDIO_QUALITY.load(Ordering::Relaxed) as usize)
}

/// What songs are asked for in at the moment.
pub fn audio_quality() -> AudioQuality {
    (0..SLOWER.load(Ordering::Relaxed)).fold(chosen_quality(), |q, _| q.lower())
}

/// Asks for songs so many steps below what was chosen.
pub fn ask_for_less(steps: u8) {
    SLOWER.store(steps, Ordering::Relaxed);
}

pub fn set_audio_quality(quality: AudioQuality) {
    let next = quality.index() as u8;
    let previous = AUDIO_QUALITY.swap(next, Ordering::Relaxed);
    if previous != next {
        if let Ok(mut cache) = shared_memory_cache().lock() {
            cache.clear();
        }
    }
}

#[derive(Debug, Clone)]
pub struct AudioFileEntry {
    pub file_id: String,
    pub format: u32,
}

struct MemoryAudio {
    uri: String,
    format: u32,
    bytes: u64,
    audio: Arc<GrowingAudio>,
}

#[derive(Clone)]
pub struct SpClient {
    api: ApiClient,
    device_id: String,
}

const MEMORY_CACHE_ENTRIES: usize = 3;
const MEMORY_CACHE_MAX_BYTES: u64 = 12 * 1024 * 1024;

fn shared_client_token() -> &'static Mutex<Option<(String, Instant)>> {
    static CACHE: OnceLock<Mutex<Option<(String, Instant)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

fn shared_format_access() -> &'static Mutex<FormatAccess> {
    static CACHE: OnceLock<Mutex<FormatAccess>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(FormatAccess::default()))
}

fn format_store() -> &'static Mutex<Option<PathBuf>> {
    static STORE: OnceLock<Mutex<Option<PathBuf>>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(None))
}

pub fn reset_format_access() {
    if let Ok(mut access) = shared_format_access().lock() {
        *access = FormatAccess::default();
    }
    if let Ok(mut path) = format_store().lock() {
        *path = None;
    }
}

fn account_key(account: &str) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in account.trim().to_lowercase().bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Restores which formats the account could play last time.
pub fn restore_format_access(dir: &Path, account: &str) {
    reset_format_access();
    if account.trim().is_empty() {
        return;
    }
    let path = dir.join(format!("format-access-{:016x}.json", account_key(account)));
    let now = unix_seconds();
    if let Ok(bytes) = std::fs::read(&path) {
        if let Ok(saved) = serde_json::from_slice::<Value>(&bytes) {
            if let Ok(mut access) = shared_format_access().lock() {
                if let Some(granted) = saved.get("granted").and_then(Value::as_array) {
                    access.granted = granted
                        .iter()
                        .filter_map(|v| u32::try_from(v.as_u64()?).ok())
                        .filter(|f| *f <= 32)
                        .collect();
                }
                if let Some(refused) = saved.get("refused").and_then(Value::as_array) {
                    for pair in refused {
                        let Some(items) = pair.as_array() else {
                            continue;
                        };
                        let (Some(format), Some(until)) = (
                            items
                                .first()
                                .and_then(Value::as_u64)
                                .and_then(|v| u32::try_from(v).ok()),
                            items.get(1).and_then(Value::as_u64),
                        ) else {
                            continue;
                        };
                        let left =
                            Duration::from_secs(until.saturating_sub(now)).min(REFUSAL_TTL);
                        if format <= 32 && !left.is_zero() {
                            access.refused.insert(format, Instant::now() + left);
                        }
                    }
                }
            }
        }
    }
    if let Ok(mut kept) = format_store().lock() {
        *kept = Some(path);
    }
}

fn remember_format_access() {
    let saved = {
        let Ok(access) = shared_format_access().lock() else {
            return;
        };
        let now = unix_seconds();
        let granted: Vec<u32> = access.granted.iter().copied().collect();
        let refused: Vec<(u32, u64)> = access
            .refused
            .iter()
            .filter_map(|(&format, until)| {
                let left = until.saturating_duration_since(Instant::now());
                (!left.is_zero()).then(|| (format, now + left.as_secs()))
            })
            .collect();
        serde_json::json!({ "granted": granted, "refused": refused })
    };
    let Some(path) = format_store().lock().ok().and_then(|p| p.clone()) else {
        return;
    };
    let Ok(bytes) = serde_json::to_vec(&saved) else {
        return;
    };
    if std::fs::read(&path).ok().as_deref() == Some(bytes.as_slice()) {
        return;
    }
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = path.with_extension("json.tmp");
    if std::fs::write(&tmp, &bytes).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}

fn learn_format_access(granted: u32, refused: &[u32]) {
    if let Ok(mut access) = shared_format_access().lock() {
        access.learn(granted, refused);
    }
    remember_format_access();
}

const REFUSAL_TTL: Duration = Duration::from_secs(60 * 60);

#[derive(Default)]
struct FormatAccess {
    granted: HashSet<u32>,
    refused: HashMap<u32, Instant>,
}

impl FormatAccess {
    fn order(&self, quality: AudioQuality, files: Vec<AudioFileEntry>) -> Vec<AudioFileEntry> {
        let mut files: Vec<_> = files
            .into_iter()
            .filter(|f| quality.rank(f.format).is_some())
            .collect();
        files.sort_by_key(|f| (self.is_refused(f.format), quality.rank(f.format)));
        files
    }

    fn is_refused(&self, format: u32) -> bool {
        self.refused
            .get(&format)
            .is_some_and(|&until| Instant::now() < until)
    }

    fn learn(&mut self, granted: u32, refused: &[u32]) {
        for &format in refused {
            self.granted.remove(&format);
            self.refused.insert(format, Instant::now() + REFUSAL_TTL);
        }
        self.granted.insert(granted);
        self.refused.remove(&granted);
    }
}

pub enum Chunk {
    Data(Vec<u8>),
    End,
}

pub type Chunks = tokio::sync::mpsc::Receiver<Chunk>;

/// The network is faster than the decryption. Without a limit a long song waits in memory as a whole.
const CHUNKS_AHEAD: usize = 32;
const DECRYPT_AT_ONCE: usize = 256 * 1024;

struct FailOnDrop(Arc<GrowingAudio>);

impl Drop for FailOnDrop {
    fn drop(&mut self) {
        self.0.fail("download cancelled");
    }
}

fn engine_error(e: impl std::fmt::Display) -> SpotifyError {
    SpotifyError::Io(std::io::Error::other(e.to_string()))
}

/// Decrypts a download as it arrives using the untouched `playplay` engine.
fn decrypt_into(
    mut engine: PlayPlayEngine,
    license: &[u8],
    mut chunks: Chunks,
    audio: &GrowingAudio,
) -> Result<(), SpotifyError> {
    let key = engine.derive(license).map_err(engine_error)?;
    engine.init_cipher(&key).map_err(engine_error)?;
    let mut waiting: Vec<u8> = Vec::new();
    let mut offset = 0u64;
    let mut ended = false;
    while !ended {
        let mut next = chunks.blocking_recv();
        loop {
            match next {
                Some(Chunk::Data(data)) => {
                    waiting.extend_from_slice(&data);
                    if waiting.len() >= DECRYPT_AT_ONCE {
                        break;
                    }
                }
                Some(Chunk::End) => {
                    ended = true;
                    break;
                }
                None => return Err(engine_error("download stopped early")),
            }
            next = match chunks.try_recv() {
                Ok(chunk) => Some(chunk),
                Err(tokio::sync::mpsc::error::TryRecvError::Empty) => break,
                Err(_) => None,
            };
        }
        if offset == 0 && !ended && waiting.len() < 4 {
            continue;
        }
        let ready = if ended {
            waiting.len()
        } else {
            let end = offset + waiting.len() as u64;
            let stop = end.saturating_sub(8) / 16 * 16 + 8;
            stop.saturating_sub(offset).min(waiting.len() as u64) as usize
        };
        if ready == 0 {
            continue;
        }
        let rest = waiting.split_off(ready);
        engine.decrypt(offset, &mut waiting).map_err(engine_error)?;
        if offset == 0 && !(waiting.starts_with(b"OggS") || waiting.starts_with(b"fLaC")) {
            return Err(engine_error("decrypted data is not audio"));
        }
        audio.push(&waiting)?;
        offset += ready as u64;
        waiting = rest;
    }
    if offset == 0 {
        return Err(engine_error("empty audio file"));
    }
    Ok(())
}

const DEFAULT_LICENSE_COOLDOWN: Duration = Duration::from_secs(60);

fn shared_license_cooldown() -> &'static Mutex<Option<(Instant, Duration)>> {
    static CACHE: OnceLock<Mutex<Option<(Instant, Duration)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

/// How long no song may be asked for, because the service said so.
pub fn license_rest() -> Option<Duration> {
    let guard = shared_license_cooldown().lock().ok()?;
    let (at, delay) = (*guard)?;
    delay.checked_sub(at.elapsed()).filter(|d| !d.is_zero())
}

fn shared_memory_cache() -> &'static Mutex<VecDeque<MemoryAudio>> {
    static CACHE: OnceLock<Mutex<VecDeque<MemoryAudio>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(VecDeque::new()))
}

impl SpClient {
    pub fn new(api: ApiClient) -> Self {
        Self::with_device_id(api, String::new())
    }

    pub fn with_device_id(api: ApiClient, device_id: String) -> Self {
        Self { api, device_id }
    }

    /// See [`ApiClient::refusals`].
    pub fn refusals(&self) -> usize {
        self.api.refusals()
    }

    fn license_cooldown_remaining(&self) -> Option<Duration> {
        license_rest()
    }

    fn license_rate_limited(&self, retry_after: Option<Duration>) -> SpotifyError {
        let mut wait = retry_after.unwrap_or(DEFAULT_LICENSE_COOLDOWN);
        if let Ok(mut guard) = shared_license_cooldown().lock() {
            if let Some((at, delay)) = *guard {
                wait = wait.max(delay.saturating_sub(at.elapsed()));
            }
            *guard = (!wait.is_zero()).then(|| (Instant::now(), wait));
        }
        SpotifyError::RateLimited {
            retry_after: Some(wait),
            body: format!(
                "PlayPlay license endpoint rate-limited this session; retry in {}s",
                wait.as_secs().max(1)
            ),
        }
    }

    fn memory_get(&self, key: &str) -> Option<(u32, Arc<GrowingAudio>)> {
        let mut guard = shared_memory_cache().lock().ok()?;
        let pos = guard.iter().position(|m| m.uri == key)?;
        let item = guard.remove(pos)?;
        let out = (item.format, item.audio.clone());
        guard.push_back(item);
        Some(out)
    }

    fn memory_put(&self, key: &str, format: u32, audio: &Arc<GrowingAudio>) {
        let bytes = audio.len();
        if !(64..=MEMORY_CACHE_MAX_BYTES).contains(&bytes) {
            return;
        }
        let Ok(mut guard) = shared_memory_cache().lock() else {
            return;
        };
        guard.retain(|m| m.uri != key);
        guard.push_back(MemoryAudio {
            uri: key.to_string(),
            format,
            bytes,
            audio: audio.clone(),
        });
        while guard.len() > MEMORY_CACHE_ENTRIES
            || guard.iter().map(|m| m.bytes).sum::<u64>() > MEMORY_CACHE_MAX_BYTES
        {
            guard.pop_front();
        }
    }

    async fn storage_resolve_audio_format(
        &self,
        format: u32,
        file_id_hex: &str,
    ) -> Result<Value, SpotifyError> {
        let url = format!(
            "{SPCLIENT_BASE}{PATH_STORAGE_RESOLVE_AUDIO}interactive/{format}/{file_id_hex}?version=10000000&product=9&platform=39&alt=json"
        );
        self.api.get_json(&url).await
    }

    async fn download_audio(
        &self,
        file: &AudioFileEntry,
        out: tokio::sync::mpsc::Sender<Chunk>,
    ) -> Result<(), SpotifyError> {
        let js = self
            .storage_resolve_audio_format(file.format, &file.file_id)
            .await?;
        let urls: Vec<&str> = js
            .get("cdnurl")
            .and_then(|v| v.as_array())
            .ok_or_else(|| SpotifyError::Status {
                status: 200,
                body: "storage-resolve response has no cdnurl array".into(),
            })?
            .iter()
            .filter_map(|u| u.as_str())
            .collect();
        self.download_from(&urls, out).await
    }

    /// Hands the file over in order. For measurements it can be called alone.
    pub async fn download_from(
        &self,
        urls: &[&str],
        out: tokio::sync::mpsc::Sender<Chunk>,
    ) -> Result<(), SpotifyError> {
        let urls: Vec<String> = urls.iter().map(|url| (*url).to_owned()).collect();
        let give = |part| {
            let out = out.clone();
            // When nobody takes it, the reason is reported by the decryption side.
            async move { out.send(Chunk::Data(part)).await.is_ok() }
        };
        self.api.download(&urls, give).await?;
        let _ = out.send(Chunk::End).await;
        Ok(())
    }

    async fn fetch_client_token(&self) -> Result<String, SpotifyError> {
        let device_id = &self.device_id;

        let mut win = Vec::new();
        field_varint(&mut win, 1, 10);
        field_varint(&mut win, 3, 22631);
        field_varint(&mut win, 4, 2);
        field_varint(&mut win, 6, 9);
        field_varint(&mut win, 7, 34404);
        field_varint(&mut win, 8, 34404);
        field_varint(&mut win, 10, 1);

        let mut inner = Vec::new();
        field_bytes(&mut inner, 4, &win);
        let mut conn = Vec::new();
        field_bytes(&mut conn, 1, &inner);
        field_string(&mut conn, 2, device_id);

        let mut client_data = Vec::new();
        field_string(&mut client_data, 1, DESKTOP_VERSION);
        field_string(&mut client_data, 2, CLIENT_ID);
        field_bytes(&mut client_data, 3, &conn);

        let mut req = Vec::new();
        field_varint(&mut req, 1, 1);
        field_bytes(&mut req, 2, &client_data);

        let url = "https://clienttoken.spotify.com/v1/clienttoken";
        let resp = self
            .api
            .post_bytes_with_headers(
                url,
                req,
                &[
                    ("Content-Type", "application/x-protobuf"),
                    ("Accept", "application/x-protobuf"),
                ],
            )
            .await?;
        let outer = parse_fields(&resp)?;
        let granted = first_bytes(&outer, 2).ok_or_else(|| SpotifyError::Status {
            status: 200,
            body: "clienttoken: no granted field".into(),
        })?;
        let fields = parse_fields(granted)?;
        let token = first_bytes(&fields, 1)
            .ok_or_else(|| SpotifyError::Status {
                status: 200,
                body: "clienttoken: no token field".into(),
            })
            .and_then(|b| {
                String::from_utf8(b.to_vec()).map_err(|_| SpotifyError::Status {
                    status: 200,
                    body: "clienttoken: token not utf8".into(),
                })
            })?;
        if token.is_empty() {
            return Err(SpotifyError::Status {
                status: 200,
                body: "clienttoken: empty token".into(),
            });
        }
        Ok(token)
    }

    async fn client_token_cached(&self) -> Result<String, SpotifyError> {
        self.cached_or_fetch(self.fetch_client_token()).await
    }

    async fn cached_or_fetch(
        &self,
        fetch: impl std::future::Future<Output = Result<String, SpotifyError>>,
    ) -> Result<String, SpotifyError> {
        static FETCH: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
        let _fetch = FETCH.lock().await;
        if let Ok(guard) = shared_client_token().lock() {
            if let Some((token, at)) = guard.as_ref() {
                if at.elapsed() < Duration::from_secs(6 * 3600) {
                    return Ok(token.clone());
                }
            }
        }
        let token = fetch.await?;
        if let Ok(mut guard) = shared_client_token().lock() {
            *guard = Some((token.clone(), Instant::now()));
        }
        Ok(token)
    }

    fn invalidate_client_token(&self) {
        if let Ok(mut guard) = shared_client_token().lock() {
            *guard = None;
        }
    }

    async fn extended_metadata(
        &self,
        uris: &[impl AsRef<str>],
        kind: u64,
    ) -> Result<Vec<u8>, SpotifyError> {
        let mut query = Vec::new();
        field_varint(&mut query, 1, kind);
        let mut body = Vec::new();
        for uri in uris {
            let mut ent = Vec::new();
            field_string(&mut ent, 1, uri.as_ref());
            field_bytes(&mut ent, 2, &query);
            field_bytes(&mut body, 2, &ent);
        }
        self.api
            .post_bytes_with_headers(
                &format!("{SPCLIENT_BASE}{PATH_EXTENDED_METADATA_V0}"),
                body,
                &[
                    ("Content-Type", "application/protobuf"),
                    ("Accept", "application/protobuf"),
                    ("App-Platform", "Win32"),
                ],
            )
            .await
    }

    async fn alternative_tracks(&self, track_uri: &str) -> Result<Vec<String>, SpotifyError> {
        let raw = self.extended_metadata(&[track_uri], 10).await?;
        parse_alternatives(extension_value(&raw)?)
    }

    async fn is_same_song(&self, uri: &str, other: &str) -> Result<bool, SpotifyError> {
        let (uri, other) = ([uri], [other]);
        let (a, b) = tokio::join!(
            self.extended_metadata(&uri, 10),
            self.extended_metadata(&other, 10)
        );
        let (a, b) = (a?, b?);
        parse_same_song(&a, &b)
    }

    /// Fetch extended-metadata audio file entries (Ogg/FLAC formats), and song loudness.
    pub async fn audio_files_for_track(
        &self,
        track_uri: &str,
    ) -> Result<(Vec<AudioFileEntry>, Option<SongLoudness>), SpotifyError> {
        let raw = self.extended_metadata(&[track_uri], 5).await?;
        let value_fields = parse_fields(extension_value(&raw)?)?;
        let loudness = SongLoudness::of_files(&value_fields);

        let mut out = Vec::new();
        for field in value_fields {
            if field.num != 1 || field.wire != 2 {
                continue;
            }
            let entry_fields = parse_fields(field.bytes)?;
            let audio_file = match first_bytes(&entry_fields, 1) {
                Some(b) => b,
                None => continue,
            };
            let af = parse_fields(audio_file)?;
            let file_id_bytes = match first_bytes(&af, 1) {
                Some(b) => b,
                None => continue,
            };
            let file_id: String = file_id_bytes.iter().map(|b| format!("{b:02x}")).collect();
            let format = first_varint(&af, 2).unwrap_or(0) as u32;
            out.push(AudioFileEntry { file_id, format });
        }
        if out.is_empty() {
            return Err(metadata_error("xmeta: no audio files found"));
        }
        Ok((out, loudness))
    }

    /// POST /playplay/v1/key/{file_id} -> 24-byte raw response.
    async fn playplay_license(
        &self,
        file_id_hex: &str,
        client_token: &str,
    ) -> Result<Vec<u8>, SpotifyError> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let mut body = Vec::new();
        field_varint(&mut body, 1, PLAYPLAY_VERSION as u64);
        field_bytes(&mut body, 2, &PLAYPLAY_TOKEN);
        field_varint(&mut body, 4, 1);
        field_varint(&mut body, 5, 1);
        field_varint(&mut body, 6, now);
        let url = format!("{SPCLIENT_BASE}/playplay/v1/key/{file_id_hex}");
        let raw = self
            .api
            .post_bytes_with_headers(
                url.as_str(),
                body,
                &[
                    ("Client-Token", client_token),
                    ("App-Platform", "Linux"),
                    ("Spotify-App-Version", PLAYPLAY_APP_VERSION),
                    ("User-Agent", PLAYPLAY_USER_AGENT),
                    ("Content-Type", "application/x-www-form-urlencoded"),
                    ("Origin", SPCLIENT_BASE),
                ],
            )
            .await?;
        if raw.len() != 24 {
            return Err(SpotifyError::Status {
                status: 200,
                body: format!("playplay: expected 24 bytes, got {}", raw.len()),
            });
        }
        Ok(raw)
    }

    /// For a loader outside of this crate. Only passes on to the license call, its pause and the decryption in here.
    pub async fn open_file(
        &self,
        file_id_hex: &str,
        client_token: &str,
    ) -> Result<impl FnOnce(Chunks, &GrowingAudio) -> Result<(), SpotifyError> + Send + 'static, SpotifyError> {
        let engine = tokio::task::spawn_blocking(PlayPlayEngine::new);
        let license = match self.playplay_license(file_id_hex, client_token).await {
            Err(e) if e.status_code() == Some(429) => return Err(self.license_rate_limited(e.retry_after())),
            license => license?,
        };
        let engine = engine.await.map_err(engine_error)?.map_err(engine_error)?;
        Ok(move |chunks: Chunks, audio: &GrowingAudio| decrypt_into(engine, &license, chunks, audio))
    }

    /// Fetches what the first track of a session would otherwise wait for.
    pub async fn warm_up(&self) {
        let _ = self.client_token_cached().await;
    }

    /// Full streaming audio pipeline: extended metadata + client token ->
    /// PlayPlay license -> CDN -> streaming decrypt into `GrowingAudio` and `cache`.
    pub async fn stream_audio_under_with<R: FnOnce(u32, Arc<GrowingAudio>)>(
        &self,
        track_uri: &str,
        cache_uri: &str,
        cache: Option<&AudioCache>,
        ready: R,
        files: Option<Result<(Vec<AudioFileEntry>, Option<SongLoudness>), SpotifyError>>,
    ) -> Result<(u32, Arc<GrowingAudio>), SpotifyError> {
        // A track fetched for one quality is not the one asked for in another.
        let quality = audio_quality();
        let memory_key = format!("{}|{cache_uri}", quality.cache_tag());
        if let Some((format, audio)) = self.memory_get(&memory_key) {
            ready(format, audio.clone());
            return Ok((format, audio));
        }
        let mut ready = Some(ready);
        let refused = match self
            .stream_release(track_uri, cache_uri, cache, &mut ready, quality, files)
            .await
        {
            Err(e) if is_forbidden(&e) && ready.is_some() => e,
            result => return result,
        };
        for uri in self.alternative_tracks(track_uri).await.unwrap_or_default() {
            if !self.is_same_song(track_uri, &uri).await.unwrap_or(true) {
                continue;
            }
            match self
                .stream_release(&uri, cache_uri, cache, &mut ready, quality, None)
                .await
            {
                Ok(audio) => return Ok(audio),
                Err(e) if e.status_code() == Some(429) => return Err(e),
                Err(_) => {}
            }
        }
        Err(refused)
    }

    async fn stream_release<R: FnOnce(u32, Arc<GrowingAudio>)>(
        &self,
        track_uri: &str,
        cache_uri: &str,
        cache: Option<&AudioCache>,
        ready: &mut Option<R>,
        quality: AudioQuality,
        files: Option<Result<(Vec<AudioFileEntry>, Option<SongLoudness>), SpotifyError>>,
    ) -> Result<(u32, Arc<GrowingAudio>), SpotifyError> {
        if let Some(remaining) = self.license_cooldown_remaining() {
            return Err(SpotifyError::RateLimited {
                retry_after: Some(remaining),
                body: format!(
                    "PlayPlay license rate-limited; retry in {}s",
                    remaining.as_secs().max(1)
                ),
            });
        }
        let engine = tokio::task::spawn_blocking(PlayPlayEngine::new);
        let (files, loudness, token) = match files {
            Some(Ok((files, loudness))) => (files, loudness, self.client_token_cached().await?),
            Some(Err(e)) => return Err(e),
            None => {
                let (files, token) = tokio::join!(
                    self.audio_files_for_track(track_uri),
                    self.client_token_cached()
                );
                let (files, loudness) = files?;
                (files, loudness, token?)
            }
        };
        if let (Some(cache), Some(loudness)) = (cache, loudness) {
            cache.levels().note(cache_uri, loudness)
        }
        let mut token = token;
        let candidates = shared_format_access()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .order(quality, files);
        if candidates.is_empty() {
            return Err(SpotifyError::Status {
                status: 200,
                body: "no supported audio format for the selected streaming quality".into(),
            });
        }
        let mut refused = Vec::new();
        let mut renewed = false;
        let mut retried_auth = false;
        loop {
            let mut next = 0;
            let mut last_err = None;
            while next < candidates.len() {
                let file = &candidates[next];
                let known = shared_format_access()
                    .lock()
                    .is_ok_and(|a| a.granted.contains(&file.format));
                let (tx, rx) = tokio::sync::mpsc::channel(CHUNKS_AHEAD);
                let mut download = Box::pin(self.download_audio(file, tx));
                let mut early = None;
                let license = {
                    let request = self.playplay_license(&file.file_id, &token);
                    tokio::pin!(request);
                    loop {
                        tokio::select! {
                            res = &mut request => break res,
                            res = &mut download, if known && early.is_none() => early = Some(res),
                        }
                    }
                };
                match license {
                    Ok(license) => {
                        let format = file.format;
                        learn_format_access(format, &refused);
                        let engine = engine.await.map_err(engine_error)?.map_err(engine_error)?;
                        let entry = cache
                            .and_then(|c| c.begin_tagged(cache_uri, format, quality.cache_tag()).ok());
                        let audio = match entry.as_ref().and_then(|e| e.file().ok()) {
                            Some(file) => GrowingAudio::in_file(file),
                            None => GrowingAudio::in_memory(),
                        };
                        let guard = FailOnDrop(audio.clone());
                        if let Some(r) = ready.take() {
                            r(format, audio.clone());
                        }
                        let sink = audio.clone();
                        let decrypt = tokio::task::spawn_blocking(move || {
                            decrypt_into(engine, &license, rx, &sink)
                        });
                        let downloaded = match early.take() {
                            Some(res) => res,
                            None => download.as_mut().await,
                        };
                        drop(download);
                        let decrypted = decrypt.await.map_err(engine_error)?;
                        if let Err(e) = downloaded.and(decrypted) {
                            audio.fail(e.to_string());
                            return Err(e);
                        }
                        audio.finish();
                        drop(guard);
                        if !entry.is_some_and(|e| e.commit().is_ok()) {
                            let memory_key = format!("{}|{cache_uri}", quality.cache_tag());
                            self.memory_put(&memory_key, format, &audio);
                        }
                        return Ok((format, audio));
                    }
                    Err(e) if e.status_code() == Some(429) => {
                        gravify_log::note!("loading", "too many requests for format {}", file.format);
                        return Err(self.license_rate_limited(e.retry_after()))
                    }
                    Err(SpotifyError::Status { status: 401, .. }) if !renewed => {
                        renewed = true;
                        self.invalidate_client_token();
                        token = self.client_token_cached().await?;
                    }
                    Err(e @ SpotifyError::Status { status: 403, .. }) => {
                        gravify_log::note!("loading", "format {} is refused", file.format);
                        refused.push(file.format);
                        last_err = Some(e);
                        next += 1;
                    }
                    Err(e) => return Err(e),
                }
            }
            if !retried_auth && self.api.force_refresh().await {
                retried_auth = true;
                refused.clear();
                continue;
            }
            return Err(last_err.unwrap_or_else(|| SpotifyError::Status {
                status: 200,
                body: "no playable Ogg format".into(),
            }));
        }
    }

    /// Official track relinking.
    pub async fn resolved_track_uri(&self, uri: &str) -> Result<Option<String>, SpotifyError> {
        if !uri.starts_with("spotify:track:") {
            return Ok(None);
        }
        let url = format!(
            "{SPCLIENT_BASE}{PATH_TRACK_PLAYBACK_MEDIA}{}?manifestFileFormat=file_ids_mp3",
            encode_segment(uri)
        );
        let v = self.api.get_json(&url).await?;
        self.resolved_track_uri_from_media(uri, &v).await
    }

    async fn resolved_track_uri_from_media(
        &self,
        uri: &str,
        v: &Value,
    ) -> Result<Option<String>, SpotifyError> {
        let media = v
            .get("media")
            .and_then(Value::as_object)
            .ok_or_else(|| metadata_error("track-playback: missing media object"))?;
        if media.values().any(|entry| {
            entry
                .get("item")
                .unwrap_or(entry)
                .as_object()
                .is_none_or(|item| item.is_empty())
        }) {
            return Err(metadata_error("track-playback: incomplete media item"));
        }
        let Some(other) = playback_audio_uri(v, uri) else {
            return Ok(None);
        };
        Ok(self.is_same_song(uri, &other).await?.then_some(other))
    }
}

fn parse_same_song(a: &[u8], b: &[u8]) -> Result<bool, SpotifyError> {
    let a = Identity::parse(extension_value(a)?)
        .ok_or_else(|| metadata_error("xmeta: incomplete track identity"))?;
    let b = Identity::parse(extension_value(b)?)
        .ok_or_else(|| metadata_error("xmeta: incomplete track identity"))?;
    Ok(a.is(&b))
}

#[derive(Debug, Default)]
struct Identity {
    title: String,
    artists: Vec<String>,
    isrc: Option<String>,
    duration_ms: u64,
}

impl Identity {
    fn parse(track: &[u8]) -> Option<Self> {
        let fields = parse_fields(track).ok()?;
        let text = |b: &[u8]| String::from_utf8_lossy(b).trim().to_lowercase();
        let all = |num| {
            fields
                .iter()
                .filter(move |f| f.num == num && f.wire == 2)
                .filter_map(|f| parse_fields(f.bytes).ok())
        };
        let title = text(first_bytes(&fields, 2)?);
        let zigzag = first_varint(&fields, 7).unwrap_or(0);
        (!title.is_empty()).then(|| Self {
            title,
            artists: all(4)
                .filter_map(|a| first_bytes(&a, 2).map(text))
                .collect(),
            isrc: all(10)
                .find(|id| first_bytes(id, 1) == Some(b"isrc"))
                .and_then(|id| first_bytes(&id, 2).map(text)),
            duration_ms: zigzag >> 1,
        })
    }

    fn is(&self, other: &Self) -> bool {
        if self.isrc.is_some() && self.isrc == other.isrc {
            return true;
        }
        let base = |t: &str| {
            let end = [" - ", " (", " ["]
                .iter()
                .filter_map(|s| t.find(s))
                .min()
                .unwrap_or(t.len());
            t[..end].trim().to_string()
        };
        let video = self.title.contains("video") || other.title.contains("video");
        self.artists.iter().any(|a| other.artists.contains(a))
            && base(&self.title) == base(&other.title)
            && (video
                || self.title == other.title
                || self.duration_ms.abs_diff(other.duration_ms) <= 10_000)
    }
}

fn is_forbidden(e: &SpotifyError) -> bool {
    matches!(e, SpotifyError::Status { status: 403, .. })
}

fn metadata_error(msg: &'static str) -> SpotifyError {
    SpotifyError::Status {
        status: 200,
        body: msg.into(),
    }
}

fn extension_value(raw: &[u8]) -> Result<&[u8], SpotifyError> {
    let mut value = raw;
    for (field, missing) in [
        (2, "xmeta: no outer field2"),
        (3, "xmeta: no extension field3"),
        (3, "xmeta: no extension payload"),
        (2, "xmeta: no value field2"),
    ] {
        value = first_bytes(&parse_fields(value)?, field).ok_or_else(|| metadata_error(missing))?;
    }
    Ok(value)
}

fn parse_alternatives(track: &[u8]) -> Result<Vec<String>, SpotifyError> {
    let mut out = Vec::new();
    for field in parse_fields(track)? {
        if field.num != 13 || field.wire != 2 {
            continue;
        }
        if let Some(uri) = first_bytes(&parse_fields(field.bytes)?, 1).and_then(track_uri_from_gid)
        {
            out.push(uri);
        }
    }
    Ok(out)
}

fn track_uri_from_gid(gid: &[u8]) -> Option<String> {
    const DIGITS: &[u8; 62] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let mut n = u128::from_be_bytes(gid.try_into().ok()?);
    let mut id = [0u8; 22];
    for c in id.iter_mut().rev() {
        *c = DIGITS[(n % 62) as usize];
        n /= 62;
    }
    Some(format!("spotify:track:{}", std::str::from_utf8(&id).ok()?))
}

fn playback_audio_uri(v: &Value, uri: &str) -> Option<String> {
    let media = v.get("media")?.as_object()?;
    let videos: HashSet<_> = media
        .values()
        .filter_map(|entry| entry.get("video_version_uri")?.as_str())
        .collect();
    let mut audio = None;
    let mut fallback = None;
    for (key, entry) in media {
        let item = entry.get("item").unwrap_or(entry);
        let kind = item.get("track_type").and_then(Value::as_str).unwrap_or("");
        if kind == "VIDEO" {
            continue;
        }
        let resolved = item
            .pointer("/metadata/uri")
            .and_then(Value::as_str)
            .filter(|u| !u.is_empty())
            .unwrap_or(key.as_str());
        if videos.contains(key.as_str()) || videos.contains(resolved) {
            continue;
        }
        if kind == "AUDIO" {
            if resolved == uri {
                return None;
            }
            audio.get_or_insert(resolved);
        } else if fallback.is_none() || resolved == uri {
            fallback = Some(resolved);
        }
    }
    audio.or(fallback).filter(|r| *r != uri).map(str::to_string)
}

fn encode_segment(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn playback_media_prefers_audio_over_video_version() {
        let v = json!({
            "media": {
                "spotify:track:video": {
                    "item": {
                        "track_type": "VIDEO",
                        "metadata": {"uri": "spotify:track:video"}
                    },
                    "video_version_uri": null
                },
                "spotify:track:audio": {
                    "item": {
                        "track_type": "AUDIO",
                        "metadata": {"uri": "spotify:track:audio"}
                    },
                    "video_version_uri": "spotify:track:video"
                }
            }
        });
        assert_eq!(playback_audio_uri(&v, "spotify:track:audio"), None);
        assert_eq!(
            playback_audio_uri(&v, "spotify:track:relinked"),
            Some("spotify:track:audio".into())
        );
        let video_only = json!({
            "media": {
                "spotify:track:video": {
                    "item": {
                        "track_type": "VIDEO",
                        "metadata": {"uri": "spotify:track:video"}
                    }
                }
            }
        });
        assert_eq!(playback_audio_uri(&video_only, "spotify:track:video"), None);
    }

    #[test]
    fn playback_media_skips_untyped_video_by_key_or_metadata() {
        let v = json!({
            "media": {
                "spotify:track:a": {"item": {"metadata": {"uri": "spotify:track:clip"}}},
                "spotify:track:b": {"item": {"metadata": {"uri": "spotify:track:a"}}},
                "spotify:track:song": {"video_version_uri": "spotify:track:a"}
            }
        });
        assert_eq!(
            playback_audio_uri(&v, "spotify:track:original").as_deref(),
            Some("spotify:track:song")
        );
    }

    #[test]
    fn playback_media_keeps_requested_audio_among_multiple_versions() {
        let v = json!({
            "media": {
                "spotify:track:alternate": {"track_type": "AUDIO"},
                "spotify:track:song": {"track_type": "AUDIO"}
            }
        });
        assert_eq!(playback_audio_uri(&v, "spotify:track:song"), None);
        assert_eq!(playback_audio_uri(&v, "spotify:track:alternate"), None);
    }

    #[test]
    fn only_the_same_song_can_stand_in_for_another() {
        let song = |title: &str, artist: &str, isrc: &str, ms: u64| {
            let (mut a, mut id, mut t) = (Vec::new(), Vec::new(), Vec::new());
            field_string(&mut a, 2, artist);
            field_string(&mut id, 1, "isrc");
            field_string(&mut id, 2, isrc);
            field_string(&mut t, 2, title);
            field_bytes(&mut t, 4, &a);
            field_varint(&mut t, 7, ms * 2);
            field_bytes(&mut t, 10, &id);
            Identity::parse(&t).unwrap()
        };
        let asked = song("Coffee", "Pipo", "AA1", 150_000);
        assert_eq!(asked.duration_ms, 150_000);
        assert!(asked.is(&song("Kaffee", "Somebody", "aa1", 150_000)));
        assert!(asked.is(&song("Coffee (Clean)", "pipo", "AA2", 151_000)));
        assert!(asked.is(&song("Coffee - Official Video", "Pipo", "AA3", 190_000)));
        assert!(!asked.is(&song("Tea", "Pipo", "AA4", 150_000)));
        assert!(!asked.is(&song("Coffee", "Somebody", "AA5", 150_000)));
        assert!(!asked.is(&song("Coffee - Club Remix", "Pipo", "AA6", 300_000)));
        assert!(Identity::parse(&[]).is_none());
    }

    #[test]
    fn reads_alternative_releases_from_track_metadata() {
        let gid = |id: &str| {
            let digits = "0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
            id.chars()
                .fold(0u128, |n, c| n * 62 + digits.find(c).unwrap() as u128)
                .to_be_bytes()
        };
        let mut alternative = Vec::new();
        field_bytes(&mut alternative, 1, &gid("4UgQtwlW2Kd6fyv3y6DQ3e"));
        let mut invalid = Vec::new();
        field_bytes(&mut invalid, 1, &[1, 2, 3]);
        let mut track = Vec::new();
        field_bytes(&mut track, 1, &gid("2LtCEKs68u3RpNh4wybCF8"));
        field_string(&mut track, 2, "Hotel");
        field_bytes(&mut track, 13, &invalid);
        field_bytes(&mut track, 13, &alternative);
        assert_eq!(
            parse_alternatives(&track).unwrap(),
            vec!["spotify:track:4UgQtwlW2Kd6fyv3y6DQ3e"]
        );
        assert_eq!(
            track_uri_from_gid(&[0; 16]).unwrap(),
            format!("spotify:track:{}", "0".repeat(22))
        );
    }

    #[test]
    fn remembered_formats_survive_a_restart_for_the_same_account() {
        let dir = std::env::temp_dir().join(format!(
            "core-format-access-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        restore_format_access(&dir, "Night");
        learn_format_access(1, &[2]);
        reset_format_access();
        restore_format_access(&dir, "SomeoneElse");
        assert!(!shared_format_access().lock().unwrap().granted.contains(&1));
        restore_format_access(&dir, "night");
        {
            let access = shared_format_access().lock().unwrap();
            assert!(access.granted.contains(&1));
            assert!(access.is_refused(2));
        }
        let path = format_store().lock().unwrap().clone().unwrap();
        let refused = || -> Vec<(u32, u64)> {
            let v: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            v["refused"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| (p[0].as_u64().unwrap() as u32, p[1].as_u64().unwrap()))
                .collect()
        };
        let hour = REFUSAL_TTL.as_secs();
        for (left, most) in [(60, 60), (u64::from(u32::MAX), hour)] {
            let saved = json!({
                "granted": [1],
                "refused": [[2, unix_seconds() + left]],
            });
            std::fs::write(&path, serde_json::to_vec(&saved).unwrap()).unwrap();
            restore_format_access(&dir, "night");
            learn_format_access(0, &[]);
            assert!(
                matches!(refused()[..], [(2, until)] if until <= unix_seconds() + most),
                "{:?}",
                refused()
            );
        }
        reset_format_access();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn without_an_answer_a_song_is_not_taken_for_another() {
        let sp = SpClient::new(ApiClient::new(""));
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        assert!(rt
            .block_on(sp.is_same_song("spotify:track:a", "spotify:track:b"))
            .is_err());
    }

    #[test]
    fn malformed_media_is_not_a_negative_relink_answer() {
        let sp = SpClient::new(ApiClient::new(""));
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        for item in [json!(null), json!({"item":null}), json!({"item":{}})] {
            let reply = json!({"media":{"spotify:track:test":item}});
            assert!(rt
                .block_on(sp.resolved_track_uri_from_media("spotify:track:test", &reply))
                .is_err());
        }
    }

    #[test]
    fn incomplete_metadata_or_relink_reply_is_an_error_not_no_relink() {
        assert!(parse_same_song(b"", b"").is_err());
        let sp = SpClient::new(ApiClient::new(""));
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        assert!(rt
            .block_on(sp.resolved_track_uri_from_media("spotify:track:incomplete", &json!({})))
            .is_err());
        assert_eq!(
            rt.block_on(sp.resolved_track_uri_from_media(
                "spotify:track:no-relink",
                &json!({"media": {}})
            ))
            .unwrap(),
            None
        );
    }

    #[test]
    fn license_cooldown_honors_retry_after_instead_of_fixed_60s() {
        let sp = SpClient::new(ApiClient::new(""));
        let err = sp.license_rate_limited(Some(Duration::from_secs(7)));
        assert_eq!(err.status_code(), Some(429));
        assert_eq!(err.retry_after(), Some(Duration::from_secs(7)));
        let remaining = sp.license_cooldown_remaining().expect("cooldown active");
        assert!(
            remaining <= Duration::from_secs(7) && remaining > Duration::from_secs(4),
            "{remaining:?}"
        );

        let err = sp.license_rate_limited(Some(Duration::from_secs(120)));
        assert_eq!(err.retry_after(), Some(Duration::from_secs(120)));
        let remaining = sp.license_cooldown_remaining().expect("cooldown active");
        assert!(
            remaining > Duration::from_secs(60) && remaining <= Duration::from_secs(120),
            "{remaining:?}"
        );

        *shared_license_cooldown().lock().unwrap() = None;
        let err = sp.license_rate_limited(Some(Duration::ZERO));
        assert_eq!(err.retry_after(), Some(Duration::ZERO));
        assert!(sp.license_cooldown_remaining().is_none());

        let err = sp.license_rate_limited(None);
        assert_eq!(err.retry_after(), Some(Duration::from_secs(60)));
        let remaining = sp.license_cooldown_remaining().expect("cooldown active");
        assert!(
            remaining <= Duration::from_secs(60) && remaining > Duration::from_secs(55),
            "{remaining:?}"
        );

        *shared_license_cooldown().lock().unwrap() = None;

        let long = Duration::from_secs(7200);
        let err = sp.license_rate_limited(Some(long));
        assert_eq!(err.retry_after(), Some(long));
        sp.license_rate_limited(Some(Duration::ZERO));
        assert!(sp
            .license_cooldown_remaining()
            .is_some_and(|left| left > Duration::from_secs(7100)));
        *shared_license_cooldown().lock().unwrap() = None;
    }

    #[test]
    fn remembered_audio_roundtrips_in_memory_cache() {
        let sp = SpClient::new(ApiClient::new(""));
        let audio = GrowingAudio::in_memory();
        audio.push(&vec![9u8; 256]).unwrap();
        audio.finish();
        sp.memory_put("spotify:track:remembered", 2, &audio);
        assert!(sp.memory_get("spotify:track:other").is_none());
        assert_eq!(sp.memory_get("spotify:track:remembered").map(|(f, _)| f), Some(2));
    }

    fn files(formats: &[u32]) -> Vec<AudioFileEntry> {
        formats
            .iter()
            .map(|&format| AudioFileEntry {
                file_id: format.to_string(),
                format,
            })
            .collect()
    }

    fn order(access: &FormatAccess, quality: AudioQuality, formats: &[u32]) -> Vec<u32> {
        access
            .order(quality, files(formats))
            .iter()
            .map(|f| f.format)
            .collect()
    }

    #[test]
    fn quality_format_ranks() {
        assert_eq!(AudioQuality::Auto.rank(22), None);
        assert_eq!(AudioQuality::Auto.rank(2), Some(0));
        assert_eq!(AudioQuality::Auto.rank(0), Some(2));
        assert_eq!(AudioQuality::Lossless.rank(16), Some(1));
        assert_eq!(AudioQuality::Lossless.rank(2), Some(2));
        assert_eq!(AudioQuality::Lossless.rank(0), Some(4));
        assert_eq!(AudioQuality::VeryHigh.rank(2), Some(0));
        assert_eq!(AudioQuality::VeryHigh.rank(16), None);
        assert_eq!(AudioQuality::High.rank(1), Some(0));
        assert_eq!(AudioQuality::High.rank(0), Some(1));
        assert_eq!(AudioQuality::Normal.rank(0), Some(0));
        assert_eq!(AudioQuality::Low.rank(0), Some(0));
        assert_eq!(AudioQuality::from_index(0), AudioQuality::Auto);
        assert_eq!(AudioQuality::from_index(4), AudioQuality::VeryHigh);
        assert_eq!(AudioQuality::from_index(5), AudioQuality::Lossless);
        assert_eq!(AudioQuality::High.cache_tag(), "high");
    }

    #[test]
    fn every_quality_survives_being_selected() {
        for quality in AudioQuality::ALL {
            set_audio_quality(quality);
            assert_eq!(audio_quality(), quality);
        }
        let files = || [0, 1, 2, 16, 22].map(|format| AudioFileEntry { file_id: String::new(), format }).to_vec();
        let asked = || FormatAccess::default().order(audio_quality(), files())[0].format;
        // Each step asks for a smaller file, down to the smallest there is.
        set_audio_quality(AudioQuality::Lossless);
        let formats: Vec<u32> = (0..5)
            .map(|steps| {
                ask_for_less(steps);
                asked()
            })
            .collect();
        assert_eq!(formats, [22, 2, 1, 0, 0]);
        assert_eq!(chosen_quality(), AudioQuality::Lossless);
        set_audio_quality(AudioQuality::Auto);
        // What is kept in the smaller size plays as long as the connection is slow.
        let dir = std::env::temp_dir().join(format!("core-slower-{}", std::process::id()));
        let cache = crate::cache::AudioCache::new(&dir, 1 << 20);
        ask_for_less(1);
        let entry = cache.begin_tagged("slow", 2, audio_quality().cache_tag()).unwrap();
        std::io::Write::write_all(&mut &entry.file().unwrap(), &[1; 100]).unwrap();
        entry.commit().unwrap();
        assert!(cache.open("slow").is_some());
        ask_for_less(0);
        assert!(cache.open("slow").is_none(), "then it is asked for in full");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn remembered_audio_is_kept_per_quality() {
        let sp = SpClient::new(ApiClient::new(""));
        let audio = GrowingAudio::in_memory();
        audio.push(&vec![9u8; 256]).unwrap();
        audio.finish();
        let key = |q: AudioQuality| format!("{}|spotify:track:remembered", q.cache_tag());
        sp.memory_put(&key(AudioQuality::Low), 0, &audio);
        assert!(sp.memory_get(&key(AudioQuality::Lossless)).is_none());
        assert!(sp.memory_get(&key(AudioQuality::Low)).is_some());
    }

    #[test]
    fn a_low_quality_track_does_not_lower_the_next_one() {
        let mut access = FormatAccess::default();
        access.learn(2, &[]);
        assert_eq!(order(&access, AudioQuality::Auto, &[0, 1, 2, 16, 22]), [2, 1, 0]);
        assert_eq!(order(&access, AudioQuality::VeryHigh, &[0, 1, 2, 16, 22]), [2, 1, 0]);
    }

    #[test]
    fn refused_formats_go_last_until_they_expire() {
        let mut access = FormatAccess::default();
        access.learn(1, &[22, 16, 2]);
        let offered = [0, 1, 2, 16, 22];
        assert_eq!(order(&access, AudioQuality::Auto, &offered), [1, 0, 2]);
        assert_eq!(order(&access, AudioQuality::VeryHigh, &offered), [1, 0, 2]);
        assert!(access.granted.contains(&1) && !access.granted.contains(&2));

        access.refused.insert(2, Instant::now());
        assert_eq!(order(&access, AudioQuality::VeryHigh, &offered), [2, 1, 0]);
        access.learn(22, &[]);
        let lossless = order(&access, AudioQuality::Lossless, &offered);
        assert_eq!(lossless[0], 22);
        assert!(!order(&access, AudioQuality::Auto, &offered).contains(&22));
    }

    const LICENSE: [u8; 24] = [
        0x0a, 0x10, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 0x12, 4, 1, 0, 0, 0,
    ];

    fn encrypt(plain: &[u8]) -> Vec<u8> {
        let mut engine = PlayPlayEngine::new().unwrap();
        let key = engine.derive(&LICENSE).unwrap();
        engine.init_cipher(&key).unwrap();
        let mut data = plain.to_vec();
        engine.decrypt(0, &mut data).unwrap();
        data
    }

    fn run_decrypt(enc: &[u8], sizes: &[usize], end: bool) -> (Result<(), SpotifyError>, Vec<u8>) {
        let (tx, rx) = tokio::sync::mpsc::channel(CHUNKS_AHEAD);
        let enc = enc.to_vec();
        let sizes = sizes.to_vec();
        std::thread::spawn(move || {
            let mut rest = &enc[..];
            for n in sizes.iter().cycle() {
                if rest.is_empty() {
                    break;
                }
                let (part, tail) = rest.split_at((*n).min(rest.len()));
                rest = tail;
                let _ = tx.blocking_send(Chunk::Data(part.to_vec()));
                std::thread::yield_now();
            }
            if end {
                let _ = tx.blocking_send(Chunk::End);
            }
        });
        let audio = GrowingAudio::in_memory();
        let res = decrypt_into(PlayPlayEngine::new().unwrap(), &LICENSE, rx, &audio);
        (res, audio.to_vec().unwrap())
    }

    #[test]
    fn decrypts_a_download_in_any_chunk_size() {
        let mut plain = b"OggS".to_vec();
        plain.extend((0..700_003u32).map(|i| (i * 13 + i / 251) as u8));
        let enc = encrypt(&plain);
        assert!(enc != plain);
        for sizes in [&[16384][..], &[1, 7, 16, 5000], &[1_000_000]] {
            let (res, got) = run_decrypt(&enc, sizes, true);
            res.unwrap();
            assert!(got == plain, "chunks {sizes:?}");
        }
        let (res, got) = run_decrypt(&enc[..300_000], &[16384], false);
        assert!(res.is_err() && plain.starts_with(&got));
        assert!(run_decrypt(&plain, &[16384], true).0.is_err());
    }

    #[test]
    fn a_tiny_first_chunk_waits_for_the_container_magic() {
        let mut plain = b"OggS".to_vec();
        plain.extend((0..2000u32).map(|i| i as u8));
        let enc = encrypt(&plain);
        let (tx, rx) = tokio::sync::mpsc::channel(CHUNKS_AHEAD);
        let (head, tail) = (enc[..3].to_vec(), enc[3..].to_vec());
        std::thread::spawn(move || {
            tx.blocking_send(Chunk::Data(head)).unwrap();
            std::thread::sleep(Duration::from_millis(30));
            tx.blocking_send(Chunk::Data(tail)).unwrap();
            tx.blocking_send(Chunk::End).unwrap();
        });
        let audio = GrowingAudio::in_memory();
        decrypt_into(PlayPlayEngine::new().unwrap(), &LICENSE, rx, &audio).unwrap();
        assert_eq!(audio.to_vec().unwrap(), plain);
    }

    fn flaky_server(body: Vec<u8>, cut: usize) -> (String, Arc<Mutex<Vec<String>>>) {
        ending_server(body, cut, false)
    }

    /// The first answer stops after `cut` bytes. With `silent` its connection stays and says nothing.
    fn ending_server(body: Vec<u8>, cut: usize, silent: bool) -> (String, Arc<Mutex<Vec<String>>>) {
        use std::io::{BufRead, BufReader, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/audio", server.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let ranges = seen.clone();
        std::thread::spawn(move || {
            let mut kept = Vec::new();
            for (i, stream) in server.incoming().flatten().enumerate() {
                let mut from = 0;
                for line in BufReader::new(&stream).lines().map_while(Result::ok) {
                    if line.is_empty() {
                        break;
                    }
                    if let Some(range) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
                        from = range.trim_end_matches('-').parse().unwrap();
                        ranges.lock().unwrap().push(range.to_string());
                    }
                }
                let data = &body[from..];
                let send = if i == 0 { &data[..cut] } else { data };
                let head = format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {from}-{}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len() - 1,
                    body.len(),
                    data.len()
                );
                let _ = (&stream).write_all(head.as_bytes());
                let _ = (&stream).write_all(send);
                if silent && i == 0 {
                    kept.push(stream);
                }
            }
        });
        (url, seen)
    }

    #[test]
    fn warmup_and_playback_share_one_client_token_request() {
        let sp = SpClient::new(ApiClient::new(""));
        sp.invalidate_client_token();
        let requests = std::sync::atomic::AtomicUsize::new(0);
        let fetch = || async {
            requests.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            tokio::task::yield_now().await;
            Ok("synthetic".into())
        };
        let rt = tokio::runtime::Builder::new_current_thread().build().unwrap();
        let (first, second) = rt.block_on(async {
            tokio::join!(sp.cached_or_fetch(fetch()), sp.cached_or_fetch(fetch()))
        });
        sp.invalidate_client_token();
        assert_eq!(first.unwrap(), second.unwrap());
        assert_eq!(requests.into_inner(), 1);
    }

    #[test]
    fn cdn_rate_limit_stops_retries() {
        use std::io::{BufRead, BufReader, Write};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/audio", server.local_addr().unwrap());
        let worker = std::thread::spawn(move || {
            let (mut s, _) = server.accept().unwrap();
            for line in BufReader::new(&s).lines() {
                if line.unwrap().is_empty() {
                    break;
                }
            }
            s.write_all(b"HTTP/1.1 429 Too Many Requests\r\nRetry-After: 90\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
        });
        let (tx, _rx) = tokio::sync::mpsc::channel(CHUNKS_AHEAD);
        let sp = SpClient::new(ApiClient::new("test"));
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let error = rt.block_on(sp.download_from(&[&url], tx)).unwrap_err();
        worker.join().unwrap();
        assert_eq!(error.retry_after(), Some(Duration::from_secs(90)));
    }

    #[test]
    fn an_interrupted_download_continues_where_it_stopped() {
        let body: Vec<u8> = (0..300_000u32).map(|i| (i * 3) as u8).collect();
        let (url, seen) = flaky_server(body.clone(), 120_000);
        let sp = SpClient::new(ApiClient::new("test"));
        let (tx, mut rx) = tokio::sync::mpsc::channel(CHUNKS_AHEAD);
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let read = async {
            let mut got = Vec::new();
            while let Some(Chunk::Data(data)) = rx.recv().await {
                got.extend(data);
            }
            got
        };
        let urls = [url.as_str()];
        let (done, got) = rt.block_on(async { tokio::join!(sp.download_from(&urls, tx), read) });
        done.unwrap();
        assert!(got == body);
        assert_eq!(*seen.lock().unwrap(), ["0-", "120000-"]);
    }

    #[test]
    fn a_download_goes_on_when_its_connection_falls_silent() {
        let body: Vec<u8> = (0..300_000u32).map(|i| (i * 3) as u8).collect();
        for cut in [120_000, 0] {
            let (url, seen) = ending_server(body.clone(), cut, true);
            let sp = SpClient::new(ApiClient::new("test"));
            let (tx, mut rx) = tokio::sync::mpsc::channel(CHUNKS_AHEAD);
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let read = async {
                let mut got = Vec::new();
                while let Some(Chunk::Data(data)) = rx.recv().await {
                    got.extend(data);
                }
                got
            };
            let urls = [url.as_str()];
            let both = async { tokio::join!(sp.download_from(&urls, tx), read) };
            let ended = rt.block_on(async { tokio::time::timeout(Duration::from_secs(20), both).await });
            let (done, got) = ended.expect("silence without an end");
            done.unwrap();
            assert!(got == body);
            assert_eq!(*seen.lock().unwrap(), ["0-".to_owned(), format!("{cut}-")]);
        }
    }

    #[test]
    fn a_download_waits_for_the_decryption_instead_of_filling_memory() {
        let body: Vec<u8> = (0..12_000_000u32).map(|i| (i * 7) as u8).collect();
        let (url, _) = flaky_server(body.clone(), body.len());
        let sp = SpClient::new(ApiClient::new("test"));
        let (tx, mut rx) = tokio::sync::mpsc::channel(CHUNKS_AHEAD);
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
        rt.block_on(async {
            let download = tokio::spawn(async move { sp.download_from(&[&url], tx).await });
            while rx.len() < CHUNKS_AHEAD {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            assert!(!download.is_finished());
            let mut got = Vec::new();
            while let Some(Chunk::Data(data)) = rx.recv().await {
                got.extend(data);
            }
            download.await.unwrap().unwrap();
            assert!(got == body);
        });
    }
}
