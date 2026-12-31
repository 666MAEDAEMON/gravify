//! The folder of the songs that were played, as `docs/spec/audio.md`, section 3.2, describes it. Another player reads and
//! writes it too, so names, contents and what goes first are fixed. `cache.rs` is for files that are ours alone.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

/// Whoever wrote a file that did not change for so long is gone.
const LEFT_BEHIND: Duration = Duration::from_secs(60 * 60);
/// Less than this is not a song.
const LEAST: u64 = 64;
/// The format of a song that has none beside it.
const USUAL: u32 = 1;

#[derive(Clone, Debug)]
pub struct Songs {
    dir: PathBuf,
    /// The same for every copy.
    limit: Arc<AtomicU64>,
}

/// The two files of a song in one quality.
struct Place {
    song: PathBuf,
    /// The number of its format.
    about: PathBuf,
}

impl Songs {
    /// Touches nothing on the disk.
    pub fn new(dir: impl Into<PathBuf>, limit: u64) -> Self {
        Self { dir: dir.into(), limit: Arc::new(limit.into()) }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Without an ending.
    fn name(uri: &str, quality: &str) -> String {
        let id = uri.strip_prefix("spotify:track:").unwrap_or(uri);
        id.replace(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_', "_") + "." + quality
    }

    fn places<'a>(&'a self, uri: &'a str, qualities: &'a [&str]) -> impl Iterator<Item = Place> + 'a {
        let place = |name: String| Place {
            song: self.dir.join(format!("{name}.ogg")),
            about: self.dir.join(format!("{name}.fmt")),
        };
        qualities.iter().map(move |quality| place(Self::name(uri, quality)))
    }

    /// The song in the first of these qualities that is there, and the number of its format. The file can be read to its
    /// end even when it loses its place meanwhile.
    pub fn open(&self, uri: &str, qualities: &[&str]) -> Option<(u32, File)> {
        let whole = |file: &File| file.metadata().is_ok_and(|about| about.len() >= LEAST);
        for place in self.places(uri, qualities) {
            let Some(file) = File::open(&place.song).ok().filter(whole) else { continue };
            let number = fs::read_to_string(&place.about).unwrap_or_default();
            return Some((number.trim().parse().unwrap_or(USUAL), file));
        }
        None
    }

    /// It was used just now, so it goes last.
    pub fn touch(&self, uri: &str, qualities: &[&str]) {
        // To append is the least that allows a change of the time, and nothing is written.
        let open = |place: Place| OpenOptions::new().append(true).open(place.song);
        for song in self.places(uri, qualities).filter_map(|place| open(place).ok()) {
            let _ = song.set_modified(SystemTime::now());
        }
    }

    pub fn remove(&self, uri: &str, qualities: &[&str]) {
        for place in self.places(uri, qualities) {
            let _ = (fs::remove_file(place.song), fs::remove_file(place.about));
        }
    }

    /// Room for a song that arrives now. Nobody sees it before [`Arrival::keep`].
    pub fn begin(&self, uri: &str, format: u32, quality: &str) -> io::Result<Arrival> {
        static NUMBER: AtomicU64 = AtomicU64::new(0);
        let (process, number) = (std::process::id(), NUMBER.fetch_add(1, Ordering::Relaxed));
        let name = Self::name(uri, quality);
        fs::create_dir_all(&self.dir)?;
        let unfinished = |ending| self.dir.join(format!("{name}.{process}-{number}.{ending}"));
        let unfinished = Place { song: unfinished("tmp"), about: unfinished("fmt.tmp") };
        let file = File::options().read(true).write(true).create(true).truncate(true).open(&unfinished.song)?;
        let finished = self.places(uri, &[quality]).next().expect("one for each quality");
        Ok(Arrival { songs: self.clone(), file, unfinished, finished, format })
    }

    /// Holds from now on. What is too much already stays until [`Songs::make_room`] or the next song.
    pub fn set_limit(&self, bytes: u64) {
        self.limit.store(bytes, Ordering::Relaxed);
    }

    /// Removes what is too much, the songs played longest ago first. Reads the folder.
    pub fn make_room(&self) {
        let mut songs = Vec::new();
        for entry in fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let (path, Ok(about)) = (entry.path(), entry.metadata()) else { continue };
            let used = about.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            match path.extension().and_then(|ending| ending.to_str()) {
                Some("ogg") => songs.push((used, about.len(), path)),
                Some("tmp") if used.elapsed().unwrap_or_default() > LEFT_BEHIND => drop(fs::remove_file(path)),
                _ => {}
            }
        }
        let all = songs.iter().map(|(_, len, _)| u128::from(*len)).sum::<u128>();
        let mut too_much = all.saturating_sub(self.limit.load(Ordering::Relaxed).into());
        songs.sort_by_key(|(used, ..)| *used);
        let mut oldest = songs.into_iter();
        while too_much > 0 {
            let Some((_, len, song)) = oldest.next() else { return };
            // One that somebody holds on to takes its room, so the next one has to go for it.
            if fs::remove_file(&song).is_ok() {
                too_much = too_much.saturating_sub(len.into());
                let _ = fs::remove_file(song.with_extension("fmt"));
            }
        }
    }
}

/// A song that is being written. It goes away again unless it is kept.
pub struct Arrival {
    songs: Songs,
    file: File,
    unfinished: Place,
    finished: Place,
    format: u32,
}

