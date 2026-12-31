//! Keeps the songs on this PC up to date while gravify runs: looks through their folders on a thread of its own, once
//! somebody shows such a song, and again when the folders, the settings or the files are different.

use crate::local::{is_song, LocalFiles};
use gravify_audio::folders;
use gravify_state::Event as Told;
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::BTreeSet;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Copying an album is one change, not one for every file.
const QUIET: Duration = Duration::from_millis(700);
/// Looks all the same when it does not get quiet.
const LONGEST: Duration = Duration::from_secs(5);
/// How often it is seen whether the folders are there. Nobody tells when a disk is taken away or plugged in.
const SEEN: Duration = if cfg!(test) { Duration::from_millis(300) } else { Duration::from_secs(30) };

/// How long a folder may take to say that it is there. One that says so later is looked at then.
const PATIENCE: Duration = Duration::from_secs(1);

enum Word {
    Look,
    Changed,
    /// A folder that did not answer is there by now.
    There,
    Stop,
}

pub(crate) struct LocalWatch(Sender<Word>);

impl Drop for LocalWatch {
    fn drop(&mut self) {
        let _ = self.0.send(Word::Stop);
    }
}

impl LocalWatch {
    /// `tell` hears of the first look, also when it finds nothing. Later ones are told by [`LocalFiles::tell`].
    pub fn start(
        songs: impl Deref<Target = LocalFiles> + Send + 'static,
        tell: impl Fn(Told) + Send + 'static,
    ) -> Self {
        let (tx, rx) = channel();
        let words = tx.clone();
        let run = move || {
            let there = folders::Folders::new(PATIENCE);
            let is_there = |dir: &Path| dir.is_dir();
            let mut watch = Folders { words, is_there, there, watcher: None, watched: BTreeSet::new() };
            let mut any = watch.follow(songs.folders());
            tell(Told::LocalFiles(songs.look()));
            while let Some(why) = next(&rx, any) {
                let before = watch.watched.clone();
                any = watch.follow(songs.folders());
                if why == Why::Told || watch.watched != before {
                    songs.look();
                }
            }
        };
        // Without the thread the songs stay as the pages find them.
        let _ = std::thread::Builder::new().name("gravify-local".into()).spawn(run);
        Self(tx)
    }

    /// The settings name other folders.
    pub fn look(&self) {
        let _ = self.0.send(Word::Look);
    }
}

#[derive(PartialEq)]
enum Why {
    Told,
    /// To see whether the folders are still there, or by now.
    Waited,
}

/// Waits until there is a reason to look again. `None` when nobody needs it any more.
fn next(rx: &Receiver<Word>, any: bool) -> Option<Why> {
    let first = if any { rx.recv_timeout(SEEN) } else { rx.recv().map_err(|_| RecvTimeoutError::Disconnected) };
    let mut word = match first {
        Ok(word) => word,
        Err(RecvTimeoutError::Timeout) => return Some(Why::Waited),
        Err(RecvTimeoutError::Disconnected) => return None,
    };
    let (began, mut changed) = (Instant::now(), false);
    loop {
        match word {
            Word::Stop => return None,
            Word::Look => return Some(Why::Told),
            Word::There => return Some(if changed { Why::Told } else { Why::Waited }),
            Word::Changed => changed = true,
        }
        let left = QUIET.min(LONGEST.saturating_sub(began.elapsed()));
        match rx.recv_timeout(left) {
            Ok(next) if began.elapsed() < LONGEST => word = next,
            Ok(Word::Stop) => return None,
            _ => return Some(Why::Told),
        }
    }
}

struct Folders {
    words: Sender<Word>,
    is_there: fn(&Path) -> bool,
    /// Whether each of them is, and whether it was not when it was asked.
    there: Arc<folders::Folders<(bool, bool)>>,
    watcher: Option<RecommendedWatcher>,
    watched: BTreeSet<PathBuf>,
}

impl Folders {
    fn there(&self, folders: &[PathBuf]) -> BTreeSet<PathBuf> {
        let (began, words, is_there, before) = (Instant::now(), self.words.clone(), self.is_there, self.known());
        // Only what is new, or a drive that always takes so long would be asked again and again without a pause.
        let came = move |there: &[(bool, bool)]| {
            if there == [(true, true)] && began.elapsed() > PATIENCE {
                let _ = words.send(Word::There);
            }
        };
        self.there.look(folders, move |dir, _| Some(vec![(is_there(dir), !before.contains(dir))]), came);
        self.known()
    }

    fn known(&self) -> BTreeSet<PathBuf> {
        self.there.found().into_iter().filter(|(_, there)| there[0].0).map(|(dir, _)| dir).collect()
    }

    /// Watches those of these folders that are there, and no others. Says whether the settings name any.
    fn follow(&mut self, folders: Vec<PathBuf>) -> bool {
        let any = !folders.is_empty();
        let there = self.there(&folders);
        if there.is_empty() {
            (self.watcher, self.watched) = (None, BTreeSet::new());
            return any;
        }
        if self.watcher.is_none() {
            let words = self.words.clone();
            let heard = move |event: notify::Result<Event>| {
                if event.map_or(true, |event| matters(&event)) {
                    let _ = words.send(Word::Changed);
                }
            };
            self.watcher = notify::recommended_watcher(heard).ok();
        }
        let Some(watcher) = &mut self.watcher else { return any };
        for gone in self.watched.difference(&there) {
            let _ = watcher.unwatch(gone);
        }
        self.watched.retain(|dir| there.contains(dir));
        for new in &there {
            if !self.watched.contains(new) && watcher.watch(new, RecursiveMode::Recursive).is_ok() {
                self.watched.insert(new.clone());
            }
        }
        any
    }
}

