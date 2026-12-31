//! Loads the songs of the service for our own player: what is asked for, the download and the folder of songs are ours.
//! What a file is locked with is not: [`BorrowedLicense`] hands that to the borrowed code and gets back what opens it.

use crate::formats::{lower, tag, Formats};
use crate::service::{BorrowedGrowing, FetchedFiles, FileEntry, LoadError, ServiceBackend, StreamReady, TrackLoudness};
use gravify_api::{loading, ApiError, AudioFile, AudioFormat, SecretString, SongRequests};
use gravify_audio::download::{download, Failure, Http};
use gravify_audio::songs::Arrival;
use gravify_audio::stream::Later;
use gravify_audio::{Levels, SongLevel, Songs};
use gravify_state::settings::AudioQuality;
use rustify_audio::GrowingAudio;
use rustify_core::spclient::{self, Chunk, Chunks};
use rustify_core::{ApiClient, AuthSession, SpClient, SpotifyError};
use std::collections::VecDeque;
use std::future::Future;
use std::path::PathBuf;
use std::pin::{pin, Pin};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;

/// Parts of a file that wait to be opened. A fast connection would put all of a long song into memory.
const WAITING: usize = 32;
/// Songs without a place on the disk that stay in memory.
const IN_MEMORY: usize = 3;
const IN_MEMORY_BYTES: u64 = 12 << 20;
/// When the service wants to be left alone and does not say how long.
const REST: Duration = Duration::from_secs(30);

/// Opens a file while it arrives. Runs on a thread that may wait.
pub type Opener = Box<dyn FnOnce(Chunks, &GrowingAudio) -> Result<(), LoadError> + Send>;

/// Why there is no license.
pub struct Refusal {
    pub why: LoadError,
    /// The same question may be answered a moment later.
    pub passes: bool,
}

/// Who is asked before a file can be opened.
pub trait License: Send + Sync + 'static {
    fn ask(&self, file_id: String, client_token: SecretString) -> Later<Result<Opener, Refusal>>;
    /// How long nobody may be asked.
    fn rest(&self) -> Option<Duration>;
}

pub struct BorrowedLicense(SpClient);

impl BorrowedLicense {
    pub fn new(session: &AuthSession, device_id: &str) -> Self {
        Self(SpClient::with_device_id(ApiClient::from_session(session), device_id.to_owned()))
    }
}

impl License for BorrowedLicense {
    fn ask(&self, file_id: String, client_token: SecretString) -> Later<Result<Opener, Refusal>> {
        let service = self.0.clone();
        Box::pin(async move {
            let open = service.open_file(&file_id, client_token.expose()).await.map_err(|e| {
                let passes = e.status_code().map_or(matches!(e, SpotifyError::Http(_)), loading::status_passes);
                Refusal { why: refusal(e), passes }
            })?;
            let open: Opener = Box::new(move |chunks, audio| open(chunks, audio).map_err(refusal));
            Ok(open)
        })
    }

    fn rest(&self) -> Option<Duration> {
        spclient::license_rest()
    }
}

/// What the server wrote is left out: nobody knows what is in it.
fn refusal(e: SpotifyError) -> LoadError {
    let rest = e.retry_after().or_else(spclient::license_rest).unwrap_or(REST);
    match (e.status_code(), e) {
        (Some(401), _) => LoadError::Unauthorized("no license without a new sign-in".into()),
        (Some(403), _) => LoadError::Restricted("the license was refused".into()),
        (Some(404), _) => LoadError::Unavailable("there is no license".into()),
        (Some(429), _) => LoadError::RateLimited { rest, message: "too many licenses".into() },
        (Some(200), _) => LoadError::Other("the answer is no license".into()),
        (Some(status), _) => LoadError::Other(format!("the license was answered with {status}")),
        (_, SpotifyError::Http(e)) => LoadError::Network(e.without_url().to_string()),
        (_, SpotifyError::Io(e)) => LoadError::Network(e.to_string()),
        (_, e) => LoadError::Other(e.to_string()),
    }
}

