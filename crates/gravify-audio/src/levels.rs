//! What is known about the loudness of songs, kept in a text file beside them. `docs/spec/audio.md`, section 3.2.

use crate::effects::Loudness;
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

/// The file does not get longer than this for long. Then the newer half of it stays.
const LONGEST: usize = 20_000;

/// A song, and the album it is on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SongLevel {
    pub song: Loudness,
    pub album: Option<Loudness>,
}

/// Silence and damaged numbers say nothing about how loud a song is.
fn sane(l: &Loudness) -> bool {
    (-60.0..10.0).contains(&l.integrated) && (-60.0..20.0).contains(&l.peak)
}

impl SongLevel {
    /// What makes no sense is left out, and a song without a level of its own gets that of the album.
    pub fn new(song: Option<Loudness>, album: Option<Loudness>) -> Option<Self> {
        match (song.filter(sane), album.filter(sane)) {
            (Some(song), album) => Some(Self { song, album }),
            (None, Some(album)) => Some(Self { song: album, album: Some(album) }),
            (None, None) => None,
        }
    }

    fn line(&self, uri: &str) -> String {
        let levels = std::iter::once(self.song).chain(self.album);
        let numbers = levels.flat_map(|level| [level.integrated, level.peak]);
        numbers.fold(uri.to_owned(), |line, number| format!("{line}\t{number:.2}")) + "\n"
    }

    fn of_line(line: &str) -> Option<(String, Self)> {
        let mut cells = line.split('\t');
        let uri = cells.next().filter(|uri| !uri.is_empty())?;
        // What is no number makes no sense later on.
        let numbers: Vec<f32> = cells.map(|cell| cell.parse().unwrap_or(f32::NAN)).collect();
        let level = |pair: &[f32; 2]| Some(Loudness { integrated: pair[0], peak: pair[1] }).filter(sane);
        let (pairs, _) = numbers.as_chunks();
        let song = pairs.first().and_then(level)?;
        Some((uri.to_owned(), Self { song, album: pairs.get(1).and_then(level) }))
    }
}

pub struct Levels {
    path: PathBuf,
    known: Mutex<HashMap<String, SongLevel>>,
}

impl Levels {
    /// Reads the file, and shortens it when it has become too long.
    pub fn open(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let bytes = fs::read(&path).unwrap_or_default();
        let text = String::from_utf8_lossy(&bytes);
        let mut lines: Vec<&str> = text.lines().collect();
        if lines.len() > LONGEST {
            lines = lines.split_off(lines.len() - LONGEST / 2);
            // In one step, so that a crash does not cost all of it.
            let short = path.with_extension(format!("{}.tmp", std::process::id()));
            let _ = fs::write(&short, lines.join("\n") + "\n").and_then(|()| fs::rename(&short, &path));
        }
        // The last line of a song counts.
        let known = lines.into_iter().filter_map(SongLevel::of_line).collect();
        Self { path, known: Mutex::new(known) }
    }

    fn known(&self) -> MutexGuard<'_, HashMap<String, SongLevel>> {
        self.known.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn get(&self, uri: &str) -> Option<SongLevel> {
        self.known().get(uri).copied()
    }

    /// Without a place on the disk it is known until the program ends.
    pub fn note(&self, uri: &str, level: SongLevel) {
        // Nobody could read such a line.
        if uri.contains(['\t', '\n', '\r']) {
            return;
        }
        // Until the line is written, so that the last one is also the newest.
        let mut known = self.known();
        if known.get(uri) != Some(&level) {
            known.insert(uri.to_owned(), level);
            let _ = self.append(&level.line(uri));
        }
    }

    fn append(&self, line: &str) -> io::Result<()> {
        if let Some(folder) = self.path.parent() {
            fs::create_dir_all(folder)?;
        }
        // In one piece: another program may add to it as well.
        OpenOptions::new().create(true).append(true).open(&self.path)?.write_all(line.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level(integrated: f32, peak: f32) -> Loudness {
        Loudness { integrated, peak }
    }

    #[test]
    fn numbers_that_cannot_be_are_left_out() {
        let good = level(-8.0, 0.5);
        let bad = [level(-60.5, 0.0), level(10.0, 0.0), level(f32::NAN, 0.0), level(-8.0, 20.0), level(-8.0, f32::NAN)];
        for bad in bad {
            assert_eq!(SongLevel::new(Some(bad), None), None);
            assert_eq!(SongLevel::new(Some(bad), Some(good)), Some(SongLevel { song: good, album: Some(good) }));
            assert_eq!(SongLevel::new(Some(good), Some(bad)), Some(SongLevel { song: good, album: None }));
        }
    }

    #[test]
    fn what_is_known_outlives_the_program() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("songs").join("loudness.tsv");
        let one = SongLevel { song: level(-5.25, -0.5), album: None };
        let two = SongLevel { album: Some(level(-7.0, 1.5)), ..one };
        let levels = Levels::open(&path);
        levels.note("a", two);
        levels.note("b", two);
        levels.note("b", two);
        levels.note("a", one);
        levels.note("a\tb", one);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "a\t-5.25\t-0.50\t-7.00\t1.50\nb\t-5.25\t-0.50\t-7.00\t1.50\na\t-5.25\t-0.50\n"
        );
        let again = Levels::open(&path);
        assert_eq!((again.get("a"), again.get("b"), again.get("c")), (Some(one), Some(two), None));
    }

    #[test]
    fn a_damaged_file_keeps_what_can_be_read_and_a_long_one_its_newer_half() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("loudness.tsv");
        fs::write(&path, b"\xff\xfe\t-5\n\t-5.00\t0.00\na\t-5.00\t0.00\tx\ty\nb\t-99\t0\nc\t-5").unwrap();
        let levels = Levels::open(&path);
        assert_eq!(levels.get("a"), Some(SongLevel { song: level(-5.0, 0.0), album: None }));
        assert!(levels.get("b").is_none() && levels.get("c").is_none());

        let many: String = (0..=LONGEST).map(|n| format!("s{n}\t-7.00\t0.00\n")).collect();
        fs::write(&path, many).unwrap();
        let levels = Levels::open(&path);
        assert!(levels.get("s0").is_none() && levels.get(&format!("s{LONGEST}")).is_some());
        assert_eq!(fs::read_to_string(&path).unwrap().lines().count(), LONGEST / 2);
    }
}
