//! Per-extension QuickJS-NG worker thread, sandbox limits, and API v1 bridge.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use rquickjs::{
    CatchResultExt, CaughtError, Context, Ctx, Exception, Function, Module, Object, Persistent, Promise, Runtime,
    String as JsString, Value,
};
use serde::Deserialize;
use serde_json::{json, Value as JsonValue};

use crate::manifest::LoadedExtension;
use crate::net::{
    validate_fetch_url, FetchCancelToken, HttpMethod, NetError, SafeFetcher, DEFAULT_FETCH_TIMEOUT,
    DEFAULT_MAX_REQUEST_BODY_BYTES, DEFAULT_MAX_RESPONSE_BODY_BYTES,
};
use crate::permissions::{Permission, PermissionSet, CURRENT_API_VERSION};
use crate::signal::Signal;
use crate::storage::{ExtensionStorage, StorageLimits};
use crate::types::{
    check_icon_name, check_non_empty, validate_playable_spotify_uri, AppEvent, CommandSpec, FaultReason, HostEvent,
    LogLevel, MenuContext, MenuItemSpec, MenuTarget, PageAction, PageSpec, PlaybackCommand, PlaybackState,
    QueueSummary, RepeatMode, ThemeSpec, ToastLevel, ToastMessage, TrackInfo, UiNode, UiTreeLimits,
};

const MAX_REGISTERED_COMMANDS: usize = 32;
const MAX_REGISTERED_MENUS: usize = 32;
const MAX_REGISTERED_PAGES: usize = 8;
const MAX_REGISTERED_THEMES: usize = 8;
const MAX_ERROR_MESSAGE_BYTES: usize = 1_024;
const MAX_CALLBACK_JOB_ERRORS: usize = 16;

/// Resource limits enforced on every extension worker runtime.
#[derive(Debug, Clone)]
pub struct RuntimeLimits {
    /// QuickJS heap memory cap in bytes (default 8 MiB).
    pub max_memory_bytes: usize,
    /// QuickJS JS call stack cap in bytes (default 256 KiB).
    pub max_stack_bytes: usize,
    /// Worker-thread CPU time limit per JS callback / activation (default 100 ms).
    pub callback_timeout: Duration,
    /// Generous wall-clock backstop per JS callback / activation (default 10 s).
    pub callback_wall_timeout: Duration,
    /// Worker-thread CPU time limit for `deactivate()` on clean shutdown (default 50 ms).
    pub deactivate_timeout: Duration,
    /// Generous wall-clock backstop for `deactivate()` on clean shutdown (default 2 s).
    pub deactivate_wall_timeout: Duration,
    /// Bounded inbox capacity (host -> extension).
    pub inbound_queue_capacity: usize,
    /// Bounded outbox capacity (extension -> host).
    pub outbound_queue_capacity: usize,
    /// Maximum outbound messages allowed during a single callback invocation.
    pub max_messages_per_callback: usize,
    /// Per-extension local storage limits.
    pub storage: StorageLimits,
    /// Declarative UI tree validation limits.
    pub ui_tree: UiTreeLimits,
    /// Per-hop HTTPS fetch timeout.
    pub fetch_timeout: Duration,
    /// Maximum fetch request body bytes.
    pub max_request_body_bytes: usize,
    /// Maximum fetch response body bytes.
    pub max_response_body_bytes: usize,
}

impl Default for RuntimeLimits {
    fn default() -> Self {
        Self {
            max_memory_bytes: 8 * 1024 * 1024,
            max_stack_bytes: 256 * 1024,
            callback_timeout: Duration::from_millis(100),
            callback_wall_timeout: Duration::from_secs(10),
            deactivate_timeout: Duration::from_millis(50),
            deactivate_wall_timeout: Duration::from_secs(2),
            inbound_queue_capacity: 128,
            outbound_queue_capacity: 256,
            max_messages_per_callback: 64,
            storage: StorageLimits::default(),
            ui_tree: UiTreeLimits::default(),
            fetch_timeout: DEFAULT_FETCH_TIMEOUT,
            max_request_body_bytes: DEFAULT_MAX_REQUEST_BODY_BYTES,
            max_response_body_bytes: DEFAULT_MAX_RESPONSE_BODY_BYTES,
        }
    }
}

/// Commands sent from `ExtensionHost` into an extension worker over a bounded channel.
#[derive(Debug)]
pub(crate) enum WorkerCommand {
    AppEvent(AppEvent),
    InvokeCommand { command_id: String },
    InvokeMenuItem { menu_id: String, context: MenuContext },
    RenderPage { page_id: String },
    PageAction { page_id: String, action: PageAction },
    Shutdown { run_deactivate: bool },
}

/// Lifecycle/fault notification delivered out-of-band so a message flood cannot hide faults.
#[derive(Debug, Clone)]
pub(crate) enum WorkerLifecycle {
    Ready,
    Faulted(FaultReason),
}

/// Atomic interrupt & deadline state shared between the host and a QuickJS runtime.
pub(crate) struct InterruptState {
    epoch: Instant,
    /// Hard cancellation: skips `deactivate()` and terminates immediately.
    cancel: AtomicBool,
    /// Graceful shutdown requested: interrupts in-flight callback, skips queued commands,
    /// runs `deactivate()` under `deactivate_timeout`, then exits.
    shutdown: AtomicBool,
    /// Interrupts current callback work (cleared immediately before running `deactivate()`).
    interrupt_work: AtomicBool,
    /// Shared cooperative cancellation flag passed into `SafeFetcher::execute_with_cancel`.
    fetch_cancel: Arc<AtomicBool>,
    timed_out: AtomicBool,
    flooded: AtomicBool,
    panicked: AtomicBool,
    panic_message: Mutex<Option<String>>,
    cpu_deadline_nanos: AtomicU64,
    wall_deadline_nanos: AtomicU64,
}

impl InterruptState {
    fn new() -> Self {
        Self {
            epoch: Instant::now(),
            cancel: AtomicBool::new(false),
            shutdown: AtomicBool::new(false),
            interrupt_work: AtomicBool::new(false),
            fetch_cancel: Arc::new(AtomicBool::new(false)),
            timed_out: AtomicBool::new(false),
            flooded: AtomicBool::new(false),
            panicked: AtomicBool::new(false),
            panic_message: Mutex::new(None),
            cpu_deadline_nanos: AtomicU64::new(0),
            wall_deadline_nanos: AtomicU64::new(0),
        }
    }

    pub(crate) fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
        self.interrupt_work.store(true, Ordering::Release);
        self.fetch_cancel.store(true, Ordering::Release);
    }

    pub(crate) fn request_shutdown(&self) {
        self.shutdown.store(true, Ordering::Release);
        self.interrupt_work.store(true, Ordering::Release);
        self.fetch_cancel.store(true, Ordering::Release);
    }

    fn clear_work_interrupt_for_deactivate(&self) {
        self.interrupt_work.store(false, Ordering::Release);
    }

    fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Acquire)
    }

    fn is_shutdown_requested(&self) -> bool {
        self.shutdown.load(Ordering::Acquire)
    }

    fn is_timed_out(&self) -> bool {
        self.timed_out.load(Ordering::Acquire)
    }

    fn is_flooded(&self) -> bool {
        self.flooded.load(Ordering::Acquire)
    }

    fn is_panicked(&self) -> bool {
        self.panicked.load(Ordering::Acquire)
    }

    fn take_panic_message(&self) -> String {
        self.panic_message
            .lock()
            .ok()
            .and_then(|mut guard| guard.take())
            .unwrap_or_else(|| "host callback panicked".to_owned())
    }

    fn mark_flooded(&self) {
        self.flooded.store(true, Ordering::Release);
    }

    fn mark_panicked(&self, msg: String) {
        if let Ok(mut guard) = self.panic_message.lock() {
            if guard.is_none() {
                *guard = Some(msg);
            }
        }
        self.panicked.store(true, Ordering::Release);
    }

    fn fetch_cancel_token(&self) -> FetchCancelToken {
        FetchCancelToken::from_flag(Arc::clone(&self.fetch_cancel))
    }

    fn begin_deadline(&self, cpu_timeout: Duration, wall_timeout: Duration) {
        self.timed_out.store(false, Ordering::Release);
        let wall_now = self.epoch.elapsed().as_nanos() as u64;
        if let Some(cpu_now) = current_thread_cpu_nanos() {
            let cpu_dl = cpu_now.saturating_add(cpu_timeout.as_nanos() as u64).max(1);
            let wall_dl = wall_now.saturating_add(wall_timeout.as_nanos() as u64).max(1);
            self.cpu_deadline_nanos.store(cpu_dl, Ordering::Release);
            self.wall_deadline_nanos.store(wall_dl, Ordering::Release);
        } else {
            let wall_dl = wall_now.saturating_add(cpu_timeout.as_nanos() as u64).max(1);
            self.cpu_deadline_nanos.store(0, Ordering::Release);
            self.wall_deadline_nanos.store(wall_dl, Ordering::Release);
        }
    }

    fn clear_deadline(&self) {
        self.cpu_deadline_nanos.store(0, Ordering::Release);
        self.wall_deadline_nanos.store(0, Ordering::Release);
    }

    fn should_interrupt(&self) -> bool {
        if self.cancel.load(Ordering::Relaxed)
            || self.interrupt_work.load(Ordering::Relaxed)
            || self.flooded.load(Ordering::Relaxed)
            || self.panicked.load(Ordering::Relaxed)
        {
            return true;
        }
        let cpu_dl = self.cpu_deadline_nanos.load(Ordering::Relaxed);
        if cpu_dl != 0 {
            if let Some(cpu_now) = current_thread_cpu_nanos() {
                if cpu_now >= cpu_dl {
                    self.timed_out.store(true, Ordering::Release);
                    return true;
                }
            }
        }
        let wall_dl = self.wall_deadline_nanos.load(Ordering::Relaxed);
        if wall_dl != 0 {
            let now = self.epoch.elapsed().as_nanos() as u64;
            if now >= wall_dl {
                self.timed_out.store(true, Ordering::Release);
                return true;
            }
        }
        false
    }
}