/// Songs of which there is no file, the one that was used last at the end.
#[derive(Default)]
struct Memory(VecDeque<Kept>);

struct Kept {
    quality: &'static str,
    name: String,
    audio: Arc<GrowingAudio>,
}

impl Memory {
    fn at(&self, quality: &str, name: &str) -> Option<usize> {
        self.0.iter().position(|kept| kept.quality == quality && kept.name == name)
    }

    fn take(&mut self, quality: &str, name: &str) -> Option<Arc<GrowingAudio>> {
        let at = self.at(quality, name)?;
        self.0.make_contiguous()[at..].rotate_left(1);
        self.0.back().map(|kept| kept.audio.clone())
    }

    fn put(&mut self, quality: &'static str, name: &str, audio: Arc<GrowingAudio>) {
        let mut room = IN_MEMORY_BYTES;
        let Some(left) = room.checked_sub(audio.len()) else { return };
        room = left;
        if let Some(old) = self.at(quality, name) {
            self.0.remove(old);
        }
        // From the newest back, as many as there is room for beside this one.
        let stay = self.0.iter().rev().take(IN_MEMORY - 1).take_while(|kept| {
            let left = room.checked_sub(kept.audio.len());
            room = left.unwrap_or(room);
            left.is_some()
        });
        let gone = self.0.len() - stay.count();
        self.0.drain(..gone);
        self.0.push_back(Kept { quality, name: name.to_owned(), audio });
    }
}

/// The file of a song on its way. Nothing is asked for before somebody waits for it.
struct Download<'a> {
    running: Pin<Box<dyn Future<Output = Result<(), LoadError>> + Send + 'a>>,
    ended: Option<Result<(), LoadError>>,
}

impl<'a> Download<'a> {
    fn new(running: impl Future<Output = Result<(), LoadError>> + Send + 'a) -> Self {
        Self { running: Box::pin(running), ended: None }
    }

    /// Goes on while something else is waited for.
    async fn beside<T>(&mut self, other: impl Future<Output = T>) -> T {
        let mut other = pin!(other);
        loop {
            tokio::select! {
                done = &mut other => return done,
                end = &mut self.running, if self.ended.is_none() => self.ended = Some(end),
            }
        }
    }

    async fn end(self) -> Result<(), LoadError> {
        match self.ended {
            Some(end) => end,
            None => self.running.await,
        }
    }
}

/// A file that there is a license for.
struct Allowed<'a> {
    download: Download<'a>,
    chunks: Chunks,
    open: Opener,
}

/// A song that is written while others read it.
struct Filling {
    audio: Arc<GrowingAudio>,
    /// Where it stays. Without it the song is in memory.
    place: Option<Arrival>,
}

impl Filling {
    fn new(place: Option<Arrival>) -> Self {
        match place.and_then(|place| Some((place.file().ok()?, place))) {
            Some((file, place)) => Self { audio: GrowingAudio::in_file(file), place: Some(place) },
            None => Self { audio: GrowingAudio::in_memory(), place: None },
        }
    }

    /// All of it is there. Answers with the song if it has no place on the disk.
    fn done(mut self) -> Option<Arc<GrowingAudio>> {
        self.audio.finish();
        let kept = self.place.take().is_some_and(|place| place.keep().is_ok());
        (!kept).then(|| self.audio.clone())
    }
}

impl Drop for Filling {
    fn drop(&mut self) {
        // Whoever still reads it learns that no more comes. Of a song that is complete this changes nothing.
        self.audio.fail("nobody loads it any more");
    }
}

/// What one song is asked for with, whichever of its releases plays.
struct Wish {
    /// It is kept under this.
    name: String,
    /// It stays the same for this song, whatever is chosen meanwhile.
    quality: AudioQuality,
    /// Taken as soon as the song can be heard.
    ready: Option<StreamReady>,
}

