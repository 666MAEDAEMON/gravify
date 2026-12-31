//! What it costs to ask for the names of songs that are not on this PC, as the player does for a list from another one.
//! The files are made up, lie in a folder of their own below the one that is given, and are removed at the end.
//!   wh_missing_local <folder> [files]
#[allow(dead_code)]
#[path = "../src/by_ear.rs"]
mod by_ear;
#[allow(dead_code)]
#[path = "../src/local.rs"]
mod local;
/// Nobody listens to the songs here, so nothing is kept.
mod settings {
    pub fn write_cache_file(_: &std::path::Path, _: &[u8]) -> std::io::Result<()> {
        Ok(())
    }
}

use gravify_model::{Track, Uri};
use local::LocalFiles;
use std::path::Path;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use std::time::{Duration, Instant};

/// How many the player asks for at once.
const PART: usize = 50;

/// A sound file without sound, with a title, an artist and an album.
fn wav(title: &str) -> Vec<u8> {
    let mut info = b"INFO".to_vec();
    for (key, value) in [("INAM", title), ("IART", "Band"), ("IPRD", "Record")] {
        let mut value = [value.as_bytes(), b"\0"].concat();
        info.extend(key.as_bytes());
        info.extend((value.len() as u32).to_le_bytes());
        value.resize(value.len().next_multiple_of(2), 0);
        info.extend(value);
    }
    let mut body = b"WAVEfmt ".to_vec();
    body.extend(16u32.to_le_bytes());
    body.extend([1u16, 1].map(u16::to_le_bytes).concat());
    body.extend([8000u32, 16000].map(u32::to_le_bytes).concat());
    body.extend([2u16, 16].map(u16::to_le_bytes).concat());
    body.extend(b"LIST");
    body.extend((info.len() as u32).to_le_bytes());
    body.extend(info);
    body.extend(b"data\x04\0\0\0\0\0\0\0");
    [b"RIFF", &(body.len() as u32).to_le_bytes()[..], &body].concat()
}

/// Reads of files and other calls (listing a folder is one) this program has made so far.
#[cfg(windows)]
fn calls() -> [u64; 2] {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessIoCounters, IO_COUNTERS};
    let mut found: IO_COUNTERS = unsafe { std::mem::zeroed() };
    unsafe { GetProcessIoCounters(GetCurrentProcess(), &mut found) };
    [found.ReadOperationCount, found.OtherOperationCount]
}

#[cfg(not(windows))]
fn calls() -> [u64; 2] {
    [0; 2]
}

/// As `Everything::names` of the player asks.
fn names(local: &LocalFiles, uris: &[Uri]) -> Vec<(Uri, Track)> {
    local.about(uris)
}

struct Bench {
    local: LocalFiles,
    looks: Arc<AtomicUsize>,
    /// Milliseconds each look takes longer than it does here.
    slow: Arc<AtomicU64>,
}

impl Bench {
    fn new(songs: &Path) -> Self {
        let (looks, slow) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicU64::new(0)));
        let (count, delay, songs) = (looks.clone(), slow.clone(), songs.to_path_buf());
        // The folders are asked for once in each look.
        let folders = move || {
            count.fetch_add(1, Ordering::Relaxed);
            std::thread::sleep(Duration::from_millis(delay.load(Ordering::Relaxed)));
            vec![songs.clone()]
        };
        Self { local: LocalFiles::new(Arc::new(folders)), looks, slow }
    }

    fn tell(&self, what: &str, run: impl FnOnce() -> usize) {
        let (looks, before) = (self.looks.load(Ordering::Relaxed), calls());
        let began = Instant::now();
        let found = run();
        let ms = began.elapsed().as_secs_f64() * 1e3;
        let after = calls();
        let looks = self.looks.load(Ordering::Relaxed) - looks;
        let [read, other] = [after[0] - before[0], after[1] - before[1]];
        println!("  {what:<44} {looks:>4} looks {read:>6} reads {other:>7} other calls {ms:>9.1} ms, {found} found");
    }
}

fn gone(n: usize) -> Vec<Uri> {
    (0..n).map(|i| Uri::parse(&format!("spotify:local:Else:Where:Gone+{i}:200")).unwrap()).collect()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let sizes: Vec<usize> = args.get(2).map_or(vec![100, 10_000], |n| vec![n.parse().unwrap()]);
    for n in sizes {
        let home = tempfile::Builder::new().prefix("wh_missing_local").tempdir_in(&args[1]).unwrap();
        for i in 0..n {
            let album = home.path().join(format!("Record {}", i / 12));
            std::fs::create_dir_all(&album).unwrap();
            std::fs::write(album.join(format!("{i:05}.wav")), wav(&format!("Song {i}"))).unwrap();
        }
        println!("{n} files in {} folders", n.div_ceil(12) + 1);
        let bench = Bench::new(home.path());
        let local = &bench.local;
        bench.tell("the first look, for 1 missing name", || names(local, &gone(1)).len());
        let here: Vec<Uri> = local.all().iter().take(PART).map(|i| i.content.uri().clone()).collect();
        bench.tell("50 names that are there", || names(local, &here).len());
        for missing in [0, 1, 50, 500] {
            let uris = gone(missing);
            bench.tell(&format!("{missing} missing names, 50 after 50"), || {
                uris.chunks(PART).map(|part| names(local, part).len()).sum()
            });
        }
        // The queue, what comes after it, what was before, and what another part of the window shows.
        let uris = gone(4 * PART);
        bench.tell("200 missing names, 4 x 50 at once", || {
            let start = Barrier::new(4);
            std::thread::scope(|s| {
                let ask = |part| {
                    start.wait();
                    names(local, part).len()
                };
                let all: Vec<_> = uris.chunks(PART).map(|part| s.spawn(move || ask(part))).collect();
                all.into_iter().map(|t| t.join().unwrap()).sum()
            })
        });
        bench.tell("a missing song is played (1 of them no look)", || local.find(&gone(1)[0]).into_iter().count());
        bench.slow.store(200, Ordering::Relaxed);
        bench.tell("50 missing names, a look takes 200 ms longer", || names(local, &gone(50)).len());
        bench.slow.store(0, Ordering::Relaxed);
    }
}
