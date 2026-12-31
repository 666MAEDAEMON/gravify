//! Installing for the current user, without administrator rights.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const EXE: &str = "gravify.exe";
/// The program that was replaced, a newer one that waits to be put in place, one that is just being written, and one
/// that did not come up. Windows lets a running file be renamed, but not deleted.
const OLD: &str = if cfg!(windows) { "gravify.old.exe" } else { ".gravify.old" };
const STAGED: &str = if cfg!(windows) { "gravify.new.exe" } else { ".gravify.new" };
const UNSTAGED: &str = if cfg!(windows) { "gravify.part.exe" } else { ".gravify.part" };
const FAILED: &str = if cfg!(windows) { "gravify.failed.exe" } else { ".gravify.failed" };
/// The licenses of what others wrote.
pub const THIRD_PARTY: &str = "THIRD_PARTY.md";
/// This file beside the program keeps everything in its folder.
pub const PORTABLE: &str = "portable";
pub const APP_ID: &str = "LoreanXavier.gravify";

/// How this copy of the program runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// It was downloaded to be installed.
    Setup,
    /// Data belongs into this folder.
    Portable(PathBuf),
    Installed,
}

impl Kind {
    pub fn of(exe: &Path) -> Self {
        let name = exe.file_stem().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        let folder = exe.parent().unwrap_or(Path::new("."));
        if folder.join(PORTABLE).exists() {
            Kind::Portable(folder.join("data"))
        } else if name.contains("setup") {
            Kind::Setup
        } else {
            Kind::Installed
        }
    }
}

/// Where things go.
#[derive(Clone, Debug)]
pub struct Target {
    pub program: PathBuf,
    pub start_menu: PathBuf,
    /// Per-user cache root (`%LOCALAPPDATA%\gravify`) holding songs, pictures and shell assets.
    pub cache: PathBuf,
    /// Below `HKEY_CURRENT_USER`. The entry in "Installed apps".
    pub registry: String,
    /// Below `HKEY_CURRENT_USER`. What starts with Windows, so that nothing stays there after removal.
    pub run: String,
}

impl Target {
    pub fn current_user() -> Option<Self> {
        Self::below(std::env::var_os("LOCALAPPDATA")?.into(), std::env::var_os("APPDATA")?.into())
    }

    /// `None` for folders that are not full paths. Files would go to and from wherever the program was started.
    fn below(local: PathBuf, roaming: PathBuf) -> Option<Self> {
        if !local.is_absolute() || !roaming.is_absolute() {
            return None;
        }
        Some(Self {
            program: local.join("Programs").join("gravify"),
            start_menu: roaming.join(r"Microsoft\Windows\Start Menu\Programs"),
            cache: local.join("gravify"),
            registry: r"Software\Microsoft\Windows\CurrentVersion\Uninstall\gravify".into(),
            run: r"Software\Microsoft\Windows\CurrentVersion\Run".into(),
        })
    }

    pub fn exe(&self) -> PathBuf {
        self.program.join(EXE)
    }

    pub fn shortcut(&self) -> PathBuf {
        self.start_menu.join("gravify.lnk")
    }

    /// Copies `from` to its place, over an older version if there is one, with `licenses` beside it, and tells Windows
    /// about it. Returns the program to start.
    pub fn install(&self, from: &Path, version: &str, licenses: &str) -> io::Result<PathBuf> {
        fs::create_dir_all(&self.program)?;
        fs::write(self.program.join(THIRD_PARTY), licenses)?;
        let fresh = self.program.join(STAGED);
        fs::copy(from, &fresh)?;
        replace(&self.exe(), &fresh)?;
        #[cfg(windows)]
        {
            fs::create_dir_all(&self.start_menu)?;
            crate::shortcut::write(&self.shortcut(), &self.exe(), APP_ID).map_err(io::Error::other)?;
            self.register(version).map_err(io::Error::other)?;
        }
        #[cfg(not(windows))]
        let _ = version;
        Ok(self.exe())
    }

