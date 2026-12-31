//! Lazy, non-blocking extension host managing per-extension QuickJS runtimes,
//! enable/disable lifecycle, hot reload, and automatic state cleanup.

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::TryRecvError;
use std::sync::Arc;
use std::time::Duration;

use thiserror::Error;

use crate::manifest::{load_extension_dir, ExtensionManifest, ManifestError, ManifestLimits};
use crate::net::{DisabledFetcher, DnsResolver, HttpFetcher, SafeFetcher, SystemDnsResolver};
use crate::permissions::{Permission, PermissionSet};
use crate::signal::Signal;
use crate::types::{
    AppEvent, CommandSpec, ExtensionStatus, FaultReason, HostEvent, MenuContext, MenuItemSpec,
    MenuTarget, PageAction, PageSpec, ThemeSpec,
};
use crate::watcher::{ExtensionWatcher, WatchError, DEFAULT_DEBOUNCE};
use crate::worker::{
    spawn_worker, RetiringWorker, RuntimeLimits, WorkerCommand, WorkerHandle, WorkerLifecycle,
};

/// Configuration for [`ExtensionHost`].
#[derive(Clone)]
pub struct HostConfig {
    /// Directory where per-extension `storage.local` data is saved (`<storage_root>/<id>/store.json`).
    pub storage_root: PathBuf,
    /// Manifest and entry file size/format limits.
    pub manifest_limits: ManifestLimits,
    /// Per-extension JS runtime resource limits.
    pub runtime_limits: RuntimeLimits,
    /// Debounce duration for file-watcher hot reloads.
    pub watch_debounce: Duration,
    /// Optional application-provided HTTPS fetcher for `net.fetch:<host>`.
    pub fetcher: Arc<dyn HttpFetcher>,
    /// DNS resolver used by [`SafeFetcher`] to resolve and pin addresses once per hop.
    pub dns_resolver: Arc<dyn DnsResolver>,
    /// Raised when [`ExtensionHost::drain_events`] or [`ExtensionHost::poll_hot_reloads`] has something to do.
    pub signal: Arc<Signal>,
}

impl HostConfig {
    /// Creates a default configuration rooted at `storage_root` with network fetching disabled.
    pub fn new(storage_root: impl Into<PathBuf>) -> Self {
        Self {
            storage_root: storage_root.into(),
            manifest_limits: ManifestLimits::default(),
            runtime_limits: RuntimeLimits::default(),
            watch_debounce: DEFAULT_DEBOUNCE,
            fetcher: Arc::new(DisabledFetcher),
            dns_resolver: Arc::new(SystemDnsResolver),
            signal: Arc::default(),
        }
    }

    /// Installs an application-provided [`HttpFetcher`].
    pub fn with_fetcher(mut self, fetcher: Arc<dyn HttpFetcher>) -> Self {
        self.fetcher = fetcher;
        self
    }

    /// Overrides the [`DnsResolver`] used for DNS pinning (useful for offline tests).
    pub fn with_dns_resolver(mut self, resolver: Arc<dyn DnsResolver>) -> Self {
        self.dns_resolver = resolver;
        self
    }

    /// Lets one thread sleep on several hosts.
    pub fn with_signal(mut self, signal: Arc<Signal>) -> Self {
        self.signal = signal;
        self
    }

    /// Overrides the runtime limits.
    pub fn with_runtime_limits(mut self, limits: RuntimeLimits) -> Self {
        self.runtime_limits = limits;
        self
    }

    /// Overrides the manifest limits.
    pub fn with_manifest_limits(mut self, limits: ManifestLimits) -> Self {
        self.manifest_limits = limits;
        self
    }

    /// Overrides the hot-reload file-watcher debounce window.
    pub fn with_watch_debounce(mut self, debounce: Duration) -> Self {
        self.watch_debounce = debounce;
        self
    }
}