/// The client token of one release, which may be replaced once.
struct Pass {
    token: SecretString,
    replaced: bool,
}

struct Inner {
    requests: SongRequests,
    http: Http,
    license: Box<dyn License>,
    songs: Songs,
    levels: Levels,
    formats: Formats,
    /// The chosen quality, and how many steps below it a slow connection asks.
    quality: Mutex<(AudioQuality, u8)>,
    memory: Mutex<Memory>,
}

pub struct Loader(Arc<Inner>);

fn lock<T>(of: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

impl Loader {
    /// `account` tells apart what the service allows.
    pub fn new(
        requests: SongRequests,
        license: impl License,
        dir: impl Into<PathBuf>,
        limit: u64,
        account: Option<&str>,
    ) -> Self {
        let songs = Songs::new(dir, limit);
        let levels = Levels::open(songs.dir().join("loudness.tsv"));
        let formats = Formats::open(songs.dir(), account);
        let license = Box::new(license);
        let http = Http::new(requests.http().clone(), requests.more_http());
        Self(Arc::new(Inner {
            requests,
            http,
            license,
            songs,
            levels,
            formats,
            quality: Default::default(),
            memory: Default::default(),
        }))
    }

    /// Fetches what the first song would wait for otherwise.
    pub fn warm_up(&self, tokio: &tokio::runtime::Handle) {
        let requests = self.0.requests.clone();
        tokio.spawn(async move { drop(requests.client_token().await) });
    }
}

impl Inner {
    fn quality(&self) -> AudioQuality {
        let (chosen, steps) = *lock(&self.quality);
        (0..steps).fold(chosen, |q, _| lower(q))
    }

    /// Under what a song may lie on the disk. The smaller one counts while the connection is slow.
    fn tags(&self) -> Vec<&'static str> {
        let chosen = lock(&self.quality).0;
        let mut tags = vec![tag(chosen), tag(self.quality())];
        tags.dedup();
        tags
    }

    fn failed(&self, e: ApiError) -> LoadError {
        match e {
            ApiError::Unauthorized => LoadError::Unauthorized(e.to_string()),
            ApiError::Forbidden { .. } => LoadError::Restricted(e.to_string()),
            ApiError::HttpStatus { status: 404, .. } => LoadError::Unavailable(e.to_string()),
            ApiError::RateLimited { retry_after } => self.busy(retry_after),
            ApiError::HttpStatus { .. } | ApiError::Decode(_) | ApiError::InvalidInput(_) => {
                LoadError::Other(e.to_string())
            }
            // Also when there is no access token: that needs the network.
            e => LoadError::Network(e.to_string()),
        }
    }

    fn busy(&self, rest: Option<Duration>) -> LoadError {
        let rest = rest.or_else(|| self.license.rest()).unwrap_or(REST);
        LoadError::RateLimited { rest, message: "too many requests".into() }
    }

    async fn files(&self, uri: &str) -> Result<FetchedFiles, LoadError> {
        let offer = self.requests.files(uri).await.map_err(|e| self.failed(e))?;
        FetchedFiles::from_offer(&offer).ok_or_else(|| LoadError::Unavailable("it has no files".into()))
    }

    async fn client_token(&self) -> Result<SecretString, LoadError> {
        self.requests.client_token().await.map_err(|e| self.failed(e))
    }

    /// The bytes of a file as the service has them.
    async fn load(&self, file: &FileEntry, to: mpsc::Sender<Chunk>) -> Result<(), LoadError> {
        let file = AudioFile { id: file.file_id.clone(), format: AudioFormat::from_number(file.format) };
        let urls = self.requests.addresses(&file).await.map_err(|e| self.failed(e))?;
        let give = |part| {
            let to = to.clone();
            async move { to.send(Chunk::Data(part)).await.is_ok() }
        };
        download(&self.http, &urls, give).await.map_err(|e| match e {
            Failure::Busy(until) => self.busy(until.as_deref().and_then(loading::retry_after)),
            Failure::Status(401) => LoadError::Unauthorized("the server wants a sign-in".into()),
            Failure::Status(403) => LoadError::Restricted("the address of the file is not valid any more".into()),
            Failure::Status(404) | Failure::NoAddress => LoadError::Unavailable("the file is not there".into()),
            Failure::Status(status) => LoadError::Other(format!("the server of the file answered {status}")),
            Failure::WrongPart => LoadError::Other("the server sent another part of the file".into()),
            Failure::Broken(why) => LoadError::Network(why),
        })?;
        // Without this a file that was cut could pass for a whole one.
        let _ = to.send(Chunk::End).await;
        Ok(())
    }

    /// `name` is what the song is kept under, whichever release plays.
    async fn song(
        &self,
        uri: &str,
        name: &str,
        files: Option<Result<FetchedFiles, LoadError>>,
        ready: StreamReady,
    ) -> Result<(), LoadError> {
        let mut wish = Wish { name: name.to_owned(), quality: self.quality(), ready: Some(ready) };
        let kept = lock(&self.memory).take(tag(wish.quality), name);
        if let Some(audio) = kept {
            self.play(&mut wish, uri, audio);
            return Ok(());
        }
        let end = self.release(uri, files, &mut wish).await;
        match end {
            Err(LoadError::Restricted(_)) if wish.ready.is_some() => {}
            end => return end,
        }
        // Whoever is told to wait does not go on with the next release.
        let others = match self.requests.other_releases(uri).await {
            Err(ApiError::RateLimited { retry_after }) => return Err(self.busy(retry_after)),
            others => others.unwrap_or_default(),
        };
        for other in others {
            match self.requests.same_recording(uri, &other).await {
                Ok(false) => continue,
                Err(ApiError::RateLimited { retry_after }) => return Err(self.busy(retry_after)),
                // The service named it, so only a clear no counts.
                Ok(true) | Err(_) => {}
            }
            let tried = self.release(&other, None, &mut wish).await;
            if matches!(tried, Ok(()) | Err(LoadError::RateLimited { .. })) {
                return tried;
            }
        }
        end
    }

    fn play(&self, wish: &mut Wish, uri: &str, audio: Arc<GrowingAudio>) {
        if let Some(ready) = wish.ready.take() {
            let level = self.levels.get(&wish.name).or_else(|| self.levels.get(uri));
            ready(Arc::new(BorrowedGrowing(audio)), level.map(Into::into));
        }
    }

    /// While the license rests nobody is asked for anything.
    fn may_ask(&self) -> Result<(), LoadError> {
        self.license.rest().map_or(Ok(()), |rest| Err(self.busy(Some(rest))))
    }

    async fn release(
        &self,
        uri: &str,
        files: Option<Result<FetchedFiles, LoadError>>,
        wish: &mut Wish,
    ) -> Result<(), LoadError> {
        self.may_ask()?;
        let (files, token) = match files {
            // Whatever has no name of its own may have been the connection.
            Some(Err(LoadError::Other(why))) => return Err(LoadError::Network(why)),
            Some(files) => (files?, self.client_token().await?),
            None => {
                let (files, token) = tokio::join!(self.files(uri), self.client_token());
                (files?, token?)
            }
        };
        if let Some(level) = files.loudness.and_then(TrackLoudness::level) {
            self.levels.note(&wish.name, level);
        }
        let files = self.formats.order(wish.quality, files.entries);
        if files.is_empty() {
            return Err(LoadError::Other("no file of the chosen quality".into()));
        }
        let mut pass = Pass { token, replaced: false };
        // When all of them were refused, that may be the fault of the access token.
        if self.first_allowed(uri, &files, &mut pass, wish).await?
            || self.requests.renew_access().await && self.first_allowed(uri, &files, &mut pass, wish).await?
        {
            return Ok(());
        }
        Err(LoadError::Restricted("the license was refused".into()))
    }

    /// Loads the first of the files that there is a license for. `false` when every one was refused.
    async fn first_allowed(
        &self,
        uri: &str,
        files: &[FileEntry],
        pass: &mut Pass,
        wish: &mut Wish,
    ) -> Result<bool, LoadError> {
        let mut refused = Vec::new();
        for file in files {
            if let Some(allowed) = self.licensed(file, pass).await? {
                self.formats.learn(file.format, &refused);
                let place = self.songs.begin(&wish.name, file.format, tag(wish.quality));
                return self.fill(uri, allowed, place.ok(), wish).await.map(|()| true);
            }
            refused.push(file.format);
        }
        Ok(false)
    }

    /// Asks a second time when that may help. A download beside it goes on meanwhile.
    async fn ask_license(&self, file_id: &str, token: &SecretString) -> Result<Opener, LoadError> {
        let ask = || self.license.ask(file_id.to_owned(), token.clone());
        let end = match ask().await {
            Err(Refusal { passes: true, .. }) => {
                tokio::time::sleep(loading::PAUSE).await;
                self.may_ask()?;
                ask().await
            }
            end => end,
        };
        end.map_err(|refusal| refusal.why)
    }

    /// `None` when there is no license for this file.
    async fn licensed<'a>(&'a self, file: &'a FileEntry, pass: &mut Pass) -> Result<Option<Allowed<'a>>, LoadError> {
        loop {
            // Another song may have been told to wait while this one was on its way.
            self.may_ask()?;
            let (to, chunks) = mpsc::channel(WAITING);
            let mut download = Download::new(self.load(file, to));
            let asking = self.ask_license(&file.file_id, &pass.token);
            // A license that will most likely come does not have to be waited for.
            let answer = match self.formats.granted(file.format) {
                true => download.beside(asking).await,
                false => asking.await,
            };
            match answer {
                Ok(open) => return Ok(Some(Allowed { download, chunks, open })),
                Err(LoadError::Restricted(_)) => return Ok(None),
                Err(LoadError::Unauthorized(_)) if !pass.replaced => drop(download),
                Err(e) => return Err(e),
            }
            pass.replaced = true;
            pass.token = self.requests.replace_client_token(&pass.token).await.map_err(|e| self.failed(e))?;
        }
    }

    /// The song can be heard from the first bytes on, and is kept when the last ones are there.
    async fn fill(
        &self,
        uri: &str,
        Allowed { download, chunks, open }: Allowed<'_>,
        place: Option<Arrival>,
        wish: &mut Wish,
    ) -> Result<(), LoadError> {
        let song = Filling::new(place);
        self.play(wish, uri, song.audio.clone());
        let to = song.audio.clone();
        let opening = tokio::task::spawn_blocking(move || open(chunks, &to));
        let loaded = download.end().await;
        // When both went wrong, the download was the reason.
        let opened = opening.await.unwrap_or_else(|e| Err(LoadError::Other(e.to_string())));
        if let Err(e) = loaded.and(opened) {
            song.audio.fail(e.to_string());
            return Err(e);
        }
        if let Some(audio) = song.done() {
            lock(&self.memory).put(tag(wish.quality), &wish.name, audio);
        }
        Ok(())
    }
}

