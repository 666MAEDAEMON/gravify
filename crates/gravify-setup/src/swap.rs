//! Exchanging the program. The old one stays until the new one has shown its first picture, and comes back when that
//! does not happen.

use crate::folder::{Folder, Ready};
use crate::install;
use std::fs;
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

/// How long the new program may take until its first picture is there. A slow computer needs some seconds.
pub const PATIENCE: Duration = Duration::from_secs(45);
/// A scanner for viruses keeps a new file open for a moment.
const BUSY: Duration = Duration::from_secs(3);

/// A program that has been started.
pub trait Running {
    /// How it ended, or `None` while it runs.
    fn ended(&mut self) -> Option<Ended>;
    fn stop(&mut self);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// Closed by the user, or it left the work to another one.
    Well,
    Badly,
}

impl Running for std::process::Child {
    fn ended(&mut self) -> Option<Ended> {
        match self.try_wait() {
            Ok(None) => None,
            Ok(Some(status)) if status.success() => Some(Ended::Well),
            _ => Some(Ended::Badly),
        }
    }
    fn stop(&mut self) {
        let _ = self.kill();
        let _ = self.wait();
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Swapped {
    /// The new program runs.
    Done,
    /// The new program did not come up. The old one is in its place again. The caller starts it.
    Back,
    /// Nothing has changed.
    Not,
}

/// Puts `ready` in the place of `exe`, starts it with `start` and waits until it is there. Call it when nothing of this
/// program runs any more that the new one needs.
pub fn swap<R: Running>(
    exe: &Path,
    ready: &Ready,
    folder: &Folder,
    patience: Duration,
    start: impl FnOnce(&Path) -> io::Result<R>,
) -> Swapped {
    let signal = folder.signal();
    let _ = fs::remove_file(&signal);
    // Written down first: when this computer stops now, the next start does not try the same again.
    if folder.change(|s| s.attempt = Some(ready.version.clone())).is_err() || signal.exists() {
        return Swapped::Not;
    }
    if let Err(e) = put_in_place(exe, &ready.program) {
        eprintln!("The update could not be put in place: {e}");
        refuse(folder, ready);
        return Swapped::Not;
    }
    let new = held(exe, ready).and_then(|held| {
        let new = start(exe);
        // Until here nobody could write to the file. From now on it has to be possible to rename it.
        drop(held);
        new
    });
    match new {
        Ok(mut new) => {
            if came_up(&mut new, &signal, patience) {
                return Swapped::Done;
            }
        }
        Err(e) => eprintln!("The newer version could not be started: {e}"),
    }
    eprintln!("gravify {} did not come up. The version before it is back.", ready.version);
    refuse(folder, ready);
    let since = Instant::now();
    // The file of a program that was stopped stays locked for a moment.
    while let Err(e) = install::restore(exe) {
        if since.elapsed() > BUSY {
            eprintln!("The version before it could not be put back: {e}");
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Swapped::Back
}

/// The program in its place, if it still is the one that was signed. Whoever could write to the folder had time to
/// exchange it since it was checked.
fn held(exe: &Path, ready: &Ready) -> io::Result<fs::File> {
    let since = Instant::now();
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Others may read it, and nothing else.
        options.share_mode(windows::Win32::Storage::FileSystem::FILE_SHARE_READ.0);
    }
    let mut file = loop {
        match options.open(exe) {
            Err(_) if exe.exists() && since.elapsed() < BUSY => std::thread::sleep(Duration::from_millis(50)),
            opened => break opened?,
        }
    };
    if !ready.signed.is(&mut file)? {
        return Err(io::Error::other("it is not the program that was signed"));
    }
    Ok(file)
}

fn put_in_place(exe: &Path, fresh: &Path) -> io::Result<()> {
    let since = Instant::now();
    loop {
        match install::replace(exe, fresh) {
            Err(_) if fresh.exists() && since.elapsed() < BUSY => std::thread::sleep(Duration::from_millis(50)),
            done => return done,
        }
    }
}

fn came_up(new: &mut impl Running, signal: &Path, patience: Duration) -> bool {
    let since = Instant::now();
    loop {
        // The end is asked for first: whoever has given the signal and ended was there.
        let ended = new.ended();
        if signal.exists() {
            return true;
        }
        match ended {
            Some(end) => return end == Ended::Well,
            None if since.elapsed() > patience => {
                new.stop();
                return false;
            }
            None => std::thread::sleep(Duration::from_millis(15)),
        }
    }
}

fn refuse(folder: &Folder, ready: &Ready) {
    let _ = folder.change(|s| (s.attempt, s.refused) = (None, Some(ready.version.clone())));
}

/// For the new program, once its first picture is there.
pub fn arrived(folder: &Folder) {
    if let Err(e) = folder.change(|s| s.attempt = None) {
        eprintln!("The state of the update could not be saved: {e}");
    }
    // Also then. Without it a program that works would be stopped.
    let _ = fs::write(folder.signal(), "");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package::Part;
    use crate::version::Version;

    /// Ends after some looks, or never.
    struct Fake {
        looks: u32,
        end: Option<(u32, Ended)>,
        up: Option<Folder>,
        stopped: std::rc::Rc<std::cell::Cell<bool>>,
    }

    impl Running for Fake {
        fn ended(&mut self) -> Option<Ended> {
            self.looks += 1;
            if let Some(folder) = self.up.take_if(|_| self.looks == 3) {
                arrived(&folder);
            }
            self.end.filter(|(after, _)| self.looks > *after).map(|(_, how)| how)
        }
        fn stop(&mut self) {
            self.stopped.set(true);
        }
    }

    struct Place {
        dir: tempfile::TempDir,
        folder: Folder,
        ready: Ready,
    }

    impl Place {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let program = install::staged_beside(&dir.path().join("gravify.exe"));
            fs::write(dir.path().join("gravify.exe"), "old").unwrap();
            fs::write(&program, "new").unwrap();
            let folder = Folder::new(dir.path().join("update"));
            let version = Version::parse("0.2.0").unwrap();
            Self { dir, folder, ready: Ready { version, program, signed: Part::of(b"new") } }
        }

        fn swap(&self, end: Option<(u32, Ended)>, comes_up: bool) -> (Swapped, String, bool) {
            let stopped = std::rc::Rc::new(std::cell::Cell::new(false));
            let up = comes_up.then(|| self.folder.clone());
            let exe = self.dir.path().join("gravify.exe");
            let new = Fake { looks: 0, end, up, stopped: stopped.clone() };
            let done = swap(&exe, &self.ready, &self.folder, Duration::from_millis(150), |started| {
                assert_eq!(fs::read_to_string(started).unwrap(), "new");
                Ok(new)
            });
            (done, fs::read_to_string(exe).unwrap(), stopped.get())
        }
    }

    #[test]
    fn the_new_program_stays_once_it_has_come_up() {
        let place = Place::new();
        assert_eq!(place.swap(None, true), (Swapped::Done, "new".into(), false));
        let state = place.folder.state();
        assert_eq!((state.attempt, state.refused), (None, None));
    }

    #[test]
    fn a_new_program_that_crashes_gives_way_to_the_old_one_and_is_not_tried_again() {
        let place = Place::new();
        assert_eq!(place.swap(Some((2, Ended::Badly)), false), (Swapped::Back, "old".into(), false));
        assert_eq!(place.folder.state().refused, Some(place.ready.version.clone()));
    }

    #[test]
    fn a_new_program_that_hangs_is_stopped() {
        assert_eq!(Place::new().swap(None, false), (Swapped::Back, "old".into(), true));
    }

    #[test]
    fn a_program_that_was_exchanged_after_the_check_is_not_started() {
        let place = Place::new();
        let exe = place.dir.path().join("gravify.exe");
        fs::write(&place.ready.program, "bad").unwrap();
        let start = |_: &Path| -> io::Result<std::process::Child> { panic!("it must not run") };
        assert_eq!(swap(&exe, &place.ready, &place.folder, Duration::ZERO, start), Swapped::Back);
        assert_eq!(fs::read_to_string(exe).unwrap(), "old");
        assert_eq!(place.folder.state().refused, Some(place.ready.version.clone()));
    }

    #[cfg(windows)]
    #[test]
    fn nobody_can_write_to_the_program_between_the_check_and_the_start() {
        let place = Place::new();
        let exe = place.dir.path().join("gravify.exe");
        let start = |started: &Path| {
            assert!(fs::write(started, "bad").is_err() && fs::remove_file(started).is_err());
            Err::<std::process::Child, _>(io::Error::other("enough"))
        };
        assert_eq!(swap(&exe, &place.ready, &place.folder, Duration::ZERO, start), Swapped::Back);
    }

    #[cfg(windows)]
    #[test]
    fn windows_starts_a_program_that_is_still_held() {
        let mut place = Place::new();
        let shell = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join(r"System32\cmd.exe");
        let bytes = fs::read(shell).unwrap();
        fs::write(&place.ready.program, &bytes).unwrap();
        place.ready.signed = Part::of(&bytes);
        let exe = place.dir.path().join("gravify.exe");
        let start = |exe: &Path| std::process::Command::new(exe).args(["/c", "exit 0"]).spawn();
        assert_eq!(swap(&exe, &place.ready, &place.folder, Duration::from_secs(20), start), Swapped::Done);
    }

    #[test]
    fn a_new_program_that_cannot_write_down_its_state_stays() {
        let place = Place::new();
        // The first change comes from the old program and works.
        let exe = place.dir.path().join("gravify.exe");
        let up = Some(place.folder.clone());
        let new = Fake { looks: 0, end: None, up, stopped: Default::default() };
        let done = swap(&exe, &place.ready, &place.folder, Duration::from_millis(150), |_| {
            fs::create_dir(place.folder.path().join("state.json.tmp"))?;
            Ok(new)
        });
        assert_eq!(done, Swapped::Done);
    }

    #[test]
    fn a_new_program_that_the_user_closes_at_once_stays() {
        assert_eq!(Place::new().swap(Some((1, Ended::Well)), false).0, Swapped::Done);
    }

    #[test]
    fn a_program_that_cannot_start_gives_way_to_the_old_one() {
        let place = Place::new();
        let exe = place.dir.path().join("gravify.exe");
        let start = |_: &Path| Err::<std::process::Child, _>(io::Error::other("not a program"));
        assert_eq!(swap(&exe, &place.ready, &place.folder, Duration::ZERO, start), Swapped::Back);
        assert_eq!(fs::read_to_string(exe).unwrap(), "old");
    }

    #[cfg(windows)]
    #[test]
    fn a_file_that_somebody_has_open_is_waited_for() {
        use std::os::windows::fs::OpenOptionsExt;
        let place = Place::new();
        // Nobody else may touch it, as with a scanner for viruses.
        let held = fs::OpenOptions::new().read(true).share_mode(0).open(&place.ready.program).unwrap();
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            drop(held);
        });
        assert_eq!(place.swap(None, true).0, Swapped::Done);
        release.join().unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_file_that_stays_open_leaves_everything_as_it_was() {
        use std::os::windows::fs::OpenOptionsExt;
        let place = Place::new();
        let _held = fs::OpenOptions::new().read(true).share_mode(0).open(&place.ready.program).unwrap();
        assert_eq!(place.swap(None, true), (Swapped::Not, "old".into(), false));
        assert_eq!(place.folder.state().refused, Some(place.ready.version.clone()), "the next start opens as usual");
    }
}