/// Errors returned by [`ExtensionHost`] management operations.
#[derive(Debug, Error)]
pub enum HostError {
    #[error("manifest error: {0}")]
    Manifest(#[from] ManifestError),

    #[error("extension '{0}' is already registered")]
    AlreadyRegistered(String),

    #[error("extension '{0}' is not registered")]
    NotFound(String),

    #[error("failed to start extension worker thread: {0}")]
    SpawnFailed(#[from] std::io::Error),

    #[error("watcher error: {0}")]
    Watch(#[from] WatchError),

    #[error("extension '{expected}' manifest id changed unexpectedly to '{actual}'")]
    ExtensionIdMismatch { expected: String, actual: String },

    #[error(
        "extension '{id}' requested additional unapproved permissions ({}) and requires user approval",
        added.join(", ")
    )]
    PermissionsEscalated { id: String, added: Vec<String> },
}

/// Snapshot of registered UI/theme contributions across all running extensions.
#[derive(Debug, Clone, Default)]
pub struct ExtensionRegistry {
    commands: BTreeMap<(String, String), CommandSpec>,
    menus: BTreeMap<(String, String), MenuItemSpec>,
    pages: BTreeMap<(String, String), PageSpec>,
    themes: BTreeMap<(String, String), ThemeSpec>,
}

impl ExtensionRegistry {
    pub fn commands(&self) -> impl Iterator<Item = (&str, &CommandSpec)> {
        self.commands
            .iter()
            .map(|((ext_id, _), spec)| (ext_id.as_str(), spec))
    }

    pub fn menu_items(&self) -> impl Iterator<Item = (&str, &MenuItemSpec)> {
        self.menus
            .iter()
            .map(|((ext_id, _), spec)| (ext_id.as_str(), spec))
    }

    pub fn pages(&self) -> impl Iterator<Item = (&str, &PageSpec)> {
        self.pages
            .iter()
            .map(|((ext_id, _), spec)| (ext_id.as_str(), spec))
    }

    pub fn themes(&self) -> impl Iterator<Item = (&str, &ThemeSpec)> {
        self.themes
            .iter()
            .map(|((ext_id, _), spec)| (ext_id.as_str(), spec))
    }

    pub(crate) fn clear_extension(&mut self, extension_id: &str) {
        self.commands.retain(|(ext, _), _| ext != extension_id);
        self.menus.retain(|(ext, _), _| ext != extension_id);
        self.pages.retain(|(ext, _), _| ext != extension_id);
        self.themes.retain(|(ext, _), _| ext != extension_id);
    }

    fn apply_event(&mut self, event: &HostEvent) {
        match event {
            HostEvent::CommandRegistered {
                extension_id,
                command,
            } => {
                self.commands
                    .insert((extension_id.clone(), command.id.clone()), command.clone());
            }
            HostEvent::CommandUnregistered {
                extension_id,
                command_id,
            } => {
                self.commands
                    .remove(&(extension_id.clone(), command_id.clone()));
            }
            HostEvent::MenuItemRegistered { extension_id, item } => {
                self.menus
                    .insert((extension_id.clone(), item.id.clone()), item.clone());
            }
            HostEvent::MenuItemUnregistered {
                extension_id,
                menu_id,
            } => {
                self.menus
                    .remove(&(extension_id.clone(), menu_id.clone()));
            }
            HostEvent::PageRegistered { extension_id, page } => {
                self.pages
                    .insert((extension_id.clone(), page.id.clone()), page.clone());
            }
            HostEvent::PageUnregistered {
                extension_id,
                page_id,
            } => {
                self.pages
                    .remove(&(extension_id.clone(), page_id.clone()));
            }
            HostEvent::ThemeRegistered {
                extension_id,
                theme,
            } => {
                self.themes
                    .insert((extension_id.clone(), theme.id.clone()), theme.clone());
            }
            HostEvent::ThemeUnregistered {
                extension_id,
                theme_id,
            } => {
                self.themes
                    .remove(&(extension_id.clone(), theme_id.clone()));
            }
            HostEvent::ExtensionStateCleared { extension_id } => {
                self.clear_extension(extension_id);
            }
            _ => {}
        }
    }
}

struct ManagedExtension {
    dir: PathBuf,
    manifest: ExtensionManifest,
    approved_permissions: PermissionSet,
    status: ExtensionStatus,
    enabled: bool,
    watched: bool,
    worker: Option<WorkerHandle>,
    ready_emitted: bool,
    is_reload: bool,
}

/// Lazy, non-blocking host for gravify JavaScript extensions.
///
/// Constructing an [`ExtensionHost`] allocates zero QuickJS runtimes and spawns zero threads.
/// Threads and runtimes are created on demand only when an extension is enabled.
pub struct ExtensionHost {
    config: HostConfig,
    extensions: BTreeMap<String, ManagedExtension>,
    registry: ExtensionRegistry,
    watcher: ExtensionWatcher,
    pending_events: VecDeque<HostEvent>,
    retiring_workers: Vec<RetiringWorker>,
}

impl ExtensionHost {
    /// Creates an empty host with zero worker threads, zero QuickJS runtimes, and no file watcher.
    pub fn new(config: HostConfig) -> Self {
        let watcher = ExtensionWatcher::new(config.watch_debounce).with_signal(Arc::clone(&config.signal));
        Self {
            config,
            extensions: BTreeMap::new(),
            registry: ExtensionRegistry::default(),
            watcher,
            pending_events: VecDeque::new(),
            retiring_workers: Vec::new(),
        }
    }

