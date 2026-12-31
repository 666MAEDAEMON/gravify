//! The loader that our own player used before it had one of its own. It is what `loader.rs` is measured against.

use gravify_audio::stream::Later;
use gravify_audio::Loudness;
use gravify_engine::service::{
    BorrowedGrowing, FetchedFiles, FileEntry, LoadError, ServiceBackend, StreamReady, TrackLoudness,
};
use gravify_state::settings::AudioQuality;
use rustify_audio::GrowingAudio;
use rustify_core::loudness::Levels;
use rustify_core::spclient::{self, AudioFileEntry};
use rustify_core::{ApiClient, AudioCache, AuthSession, SongLoudness, SpClient, SpotifyError};
use std::io;
use std::sync::Arc;
use std::time::Duration;

fn level(l: SongLoudness) -> TrackLoudness {
    let to = |v: rustify_core::Loudness| Loudness { integrated: v.level, peak: v.peak };
    TrackLoudness { song: to(l.song), album: l.album.map(to) }
}

fn to_borrowed(l: TrackLoudness) -> Option<SongLoudness> {
    let song = rustify_core::Loudness::new(l.song.integrated, l.song.peak)?;
    let album = l.album.and_then(|a| rustify_core::Loudness::new(a.integrated, a.peak));
    Some(SongLoudness { song, album })
}

fn to_borrowed_quality(q: AudioQuality) -> spclient::AudioQuality {
    match q {
        AudioQuality::Automatic => spclient::AudioQuality::Auto,
        AudioQuality::Low => spclient::AudioQuality::Low,
        AudioQuality::Normal => spclient::AudioQuality::Normal,
        AudioQuality::High => spclient::AudioQuality::High,
        AudioQuality::VeryHigh => spclient::AudioQuality::VeryHigh,
        AudioQuality::Lossless => spclient::AudioQuality::Lossless,
    }
}

fn from_borrowed_quality(q: spclient::AudioQuality) -> AudioQuality {
    match q {
        spclient::AudioQuality::Auto => AudioQuality::Automatic,
        spclient::AudioQuality::Low => AudioQuality::Low,
        spclient::AudioQuality::Normal => AudioQuality::Normal,
        spclient::AudioQuality::High => AudioQuality::High,
        spclient::AudioQuality::VeryHigh => AudioQuality::VeryHigh,
        spclient::AudioQuality::Lossless => AudioQuality::Lossless,
    }
}

fn map_error(err: SpotifyError) -> LoadError {
    match err {
        SpotifyError::MissingToken => LoadError::Unauthorized("missing access token".into()),
        SpotifyError::RateLimited { retry_after, body } => LoadError::RateLimited {
            rest: retry_after.or_else(spclient::license_rest).unwrap_or(Duration::from_secs(30)),
            message: body,
        },
        SpotifyError::Status { status: 401, body } => LoadError::Unauthorized(body),
        SpotifyError::Status { status: 403, body } => LoadError::Restricted(body),
        SpotifyError::Status { status: 404, body } => LoadError::Unavailable(body),
        SpotifyError::Status { status: 429, body } => {
            LoadError::RateLimited { rest: spclient::license_rest().unwrap_or(Duration::from_secs(30)), message: body }
        }
        SpotifyError::Status { status, body } => {
            if body.contains("no audio files") {
                LoadError::Unavailable(body)
            } else {
                LoadError::Other(format!("http status {status}: {body}"))
            }
        }
        SpotifyError::Http(e) => LoadError::Network(e.without_url().to_string()),
        SpotifyError::Io(e) if e.kind() == io::ErrorKind::TimedOut => LoadError::TimedOut,
        SpotifyError::Io(e) => LoadError::Network(e.to_string()),
        SpotifyError::Json(e) => LoadError::Other(e.to_string()),
    }
}

fn map_load_error_to_borrowed(err: LoadError) -> SpotifyError {
    match err {
        LoadError::Restricted(body) => SpotifyError::Status { status: 403, body },
        LoadError::RateLimited { rest, message } => {
            SpotifyError::RateLimited { retry_after: Some(rest), body: message }
        }
        LoadError::Unavailable(body) => SpotifyError::Status { status: 404, body },
        LoadError::Unauthorized(body) => SpotifyError::Status { status: 401, body },
        LoadError::TimedOut => SpotifyError::Io(io::Error::new(io::ErrorKind::TimedOut, "track load timed out")),
        LoadError::Network(msg) | LoadError::Other(msg) => SpotifyError::Io(io::Error::other(msg)),
    }
}

