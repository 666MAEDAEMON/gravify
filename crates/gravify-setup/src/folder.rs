//! What the updater keeps between two starts: the last answer, a download that was interrupted, a newer program that
//! waits, and how the last attempt went.

use crate::feed::{File, Release};
use crate::install::{staged_beside, unstaged_beside};
use crate::package::{self, Manifest, Part, Refused};
use crate::version::{Channel, Version};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// The last answer that arrived, in seconds since 1970.
    pub checked: Option<u64>,
    pub seen: Option<Seen>,
    /// It has been put in place and has not come up yet.
    pub attempt: Option<Version>,
    /// It did not come up. Nobody gets it a second time without asking for it.
    pub refused: Option<Version>,
    /// The SHA-256 of a `feed.json` that arrived whole and led to nothing of ours. Nothing is loaded by it again by itself.
    /// A corrected one has another.
    pub unusable: Option<String>,
    /// A start has waited for it once and did not get it. The next ones do not wait.
    pub waited: Option<Version>,
}

/// What a channel had to offer. GitHub answers a question with the same tag without counting it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Seen {
    pub channel: Channel,
    /// The copies of a user share the folder, and each needs another file.
    #[serde(default)]
    pub platform: Option<String>,
    pub tag: Option<String>,
    pub release: Option<Release>,
}

impl Seen {
    pub(crate) fn is_for(&self, channel: Channel, platform: Option<&str>) -> bool {
        self.channel == channel && self.platform.as_deref() == platform
    }
}

#[derive(Clone, Debug)]
pub struct Folder(PathBuf);

/// A checked program that lies beside the running one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ready {
    pub version: Version,
    pub program: PathBuf,
    /// The bytes that were signed. The file is compared with them once more when it is in its place.
    pub signed: Part,
}

impl Folder {
    pub fn new(at: PathBuf) -> Self {
        Self(at)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// A file that is missing or broken is as good as a first start.
    pub fn state(&self) -> State {
        fs::read(self.0.join("state.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn change(&self, change: impl FnOnce(&mut State)) -> io::Result<State> {
        let mut state = self.state();
        let before = state.clone();
        change(&mut state);
        if state != before {
            self.write("state.json", &serde_json::to_vec_pretty(&state)?)?;
        }
        Ok(state)
    }

    fn write(&self, name: &str, bytes: &[u8]) -> io::Result<()> {
        fs::create_dir_all(&self.0)?;
        let fresh = self.0.join(format!("{name}.tmp"));
        fs::write(&fresh, bytes)?;
        fs::rename(fresh, self.0.join(name))
    }

    /// The new program makes this file when its first picture is there.
    pub fn signal(&self) -> PathBuf {
        self.0.join("up")
    }

    pub(crate) fn part(&self, file: &File) -> PathBuf {
        self.0.join(format!("{}.part", &file.sha256[..16]))
    }

    /// Deletes downloads other than the one for `file`.
    pub(crate) fn sweep(&self, file: Option<&File>) {
        let keep = file.map(|f| self.part(f));
        for entry in fs::read_dir(&self.0).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "part" || e == "tmp") && Some(&path) != keep.as_ref() {
                let _ = fs::remove_file(path);
            }
        }
    }

    /// Checks a whole download and puts the program that is in it beside `exe`. Once `stop` is set, what lies there
    /// stays as it is: somebody may be about to use it.
    pub(crate) fn stage(
        &self,
        part: &Path,
        seal: &[u8],
        manifest: &Manifest,
        exe: &Path,
        stop: &AtomicBool,
    ) -> Result<Ready, Refused> {
        let (fresh, program) = (unstaged_beside(exe), staged_beside(exe));
        let written = (|| -> Result<(), Refused> {
            let mut out = Until { out: fs::File::create(&fresh)?, stop };
            package::unpack(&mut fs::File::open(part)?, &mut out, manifest)?;
            // It has to be on the disk before the old program gives way to it.
            out.out.sync_all()?;
            out.flush()?;
            #[cfg(unix)]
            fs::set_permissions(&fresh, fs::metadata(exe)?.permissions())?;
            // Without the seal nobody uses what lies there, so it goes first and comes last.
            let _ = fs::remove_file(self.0.join("ready"));
            fs::rename(&fresh, &program)?;
            self.write("ready", seal)?;
            Ok(())
        })();
        if written.is_err() {
            let _ = fs::remove_file(&fresh);
        }
        let Manifest { version, program: signed, .. } = manifest.clone();
        written.map(|()| Ready { version, program, signed })
    }

    /// The program that waits, if it is still the one that was signed.
    pub fn ready(&self, exe: &Path, key: &[u8; 32], platform: &str) -> Option<Ready> {
        let manifest = Manifest::open(&fs::read(self.0.join("ready")).ok()?, key).ok()?;
        let program = staged_beside(exe);
        let mut file = fs::File::open(&program).ok()?;
        let same = manifest.platform == platform && file.metadata().ok()?.len() == manifest.program.size;
        let Manifest { version, program: signed, .. } = manifest;
        (same && signed.is(&mut file).ok()?).then_some(Ready { version, program, signed })
    }

    /// The same, but an older one than `least` is not taken. It may be signed and still not what was offered.
    pub fn ready_since(&self, least: &Version, exe: &Path, key: &[u8; 32], platform: &str) -> Option<Ready> {
        self.ready(exe, key, platform).filter(|r| r.version >= *least)
    }

    pub(crate) fn unstage(&self, exe: &Path) {
        let _ = fs::remove_file(self.0.join("ready"));
        let _ = fs::remove_file(staged_beside(exe));
    }
}

/// Fails as soon as `stop` is set, so that nobody waits for the rest.
struct Until<'a> {
    out: fs::File,
    stop: &'a AtomicBool,
}

