//! The dialogs of Windows to choose a file or a folder.

use super::Icon;
use ::windows::core::{w, GUID, HSTRING, PCWSTR, PWSTR};
use ::windows::Win32::Foundation::{ERROR_CANCELLED, HWND};
use ::windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use ::windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use ::windows::Win32::UI::Shell::{
    FileOpenDialog, IFileOpenDialog, FOS_DONTADDTORECENT, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR,
    FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
};
use ::windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONWARNING, MB_OK};
use gravify_model::ImageSet;
use gravify_ui::words::t;
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

/// The window cannot be used while one is open, but the tray can.
static OPEN: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Folder,
    /// For the program.
    Icon,
    /// For a playlist. Other pictures than the accepted ones are listed too: choosing one says what is accepted.
    Picture,
    /// One of ours, or the colors of Spicetify.
    Theme,
}

impl Pick {
    /// Names and their patterns, the first one chosen.
    fn types(self) -> &'static [(&'static str, PCWSTR)] {
        const ICONS: &[(&str, PCWSTR)] = &[("Icons and PNG files", w!("*.ico;*.png"))];
        const PICTURES: &[(&str, PCWSTR)] = &[
            ("Image files", w!("*.jpg;*.jpeg;*.jfif;*.png;*.gif;*.webp;*.bmp;*.avif;*.tif;*.tiff")),
            ("All files", w!("*.*")),
        ];
        const THEMES: &[(&str, PCWSTR)] = &[("Themes", w!("*.json;*.ini"))];
        match self {
            Self::Folder => &[],
            Self::Icon => ICONS,
            Self::Picture => PICTURES,
            Self::Theme => THEMES,
        }
    }
    /// Windows remembers the last folder for each of these.
    fn id(self) -> GUID {
        const FIRST: u128 = 0x8f1c_52d7_3b0e_4c69_a4d1_6e27_90b5_c300;
        GUID::from_u128(FIRST + self as u128)
    }
}

/// Opens dialogs in front of a window, which may belong to another thread.
#[derive(Clone, Copy, Debug)]
pub struct Picker {
    pub owner: isize,
    /// Nobody is there to choose.
    pub quiet: bool,
}

impl Picker {
    /// Waits for the user, so it needs a thread of its own. `None` when nothing was chosen.
    pub fn open(self, what: Pick) -> Option<PathBuf> {
        if self.quiet {
            return None;
        }
        self.open_with(what, |_| Ok(()))
    }

    fn open_with(
        self,
        what: Pick,
        prepare: impl FnOnce(&IFileOpenDialog) -> ::windows::core::Result<()>,
    ) -> Option<PathBuf> {
        if OPEN.swap(true, Ordering::AcqRel) {
            return None;
        }
        let chosen = unsafe {
            let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let chosen = ask(self.owner, what, prepare);
            if com.is_ok() {
                CoUninitialize();
            }
            chosen
        };
        OPEN.store(false, Ordering::Release);
        match chosen {
            Ok(path) => Some(path),
            Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => None,
            Err(e) => {
                gravify_log::trouble!("app", "The file dialog did not open: {}", e.message());
                None
            }
        }
    }

    /// Asks for an icon and looks at it. Tells the user when the file is none.
    pub fn icon(self) -> Option<(String, ImageSet)> {
        let path = self.open(Pick::Icon)?;
        match Icon::File(path.clone()).preview() {
            Ok(preview) => Some((path.into_os_string().into_string().ok()?, preview)),
            Err(e) => {
                gravify_log::trouble!("app", "The icon cannot be used: {e}");
                let text = HSTRING::from(t("This file can't be used as an icon. Choose a PNG or ICO file."));
                unsafe { MessageBoxW(self.owner(), &text, w!("gravify"), MB_OK | MB_ICONWARNING) };
                None
            }
        }
    }

    fn owner(self) -> Option<HWND> {
        (self.owner != 0).then_some(HWND(self.owner as _))
    }
}