impl ServiceBackend for Loader {
    fn has_cached(&self, uri: &str) -> bool {
        self.0.songs.open(uri, &self.0.tags()).is_some()
    }

    fn open_cached(&self, uri: &str) -> Option<(std::fs::File, Option<TrackLoudness>)> {
        let (_, file) = self.0.songs.open(uri, &self.0.tags())?;
        self.0.songs.touch(uri, &self.0.tags());
        Some((file, self.known_loudness(uri)))
    }

    fn remove_cached(&self, uri: &str) {
        self.0.songs.remove(uri, &self.0.tags());
    }

    fn resolve_relink(&self, uri: &str) -> Later<Result<Option<String>, LoadError>> {
        let (inner, uri) = (self.0.clone(), uri.to_owned());
        Box::pin(async move { inner.requests.stand_in(&uri).await.map_err(|e| inner.failed(e)) })
    }

    fn fetch_files(&self, uri: &str) -> Later<Result<FetchedFiles, LoadError>> {
        let (inner, uri) = (self.0.clone(), uri.to_owned());
        Box::pin(async move { inner.files(&uri).await })
    }

    fn stream(
        &self,
        resolved_uri: String,
        cache_uri: String,
        prefetched: Option<Result<FetchedFiles, LoadError>>,
        on_ready: StreamReady,
    ) -> Later<Result<(), LoadError>> {
        let inner = self.0.clone();
        Box::pin(async move { inner.song(&resolved_uri, &cache_uri, prefetched, on_ready).await })
    }

