use super::*;
use gravify_ext::{
    load_extension_dir, ExtensionHost, ExtensionManifest, ExtensionStatus, ExtensionStorage, ExtensionWatcher,
    FaultReason, HostConfig, HostEvent, PermissionSet, Said,
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::Path,
    sync::mpsc::TrySendError,
    time::{Duration, Instant},
};

const INVALID: &str = "The extension folder, manifest or script is invalid.";
const PERSIST: &str = "Couldn't save the extension settings.";
const TOO_FAST: &str = "Some playback commands were ignored because the extension sent too many.";
const LIMIT: usize = 32;
type Result<T> = std::result::Result<T, &'static str>;

#[derive(Clone, Serialize, Deserialize)]
struct Record {
    dir: PathBuf,
    storage: String,
    enabled: bool,
    grants: Option<Vec<String>>,
}

/// Playback commands reach the account's devices. A script gets a short burst and then a few per second.
struct Pace {
    left: f64,
    at: Instant,
}

impl Pace {
    const BURST: f64 = 20.;
    const PER_SECOND: f64 = 4.;

    fn new(now: Instant) -> Self {
        Self { left: Self::BURST, at: now }
    }

    fn take(&mut self, now: Instant) -> bool {
        let gained = now.saturating_duration_since(self.at).as_secs_f64() * Self::PER_SECOND;
        self.left = (self.left + gained).min(Self::BURST);
        self.at = now;
        let ok = self.left >= 1.;
        if ok {
            self.left -= 1.;
        }
        ok
    }
}

/// Rounds that scripts ask for come at once after a rest. A script that never stops gets one every 25 ms.
struct Rest {
    saved: Duration,
    since: Instant,
}

impl Rest {
    const PAUSE: Duration = Duration::from_millis(25);
    const MOST: Duration = Duration::from_millis(16 * 25);

    fn new(now: Instant) -> Self {
        Self { saved: Self::MOST, since: now }
    }

    fn missing(&self, now: Instant) -> Duration {
        Self::PAUSE.saturating_sub(self.saved + now.saturating_duration_since(self.since))
    }

    /// Only the time between two rounds is rest. Those that the window asks for are free.
    fn work(&mut self, free: bool, round: impl FnOnce()) {
        self.saved = (self.saved + self.since.elapsed()).min(Self::MOST);
        if !free {
            self.saved = self.saved.saturating_sub(Self::PAUSE);
        }
        round();
        self.since = Instant::now();
    }
}

/// Explorer opens the Documents folder when it gets a verbatim path.
#[cfg(any(windows, test))]
fn plain(path: &Path) -> String {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) => rest.strip_prefix(r"UNC\").map_or_else(|| rest.into(), |share| format!(r"\\{share}")),
        None => text.into_owned(),
    }
}

struct Manager {
    base: PathBuf,
    desktop: bool,
    prefs: ExtensionStorage,
    records: BTreeMap<String, Record>,
    hosts: BTreeMap<String, ExtensionHost>,
    /// One for all: each costs a thread, and on Windows 10 wakeups a second.
    watcher: ExtensionWatcher,
    shared: Arc<Shared>,
    catalog: Catalog,
    serial: u64,
    paces: BTreeMap<String, Pace>,
    now: Option<Now>,
    dirty: bool,
}

fn permissions(m: &ExtensionManifest) -> Vec<String> {
    m.permissions.iter().map(|p| p.as_canonical()).collect()
}

fn info(m: &ExtensionManifest, record: &Record) -> Addon {
    Addon {
        name: m.name.clone(),
        version: m.version.to_string(),
        description: m.description.clone().unwrap_or_default(),
        permissions: permissions(m),
        granted: record.grants.clone().unwrap_or_default(),
        ..Default::default()
    }
}