unsafe fn ask(
    owner: isize,
    what: Pick,
    prepare: impl FnOnce(&IFileOpenDialog) -> ::windows::core::Result<()>,
) -> ::windows::core::Result<PathBuf> {
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetClientGuid(&what.id())?;
        let folder = if what == Pick::Folder { FOS_PICKFOLDERS } else { FOS_FILEMUSTEXIST };
        let ours = FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_NOCHANGEDIR | FOS_DONTADDTORECENT;
        dialog.SetOptions(dialog.GetOptions()? | ours | folder)?;
        let names: Vec<_> = what.types().iter().map(|(name, _)| HSTRING::from(t(name))).collect();
        let types: Vec<_> = names
            .iter()
            .zip(what.types())
            .map(|(name, (_, patterns))| COMDLG_FILTERSPEC { pszName: PCWSTR(name.as_ptr()), pszSpec: *patterns })
            .collect();
        if !types.is_empty() {
            dialog.SetFileTypes(&types)?;
        }
        prepare(&dialog)?;
        dialog.Show(Picker { owner, quiet: false }.owner())?;
        let name: PWSTR = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = OsString::from_wide(name.as_wide());
        CoTaskMemFree(Some(name.0 as _));
        Ok(path.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::windows::core::BOOL;
    use ::windows::Win32::Foundation::{LPARAM, WPARAM};
    use ::windows::Win32::UI::Shell::{IShellItem, SHCreateItemFromParsingName};
    use ::windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, IDCANCEL, IDOK, WM_COMMAND,
    };
    use std::path::Path;
    use std::time::{Duration, Instant};

    #[test]
    fn nobody_is_asked_in_the_lab() {
        let quiet = Picker { owner: 0, quiet: true };
        assert_eq!(quiet.open(Pick::Folder), None);
        assert_eq!(quiet.icon(), None);
    }

    #[test]
    fn each_kind_remembers_its_own_folder() {
        assert_ne!(Pick::Folder.id(), Pick::Icon.id());
        assert_ne!(Pick::Icon.id(), Pick::Picture.id());
        assert_ne!(Pick::Picture.id(), Pick::Theme.id());
    }

    unsafe extern "system" fn dialog_of_ours(window: HWND, found: LPARAM) -> BOOL {
        let (mut process, mut class) = (0, [0; 16]);
        let named = unsafe {
            GetWindowThreadProcessId(window, Some(&mut process));
            let end = GetClassNameW(window, &mut class) as usize;
            String::from_utf16_lossy(&class[..end]) == "#32770" && IsWindowVisible(window).as_bool()
        };
        let ours = named && process == std::process::id();
        if ours {
            unsafe { *(found.0 as *mut isize) = window.0 as isize };
        }
        BOOL::from(!ours)
    }

    fn dialog() -> isize {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            let mut found = 0isize;
            let _ = unsafe { EnumWindows(Some(dialog_of_ours), LPARAM(&raw mut found as isize)) };
            if found != 0 || Instant::now() > end {
                return found;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Opens a dialog in `dir`, with `name` typed in, and presses a button.
    fn choose(what: Pick, dir: &Path, name: Option<&str>, button: i32) -> Option<PathBuf> {
        let (dir, name) = (HSTRING::from(dir), name.map(HSTRING::from));
        let open = std::thread::spawn(move || {
            Picker { owner: 0, quiet: false }.open_with(what, |dialog| unsafe {
                let item: IShellItem = SHCreateItemFromParsingName(&dir, None)?;
                dialog.SetFolder(&item)?;
                name.map_or(Ok(()), |n| dialog.SetFileName(&n))
            })
        });
        let window = dialog();
        assert_ne!(window, 0, "no dialog");
        // The list of files has to be there.
        std::thread::sleep(Duration::from_secs(1));
        assert_eq!(Picker { owner: 0, quiet: false }.open(Pick::Picture), None, "a second dialog");
        let window = HWND(window as _);
        unsafe { PostMessageW(Some(window), WM_COMMAND, WPARAM(button as usize), LPARAM(0)).unwrap() };
        open.join().unwrap()
    }

    #[test]
    // On a desktop that nobody sees, Windows cancels every dialog after five seconds.
    #[ignore = "opens dialogs in front of whoever sits at the PC"]
    fn real_dialogs_give_what_was_chosen() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path().canonicalize().unwrap();
        let dir = Path::new(dir.to_str().unwrap().trim_start_matches(r"\\?\"));
        std::fs::write(dir.join("Zoë 音.png"), b"x").unwrap();
        assert_eq!(choose(Pick::Picture, dir, Some("Zoë 音.png"), IDOK.0), Some(dir.join("Zoë 音.png")));
        assert_eq!(choose(Pick::Icon, dir, Some("Zoë 音.png"), IDOK.0), Some(dir.join("Zoë 音.png")));
        assert_eq!(choose(Pick::Folder, dir, None, IDOK.0).as_deref(), Some(dir));
        assert_eq!(choose(Pick::Folder, dir, None, IDCANCEL.0), None);
        for what in [Pick::Folder, Pick::Icon, Pick::Picture, Pick::Theme] {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).unwrap();
                dialog.SetClientGuid(&what.id()).unwrap();
                dialog.ClearClientData().unwrap();
            }
        }
    }
}
