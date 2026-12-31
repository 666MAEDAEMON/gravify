//! Songs that lie on this PC, found by their `spotify:local:` address.
//!
//! The address holds artist, album, title and seconds, but no path. So the folders of the settings are searched once
//! somebody wants to hear such a song, and again when one is not found.

use crate::deck::Playback;
use crate::own::{Shelf, ShelfOpen};
use gravify_api::Offer;
use gravify_audio::folders::{Folders, Sign};
use gravify_audio::stream::{Later, Notify};
use gravify_audio::{tags, Media, Reader};
use gravify_model::{local::Address, AlbumRef, ArtistRef, LocalSongs, Track, Uri, UriKind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const ENDINGS: [&str; 7] = ["mp3", "m4a", "mp4", "aac", "flac", "ogg", "wav"];
/// Folders in folders.
const DEEPEST: usize = 12;
/// A song that is not there is not searched for again and again.
const CALM: Duration = Duration::from_secs(30);

/// A folder that says nothing for so long, as on a network drive that is gone, is not waited for.
const PATIENCE: Duration = Duration::from_secs(3);

#[derive(Default)]
struct Index {
    songs: LocalSongs,
    /// Of each song.
    paths: Vec<Arc<Path>>,
}

struct Files {
    found: Arc<Folders<(Track, Arc<Path>)>>,
    index: Mutex<Index>,
    /// When which folders were read last.
    read: Mutex<Option<(Vec<String>, Instant)>>,
    /// Held while they are.
    reads: Mutex<()>,
}

impl Default for Files {
    fn default() -> Self {
        Self { found: Folders::new(PATIENCE), index: Mutex::default(), read: Mutex::default(), reads: Mutex::default() }
    }
}

#[derive(Default)]
pub struct LocalFiles {
    /// From the settings. `None` when local files are switched off.
    folders: Mutex<Option<Vec<String>>>,
    files: Arc<Files>,
}

impl Files {
    fn add(folder: &Path, depth: usize, sign: &Sign, found: &mut Vec<(Track, Arc<Path>)>) {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            sign.alive();
            let (path, Ok(kind)) = (entry.path(), entry.file_type()) else { continue };
            // Links are not followed, so nothing is read twice.
            if kind.is_dir() && depth < DEEPEST {
                Self::add(&path, depth + 1, sign, found);
            }
            let ending = path.extension().and_then(|e| e.to_str()).map(str::to_lowercase);
            if !kind.is_file() || !ending.is_some_and(|e| ENDINGS.contains(&e.as_str())) {
                continue;
            }
            let Some(tags) = Reader::file(&path).ok().and_then(|file| tags::read(&file)) else { continue };
            let stem = path.file_stem().unwrap_or_default().to_string_lossy();
            let title = if tags.title.is_empty() { &*stem } else { &tags.title };
            let track = Track {
                name: title.into(),
                artists: [ArtistRef { name: tags.artist.as_str().into(), ..Default::default() }].into(),
                album: Some(AlbumRef { name: tags.album.as_str().into(), ..Default::default() }),
                duration_ms: tags.seconds * 1000,
                ..Track::default()
            };
            found.push((track, path.into()));
        }
    }

    /// Puts together what is known of the folders.
    fn fill(&self) {
        let mut index = lock(&self.index);
        let all = self.found.found();
        let (songs, paths): (Vec<_>, _) = all.iter().flat_map(|(_, songs)| songs.iter().cloned()).unzip();
        *index = Index { songs: LocalSongs::new(songs), paths };
    }

    fn known(&self, song: &Uri) -> Option<PathBuf> {
        let index = lock(&self.index);
        let there: Vec<_> = index.songs.find(song).into_iter().map(|at| index.paths[at].clone()).collect();
        drop(index);
        there.into_iter().find(|p| p.is_file()).map(|p| p.to_path_buf())
    }

    fn find(self: &Arc<Self>, folders: &[String], song: &Uri) -> Option<PathBuf> {
        let same = lock(&self.read).as_ref().is_some_and(|(of, _)| of == folders);
        if same {
            if let Some(path) = self.known(song) {
                return Some(path);
            }
        }
        let one = lock(&self.reads);
        let calm = |(of, at): &(Vec<String>, Instant)| of == folders && at.elapsed() < CALM;
        if !lock(&self.read).as_ref().is_some_and(calm) {
            let (began, this) = (Instant::now(), self.clone());
            let search = |folder: &Path, sign: &Sign| {
                let mut found = Vec::new();
                Self::add(folder, 0, sign, &mut found);
                Some(found)
            };
            let came = move |_: &[(Track, Arc<Path>)]| {
                if began.elapsed() > PATIENCE {
                    this.fill();
                }
            };
            self.found.look(&folders.iter().map(PathBuf::from).collect::<Vec<_>>(), search, came);
            self.fill();
            *lock(&self.read) = Some((folders.to_vec(), Instant::now()));
        }
        drop(one);
        self.known(song)
    }
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(|e| e.into_inner())
}