    fn rest(&self) -> Option<Duration> {
        self.0.license.rest()
    }

    fn set_quality(&self, quality: AudioQuality) {
        let before = std::mem::replace(&mut lock(&self.0.quality).0, quality);
        if before != quality {
            lock(&self.0.memory).0.clear();
        }
    }

    fn effective_quality(&self) -> AudioQuality {
        self.0.quality()
    }

    fn ask_for_less(&self, steps: u8) {
        lock(&self.0.quality).1 = steps;
    }

    fn set_cache_limit(&self, bytes: u64) {
        // At once, so that of two changes the last one holds.
        self.0.songs.set_limit(bytes);
        let songs = self.0.songs.clone();
        std::thread::spawn(move || songs.make_room());
    }

    fn known_loudness(&self, uri: &str) -> Option<TrackLoudness> {
        self.0.levels.get(uri).map(Into::into)
    }

    fn note_loudness(&self, uri: &str, loudness: TrackLoudness) {
        if let Some(level) = loudness.level() {
            self.0.levels.note(uri, level);
        }
    }
}

impl From<SongLevel> for TrackLoudness {
    fn from(level: SongLevel) -> Self {
        Self { song: level.song, album: level.album }
    }
}

impl TrackLoudness {
    /// `None` when the numbers make no sense.
    fn level(self) -> Option<SongLevel> {
        SongLevel::new(Some(self.song), self.album)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn audio(bytes: usize) -> Arc<GrowingAudio> {
        let audio = GrowingAudio::in_memory();
        audio.push(&vec![0; bytes]).unwrap();
        audio.finish();
        audio
    }

    #[test]
    fn three_songs_stay_in_memory_each_in_its_quality() {
        let mut memory = Memory::default();
        for name in ["a", "b", "c"] {
            memory.put("high", name, audio(100));
        }
        assert!(memory.take("high", "a").is_some() && memory.take("low", "b").is_none());
        memory.put("high", "d", audio(100));
        assert!(memory.take("high", "b").is_none(), "used longest ago");
        memory.put("high", "e", audio(IN_MEMORY_BYTES as usize - 150));
        assert!(memory.take("high", "c").is_none() && memory.take("high", "a").is_none());
        assert!(memory.take("high", "d").is_some() && memory.take("high", "e").is_some());
        memory.put("high", "f", audio(IN_MEMORY_BYTES as usize + 1));
        assert!(memory.take("high", "f").is_none() && memory.0.len() == 2);
    }

    /// The error ends up in the interface and in logs.
    #[test]
    fn what_the_license_server_wrote_is_not_passed_on() {
        for status in [200, 400, 401, 403, 404, 500, 503] {
            let why = refusal(SpotifyError::Status { status, body: "key/0a1b2c of somebody".into() });
            assert!(!why.to_string().contains("0a1b2c"), "{why}");
        }
    }
}
