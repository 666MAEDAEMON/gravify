//! Files on disk, kept as they came from the server: what is encrypted there is encrypted here. Keys are never written.
//!
//! A finished file is the data, a checksum for every piece, and a footer. While it is being loaded it has a name of its
//! own, and takes the final one only when it is complete.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::SystemTime;

/// Bytes that are loaded, checked and kept together.
pub const PIECE: usize = 128 * 1024;

const MAGIC: &[u8; 8] = b"GRAVAUD1";
const FOOTER: u64 = 24;
const PART: &str = "part";

static NUMBER: AtomicU64 = AtomicU64::new(0);

pub(crate) fn pieces(len: u64) -> usize {
    len.div_ceil(PIECE as u64) as usize
}

pub(crate) fn piece_len(len: u64, piece: usize) -> usize {
    (len - piece as u64 * PIECE as u64).min(PIECE as u64) as usize
}

#[cfg(windows)]
fn read_at(file: &File, mut buf: &mut [u8], mut at: u64) -> io::Result<()> {
    use std::os::windows::fs::FileExt;
    while !buf.is_empty() {
        let n = file.seek_read(buf, at)?;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        (buf, at) = (&mut buf[n..], at + n as u64);
    }
    Ok(())
}

#[cfg(windows)]
fn write_at(file: &File, mut buf: &[u8], mut at: u64) -> io::Result<()> {
    use std::os::windows::fs::FileExt;
    while !buf.is_empty() {
        let n = file.seek_write(buf, at)?;
        (buf, at) = (&buf[n..], at + n as u64);
    }
    Ok(())
}

#[cfg(unix)]
fn read_at(file: &File, buf: &mut [u8], at: u64) -> io::Result<()> {
    std::os::unix::fs::FileExt::read_exact_at(file, buf, at)
}

#[cfg(unix)]
fn write_at(file: &File, buf: &[u8], at: u64) -> io::Result<()> {
    std::os::unix::fs::FileExt::write_all_at(file, buf, at)
}

#[derive(Clone, Debug)]
pub struct Cache {
    dir: PathBuf,
    limit: u64,
}

impl Cache {
    /// Also removes what an earlier run left unfinished.
    pub fn new(dir: impl Into<PathBuf>, limit: u64) -> io::Result<Self> {
        let dir = dir.into();
        fs::create_dir_all(&dir)?;
        for entry in fs::read_dir(&dir)?.flatten() {
            if entry.path().extension().is_some_and(|e| e == PART) {
                let _ = fs::remove_file(entry.path());
            }
        }
        let cache = Self { dir, limit };
        cache.make_room();
        Ok(cache)
    }

    fn path(&self, name: &str) -> Option<PathBuf> {
        let safe = !name.is_empty() && name.len() <= 128 && name.bytes().all(|b| b.is_ascii_alphanumeric());
        safe.then(|| self.dir.join(name))
    }

    /// A complete file. One that is damaged is removed and has to be loaded again.
    pub(crate) fn open(&self, name: &str) -> Option<Store> {
        let path = self.path(name)?;
        let file = OpenOptions::new().read(true).write(true).open(&path).ok()?;
        let Some((len, sums)) = read_footer(&file) else {
            drop(file);
            let _ = fs::remove_file(&path);
            return None;
        };
        let _ = file.set_modified(SystemTime::now());
        Some(Store { file: Arc::new(file), path, sums: sums.into_iter().map(Some).collect(), len, home: None })
    }

    /// Room for a file that is about to be loaded.
    pub(crate) fn create(&self, name: &str, len: u64) -> Option<Store> {
        if len + pieces(len) as u64 * 4 + FOOTER > self.limit {
            return None;
        }
        let home = self.path(name)?;
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let path = self.dir.join(format!("{name}-{}-{number}.{PART}", std::process::id()));
        let file = OpenOptions::new().read(true).write(true).create_new(true).open(&path).ok()?;
        let home = Some(Home { path: home, cache: self.clone() });
        Some(Store { file: Arc::new(file), path, sums: vec![None; pieces(len)], len, home })
    }

    /// Removes the files that were used least recently until the rest fits.
    fn make_room(&self) {
        let Ok(entries) = fs::read_dir(&self.dir) else { return };
        let mut files: Vec<(SystemTime, u64, PathBuf)> = entries
            .flatten()
            .filter(|e| e.path().extension().is_none())
            .filter_map(|e| {
                let about = e.metadata().ok().filter(|m| m.is_file())?;
                Some((about.modified().ok()?, about.len(), e.path()))
            })
            .collect();
        files.sort();
        let mut sum: u64 = files.iter().map(|f| f.1).sum();
        for (_, len, path) in files {
            if sum <= self.limit {
                break;
            }
            if fs::remove_file(path).is_ok() {
                sum -= len;
            }
        }
    }
}

fn read_footer(file: &File) -> Option<(u64, Vec<u32>)> {
    let size = file.metadata().ok()?.len();
    let mut footer = [0; FOOTER as usize];
    read_at(file, &mut footer, size.checked_sub(FOOTER)?).ok()?;
    let len = u64::from_le_bytes(footer[8..16].try_into().ok()?);
    let sum = u32::from_le_bytes(footer[16..20].try_into().ok()?);
    let table = pieces(len).checked_mul(4)?;
    if &footer[..8] != MAGIC || len.checked_add(table as u64)?.checked_add(FOOTER)? != size {
        return None;
    }
    let mut sums = vec![0; table];
    read_at(file, &mut sums, len).ok()?;
    if crc32fast::hash(&sums) != sum {
        return None;
    }
    Some((len, sums.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect()))
}

#[derive(Clone, Debug)]
struct Home {
    path: PathBuf,
    cache: Cache,
}