#[cfg(windows)]
fn current_thread_cpu_nanos() -> Option<u64> {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{GetCurrentThread, GetThreadTimes};
    let mut creation = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let mut exit = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let mut kernel = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let mut user = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let ok = unsafe { GetThreadTimes(GetCurrentThread(), &mut creation, &mut exit, &mut kernel, &mut user) };
    if ok == 0 {
        return None;
    }
    let to_u64 = |ft: FILETIME| ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64);
    let ticks_100ns = to_u64(kernel).saturating_add(to_u64(user));
    Some(ticks_100ns.saturating_mul(100))
}

#[cfg(unix)]
fn current_thread_cpu_nanos() -> Option<u64> {
    let mut time = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: `time` is a valid place for the answer.
    if unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut time) } != 0 {
        return None;
    }
    Some((time.tv_sec as u64).saturating_mul(1_000_000_000).saturating_add(time.tv_nsec as u64))
}

#[cfg(not(any(windows, unix)))]
fn current_thread_cpu_nanos() -> Option<u64> {
    None
}

/// RAII guard that clears the interrupt deadline ONLY after error formatting completes.
struct DeadlineGuard<'a>(&'a InterruptState);

impl Drop for DeadlineGuard<'_> {
    fn drop(&mut self) {
        self.0.clear_deadline();
    }
}

/// RAII guard that notifies `ExtensionHost` when the worker thread is about to exit.
struct FinishedGuard(Arc<(Mutex<bool>, Condvar)>, Arc<Signal>);

impl Drop for FinishedGuard {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.0;
        if let Ok(mut done) = lock.lock() {
            *done = true;
            cvar.notify_all();
        }
        // A fault, an end nobody expected, or a stopped script whose thread can be put away now.
        self.1.now();
    }
}

/// Background handle for a worker that did not finish within the bounded stop wait
/// (e.g. blocked inside an uncooperative `HttpFetcher`), reaped non-blockingly in `drain_events()`.
pub(crate) struct RetiringWorker {
    finished: Arc<(Mutex<bool>, Condvar)>,
    join_handle: Option<JoinHandle<()>>,
}

impl RetiringWorker {
    /// Non-blocking: joins and returns `true` if the worker thread has finished.
    pub(crate) fn try_reap(&mut self) -> bool {
        let is_done = self.finished.0.lock().map(|guard| *guard).unwrap_or(true);
        if is_done {
            if let Some(h) = self.join_handle.take() {
                let _ = h.join();
            }
            true
        } else {
            false
        }
    }

    /// Waits up to `max_wait` for the retiring worker to finish and joins if ready.
    pub(crate) fn wait_bounded(&mut self, max_wait: Duration) {
        let (lock, cvar) = &*self.finished;
        if let Ok(mut done) = lock.lock() {
            let deadline = Instant::now() + max_wait;
            while !*done {
                let rem = deadline.saturating_duration_since(Instant::now());
                if rem.is_zero() {
                    break;
                }
                match cvar.wait_timeout(done, rem) {
                    Ok((g, _)) => done = g,
                    Err(_) => return,
                }
            }
            let is_done = *done;
            drop(done);
            if is_done {
                if let Some(h) = self.join_handle.take() {
                    let _ = h.join();
                }
            }
        }
    }
}

/// Handle owned by `ExtensionHost` for a single running extension worker thread.
pub(crate) struct WorkerHandle {
    pub(crate) tx: SyncSender<WorkerCommand>,
    pub(crate) outbound_rx: Receiver<HostEvent>,
    pub(crate) lifecycle_rx: Receiver<WorkerLifecycle>,
    pub(crate) interrupt: Arc<InterruptState>,
    pub(crate) finished: Arc<(Mutex<bool>, Condvar)>,
    pub(crate) join_handle: Option<JoinHandle<()>>,
}

impl WorkerHandle {
    /// Signals the worker to stop immediately (interrupting any running JS callback) without blocking.
    pub(crate) fn signal_cancel(&self) {
        self.interrupt.cancel();
        let _ = self.tx.try_send(WorkerCommand::Shutdown { run_deactivate: false });
    }

    /// Stops the worker cleanly within `max_wait`, immediately dropping inbound/outbound
    /// receivers so no stale events can reach the host. Returns `Some(RetiringWorker)` if the
    /// worker is still blocked (e.g. inside an uncooperative `HttpFetcher`) past `max_wait`.
    pub(crate) fn stop_bounded(mut self, run_deactivate: bool, max_wait: Duration) -> Option<RetiringWorker> {
        // Drop receivers immediately so any late events from a retiring worker are discarded.
        drop(self.outbound_rx);
        drop(self.lifecycle_rx);

        if run_deactivate {
            self.interrupt.request_shutdown();
        } else {
            self.interrupt.cancel();
        }
        let _ = self.tx.try_send(WorkerCommand::Shutdown { run_deactivate });
        drop(self.tx);

        let mut retiring = RetiringWorker { finished: self.finished, join_handle: self.join_handle.take() };
        retiring.wait_bounded(max_wait);
        if retiring.join_handle.is_none() {
            None
        } else {
            Some(retiring)
        }
    }
}

#[derive(Default)]
struct PlaybackCache {
    track: Option<TrackInfo>,
    state: Option<PlaybackState>,
    queue: Option<QueueSummary>,
}

/// The way out of a script. The host hears that something is there, and again when the callback is through, so that it
/// need not fetch the half of what belongs together.
struct Outbox {
    tx: SyncSender<HostEvent>,
    signal: Arc<Signal>,
    unsaid: Cell<bool>,
}

impl Outbox {
    fn try_send(&self, event: HostEvent) -> Result<(), TrySendError<()>> {
        self.tx.try_send(event).map_err(|e| match e {
            TrySendError::Full(_) => TrySendError::Full(()),
            TrySendError::Disconnected(_) => TrySendError::Disconnected(()),
        })?;
        self.unsaid.set(true);
        self.signal.soon();
        Ok(())
    }

    fn complete(&self) {
        if self.unsaid.take() {
            self.signal.now();
        }
    }
}

/// Whichever way a worker ends, what its script has stored goes to the disk before its thread ends.
struct SaveAtEnd(Rc<RefCell<BridgeState>>);

impl Drop for SaveAtEnd {
    fn drop(&mut self) {
        if let Ok(mut bridge) = self.0.try_borrow_mut() {
            bridge.save_storage("end");
        }
    }
}

struct BridgeState {
    extension_id: String,
    permissions: PermissionSet,
    limits: RuntimeLimits,
    outbound_tx: Rc<Outbox>,
    interrupt: Arc<InterruptState>,
    storage_root: PathBuf,
    storage: Option<ExtensionStorage>,
    fetcher: SafeFetcher,
    playback: PlaybackCache,
    messages_in_callback: usize,
    registered_commands: BTreeSet<String>,
    registered_menus: BTreeSet<String>,
    registered_pages: BTreeSet<String>,
    registered_themes: BTreeSet<String>,
}

impl BridgeState {
    fn reset_callback_budget(&mut self) {
        self.messages_in_callback = 0;
    }

