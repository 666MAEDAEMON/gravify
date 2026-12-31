//! Linux `.desktop` entries for autostart and `spotify:` URI scheme handling.

use crate::platform::common;
use gravify_runtime::Autostart;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn config_home() -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
}

fn data_home() -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
}

fn autostart_file() -> Option<PathBuf> {
    Some(config_home()?.join("autostart/gravify.desktop"))
}

fn application_file() -> Option<PathBuf> {
    Some(data_home()?.join("applications/gravify.desktop"))
}

fn mimeapps_file() -> Option<PathBuf> {
    Some(config_home()?.join("mimeapps.list"))
}

pub fn set_autostart(mode: Autostart, exe: &Path) -> std::io::Result<()> {
    let Some(path) = autostart_file() else { return Ok(()) };
    match common::desktop_entry_autostart(&exe.display().to_string(), mode) {
        Some(content) => {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(path, content)
        }
        None => match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        },
    }
}

pub fn set_spotify_links(enable: bool, exe: &Path, icon: Option<&Path>) -> std::io::Result<()> {
    if enable {
        if let Some(app_file) = application_file() {
            if let Some(parent) = app_file.parent() {
                fs::create_dir_all(parent)?;
            }
            let icon_str = icon.map(|p| p.display().to_string()).unwrap_or_else(|| "gravify".into());
            let entry = common::desktop_entry_handler(&exe.display().to_string(), &icon_str);
            fs::write(&app_file, entry)?;
        }
        let ran = Command::new("xdg-mime")
            .args(["default", "gravify.desktop", "x-scheme-handler/spotify"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if !ran {
            update_mimeapps(true)?;
        }
    } else {
        update_mimeapps(false)?;
    }
    Ok(())
}

pub fn update_icon(exe: &Path, icon: &Path) {
    let Some(app_file) = application_file() else { return };
    if app_file.exists() {
        let entry = common::desktop_entry_handler(&exe.display().to_string(), &icon.display().to_string());
        let _ = fs::write(app_file, entry);
    }
}

pub fn unregister() {
    if let Some(path) = autostart_file() {
        let _ = fs::remove_file(path);
    }
    let _ = update_mimeapps(false);
    if let Some(path) = application_file() {
        let _ = fs::remove_file(path);
    }
}

fn update_mimeapps(enable: bool) -> std::io::Result<()> {
    let Some(path) = mimeapps_file() else { return Ok(()) };
    // Another error than a missing file must not end in a new file without the choices of other programs.
    let existing = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    let updated = common::update_mimeapps_list(&existing, enable);
    if updated != existing {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, updated)?;
    }
    Ok(())
}