    /// Number of currently live QuickJS worker runtimes (0 when no extensions are enabled).
    pub fn active_runtime_count(&self) -> usize {
        self.extensions
            .values()
            .filter(|ext| ext.worker.is_some())
            .count()
    }

    /// Returns `true` if the hot-reload file watcher is active.
    pub fn is_watcher_active(&self) -> bool {
        self.watcher.is_active()
    }

    /// Returns the current registry of all registered commands, menu items, pages, and themes.
    pub fn registry(&self) -> &ExtensionRegistry {
        &self.registry
    }

    /// Returns the validated manifest for `extension_id`, if registered.
    pub fn manifest(&self, extension_id: &str) -> Option<&ExtensionManifest> {
        self.extensions.get(extension_id).map(|e| &e.manifest)
    }

    /// Returns the currently user-approved permissions ceiling for `extension_id`.
    pub fn approved_permissions(&self, extension_id: &str) -> Option<&PermissionSet> {
        self.extensions
            .get(extension_id)
            .map(|e| &e.approved_permissions)
    }

    /// Updates the approved permissions ceiling for `extension_id` after explicit user consent.
    pub fn approve_permissions(
        &mut self,
        extension_id: &str,
        permissions: PermissionSet,
    ) -> Result<(), HostError> {
        let ext = self
            .extensions
            .get_mut(extension_id)
            .ok_or_else(|| HostError::NotFound(extension_id.to_owned()))?;
        ext.approved_permissions = permissions;
        Ok(())
    }

    /// Returns the lifecycle status of `extension_id`, if registered.
    pub fn status(&self, extension_id: &str) -> Option<&ExtensionStatus> {
        self.extensions.get(extension_id).map(|e| &e.status)
    }

    /// Lists all registered extension IDs.
    pub fn extension_ids(&self) -> Vec<String> {
        self.extensions.keys().cloned().collect()
    }

    /// Validates an extension folder and registers it in the disabled state (zero threads spawned).
    pub fn register_dir(&mut self, dir: &Path) -> Result<String, HostError> {
        let loaded = load_extension_dir(dir, &self.config.manifest_limits)?;
        let id = loaded.manifest.id.clone();
        if self.extensions.contains_key(&id) {
            return Err(HostError::AlreadyRegistered(id));
        }
        let approved_permissions = loaded.manifest.permissions.clone();
        self.extensions.insert(
            id.clone(),
            ManagedExtension {
                dir: loaded.root_dir,
                manifest: loaded.manifest,
                approved_permissions,
                status: ExtensionStatus::Disabled,
                enabled: false,
                watched: false,
                worker: None,
                ready_emitted: false,
                is_reload: false,
            },
        );
        Ok(id)
    }

    /// Convenience method: validates, registers, and immediately enables an extension folder.
    pub fn load_and_enable(&mut self, dir: &Path) -> Result<String, HostError> {
        let id = self.register_dir(dir)?;
        if let Err(err) = self.enable(&id) {
            self.extensions.remove(&id);
            return Err(err);
        }
        Ok(id)
    }