    fn emit(&mut self, event: HostEvent) -> Result<(), String> {
        self.messages_in_callback += 1;
        if self.messages_in_callback > self.limits.max_messages_per_callback {
            self.interrupt.mark_flooded();
            return Err(format!(
                "message flood limit exceeded (max {} messages per callback)",
                self.limits.max_messages_per_callback
            ));
        }

        match self.outbound_tx.try_send(event) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(_)) => {
                self.interrupt.mark_flooded();
                Err(format!(
                    "message flood limit exceeded (outbound queue capacity {} full)",
                    self.limits.outbound_queue_capacity
                ))
            }
            Err(TrySendError::Disconnected(_)) => {
                self.interrupt.cancel();
                Err("host disconnected".to_owned())
            }
        }
    }

    fn ensure_storage(&mut self) -> Result<&mut ExtensionStorage, String> {
        if self.storage.is_none() {
            let mut opened = ExtensionStorage::open(&self.storage_root, &self.extension_id, self.limits.storage)
                .map_err(|e| e.to_string())?;
            opened.saved_by_owner = true;
            self.storage = Some(opened);
        }
        Ok(self.storage.as_mut().expect("storage initialized"))
    }

    /// Writes what the script has stored since the first value of this callback, in one go. The script is not there
    /// any more to hear of an error, so it is reported like one that the script does not catch.
    fn save_storage(&mut self, phase: &str) {
        if let Some(Err(e)) = self.storage.as_mut().map(ExtensionStorage::save) {
            let _ = self.outbound_tx.try_send(HostEvent::RuntimeError {
                extension_id: self.extension_id.clone(),
                phase: phase.to_owned(),
                message: e.to_string(),
            });
        }
    }

    fn handle_call(&mut self, op: &str, payload_json: &str) -> Result<String, String> {
        if self.interrupt.should_interrupt() {
            return Err("interrupted".to_owned());
        }
        match op {
            "permissions.has" => {
                #[derive(Deserialize)]
                struct Req {
                    permission: String,
                }
                let req: Req = serde_json::from_str(payload_json).map_err(|e| e.to_string())?;
                let granted = self.permissions.check_raw(&req.permission).is_ok();
                Ok(if granted { "true" } else { "false" }.to_owned())
            }

            "commands.register" => {
                self.permissions.check(&Permission::UiCommands).map_err(|e| e.to_string())?;
                #[derive(Deserialize)]
                struct Req {
                    id: String,
                    title: String,
                    shortcut: Option<String>,
                    button: Option<crate::types::ButtonLocation>,
                }
                let req: Req = serde_json::from_str(payload_json).map_err(|e| e.to_string())?;
                check_non_empty("command.id", &req.id, 128).map_err(|e| e.to_string())?;
                check_non_empty("command.title", &req.title, 200).map_err(|e| e.to_string())?;
                if let Some(ref sc) = req.shortcut {
                    check_non_empty("command.shortcut", sc, 64).map_err(|e| e.to_string())?;
                }
                if !self.registered_commands.contains(&req.id)
                    && self.registered_commands.len() >= MAX_REGISTERED_COMMANDS
                {
                    return Err(format!("maximum registered commands ({MAX_REGISTERED_COMMANDS}) exceeded"));
                }
                self.emit(HostEvent::CommandRegistered {
                    extension_id: self.extension_id.clone(),
                    command: CommandSpec {
                        id: req.id.clone(),
                        title: req.title,
                        shortcut: req.shortcut,
                        button: req.button,
                    },
                })?;
                self.registered_commands.insert(req.id);
                Ok("null".to_owned())
            }

            "commands.unregister" => {
                self.permissions.check(&Permission::UiCommands).map_err(|e| e.to_string())?;
                #[derive(Deserialize)]
                struct Req {
                    id: String,
                }
                let req: Req = serde_json::from_str(payload_json).map_err(|e| e.to_string())?;
                check_non_empty("command.id", &req.id, 128).map_err(|e| e.to_string())?;
                self.registered_commands.remove(&req.id);
                self.emit(HostEvent::CommandUnregistered {
                    extension_id: self.extension_id.clone(),
                    command_id: req.id,
                })?;
                Ok("null".to_owned())
            }

            "menus.register" => {
                self.permissions.check(&Permission::UiMenus).map_err(|e| e.to_string())?;
                #[derive(Deserialize)]
                struct Req {
                    id: String,
                    target: String,
                    label: String,
                    when: Option<crate::types::MenuCondition>,
                }
                let req: Req = serde_json::from_str(payload_json).map_err(|e| e.to_string())?;
                check_non_empty("menu.id", &req.id, 128).map_err(|e| e.to_string())?;
                check_non_empty("menu.label", &req.label, 200).map_err(|e| e.to_string())?;
                let target = MenuTarget::parse(&req.target).map_err(|e| e.to_string())?;
                if !self.registered_menus.contains(&req.id) && self.registered_menus.len() >= MAX_REGISTERED_MENUS {
                    return Err(format!("maximum registered menu items ({MAX_REGISTERED_MENUS}) exceeded"));
                }
                self.emit(HostEvent::MenuItemRegistered {
                    extension_id: self.extension_id.clone(),
                    item: MenuItemSpec { id: req.id.clone(), target, label: req.label, when: req.when },
                })?;
                self.registered_menus.insert(req.id);
                Ok("null".to_owned())
            }

            "menus.unregister" => {
                self.permissions.check(&Permission::UiMenus).map_err(|e| e.to_string())?;
                #[derive(Deserialize)]
                struct Req {
                    id: String,
                }
                let req: Req = serde_json::from_str(payload_json).map_err(|e| e.to_string())?;
                check_non_empty("menu.id", &req.id, 128).map_err(|e| e.to_string())?;
                self.registered_menus.remove(&req.id);
                self.emit(HostEvent::MenuItemUnregistered {
                    extension_id: self.extension_id.clone(),
                    menu_id: req.id,
                })?;
                Ok("null".to_owned())
            }

            "pages.register" => {
                self.permissions.check(&Permission::UiPages).map_err(|e| e.to_string())?;
                #[derive(Deserialize)]
                struct Req {
                    id: String,
                    title: String,
                    icon: Option<String>,
                }
                let req: Req = serde_json::from_str(payload_json).map_err(|e| e.to_string())?;
                check_non_empty("page.id", &req.id, 128).map_err(|e| e.to_string())?;
                check_non_empty("page.title", &req.title, 200).map_err(|e| e.to_string())?;
                if let Some(ref icon) = req.icon {
                    check_icon_name(icon).map_err(|e| e.to_string())?;
                }
                if !self.registered_pages.contains(&req.id) && self.registered_pages.len() >= MAX_REGISTERED_PAGES {
                    return Err(format!("maximum registered pages ({MAX_REGISTERED_PAGES}) exceeded"));
                }
                self.emit(HostEvent::PageRegistered {
                    extension_id: self.extension_id.clone(),
                    page: PageSpec { id: req.id.clone(), title: req.title, icon: req.icon },
                })?;
                self.registered_pages.insert(req.id);
                Ok("null".to_owned())
            }

            "pages.unregister" => {
                self.permissions.check(&Permission::UiPages).map_err(|e| e.to_string())?;
                #[derive(Deserialize)]
                struct Req {
                    id: String,
                }
                let req: Req = serde_json::from_str(payload_json).map_err(|e| e.to_string())?;
                check_non_empty("page.id", &req.id, 128).map_err(|e| e.to_string())?;
                self.registered_pages.remove(&req.id);
                self.emit(HostEvent::PageUnregistered { extension_id: self.extension_id.clone(), page_id: req.id })?;
                Ok("null".to_owned())
            }

            "pages.submitRender" => {
                self.permissions.check(&Permission::UiPages).map_err(|e| e.to_string())?;
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct Req {
                    page_id: String,
                    root: UiNode,
                }
                let req: Req = serde_json::from_str(payload_json).map_err(|e| e.to_string())?;
                check_non_empty("pageId", &req.page_id, 128).map_err(|e| e.to_string())?;
                if !self.registered_pages.contains(&req.page_id) {
                    return Err(format!("page '{}' is not registered by this extension", req.page_id));
                }
                req.root.validate(&self.limits.ui_tree).map_err(|e| e.to_string())?;
                self.emit(HostEvent::PageRendered {
                    extension_id: self.extension_id.clone(),
                    page_id: req.page_id,
                    root: req.root,
                })?;
                Ok("null".to_owned())
            }

            "themes.register" => {
                self.permissions.check(&Permission::ThemeWrite).map_err(|e| e.to_string())?;
                let theme: ThemeSpec = serde_json::from_str(payload_json).map_err(|e| e.to_string())?;
                theme.validate().map_err(|e| e.to_string())?;
                if !self.registered_themes.contains(&theme.id) && self.registered_themes.len() >= MAX_REGISTERED_THEMES
                {
                    return Err(format!("maximum registered themes ({MAX_REGISTERED_THEMES}) exceeded"));
                }
                let theme_id = theme.id.clone();
                self.emit(HostEvent::ThemeRegistered { extension_id: self.extension_id.clone(), theme })?;
                self.registered_themes.insert(theme_id);
                Ok("null".to_owned())
            }

            "themes.unregister" => {
                self.permissions.check(&Permission::ThemeWrite).map_err(|e| e.to_string())?;
                #[derive(Deserialize)]
                struct Req {
                    id: String,
                }
                let req: Req = serde_json::from_str(payload_json).map_err(|e| e.to_string())?;
                check_non_empty("theme.id", &req.id, 64).map_err(|e| e.to_string())?;
                self.registered_themes.remove(&req.id);
                self.emit(HostEvent::ThemeUnregistered { extension_id: self.extension_id.clone(), theme_id: req.id })?;
                Ok("null".to_owned())
            }

            "events.subscribe" => {
                self.permissions.check(&Permission::PlaybackRead).map_err(|e| e.to_string())?;
                #[derive(Deserialize)]
                struct Req {
                    event: String,
                }
                let req: Req = serde_json::from_str(payload_json).map_err(|e| e.to_string())?;
                match req.event.as_str() {
                    "trackChange" | "playbackChange" | "queueChange" | "positionSync" => Ok("null".to_owned()),
                    other => Err(format!(
                        "unknown event '{other}': expected trackChange, playbackChange, queueChange, or positionSync"
                    )),
                }
            }

            "playback.getTrack" => {
                self.permissions.check(&Permission::PlaybackRead).map_err(|e| e.to_string())?;
                serde_json::to_string(&self.playback.track).map_err(|e| e.to_string())
            }

            "playback.getState" => {
                self.permissions.check(&Permission::PlaybackRead).map_err(|e| e.to_string())?;
                serde_json::to_string(&self.playback.state).map_err(|e| e.to_string())
            }

            "playback.getQueue" => {
                self.permissions.check(&Permission::PlaybackRead).map_err(|e| e.to_string())?;
                serde_json::to_string(&self.playback.queue).map_err(|e| e.to_string())
            }

            "playback.control" => {
                self.permissions.check(&Permission::PlaybackControl).map_err(|e| e.to_string())?;
                #[derive(Deserialize)]
                #[serde(tag = "action", rename_all = "camelCase")]
                enum Req {
                    Play,
                    Pause,
                    TogglePlay,
                    Next,
                    Previous,
                    Seek {
                        #[serde(rename = "positionMs")]
                        position_ms: u64,
                    },
                    SetVolume {
                        volume: f32,
                    },
                    SetShuffle {
                        enabled: bool,
                    },
                    SetRepeat {
                        mode: String,
                    },
                    AddToQueue {
                        uri: String,
                    },
                }
                let req: Req = serde_json::from_str(payload_json).map_err(|e| e.to_string())?;
                let command = match req {
                    Req::Play => PlaybackCommand::Play,
                    Req::Pause => PlaybackCommand::Pause,
                    Req::TogglePlay => PlaybackCommand::TogglePlay,
                    Req::Next => PlaybackCommand::Next,
                    Req::Previous => PlaybackCommand::Previous,
                    Req::Seek { position_ms } => PlaybackCommand::Seek { position_ms },
                    Req::SetVolume { volume } => {
                        if !volume.is_finite() || !(0.0..=1.0).contains(&volume) {
                            return Err(format!("invalid volume {volume}: expected a finite number in 0.0..=1.0"));
                        }
                        PlaybackCommand::SetVolume { volume }
                    }
                    Req::SetShuffle { enabled } => PlaybackCommand::SetShuffle { enabled },
                    Req::SetRepeat { mode } => {
                        PlaybackCommand::SetRepeat { mode: RepeatMode::parse(&mode).map_err(|e| e.to_string())? }
                    }
                    Req::AddToQueue { uri } => {
                        validate_playable_spotify_uri(&uri).map_err(|e| e.to_string())?;
                        PlaybackCommand::AddToQueue { uri }
                    }
                };
                self.emit(HostEvent::PlaybackCommand { extension_id: self.extension_id.clone(), command })?;
                Ok("null".to_owned())
            }

            "storage.get" => {
                self.permissions.check(&Permission::StorageLocal).map_err(|e| e.to_string())?;
                #[derive(Deserialize)]
                struct Req {
                    key: String,
                }
                let req: Req = serde_json::from_str(payload_json).map_err(|e| e.to_string())?;
                let val = self.ensure_storage()?.get(&req.key).map_err(|e| e.to_string())?;
                let wrapper = match val {
                    Some(v) => json!({ "found": true, "value": v }),
                    None => json!({ "found": false }),
                };
                Ok(wrapper.to_string())
            }

            "storage.set" => {
                self.permissions.check(&Permission::StorageLocal).map_err(|e| e.to_string())?;
                #[derive(Deserialize)]
                struct Req {
                    key: String,
                    value: JsonValue,
                }
                let req: Req = serde_json::from_str(payload_json).map_err(|e| e.to_string())?;
                self.ensure_storage()?.set(req.key, req.value).map_err(|e| e.to_string())?;
                Ok("null".to_owned())
            }

            "storage.remove" => {
                self.permissions.check(&Permission::StorageLocal).map_err(|e| e.to_string())?;
                #[derive(Deserialize)]
                struct Req {
                    key: String,
                }
                let req: Req = serde_json::from_str(payload_json).map_err(|e| e.to_string())?;
                let removed = self.ensure_storage()?.remove(&req.key).map_err(|e| e.to_string())?;
                Ok(if removed { "true" } else { "false" }.to_owned())
            }

            "storage.keys" => {
                self.permissions.check(&Permission::StorageLocal).map_err(|e| e.to_string())?;
                let keys = self.ensure_storage()?.keys();
                serde_json::to_string(&keys).map_err(|e| e.to_string())
            }

            "storage.clear" => {
                self.permissions.check(&Permission::StorageLocal).map_err(|e| e.to_string())?;
                self.ensure_storage()?.clear().map_err(|e| e.to_string())?;
                Ok("null".to_owned())
            }

            "toasts.show" => {
                self.permissions.check(&Permission::UiToasts).map_err(|e| e.to_string())?;
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct Req {
                    message: String,
                    #[serde(default)]
                    level: ToastLevel,
                    #[serde(default)]
                    duration_ms: Option<u32>,
                }
                let req: Req = serde_json::from_str(payload_json).map_err(|e| e.to_string())?;
                check_non_empty("toast.message", &req.message, 500).map_err(|e| e.to_string())?;
                let duration_ms = req.duration_ms.unwrap_or(3_500).clamp(1_000, 15_000);
                self.emit(HostEvent::ToastShown {
                    extension_id: self.extension_id.clone(),
                    toast: ToastMessage { message: req.message, level: req.level, duration_ms },
                })?;
                Ok("null".to_owned())
            }

            "net.fetch" => {
                #[derive(Deserialize)]
                struct Req {
                    url: String,
                    #[serde(default = "default_get")]
                    method: String,
                    #[serde(default)]
                    headers: BTreeMap<String, String>,
                    #[serde(default)]
                    body: Option<String>,
                }
                fn default_get() -> String {
                    "GET".to_owned()
                }
                let req: Req = serde_json::from_str(payload_json).map_err(|e| e.to_string())?;
                let allowed_hosts = self.permissions.allowed_fetch_hosts();

                // Validate URL & permission on the Rust side before invoking the fetcher.
                let validated = validate_fetch_url(&req.url, &allowed_hosts).map_err(|err| match err {
                    NetError::HostNotAllowed { host } => {
                        format!("permission denied: 'net.fetch:{host}' is not granted to this extension")
                    }
                    other => other.to_string(),
                })?;

                // Explicit Rust-side permission check against the validated normalized host.
                self.permissions
                    .check(&Permission::NetFetch(validated.host().to_owned()))
                    .map_err(|e| e.to_string())?;

                let method = HttpMethod::parse(&req.method).map_err(|e| e.to_string())?;
                // The answer may take long. What the script said and stored before must not wait for it.
                self.save_storage("net.fetch");
                self.outbound_tx.complete();
                let resp = self
                    .fetcher
                    .execute_with_cancel(
                        method,
                        &req.url,
                        req.headers,
                        req.body.map(String::into_bytes),
                        &allowed_hosts,
                        self.interrupt.fetch_cancel_token(),
                    )
                    .map_err(|e| e.to_string())?;

                let body_text = String::from_utf8_lossy(&resp.body).into_owned();
                let payload = json!({
                    "status": resp.status,
                    "headers": resp.headers,
                    "bodyText": body_text,
                });
                Ok(payload.to_string())
            }

            "log" => {
                #[derive(Deserialize)]
                struct Req {
                    level: LogLevel,
                    message: String,
                }
                let req: Req = serde_json::from_str(payload_json).map_err(|e| e.to_string())?;
                let truncated: String = req.message.chars().take(1_024).collect();
                self.emit(HostEvent::Log {
                    extension_id: self.extension_id.clone(),
                    level: req.level,
                    message: truncated,
                })?;
                Ok("null".to_owned())
            }

            other => Err(format!("permission denied: unknown operation '{other}'")),
        }
    }
}