impl Manager {
    fn open(base: PathBuf, desktop: bool, shared: Arc<Shared>) -> Result<Self> {
        let prefs = ExtensionStorage::open(&base, "manager", Default::default()).map_err(|_| PERSIST)?;
        let records: BTreeMap<String, Record> = prefs
            .get("installed")
            .map_err(|_| PERSIST)?
            .map(serde_json::from_value)
            .transpose()
            .map_err(|_| PERSIST)?
            .unwrap_or_default();
        if records.len() > LIMIT {
            return Err(PERSIST);
        }
        let mut m = Self {
            base,
            desktop,
            prefs,
            records,
            hosts: BTreeMap::new(),
            watcher: ExtensionWatcher::new(gravify_ext::DEFAULT_DEBOUNCE).with_signal(shared.signal.clone()),
            shared,
            catalog: Catalog::default(),
            serial: 0,
            paces: BTreeMap::new(),
            now: None,
            dirty: true,
        };
        for (id, record) in m.records.clone() {
            if !record.storage.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') || record.storage.is_empty() {
                return Err(PERSIST);
            }
            let result = m.register(&id, &record).and_then(|_| if record.enabled { m.enable(&id) } else { Ok(()) });
            if let Err(msg) = result {
                let row = m.catalog.installed.entry(id.clone()).or_default();
                if row.name.is_empty() {
                    row.name = id;
                }
                row.error = Some(msg);
            }
        }
        Ok(m)
    }

    fn store(&mut self, id: &str, record: Option<Record>) -> Result<()> {
        let mut next = self.records.clone();
        if let Some(r) = record {
            next.insert(id.into(), r);
        } else {
            next.remove(id);
        }
        self.prefs.set("installed".into(), serde_json::to_value(&next).map_err(|_| PERSIST)?).map_err(|_| PERSIST)?;
        self.records = next;
        Ok(())
    }

    fn register(&mut self, id: &str, record: &Record) -> Result<()> {
        let mut config =
            HostConfig::new(self.base.join("data").join(&record.storage)).with_signal(self.shared.signal.clone());
        if self.desktop {
            config = config.with_fetcher(Arc::new(network::Https)).with_dns_resolver(Arc::new(network::BoundedDns));
        } else {
            config = config.with_dns_resolver(Arc::new(gravify_ext::StaticDnsResolver::new()));
        }
        let mut host = ExtensionHost::new(config);
        if host.register_dir(&record.dir).map_err(|_| INVALID)? != id {
            return Err(INVALID);
        }
        // register_dir initially trusts the manifest. Replace that ceiling before ANY enable.
        let allowed = PermissionSet::parse_list(record.grants.as_deref().unwrap_or_default()).map_err(|_| PERSIST)?;
        host.approve_permissions(id, allowed).map_err(|_| INVALID)?;
        self.catalog.installed.insert(id.into(), info(host.manifest(id).ok_or(INVALID)?, record));
        self.hosts.insert(id.into(), host);
        Ok(())
    }

    fn install(&mut self, path: &Path) -> Result<()> {
        if self.records.len() >= LIMIT {
            return Err("Remove an extension before installing another.");
        }
        let folder = if path.is_dir() { path } else { path.parent().ok_or(INVALID)? };
        let loaded = load_extension_dir(folder, &Default::default()).map_err(|_| INVALID)?;
        if !path.is_dir()
            && path.file_name() != Some("manifest.json".as_ref())
            && path.canonicalize().map_err(|_| INVALID)? != loaded.entry_path
        {
            return Err(INVALID);
        }
        let id = loaded.manifest.id;
        if self.records.contains_key(&id) {
            return Err("An extension with this ID is already installed.");
        }
        let data = self.base.join("data");
        fs::create_dir_all(&data).map_err(|_| PERSIST)?;
        let storage = tempfile::Builder::new().prefix("install-").tempdir_in(data).map_err(|_| PERSIST)?.keep();
        let r = Record {
            dir: loaded.root_dir,
            storage: storage.file_name().ok_or(PERSIST)?.to_string_lossy().into_owned(),
            enabled: false,
            grants: None,
        };
        self.register(&id, &r)?;
        if let Err(msg) = self.store(&id, Some(r)) {
            self.catalog.installed.remove(&id);
            self.hosts.remove(&id);
            return Err(msg);
        }
        self.enable(&id)
    }

    fn template(&mut self) -> Result<()> {
        let root = self.base.join("extensions");
        fs::create_dir_all(&root).map_err(|_| PERSIST)?;
        let dir = tempfile::Builder::new().prefix("my-extension-").tempdir_in(root).map_err(|_| PERSIST)?;
        let suffix = dir.path().file_name().ok_or(PERSIST)?.to_string_lossy().to_lowercase();
        let manifest = serde_json::json!({"id":suffix,"name":"My extension","version":"1.0.0",
            "minApiVersion":1,"main":"main.js","permissions":["ui.commands","ui.toasts"]});
        fs::write(dir.path().join("manifest.json"), manifest.to_string()).map_err(|_| PERSIST)?;
        fs::write(dir.path().join("main.js"), include_str!("template.js")).map_err(|_| PERSIST)?;
        self.install(&dir.keep())
    }

    fn enable(&mut self, id: &str) -> Result<()> {
        let mut record = self.records.get(id).ok_or(INVALID)?.clone();
        if !self.hosts.contains_key(id) {
            self.register(id, &record)?;
        }
        let host = self.hosts.get_mut(id).ok_or(INVALID)?;
        host.disable(id).map_err(|_| INVALID)?;
        self.watcher.unwatch(id);
        host.drain_events();
        if let Some(row) = self.catalog.installed.get_mut(id) {
            row.running = false;
            row.pending = None;
        }
        let manifest = load_extension_dir(&record.dir, &Default::default()).map_err(|_| INVALID)?.manifest;
        if manifest.id != id {
            return Err(INVALID);
        }
        let mut row = info(&manifest, &record);
        let needs = record.grants.is_none() || row.permissions.iter().any(|p| !row.granted.contains(p));
        if needs {
            self.serial += 1;
            row.pending = Some(self.serial);
        }
        self.catalog.installed.insert(id.into(), row);
        record.enabled = !needs;
        self.store(id, Some(record.clone()))?;
        if !needs {
            let host = self.hosts.get_mut(id).ok_or(INVALID)?;
            host.approve_permissions(
                id,
                PermissionSet::parse_list(&record.grants.unwrap_or_default()).map_err(|_| PERSIST)?,
            )
            .map_err(|_| INVALID)?;
            self.watcher.watch(id, &record.dir).map_err(|_| "Couldn't watch the extension folder.")?;
            if host.enable(id).is_err() {
                self.watcher.unwatch(id);
                return Err(INVALID);
            }
            self.catalog.installed.get_mut(id).unwrap().running = true;
        }
        Ok(())
    }

    fn apply(&mut self, req: Request) -> Result<()> {
        self.dirty = true;
        self.catalog.error = None;
        match req {
            Request::Template => self.template()?,
            Request::Install(path) => self.install(&path)?,
            Request::Enable(id) => self.enable(&id)?,
            Request::Consent { id, ticket, allow } => {
                let row = self.catalog.installed.get_mut(&id).ok_or(INVALID)?;
                if row.pending != Some(ticket) {
                    return Ok(());
                }
                row.pending = None;
                if allow {
                    let mut record = self.records[&id].clone();
                    let current = load_extension_dir(&record.dir, &Default::default()).map_err(|_| INVALID)?.manifest;
                    if current.id != id {
                        return Err(INVALID);
                    }
                    if current.name == row.name
                        && current.version.to_string() == row.version
                        && permissions(&current) == row.permissions
                    {
                        record.grants = Some(row.permissions.clone());
                        self.store(&id, Some(record))?;
                    }
                    self.enable(&id)?;
                }
            }
            Request::Disable(id) => {
                let mut r = self.records.get(&id).ok_or(INVALID)?.clone();
                r.enabled = false;
                self.watcher.unwatch(&id);
                if let Some(host) = self.hosts.get_mut(&id) {
                    host.disable(&id).map_err(|_| INVALID)?;
                    let row = self.catalog.installed.get_mut(&id).ok_or(INVALID)?;
                    row.running = false;
                    row.pending = None;
                }
                self.store(&id, Some(r))?;
            }
            Request::Remove(id) => {
                self.store(&id, None)?;
                self.watcher.unwatch(&id);
                self.hosts.remove(&id);
                self.catalog.installed.remove(&id);
            }
            Request::Folder(id) => {
                let path = &self.records.get(&id).ok_or(INVALID)?.dir;
                if self.desktop && path.is_dir() {
                    #[cfg(windows)]
                    {
                        use std::os::windows::process::CommandExt;
                        // Quoted by hand: a comma in an unquoted path starts an option.
                        std::process::Command::new("explorer.exe")
                            .raw_arg(format!("\"{}\"", plain(path)))
                            .spawn()
                            .map_err(|_| "Couldn't open the folder.")?;
                    }
                }
            }
            _ => unreachable!(),
        }
        Ok(())
    }

    fn dispatch(&mut self, req: Request) {
        let host = |id: &String| self.hosts.get(id);
        let ok = match req {
            Request::Player(now) => {
                for h in self.hosts.values() {
                    now.publish(h, self.now.as_ref());
                }
                self.now = Some(now);
                true
            }
            Request::Menu(id, key, ctx) => host(&id).is_some_and(|h| h.invoke_menu_item(&id, key, ctx)),
            Request::Command(id, key) => host(&id).is_some_and(|h| h.invoke_command(&id, key)),
            Request::Render(id, key) => host(&id).is_some_and(|h| h.render_page(&id, key)),
            Request::Page(id, key, action) => host(&id).is_some_and(|h| h.dispatch_page_action(&id, key, action)),
            other => {
                if let Err(msg) = self.apply(other) {
                    self.catalog.error = Some(msg);
                }
                return;
            }
        };
        if !ok {
            self.catalog.error = Some("The extension isn't responding.");
            self.dirty = true;
        }
    }

    fn poll(&mut self, tx: &SyncSender<Update>, wake: &impl Fn()) {
        for id in self.watcher.poll_ready() {
            if let Some(host) = self.hosts.get_mut(&id) {
                // What went wrong comes as an event.
                let _ = host.reload(&id);
            }
        }
        let mut review = Vec::new();
        for (id, host) in &mut self.hosts {
            let row = self.catalog.installed.get_mut(id).unwrap();
            let mut changed = false;
            for event in host.drain_events() {
                match event {
                    HostEvent::Log { .. } => continue,
                    HostEvent::ExtensionLoaded { .. } | HostEvent::ExtensionReloaded { .. } => {
                        if let Some(m) = host.manifest(id) {
                            let content = std::mem::take(&mut row.content);
                            *row = info(m, &self.records[id]);
                            row.content = content;
                            row.running = true;
                        }
                        if let Some(now) = &self.now {
                            now.publish(host, None);
                        }
                    }
                    HostEvent::ExtensionStateCleared { .. } => row.content.clear(),
                    HostEvent::ExtensionFaulted { reason, .. } => {
                        row.running = false;
                        row.error = Some(match reason {
                            FaultReason::Timeout { .. } => "Stopped because the extension took too long.",
                            FaultReason::MessageFlood { .. } => "Stopped because the extension sent too many messages.",
                            FaultReason::MemoryLimitExceeded { .. } => {
                                "Stopped because the extension used too much memory."
                            }
                            FaultReason::PermissionsEscalated { .. } => {
                                review.push(id.clone());
                                "New permissions required."
                            }
                            FaultReason::LoadFailed(_) | FaultReason::SyntaxError(_) => {
                                "Stopped because the script couldn't load."
                            }
                            FaultReason::RuntimePanicked(_) => "Stopped because the extension crashed.",
                        });
                    }
                    HostEvent::RuntimeError { .. } => {
                        row.error = Some("An extension action failed.");
                    }
                    HostEvent::PageRegistered { page, .. } => {
                        host.render_page(id, page.id);
                    }
                    HostEvent::PageRendered { page_id, root, .. } => {
                        row.content.insert(page_id, Arc::new(root));
                    }
                    HostEvent::PageUnregistered { page_id, .. } => {
                        row.content.remove(&page_id);
                    }
                    HostEvent::ToastShown { toast, .. } => {
                        if row.running && tx.try_send(Update::Toast(row.name.clone(), toast)).is_ok() {
                            wake();
                        }
                        continue;
                    }
                    HostEvent::PlaybackCommand { command, .. } => {
                        if !row.running {
                            continue;
                        }
                        let now = Instant::now();
                        if self.paces.entry(id.clone()).or_insert_with(|| Pace::new(now)).take(now) {
                            if tx.try_send(Update::Control(command)).is_ok() {
                                wake();
                            }
                            continue;
                        }
                        if row.error == Some(TOO_FAST) {
                            continue;
                        }
                        row.error = Some(TOO_FAST);
                    }
                    _ => {}
                }
                changed = true;
            }
            if changed {
                self.dirty = true;
                row.running = matches!(host.status(id), Some(ExtensionStatus::Running));
                let registry = host.registry();
                row.commands = registry.commands().map(|(_, c)| c.clone()).collect();
                row.menus = registry.menu_items().map(|(_, m)| m.clone()).collect();
                row.pages = registry.pages().map(|(_, p)| p.clone()).collect();
                row.themes = registry.themes().map(|(_, t)| t.clone()).collect();
            }
        }
        for id in review {
            if let Err(e) = self.enable(&id) {
                self.catalog.error = Some(e);
            }
        }
        if self.dirty {
            let mut update = Update::Catalog(Arc::new(self.catalog.clone()));
            loop {
                match tx.try_send(update) {
                    Ok(()) => {
                        self.dirty = false;
                        wake();
                    }
                    Err(TrySendError::Full(back)) => {
                        // The window may have made room before the flag was up. Then nobody would say so.
                        if !self.shared.starved.swap(true, Ordering::SeqCst) {
                            fence(Ordering::SeqCst);
                            update = back;
                            continue;
                        }
                    }
                    Err(TrySendError::Disconnected(_)) => self.dirty = false,
                }
                break;
            }
        }
    }
}

