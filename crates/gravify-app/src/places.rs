//! Where gravify keeps its files.

use gravify_api::{default_data_dir, SessionConfig, LAB_MUTEX_NAME, PRODUCT_MUTEX_NAME};
use gravify_setup::Kind;
use gravify_ui::rust_glass::{WindowPlacement, WindowsFrame};
use std::path::PathBuf;

/// With `GRAVIFY_LAB_ASIDE` the windows are left of every screen and never take the focus: somebody may be working at
/// this PC.
pub fn aside(width: u32, height: u32) -> Option<WindowsFrame> {
    std::env::var_os("GRAVIFY_LAB_ASIDE")?;
    let placement = WindowPlacement { left: -20_000, top: 0, width, height, maximized: false };
    Some(WindowsFrame { placement: Some(placement), activate: false, recover_offscreen: false })
}

pub struct Places {
    pub session: SessionConfig,
    pub settings: PathBuf,
    /// Set where the usual cache folder is not used: in the lab and beside a portable copy.
    pub cache: Option<PathBuf>,
    lab: bool,
}

impl Places {
    /// `GRAVIFY_LAB` names a directory for a run that must not touch the installed app's files. The login is then the
    /// one in `GRAVIFY_LAB_SESSION`, used under the lock that the other lab tools take.
    ///
    /// `apart` names a second client that shares nothing with the first.
    pub fn find(kind: &Kind, apart: Option<&str>) -> Self {
        let Some(lab) = std::env::var_os("GRAVIFY_LAB").map(PathBuf::from) else {
            let home = match (kind, apart) {
                (Kind::Portable(data), None) => data.clone(),
                (Kind::Portable(data), Some(apart)) => data.join(apart),
                (_, Some(apart)) => default_data_dir().with_file_name(format!("gravify-{apart}")),
                (_, None) => {
                    return Self {
                        session: SessionConfig::product_default(),
                        settings: gravify_runtime::default_settings_path(),
                        cache: None,
                        lab: false,
                    }
                }
            };
            let mutex = apart.map_or(PRODUCT_MUTEX_NAME.into(), |a| format!("{PRODUCT_MUTEX_NAME}_{a}"));
            return Self {
                session: SessionConfig::new(home.join("session"), mutex),
                settings: home.join("settings.json"),
                cache: Some(home.join("cache")),
                lab: false,
            };
        };
        let lab = apart.map_or(lab.clone(), |a| lab.join(a));
        let session = std::env::var_os("GRAVIFY_LAB_SESSION").map_or_else(|| lab.join("session"), PathBuf::from);
        Self {
            session: SessionConfig::new(session, LAB_MUTEX_NAME),
            settings: lab.join("settings.json"),
            cache: Some(lab.join("cache")),
            lab: true,
        }
    }

    /// Whether this copy is a device of the account. With Connect a play button here can start another device, so a
    /// lab run has to ask for it. A portable copy is a device like any other.
    pub fn connects(&self) -> bool {
        !self.lab || std::env::var_os("GRAVIFY_LAB_CONNECT").is_some()
    }

    /// The list of installed extensions belongs to the settings, not to the cache.
    pub fn extensions(&self) -> PathBuf {
        self.settings.with_file_name("addons")
    }

    pub fn songs(&self) -> PathBuf {
        self.local().join("songs")
    }

    /// Translated lyrics, their settings and the languages for them.
    pub fn translation(&self) -> PathBuf {
        self.cache.as_ref().map_or_else(gravify_runtime::default_translation_dir, |c| c.with_file_name("translation"))
    }

    /// Tempo, key and loudness of songs on this PC.
    pub fn heard(&self) -> PathBuf {
        self.local().join("heard")
    }

    /// Icons and covers that Windows wants as files.
    pub fn shell(&self) -> PathBuf {
        self.local().join("shell")
    }

    /// Where a crash leaves its note. It stays on this computer.
    pub fn crash(&self) -> PathBuf {
        self.local().join("crash.txt")
    }