/// Spawns one dedicated QuickJS-NG worker thread for a validated extension.
pub(crate) fn spawn_worker(
    loaded: LoadedExtension,
    limits: RuntimeLimits,
    storage_root: PathBuf,
    fetcher: SafeFetcher,
    signal: Arc<Signal>,
) -> Result<WorkerHandle, std::io::Error> {
    let (cmd_tx, cmd_rx) = mpsc::sync_channel::<WorkerCommand>(limits.inbound_queue_capacity);
    let (outbound_tx, outbound_rx) = mpsc::sync_channel::<HostEvent>(limits.outbound_queue_capacity);
    let (lifecycle_tx, lifecycle_rx) = mpsc::sync_channel::<WorkerLifecycle>(4);
    let interrupt = Arc::new(InterruptState::new());
    let finished = Arc::new((Mutex::new(false), Condvar::new()));

    let interrupt_worker = Arc::clone(&interrupt);
    let finished_worker = Arc::clone(&finished);
    let thread_name = format!("gravify-ext-{}", loaded.manifest.id);

    // 2 MiB virtual thread stack (lazily committed on Windows) keeps plenty of room above
    // QuickJS's 256 KiB JS stack limit so deep JS recursion raises RangeError cleanly.
    let join_handle = thread::Builder::new().name(thread_name).stack_size(2 * 1024 * 1024).spawn(move || {
        let _finished_guard = FinishedGuard(finished_worker, Arc::clone(&signal));
        let panic_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            run_worker_loop(
                loaded,
                limits,
                storage_root,
                fetcher,
                cmd_rx,
                Outbox { tx: outbound_tx, signal, unsaid: Cell::new(false) },
                lifecycle_tx.clone(),
                interrupt_worker,
            );
        }));

        if let Err(payload) = panic_result {
            let msg = if let Some(s) = payload.downcast_ref::<&str>() {
                (*s).to_owned()
            } else if let Some(s) = payload.downcast_ref::<String>() {
                s.clone()
            } else {
                "worker thread panicked".to_owned()
            };
            let _ = lifecycle_tx.try_send(WorkerLifecycle::Faulted(FaultReason::RuntimePanicked(msg)));
        }
    })?;

    Ok(WorkerHandle { tx: cmd_tx, outbound_rx, lifecycle_rx, interrupt, finished, join_handle: Some(join_handle) })
}

