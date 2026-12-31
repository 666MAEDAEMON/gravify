//! Looks for a newer version, loads and checks it, and leaves it ready beside the running one. All on a thread of its
//! own, which starts nothing and draws nothing.

use crate::feed::{File, Release, Source, LONGEST_ANSWER};
use crate::folder::{Folder, Ready, Seen, State};
use crate::package::{hex, sum, Feed, Manifest, Part, Refused};
use crate::version::{Channel, Version};
use reqwest::header::{ETAG, IF_NONE_MATCH, RANGE, RETRY_AFTER};
use reqwest::{redirect, Client, ClientBuilder, Response, StatusCode};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};
use tokio::sync::mpsc;

const HOUR: Duration = Duration::from_secs(3600);
/// After a look that failed. Then once per hour as usual.
const AGAIN: [Duration; 3] = [Duration::from_secs(60), Duration::from_secs(300), Duration::from_secs(1200)];
/// The clock of a computer that was asleep has moved on further than ours. This is how often they are compared.
const NAP: Duration = Duration::from_secs(300);
/// The network needs a moment after waking up.
const AWAKE: Duration = Duration::from_secs(5);
/// How long the end of the program waits for the thread.
const LAST_WORDS: Duration = Duration::from_secs(1);
/// In the background a download leaves most of the line to the music.
const GENTLE: u64 = 3 << 20;

/// How long a server may stay silent.
#[derive(Clone, Copy, Debug)]
pub struct Patience {
    pub connect: Duration,
    pub silence: Duration,
}

impl Default for Patience {
    fn default() -> Self {
        Self { connect: Duration::from_secs(10), silence: Duration::from_secs(15) }
    }
}

/// Everything the updater has to know about the program it belongs to.
pub struct Setup {
    /// The file that is replaced.
    pub exe: PathBuf,
    pub folder: Folder,
    pub current: Version,
    /// `None` when this copy is not replaced: it only learns of new versions.
    pub platform: Option<&'static str>,
    pub source: Source,
    pub key: [u8; 32],
    pub channel: Channel,
    /// Looks without being asked.
    pub automatic: bool,
    pub patience: Patience,
    /// Makes the client with the proxy that the user has chosen.
    pub client: fn() -> ClientBuilder,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// No answer.
    Offline,
    /// GitHub wants fewer questions from this address.
    TooOften,
    Server,
    /// What arrived is not what was published.
    Damaged,
    NoSpace,
    /// The folder of the program cannot be written.
    Locked,
    /// It has been put in place before and did not come up.
    DidNotStart,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    /// Nothing newer is known.
    #[default]
    Current,
    Looking,
    Loading {
        version: Version,
        percent: u8,
    },
    /// Checked, and waiting for the next start.
    Ready(Version),
    /// There is a newer version, but this copy cannot replace itself.
    Page {
        version: Version,
        url: String,
    },
    Trouble(Trouble),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub phase: Phase,
    /// The last answer, in seconds since 1970.
    pub checked: Option<u64>,
}

/// What a start does before the window opens. Decided without the network.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AtStart {
    /// The newer program is here already.
    Swap(Ready),
    /// A newer version is known and has to be loaded.
    Load(Version),
    Open,
}

impl Setup {
    pub fn at_start(&self) -> AtStart {
        let Some(platform) = self.platform.filter(|_| self.automatic) else { return AtStart::Open };
        let state = self.folder.state();
        // The files are only looked at when they may be needed: this happens at every start.
        let Some(release) = self.offered(&state).filter(|r| self.may_install(&state, &r.version)) else {
            return AtStart::Open;
        };
        if let Some(ready) = self.folder.ready(&self.exe, &self.key, platform).filter(|r| r.version == release.version)
        {
            return AtStart::Swap(ready);
        }
        let usable = release.feed.as_ref().is_some_and(|f| state.unusable.as_ref() != Some(&f.sha256));
        if usable && state.waited.as_ref() != Some(&release.version) {
            return AtStart::Load(release.version.clone());
        }
        AtStart::Open
    }

    /// The last answer, if it is for this channel and not what runs already.
    fn offered<'a>(&self, state: &'a State) -> Option<&'a Release> {
        let seen = state.seen.as_ref().filter(|s| s.is_for(self.channel, self.platform))?;
        let release = seen.release.as_ref().filter(|r| r.is_sound(&self.source))?;
        self.channel.takes(&self.current, &release.version).then_some(release)
    }

    /// Whether a version may come by itself. One that did not come up may not, nor one that was put in place when the
    /// computer stopped.
    fn may_install(&self, state: &State, version: &Version) -> bool {
        ![&state.refused, &state.attempt].contains(&&Some(version.clone()))
    }

    fn status(&self) -> Status {
        let phase = if self.automatic { Phase::Looking } else { Phase::Current };
        Status { phase, checked: self.folder.state().checked }
    }
}

