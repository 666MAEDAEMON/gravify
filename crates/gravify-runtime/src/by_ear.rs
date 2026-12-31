//! Listens to songs on this PC, about which no server knows a tempo, a key or how loud they are from place to place.
//! What was heard is kept, so that nobody listens to a file twice. See `docs/spec/key-and-tempo.md`.

use gravify_audio::{Decoder, Reader, Step};
use gravify_beat::song::{Listener, Song, BANDS_A_SECOND};
use gravify_model::ThreeBandWaveform;
use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

/// Goes up when other values come out, and everything is listened to again.
const VERSION: u8 = 1;
const SIGN: [u8; 4] = *b"gvh\0";
/// The sign, the version, the key, room, the size and the date of the file, and the tempo.
const HEAD: usize = 32;
/// Hours of a file that is not a song but a whole night.
const LONGEST: u64 = 3;
/// Bytes on the disk. A song takes about 25 KB.
const ROOM: u64 = 200 << 20;
/// After so many new songs somebody looks whether there is still room.
const LOOK_AFTER: u32 = 100;
/// Songs in memory: the one that plays, the next one, and a transition.
const AT_HAND: usize = 4;

/// Which file, and in which state.
#[derive(Clone, Debug, PartialEq)]
pub struct File {
    pub path: PathBuf,
    pub size: u64,
    pub changed: Option<SystemTime>,
}

impl File {
    fn date(&self) -> u64 {
        let since = self.changed.and_then(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok());
        since.map_or(0, |d| d.as_nanos() as u64)
    }

    /// Says nothing about the song or the folders of this PC.
    fn name(&self) -> String {
        let hash = ring::digest::digest(&ring::digest::SHA256, self.path.as_os_str().as_encoded_bytes());
        hex::encode(&hash.as_ref()[..12])
    }
}

#[derive(Default)]
pub struct ByEar {
    /// Where it is kept. `None` keeps nothing.
    dir: Option<PathBuf>,
    /// One song at a time: whoever asks for the same one finds it ready then.
    at_hand: Mutex<VecDeque<(File, Arc<Song>)>>,
    written: AtomicU32,
}

impl ByEar {
    pub fn new(dir: Option<PathBuf>) -> Self {
        Self { dir, ..Self::default() }
    }

    /// What was heard in this file, now or before. For a thread that may wait. `None` when it cannot be played or
    /// nobody waits any more.
    pub fn hear(&self, file: &File, stop: &AtomicBool) -> Option<Arc<Song>> {
        let mut at_hand = self.at_hand.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, song)) = at_hand.iter().find(|(known, _)| known == file) {
            return Some(song.clone());
        }
        let place = self.dir.as_ref().map(|dir| dir.join(file.name()));
        let kept = place.as_ref().and_then(|place| unpack(&fs::read(place).ok()?, file));
        let song = Arc::new(match kept {
            Some(song) => song,
            None => {
                let song = listen(&file.path, stop)?;
                if let Some(place) = &place {
                    self.keep(place, &pack(&song, file));
                }
                song
            }
        });
        at_hand.truncate(AT_HAND - 1);
        at_hand.push_front((file.clone(), song.clone()));
        Some(song)
    }

    /// Without room on the disk it is listened to again the next time.
    fn keep(&self, place: &Path, data: &[u8]) {
        let Some(dir) = &self.dir else { return };
        if self.written.fetch_add(1, Relaxed).is_multiple_of(LOOK_AFTER) {
            make_room(dir, ROOM);
        }
        let _ = crate::settings::write_cache_file(place, data);
    }
}

/// Removes the songs that were heard the longest time ago.
fn make_room(dir: &Path, room: u64) {
    let entries = fs::read_dir(dir).into_iter().flatten().flatten();
    let mut all: Vec<_> =
        entries.filter_map(|e| e.metadata().ok().map(|m| (m.modified().ok(), m.len(), e.path()))).collect();
    let mut size: u64 = all.iter().map(|(_, size, _)| size).sum();
    all.sort();
    for (_, long, path) in all {
        if size <= room {
            return;
        }
        size -= long;
        let _ = fs::remove_file(path);
    }
}