#[allow(clippy::too_many_arguments)]
fn run_worker_loop(
    loaded: LoadedExtension,
    limits: RuntimeLimits,
    storage_root: PathBuf,
    fetcher: SafeFetcher,
    cmd_rx: Receiver<WorkerCommand>,
    outbound_tx: Outbox,
    lifecycle_tx: SyncSender<WorkerLifecycle>,
    interrupt: Arc<InterruptState>,
) {
    let outbound_tx = Rc::new(outbound_tx);
    let rt = match Runtime::new() {
        Ok(rt) => rt,
        Err(e) => {
            let _ = lifecycle_tx.try_send(WorkerLifecycle::Faulted(FaultReason::LoadFailed(format!(
                "failed to create QuickJS runtime: {e}"
            ))));
            return;
        }
    };

    // IMPORTANT: `rquickjs` uses the default QuickJS C allocator (not `rust-alloc`),
    // so `set_memory_limit` and `set_max_stack_size` are strictly enforced.
    rt.set_memory_limit(limits.max_memory_bytes);
    rt.set_max_stack_size(limits.max_stack_bytes);

    let int_for_handler = Arc::clone(&interrupt);
    rt.set_interrupt_handler(Some(Box::new(move || int_for_handler.should_interrupt())));

    let ctx = match Context::full(&rt) {
        Ok(ctx) => ctx,
        Err(e) => {
            let _ = lifecycle_tx.try_send(WorkerLifecycle::Faulted(FaultReason::LoadFailed(format!(
                "failed to create QuickJS context: {e}"
            ))));
            return;
        }
    };

    let extension_id = loaded.manifest.id.clone();
    let permissions = loaded.manifest.permissions.clone();
    let bridge = Rc::new(RefCell::new(BridgeState {
        extension_id: extension_id.clone(),
        permissions: permissions.clone(),
        limits: limits.clone(),
        outbound_tx: Rc::clone(&outbound_tx),
        interrupt: Arc::clone(&interrupt),
        storage_root,
        storage: None,
        fetcher,
        playback: PlaybackCache::default(),
        messages_in_callback: 0,
        registered_commands: BTreeSet::new(),
        registered_menus: BTreeSet::new(),
        registered_pages: BTreeSet::new(),
        registered_themes: BTreeSet::new(),
    }));

    let _save_at_end = SaveAtEnd(Rc::clone(&bridge));

    // Install frozen `gravify` API v1 and obtain hidden internal dispatcher object.
    let (dispatch_persistent, mut deactivate_persistent) = match ctx.with(|ctx| {
        let dispatch_obj = install_bootstrap(&ctx, Rc::clone(&bridge), &extension_id)
            .map_err(|msg| FaultReason::LoadFailed(format!("bootstrap failed: {msg}")))?;

        // Compile and evaluate extension module under callback timeout.
        // RAII guard ensures the deadline stays armed throughout error formatting (blocks getter loops).
        bridge.borrow_mut().reset_callback_budget();
        interrupt.begin_deadline(limits.callback_timeout, limits.callback_wall_timeout);
        let _deadline_guard = DeadlineGuard(&interrupt);

        let declared = Module::declare(ctx.clone(), loaded.manifest.main.as_str(), loaded.source);
        let declared = match declared.catch(&ctx) {
            Ok(m) => m,
            Err(caught) => {
                return Err(classify_load_error(&interrupt, &limits, "parse", caught, true));
            }
        };

        let (evaluated, eval_promise) = match declared.eval().catch(&ctx) {
            Ok(pair) => pair,
            Err(caught) => {
                return Err(classify_load_error(&interrupt, &limits, "load", caught, false));
            }
        };

        drain_jobs_or_fault(&ctx, &interrupt, &limits, "load", true)?;
        check_promise_rejected(&ctx, &interrupt, &limits, &eval_promise, "load", true)?;

        let activate_fn: Option<Function> = evaluated.get("activate").ok().flatten();
        let deactivate_fn: Option<Function> = evaluated.get("deactivate").ok().flatten();

        if let Some(activate) = activate_fn {
            let ctx_arg = Object::new(ctx.clone()).map_err(|e| FaultReason::LoadFailed(e.to_string()))?;
            let _ = ctx_arg.set("extensionId", extension_id.as_str());
            let _ = ctx_arg.set("apiVersion", CURRENT_API_VERSION);

            let res: Result<Value, CaughtError> = activate.call((ctx_arg,)).catch(&ctx);
            match res {
                Ok(val) => {
                    if interrupt.is_panicked() {
                        return Err(FaultReason::RuntimePanicked(interrupt.take_panic_message()));
                    }
                    drain_jobs_or_fault(&ctx, &interrupt, &limits, "activate", true)?;
                    if let Some(promise) = val.as_promise() {
                        check_promise_rejected(&ctx, &interrupt, &limits, promise, "activate", true)?;
                    }
                }
                Err(caught) => {
                    return Err(classify_load_error(&interrupt, &limits, "activate", caught, false));
                }
            }
        }

        let dispatch_saved = Persistent::save(&ctx, dispatch_obj);
        let deactivate_saved = deactivate_fn.map(|f| Persistent::save(&ctx, f));
        Ok((dispatch_saved, deactivate_saved))
    }) {
        Ok(pair) => pair,
        Err(fault) => {
            if !interrupt.is_cancelled() && !interrupt.is_shutdown_requested() {
                let _ = lifecycle_tx.try_send(WorkerLifecycle::Faulted(fault));
            }
            return;
        }
    };

    if interrupt.is_cancelled() || interrupt.is_shutdown_requested() {
        return;
    }

    bridge.borrow_mut().save_storage("activate");
    let _ = lifecycle_tx.try_send(WorkerLifecycle::Ready);
    outbound_tx.unsaid.set(true);

    let run_deactivate_once = |deactivate_slot: &mut Option<Persistent<Function<'static>>>| {
        if interrupt.is_cancelled() {
            return;
        }
        if let Some(deactivate_saved) = deactivate_slot.take() {
            ctx.with(|ctx| {
                if let Ok(func) = deactivate_saved.restore(&ctx) {
                    bridge.borrow_mut().reset_callback_budget();
                    interrupt.clear_work_interrupt_for_deactivate();
                    interrupt.begin_deadline(limits.deactivate_timeout, limits.deactivate_wall_timeout);
                    let _deadline_guard = DeadlineGuard(&interrupt);
                    let _ = func.call::<_, Value>(());
                    let _ = ctx.drain_jobs();
                }
            });
        }
    };

    // Main message loop: receives commands from `ExtensionHost` until Shutdown or fatal fault.
    loop {
        if interrupt.is_cancelled() {
            break;
        }
        if interrupt.is_shutdown_requested() {
            run_deactivate_once(&mut deactivate_persistent);
            break;
        }

        outbound_tx.complete();
        let Ok(cmd) = cmd_rx.recv() else {
            break;
        };

        if interrupt.is_cancelled() {
            break;
        }

        match cmd {
            WorkerCommand::Shutdown { run_deactivate } => {
                if run_deactivate {
                    run_deactivate_once(&mut deactivate_persistent);
                }
                break;
            }

            WorkerCommand::AppEvent(app_event) => {
                // Hard Rust-side permission gate: never deliver playback data without `playback.read`.
                if !permissions.has(&Permission::PlaybackRead) {
                    continue;
                }
                if interrupt.is_shutdown_requested() {
                    run_deactivate_once(&mut deactivate_persistent);
                    break;
                }

                let (event_name, payload_json) = match app_event {
                    AppEvent::TrackChanged(track) => {
                        let json_str = serde_json::to_string(&track).unwrap_or_else(|_| "null".to_owned());
                        bridge.borrow_mut().playback.track = track;
                        ("trackChange", json_str)
                    }
                    AppEvent::PlaybackChanged(state) => {
                        let json_str = serde_json::to_string(&state).unwrap_or_else(|_| "null".to_owned());
                        bridge.borrow_mut().playback.state = Some(state);
                        ("playbackChange", json_str)
                    }
                    AppEvent::QueueChanged(queue) => {
                        let json_str = serde_json::to_string(&queue).unwrap_or_else(|_| "null".to_owned());
                        bridge.borrow_mut().playback.queue = Some(queue);
                        ("queueChange", json_str)
                    }
                    AppEvent::PositionSynced(sync) => {
                        let json_str = serde_json::to_string(&sync).unwrap_or_else(|_| "null".to_owned());
                        ("positionSync", json_str)
                    }
                };

                if let Some(fault) = invoke_dispatch(
                    &ctx,
                    &dispatch_persistent,
                    &bridge,
                    &interrupt,
                    &limits,
                    &outbound_tx,
                    &extension_id,
                    &format!("event:{event_name}"),
                    "emitEvent",
                    (event_name, payload_json),
                ) {
                    if !interrupt.is_cancelled() && !interrupt.is_shutdown_requested() {
                        let _ = lifecycle_tx.try_send(WorkerLifecycle::Faulted(fault));
                    }
                    break;
                }
            }

            WorkerCommand::InvokeCommand { command_id } => {
                if !permissions.has(&Permission::UiCommands) {
                    continue;
                }
                if interrupt.is_shutdown_requested() {
                    run_deactivate_once(&mut deactivate_persistent);
                    break;
                }
                let phase = format!("command:{command_id}");
                if let Some(fault) = invoke_dispatch(
                    &ctx,
                    &dispatch_persistent,
                    &bridge,
                    &interrupt,
                    &limits,
                    &outbound_tx,
                    &extension_id,
                    &phase,
                    "invokeCommand",
                    (command_id,),
                ) {
                    if !interrupt.is_cancelled() && !interrupt.is_shutdown_requested() {
                        let _ = lifecycle_tx.try_send(WorkerLifecycle::Faulted(fault));
                    }
                    break;
                }
            }

            WorkerCommand::InvokeMenuItem { menu_id, mut context } => {
                if !permissions.has(&Permission::UiMenus) {
                    continue;
                }
                if interrupt.is_shutdown_requested() {
                    run_deactivate_once(&mut deactivate_persistent);
                    break;
                }
                // Defense-in-depth: never leak currently playing track metadata via `player`
                // context menu to extensions lacking `playback.read`.
                if context.target == MenuTarget::Player && !permissions.has(&Permission::PlaybackRead) {
                    context.uri = None;
                    context.id = None;
                    context.name = None;
                }
                let ctx_json = serde_json::to_string(&context).unwrap_or_else(|_| "{}".to_owned());
                let phase = format!("menu:{menu_id}");
                if let Some(fault) = invoke_dispatch(
                    &ctx,
                    &dispatch_persistent,
                    &bridge,
                    &interrupt,
                    &limits,
                    &outbound_tx,
                    &extension_id,
                    &phase,
                    "invokeMenu",
                    (menu_id, ctx_json),
                ) {
                    if !interrupt.is_cancelled() && !interrupt.is_shutdown_requested() {
                        let _ = lifecycle_tx.try_send(WorkerLifecycle::Faulted(fault));
                    }
                    break;
                }
            }

            WorkerCommand::RenderPage { page_id } => {
                if !permissions.has(&Permission::UiPages) {
                    continue;
                }
                if interrupt.is_shutdown_requested() {
                    run_deactivate_once(&mut deactivate_persistent);
                    break;
                }
                let phase = format!("page:render:{page_id}");
                if let Some(fault) = invoke_dispatch(
                    &ctx,
                    &dispatch_persistent,
                    &bridge,
                    &interrupt,
                    &limits,
                    &outbound_tx,
                    &extension_id,
                    &phase,
                    "renderPage",
                    (page_id,),
                ) {
                    if !interrupt.is_cancelled() && !interrupt.is_shutdown_requested() {
                        let _ = lifecycle_tx.try_send(WorkerLifecycle::Faulted(fault));
                    }
                    break;
                }
            }

            WorkerCommand::PageAction { page_id, action } => {
                if !permissions.has(&Permission::UiPages) {
                    continue;
                }
                if interrupt.is_shutdown_requested() {
                    run_deactivate_once(&mut deactivate_persistent);
                    break;
                }
                let action_json = serde_json::to_string(&action).unwrap_or_else(|_| "{}".to_owned());
                let phase = format!("page:action:{page_id}");
                if let Some(fault) = invoke_dispatch(
                    &ctx,
                    &dispatch_persistent,
                    &bridge,
                    &interrupt,
                    &limits,
                    &outbound_tx,
                    &extension_id,
                    &phase,
                    "pageAction",
                    (page_id, action_json),
                ) {
                    if !interrupt.is_cancelled() && !interrupt.is_shutdown_requested() {
                        let _ = lifecycle_tx.try_send(WorkerLifecycle::Faulted(fault));
                    }
                    break;
                }
            }
        }
    }

    // Explicitly drop QuickJS objects before Runtime drops (required by rquickjs).
    drop(deactivate_persistent);
    drop(dispatch_persistent);
    drop(ctx);
    rt.set_interrupt_handler(None);
    drop(rt);
}