    /// What happened lately. It stays on this computer until the user copies it.
    pub fn log(&self) -> PathBuf {
        self.local().join("log.txt")
    }

    /// What the updater keeps between two starts.
    pub fn updates(&self) -> PathBuf {
        self.local().join("update")
    }

    fn local(&self) -> PathBuf {
        let local = || {
            #[cfg(windows)]
            {
                if let Some(dir) = std::env::var_os("LOCALAPPDATA") {
                    return PathBuf::from(dir).join("gravify");
                }
            }
            #[cfg(target_os = "macos")]
            {
                if let Some(home) = std::env::var_os("HOME") {
                    return PathBuf::from(home).join("Library").join("Caches").join("gravify");
                }
            }
            if let Some(xdg) = std::env::var_os("XDG_CACHE_HOME") {
                return PathBuf::from(xdg).join("gravify");
            }
            if let Some(home) = std::env::var_os("HOME") {
                return PathBuf::from(home).join(".cache").join("gravify");
            }
            std::env::temp_dir().join("gravify")
        };
        self.cache.clone().unwrap_or_else(local)
    }

    /// What a reset removes: the login, the settings and everything that was kept to be faster.
    pub fn everything(&self) -> Vec<PathBuf> {
        let pictures =
            self.cache.as_ref().map_or_else(gravify_runtime::default_picture_cache_dir, |c| c.join("pictures"));
        let s = &self.session;
        let login = [s.session_path(), s.staged_path(), s.backup_path()];
        // They lie beside the settings.
        let own = [
            "addons",
            "key-tempo.json",
            "key-tempo.damaged.json",
            "listening.json",
            "listening.damaged.json",
            "playlist-songs.json",
            "proxy-password.json",
        ];
        login
            .into_iter()
            .chain(own.map(|name| self.settings.with_file_name(name)))
            .chain([self.settings.clone(), self.songs(), self.shell(), self.translation(), self.heard(), pictures])
            .chain(gravify_log::files(&self.log()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_portable_copy_is_a_device_of_the_account_and_a_lab_run_is_not() {
        if std::env::var_os("GRAVIFY_LAB").is_some() || std::env::var_os("GRAVIFY_LAB_CONNECT").is_some() {
            return;
        }
        let mut places = Places::find(&Kind::Portable("data".into()), None);
        assert!(places.cache.is_some());
        assert!(places.connects());
        places.lab = true;
        assert!(!places.connects());
    }

    /// Their numbers, passwords and extensions would meet the next person who signs in.
    #[test]
    fn a_reset_leaves_nothing_beside_the_settings() {
        let places = Places::find(&Kind::Portable("data".into()), None);
        let all = places.everything();
        for name in ["listening.json", "key-tempo.json", "playlist-songs.json", "proxy-password.json"] {
            assert!(all.contains(&places.settings.with_file_name(name)), "{name}");
        }
        assert!(all.contains(&places.extensions()));
        assert!(all.contains(&places.heard()));
        assert!(all.contains(&places.log()));
    }

    #[test]
    fn a_portable_copy_keeps_translations_in_its_folder_and_an_installed_one_where_they_have_always_been() {
        if std::env::var_os("GRAVIFY_LAB").is_some() {
            return;
        }
        let find = |kind, apart| Places::find(&kind, apart).translation();
        assert_eq!(find(Kind::Portable("data".into()), None), PathBuf::from("data").join("translation"));
        assert_eq!(find(Kind::Portable("data".into()), Some("two")), PathBuf::from("data/two").join("translation"));
        let installed = find(Kind::Installed, None);
        assert_eq!(installed, default_data_dir().join("translation"));
        #[cfg(windows)]
        assert_eq!(installed, PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join("gravify/translation"));
        assert!(find(Kind::Installed, Some("two")).ends_with("gravify-two/translation"));
    }
}