enum Ask {
    /// Now, because the user wants it.
    Look,
    Channel(Channel),
    Automatic(bool),
}

#[derive(Default)]
struct Shared {
    status: Mutex<Status>,
    /// Told whenever the status changes.
    tell: OnceLock<Box<dyn Fn() + Send + Sync>>,
    hurry: AtomicBool,
    /// Nobody waits for the thread any more. It leaves alone what is there.
    stop: AtomicBool,
}

impl Shared {
    fn set(&self, change: impl FnOnce(&mut Status)) {
        let mut status = self.status.lock().unwrap_or_else(|e| e.into_inner());
        let before = status.clone();
        change(&mut status);
        if *status != before {
            drop(status);
            if let Some(tell) = self.tell.get() {
                tell();
            }
        }
    }
}

/// Ends its thread when it is dropped, also in the middle of a download, and waits a moment for that. What has arrived
/// is kept.
pub struct Updater {
    asks: Option<mpsc::UnboundedSender<Ask>>,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Updater {
    /// Looks at once when `setup.automatic` is set.
    pub fn start(setup: Setup) -> io::Result<Self> {
        let shared = Arc::new(Shared { status: Mutex::new(setup.status()), ..Shared::default() });
        let (asks, asked) = mpsc::unbounded_channel();
        let ours = shared.clone();
        let thread = std::thread::Builder::new().name("gravify-updates".into()).spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build();
            match runtime {
                Ok(runtime) => {
                    runtime.block_on(Work { setup, shared: ours, client: None, by_hand: false }.run(asked));
                    // A name that is being looked up is not waited for.
                    runtime.shutdown_background();
                }
                Err(e) => eprintln!("Updates are not available: {e}"),
            }
        })?;
        Ok(Self { asks: Some(asks), shared, thread: Some(thread) })
    }

    pub fn status(&self) -> Status {
        self.shared.status.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// `tell` is called from the thread of the updater after each change.
    pub fn on_change(&self, tell: impl Fn() + Send + Sync + 'static) {
        let _ = self.shared.tell.set(Box::new(tell));
    }

    /// Somebody is waiting: a download takes the whole line.
    pub fn hurry(&self) {
        self.shared.hurry.store(true, Ordering::Relaxed);
    }

    fn ask(&self, ask: Ask) {
        if let Some(asks) = &self.asks {
            let _ = asks.send(ask);
        }
    }

    pub fn look(&self) {
        self.ask(Ask::Look);
    }

    pub fn follow(&self, channel: Channel, automatic: bool) {
        self.ask(Ask::Automatic(automatic));
        self.ask(Ask::Channel(channel));
    }
}

