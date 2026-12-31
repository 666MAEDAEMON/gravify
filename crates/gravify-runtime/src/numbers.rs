//! `listening.json` beside the settings, see `gravify_state::builtin::Numbers`.

use crate::settings::write_file_atomic;
use gravify_state::builtin::AllNumbers;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

/// More than the file has with all its limits.
const MOST_BYTES: u64 = 16 << 20;

#[derive(Clone)]
pub(crate) struct NumbersFile {
    path: PathBuf,
    /// The newest that is not written yet. The one who writes holds the other lock, so that an older one never comes last.
    next: Arc<Mutex<Option<Arc<AllNumbers>>>>,
    writes: Arc<Mutex<()>>,
    forget: Arc<AtomicBool>,
}

impl NumbersFile {
    pub fn new(path: PathBuf) -> Self {
        Self { path, next: Arc::default(), writes: Arc::default(), forget: Arc::default() }
    }

    /// Nothing without a file. One that cannot be read is put aside, because the next song writes a new one.
    pub fn read(&self) -> AllNumbers {
        let Ok(about) = std::fs::metadata(&self.path) else { return AllNumbers::default() };
        let read = |path: &Path| serde_json::from_slice(&std::fs::read(path).ok()?).ok();
        (about.len() <= MOST_BYTES).then(|| read(&self.path)).flatten().unwrap_or_else(|| {
            gravify_log::trouble!("runtime", "The listening numbers cannot be read and start anew");
            let _ = std::fs::rename(&self.path, self.damaged());
            AllNumbers::default()
        })
    }

    fn damaged(&self) -> PathBuf {
        self.path.with_file_name("listening.damaged.json")
    }

    /// `forget`: what was put aside goes away as well.
    pub fn save(&self, numbers: Arc<AllNumbers>, forget: bool, on: &tokio::runtime::Handle) {
        *self.next.lock().unwrap_or_else(|e| e.into_inner()) = Some(numbers);
        self.forget.fetch_or(forget, Relaxed);
        let file = self.clone();
        on.spawn_blocking(move || file.write());
    }

    pub fn write(&self) {
        let _one = self.writes.lock().unwrap_or_else(|e| e.into_inner());
        let Some(numbers) = self.next.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
        let written = serde_json::to_vec(&*numbers).map_err(Into::into).and_then(|b| write_file_atomic(&self.path, &b));
        if let Err(error) = written {
            gravify_log::trouble!("runtime", "The listening numbers cannot be written: {error}");
        }
        if self.forget.swap(false, Relaxed) {
            let _ = std::fs::remove_file(self.damaged());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_is_written_and_a_damaged_file_is_put_aside() {
        let dir = tempfile::tempdir().unwrap();
        let file = NumbersFile::new(dir.path().join("listening.json"));
        assert_eq!(file.read(), AllNumbers::default());
        let some: AllNumbers =
            serde_json::from_str(r#"{"a1":{"days":{"20000":60000},"since":20000,"plays":1,"ms":60000}}"#).unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        file.save(Arc::default(), false, runtime.handle());
        file.save(Arc::new(some.clone()), false, runtime.handle());
        drop(runtime);
        file.write();
        assert_eq!(file.read(), some);
        std::fs::write(&file.path, "[broken").unwrap();
        assert_eq!(file.read(), AllNumbers::default());
        assert!(!file.path.exists() && dir.path().join("listening.damaged.json").exists());
        let runtime = tokio::runtime::Runtime::new().unwrap();
        file.save(Arc::default(), true, runtime.handle());
        drop(runtime);
        file.write();
        assert!(!dir.path().join("listening.damaged.json").exists(), "forgotten is forgotten");
    }
}