    #[cfg(windows)]
    fn register(&self, version: &str) -> windows_registry::Result<()> {
        let key = windows_registry::CURRENT_USER.create(&self.registry)?;
        let exe = self.exe().display().to_string();
        key.set_string("DisplayName", "gravify")?;
        key.set_string("DisplayVersion", version)?;
        key.set_string("Publisher", "LoreanXavier")?;
        key.set_string("DisplayIcon", &exe)?;
        key.set_string("InstallLocation", self.program.display().to_string())?;
        key.set_string("UninstallString", format!("\"{exe}\" --uninstall"))?;
        key.set_string("QuietUninstallString", format!("\"{exe}\" --uninstall"))?;
        key.set_u32("NoModify", 1)?;
        key.set_u32("NoRepair", 1)?;
        let size = fs::metadata(self.exe()).map_or(0, |m| m.len() / 1024);
        key.set_u32("EstimatedSize", size.min(u64::from(u32::MAX)) as u32)
    }

    /// After an update: tells Windows which version it is now. Only for the installed copy.
    #[cfg(windows)]
    pub fn updated(&self, exe: &Path, version: &str) {
        let size = fs::metadata(exe).map_or(0, |m| m.len() / 1024).min(u64::from(u32::MAX)) as u32;
        let key = windows_registry::CURRENT_USER.options().read().write().open(&self.registry);
        if let Some(key) = key.ok().filter(|_| exe == self.exe()) {
            let _ = key.set_string("DisplayVersion", version);
            let _ = key.set_u32("EstimatedSize", size);
        }
    }

    /// Takes everything away that [`Self::install`] made. The login and settings stay, so a new install starts signed in.
    /// The program cannot delete its own file while it runs, so that goes to `trash`, the folder for temporary files.
    /// Returns what could not be removed.
    pub fn uninstall(&self, trash: &Path) -> Vec<PathBuf> {
        let _ = fs::remove_file(self.shortcut());
        #[cfg(windows)]
        {
            let _ = windows_registry::CURRENT_USER.remove_tree(&self.registry);
            if let Ok(run) = windows_registry::CURRENT_USER.options().read().write().open(&self.run) {
                let _ = run.remove_value("gravify");
            }
        }
        for name in [OLD, STAGED, UNSTAGED, FAILED, THIRD_PARTY, EXE] {
            let file = self.program.join(name);
            if fs::remove_file(&file).is_err() && file.exists() {
                let _ = fs::rename(&file, trash.join(format!("{name}.{}", std::process::id())));
            }
        }
        // Only an empty folder goes. Whatever somebody else put there is not ours.
        let _ = fs::remove_dir(&self.program);
        let songs = self.cache.join("songs");
        let pictures = self.cache.join("cache").join("pictures");
        let shell = self.cache.join("shell");
        let update = self.cache.join("update");
        for dir in [&songs, &pictures, &shell, &update] {
            let _ = fs::remove_dir_all(dir);
        }
        let _ = fs::remove_dir(self.cache.join("cache"));
        let _ = fs::remove_dir(&self.cache);
        [self.exe(), self.program.clone(), songs, pictures, shell, update].into_iter().filter(|p| p.exists()).collect()
    }
}

/// Puts `fresh` in the place of `exe`, which may be running. On failure the old program is back in its place.
pub fn replace(exe: &Path, fresh: &Path) -> io::Result<()> {
    let old = exe.with_file_name(OLD);
    let had = exe.exists();
    if had {
        let _ = fs::remove_file(&old);
        fs::rename(exe, &old)?;
    }
    fs::rename(fresh, exe).inspect_err(|_| {
        if had {
            let _ = fs::rename(&old, exe);
        }
    })
}

/// Takes back what [`replace`] did.
pub fn restore(exe: &Path) -> io::Result<()> {
    let (old, failed) = (exe.with_file_name(OLD), exe.with_file_name(FAILED));
    if !old.exists() {
        return Err(io::ErrorKind::NotFound.into());
    }
    let _ = fs::remove_file(&failed);
    if exe.exists() {
        fs::rename(exe, &failed)?;
    }
    fs::rename(&old, exe).inspect_err(|_| drop(fs::rename(&failed, exe)))?;
    let _ = fs::remove_file(failed);
    Ok(())
}

/// After an update: what the new program contains. An update brings only the program. A copy without the file, such as an
/// AppImage, gets none.
pub fn renew_licenses(exe: &Path, licenses: &str) {
    let file = exe.with_file_name(THIRD_PARTY);
    if file.exists() {
        let _ = fs::write(file, licenses);
    }
}