/// Another program may write its own files beside the songs all the time.
fn matters(event: &Event) -> bool {
    let song = |path: &PathBuf| is_song(path) || !path.is_file();
    !matches!(event.kind, EventKind::Access(_)) && (event.paths.is_empty() || event.paths.iter().any(song))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// A song, a renamed one, one that is deleted, and another folder arrive without anybody asking for a page.
    #[test]
    fn what_changes_in_the_folders_is_told() {
        let (one, two) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let folders = Arc::new(Mutex::new(vec![one.path().to_path_buf()]));
        let now = folders.clone();
        let files = Arc::new(LocalFiles::new(Arc::new(move || now.lock().unwrap().clone())));
        let (tx, rx) = channel();
        let later = Mutex::new(tx.clone());
        files.tell(move |songs| _ = later.lock().unwrap().send(songs.len()));
        std::fs::write(two.path().join("b.mp3"), "no music").unwrap();
        let first = move |told| {
            let Told::LocalFiles(songs) = told else { panic!("something else") };
            tx.send(songs.len()).unwrap();
        };
        let watch = LocalWatch::start(files, first);
        let told = || rx.recv_timeout(Duration::from_secs(20));
        assert_eq!(told(), Ok(0), "also when there is nothing");
        std::fs::write(one.path().join("notes.txt"), "no song").unwrap();
        std::fs::write(one.path().join("a.mp3"), "no music").unwrap();
        assert_eq!(told(), Ok(1));
        folders.lock().unwrap().push(two.path().to_path_buf());
        watch.look();
        assert_eq!(told(), Ok(2));
        std::fs::remove_file(one.path().join("a.mp3")).unwrap();
        assert_eq!(told(), Ok(1));
        folders.lock().unwrap().clear();
        watch.look();
        assert_eq!(told(), Ok(0));
        drop(watch);
        // The thread ends and lets go of the files, and with them of the last sender.
        assert_eq!(told(), Err(RecvTimeoutError::Disconnected));
    }

    /// The first look does not wait for a folder that does not answer, and it is followed as soon as it does.
    #[test]
    fn a_folder_that_does_not_answer_is_followed_when_it_does() {
        let (dead, live) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let folders = [dead.path().to_path_buf(), live.path().to_path_buf()];
        let (words, told) = channel();
        let there = folders::Folders::new(PATIENCE);
        let (answer, waits) = channel::<()>();
        let (waits, late) = (Mutex::new(waits), words.clone());
        let search = move |_: &std::path::Path, _: &folders::Sign| {
            waits.lock().unwrap().recv().ok()?;
            Some(vec![(true, true)])
        };
        there.look(&folders[..1], search, move |_| _ = late.send(Word::There));
        let is_there = |dir: &Path| dir.is_dir();
        let mut watch = Folders { words, is_there, there, watcher: None, watched: BTreeSet::new() };
        assert!(watch.follow(folders.to_vec()));
        assert_eq!(watch.watched, BTreeSet::from([folders[1].clone()]));
        answer.send(()).unwrap();
        assert!(matches!(told.recv_timeout(Duration::from_secs(20)), Ok(Word::There)));
        watch.follow(folders.to_vec());
        assert_eq!(watch.watched, BTreeSet::from(folders));
    }

    /// Its first answer is news. After that it is asked every 30 s like the others, and not without a pause.
    #[test]
    fn a_drive_that_always_takes_long_is_not_asked_without_a_pause() {
        let folder = tempfile::tempdir().unwrap();
        let (words, told) = channel();
        let is_there = |_: &Path| {
            std::thread::sleep(PATIENCE + PATIENCE / 5);
            true
        };
        let there = folders::Folders::new(PATIENCE);
        let mut watch = Folders { words, is_there, there, watcher: None, watched: BTreeSet::new() };
        watch.follow(vec![folder.path().to_path_buf()]);
        assert!(matches!(told.recv_timeout(Duration::from_secs(20)), Ok(Word::There)));
        watch.follow(vec![folder.path().to_path_buf()]);
        assert_eq!(watch.watched.len(), 1);
        assert!(told.recv_timeout(PATIENCE * 2).is_err());
    }

    #[test]
    fn a_change_is_not_forgotten_when_a_folder_answers_meanwhile() {
        let (words, told) = channel();
        for (all, why) in [(vec![Word::Changed, Word::There], Why::Told), (vec![Word::There], Why::Waited)] {
            all.into_iter().for_each(|word| words.send(word).unwrap());
            assert!(next(&told, true) == Some(why));
        }
    }

    /// As when a disk is unplugged: the folder is gone at once and the system says nothing about it.
    #[test]
    fn a_folder_that_disappears_without_a_word_is_missed_and_seen_again() {
        let home = tempfile::tempdir().unwrap();
        let (music, away) = (home.path().join("music"), home.path().join("away"));
        std::fs::create_dir(&music).unwrap();
        std::fs::write(music.join("a.mp3"), "no music").unwrap();
        let folder = music.clone();
        let files = Arc::new(LocalFiles::new(Arc::new(move || vec![folder.clone()])));
        let (tx, rx) = channel();
        files.tell(move |songs| _ = tx.send(songs.len()));
        let _watch = LocalWatch::start(files, |_| {});
        let told = || rx.recv_timeout(Duration::from_secs(20));
        assert_eq!(told(), Ok(1));
        std::fs::rename(&music, &away).unwrap();
        assert_eq!(told(), Ok(0));
        std::fs::rename(&away, &music).unwrap();
        assert_eq!(told(), Ok(1));
        std::fs::write(music.join("b.mp3"), "no music").unwrap();
        assert_eq!(told(), Ok(2), "it is followed again");
    }
}