/// Real backend delegating to the borrowed `SpClient` and shared `AudioCache`.
pub struct BorrowedBackend {
    sp: SpClient,
    cache: AudioCache,
    levels: Arc<Levels>,
}

impl BorrowedBackend {
    pub fn new(session: AuthSession, cache: AudioCache, device_id: String, account: Option<&str>) -> Self {
        if let Some(account) = account.filter(|a| !a.is_empty()) {
            spclient::restore_format_access(cache.dir(), account);
        }
        let sp = SpClient::with_device_id(ApiClient::from_session(&session), device_id);
        let levels = cache.levels();
        Self { sp, cache, levels }
    }

    /// Pre-warms the client token in the background, like `borrowed/rustify-player` does at start.
    pub fn warm_up(&self, tokio: &tokio::runtime::Handle) {
        let sp = self.sp.clone();
        tokio.spawn(async move {
            sp.warm_up().await;
        });
    }
}

impl ServiceBackend for BorrowedBackend {
    fn has_cached(&self, uri: &str) -> bool {
        self.cache.open(uri).is_some()
    }

    fn open_cached(&self, uri: &str) -> Option<(std::fs::File, Option<TrackLoudness>)> {
        let (_, file) = self.cache.open(uri)?;
        self.cache.touch(uri);
        let loudness = self.levels.get(uri).map(level);
        Some((file, loudness))
    }

    fn remove_cached(&self, uri: &str) {
        self.cache.remove(uri);
    }

    fn resolve_relink(&self, uri: &str) -> Later<Result<Option<String>, LoadError>> {
        let (sp, uri) = (self.sp.clone(), uri.to_owned());
        Box::pin(async move { sp.resolved_track_uri(&uri).await.map_err(map_error) })
    }

    fn fetch_files(&self, uri: &str) -> Later<Result<FetchedFiles, LoadError>> {
        let (sp, uri) = (self.sp.clone(), uri.to_owned());
        Box::pin(async move {
            let (entries, loudness) = sp.audio_files_for_track(&uri).await.map_err(map_error)?;
            let entries = entries.into_iter().map(|e| FileEntry { file_id: e.file_id, format: e.format }).collect();
            Ok(FetchedFiles { entries, loudness: loudness.map(level) })
        })
    }

    fn stream(
        &self,
        resolved_uri: String,
        cache_uri: String,
        prefetched: Option<Result<FetchedFiles, LoadError>>,
        on_ready: StreamReady,
    ) -> Later<Result<(), LoadError>> {
        let (sp, cache, levels) = (self.sp.clone(), self.cache.clone(), self.levels.clone());
        Box::pin(async move {
            let files = prefetched.map(|res| match res {
                Ok(f) => Ok((
                    f.entries.into_iter().map(|e| AudioFileEntry { file_id: e.file_id, format: e.format }).collect(),
                    f.loudness.and_then(to_borrowed),
                )),
                Err(e) => Err(map_load_error_to_borrowed(e)),
            });
            let (c_uri, r_uri) = (cache_uri.clone(), resolved_uri.clone());
            let ready = move |_format: u32, audio: Arc<GrowingAudio>| {
                let loudness = levels.get(&c_uri).or_else(|| levels.get(&r_uri)).map(level);
                on_ready(Arc::new(BorrowedGrowing(audio)), loudness);
            };
            sp.stream_audio_under_with(&resolved_uri, &cache_uri, Some(&cache), ready, files)
                .await
                .map(|_| ())
                .map_err(map_error)
        })
    }

    fn rest(&self) -> Option<Duration> {
        spclient::license_rest()
    }

    fn set_quality(&self, quality: AudioQuality) {
        spclient::set_audio_quality(to_borrowed_quality(quality));
    }

    fn effective_quality(&self) -> AudioQuality {
        from_borrowed_quality(spclient::audio_quality())
    }

    fn ask_for_less(&self, steps: u8) {
        spclient::ask_for_less(steps);
    }

    fn set_cache_limit(&self, bytes: u64) {
        let cache = self.cache.clone();
        std::thread::spawn(move || cache.set_limit(bytes));
    }

    fn known_loudness(&self, uri: &str) -> Option<TrackLoudness> {
        self.levels.get(uri).map(level)
    }

    fn note_loudness(&self, uri: &str, loudness: TrackLoudness) {
        if let Some(l) = to_borrowed(loudness) {
            self.levels.note(uri, l);
        }
    }
}
