//! Which file of a song is asked for: what each quality means, and what this account may have.
//! `docs/spec/audio.md`, sections 3.1 and 3.2.

use crate::service::FileEntry;
use gravify_state::settings::AudioQuality;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

/// Seconds after which a format that was refused is worth another try.
const REFUSED_FOR: u64 = 60 * 60;
/// Higher numbers in the file are damage.
const HIGHEST: u64 = 32;

/// What a song is called on the disk that was asked for in this quality.
pub(crate) fn tag(quality: AudioQuality) -> &'static str {
    match quality {
        AudioQuality::Automatic => "auto",
        AudioQuality::Low => "low",
        AudioQuality::Normal => "normal",
        AudioQuality::High => "high",
        AudioQuality::VeryHigh => "very_high",
        AudioQuality::Lossless => "lossless",
    }
}

/// One step smaller, for a slow connection. Nothing is smaller than normal: low has the same files.
pub(crate) fn lower(quality: AudioQuality) -> AudioQuality {
    use AudioQuality::*;
    match quality {
        Lossless => VeryHigh,
        VeryHigh | Automatic => High,
        High | Normal | Low => Normal,
    }
}

/// Numbers of formats, the best one first.
fn wanted(quality: AudioQuality) -> &'static [u32] {
    match quality {
        AudioQuality::Automatic | AudioQuality::VeryHigh => &[2, 1, 0],
        AudioQuality::Lossless => &[22, 16, 2, 1, 0],
        AudioQuality::High => &[1, 0, 2],
        AudioQuality::Normal | AudioQuality::Low => &[0, 1, 2],
    }
}

#[derive(Default)]
struct Known {
    granted: BTreeSet<u32>,
    /// Until when, in seconds since 1970.
    refused: BTreeMap<u32, u64>,
}

/// What the service allowed and refused so far. Kept in a file, so that a start does not begin with refusals.
pub(crate) struct Formats {
    path: Option<PathBuf>,
    known: Mutex<Known>,
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// The name of the account is not to be read from that of the file, so it has the FNV-1a hash of it.
fn file_of(dir: &Path, account: &str) -> PathBuf {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in account.trim().to_lowercase().into_bytes() {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    }
    dir.join(format!("format-access-{hash:016x}.json"))
}

impl Known {
    fn read(path: &Path) -> Option<Self> {
        let saved: Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
        let list = |name: &str| saved[name].as_array().cloned().unwrap_or_default();
        let format = |v: &Value| v.as_u64().filter(|f| *f <= HIGHEST).map(|f| f as u32);
        let (now, latest) = (now(), now() + REFUSED_FOR);
        let refused = list("refused").into_iter().filter_map(|pair| {
            let until = pair[1].as_u64().filter(|until| *until > now)?;
            Some((format(&pair[0])?, until.min(latest)))
        });
        Some(Self { granted: list("granted").iter().filter_map(format).collect(), refused: refused.collect() })
    }

    fn forget_old_refusals(&mut self) {
        let now = now();
        self.refused.retain(|_, until| *until > now);
    }

    fn text(&self) -> String {
        // Pairs, as the keys of an object would be text.
        let refused: Vec<_> = self.refused.iter().collect();
        json!({"granted": self.granted, "refused": refused}).to_string()
    }
}

impl Formats {
    /// Without an account nothing is kept.
    pub fn open(dir: &Path, account: Option<&str>) -> Self {
        let path = account.filter(|a| !a.trim().is_empty()).map(|a| file_of(dir, a));
        let known = path.as_deref().and_then(Known::read).unwrap_or_default();
        Self { path, known: Mutex::new(known) }
    }

    fn known(&self) -> MutexGuard<'_, Known> {
        self.known.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The files worth asking for. Those that were refused lately come last.
    pub fn order(&self, quality: AudioQuality, files: Vec<FileEntry>) -> Vec<FileEntry> {
        let mut known = self.known();
        known.forget_old_refusals();
        let best_first = wanted(quality).iter().flat_map(|format| files.iter().filter(move |f| f.format == *format));
        let (refused, mut order): (Vec<_>, Vec<_>) =
            best_first.cloned().partition(|file| known.refused.contains_key(&file.format));
        order.extend(refused);
        order
    }

    pub fn granted(&self, format: u32) -> bool {
        self.known().granted.contains(&format)
    }

    /// The service allowed the file of one format, after it had refused those of others.
    pub fn learn(&self, granted: u32, refused: &[u32]) {
        let mut known = self.known();
        known.forget_old_refusals();
        let until = now() + REFUSED_FOR;
        known.granted.retain(|format| !refused.contains(format));
        known.refused.extend(refused.iter().map(|format| (*format, until)));
        known.refused.remove(&granted);
        known.granted.insert(granted);
        if let Some(path) = &self.path {
            let _ = keep(path, &known.text());
        }
    }
}

fn keep(path: &Path, text: &str) -> std::io::Result<()> {
    if std::fs::read_to_string(path).is_ok_and(|old| old == text) {
        return Ok(());
    }
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    // Another program may write it at the same moment.
    let part = path.with_extension(format!("{}.tmp", std::process::id()));
    std::fs::write(&part, text)?;
    std::fs::rename(part, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn order(formats: &Formats, quality: AudioQuality) -> Vec<u32> {
        let files = [0, 1, 2, 7, 16, 22].map(|format| FileEntry { file_id: String::new(), format });
        formats.order(quality, files.to_vec()).iter().map(|f| f.format).collect()
    }

    #[test]
    fn each_quality_has_its_files_and_the_one_below_smaller_ones() {
        let formats = Formats::open(Path::new(""), None);
        let steps = std::iter::successors(Some(AudioQuality::Lossless), |q| Some(lower(*q)).filter(|less| less != q));
        let first: Vec<u32> = steps.map(|quality| order(&formats, quality)[0]).collect();
        assert_eq!(first, [22, 2, 1, 0]);
        assert_eq!(lower(AudioQuality::Automatic), AudioQuality::High);
        assert_eq!(lower(AudioQuality::Low), AudioQuality::Normal);
        assert_eq!(order(&formats, AudioQuality::Automatic), [2, 1, 0]);
        assert_eq!(order(&formats, AudioQuality::Low), [0, 1, 2]);
    }

    #[test]
    fn what_was_refused_goes_last_for_an_hour_and_is_known_after_a_start() {
        let dir = tempfile::tempdir().unwrap();
        let formats = Formats::open(dir.path(), Some(" Night"));
        formats.learn(1, &[2, 22]);
        for formats in [&formats, &Formats::open(dir.path(), Some("night "))] {
            assert_eq!(order(formats, AudioQuality::Lossless), [16, 1, 0, 22, 2]);
            assert!(formats.granted(1) && !formats.granted(2) && !formats.granted(0));
        }
        for other in [Some("day"), Some(" "), None] {
            assert!(!Formats::open(dir.path(), other).granted(1));
        }
        let path = file_of(dir.path(), "night");
        let far = u64::from(u32::MAX);
        std::fs::write(&path, format!(r#"{{"granted":[1,99,"x"],"refused":[[2,{far}],[1,5],[3],7,[99,{far}]]}}"#))
            .unwrap();
        let formats = Formats::open(dir.path(), Some("night"));
        let known = formats.known();
        assert_eq!(known.granted, [1].into());
        assert!(known.refused.len() == 1 && known.refused[&2] <= now() + REFUSED_FOR, "{:?}", known.refused);
        for broken in ["", "[]", "{", "\u{0}\u{1}"] {
            std::fs::write(&path, broken).unwrap();
            assert!(!Formats::open(dir.path(), Some("night")).granted(1));
        }
    }
}