pub(super) fn run(
    root: PathBuf,
    desktop: bool,
    rx: Receiver<Request>,
    tx: &SyncSender<Update>,
    wake: &impl Fn(),
    shared: Arc<Shared>,
) {
    // Without an installation there is nothing to open, watch or run until somebody asks for something.
    let first = if root.join("data").is_dir() {
        None
    } else {
        match rx.recv() {
            Ok(req) => Some(req),
            Err(_) => return,
        }
    };
    let Ok(mut manager) = Manager::open(root, desktop, shared.clone()) else { return };
    if let Some(req) = first {
        manager.dispatch(req);
    }
    // Every reason for a round: the window asks for something, a script or its end or a changed file raises the signal,
    // the window has read after there was no room, or changed files have been quiet for long enough. Scripts have no
    // timers, and each watches over its own time.
    let mut rest = Rest::new(Instant::now());
    let mut due = Some(Instant::now());
    let mut known = Said::default();
    loop {
        let asked = match rx.try_recv() {
            Ok(req) => {
                manager.dispatch(req);
                true
            }
            Err(TryRecvError::Empty) => false,
            Err(TryRecvError::Disconnected) => break,
        };
        if asked || due.is_some_and(|at| at <= Instant::now()) {
            // The flags first: what is said while this round looks around asks for another one.
            shared.signal.take();
            known = Said::default();
            shared.rounds.fetch_add(1, Ordering::Relaxed);
            rest.work(asked, || manager.poll(tx, wake));
            due = manager.watcher.deadline();
            continue;
        }
        let now = Instant::now();
        let missing = rest.missing(now);
        if !missing.is_zero() {
            // Scripts have to wait for their round, so what they say until then wakes nobody.
            let said = shared.signal.wait(Said::ALL, due.into_iter().chain([now + missing]).min());
            let now = Instant::now();
            if said != Said::default() && rest.missing(now).is_zero() {
                due = Some(now);
            }
            continue;
        }
        let said = shared.signal.wait(known, due);
        let now = Instant::now();
        let at = if said.now && !known.now {
            Some(now)
        } else if said.soon && !known.soon {
            // A script that talks and works on is not finished. Nobody waits longer for it than with a timer.
            Some(now + Rest::PAUSE)
        } else {
            None
        };
        due = due.into_iter().chain(at).min();
        known = said;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_opened_before_the_first_installation() {
        let base = tempfile::tempdir().unwrap();
        let root = base.path().join("addons");
        let bridge = Bridge::start(root.clone(), false, || {}).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        assert!(!root.exists());
        assert!(matches!(bridge.read(), Err(TryRecvError::Empty)));
        assert!(bridge.send(Request::Template));
        let start = Instant::now();
        let installed = loop {
            if let Ok(Update::Catalog(c)) = bridge.read() {
                break c.installed.len();
            }
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(installed, 1);
    }

    #[test]
    fn a_script_cannot_flood_the_player() {
        let start = Instant::now();
        let mut pace = Pace::new(start);
        assert_eq!((0..100).filter(|_| pace.take(start)).count(), 20);
        let later = start + Duration::from_secs(2);
        assert_eq!((0..100).filter(|_| pace.take(later)).count(), 8);
        let rested = later + Duration::from_secs(3600);
        assert_eq!((0..100).filter(|_| pace.take(rested)).count(), 20);
    }

    #[test]
    fn a_script_without_a_pause_waits_for_its_rounds() {
        let mut rest = Rest::new(Instant::now());
        // 16 are saved up, and what this test itself takes between them.
        let at_once = (0..1000).take_while(|_| {
            let ready = rest.missing(rest.since).is_zero();
            rest.work(false, || {});
            ready
        });
        assert!((16..20).contains(&at_once.count()));
        rest.saved = Duration::ZERO;
        let since = rest.since;
        assert_eq!(rest.missing(since), Rest::PAUSE);
        assert_eq!(rest.missing(since + Duration::from_millis(10)), Duration::from_millis(15));
        assert_eq!(rest.missing(since + Rest::PAUSE), Duration::ZERO);
        // The work of a round is no rest.
        rest.work(true, || std::thread::sleep(Duration::from_millis(60)));
        assert!(rest.saved < Rest::PAUSE);
    }

    #[test]
    fn explorer_gets_an_ordinary_path() {
        assert_eq!(plain(Path::new(r"\\?\C:\Users\me\ext, two")), r"C:\Users\me\ext, two");
        assert_eq!(plain(Path::new(r"\\?\UNC\server\share\ext")), r"\\server\share\ext");
        assert_eq!(plain(Path::new(r"D:\ext")), r"D:\ext");
    }

    #[test]
    fn consent_matches_current_manifest_and_survives_restart() {
        let base = tempfile::tempdir().unwrap();
        let root = base.path().to_owned();
        let mut m = Manager::open(root.clone(), false, Arc::default()).unwrap();
        m.apply(Request::Template).unwrap();
        let id = m.records.keys().next().unwrap().clone();
        let dir = m.records[&id].dir.clone();
        let initial = m.catalog.installed[&id].pending.unwrap();
        assert_eq!(m.hosts[&id].active_runtime_count(), 0);
        let path = dir.join("manifest.json");
        let mut manifest: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        manifest["permissions"] = serde_json::json!(["ui.commands", "ui.toasts", "playback.read"]);
        fs::write(path, manifest.to_string()).unwrap();
        let approve = |ticket| Request::Consent { id: id.clone(), ticket, allow: true };
        m.apply(approve(initial)).unwrap();
        let second = m.catalog.installed[&id].pending.unwrap();
        assert_ne!(initial, second);
        m.apply(approve(initial)).unwrap();
        assert_eq!(m.hosts[&id].active_runtime_count(), 0);
        assert!(m.records[&id].grants.is_none());
        m.apply(approve(second)).unwrap();
        assert!(m.catalog.installed[&id].running);
        drop(m);
        let mut m = Manager::open(root.clone(), false, Arc::default()).unwrap();
        assert!(m.catalog.installed[&id].running);
        assert_eq!(m.catalog.installed[&id].granted.len(), 3);
        m.apply(Request::Disable(id.clone())).unwrap();
        drop(m);
        let mut m = Manager::open(root, false, Arc::default()).unwrap();
        assert!(!m.catalog.installed[&id].running);
        m.apply(Request::Remove(id.clone())).unwrap();
        m.apply(Request::Install(dir)).unwrap();
        assert!(m.catalog.installed[&id].pending.is_some());
        assert!(m.catalog.installed[&id].granted.is_empty());
    }
}