    /// Enables a registered extension, spinning up its isolated QuickJS runtime on a worker thread.
    pub fn enable(&mut self, extension_id: &str) -> Result<(), HostError> {
        let (dir, approved) = {
            let ext = self
                .extensions
                .get(extension_id)
                .ok_or_else(|| HostError::NotFound(extension_id.to_owned()))?;
            (ext.dir.clone(), ext.approved_permissions.clone())
        };

        let loaded = load_extension_dir(&dir, &self.config.manifest_limits)?;
        check_manifest_identity_and_permissions(extension_id, &loaded.manifest, &approved)?;

        // Stop any existing worker cleanly before starting a fresh one.
        let old_worker = self
            .extensions
            .get_mut(extension_id)
            .and_then(|ext| ext.worker.take());
        if let Some(worker) = old_worker {
            self.stop_worker_bounded(worker, true);
            self.push_event(HostEvent::ExtensionStateCleared {
                extension_id: extension_id.to_owned(),
            });
        }

        let fetcher = SafeFetcher::new(Arc::clone(&self.config.fetcher))
            .with_dns_resolver(Arc::clone(&self.config.dns_resolver))
            .with_timeout(self.config.runtime_limits.fetch_timeout)
            .with_body_limits(
                self.config.runtime_limits.max_request_body_bytes,
                self.config.runtime_limits.max_response_body_bytes,
            );
        let manifest = loaded.manifest.clone();
        let worker = spawn_worker(
            loaded,
            self.config.runtime_limits.clone(),
            self.config.storage_root.clone(),
            fetcher,
            Arc::clone(&self.config.signal),
        )?;

        let ext = self
            .extensions
            .get_mut(extension_id)
            .expect("extension checked above");
        ext.manifest = manifest;
        ext.enabled = true;
        ext.status = ExtensionStatus::Running;
        ext.worker = Some(worker);
        ext.ready_emitted = false;
        ext.is_reload = false;
        Ok(())
    }

    /// Disables a running extension, stops its worker thread, and cleans up all registered UI/theme state.
    pub fn disable(&mut self, extension_id: &str) -> Result<(), HostError> {
        let ext = self
            .extensions
            .get_mut(extension_id)
            .ok_or_else(|| HostError::NotFound(extension_id.to_owned()))?;

        ext.enabled = false;
        ext.status = ExtensionStatus::Disabled;
        let worker = ext.worker.take();
        if ext.watched {
            self.watcher.unwatch(extension_id);
            ext.watched = false;
        }
        if let Some(worker) = worker {
            self.stop_worker_bounded(worker, true);
        }

        self.push_event(HostEvent::ExtensionStateCleared {
            extension_id: extension_id.to_owned(),
        });
        self.push_event(HostEvent::ExtensionDisabled {
            id: extension_id.to_owned(),
        });
        Ok(())
    }

    /// Hot-reloads an extension from disk.
    ///
    /// If the extension is currently inside a callback (even a slow or stuck one), the old
    /// runtime is interrupted immediately, all stale registrations are cleared, and a fresh
    /// runtime is started with the updated files.
    pub fn reload(&mut self, extension_id: &str) -> Result<(), HostError> {
        let (dir, approved) = {
            let ext = self
                .extensions
                .get(extension_id)
                .ok_or_else(|| HostError::NotFound(extension_id.to_owned()))?;
            (ext.dir.clone(), ext.approved_permissions.clone())
        };

        // Interrupt and tear down the old runtime first so stale callbacks cannot race.
        let old_worker = self
            .extensions
            .get_mut(extension_id)
            .and_then(|ext| ext.worker.take());
        if let Some(worker) = old_worker {
            // Cancel immediately so a reload during an active callback never waits for timeout.
            self.stop_worker_bounded(worker, false);
        }
        self.push_event(HostEvent::ExtensionStateCleared {
            extension_id: extension_id.to_owned(),
        });

        let loaded = match load_extension_dir(&dir, &self.config.manifest_limits) {
            Ok(loaded) => loaded,
            Err(err) => {
                let reason = FaultReason::LoadFailed(err.to_string());
                if let Some(ext) = self.extensions.get_mut(extension_id) {
                    ext.status = ExtensionStatus::Faulted(reason.clone());
                }
                self.push_event(HostEvent::ExtensionFaulted {
                    id: extension_id.to_owned(),
                    reason,
                });
                return Err(HostError::Manifest(err));
            }
        };

        if let Err(err) = check_manifest_identity_and_permissions(
            extension_id,
            &loaded.manifest,
            &approved,
        ) {
            let reason = match &err {
                HostError::PermissionsEscalated { added, .. } => FaultReason::PermissionsEscalated {
                    added: added.clone(),
                },
                other => FaultReason::LoadFailed(other.to_string()),
            };
            if let Some(ext) = self.extensions.get_mut(extension_id) {
                ext.status = ExtensionStatus::Faulted(reason.clone());
            }
            self.push_event(HostEvent::ExtensionFaulted {
                id: extension_id.to_owned(),
                reason,
            });
            return Err(err);
        }

        let fetcher = SafeFetcher::new(Arc::clone(&self.config.fetcher))
            .with_dns_resolver(Arc::clone(&self.config.dns_resolver))
            .with_timeout(self.config.runtime_limits.fetch_timeout)
            .with_body_limits(
                self.config.runtime_limits.max_request_body_bytes,
                self.config.runtime_limits.max_response_body_bytes,
            );
        let manifest = loaded.manifest.clone();
        let worker = spawn_worker(
            loaded,
            self.config.runtime_limits.clone(),
            self.config.storage_root.clone(),
            fetcher,
            Arc::clone(&self.config.signal),
        )?;

        let ext = self
            .extensions
            .get_mut(extension_id)
            .expect("extension checked above");
        ext.manifest = manifest;
        ext.enabled = true;
        ext.status = ExtensionStatus::Running;
        ext.worker = Some(worker);
        ext.ready_emitted = false;
        ext.is_reload = true;
        Ok(())
    }

