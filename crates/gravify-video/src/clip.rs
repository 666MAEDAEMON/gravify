//! A clip as a file, for decoders that read only files.

use std::fs::{remove_file, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(1);

/// The file is removed with this value.
pub(crate) struct TempClip(pub PathBuf);

impl TempClip {
    /// The folder can belong to everybody, so the file is new and only for this user.
    pub fn write(bytes: &[u8]) -> Option<Self> {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("gravify-canvas-{}-{id}.mp4", std::process::id()));
        let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path).ok()?;
        let clip = Self(path);
        file.write_all(bytes).ok()?;
        Some(clip)
    }
}

impl Drop for TempClip {
    fn drop(&mut self) {
        let _ = remove_file(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn the_file_is_private_and_goes_away() {
        let clip = TempClip::write(b"clip").unwrap();
        let path = clip.0.clone();
        assert_eq!(std::fs::read(&path).unwrap(), b"clip");
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        drop(clip);
        assert!(!path.exists());
    }
}
