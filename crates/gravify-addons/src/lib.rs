//! The extension supervisor owns all disk access, watchers and JavaScript hosts.
//! A frame only posts requests and reads immutable snapshots.
mod manager;
pub mod network;
mod playback;

use gravify_ext::{
    CommandSpec, MenuContext, MenuItemSpec, PageAction, PageSpec, PlaybackCommand, Signal, ThemeSpec, ToastMessage,
    UiNode,
};
pub use playback::{player_action, Now};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{
        atomic::{fence, AtomicBool, AtomicU64, Ordering},
        mpsc::{sync_channel, Receiver, SyncSender, TryRecvError},
        Arc,
    },
};

#[derive(Clone, Default)]
pub struct Addon {
    pub name: String,
    pub version: String,
    pub description: String,
    pub permissions: Vec<String>,
    pub granted: Vec<String>,
    pub running: bool,
    pub pending: Option<u64>,
    pub error: Option<&'static str>,
    pub commands: Vec<CommandSpec>,
    pub menus: Vec<MenuItemSpec>,
    pub pages: Vec<PageSpec>,
    pub themes: Vec<ThemeSpec>,
    pub content: BTreeMap<String, Arc<UiNode>>,
}

#[derive(Default, Clone)]
pub struct Catalog {
    pub installed: BTreeMap<String, Addon>,
    pub error: Option<&'static str>,
}

#[derive(Clone, Debug)]
pub enum Request {
    Install(PathBuf),
    Template,
    Folder(String),
    Enable(String),
    Disable(String),
    Remove(String),
    Consent { id: String, ticket: u64, allow: bool },
    Command(String, String),
    Menu(String, String, MenuContext),
    Render(String, String),
    Page(String, String, PageAction),
    Player(Now),
}

pub enum Update {
    Catalog(Arc<Catalog>),
    Toast(String, ToastMessage),
    Control(PlaybackCommand),
}

/// What the window and the supervisor share besides the two channels.
#[derive(Default)]
struct Shared {
    /// The supervisor sleeps on it.
    signal: Arc<Signal>,
    /// There was no room for the newest catalog. Whoever makes room says so.
    starved: AtomicBool,
    rounds: AtomicU64,
}

/// Rings when it goes. In `Bridge` it stands after the inbox, which is closed by then.
struct Link(Arc<Shared>);

impl Drop for Link {
    fn drop(&mut self) {
        self.0.signal.ring();
    }
}

pub struct Bridge {
    inbox: SyncSender<Request>,
    outbox: Receiver<Update>,
    link: Link,
}

impl Bridge {
    /// A desktop profile uses the pinned HTTPS transport. Tests use isolated roots without a network.
    pub fn start(root: PathBuf, desktop: bool, wake: impl Fn() + Send + 'static) -> std::io::Result<Self> {
        let (inbox, rx) = sync_channel(64);
        let (tx, outbox) = sync_channel(32);
        let shared = Arc::<Shared>::default();
        let link = Link(shared.clone());
        std::thread::Builder::new().name("extension supervisor".into()).spawn(move || {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                manager::run(root, desktop, rx, &tx, &wake, shared);
            }));
            drop(tx);
            wake();
        })?;
        Ok(Self { inbox, outbox, link })
    }

    pub fn send(&self, request: Request) -> bool {
        let sent = self.inbox.try_send(request).is_ok();
        if sent {
            self.link.0.signal.ring();
        }
        sent
    }
    pub fn read(&self) -> Result<Update, TryRecvError> {
        let update = self.outbox.try_recv()?;
        // Either this sees the flag, or the supervisor sees the room when it tries once more after raising it.
        fence(Ordering::SeqCst);
        if self.link.0.starved.swap(false, Ordering::SeqCst) {
            self.link.0.signal.now();
        }
        Ok(update)
    }
    /// How often the supervisor has looked after all extensions so far. For measurements and tests.
    #[doc(hidden)]
    pub fn rounds(&self) -> u64 {
        self.link.0.rounds.load(Ordering::Relaxed)
    }
}