impl Drop for Updater {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        self.asks = None;
        let since = Instant::now();
        // It may be writing a program to a slow disk.
        while self.thread.as_ref().is_some_and(|t| !t.is_finished()) && since.elapsed() < LAST_WORDS {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

struct Work {
    setup: Setup,
    shared: Arc<Shared>,
    client: Option<Client>,
    /// The user has asked for this look.
    by_hand: bool,
}

/// Why a look has ended without a newer version, and when the next one makes sense.
struct Missed(Trouble, Option<Duration>);

impl From<Trouble> for Missed {
    fn from(trouble: Trouble) -> Self {
        Self(trouble, None)
    }
}

impl From<reqwest::Error> for Missed {
    fn from(_: reqwest::Error) -> Self {
        Trouble::Offline.into()
    }
}

impl From<io::Error> for Missed {
    fn from(e: io::Error) -> Self {
        match e.kind() {
            io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => Trouble::NoSpace,
            _ => Trouble::Locked,
        }
        .into()
    }
}

impl From<Refused> for Missed {
    fn from(why: Refused) -> Self {
        match why {
            Refused::Io(e) => e.into(),
            _ => Trouble::Damaged.into(),
        }
    }
}

impl Work {
    async fn run(mut self, mut asked: mpsc::UnboundedReceiver<Ask>) {
        let mut failed = 0;
        let mut due = self.setup.automatic.then(Instant::now);
        loop {
            if due.is_some_and(|at| at <= Instant::now()) {
                let (channel, automatic) = (self.setup.channel, self.setup.automatic);
                let done = tokio::select! {
                    done = self.look() => done,
                    ask = next_change(&mut asked, channel, automatic) => {
                        let Some(ask) = ask else { return };
                        self.take(ask);
                        due = (self.setup.automatic || self.by_hand).then(Instant::now);
                        if due.is_none() {
                            self.shared.set(|s| s.phase = Phase::Current);
                        }
                        continue;
                    }
                };
                self.by_hand = false;
                let wait = match done {
                    Ok(()) => {
                        failed = 0;
                        HOUR
                    }
                    Err(Missed(trouble, wait)) => {
                        self.shared.set(|s| {
                            // A newer version that waits already is worth more than the news about this look.
                            if !matches!(s.phase, Phase::Ready(_)) {
                                s.phase = Phase::Trouble(trouble);
                            }
                        });
                        failed += 1;
                        wait.unwrap_or(AGAIN.get(failed - 1).copied().unwrap_or(HOUR))
                    }
                };
                due = self.setup.automatic.then(|| Instant::now() + wait);
                continue;
            }
            let wait = due.map_or(NAP, |at| at.saturating_duration_since(Instant::now()).min(NAP));
            let clock = SystemTime::now();
            tokio::select! {
                () = tokio::time::sleep(wait) => {
                    let slept = clock.elapsed().is_ok_and(|passed| passed > wait + Duration::from_secs(60));
                    if slept && self.setup.automatic {
                        due = Some(Instant::now() + AWAKE);
                    }
                }
                ask = asked.recv() => match ask {
                    None => return,
                    Some(Ask::Look) => {
                        self.by_hand = true;
                        due = Some(Instant::now());
                    }
                    Some(ask) => if self.take(ask) {
                        due = Some(Instant::now());
                    },
                }
            }
        }
    }

    /// Whether this changes what there is to find.
    fn take(&mut self, ask: Ask) -> bool {
        match ask {
            Ask::Channel(channel) if channel != self.setup.channel => {
                self.setup.channel = channel;
                self.setup.folder.unstage(&self.setup.exe);
                self.shared.set(|s| s.phase = Phase::Current);
                // The choice of another channel is a wish to have what it offers.
                self.by_hand = true;
                true
            }
            Ask::Automatic(on) if on != self.setup.automatic => {
                self.setup.automatic = on;
                on
            }
            _ => false,
        }
    }

    async fn look(&mut self) -> Result<(), Missed> {
        self.shared.set(|s| {
            if !matches!(s.phase, Phase::Ready(_)) {
                s.phase = Phase::Looking;
            }
        });
        let client = self.client()?;
        let state = self.answer(&client).await?;
        self.shared.set(|s| s.checked = state.checked);
        let Some(release) = self.setup.offered(&state).cloned() else {
            self.setup.folder.sweep(None);
            self.shared.set(|s| s.phase = Phase::Current);
            return Ok(());
        };
        let version = release.version.clone();
        let (Some(platform), Some(file), Some(feed)) = (self.setup.platform, release.file, release.feed) else {
            self.shared.set(|s| s.phase = Phase::Page { version, url: release.page });
            return Ok(());
        };
        if !self.by_hand && !self.setup.may_install(&state, &version) {
            self.shared.set(|s| s.phase = Phase::Trouble(Trouble::DidNotStart));
            return Ok(());
        }
        let Setup { exe, folder, key, .. } = &self.setup;
        self.setup.folder.sweep(Some(&file));
        let ready = folder.ready(exe, key, platform).filter(|r| r.version == version);
        if ready.is_none() {
            if let Err(e) = can_write(exe) {
                eprintln!("gravify {version} is there, but {} cannot be replaced: {e}", exe.display());
                self.shared.set(|s| s.phase = Phase::Page { version, url: release.page });
                return Ok(());
            }
            if !self.by_hand && state.unusable.as_ref() == Some(&feed.sha256) {
                return Err(Trouble::Damaged.into());
            }
            let part = folder.part(&file);
            fs::create_dir_all(folder.path())?;
            let _calm = Calm::unless(self.by_hand || self.shared.hurry.load(Ordering::Relaxed));
            // What is signed comes first: without it nothing else has to be loaded.
            let staged = match self.signed(&client, &feed, &file, &version, platform).await? {
                Err(refused) => Err(refused),
                Ok((seal, manifest)) => {
                    self.load(&client, &version, &file, &part).await?;
                    folder.stage(&part, &seal, &manifest, exe, &self.shared.stop)
                }
            };
            if self.shared.stop.load(Ordering::Relaxed) {
                // The download is kept for the next start.
                return staged.map(drop).map_err(Missed::from);
            }
            // Also after a failure: the next try starts from nothing.
            let _ = fs::remove_file(&part);
            if !matches!(staged, Ok(_) | Err(Refused::Io(_))) {
                folder.change(|s| s.unusable = Some(feed.sha256.clone()))?;
            }
            staged?;
        }
        if self.by_hand {
            // Whoever asks for it gets another try of a version that did not come up.
            folder.change(|s| (s.refused, s.attempt) = (None, None))?;
        }
        self.shared.set(|s| s.phase = Phase::Ready(version));
        Ok(())
    }

    fn client(&mut self) -> Result<Client, Missed> {
        if let Some(client) = &self.client {
            return Ok(client.clone());
        }
        let (source, patience) = (self.setup.source.clone(), self.setup.patience);
        let builder = (self.setup.client)()
            .user_agent(format!("gravify/{}", self.setup.current))
            .https_only(!source.is_local())
            .connect_timeout(patience.connect)
            .read_timeout(patience.silence)
            .redirect(redirect::Policy::custom(move |to| {
                if to.previous().len() > 5 || !source.may_redirect(to.url()) {
                    to.error("not where the updates of gravify are")
                } else {
                    to.follow()
                }
            }));
        let client = builder.build()?;
        Ok(self.client.insert(client).clone())
    }

    /// Asks what the channel offers and writes it down.
    async fn answer(&self, client: &Client) -> Result<State, Missed> {
        let Setup { folder, channel, source, platform, .. } = &self.setup;
        let channel = *channel;
        let sound = |s: &Seen| s.release.as_ref().is_none_or(|r| r.is_sound(source));
        let known = folder.state().seen.filter(|s| s.is_for(channel, *platform) && sound(s));
        let mut request = client.get(source.feed(channel)).header("Accept", "application/vnd.github+json");
        if let Some(tag) = known.as_ref().and_then(|s| s.tag.as_deref()) {
            request = request.header(IF_NONE_MATCH, tag);
        }
        let answer = request.send().await?;
        let of = platform.map(str::to_owned);
        let seen = match answer.status() {
            StatusCode::NOT_MODIFIED => known,
            // Nothing is published yet, or only for people who are signed in.
            StatusCode::NOT_FOUND | StatusCode::GONE => Some(Seen { channel, platform: of, tag: None, release: None }),
            StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS => {
                let wait = answer.headers().get(RETRY_AFTER).and_then(|v| v.to_str().ok()?.parse().ok());
                let wait = wait.map_or(HOUR, |s| Duration::from_secs(s).clamp(HOUR, 6 * HOUR));
                return Err(Missed(Trouble::TooOften, Some(wait)));
            }
            status if !status.is_success() => return Err(Trouble::Server.into()),
            _ => {
                let tag = answer.headers().get(ETAG).and_then(|v| v.to_str().ok()).map(str::to_owned);
                let body = whole(answer).await?;
                Some(Seen { channel, platform: of, tag, release: Release::read(&body, source, channel, *platform) })
            }
        };
        let now = SystemTime::UNIX_EPOCH.elapsed().map_or(0, |t| t.as_secs());
        Ok(folder.change(|s| (s.checked, s.seen) = (Some(now), seen))?)
    }

    /// What the list of the release says about `file`, if it is signed and about this version.
    async fn signed(
        &self,
        client: &Client,
        feed: &File,
        file: &File,
        version: &Version,
        platform: &str,
    ) -> Result<Result<(Vec<u8>, Manifest), Refused>, Missed> {
        let answer = client.get(&feed.url).send().await?;
        if !answer.status().is_success() {
            return Err(Trouble::Server.into());
        }
        let list = whole(answer).await?;
        if Some(Part::of(&list).sha256) != hex::read(&feed.sha256) {
            // Damaged on the way, or exchanged since the answer. The next look may find it whole.
            return Err(Trouble::Damaged.into());
        }
        Ok((|| {
            let seal = Feed::seal(&list, platform)?;
            let manifest = Manifest::open_for(&seal, &self.setup.key, version, platform)?;
            let same = manifest.file.size == file.size && Some(manifest.file.sha256) == hex::read(&file.sha256);
            same.then_some((seal, manifest)).ok_or(Refused::Other)
        })())
    }

    /// Goes on where an earlier try was interrupted.
    async fn load(&self, client: &Client, version: &Version, file: &File, part: &Path) -> Result<(), Missed> {
        let mut have = fs::metadata(part).map_or(0, |m| m.len());
        if have > file.size {
            have = 0;
        }
        let show = |have: u64| {
            let percent = (have * 100 / file.size) as u8;
            self.shared.set(|s| {
                if !matches!(s.phase, Phase::Ready(_)) {
                    s.phase = Phase::Loading { version: version.clone(), percent };
                }
            });
        };
        show(have);
        if have < file.size {
            let mut request = client.get(&file.url);
            if have > 0 {
                request = request.header(RANGE, format!("bytes={have}-"));
            }
            let mut answer = request.send().await?;
            if answer.status() != StatusCode::PARTIAL_CONTENT || !begins_at(&answer, have) {
                if answer.status() != StatusCode::OK {
                    let _ = fs::remove_file(part);
                    return Err(Trouble::Server.into());
                }
                // Everything comes once more.
                have = 0;
            }
            let mut out = fs::OpenOptions::new().create(true).write(true).truncate(have == 0).open(part)?;
            io::Seek::seek(&mut out, io::SeekFrom::Start(have))?;
            let (began, from) = (Instant::now(), have);
            while let Some(bytes) = answer.chunk().await? {
                have += bytes.len() as u64;
                if have > file.size {
                    break;
                }
                out.write_all(&bytes)?;
                show(have);
                if !self.shared.hurry.load(Ordering::Relaxed) && !self.by_hand {
                    let ahead = Duration::from_secs_f64((have - from) as f64 / GENTLE as f64);
                    tokio::time::sleep(ahead.saturating_sub(began.elapsed())).await;
                }
            }
        }
        if have < file.size {
            // The connection has ended early. The rest comes the next time.
            return Err(Trouble::Offline.into());
        }
        let same =
            have == file.size && Some(sum(&mut fs::File::open(part)?, file.size)?.sha256) == hex::read(&file.sha256);
        if !same {
            let _ = fs::remove_file(part);
            return Err(Trouble::Damaged.into());
        }
        Ok(())
    }
}

/// Waits for something that makes the look under way pointless. `None` ends the thread.
async fn next_change(asked: &mut mpsc::UnboundedReceiver<Ask>, channel: Channel, automatic: bool) -> Option<Ask> {
    loop {
        match asked.recv().await {
            Some(Ask::Look) => {}
            Some(Ask::Channel(c)) if c == channel => {}
            Some(Ask::Automatic(a)) if a == automatic => {}
            other => return other,
        }
    }
}

fn begins_at(answer: &Response, at: u64) -> bool {
    let range = answer.headers().get("content-range").and_then(|v| v.to_str().ok());
    range.is_some_and(|r| r.starts_with(&format!("bytes {at}-")))
}

async fn whole(mut answer: Response) -> Result<Vec<u8>, Missed> {
    let mut body = Vec::new();
    while let Some(bytes) = answer.chunk().await? {
        body.extend_from_slice(&bytes);
        if body.len() > LONGEST_ANSWER {
            return Err(Trouble::Server.into());
        }
    }
    Ok(body)
}

/// Whether a copy for `platform` can put a newer one in its place.
pub fn replaces_itself(exe: &Path, platform: Option<&str>) -> bool {
    platform.is_some() && can_write(exe).is_ok()
}

/// Whether a file can be put beside the program.
fn can_write(exe: &Path) -> io::Result<()> {
    let probe = crate::install::unstaged_beside(exe);
    fs::File::create(&probe)?;
    fs::remove_file(probe)
}

/// While it lives, this thread gives way to everything else on this computer, on the disk as well.
struct Calm(#[cfg_attr(not(windows), allow(dead_code))] bool);

impl Calm {
    fn unless(hurry: bool) -> Self {
        #[cfg(windows)]
        if !hurry {
            use windows::Win32::System::Threading::{
                GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN,
            };
            // SAFETY: the handle always means the thread that asks.
            return Self(unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN) }.is_ok());
        }
        let _ = hurry;
        Self(false)
    }
}

impl Drop for Calm {
    fn drop(&mut self) {
        #[cfg(windows)]
        if self.0 {
            use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_END};
            // SAFETY: as above.
            let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_END) };
        }
    }
}

#[cfg(test)]
mod tests;
