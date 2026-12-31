//! Atomic, bounded persistence for per-song Key & tempo adjustments (`key-tempo.json` beside `settings.json`).

use crate::settings::write_file_atomic;
use gravify_model::key_tempo::KeyTempoStore;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;
use tokio::runtime::Handle;
use tokio::sync::{mpsc, oneshot};

pub fn key_tempo_path_beside(settings_path: &Path) -> PathBuf {
    settings_path.with_file_name("key-tempo.json")
}

/// More than the file ever has with its limit of songs. A bigger one is not ours.
const MOST_BYTES: u64 = 1 << 20;

/// Loads `key-tempo.json`. An entry that makes no sense is left out and the others stay. A file that makes no sense at
/// all is put aside as `key-tempo.damaged.json`, because the next change writes a new one.
pub fn load_key_tempo(path: &Path) -> KeyTempoStore {
    let Ok(about) = fs::metadata(path) else { return KeyTempoStore::default() };
    let read = || serde_json::from_slice(&fs::read(path).ok()?).ok();
    let Some(serde_json::Value::Object(mut file)) = (about.len() <= MOST_BYTES).then(read).flatten() else {
        gravify_log::trouble!("runtime", "The key and tempo settings cannot be read and start anew");
        let _ = fs::rename(path, path.with_file_name("key-tempo.damaged.json"));
        return KeyTempoStore::default();
    };
    let mut store = KeyTempoStore::default();
    if let Some(all) = file.remove("all").and_then(|all| serde_json::from_value(all).ok()) {
        store.all = all;
    }
    if let Some(serde_json::Value::Object(songs)) = file.remove("songs") {
        store.songs = songs.into_iter().filter_map(|(uri, e)| Some((uri, serde_json::from_value(e).ok()?))).collect();
    }
    store.sanitize();
    store
}

/// Atomically writes `key-tempo.json` after sanitizing values and enforcing the entry limit.
pub fn write_key_tempo_atomic(store: &KeyTempoStore, path: &Path) -> std::io::Result<()> {
    let mut clean = store.clone();
    clean.sanitize();
    let bytes =
        serde_json::to_vec_pretty(&clean).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    write_file_atomic(path, &bytes)
}

enum Cmd {
    Dirty,
    Flush(oneshot::Sender<std::io::Result<()>>),
    Shutdown(oneshot::Sender<std::io::Result<()>>),
}

struct Shared {
    current: RwLock<KeyTempoStore>,
    dirty: Mutex<bool>,
}

/// Manages in-memory [`KeyTempoStore`] with debounced, atomic writes to `key-tempo.json`.
pub struct KeyTempoFileStore {
    path: PathBuf,
    shared: Arc<Shared>,
    tx: mpsc::UnboundedSender<Cmd>,
    handle: Handle,
}