#[allow(clippy::too_many_arguments)]
fn invoke_dispatch<A>(
    ctx: &Context,
    dispatch_persistent: &Persistent<Object<'static>>,
    bridge: &Rc<RefCell<BridgeState>>,
    interrupt: &Arc<InterruptState>,
    limits: &RuntimeLimits,
    outbound_tx: &Outbox,
    extension_id: &str,
    phase: &str,
    method_name: &str,
    args: A,
) -> Option<FaultReason>
where
    A: for<'js> rquickjs::function::IntoArgs<'js>,
{
    let fault = ctx.with(|ctx| {
        let dispatch_obj = match dispatch_persistent.clone().restore(&ctx) {
            Ok(obj) => obj,
            Err(e) => return Some(FaultReason::LoadFailed(e.to_string())),
        };
        let func: Function = match dispatch_obj.get(method_name) {
            Ok(f) => f,
            Err(e) => return Some(FaultReason::LoadFailed(e.to_string())),
        };

        bridge.borrow_mut().reset_callback_budget();
        interrupt.begin_deadline(limits.callback_timeout, limits.callback_wall_timeout);
        let _deadline_guard = DeadlineGuard(interrupt);

        let call_res: Result<Value, CaughtError> = func.call(args).catch(&ctx);

        match call_res {
            Ok(val) => {
                if interrupt.is_panicked() {
                    return Some(FaultReason::RuntimePanicked(interrupt.take_panic_message()));
                }
                if let Some(fault) = drain_callback_jobs(&ctx, interrupt, limits, outbound_tx, extension_id, phase) {
                    Some(fault)
                } else if let Some(promise) = val.as_promise() {
                    handle_callback_promise(&ctx, interrupt, limits, outbound_tx, extension_id, phase, promise)
                } else {
                    None
                }
            }
            Err(caught) => handle_callback_error(interrupt, limits, outbound_tx, extension_id, phase, caught),
        }
    });
    // Not in the time of the script.
    bridge.borrow_mut().save_storage(phase);
    fault
}

fn drain_jobs_or_fault(
    ctx: &Ctx<'_>,
    interrupt: &InterruptState,
    limits: &RuntimeLimits,
    phase: &str,
    fatal_on_error: bool,
) -> Result<(), FaultReason> {
    loop {
        if interrupt.is_cancelled() || interrupt.is_shutdown_requested() {
            return Err(FaultReason::LoadFailed("cancelled".to_owned()));
        }
        if interrupt.is_panicked() {
            return Err(FaultReason::RuntimePanicked(interrupt.take_panic_message()));
        }
        if interrupt.is_flooded() {
            return Err(FaultReason::MessageFlood { limit: limits.max_messages_per_callback });
        }
        if interrupt.is_timed_out() {
            return Err(FaultReason::Timeout {
                phase: phase.to_owned(),
                limit_ms: limits.callback_timeout.as_millis() as u64,
            });
        }
        match ctx.drain_jobs() {
            Ok(()) => {
                if interrupt.is_panicked() {
                    return Err(FaultReason::RuntimePanicked(interrupt.take_panic_message()));
                }
                return Ok(());
            }
            Err(job_err) => {
                let msg = format_job_error(ctx, &job_err);
                if interrupt.is_panicked() {
                    return Err(FaultReason::RuntimePanicked(interrupt.take_panic_message()));
                }
                if interrupt.is_flooded() {
                    return Err(FaultReason::MessageFlood { limit: limits.max_messages_per_callback });
                }
                if interrupt.is_timed_out() {
                    return Err(FaultReason::Timeout {
                        phase: phase.to_owned(),
                        limit_ms: limits.callback_timeout.as_millis() as u64,
                    });
                }
                if is_oom_error(&msg) {
                    return Err(FaultReason::MemoryLimitExceeded { phase: phase.to_owned() });
                }
                if fatal_on_error {
                    return Err(FaultReason::LoadFailed(msg));
                }
            }
        }
    }
}

fn drain_callback_jobs(
    ctx: &Ctx<'_>,
    interrupt: &InterruptState,
    limits: &RuntimeLimits,
    outbound_tx: &Outbox,
    extension_id: &str,
    phase: &str,
) -> Option<FaultReason> {
    let mut non_fatal_errors = 0usize;
    loop {
        if interrupt.is_cancelled() || interrupt.is_shutdown_requested() {
            return None;
        }
        if interrupt.is_panicked() {
            return Some(FaultReason::RuntimePanicked(interrupt.take_panic_message()));
        }
        if interrupt.is_flooded() {
            return Some(FaultReason::MessageFlood { limit: limits.max_messages_per_callback });
        }
        if interrupt.is_timed_out() {
            return Some(FaultReason::Timeout {
                phase: phase.to_owned(),
                limit_ms: limits.callback_timeout.as_millis() as u64,
            });
        }
        match ctx.drain_jobs() {
            Ok(()) => {
                if interrupt.is_panicked() {
                    return Some(FaultReason::RuntimePanicked(interrupt.take_panic_message()));
                }
                return None;
            }
            Err(job_err) => {
                let msg = format_job_error(ctx, &job_err);
                if interrupt.is_cancelled() || interrupt.is_shutdown_requested() {
                    return None;
                }
                if interrupt.is_panicked() {
                    return Some(FaultReason::RuntimePanicked(interrupt.take_panic_message()));
                }
                if interrupt.is_flooded() {
                    return Some(FaultReason::MessageFlood { limit: limits.max_messages_per_callback });
                }
                if interrupt.is_timed_out() {
                    return Some(FaultReason::Timeout {
                        phase: phase.to_owned(),
                        limit_ms: limits.callback_timeout.as_millis() as u64,
                    });
                }
                if is_oom_error(&msg) {
                    return Some(FaultReason::MemoryLimitExceeded { phase: phase.to_owned() });
                }
                non_fatal_errors += 1;
                if non_fatal_errors <= MAX_CALLBACK_JOB_ERRORS {
                    let _ = outbound_tx.try_send(HostEvent::RuntimeError {
                        extension_id: extension_id.to_owned(),
                        phase: phase.to_owned(),
                        message: msg,
                    });
                } else {
                    return Some(FaultReason::MessageFlood { limit: MAX_CALLBACK_JOB_ERRORS });
                }
            }
        }
    }
}

