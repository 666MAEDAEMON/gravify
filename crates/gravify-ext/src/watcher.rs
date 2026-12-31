//! Lazy debounced file watcher for extension hot reload.
//!
//! No OS watcher thread is created until an extension folder is explicitly watched.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use thiserror::Error;

use crate::signal::Signal;

/// Default debounce window for file-change events.
pub const DEFAULT_DEBOUNCE: Duration = Duration::from_millis(250);

/// Errors returned by the extension file watcher.
#[derive(Debug, Error)]
pub enum WatchError {
    #[error("file watcher error: {0}")]
    Notify(#[from] notify::Error),
}

/// Lazy file watcher with per-extension debouncing. One serves any number of extensions.
///
/// Only starts the underlying `notify` watcher once at least one extension directory is
/// registered, and drops it automatically when the last watched directory is removed.
pub struct ExtensionWatcher {
    debounce: Duration,
    signal: Arc<Signal>,
    watcher: Option<RecommendedWatcher>,
    rx: Option<Receiver<(Instant, Event)>>,
    /// Extension id -> its root directory.
    watched: HashMap<String, Watched>,
    /// Extension id -> timestamp of most recent filesystem modification.
    pending_reloads: HashMap<String, Instant>,
}

struct Watched {
    /// Canonical.
    dir: PathBuf,
    /// The same as `normalize_for_prefix` writes it.
    prefix: String,
}

impl Watched {
    fn new(dir: PathBuf) -> Self {
        Self { prefix: normalize_for_prefix(&dir.to_string_lossy()), dir }
    }
}

impl ExtensionWatcher {
    /// Creates an inactive watcher (spawns zero threads until [`Self::watch`] is called).
    pub fn new(debounce: Duration) -> Self {
        Self {
            debounce,
            signal: Arc::default(),
            watcher: None,
            rx: None,
            watched: HashMap::new(),
            pending_reloads: HashMap::new(),
        }
    }

    /// Raised when a file has changed. [`Self::poll_ready`] is due then, and once more at [`Self::deadline`].
    pub fn with_signal(mut self, signal: Arc<Signal>) -> Self {
        self.signal = signal;
        self
    }

    /// Returns `true` if the underlying OS watcher is currently active.
    pub fn is_active(&self) -> bool {
        self.watcher.is_some()
    }

    /// Begins watching `dir` for changes belonging to `extension_id`.
    pub fn watch(&mut self, extension_id: &str, dir: &Path) -> Result<(), WatchError> {
        let canonical = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());

        if let Some(old) = self.watched.get(extension_id) {
            if old.dir == canonical {
                return Ok(());
            }
            self.unwatch(extension_id);
        }

        if !self.is_watched(&canonical) {
            if let Err(err) = self.start(&canonical) {
                self.stop_if_unused();
                return Err(err);
            }
        }
        self.watched.insert(extension_id.to_owned(), Watched::new(canonical));
        Ok(())
    }

    fn start(&mut self, dir: &Path) -> Result<(), WatchError> {
        if self.watcher.is_none() {
            let (tx, rx) = mpsc::channel();
            let signal = Arc::clone(&self.signal);
            self.watcher = Some(notify::recommended_watcher(move |res: notify::Result<Event>| {
                let Ok(event) = res else { return };
                // Linux also tells of each file that is only opened. Nobody has to wake for that.
                if is_relevant_event(&event.kind) && tx.send((Instant::now(), event)).is_ok() {
                    signal.soon();
                }
            })?);
            self.rx = Some(rx);
        }
        if let Some(watcher) = self.watcher.as_mut() {
            watcher.watch(dir, RecursiveMode::Recursive)?;
        }
        Ok(())
    }

    fn stop_if_unused(&mut self) {
        if self.watched.is_empty() {
            self.watcher = None;
            self.rx = None;
        }
    }

    fn is_watched(&self, dir: &Path) -> bool {
        self.watched.values().any(|w| w.dir == dir)
    }