/// Deletes what an update left behind. Only for a program that has come up: until then the old one may be needed.
/// Says whether everything is gone. The old program may still be about to end.
pub fn tidy(exe: &Path) -> bool {
    [OLD, FAILED].map(|name| exe.with_file_name(name)).iter().all(|f| fs::remove_file(f).is_ok() || !f.exists())
}

pub(crate) fn staged_beside(exe: &Path) -> PathBuf {
    exe.with_file_name(STAGED)
}

pub(crate) fn unstaged_beside(exe: &Path) -> PathBuf {
    exe.with_file_name(UNSTAGED)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let at = std::env::temp_dir().join(format!("gravify-setup-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&at);
            fs::create_dir_all(&at).unwrap();
            Self(at)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn the_name_and_the_folder_decide_what_a_copy_does() {
        let dir = Folder::new("kind");
        assert_eq!(Kind::of(&dir.0.join("gravify-setup-1.0.exe")), Kind::Setup);
        assert_eq!(Kind::of(&dir.0.join("gravify.exe")), Kind::Installed);
        fs::write(dir.0.join(PORTABLE), "").unwrap();
        assert_eq!(Kind::of(&dir.0.join("gravify.exe")), Kind::Portable(dir.0.join("data")));
    }

    #[test]
    fn only_full_paths_are_places_to_install_to() {
        let good = std::env::temp_dir();
        for bad in ["", "relative", r"\no-drive"] {
            assert!(Target::below(bad.into(), good.clone()).is_none(), "{bad}");
            assert!(Target::below(good.clone(), bad.into()).is_none(), "{bad}");
        }
        assert_eq!(Target::below(good.clone(), good.clone()).unwrap().program, good.join("Programs").join("gravify"));
    }

    #[cfg(windows)]
    #[test]
    fn removing_leaves_files_of_others_alone() {
        let dir = Folder::new("others");
        let target = Target {
            program: dir.0.join("program"),
            start_menu: dir.0.join("menu"),
            cache: dir.0.join("cache"),
            registry: format!(r"Software\GravifyTest\{}-others", std::process::id()),
            run: format!(r"Software\GravifyTest\{}-others-run", std::process::id()),
        };
        let from = dir.0.join("gravify-setup.exe");
        fs::write(&from, "one").unwrap();
        target.install(&from, "0.1.0", "old words").unwrap();
        fs::write(target.program.join("notes.txt"), "mine").unwrap();
        fs::write(target.start_menu.join("Other.lnk"), "mine").unwrap();
        assert_eq!(target.uninstall(&dir.0), std::slice::from_ref(&target.program));
        assert!(target.program.join("notes.txt").exists() && target.start_menu.join("Other.lnk").exists());
        assert!(!target.exe().exists());
    }

    #[test]
    fn a_failed_replacement_keeps_the_old_program() {
        let dir = Folder::new("replace");
        let exe = dir.0.join(EXE);
        fs::write(&exe, "1").unwrap();
        assert!(replace(&exe, &dir.0.join("missing")).is_err());
        assert_eq!(fs::read_to_string(&exe).unwrap(), "1");
        fs::write(dir.0.join("new"), "2").unwrap();
        replace(&exe, &dir.0.join("new")).unwrap();
        assert_eq!(fs::read_to_string(&exe).unwrap(), "2");
        assert!(dir.0.join(OLD).exists());
        assert!(tidy(&exe));
        assert!(!dir.0.join(OLD).exists());
    }

    #[test]
    fn an_update_renews_the_licenses_only_where_they_lie_beside_the_program() {
        let dir = Folder::new("licenses");
        let (exe, file) = (dir.0.join(EXE), dir.0.join(THIRD_PARTY));
        renew_licenses(&exe, "new");
        assert!(!file.exists());
        fs::write(&file, "old").unwrap();
        renew_licenses(&exe, "new");
        assert_eq!(fs::read_to_string(&file).unwrap(), "new");
    }

    #[test]
    fn a_replacement_can_be_taken_back_once() {
        let dir = Folder::new("restore");
        let exe = dir.0.join(EXE);
        fs::write(&exe, "1").unwrap();
        fs::write(dir.0.join("new"), "2").unwrap();
        replace(&exe, &dir.0.join("new")).unwrap();
        restore(&exe).unwrap();
        assert_eq!(fs::read_to_string(&exe).unwrap(), "1");
        assert!(restore(&exe).is_err(), "there is nothing older");
        assert_eq!(fs::read_to_string(&exe).unwrap(), "1");
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
    }

    #[cfg(windows)]
    #[test]
    fn installing_twice_and_removing_leaves_nothing() {
        let dir = Folder::new("install");
        let target = Target {
            program: dir.0.join("program"),
            start_menu: dir.0.join("menu"),
            cache: dir.0.join("cache"),
            registry: format!(r"Software\GravifyTest\{}", std::process::id()),
            run: format!(r"Software\GravifyTest\{}-run", std::process::id()),
        };
        let from = dir.0.join("gravify-setup.exe");
        fs::write(&from, "one").unwrap();
        target.install(&from, "0.1.0", "old words").unwrap();
        fs::write(&from, "two").unwrap();
        let exe = target.install(&from, "0.2.0", "words").unwrap();
        assert_eq!(fs::read_to_string(&exe).unwrap(), "two");
        assert_eq!(fs::read_to_string(target.program.join(THIRD_PARTY)).unwrap(), "words");
        assert!(target.shortcut().exists());
        let key = windows_registry::CURRENT_USER.open(&target.registry).unwrap();
        assert_eq!(key.get_string("DisplayVersion").unwrap(), "0.2.0");
        target.updated(&exe, "0.3.0");
        target.updated(&dir.0.join("portable.exe"), "0.4.0");
        assert_eq!(key.get_string("DisplayVersion").unwrap(), "0.3.0");
        assert!(key.get_string("UninstallString").unwrap().ends_with("gravify.exe\" --uninstall"));
        // Windows writes out a folder that was given by its short name.
        let (to, id) = crate::shortcut::read(&target.shortcut()).unwrap();
        assert_eq!((to.canonicalize().unwrap(), &*id), (exe.canonicalize().unwrap(), APP_ID));

        let run = windows_registry::CURRENT_USER.create(&target.run).unwrap();
        run.set_string("gravify", "x").unwrap();
        assert!(target.uninstall(&dir.0).is_empty());
        assert!(run.get_string("gravify").is_err());
        assert!(!target.program.exists() && !target.shortcut().exists());
        assert!(windows_registry::CURRENT_USER.open(&target.registry).is_err());
        let _ = windows_registry::CURRENT_USER.remove_tree(r"Software\GravifyTest");
    }

    #[test]
    fn uninstall_removes_song_and_picture_caches() {
        let dir = Folder::new("caches");
        let local = dir.0.join("local");
        let roaming = dir.0.join("roaming");
        let mut target = Target::below(local.clone(), roaming).unwrap();
        target.registry = format!(r"Software\GravifyTest\{}-caches", std::process::id());
        target.run = format!(r"Software\GravifyTest\{}-caches-run", std::process::id());

        let songs = local.join("gravify").join("songs");
        let pictures = local.join("gravify").join("cache").join("pictures");
        let shell = local.join("gravify").join("shell");
        fs::create_dir_all(&songs).unwrap();
        fs::create_dir_all(&pictures).unwrap();
        fs::create_dir_all(&shell).unwrap();
        let update = local.join("gravify").join("update");
        fs::create_dir_all(&update).unwrap();
        fs::write(update.join("state.json"), "{}").unwrap();
        fs::write(songs.join("a.ogg"), "song").unwrap();
        fs::write(pictures.join("b.img"), "pic").unwrap();
        fs::write(shell.join("c.ico"), "ico").unwrap();

        let leftover = target.uninstall(&dir.0);
        assert!(leftover.is_empty(), "leftover: {leftover:?}");
        assert!(!songs.exists(), "song cache must be removed on uninstall");
        assert!(!pictures.exists(), "picture cache must be removed on uninstall");
        assert!(!shell.exists(), "shell cache must be removed on uninstall");
        assert!(!update.exists(), "what the updater kept must be removed on uninstall");
    }
}