fn check_promise_rejected(
    ctx: &Ctx<'_>,
    interrupt: &InterruptState,
    limits: &RuntimeLimits,
    promise: &Promise<'_>,
    phase: &str,
    fatal_on_error: bool,
) -> Result<(), FaultReason> {
    if let Some(Err(err)) = promise.result::<Value>() {
        let caught = CaughtError::from_error(ctx, err);
        if fatal_on_error {
            return Err(classify_load_error(interrupt, limits, phase, caught, false));
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn handle_callback_promise(
    ctx: &Ctx<'_>,
    interrupt: &InterruptState,
    limits: &RuntimeLimits,
    outbound_tx: &Outbox,
    extension_id: &str,
    phase: &str,
    promise: &Promise<'_>,
) -> Option<FaultReason> {
    // Pending promises that never resolve return `None` here and NEVER block the worker.
    if let Some(Err(err)) = promise.result::<Value>() {
        let caught = CaughtError::from_error(ctx, err);
        return handle_callback_error(interrupt, limits, outbound_tx, extension_id, phase, caught);
    }
    None
}

fn handle_callback_error(
    interrupt: &InterruptState,
    limits: &RuntimeLimits,
    outbound_tx: &Outbox,
    extension_id: &str,
    phase: &str,
    caught: CaughtError<'_>,
) -> Option<FaultReason> {
    if interrupt.is_cancelled() || interrupt.is_shutdown_requested() {
        return None;
    }
    if interrupt.is_panicked() {
        return Some(FaultReason::RuntimePanicked(interrupt.take_panic_message()));
    }
    if interrupt.is_flooded() {
        return Some(FaultReason::MessageFlood { limit: limits.max_messages_per_callback });
    }
    if interrupt.is_timed_out() {
        return Some(FaultReason::Timeout {
            phase: phase.to_owned(),
            limit_ms: limits.callback_timeout.as_millis() as u64,
        });
    }
    let (msg, is_oom) = format_caught_error(caught);
    // Re-check after formatting: reading `name`/`message` on a thrown Error can trigger a looping getter.
    if interrupt.is_cancelled() || interrupt.is_shutdown_requested() {
        return None;
    }
    if interrupt.is_panicked() {
        return Some(FaultReason::RuntimePanicked(interrupt.take_panic_message()));
    }
    if interrupt.is_flooded() {
        return Some(FaultReason::MessageFlood { limit: limits.max_messages_per_callback });
    }
    if interrupt.is_timed_out() {
        return Some(FaultReason::Timeout {
            phase: phase.to_owned(),
            limit_ms: limits.callback_timeout.as_millis() as u64,
        });
    }
    if is_oom || is_oom_error(&msg) {
        return Some(FaultReason::MemoryLimitExceeded { phase: phase.to_owned() });
    }
    let _ = outbound_tx.try_send(HostEvent::RuntimeError {
        extension_id: extension_id.to_owned(),
        phase: phase.to_owned(),
        message: msg,
    });
    None
}

fn classify_load_error(
    interrupt: &InterruptState,
    limits: &RuntimeLimits,
    phase: &str,
    caught: CaughtError<'_>,
    is_parse_stage: bool,
) -> FaultReason {
    if interrupt.is_panicked() {
        return FaultReason::RuntimePanicked(interrupt.take_panic_message());
    }
    if interrupt.is_flooded() {
        return FaultReason::MessageFlood { limit: limits.max_messages_per_callback };
    }
    if interrupt.is_timed_out() {
        return FaultReason::Timeout { phase: phase.to_owned(), limit_ms: limits.callback_timeout.as_millis() as u64 };
    }
    let (msg, is_oom) = format_caught_error(caught);
    // Re-check after formatting: a malicious thrown Error may define a looping `name` or `message` getter.
    if interrupt.is_panicked() {
        return FaultReason::RuntimePanicked(interrupt.take_panic_message());
    }
    if interrupt.is_flooded() {
        return FaultReason::MessageFlood { limit: limits.max_messages_per_callback };
    }
    if interrupt.is_timed_out() {
        return FaultReason::Timeout { phase: phase.to_owned(), limit_ms: limits.callback_timeout.as_millis() as u64 };
    }
    if is_oom || is_oom_error(&msg) {
        return FaultReason::MemoryLimitExceeded { phase: phase.to_owned() };
    }
    if is_parse_stage || msg.contains("SyntaxError") {
        return FaultReason::SyntaxError(msg);
    }
    FaultReason::LoadFailed(msg)
}

fn js_string_truncated(s: &JsString<'_>, max_bytes: usize) -> Option<String> {
    let cstr = s.clone().to_cstring().ok()?;
    let bytes = cstr.as_bytes();
    let slice = if bytes.len() <= max_bytes {
        bytes
    } else {
        let mut end = max_bytes;
        while end > 0 && (bytes[end] & 0xC0) == 0x80 {
            end -= 1;
        }
        &bytes[..end]
    };
    Some(String::from_utf8_lossy(slice).into_owned())
}

fn truncate_str(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s.to_owned();
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_owned()
}

fn format_caught_error(caught: CaughtError<'_>) -> (String, bool) {
    match caught {
        CaughtError::Exception(ex) => {
            let msg = ex
                .as_object()
                .get::<_, Value>("message")
                .ok()
                .and_then(|v| v.as_string().and_then(|s| js_string_truncated(s, MAX_ERROR_MESSAGE_BYTES)))
                .unwrap_or_else(|| "uncaught JS exception".to_owned());
            let name = ex
                .as_object()
                .get::<_, Value>("name")
                .ok()
                .and_then(|v| v.as_string().and_then(|s| js_string_truncated(s, 64)))
                .unwrap_or_else(|| "Error".to_owned());
            let formatted = if msg.starts_with(&name) {
                msg
            } else {
                truncate_str(&format!("{name}: {msg}"), MAX_ERROR_MESSAGE_BYTES)
            };
            (formatted, false)
        }
        CaughtError::Value(val) => {
            if val.is_null() {
                // QuickJS returns null exception when OOM prevented allocating an Error object.
                ("out of memory".to_owned(), true)
            } else if let Some(s) = val.as_string().and_then(|s| js_string_truncated(s, MAX_ERROR_MESSAGE_BYTES)) {
                (s, false)
            } else {
                (truncate_str(&format!("{val:?}"), MAX_ERROR_MESSAGE_BYTES), false)
            }
        }
        CaughtError::Error(rquickjs::Error::Allocation) => ("out of memory".to_owned(), true),
        CaughtError::Error(err) => (truncate_str(&err.to_string(), MAX_ERROR_MESSAGE_BYTES), false),
    }
}

fn format_job_error(ctx: &Ctx<'_>, job_err: &rquickjs::JobError) -> String {
    match job_err.into_value(ctx) {
        Ok(val) => {
            if val.is_null() {
                "out of memory".to_owned()
            } else if let Some(ex) = val.as_exception() {
                ex.as_object()
                    .get::<_, Value>("message")
                    .ok()
                    .and_then(|v| v.as_string().and_then(|s| js_string_truncated(s, MAX_ERROR_MESSAGE_BYTES)))
                    .unwrap_or_else(|| "job exception".to_owned())
            } else if let Some(s) = val.as_string().and_then(|s| js_string_truncated(s, MAX_ERROR_MESSAGE_BYTES)) {
                s
            } else {
                truncate_str(&format!("{val:?}"), MAX_ERROR_MESSAGE_BYTES)
            }
        }
        Err(e) => truncate_str(&e.to_string(), MAX_ERROR_MESSAGE_BYTES),
    }
}

fn is_oom_error(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.contains("out of memory") || lower.contains("allocation failed")
}

fn max_bridge_payload_bytes(op: &str, limits: &RuntimeLimits) -> usize {
    match op {
        "permissions.has"
        | "commands.unregister"
        | "menus.unregister"
        | "pages.unregister"
        | "themes.unregister"
        | "events.subscribe"
        | "playback.getTrack"
        | "playback.getState"
        | "playback.getQueue"
        | "storage.keys"
        | "storage.clear"
        | "storage.get"
        | "storage.remove" => 1_024,
        "commands.register" | "menus.register" | "pages.register" | "playback.control" => 4_096,
        "toasts.show" | "log" => 8_192,
        "themes.register" => 32_768,
        "pages.submitRender" => limits.ui_tree.max_total_text_bytes.saturating_mul(2).max(128 * 1024),
        "storage.set" => limits.storage.max_bytes.saturating_add(1_024),
        "net.fetch" => limits.max_request_body_bytes.saturating_add(16 * 1024),
        _ => 1_024,
    }
}

fn install_bootstrap<'js>(
    ctx: &Ctx<'js>,
    bridge: Rc<RefCell<BridgeState>>,
    extension_id: &str,
) -> Result<Object<'js>, String> {
    let bridge_fn = Function::new(
        ctx.clone(),
        move |ctx: Ctx<'_>, op: JsString<'_>, payload: JsString<'_>| -> rquickjs::Result<String> {
            // Inspect string lengths inside QuickJS's capped heap BEFORE copying or parsing on Rust heap.
            let op_cstr = op.to_cstring()?;
            if op_cstr.len() > 64 {
                return Err(Exception::throw_message(&ctx, "bridge operation name too long"));
            }
            let op_utf8 = op_cstr
                .validate()
                .map_err(|_| Exception::throw_message(&ctx, "bridge operation name is not valid UTF-8"))?;
            let op_str = op_utf8.as_str();

            let payload_cstr = payload.to_cstring()?;
            let max_bytes = {
                let st = bridge.borrow();
                max_bridge_payload_bytes(op_str, &st.limits)
            };
            if payload_cstr.len() > max_bytes {
                return Err(Exception::throw_message(
                    &ctx,
                    &format!("payload for '{op_str}' exceeds {max_bytes}-byte limit"),
                ));
            }
            let payload_utf8 = payload_cstr
                .validate()
                .map_err(|_| Exception::throw_message(&ctx, "bridge payload is not valid UTF-8"))?;
            let payload_str = payload_utf8.as_str();

            // Catch any host-side panic (e.g. from a custom HttpFetcher) before it crosses C FFI,
            // and arm the interrupt handler so JS `try/catch` cannot swallow it.
            let call_result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                bridge.borrow_mut().handle_call(op_str, payload_str)
            }));

            match call_result {
                Ok(Ok(out)) => Ok(out),
                Ok(Err(msg)) => Err(Exception::throw_message(&ctx, &msg)),
                Err(panic_payload) => {
                    let msg = if let Some(s) = panic_payload.downcast_ref::<&str>() {
                        (*s).to_owned()
                    } else if let Some(s) = panic_payload.downcast_ref::<String>() {
                        s.clone()
                    } else {
                        "host callback panicked".to_owned()
                    };
                    bridge.borrow().interrupt.mark_panicked(msg.clone());
                    Err(Exception::throw_message(&ctx, &msg))
                }
            }
        },
    )
    .map_err(|e| e.to_string())?;

    let factory: Function<'js> = ctx.eval(JS_BOOTSTRAP).catch(ctx).map_err(|e| format_caught_error(e).0)?;

    let dispatch: Object<'js> = factory
        .call((bridge_fn, CURRENT_API_VERSION, extension_id))
        .catch(ctx)
        .map_err(|e| format_caught_error(e).0)?;

    Ok(dispatch)
}

