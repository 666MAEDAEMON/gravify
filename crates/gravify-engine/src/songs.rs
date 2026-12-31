//! The songs that were kept on the disk while they played.

use std::io::ErrorKind::NotFound;
use std::path::Path;

/// Deletes them, those of the borrowed engine and those of our own. Downloads lie in a folder of their own and stay.
/// A song that is open now may stay too.
pub fn clear_songs(dir: &Path) -> std::io::Result<()> {
    remove(dir, |extension| matches!(extension, Some("ogg" | "fmt")))?;
    remove(&dir.join("files"), |extension| extension.is_none())
}

fn remove(dir: &Path, ours: impl Fn(Option<&str>) -> bool) -> std::io::Result<()> {
    let entries = match std::fs::read_dir(dir) {
        Err(e) if e.kind() == NotFound => return Ok(()),
        entries => entries?,
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if ours(path.extension().and_then(|e| e.to_str())) && entry.file_type().is_ok_and(|t| t.is_file()) {
            let _ = std::fs::remove_file(path);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clearing_the_songs_leaves_downloads_and_everything_else() {
        let dir = std::env::temp_dir().join(format!("gravify-clear-{}", std::process::id()));
        clear_songs(&dir).unwrap();
        for folder in ["pinned", "engine", "files"] {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
        }
        let kept = ["b.320.tmp", "levels.json", "pinned/c.320.ogg", "engine/d", "files/e-1-0.part"];
        for name in kept.into_iter().chain(["a.320.ogg", "a.320.fmt", "files/0a1b"]) {
            std::fs::write(dir.join(name), [0; 100]).unwrap();
        }
        clear_songs(&dir).unwrap();
        for name in kept {
            assert!(dir.join(name).is_file(), "{name}");
        }
        for name in ["a.320.ogg", "a.320.fmt", "files/0a1b"] {
            assert!(!dir.join(name).exists(), "{name}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
