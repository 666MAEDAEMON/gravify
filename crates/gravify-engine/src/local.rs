//! Songs that lie on this PC, found by their `spotify:local:` address.
//!
//! The address holds artist, album, title and seconds, but no path. So the folders of the settings are searched once
//! somebody wants to hear such a song, and again when one is not found.

use crate::deck::Playback;
use crate::own::{Shelf, ShelfOpen};
use gravify_api::Offer;
use gravify_audio::stream::{Later, Notify};
use gravify_audio::{tags, Media, Reader};
use gravify_model::{local::Address, AlbumRef, ArtistRef, LocalSongs, Track, Uri, UriKind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const ENDINGS: [&str; 7] = ["mp3", "m4a", "mp4", "aac", "flac", "ogg", "wav"];
/// Folders in folders.
const DEEPEST: usize = 12;
/// A song that is not there is not searched for again and again.
const CALM: Duration = Duration::from_secs(30);

#[derive(Default)]
struct Index {
    songs: LocalSongs,
    /// Of each song.
    paths: Vec<PathBuf>,
    folders: Vec<String>,
    read: Option<Instant>,
}

#[derive(Default)]
pub struct LocalFiles {
    /// From the settings. `None` when local files are switched off.
    folders: Mutex<Option<Vec<String>>>,
    index: Arc<Mutex<Index>>,
}

impl Index {
    fn add(folder: &Path, depth: usize, found: &mut Vec<(Track, PathBuf)>) {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let (path, Ok(kind)) = (entry.path(), entry.file_type()) else { continue };
            // Links are not followed, so nothing is read twice.
            if kind.is_dir() && depth < DEEPEST {
                Self::add(&path, depth + 1, found);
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
            found.push((track, path));
        }
    }

    fn find(&mut self, folders: &[String], song: &Uri) -> Option<PathBuf> {
        for _ in 0..2 {
            let mut there = self.songs.find(song).into_iter().map(|at| &self.paths[at]);
            if let Some(path) = there.find(|p| self.folders == folders && p.is_file()) {
                return Some(path.clone());
            }
            if self.folders == folders && self.read.is_some_and(|t| t.elapsed() < CALM) {
                return None;
            }
            let mut found = Vec::new();
            for folder in folders {
                Self::add(Path::new(folder), 0, &mut found);
            }
            let (songs, paths): (Vec<_>, _) = found.into_iter().unzip();
            *self =
                Self { songs: LocalSongs::new(songs), paths, folders: folders.to_vec(), read: Some(Instant::now()) };
        }
        None
    }
}

impl Shelf for LocalFiles {
    fn open(&self, item: &Uri, _: Notify, _: Option<&Offer>) -> Option<Later<ShelfOpen>> {
        if item.kind() != UriKind::Local {
            return None;
        }
        let folders = self.folders.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let (index, song) = (self.index.clone(), item.clone());
        Some(Box::pin(async move {
            let Some(folders) = folders else { return ShelfOpen::Failed("local files are switched off".into()) };
            if Address::of(&song).is_none() {
                return ShelfOpen::Failed("this is no address of a local file".into());
            }
            let search = move || {
                let mut index = index.lock().unwrap_or_else(|e| e.into_inner());
                let path = index.find(&folders, &song).ok_or("the file was not found")?;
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
        *self.folders.lock().unwrap_or_else(|e| e.into_inner()) = playback.local_folders.clone();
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
        files.index.lock().unwrap().read = None;
        assert!(play(&files, "spotify:local:::sweep:17").await.is_ok());
        assert!(play(&files, "spotify:local:::sweep:90").await.is_err(), "another length is another song");
        assert!(files.open(&Uri::track("x"), Arc::new(|| {}), None).is_none());
    }
}