/// Frozen JavaScript facade for gravify Extension API v1.
///
/// All built-in primordials used by the facade and host dispatcher are captured before any
/// extension code runs, so prototype pollution cannot break or hijack host dispatch.
/// Every capability check is still enforced on the Rust side in `BridgeState`.
const JS_BOOTSTRAP: &str = r#"(function(bridge, apiVersion, extensionId) {
  "use strict";

  const fnCall = Function.prototype.call;
  const jsonStringify = JSON.stringify;
  const jsonParse = JSON.parse;
  const objectFreeze = Object.freeze;
  const objectDefineProperty = Object.defineProperty;
  const origMapGet = Map.prototype.get;
  const origMapSet = Map.prototype.set;
  const origMapDelete = Map.prototype.delete;
  const origSetAdd = Set.prototype.add;
  const origSetDelete = Set.prototype.delete;
  const origSetForEach = Set.prototype.forEach;
  const origPromiseResolve = Promise.resolve.bind(Promise);
  const origStringSlice = String.prototype.slice;
  const origArrayJoin = Array.prototype.join;
  const OrigSet = Set;
  const OrigString = String;
  const OrigNumber = Number;
  const OrigBoolean = Boolean;
  const OrigTypeError = TypeError;
  const mathMax = Math.max;
  const mathFloor = Math.floor;

  const mapGet = (m, k) => fnCall.call(origMapGet, m, k);
  const mapSet = (m, k, v) => fnCall.call(origMapSet, m, k, v);
  const mapDelete = (m, k) => fnCall.call(origMapDelete, m, k);
  const setAdd = (s, v) => fnCall.call(origSetAdd, s, v);
  const setDelete = (s, v) => fnCall.call(origSetDelete, s, v);
  const setForEach = (s, cb) => fnCall.call(origSetForEach, s, cb);
  const strSlice = (s, a, b) => fnCall.call(origStringSlice, s, a, b);
  const arrJoin = (a, sep) => fnCall.call(origArrayJoin, a, sep);

  const commandHandlers = new Map();
  const menuHandlers = new Map();
  const pageHandlers = new Map();
  const eventListeners = new Map();

  function call(op, payload) {
    const raw = bridge(op, jsonStringify(payload === undefined ? {} : payload));
    return raw ? jsonParse(raw) : undefined;
  }

  function truncateLog(text) {
    const s = OrigString(text);
    return s.length > 2048 ? strSlice(s, 0, 2048) : s;
  }

  function formatLogArgs(args) {
    const parts = [];
    for (let i = 0; i < args.length; i++) {
      const a = args[i];
      if (typeof a === "string") {
        parts[parts.length] = a;
      } else {
        try {
          parts[parts.length] = jsonStringify(a);
        } catch (_) {
          parts[parts.length] = OrigString(a);
        }
      }
    }
    return truncateLog(arrJoin(parts, " "));
  }

  const gravify = objectFreeze({
    apiVersion,
    extensionId,

    hasPermission(permission) {
      return OrigBoolean(call("permissions.has", { permission: OrigString(permission) }));
    },

    commands: objectFreeze({
      register(def) {
        if (!def || typeof def !== "object") {
          throw new OrigTypeError("commands.register requires an object");
        }
        if (typeof def.run !== "function") {
          throw new OrigTypeError("commands.register requires a 'run' function");
        }
        const id = OrigString(def.id ?? "");
        const title = OrigString(def.title ?? "");
        const shortcut = def.shortcut !== undefined && def.shortcut !== null ? OrigString(def.shortcut) : null;
        call("commands.register", { id, title, shortcut, button: def.button ?? null });
        mapSet(commandHandlers, id, def.run);
        return objectFreeze({
          dispose() {
            mapDelete(commandHandlers, id);
            call("commands.unregister", { id });
          },
        });
      },
      unregister(id) {
        const key = OrigString(id ?? "");
        mapDelete(commandHandlers, key);
        call("commands.unregister", { id: key });
      },
    }),

    menus: objectFreeze({
      register(def) {
        if (!def || typeof def !== "object") {
          throw new OrigTypeError("menus.register requires an object");
        }
        if (typeof def.run !== "function") {
          throw new OrigTypeError("menus.register requires a 'run' function");
        }
        const id = OrigString(def.id ?? "");
        const target = OrigString(def.target ?? "");
        const label = OrigString(def.label ?? "");
        call("menus.register", { id, target, label, when: def.when ?? null });
        mapSet(menuHandlers, id, def.run);
        return objectFreeze({
          dispose() {
            mapDelete(menuHandlers, id);
            call("menus.unregister", { id });
          },
        });
      },
      unregister(id) {
        const key = OrigString(id ?? "");
        mapDelete(menuHandlers, key);
        call("menus.unregister", { id: key });
      },
    }),

    pages: objectFreeze({
      register(def) {
        if (!def || typeof def !== "object") {
          throw new OrigTypeError("pages.register requires an object");
        }
        if (typeof def.render !== "function") {
          throw new OrigTypeError("pages.register requires a 'render' function");
        }
        const id = OrigString(def.id ?? "");
        const title = OrigString(def.title ?? "");
        const icon = def.icon !== undefined && def.icon !== null ? OrigString(def.icon) : null;
        call("pages.register", { id, title, icon });
        mapSet(pageHandlers, id, {
          render: def.render,
          onAction: typeof def.onAction === "function" ? def.onAction : null,
        });
        return objectFreeze({
          dispose() {
            mapDelete(pageHandlers, id);
            call("pages.unregister", { id });
          },
        });
      },
      unregister(id) {
        const key = OrigString(id ?? "");
        mapDelete(pageHandlers, key);
        call("pages.unregister", { id: key });
      },
      setContent(pageId, root) {
        call("pages.submitRender", { pageId: OrigString(pageId ?? ""), root });
      },
    }),

    themes: objectFreeze({
      register(def) {
        if (!def || typeof def !== "object") {
          throw new OrigTypeError("themes.register requires an object");
        }
        const id = OrigString(def.id ?? "");
        const name = OrigString(def.name ?? "");
        const tokens = def.tokens && typeof def.tokens === "object" ? def.tokens : {};
        call("themes.register", { id, name, tokens });
        return objectFreeze({
          dispose() {
            call("themes.unregister", { id });
          },
        });
      },
      unregister(id) {
        call("themes.unregister", { id: OrigString(id ?? "") });
      },
    }),

    events: objectFreeze({
      on(eventName, handler) {
        if (typeof handler !== "function") {
          throw new OrigTypeError("events.on requires a handler function");
        }
        const name = OrigString(eventName ?? "");
        call("events.subscribe", { event: name });
        let set = mapGet(eventListeners, name);
        if (!set) {
          set = new OrigSet();
          mapSet(eventListeners, name, set);
        }
        setAdd(set, handler);
        return function unsubscribe() {
          const current = mapGet(eventListeners, name);
          if (current) setDelete(current, handler);
        };
      },
      off(eventName, handler) {
        const name = OrigString(eventName ?? "");
        call("events.subscribe", { event: name });
        const set = mapGet(eventListeners, name);
        if (set) setDelete(set, handler);
      },
    }),

    playback: objectFreeze({
      getTrack() { return call("playback.getTrack"); },
      getState() { return call("playback.getState"); },
      getQueue() { return call("playback.getQueue"); },
      play() { call("playback.control", { action: "play" }); },
      pause() { call("playback.control", { action: "pause" }); },
      togglePlay() { call("playback.control", { action: "togglePlay" }); },
      next() { call("playback.control", { action: "next" }); },
      previous() { call("playback.control", { action: "previous" }); },
      seek(positionMs) { call("playback.control", { action: "seek", positionMs: mathMax(0, mathFloor(OrigNumber(positionMs))) }); },
      setVolume(volume) { call("playback.control", { action: "setVolume", volume: OrigNumber(volume) }); },
      setShuffle(enabled) { call("playback.control", { action: "setShuffle", enabled: OrigBoolean(enabled) }); },
      setRepeat(mode) { call("playback.control", { action: "setRepeat", mode: OrigString(mode) }); },
      addToQueue(uri) { call("playback.control", { action: "addToQueue", uri: OrigString(uri) }); },
    }),

    storage: objectFreeze({
      get(key) {
        const res = call("storage.get", { key: OrigString(key) });
        return res && res.found ? res.value : undefined;
      },
      set(key, value) {
        call("storage.set", { key: OrigString(key), value: value === undefined ? null : value });
      },
      remove(key) {
        return OrigBoolean(call("storage.remove", { key: OrigString(key) }));
      },
      keys() {
        return call("storage.keys");
      },
      clear() {
        call("storage.clear");
      },
    }),

    toasts: objectFreeze({
      show(input) {
        if (typeof input === "string") {
          call("toasts.show", { message: input });
        } else if (input && typeof input === "object") {
          call("toasts.show", {
            message: OrigString(input.message ?? ""),
            level: input.level !== undefined ? OrigString(input.level) : "info",
            durationMs: input.durationMs !== undefined ? OrigNumber(input.durationMs) : undefined,
          });
        } else {
          throw new OrigTypeError("toasts.show requires a string or ToastOptions object");
        }
      },
    }),

    net: objectFreeze({
      fetch(url, options) {
        const opts = options && typeof options === "object" ? options : {};
        const payload = {
          url: OrigString(url),
          method: opts.method !== undefined ? OrigString(opts.method) : "GET",
          headers: opts.headers && typeof opts.headers === "object" ? opts.headers : {},
          body: opts.body !== undefined && opts.body !== null ? OrigString(opts.body) : null,
        };
        const parsed = call("net.fetch", payload);
        const headers = objectFreeze(parsed.headers || {});
        const bodyText = OrigString(parsed.bodyText ?? "");
        const status = OrigNumber(parsed.status);
        const response = objectFreeze({
          status,
          ok: status >= 200 && status < 300,
          headers,
          text() { return bodyText; },
          json() { return jsonParse(bodyText); },
        });
        return origPromiseResolve(response);
      },
    }),

    log: objectFreeze({
      debug(message) { call("log", { level: "debug", message: truncateLog(message) }); },
      info(message) { call("log", { level: "info", message: truncateLog(message) }); },
      warn(message) { call("log", { level: "warn", message: truncateLog(message) }); },
      error(message) { call("log", { level: "error", message: truncateLog(message) }); },
    }),
  });

  objectDefineProperty(globalThis, "gravify", {
    value: gravify,
    writable: false,
    enumerable: true,
    configurable: false,
  });

  objectDefineProperty(globalThis, "console", {
    value: objectFreeze({
      debug(...args) { call("log", { level: "debug", message: formatLogArgs(args) }); },
      log(...args) { call("log", { level: "info", message: formatLogArgs(args) }); },
      info(...args) { call("log", { level: "info", message: formatLogArgs(args) }); },
      warn(...args) { call("log", { level: "warn", message: formatLogArgs(args) }); },
      error(...args) { call("log", { level: "error", message: formatLogArgs(args) }); },
    }),
    writable: false,
    enumerable: true,
    configurable: false,
  });

  return objectFreeze({
    invokeCommand(id) {
      const fn = mapGet(commandHandlers, id);
      if (fn) return fn();
    },
    invokeMenu(id, ctxJson) {
      const fn = mapGet(menuHandlers, id);
      if (fn) return fn(jsonParse(ctxJson));
    },
    renderPage(id) {
      const entry = mapGet(pageHandlers, id);
      if (!entry) return;
      const root = entry.render();
      if (root !== undefined && root !== null) {
        call("pages.submitRender", { pageId: id, root });
      }
    },
    pageAction(id, actionJson) {
      const entry = mapGet(pageHandlers, id);
      if (!entry) return;
      const action = jsonParse(actionJson);
      if (entry.onAction) {
        const res = entry.onAction(action);
        if (res && typeof res.then === "function") {
          return res.then((resolved) => {
            if (resolved !== undefined && resolved !== null) {
              call("pages.submitRender", { pageId: id, root: resolved });
            }
          });
        }
        if (res !== undefined && res !== null) {
          call("pages.submitRender", { pageId: id, root: res });
        }
      }
    },
    emitEvent(eventName, payloadJson) {
      const set = mapGet(eventListeners, eventName);
      if (!set) return;
      const snapshot = [];
      setForEach(set, (fn) => {
        snapshot[snapshot.length] = fn;
      });
      if (snapshot.length === 0) return;
      const payload = jsonParse(payloadJson);
      for (let i = 0; i < snapshot.length; i++) {
        snapshot[i](payload);
      }
    },
  });
})"#;
