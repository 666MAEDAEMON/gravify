//! Per-extension bounded key-value storage with atomic writes.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;
use thiserror::Error;

use crate::manifest::{
    file_link_count, is_symlink_or_reparse_point, open_regular_nofollow, validate_extension_id,
};

/// Default total serialized storage cap per extension (1 MiB).
pub const DEFAULT_STORAGE_CAP_BYTES: usize = 1024 * 1024;
/// Default maximum number of keys per extension.
pub const DEFAULT_MAX_STORAGE_KEYS: usize = 1_000;
/// Default maximum key length in bytes.
pub const DEFAULT_MAX_KEY_LEN: usize = 128;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(1);

/// What all stores of this process have written, and how much slower the disk is made. For measurements and tests.
#[doc(hidden)]
pub struct Disk {
    pub writes: AtomicU64,
    pub bytes: AtomicU64,
    pub slower_ms: AtomicU64,
}

#[doc(hidden)]
pub static DISK: Disk = Disk { writes: AtomicU64::new(0), bytes: AtomicU64::new(0), slower_ms: AtomicU64::new(0) };

/// Files of stores that are being changed, from the first change until [`ExtensionStorage::save`].
static AWAITED: (Mutex<BTreeSet<PathBuf>>, Condvar) = (Mutex::new(BTreeSet::new()), Condvar::new());

/// How long a script that starts waits for what the one before it is still storing.
const PREDECESSOR: Duration = Duration::from_secs(5);

fn wait_until_saved(most: Duration, mut left: impl FnMut(&BTreeSet<PathBuf>) -> bool) {
    let files = AWAITED.0.lock().unwrap_or_else(PoisonError::into_inner);
    drop(AWAITED.1.wait_timeout_while(files, most, |files| left(files)));
}

/// For the end of the program: waits until everything that scripts have stored is on the disk, but no longer than this.
/// Returns at once when no script is storing anything. Never for a frame.
pub fn wait_for_stores(most: Duration) {
    wait_until_saved(most, |files| !files.is_empty());
}

/// The length of `value` as JSON.
fn json_len(value: &impl Serialize) -> Result<usize, serde_json::Error> {
    struct Count(usize);
    impl Write for Count {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0 += bytes.len();
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut count = Count(0);
    serde_json::to_writer(&mut count, value)?;
    Ok(count.0)
}

/// What a key takes in the file, without the comma.
fn entry_len(key: &str, value: &Value) -> Result<usize, serde_json::Error> {
    Ok(json_len(&key)? + 1 + json_len(value)?)
}

/// Limits applied to a single extension's local storage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StorageLimits {
    pub max_bytes: usize,
    pub max_keys: usize,
    pub max_key_len: usize,
}

impl Default for StorageLimits {
    fn default() -> Self {
        Self {
            max_bytes: DEFAULT_STORAGE_CAP_BYTES,
            max_keys: DEFAULT_MAX_STORAGE_KEYS,
            max_key_len: DEFAULT_MAX_KEY_LEN,
        }
    }
}