/// Decodes the whole file. Makes no sound.
fn listen(path: &Path, stop: &AtomicBool) -> Option<Song> {
    let file = Reader::file(path).ok()?;
    let mut decoder = Decoder::open(&file).ok()??;
    let rate = decoder.rate();
    let (mut listener, mut out, mut left) = (Listener::new(rate, 2), Vec::new(), LONGEST * 3600 * u64::from(rate));
    while decoder.next(&mut out) == Step::Done && left > 0 {
        if stop.load(Relaxed) {
            return None;
        }
        left = left.saturating_sub(out.len() as u64 / 2);
        listener.push(&out);
        out.clear();
    }
    Some(listener.finish())
}

fn pack(song: &Song, file: &File) -> Vec<u8> {
    let key = song.key.map_or(u8::MAX, |(root, minor)| root * 2 + u8::from(minor));
    let mut out = Vec::with_capacity(HEAD + song.bands.len() * 3);
    out.extend(SIGN);
    out.extend([VERSION, key, 0, 0]);
    out.extend(file.size.to_le_bytes());
    out.extend(file.date().to_le_bytes());
    out.extend(song.bpm.unwrap_or(0.0).to_le_bytes());
    out.extend(song.bands.as_flattened());
    out
}

/// `None` when it is about another state of the file or from another version.
fn unpack(data: &[u8], file: &File) -> Option<Song> {
    let (head, bands) = data.split_first_chunk::<HEAD>()?;
    let number = |at: usize| u64::from_le_bytes(*head[at..].first_chunk().expect("inside the head"));
    let same = head[..4] == SIGN && head[4] == VERSION && number(8) == file.size && number(16) == file.date();
    let bpm = f64::from_bits(number(24));
    if !same || bands.len() % 3 != 0 {
        return None;
    }
    Some(Song {
        bpm: (bpm.is_finite() && bpm > 0.0).then_some(bpm),
        key: (head[5] < 24).then_some((head[5] / 2, head[5] % 2 == 1)),
        bands: bands.as_chunks::<3>().0.to_vec(),
    })
}

/// In the form in which the service tells it about its songs. `None` for silence.
pub fn waveform(song: &Song) -> Option<ThreeBandWaveform> {
    let band = |which: usize| song.bands.iter().map(|b| i32::from(b[which])).collect();
    let wave = ThreeBandWaveform {
        sample_rate: 44_100,
        sample_window_ms: 1000 / BANDS_A_SECOND as i32,
        lows: band(0),
        mids: band(1),
        highs: band(2),
        ..Default::default()
    };
    (wave.is_valid() && song.bands.iter().any(|b| *b != [0; 3])).then(|| wave.with_maxima())
}