impl Shelf for LocalFiles {
    fn open(&self, item: &Uri, _: Notify, _: Option<&Offer>) -> Option<Later<ShelfOpen>> {
        if item.kind() != UriKind::Local {
            return None;
        }
        let folders = lock(&self.folders).clone();
        let (files, song) = (self.files.clone(), item.clone());
        Some(Box::pin(async move {
            let Some(folders) = folders else { return ShelfOpen::Failed("local files are switched off".into()) };
            if Address::of(&song).is_none() {
                return ShelfOpen::Failed("this is no address of a local file".into());
            }
            let search = move || {
                let path = files.find(&folders, &song).ok_or("the file was not found")?;
                Reader::file(path).map_err(|e| e.to_string())
            };
            match tokio::task::spawn_blocking(search).await {
                Ok(Ok(reader)) => ShelfOpen::Found(Media { measure: true, ..reader.into() }),
                Ok(Err(err)) => ShelfOpen::Failed(err),
                Err(err) => ShelfOpen::Failed(err.to_string()),
            }
        }))
    }

    fn apply(&self, playback: &Playback) {
        *lock(&self.folders) = playback.local_folders.clone();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TAGS: &str = "spotify:local:%C3%87a%C4%9Fr%C4%B1+%26+Co:A%3A+B:Ses+100%25:1";

    fn data(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../gravify-audio/tests/data").join(name)
    }

    fn uri(text: &str) -> Uri {
        text.parse().unwrap()
    }

    async fn play(files: &LocalFiles, text: &str) -> Result<Media, String> {
        match files.open(&uri(text), Arc::new(|| {}), None).unwrap().await {
            ShelfOpen::Found(media) => Ok(media),
            ShelfOpen::Pass(_) => Err("not here".into()),
            ShelfOpen::Failed(err) => Err(err),
        }
    }

    #[tokio::test]
    async fn files_are_found_by_their_tags_or_their_name() {
        let dir = tempfile::tempdir().unwrap();
        let deep = dir.path().join("a/b");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::copy(data("tags.flac"), deep.join("1.FLAC")).unwrap();
        std::fs::write(deep.join("broken.mp3"), "this is no song").unwrap();
        let files = LocalFiles::default();
        assert!(play(&files, TAGS).await.is_err(), "switched off");
        let folders = Some(vec![dir.path().to_string_lossy().into_owned()]);
        files.apply(&Playback { local_folders: folders, ..Playback::default() });
        assert!(play(&files, TAGS).await.unwrap().measure);
        assert!(play(&files, "spotify:local:::sweep:17").await.is_err());

        // A file that came later is found, but not at once: the folders were just read.
        std::fs::copy(data("sweep.mp3"), dir.path().join("Sweep.mp3")).unwrap();
        assert!(play(&files, "spotify:local:::sweep:17").await.is_err());
        *lock(&files.files.read) = None;
        assert!(play(&files, "spotify:local:::sweep:17").await.is_ok());
        assert!(play(&files, "spotify:local:::sweep:90").await.is_err(), "another length is another song");
        assert!(files.open(&Uri::track("x"), Arc::new(|| {}), None).is_none());
    }

    /// As a network drive that is gone: whoever asks for the folder waits for a long time.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_folder_that_does_not_answer_holds_up_no_other() {
        let (dead, live) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        std::fs::copy(data("tags.flac"), live.path().join("1.flac")).unwrap();
        let files = LocalFiles::default();
        let (answer, waits) = std::sync::mpsc::channel::<()>();
        let (waits, found, at) = (Mutex::new(waits), files.files.found.clone(), dead.path().to_path_buf());
        let search = move |_: &Path, _: &Sign| {
            let _ = lock(&waits).recv();
            None
        };
        tokio::task::spawn_blocking(move || found.look(&[at], search, |_| {})).await.unwrap();
        let folders = [&dead, &live].map(|dir| dir.path().to_string_lossy().into_owned());
        files.apply(&Playback { local_folders: Some(folders.to_vec()), ..Playback::default() });
        let began = Instant::now();
        assert!(play(&files, TAGS).await.is_ok());
        assert!(began.elapsed() < Duration::from_secs(2), "{:?}", began.elapsed());
        drop(answer);
    }
}