/// Errors returned by local extension storage operations.
#[derive(Debug, Error)]
pub enum StorageError {
    #[error("invalid storage key: {0}")]
    InvalidKey(&'static str),

    #[error("storage key count limit ({max_keys}) exceeded")]
    TooManyKeys { max_keys: usize },

    #[error("storage quota exceeded ({attempted_bytes} bytes > {max_bytes} byte limit)")]
    QuotaExceeded {
        attempted_bytes: usize,
        max_bytes: usize,
    },

    #[error("invalid extension id for storage: {0}")]
    InvalidExtensionId(String),

    #[error("storage I/O error at '{}': {source}", path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("storage JSON error: {0}")]
    Json(#[from] serde_json::Error),
}

/// Bounded per-extension JSON key-value store backed by atomic file replacement.
#[derive(Debug)]
pub struct ExtensionStorage {
    dir: PathBuf,
    file_path: PathBuf,
    limits: StorageLimits,
    data: BTreeMap<String, Value>,
    serialized_bytes: usize,
    /// The owner calls [`Self::save`] soon after each change. Then only the first change writes the file at once.
    pub(crate) saved_by_owner: bool,
    /// The file was written since the last [`Self::save`], so the next changes can wait for the next one.
    written: bool,
    /// There are changes that are not in the file.
    unsaved: bool,
    /// The file is in [`AWAITED`].
    announced: bool,
}

impl ExtensionStorage {
    /// Opens (or initializes lazily on first write) storage for `extension_id` under `storage_root`.
    pub fn open(
        storage_root: &Path,
        extension_id: &str,
        limits: StorageLimits,
    ) -> Result<Self, StorageError> {
        validate_extension_id(extension_id, 64)
            .map_err(|e| StorageError::InvalidExtensionId(e.to_string()))?;

        let dir = storage_root.join(extension_id);
        let file_path = dir.join("store.json");
        // A script that was stopped a moment ago may still be writing.
        wait_until_saved(PREDECESSOR, |files| files.contains(&file_path));

        if let Ok(dir_meta) = fs::symlink_metadata(&dir) {
            if is_symlink_or_reparse_point(&dir_meta) || !dir_meta.is_dir() {
                return Err(StorageError::Io {
                    path: dir,
                    source: std::io::Error::new(
                        std::io::ErrorKind::PermissionDenied,
                        "storage directory cannot be a symlink or reparse point",
                    ),
                });
            }
        }

        let (data, serialized_bytes) = match fs::symlink_metadata(&file_path) {
            Ok(sym_meta) => {
                if is_symlink_or_reparse_point(&sym_meta) {
                    return Err(StorageError::Io {
                        path: file_path,
                        source: std::io::Error::new(
                            std::io::ErrorKind::PermissionDenied,
                            "storage file cannot be a symlink or reparse point",
                        ),
                    });
                }
                let file = open_regular_nofollow(&file_path).map_err(|source| StorageError::Io {
                    path: file_path.clone(),
                    source,
                })?;
                let meta = file.metadata().map_err(|source| StorageError::Io {
                    path: file_path.clone(),
                    source,
                })?;
                if is_symlink_or_reparse_point(&meta) || !meta.is_file() {
                    return Err(StorageError::Io {
                        path: file_path,
                        source: std::io::Error::new(
                            std::io::ErrorKind::PermissionDenied,
                            "storage file must be a regular non-reparse file",
                        ),
                    });
                }
                let links = file_link_count(&file, &meta).map_err(|source| StorageError::Io {
                    path: file_path.clone(),
                    source,
                })?;
                if links > 1 {
                    return Err(StorageError::Io {
                        path: file_path,
                        source: std::io::Error::new(
                            std::io::ErrorKind::PermissionDenied,
                            "hard-linked storage files are forbidden",
                        ),
                    });
                }
                let max_u64 = limits.max_bytes as u64;
                if meta.len() > max_u64 {
                    return Err(StorageError::QuotaExceeded {
                        attempted_bytes: usize::try_from(meta.len()).unwrap_or(usize::MAX),
                        max_bytes: limits.max_bytes,
                    });
                }
                let mut bytes = Vec::with_capacity(meta.len().min(max_u64) as usize);
                file.take(max_u64.saturating_add(1))
                    .read_to_end(&mut bytes)
                    .map_err(|source| StorageError::Io {
                        path: file_path.clone(),
                        source,
                    })?;
                if bytes.len() > limits.max_bytes {
                    return Err(StorageError::QuotaExceeded {
                        attempted_bytes: bytes.len(),
                        max_bytes: limits.max_bytes,
                    });
                }
                let parsed: BTreeMap<String, Value> = serde_json::from_slice(&bytes)?;
                (parsed, bytes.len())
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (BTreeMap::new(), 2),
            Err(source) => {
                return Err(StorageError::Io {
                    path: file_path,
                    source,
                });
            }
        };

        Ok(Self {
            dir,
            file_path,
            limits,
            data,
            serialized_bytes,
            saved_by_owner: false,
            written: false,
            unsaved: false,
            announced: false,
        })
    }

    /// Returns a cloned value for `key`, if present.
    pub fn get(&self, key: &str) -> Result<Option<Value>, StorageError> {
        self.validate_key(key)?;
        Ok(self.data.get(key).cloned())
    }

    /// Inserts or updates `key` with `value`, enforcing size and key-count caps and writing atomically.
    pub fn set(&mut self, key: String, value: Value) -> Result<(), StorageError> {
        self.validate_key(&key)?;

        if !self.data.contains_key(&key) && self.data.len() >= self.limits.max_keys {
            return Err(StorageError::TooManyKeys {
                max_keys: self.limits.max_keys,
            });
        }
        self.announce();
        if self.can_wait() {
            return self.set_later(key, value);
        }

        let previous = self.data.insert(key.clone(), value);
        let serialized = match serde_json::to_vec(&self.data) {
            Ok(bytes) => bytes,
            Err(e) => {
                self.restore_key(&key, previous);
                return Err(e.into());
            }
        };

        if serialized.len() > self.limits.max_bytes {
            self.restore_key(&key, previous);
            return Err(StorageError::QuotaExceeded {
                attempted_bytes: serialized.len(),
                max_bytes: self.limits.max_bytes,
            });
        }

        if let Err(e) = self.write_atomic(&serialized) {
            self.restore_key(&key, previous);
            return Err(e);
        }

        self.serialized_bytes = serialized.len();
        Ok(())
    }

    /// Removes `key`, returning `true` if it existed, and persists atomically.
    pub fn remove(&mut self, key: &str) -> Result<bool, StorageError> {
        self.validate_key(key)?;
        let Some(previous) = self.data.remove(key) else {
            return Ok(false);
        };
        self.announce();
        if self.can_wait() {
            let comma = usize::from(!self.data.is_empty());
            self.serialized_bytes -= entry_len(key, &previous)? + comma;
            self.unsaved = true;
            return Ok(true);
        }

        let serialized = serde_json::to_vec(&self.data)?;
        if let Err(e) = self.write_atomic(&serialized) {
            self.data.insert(key.to_owned(), previous);
            return Err(e);
        }
        self.serialized_bytes = serialized.len();
        Ok(true)
    }

    /// Writes the changes that were put off, if there are any. The next change writes the file at once again.
    ///
    /// When that fails they stay here, and the next change or the next call tries again.
    pub(crate) fn save(&mut self) -> Result<(), StorageError> {
        let result = match self.unsaved {
            true => serde_json::to_vec(&self.data).map_err(StorageError::from).and_then(|b| self.write_atomic(&b)),
            false => Ok(()),
        };
        self.written = false;
        if std::mem::take(&mut self.announced) {
            AWAITED.0.lock().unwrap_or_else(PoisonError::into_inner).remove(&self.file_path);
            AWAITED.1.notify_all();
        }
        result
    }

    fn can_wait(&self) -> bool {
        self.saved_by_owner && self.written
    }

    /// [`Self::set`] without the file. The last write has counted `serialized_bytes`, so the difference is enough.
    fn set_later(&mut self, key: String, value: Value) -> Result<(), StorageError> {
        let replaced = match self.data.get(&key) {
            Some(old) => entry_len(&key, old)?,
            None => 0,
        };
        let comma = usize::from(replaced == 0 && !self.data.is_empty());
        let size = self.serialized_bytes - replaced + comma + entry_len(&key, &value)?;
        if size > self.limits.max_bytes {
            return Err(StorageError::QuotaExceeded { attempted_bytes: size, max_bytes: self.limits.max_bytes });
        }
        self.data.insert(key, value);
        self.serialized_bytes = size;
        self.unsaved = true;
        Ok(())
    }

    fn announce(&mut self) {
        if self.saved_by_owner && !std::mem::replace(&mut self.announced, true) {
            AWAITED.0.lock().unwrap_or_else(PoisonError::into_inner).insert(self.file_path.clone());
        }
    }

    /// Returns all keys in sorted order.
    pub fn keys(&self) -> Vec<String> {
        self.data.keys().cloned().collect()
    }

    /// Clears all stored keys and persists atomically.
    pub fn clear(&mut self) -> Result<(), StorageError> {
        if self.data.is_empty() && !self.file_path.exists() {
            return Ok(());
        }
        self.announce();
        let backup = std::mem::take(&mut self.data);
        let serialized = b"{}";
        if self.can_wait() {
            self.serialized_bytes = serialized.len();
            self.unsaved = true;
            return Ok(());
        }
        if let Err(e) = self.write_atomic(serialized) {
            self.data = backup;
            return Err(e);
        }
        self.serialized_bytes = serialized.len();
        Ok(())
    }

    /// Current serialized byte footprint, with what is not on the disk yet.
    pub fn used_bytes(&self) -> usize {
        self.serialized_bytes
    }

    /// Configured storage cap in bytes.
    pub fn cap_bytes(&self) -> usize {
        self.limits.max_bytes
    }

    fn validate_key(&self, key: &str) -> Result<(), StorageError> {
        if key.is_empty() {
            return Err(StorageError::InvalidKey("key must not be empty"));
        }
        if key.len() > self.limits.max_key_len {
            return Err(StorageError::InvalidKey("key exceeds maximum length"));
        }
        if key.bytes().any(|b| b == 0) {
            return Err(StorageError::InvalidKey("key must not contain NUL bytes"));
        }
        Ok(())
    }

    fn restore_key(&mut self, key: &str, previous: Option<Value>) {
        match previous {
            Some(old) => {
                self.data.insert(key.to_owned(), old);
            }
            None => {
                self.data.remove(key);
            }
        }
    }

    fn write_atomic(&mut self, bytes: &[u8]) -> Result<(), StorageError> {
        let result = self.replace_file(bytes);
        self.written = result.is_ok();
        self.unsaved &= result.is_err();
        result
    }

    fn replace_file(&self, bytes: &[u8]) -> Result<(), StorageError> {
        fs::create_dir_all(&self.dir).map_err(|source| StorageError::Io {
            path: self.dir.clone(),
            source,
        })?;

        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let tmp_path = self.dir.join(format!("store.json.tmp.{pid}.{seq}"));

        let write_result = (|| -> std::io::Result<()> {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&tmp_path)?;
            file.write_all(bytes)?;
            DISK.writes.fetch_add(1, Ordering::Relaxed);
            DISK.bytes.fetch_add(bytes.len() as u64, Ordering::Relaxed);
            let slower = DISK.slower_ms.load(Ordering::Relaxed);
            if slower > 0 {
                std::thread::sleep(Duration::from_millis(slower));
            }
            file.sync_all()?;
            Ok(())
        })();

        if let Err(source) = write_result {
            let _ = fs::remove_file(&tmp_path);
            return Err(StorageError::Io {
                path: tmp_path,
                source,
            });
        }

        if let Err(source) = fs::rename(&tmp_path, &self.file_path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(StorageError::Io {
                path: self.file_path.clone(),
                source,
            });
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The same calls with a file for each change and with changes that wait give the same answers.
    #[test]
    fn values_that_wait_count_and_answer_like_those_that_are_written_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let limits = StorageLimits { max_bytes: 300, max_keys: 6, max_key_len: 12 };
        let mut now = ExtensionStorage::open(&dir.path().join("now"), "test.now", limits).unwrap();
        let mut later = ExtensionStorage::open(&dir.path().join("later"), "test.later", limits).unwrap();
        later.saved_by_owner = true;
        let mut seed = 7u64;
        let mut any = |n: u64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % n
        };
        let (mut full, mut many, mut waited) = (0, 0, 0);
        for step in 0..2000 {
            let key = ["a", "b\"", "ş", "long-key", "\n", "e", "f", "g", "h", "i", "", "much-too-long"][any(12) as usize];
            match any(20) {
                0 => assert_eq!(now.clear().is_ok(), later.clear().is_ok()),
                1..=6 => assert_eq!(now.remove(key).ok(), later.remove(key).ok(), "{step}"),
                7 => later.save().unwrap(),
                _ => {
                    let value = match any(5) {
                        0 => json!(any(1_000_000)),
                        1 => json!(-1.5e-7 * any(1_000) as f64),
                        2 => json!({ "x": [null, true, "ü\u{1}"], "n": any(100) }),
                        3 => json!("\\y".repeat(any(90) as usize)),
                        _ => json!(null),
                    };
                    let answers =
                        [&mut now, &mut later].map(|s| s.set(key.into(), value.clone()).map_err(|e| e.to_string()));
                    assert_eq!(answers[0], answers[1], "{step}");
                    let refused = answers[0].as_ref().err();
                    full += usize::from(refused.is_some_and(|e| e.contains("quota")));
                    many += usize::from(refused.is_some_and(|e| e.contains("count")));
                }
            }
            assert_eq!(now.data, later.data, "{step}");
            assert_eq!(later.used_bytes(), serde_json::to_vec(&later.data).unwrap().len(), "{step}");
            waited += usize::from(later.unsaved);
        }
        assert!(full > 50 && many > 20 && waited > 500, "{full} {many} {waited}");
        later.save().unwrap();
        assert_eq!(fs::read(&now.file_path).unwrap(), fs::read(&later.file_path).unwrap());
    }

    #[test]
    fn what_the_disk_refused_stays_and_is_written_later() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = ExtensionStorage::open(dir.path(), "test.refused", Default::default()).unwrap();
        s.saved_by_owner = true;
        s.set("a".into(), 1.into()).unwrap();
        s.set("b".into(), 2.into()).unwrap();
        // A folder in its place cannot be replaced by a file.
        fs::remove_file(&s.file_path).unwrap();
        fs::create_dir(&s.file_path).unwrap();
        assert!(matches!(s.save(), Err(StorageError::Io { .. })));
        // The next change hears of it at once, and only that one is taken back.
        assert!(matches!(s.set("c".into(), 3.into()), Err(StorageError::Io { .. })));
        assert_eq!(s.keys(), ["a", "b"]);
        fs::remove_dir(&s.file_path).unwrap();
        s.save().unwrap();
        let again = ExtensionStorage::open(dir.path(), "test.refused", Default::default()).unwrap();
        assert_eq!(again.keys(), ["a", "b"]);
        assert_eq!(fs::read_dir(&s.dir).unwrap().count(), 1);
    }
}