    /// Completely unloads and removes an extension from the host.
    pub fn unload(&mut self, extension_id: &str) -> Result<(), HostError> {
        self.disable(extension_id)?;
        self.extensions.remove(extension_id);
        Ok(())
    }

    /// Starts watching an extension's directory for hot reload (starts the OS file watcher lazily).
    pub fn watch_extension(&mut self, extension_id: &str) -> Result<(), HostError> {
        let ext = self
            .extensions
            .get_mut(extension_id)
            .ok_or_else(|| HostError::NotFound(extension_id.to_owned()))?;
        self.watcher.watch(extension_id, &ext.dir)?;
        ext.watched = true;
        Ok(())
    }

    /// Stops watching an extension's directory. Drops the OS watcher if no extensions are watched.
    pub fn unwatch_extension(&mut self, extension_id: &str) {
        self.watcher.unwatch(extension_id);
        if let Some(ext) = self.extensions.get_mut(extension_id) {
            ext.watched = false;
        }
    }

    /// Non-blocking: polls the debounced file watcher and hot-reloads any modified extensions.
    ///
    /// Returns the IDs of extensions for which reload was triggered.
    pub fn poll_hot_reloads(&mut self) -> Vec<String> {
        let ready = self.watcher.poll_ready();
        let mut reloaded = Vec::new();
        for ext_id in ready {
            let should_reload = self
                .extensions
                .get(&ext_id)
                .is_some_and(|e| e.enabled && e.watched);
            if should_reload {
                let _ = self.reload(&ext_id);
                reloaded.push(ext_id);
            }
        }
        reloaded
    }

    /// Non-blocking: broadcasts an [`AppEvent`] to every running extension with `playback.read`.
    ///
    /// Never blocks the caller even if an extension's inbox is full.
    pub fn dispatch_event(&self, event: AppEvent) {
        for ext in self.extensions.values() {
            if !ext.manifest.permissions.has(&Permission::PlaybackRead) {
                continue;
            }
            if let Some(worker) = &ext.worker {
                let _ = worker.tx.try_send(WorkerCommand::AppEvent(event.clone()));
            }
        }
    }

    /// Non-blocking: invokes a registered command on `extension_id`.
    ///
    /// Returns `true` if the message was enqueued, `false` if the extension is not running or its
    /// inbox is full.
    pub fn invoke_command(&self, extension_id: &str, command_id: impl Into<String>) -> bool {
        let Some(worker) = self
            .extensions
            .get(extension_id)
            .and_then(|e| e.worker.as_ref())
        else {
            return false;
        };
        worker
            .tx
            .try_send(WorkerCommand::InvokeCommand {
                command_id: command_id.into(),
            })
            .is_ok()
    }

    /// Non-blocking: invokes a registered context menu item on `extension_id`.
    ///
    /// For `MenuTarget::Player`, playing-track fields (`uri`, `id`, `name`) are scrubbed
    /// unless the extension holds `playback.read`.
    pub fn invoke_menu_item(
        &self,
        extension_id: &str,
        menu_id: impl Into<String>,
        mut context: MenuContext,
    ) -> bool {
        let Some(ext) = self.extensions.get(extension_id) else {
            return false;
        };
        let Some(worker) = ext.worker.as_ref() else {
            return false;
        };
        if context.target == MenuTarget::Player
            && !ext.manifest.permissions.has(&Permission::PlaybackRead)
        {
            context.uri = None;
            context.id = None;
            context.name = None;
        }
        worker
            .tx
            .try_send(WorkerCommand::InvokeMenuItem {
                menu_id: menu_id.into(),
                context,
            })
            .is_ok()
    }

