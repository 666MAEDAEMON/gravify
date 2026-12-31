//! What the program did, in a file on this computer that its user can send when something is wrong. It goes nowhere by
//! itself. Lines are written on a thread of their own, so a frame or the sound never waits for the disk.
//!
//! Whoever reads the file must not learn who the user is or what they hear. [`clean`] sees to that for every line, so
//! that nobody who adds one has to think of it.

mod clean;
mod time;

pub use clean::clean;

use std::fmt::{self, Write as _};
use std::fs::{File, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime};

/// A file that reaches this length becomes the one before, and a new one begins.
const MOST: u64 = 512 << 10;
/// So much of both is handed out. GitHub takes no longer text, and it is some hours of music.
const HANDED_OUT: usize = 60_000;
const LONGEST_LINE: usize = 400;
/// So many lines can wait. A program that says more in one moment loses some, and the file says how many.
const WAITING: usize = 2000;

enum Message {
    Line(SystemTime, &'static str, String),
    /// Everything before it is on the disk when the answer comes.
    Flush(SyncSender<()>),
}

struct Log {
    file: PathBuf,
    to: SyncSender<Message>,
    lost: AtomicU32,
}

static LOG: OnceLock<Log> = OnceLock::new();

/// Writes a line about `area`: `note!("player", "jump to {} ms", at)`. Nothing happens before [`begin`].
#[macro_export]
macro_rules! note {
    ($area:expr, $($words:tt)+) => { $crate::write($area, format_args!($($words)+)) };
}

/// The same for something that went wrong. It is also said in the console, if there is one.
#[macro_export]
macro_rules! trouble {
    ($area:expr, $($words:tt)+) => {{
        eprintln!($($words)+);
        $crate::write($area, format_args!($($words)+));
    }};
}

/// From now on lines are kept in `file`. `about` names the program and its version. Only the first call counts.
pub fn begin(file: PathBuf, about: &str) {
    let (to, from) = sync_channel(WAITING);
    if LOG.set(Log { file: file.clone(), to, lost: AtomicU32::new(0) }).is_err() {
        return;
    }
    // Without the thread there is no log. The program works as well.
    let _ = std::thread::Builder::new().name("log".into()).spawn(move || keep(&file, &from));
    write("start", format_args!("---------- {about}"));
}

pub fn write(area: &'static str, words: fmt::Arguments) {
    let Some(log) = LOG.get() else { return };
    let line = Message::Line(SystemTime::now(), area, words.to_string());
    if let Err(TrySendError::Full(_)) = log.to.try_send(line) {
        log.lost.fetch_add(1, Ordering::Relaxed);
    }
}

/// Waits a moment until everything that was said is in the file.
pub fn flush() {
    let Some(log) = LOG.get() else { return };
    let (to, done) = sync_channel(1);
    if log.to.try_send(Message::Flush(to)).is_ok() {
        let _ = done.recv_timeout(Duration::from_secs(1));
    }
}

/// The end of the log, for the one who wants to send it.
pub fn text() -> String {
    flush();
    LOG.get().map_or_else(String::new, |log| last_of(&log.file))
}

fn last_of(file: &Path) -> String {
    // A computer that was switched off in the middle of a line leaves anything behind.
    let read = |path: &Path| std::fs::read(path).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let all = read(&before(file)) + &read(file);
    let mut from = all.len().saturating_sub(HANDED_OUT);
    while !all.is_char_boundary(from) {
        from += 1;
    }
    // Whole lines only.
    let from = if from == 0 { 0 } else { all[from..].find('\n').map_or(from, |at| from + at + 1) };
    all[from..].to_owned()
}

/// All files of a log, for the one who removes it.
pub fn files(log: &Path) -> [PathBuf; 2] {
    [log.to_owned(), before(log)]
}

/// Where the lines before the last [`MOST`] bytes are.
fn before(file: &Path) -> PathBuf {
    let name = file.file_stem().and_then(|n| n.to_str()).unwrap_or("log");
    file.with_file_name(format!("{name}-before.txt"))
}

fn keep(file: &Path, from: &Receiver<Message>) {
    let mut out = open(file);
    while let Ok(message) = from.recv() {
        let mut text = String::new();
        let mut waits = Vec::new();
        // What came meanwhile goes to the disk in one piece.
        for message in std::iter::once(message).chain(from.try_iter()) {
            match message {
                Message::Line(at, area, words) => {
                    let lost = LOG.get().map_or(0, |log| log.lost.swap(0, Ordering::Relaxed));
                    if lost > 0 {
                        let _ = writeln!(text, "{} log      {lost} lines are missing here", time::stamp(at));
                    }
                    let _ = writeln!(text, "{} {area:<8} {}", time::stamp(at), one_line(&words));
                }
                Message::Flush(to) => waits.push(to),
            }
        }
        if let Some((file_now, length)) = &mut out {
            *length += text.len() as u64;
            let _ = file_now.write_all(text.as_bytes());
        }
        if out.as_ref().is_some_and(|(_, length)| *length > MOST) {
            // Windows renames no open file.
            out = None;
            let _ = std::fs::rename(file, before(file));
        }
        if out.is_none() {
            out = open(file);
        }
        for to in waits {
            let _ = to.send(());
        }
    }
}

fn open(file: &Path) -> Option<(File, u64)> {
    std::fs::create_dir_all(file.parent()?).ok()?;
    let out = OpenOptions::new().create(true).append(true).open(file).ok()?;
    let length = out.metadata().map_or(0, |m| m.len());
    Some((out, length))
}

fn one_line(words: &str) -> String {
    // Long lists are cut before the work of cleaning them.
    let words: String = words.chars().take(LONGEST_LINE * 4).collect();
    let words = clean(&words).replace(['\r', '\n'], " ");
    match words.char_indices().nth(LONGEST_LINE) {
        Some((at, _)) => format!("{}…", &words[..at]),
        None => words,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_keeps_the_last_runs_and_stays_small() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("deep").join("log.txt");
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "of the run before\n").unwrap();
        note!("early", "nobody hears this");
        begin(file.clone(), "gravify 1.2.3");
        note!("player", "jump to {} ms\nin spotify:track:7xLfmCx9jcZNgzlIK7NupN", 22_000);
        let text = text();
        let lines: Vec<_> = text.lines().collect();
        assert_eq!((lines.len(), lines[0]), (3, "of the run before"), "{text}");
        assert!(lines[1].ends_with("start    ---------- gravify 1.2.3"), "{text}");
        assert!(lines[2].contains(" player   jump to 22000 ms in spotify:track:#") && !text.contains("7xLf"), "{text}");

        for i in 0..20_000 {
            note!("many", "line {i} {}", "word ".repeat(12));
            if i % 1000 == 0 {
                flush();
            }
        }
        flush();
        let length = |f: &Path| std::fs::metadata(f).unwrap().len();
        assert!(length(&file) <= MOST + 200_000 && length(&before(&file)) <= MOST + 200_000);
        let text = super::text();
        assert!(text.len() <= HANDED_OUT && text.contains("line 19999 "), "{}", text.len());
        assert!(text.lines().all(|l| l.starts_with("20")), "only whole lines");
    }

    #[test]
    fn a_long_line_is_cut_between_letters() {
        let line = one_line(&"ş ".repeat(5000));
        assert_eq!(line.chars().count(), LONGEST_LINE + 1);
        assert!(line.ends_with('…'));
    }
}