    /// Stops watching `extension_id`. Drops the OS watcher if no extensions remain watched.
    pub fn unwatch(&mut self, extension_id: &str) {
        // What has changed up to now must not reload the extension when it is watched again.
        self.collect();
        self.pending_reloads.remove(extension_id);
        if let Some(Watched { dir, .. }) = self.watched.remove(extension_id) {
            if !self.is_watched(&dir) {
                if let Some(watcher) = self.watcher.as_mut() {
                    let _ = watcher.unwatch(&dir);
                    // Except on Windows, folders inside each other share their watches, and all below `dir` are gone now.
                    if cfg!(not(windows)) {
                        let shares = |w: &&Watched| w.dir.starts_with(&dir) || dir.starts_with(&w.dir);
                        for left in self.watched.values().filter(shares) {
                            let _ = watcher.watch(&left.dir, RecursiveMode::Recursive);
                        }
                    }
                }
            }
        }
        self.stop_if_unused();
    }

    /// When the next extension has been quiet for long enough, if one has changed.
    pub fn deadline(&self) -> Option<Instant> {
        self.pending_reloads.values().min().map(|last_change| *last_change + self.debounce)
    }

    /// Non-blocking poll that drains filesystem events and returns extension IDs whose
    /// debounce window has elapsed and should be hot-reloaded.
    pub fn poll_ready(&mut self) -> Vec<String> {
        self.collect();
        let now = Instant::now();
        let debounce = self.debounce;
        let mut ready = Vec::new();
        self.pending_reloads.retain(|ext_id, last_change| {
            if now.duration_since(*last_change) >= debounce {
                ready.push(ext_id.clone());
                false
            } else {
                true
            }
        });
        ready.sort();
        ready
    }

    fn collect(&mut self) {
        let Some(rx) = &self.rx else { return };
        // Cap drained OS events per poll so a filesystem storm cannot stall the caller.
        for _ in 0..4_096 {
            let Ok((at, event)) = rx.try_recv() else {
                return;
            };
            for path in &event.paths {
                for ext_id in self.match_extensions(path) {
                    self.pending_reloads.insert(ext_id, at);
                }
            }
        }
        // The rest is due as well, but not without a pause.
        self.signal.soon();
    }

    /// More than one if the folder of an extension lies in that of another.
    fn match_extensions(&self, changed_path: &Path) -> Vec<String> {
        // Fast lexical component-boundary match avoids synchronous `canonicalize` per event.
        let found = self.match_lexical(changed_path);
        if !found.is_empty() {
            return found;
        }
        // Fallback: canonicalize once if the event path used a different mount/casing alias.
        let Ok(candidate) = std::fs::canonicalize(changed_path) else { return found };
        self.ids(|w| candidate.starts_with(&w.dir))
    }

    fn match_lexical(&self, changed_path: &Path) -> Vec<String> {
        let candidate = normalize_for_prefix(&changed_path.to_string_lossy());
        self.ids(|w| path_has_dir_prefix(&candidate, &w.prefix))
    }

    fn ids(&self, matches: impl Fn(&Watched) -> bool) -> Vec<String> {
        self.watched.iter().filter(|(_, w)| matches(w)).map(|(id, _)| id.clone()).collect()
    }
}

fn is_relevant_event(kind: &EventKind) -> bool {
    matches!(
        kind,
        EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_) | EventKind::Any
    )
}

fn normalize_for_prefix(s: &str) -> String {
    let stripped = s
        .strip_prefix(r"\\?\UNC\")
        .map(|rest| format!(r"\\{rest}"))
        .unwrap_or_else(|| s.strip_prefix(r"\\?\").unwrap_or(s).to_owned());
    let unified = stripped.replace('\\', "/");
    let trimmed = unified.trim_end_matches('/');
    #[cfg(windows)]
    {
        trimmed.to_ascii_lowercase()
    }
    #[cfg(not(windows))]
    {
        trimmed.to_owned()
    }
}

fn path_has_dir_prefix(candidate: &str, dir: &str) -> bool {
    if candidate == dir {
        return true;
    }
    candidate
        .strip_prefix(dir)
        .is_some_and(|rest| rest.starts_with('/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lexical_prefix_requires_path_component_boundary() {
        let mut watcher = ExtensionWatcher::new(DEFAULT_DEBOUNCE);
        watcher.watched.insert("ext.foo".to_owned(), Watched::new(PathBuf::from(r"\\?\C:\exts\foo")));
        // Sibling prefix directory `foobar` must NOT match `foo`.
        assert_eq!(
            watcher.match_lexical(Path::new(r"C:\exts\foobar\main.js")),
            Vec::<String>::new()
        );
        // Real child inside `foo` MUST match.
        assert_eq!(
            watcher.match_lexical(Path::new(r"C:\exts\foo\main.js")),
            ["ext.foo"]
        );
    }
}