    /// Non-blocking: asks `extension_id` to render its declarative page `page_id`.
    pub fn render_page(&self, extension_id: &str, page_id: impl Into<String>) -> bool {
        let Some(worker) = self
            .extensions
            .get(extension_id)
            .and_then(|e| e.worker.as_ref())
        else {
            return false;
        };
        worker
            .tx
            .try_send(WorkerCommand::RenderPage {
                page_id: page_id.into(),
            })
            .is_ok()
    }

    /// Non-blocking: dispatches a UI interaction back to `extension_id`'s page `page_id`.
    pub fn dispatch_page_action(
        &self,
        extension_id: &str,
        page_id: impl Into<String>,
        action: PageAction,
    ) -> bool {
        let Some(worker) = self
            .extensions
            .get(extension_id)
            .and_then(|e| e.worker.as_ref())
        else {
            return false;
        };
        worker
            .tx
            .try_send(WorkerCommand::PageAction {
                page_id: page_id.into(),
                action,
            })
            .is_ok()
    }

    /// Non-blocking: drains all available events from every worker and updates the host registry.
    ///
    /// Also checks for faulted workers, cleans up their registrations automatically, and reaps
    /// exited worker handles.
    pub fn drain_events(&mut self) -> Vec<HostEvent> {
        self.retiring_workers.retain_mut(|w| !w.try_reap());

        let mut out = Vec::new();
        while let Some(evt) = self.pending_events.pop_front() {
            out.push(evt);
        }

        let ids: Vec<String> = self.extensions.keys().cloned().collect();
        for id in ids {
            let mut faulted_reason: Option<FaultReason> = None;
            let mut became_ready = false;
            let mut disconnected = false;

            if let Some(ext) = self.extensions.get_mut(&id) {
                if let Some(worker) = &ext.worker {
                    // Drain normal outbound events (bounded per call so a busy worker cannot starve drain).
                    for _ in 0..1024 {
                        match worker.outbound_rx.try_recv() {
                            Ok(event) => {
                                if event_matches_extension(&event, &id) {
                                    self.registry.apply_event(&event);
                                    out.push(event);
                                }
                            }
                            Err(TryRecvError::Empty) => break,
                            Err(TryRecvError::Disconnected) => {
                                disconnected = true;
                                break;
                            }
                        }
                    }

                    // Drain out-of-band lifecycle/fault notifications.
                    while let Ok(lc) = worker.lifecycle_rx.try_recv() {
                        match lc {
                            WorkerLifecycle::Ready => {
                                if !ext.ready_emitted {
                                    ext.ready_emitted = true;
                                    became_ready = true;
                                }
                            }
                            WorkerLifecycle::Faulted(reason) => {
                                faulted_reason = Some(reason);
                            }
                        }
                    }
                }

                if became_ready {
                    let evt = if ext.is_reload {
                        HostEvent::ExtensionReloaded {
                            id: ext.manifest.id.clone(),
                            name: ext.manifest.name.clone(),
                            version: ext.manifest.version.to_string(),
                        }
                    } else {
                        HostEvent::ExtensionLoaded {
                            id: ext.manifest.id.clone(),
                            name: ext.manifest.name.clone(),
                            version: ext.manifest.version.to_string(),
                        }
                    };
                    out.push(evt);
                }

                if let Some(reason) = faulted_reason {
                    ext.status = ExtensionStatus::Faulted(reason.clone());
                    if let Some(worker) = ext.worker.take() {
                        // Drain any remaining queued messages before stopping.
                        while let Ok(event) = worker.outbound_rx.try_recv() {
                            if event_matches_extension(&event, &id) {
                                self.registry.apply_event(&event);
                                out.push(event);
                            }
                        }
                        if let Some(retiring) = worker.stop_bounded(false, Duration::from_millis(50))
                        {
                            self.retiring_workers.push(retiring);
                        }
                    }
                    let cleared = HostEvent::ExtensionStateCleared {
                        extension_id: id.clone(),
                    };
                    self.registry.apply_event(&cleared);
                    out.push(cleared);
                    out.push(HostEvent::ExtensionFaulted { id, reason });
                } else if disconnected {
                    if let Some(worker) = ext.worker.take() {
                        if let Some(retiring) = worker.stop_bounded(false, Duration::from_millis(50))
                        {
                            self.retiring_workers.push(retiring);
                        }
                    }
                    if ext.status == ExtensionStatus::Running {
                        let reason =
                            FaultReason::RuntimePanicked("worker exited unexpectedly".to_owned());
                        ext.status = ExtensionStatus::Faulted(reason.clone());
                        let cleared = HostEvent::ExtensionStateCleared {
                            extension_id: id.clone(),
                        };
                        self.registry.apply_event(&cleared);
                        out.push(cleared);
                        out.push(HostEvent::ExtensionFaulted { id, reason });
                    }
                }
            }
        }

        out
    }