impl Arrival {
    /// For writing it and for reading it at the same time. Works on after it was kept.
    pub fn file(&self) -> io::Result<File> {
        self.file.try_clone()
    }

    /// It is whole. Its format is there before anybody can see the song.
    pub fn keep(self) -> io::Result<()> {
        fs::write(&self.unfinished.about, self.format.to_string())?;
        fs::rename(&self.unfinished.about, &self.finished.about)?;
        fs::rename(&self.unfinished.song, &self.finished.song)?;
        self.songs.make_room();
        Ok(())
    }
}

impl Drop for Arrival {
    fn drop(&mut self) {
        let _ = (fs::remove_file(&self.unfinished.song), fs::remove_file(&self.unfinished.about));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    const HIGH: &[&str] = &["high"];

    fn put(songs: &Songs, uri: &str, bytes: usize) {
        let arrival = songs.begin(uri, 2, "high").unwrap();
        arrival.file().unwrap().write_all(&vec![1; bytes]).unwrap();
        arrival.keep().unwrap();
    }

    fn age(path: &Path, seconds: u64) {
        let file = OpenOptions::new().append(true).open(path).unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(seconds)).unwrap();
    }

    fn names(songs: &Songs) -> Vec<String> {
        let mut names: Vec<_> =
            fs::read_dir(songs.dir()).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }

    #[test]
    fn a_song_shows_up_when_it_is_whole() {
        let dir = tempfile::tempdir().unwrap();
        let songs = Songs::new(dir.path().join("deep"), 1 << 20);
        let arrival = songs.begin("spotify:track:Ab1", 22, "lossless").unwrap();
        arrival.file().unwrap().write_all(&[5; 100]).unwrap();
        assert!(songs.open("spotify:track:Ab1", &["lossless"]).is_none());
        let mut reader = arrival.file().unwrap();
        arrival.keep().unwrap();
        assert_eq!(names(&songs), ["Ab1.lossless.fmt", "Ab1.lossless.ogg"]);
        assert_eq!(fs::read(songs.dir().join("Ab1.lossless.fmt")).unwrap(), b"22");
        assert!(songs.open("spotify:track:Ab1", HIGH).is_none());
        assert_eq!(songs.open("spotify:track:Ab1", &["high", "lossless"]).unwrap().0, 22);
        // Whoever reads it is not disturbed.
        songs.remove("spotify:track:Ab1", &["high", "lossless"]);
        io::Seek::rewind(&mut reader).unwrap();
        let mut read = Vec::new();
        reader.read_to_end(&mut read).unwrap();
        assert_eq!((read, names(&songs).len()), (vec![5; 100], 0));

        drop(songs.begin("spotify:episode:x/y", 1, "high").unwrap());
        assert!(names(&songs).is_empty(), "what did not arrive whole leaves nothing");
        put(&songs, "spotify:episode:x/y", 63);
        assert!(songs.open("spotify:episode:x/y", HIGH).is_none(), "too short");
        assert_eq!(names(&songs), ["spotify_episode_x_y.high.fmt", "spotify_episode_x_y.high.ogg"]);
    }

    /// As when the disk is full: what was begun must not stay.
    #[test]
    fn a_song_that_cannot_be_kept_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let songs = Songs::new(dir.path(), 1 << 20);
        let arrival = songs.begin("a", 2, "high").unwrap();
        fs::create_dir(dir.path().join("a.high.fmt")).unwrap();
        assert!(arrival.keep().is_err());
        assert_eq!(names(&songs), ["a.high.fmt"]);
    }

    #[test]
    fn what_was_played_longest_ago_goes_first_and_nothing_else_does() {
        let dir = tempfile::tempdir().unwrap();
        let songs = Songs::new(dir.path(), 1000);
        for (id, seconds) in [("a", 300), ("b", 200)] {
            put(&songs, id, 400);
            age(&dir.path().join(format!("{id}.high.ogg")), seconds);
        }
        for (other, seconds) in [("levels.tsv", 90_000), ("old.high.1-1.tmp", 7200), ("new.high.1-2.tmp", 3000)] {
            fs::write(dir.path().join(other), [0; 5000]).unwrap();
            age(&dir.path().join(other), seconds);
        }
        songs.touch("a", &["high", "low"]);
        put(&songs, "c", 400);
        assert_eq!(
            names(&songs),
            ["a.high.fmt", "a.high.ogg", "c.high.fmt", "c.high.ogg", "levels.tsv", "new.high.1-2.tmp"]
        );
        age(&dir.path().join("a.high.ogg"), 10);
        songs.clone().set_limit(500);
        songs.make_room();
        assert!(songs.open("a", HIGH).is_none() && songs.open("c", HIGH).is_some());
        put(&songs, "d", 600);
        assert!(songs.open("d", HIGH).is_none(), "larger than all the room there is");
    }

    #[test]
    fn a_format_that_cannot_be_read_is_the_usual_one() {
        let dir = tempfile::tempdir().unwrap();
        let songs = Songs::new(dir.path(), 1 << 20);
        put(&songs, "a", 100);
        for broken in [&b"x"[..], b"", b"\xff", b" 16\n"] {
            fs::write(dir.path().join("a.high.fmt"), broken).unwrap();
            assert_eq!(songs.open("a", HIGH).unwrap().0, if broken.len() > 2 { 16 } else { 1 });
        }
        fs::remove_file(dir.path().join("a.high.fmt")).unwrap();
        assert_eq!(songs.open("a", HIGH).unwrap().0, 1);
    }
}