/// Runs something on a thread of its own that lets everything else go first.
pub async fn aside<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tell, told) = tokio::sync::oneshot::channel();
    let run = move || {
        #[cfg(windows)]
        // SAFETY: the handle means the calling thread and needs no closing.
        unsafe {
            use windows_sys::Win32::System::Threading::*;
            SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
        }
        // A damaged file must not take more with it than this thread.
        let _ = tell.send(work());
    };
    std::thread::Builder::new().name("gravify-listen".into()).spawn(run).ok()?;
    told.await.ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Quiet tones of A minor over four seconds, 16 bits, one channel.
    fn write(path: &Path) -> File {
        let rate = 22_050u32;
        let tone = |i: u32, hz: f32| (i as f32 / rate as f32 * hz * std::f32::consts::TAU).sin();
        let sound = (0..rate * 4).map(|i| (3000.0 * (tone(i, 220.0) + tone(i, 261.63) + tone(i, 329.63))) as i16);
        let sound: Vec<u8> = sound.flat_map(i16::to_le_bytes).collect();
        let mut out = b"RIFF".to_vec();
        out.extend((sound.len() as u32 + 36).to_le_bytes());
        out.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
        out.extend([rate, rate * 2].map(u32::to_le_bytes).concat());
        out.extend(b"\x02\0\x10\0data");
        out.extend((sound.len() as u32).to_le_bytes());
        out.extend(sound);
        fs::write(path, out).unwrap();
        let meta = fs::metadata(path).unwrap();
        File { path: path.into(), size: meta.len(), changed: meta.modified().ok() }
    }

    static GO: AtomicBool = AtomicBool::new(false);

    #[test]
    fn a_file_is_heard_once_and_again_when_it_changes() {
        let home = tempfile::tempdir().unwrap();
        let (dir, path) = (home.path().join("heard"), home.path().join("a.wav"));
        let file = write(&path);
        let ear = ByEar::new(Some(dir.clone()));
        let song = ear.hear(&file, &GO).expect("a song");
        assert_eq!(song.bands.len(), 200);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);

        // Without the file nobody can listen again: this comes from memory, and after a new start from the disk.
        fs::remove_file(&path).unwrap();
        assert!(Arc::ptr_eq(&song, &ear.hear(&file, &GO).unwrap()));
        assert_eq!(*ByEar::new(Some(dir.clone())).hear(&file, &GO).unwrap(), *song);
        // Another size or another date is another song.
        let later = file.changed.map(|t| t + std::time::Duration::from_secs(2));
        for other in [File { size: file.size + 1, ..file.clone() }, File { changed: later, ..file.clone() }] {
            assert_eq!(ear.hear(&other, &GO), None);
        }
        // The names in the folder say nothing about the songs.
        let name = fs::read_dir(&dir).unwrap().next().unwrap().unwrap().file_name();
        assert!(!name.to_string_lossy().contains(".wav"));
    }

    #[test]
    fn values_come_back_as_they_were() {
        let file = File { path: "C:/a.mp3".into(), size: 7, changed: Some(SystemTime::now()) };
        for (bpm, key) in [(None, None), (Some(127.98), Some((11, true))), (Some(60.0), None), (None, Some((0, false)))]
        {
            let song = Song { bpm, key, bands: vec![[1, 2, 255]; 3] };
            let data = pack(&song, &file);
            assert_eq!(unpack(&data, &file), Some(song));
            // Half written, from another version, or something else.
            assert_eq!(unpack(&data[..data.len() - 1], &file), None);
            assert_eq!(unpack(&data[..20], &file), None);
            let mut other = data.clone();
            other[4] = VERSION + 1;
            assert_eq!(unpack(&other, &file), None);
            assert_eq!(unpack(b"hello", &file), None);
        }
    }

    #[test]
    fn nobody_waits_any_more_or_it_is_no_music() {
        let home = tempfile::tempdir().unwrap();
        let (dir, path) = (home.path().join("heard"), home.path().join("a.wav"));
        let file = write(&path);
        let ear = ByEar::new(Some(dir.clone()));
        assert_eq!(ear.hear(&file, &AtomicBool::new(true)), None);
        assert!(!dir.exists(), "half a song is not kept");
        assert!(ear.hear(&file, &GO).is_some());
        fs::write(&path, b"no music").unwrap();
        assert_eq!(ear.hear(&File { size: 8, ..file }, &GO), None);
    }

    #[test]
    fn a_folder_that_cannot_be_written_only_costs_time() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("a.wav");
        let file = write(&path);
        // There is a file where the folder should be.
        assert!(ByEar::new(Some(path)).hear(&file, &GO).is_some());
        assert!(ByEar::new(None).hear(&file, &GO).is_some());
    }

    #[test]
    fn the_oldest_make_room() {
        let home = tempfile::tempdir().unwrap();
        for (i, name) in ["c", "a", "b"].into_iter().enumerate() {
            let path = home.path().join(name);
            fs::write(&path, [0; 100]).unwrap();
            let when = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1000 + i as u64);
            fs::File::options().write(true).open(&path).unwrap().set_modified(when).unwrap();
        }
        make_room(home.path(), 300);
        assert_eq!(fs::read_dir(home.path()).unwrap().count(), 3);
        make_room(home.path(), 250);
        assert!(!home.path().join("c").exists() && home.path().join("a").exists() && home.path().join("b").exists());
    }

    #[test]
    fn silence_has_no_line() {
        assert_eq!(waveform(&Song { bands: vec![[0; 3]; 500], ..Song::default() }), None);
        let wave = waveform(&Song { bands: vec![[9, 30, 4]; 500], ..Song::default() }).unwrap();
        assert_eq!((wave.lows.len(), wave.mids[7], wave.sample_window_ms), (500, 30, 20));
    }

    #[tokio::test]
    async fn a_crash_stays_on_its_own_thread() {
        assert_eq!(aside(|| 7).await, Some(7));
        assert_eq!(aside(|| -> u8 { panic!("a damaged file") }).await, None);
    }
}
