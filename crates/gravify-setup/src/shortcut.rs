//! The entry in the start menu. It carries the app id, which ties the window, its taskbar button and toasts together.

use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use windows::core::{Interface, Result, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::System::Com::StructuredStorage::{PropVariantToStringAlloc, PROPVARIANT};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
    STGM_READ,
};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

fn link() -> Result<IShellLinkW> {
    unsafe {
        // Already initialized in another way is fine: the shell link works in both.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
    }
}

pub fn write(at: &Path, exe: &Path, app_id: &str) -> Result<()> {
    let link = link()?;
    let (exe, at) = (wide(exe), wide(at));
    unsafe {
        link.SetPath(PCWSTR(exe.as_ptr()))?;
        link.SetIconLocation(PCWSTR(exe.as_ptr()), 0)?;
        link.SetDescription(&HSTRING::from("Spotify client"))?;
        let store: IPropertyStore = link.cast()?;
        store.SetValue(&PKEY_AppUserModel_ID, &PROPVARIANT::from(app_id))?;
        store.Commit()?;
        link.cast::<IPersistFile>()?.Save(PCWSTR(at.as_ptr()), true)
    }
}

/// The program a shortcut starts, and its app id.
pub fn read(at: &Path) -> Result<(PathBuf, String)> {
    let link = link()?;
    let at = wide(at);
    let mut path = [0u16; 1024];
    unsafe {
        link.cast::<IPersistFile>()?.Load(PCWSTR(at.as_ptr()), STGM_READ)?;
        link.GetPath(&mut path, std::ptr::null_mut(), 0)?;
        let value = link.cast::<IPropertyStore>()?.GetValue(&PKEY_AppUserModel_ID)?;
        let text: PWSTR = PropVariantToStringAlloc(&value)?;
        let id = text.to_string().unwrap_or_default();
        CoTaskMemFree(Some(text.0 as _));
        let end = path.iter().position(|c| *c == 0).unwrap_or(path.len());
        Ok((PathBuf::from(String::from_utf16_lossy(&path[..end])), id))
    }
}