/// The pieces of one file.
#[derive(Debug)]
pub(crate) struct Store {
    file: Arc<File>,
    path: PathBuf,
    sums: Vec<Option<u32>>,
    len: u64,
    /// Where it goes when it is complete. `None` if it is there already.
    home: Option<Home>,
}

/// A piece that is to be written without holding a lock.
pub(crate) struct PieceWriter {
    file: Arc<File>,
    piece: usize,
}

impl PieceWriter {
    pub fn run(&self, data: &[u8]) -> io::Result<u32> {
        write_at(&self.file, data, self.piece as u64 * PIECE as u64)?;
        Ok(crc32fast::hash(data))
    }
}

impl Store {
    pub fn len(&self) -> u64 {
        self.len
    }

    pub fn has(&self, piece: usize) -> bool {
        self.sums[piece].is_some()
    }

    pub fn writer(&self, piece: usize) -> PieceWriter {
        PieceWriter { file: self.file.clone(), piece }
    }

    pub fn written(&mut self, piece: usize, sum: u32) {
        self.sums[piece] = Some(sum);
    }

    /// `None` if the piece is damaged. It then counts as missing, and the whole file loses its place in the cache.
    pub fn read(&mut self, piece: usize) -> Option<Vec<u8>> {
        let sum = self.sums[piece]?;
        let mut data = vec![0; piece_len(self.len, piece)];
        let read = read_at(&self.file, &mut data, piece as u64 * PIECE as u64);
        if read.is_ok() && crc32fast::hash(&data) == sum {
            return Some(data);
        }
        self.sums[piece] = None;
        let _ = fs::remove_file(&self.path);
        None
    }

    /// Puts a complete file in its place. It is not flushed: a crash that tears it is noticed by the checksums.
    pub fn finish(&mut self) {
        if self.sums.iter().any(Option::is_none) {
            return;
        }
        let Some(home) = self.home.take() else { return };
        if self.seal(&home.path).is_ok() {
            self.path = home.path;
            home.cache.make_room();
        } else {
            self.home = None;
            let _ = fs::remove_file(&self.path);
        }
    }

    fn seal(&self, to: &Path) -> io::Result<()> {
        let table: Vec<u8> = self.sums.iter().flat_map(|s| s.unwrap_or(0).to_le_bytes()).collect();
        let mut end = table.clone();
        end.write_all(MAGIC)?;
        end.write_all(&self.len.to_le_bytes())?;
        end.write_all(&crc32fast::hash(&table).to_le_bytes())?;
        end.write_all(&[0; 4])?;
        write_at(&self.file, &end, self.len)?;
        fs::rename(&self.path, to)
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        if self.home.is_some() {
            let _ = fs::remove_file(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(cache: &Cache, name: &str, data: &[u8]) {
        let mut store = cache.create(name, data.len() as u64).unwrap();
        for (i, piece) in data.chunks(PIECE).enumerate() {
            let sum = store.writer(i).run(piece).unwrap();
            store.written(i, sum);
        }
        store.finish();
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<_> =
            fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }

    #[test]
    fn a_file_appears_only_when_it_is_complete() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::new(dir.path(), 1 << 20).unwrap();
        let data = vec![7; PIECE + 10];
        let mut store = cache.create("ab", data.len() as u64).unwrap();
        let sum = store.writer(0).run(&data[..PIECE]).unwrap();
        store.written(0, sum);
        store.finish();
        assert!(cache.open("ab").is_none());
        drop(store);
        assert!(names(dir.path()).is_empty(), "what stays unfinished is removed");

        put(&cache, "ab", &data);
        let mut store = cache.open("ab").unwrap();
        assert_eq!((store.len(), store.read(1).unwrap()), (data.len() as u64, vec![7; 10]));
        assert_eq!(names(dir.path()), ["ab"]);
    }

    #[test]
    fn damage_is_found_in_the_data_and_in_the_footer() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::new(dir.path(), 1 << 20).unwrap();
        let path = dir.path().join("ab");
        put(&cache, "ab", &vec![7; PIECE + 10]);
        let mut raw = fs::read(&path).unwrap();
        raw[PIECE + 3] ^= 1;
        fs::write(&path, &raw).unwrap();
        let mut store = cache.open("ab").unwrap();
        assert!(store.read(0).is_some() && store.read(1).is_none());
        drop(store);
        assert!(cache.open("ab").is_none(), "it has to be loaded again");

        put(&cache, "ab", &[7; 100]);
        let raw = fs::read(&path).unwrap();
        fs::write(&path, &raw[..raw.len() - 5]).unwrap();
        assert!(cache.open("ab").is_none() && !path.exists());
    }

    #[test]
    fn the_least_recently_used_file_goes_first() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::new(dir.path(), 3500).unwrap();
        let age = |name: &str, seconds: u64| {
            let file = OpenOptions::new().write(true).open(dir.path().join(name)).unwrap();
            file.set_modified(SystemTime::now() - std::time::Duration::from_secs(seconds)).unwrap();
        };
        put(&cache, "a", &[1; 1000]);
        put(&cache, "b", &[1; 1000]);
        put(&cache, "c", &[1; 1000]);
        age("a", 300);
        age("b", 200);
        age("c", 100);
        assert!(cache.open("a").is_some(), "now it is the youngest");
        put(&cache, "d", &[1; 1000]);
        assert_eq!(names(dir.path()), ["a", "c", "d"]);
        assert!(cache.create("e", 4000).is_none(), "larger than the whole cache");
    }

    #[test]
    fn names_cannot_leave_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::new(dir.path(), 1 << 20).unwrap();
        for name in ["", "../x", "a/b", "a\\b", "a.b", "C:x"] {
            assert!(cache.create(name, 10).is_none() && cache.open(name).is_none(), "{name}");
        }
    }
}