    fn stop_worker_bounded(&mut self, worker: WorkerHandle, run_deactivate: bool) {
        let max_wait = if run_deactivate {
            self.config
                .runtime_limits
                .deactivate_timeout
                .saturating_add(Duration::from_millis(50))
        } else {
            Duration::from_millis(50)
        };
        if let Some(retiring) = worker.stop_bounded(run_deactivate, max_wait) {
            self.retiring_workers.push(retiring);
        }
    }

    fn push_event(&mut self, event: HostEvent) {
        self.registry.apply_event(&event);
        self.pending_events.push_back(event);
    }
}

impl Drop for ExtensionHost {
    fn drop(&mut self) {
        // Cancel every running worker first in parallel, then wait up to 50 ms total so app exit
        // never stalls on an uncooperative blocking HttpFetcher.
        let mut workers = Vec::new();
        for ext in self.extensions.values_mut() {
            if let Some(worker) = ext.worker.take() {
                worker.signal_cancel();
                workers.push(worker);
            }
        }
        let deadline = std::time::Instant::now() + Duration::from_millis(50);
        for worker in workers {
            let rem = deadline.saturating_duration_since(std::time::Instant::now());
            let _ = worker.stop_bounded(false, rem);
        }
        for retiring in &mut self.retiring_workers {
            let rem = deadline.saturating_duration_since(std::time::Instant::now());
            retiring.wait_bounded(rem);
        }
    }
}

fn check_manifest_identity_and_permissions(
    expected_id: &str,
    manifest: &ExtensionManifest,
    approved: &PermissionSet,
) -> Result<(), HostError> {
    if manifest.id != expected_id {
        return Err(HostError::ExtensionIdMismatch {
            expected: expected_id.to_owned(),
            actual: manifest.id.clone(),
        });
    }
    let added: Vec<String> = manifest
        .permissions
        .iter()
        .filter(|perm| !approved.has(perm))
        .map(|perm| perm.as_canonical())
        .collect();
    if !added.is_empty() {
        return Err(HostError::PermissionsEscalated {
            id: expected_id.to_owned(),
            added,
        });
    }
    Ok(())
}

fn event_matches_extension(event: &HostEvent, expected_id: &str) -> bool {
    match event {
        HostEvent::ExtensionLoaded { id, .. }
        | HostEvent::ExtensionReloaded { id, .. }
        | HostEvent::ExtensionDisabled { id }
        | HostEvent::ExtensionFaulted { id, .. } => id == expected_id,
        HostEvent::ExtensionStateCleared { extension_id }
        | HostEvent::RuntimeError { extension_id, .. }
        | HostEvent::CommandRegistered { extension_id, .. }
        | HostEvent::CommandUnregistered { extension_id, .. }
        | HostEvent::MenuItemRegistered { extension_id, .. }
        | HostEvent::MenuItemUnregistered { extension_id, .. }
        | HostEvent::PageRegistered { extension_id, .. }
        | HostEvent::PageUnregistered { extension_id, .. }
        | HostEvent::PageRendered { extension_id, .. }
        | HostEvent::ThemeRegistered { extension_id, .. }
        | HostEvent::ThemeUnregistered { extension_id, .. }
        | HostEvent::ToastShown { extension_id, .. }
        | HostEvent::PlaybackCommand { extension_id, .. }
        | HostEvent::Log { extension_id, .. } => extension_id == expected_id,
    }
}