impl Write for Until<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.flush()?;
        self.out.write(bytes)
    }
    fn flush(&mut self) -> io::Result<()> {
        if self.stop.load(Ordering::Relaxed) {
            return Err(io::Error::other("gravify ends"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static GO: AtomicBool = AtomicBool::new(false);
    use crate::package::tests::{made, public};
    use crate::package::Feed;

    const PLATFORM: &str = "windows-x86_64";

    /// Puts `program` into the folder as an update that was signed with key 1.
    fn stage(folder: &Folder, exe: &Path, program: &[u8], version: &str, stop: &AtomicBool) -> Result<Ready, Refused> {
        let (part, (file, feed)) = (folder.path().join("x.part"), made(program, version, PLATFORM, 1));
        fs::write(&part, file).unwrap();
        let seal = Feed::seal(&feed, PLATFORM)?;
        folder.stage(&part, &seal, &Manifest::open(&seal, &public(1))?, exe, stop)
    }

    #[test]
    fn a_waiting_program_is_checked_again_before_it_is_used() {
        let dir = tempfile::tempdir().unwrap();
        let (folder, exe) = (Folder::new(dir.path().join("update")), dir.path().join("gravify.exe"));
        fs::write(&exe, "old").unwrap();
        fs::create_dir_all(folder.path()).unwrap();
        let ready = stage(&folder, &exe, b"new", "0.2.0", &GO).unwrap();
        let look = || folder.ready(&exe, &public(1), "windows-x86_64");
        assert_eq!(look(), Some(ready.clone()));
        let since = |least| folder.ready_since(&Version::parse(least).unwrap(), &exe, &public(1), "windows-x86_64");
        assert_eq!(
            (since("0.2.0"), since("0.2.1")),
            (Some(ready.clone()), None),
            "never an older one than was offered"
        );
        assert_eq!(folder.ready(&exe, &public(2), "windows-x86_64"), None, "another key");
        assert_eq!(folder.ready(&exe, &public(1), "linux-x86_64"), None);
        fs::write(&ready.program, "bad").unwrap();
        assert_eq!(look(), None, "somebody has changed it");
    }

    #[test]
    fn a_bad_file_leaves_no_program_behind() {
        let dir = tempfile::tempdir().unwrap();
        let (folder, exe) = (Folder::new(dir.path().join("update")), dir.path().join("gravify.exe"));
        fs::write(&exe, "old").unwrap();
        fs::create_dir_all(folder.path()).unwrap();
        let part = folder.path().join("x.part");
        let (mut file, feed) = made(b"new", "0.2.0", PLATFORM, 1);
        file[0] ^= 1;
        fs::write(&part, file).unwrap();
        let seal = Feed::seal(&feed, PLATFORM).unwrap();
        assert!(folder.stage(&part, &seal, &Manifest::open(&seal, &public(1)).unwrap(), &exe, &GO).is_err());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2, "only the program and the folder");
    }

    #[test]
    fn a_program_that_waits_is_left_alone_when_gravify_ends() {
        let dir = tempfile::tempdir().unwrap();
        let (folder, exe) = (Folder::new(dir.path().join("update")), dir.path().join("gravify.exe"));
        fs::write(&exe, "old").unwrap();
        fs::create_dir_all(folder.path()).unwrap();
        let stage = |version: &str, stop: bool| {
            super::tests::stage(&folder, &exe, version.as_bytes(), version, &AtomicBool::new(stop))
        };
        let ready = stage("0.2.0", false).unwrap();
        assert!(stage("0.3.0", true).is_err());
        assert_eq!(folder.ready(&exe, &public(1), "windows-x86_64"), Some(ready));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 3, "nothing half written stays");
    }

    #[test]
    fn a_broken_state_is_a_first_start() {
        let dir = tempfile::tempdir().unwrap();
        let folder = Folder::new(dir.path().join("update"));
        assert_eq!(folder.state(), State::default());
        folder.change(|s| s.checked = Some(7)).unwrap();
        assert_eq!(folder.state().checked, Some(7));
        fs::write(dir.path().join("update").join("state.json"), "{").unwrap();
        assert_eq!(folder.state(), State::default());
    }
}