impl KeyTempoFileStore {
    pub fn open(path: PathBuf, handle: Handle, debounce: Duration) -> Self {
        let initial = load_key_tempo(&path);
        let shared = Arc::new(Shared { current: RwLock::new(initial), dirty: Mutex::new(false) });
        let (tx, rx) = mpsc::unbounded_channel();
        handle.spawn(run_writer(path.clone(), shared.clone(), rx, debounce));
        Self { path, shared, tx, handle }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn snapshot(&self) -> KeyTempoStore {
        self.shared.current.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn replace(&self, mut store: KeyTempoStore) {
        store.sanitize();
        {
            let mut guard = self.shared.current.write().unwrap_or_else(|e| e.into_inner());
            if *guard == store {
                return;
            }
            *guard = store;
        }
        {
            *self.shared.dirty.lock().unwrap_or_else(|e| e.into_inner()) = true;
        }
        let _ = self.tx.send(Cmd::Dirty);
    }

    pub async fn flush(&self) -> std::io::Result<()> {
        let (tx, rx) = oneshot::channel();
        if self.tx.send(Cmd::Flush(tx)).is_err() {
            return flush_now(&self.path, &self.shared);
        }
        rx.await.unwrap_or_else(|_| flush_now(&self.path, &self.shared))
    }

    pub async fn shutdown(&self) -> std::io::Result<()> {
        let (tx, rx) = oneshot::channel();
        if self.tx.send(Cmd::Shutdown(tx)).is_err() {
            return flush_now(&self.path, &self.shared);
        }
        rx.await.unwrap_or_else(|_| flush_now(&self.path, &self.shared))
    }

    pub fn flush_blocking(&self) -> std::io::Result<()> {
        if Handle::try_current().is_ok() {
            return flush_now(&self.path, &self.shared);
        }
        self.handle.block_on(self.flush())
    }
}

fn flush_now(path: &Path, shared: &Shared) -> std::io::Result<()> {
    let should_write = {
        let mut dirty = shared.dirty.lock().unwrap_or_else(|e| e.into_inner());
        let was = *dirty;
        *dirty = false;
        was
    };
    if !should_write {
        return Ok(());
    }
    let snapshot = shared.current.read().unwrap_or_else(|e| e.into_inner()).clone();
    if let Err(err) = write_key_tempo_atomic(&snapshot, path) {
        *shared.dirty.lock().unwrap_or_else(|e| e.into_inner()) = true;
        return Err(err);
    }
    Ok(())
}

async fn run_writer(path: PathBuf, shared: Arc<Shared>, mut rx: mpsc::UnboundedReceiver<Cmd>, debounce: Duration) {
    let mut deadline = None;
    loop {
        let cmd = match deadline {
            Some(at) => match tokio::time::timeout_at(at, rx.recv()).await {
                Ok(cmd) => cmd,
                Err(_) => {
                    deadline = None;
                    let _ = flush_bg(path.clone(), shared.clone()).await;
                    continue;
                }
            },
            None => rx.recv().await,
        };
        match cmd {
            Some(Cmd::Dirty) => {
                deadline.get_or_insert_with(|| tokio::time::Instant::now() + debounce);
            }
            Some(Cmd::Flush(reply)) => {
                deadline = None;
                let _ = reply.send(flush_bg(path.clone(), shared.clone()).await);
            }
            Some(Cmd::Shutdown(reply)) => {
                let _ = reply.send(flush_bg(path, shared).await);
                break;
            }
            None => {
                let _ = flush_bg(path, shared).await;
                break;
            }
        }
    }
}

async fn flush_bg(path: PathBuf, shared: Arc<Shared>) -> std::io::Result<()> {
    tokio::task::spawn_blocking(move || flush_now(&path, &shared)).await.map_err(std::io::Error::other)?
}

#[cfg(test)]
mod tests {
    use super::*;
    use gravify_model::key_tempo::{KeyTempoSetting, KEY_TEMPO_LIMIT};

    #[test]
    fn atomic_round_trip_and_corrupt_recovery_and_entry_limit() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("key-tempo.json");

        // Missing file -> neutral default.
        assert_eq!(load_key_tempo(&path), KeyTempoStore::default());

        // Write > KEY_TEMPO_LIMIT entries; atomic write sanitizes to limit.
        let mut store = KeyTempoStore {
            all: KeyTempoSetting { semitones: 1, cents: 15, tempo: 1.05, vinyl: false },
            ..Default::default()
        };
        for i in 0..(KEY_TEMPO_LIMIT + 10) {
            store.set_song(
                &format!("spotify:track:t{i:04}"),
                KeyTempoSetting { semitones: -2, cents: 0, tempo: 0.9, vinyl: false },
            );
        }
        write_key_tempo_atomic(&store, &path).unwrap();
        let loaded = load_key_tempo(&path);
        assert_eq!(loaded.all, store.all);
        assert_eq!(loaded.songs.len(), KEY_TEMPO_LIMIT);
        assert!(!loaded.has_override("spotify:track:t0000"));
        assert!(loaded.has_override(&format!("spotify:track:t{:04}", KEY_TEMPO_LIMIT + 9)));
    }

    #[test]
    fn a_damaged_file_loses_only_what_is_damaged() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("key-tempo.json");
        let good = r#"{"semitones":2,"cents":0,"tempo":1.0,"vinyl":false,"order":1}"#;
        let songs = format!(r#"{{"a":{good},"b":{{"semitones":900}},"c":{{"tempo":null}},"d":7,"e":{{"tempo":-4}}}}"#);
        fs::write(&path, format!(r#"{{"all":{{"tempo":"fast"}},"songs":{songs},"new":1}}"#)).unwrap();
        let store = load_key_tempo(&path);
        assert_eq!(store.songs.keys().collect::<Vec<_>>(), ["a", "e"]);
        assert_eq!((store.of("a").semitones, store.of("e").tempo), (2, 0.5));
        assert_eq!(store.all, KeyTempoSetting::NEUTRAL);
        assert!(path.exists());

        let aside = dir.path().join("key-tempo.damaged.json");
        for text in ["{not valid json".to_owned(), String::new(), "[1]".into(), " ".repeat(2 << 20)] {
            fs::write(&path, &text).unwrap();
            assert_eq!(load_key_tempo(&path), KeyTempoStore::default());
            assert!(!path.exists());
            assert_eq!(fs::read_to_string(&aside).unwrap(), text, "nothing is thrown away");
        }
    }

    #[test]
    fn a_change_right_before_the_end_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("key-tempo.json");
        let tokio = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        let file = KeyTempoFileStore::open(path.clone(), tokio.handle().clone(), Duration::from_secs(60));
        let mut store = KeyTempoStore::default();
        for semitones in 1..=12 {
            store.set_song("spotify:track:a", KeyTempoSetting { semitones, ..Default::default() });
            file.replace(store.clone());
        }
        assert!(!path.exists());
        tokio.block_on(file.shutdown()).unwrap();
        assert_eq!(load_key_tempo(&path).of("spotify:track:a").semitones, 12);
        // Also when the writer is gone already.
        store.reset_song("spotify:track:a");
        file.replace(store);
        file.flush_blocking().unwrap();
        assert!(load_key_tempo(&path).songs.is_empty());
    }
}
