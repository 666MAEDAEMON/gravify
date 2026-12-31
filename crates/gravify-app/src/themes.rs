//! The files of the Themes page: a theme to import, a picture for behind the panels, a folder for an export. The user is
//! asked on a thread of its own, and only what was chosen is read or written.

use crate::platform::Pick;
use gravify_state::theme::Intent;
use gravify_state::{Event, SettingsTask};
use std::path::{Path, PathBuf};

/// A theme has a few kilobytes. Whatever is larger is another file.
const LARGEST: u64 = 1 << 20;

pub fn is_ours(task: &SettingsTask) -> bool {
    matches!(task, SettingsTask::PickTheme | SettingsTask::PickBackdrop | SettingsTask::SaveTheme { .. })
}

/// Returns at once. `reply` gets nothing when the user chose nothing.
pub fn start(
    task: SettingsTask,
    pick: impl FnOnce(Pick) -> Option<PathBuf> + Send + 'static,
    reply: impl FnOnce(Event) + Send + 'static,
) {
    std::thread::spawn(move || answer(task, pick).map(|intent| reply(Event::Theme(intent))));
}

fn answer(task: SettingsTask, pick: impl FnOnce(Pick) -> Option<PathBuf>) -> Option<Intent> {
    Some(match task {
        SettingsTask::PickTheme => {
            let path = pick(Pick::Theme)?;
            // Every theme of Spicetify has a file of the same name. Its folder says which one it is.
            let folder = path.parent().and_then(Path::file_name).unwrap_or_default();
            let file = Path::new(folder).join(path.file_name()?).to_string_lossy().into_owned();
            match read(&path) {
                Ok(text) => Intent::Import { file, text },
                Err(e) => Intent::Exported(Err(e.to_string())),
            }
        }
        SettingsTask::PickBackdrop => Intent::Picture(pick(Pick::Picture)?.into_os_string().into_string().ok()?),
        SettingsTask::SaveTheme { name, text } => {
            let folder = pick(Pick::Folder)?;
            Intent::Exported(write(&folder, &name, &text).map_err(|e| e.to_string()))
        }
        _ => return None,
    })
}

fn read(path: &Path) -> std::io::Result<String> {
    if path.metadata()?.len() > LARGEST {
        return Err(std::io::Error::other("The file is too large for a theme."));
    }
    Ok(String::from_utf8_lossy(&std::fs::read(path)?).into_owned())
}

/// Returns the name of the file. An existing one is never replaced.
fn write(folder: &Path, name: &str, text: &str) -> std::io::Result<String> {
    let clean: String = name.chars().map(|c| if c.is_alphanumeric() || " -_".contains(c) { c } else { '-' }).collect();
    let clean = clean.trim();
    let stem = if clean.is_empty() { "theme" } else { clean };
    for n in 1..1000 {
        let file = if n == 1 { format!("{stem}.gravify.json") } else { format!("{stem} {n}.gravify.json") };
        match std::fs::OpenOptions::new().write(true).create_new(true).open(folder.join(&file)) {
            Ok(mut to) => {
                std::io::Write::write_all(&mut to, text.as_bytes())?;
                return Ok(file);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(std::io::ErrorKind::AlreadyExists.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_theme_goes_out_and_comes_back_and_nothing_is_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let task = || SettingsTask::SaveTheme { name: "Tea / Time".into(), text: "{}".into() };
        let folder = |what| (what == Pick::Folder).then(|| dir.path().to_owned());
        assert_eq!(answer(task(), folder), Some(Intent::Exported(Ok("Tea - Time.gravify.json".into()))));
        assert_eq!(answer(task(), folder), Some(Intent::Exported(Ok("Tea - Time 2.gravify.json".into()))));
        let file = dir.path().join("Tea - Time.gravify.json");
        let Some(Intent::Import { file, text }) = answer(SettingsTask::PickTheme, |_| Some(file)) else { panic!() };
        assert!(file.ends_with("Tea - Time.gravify.json") && file.len() > "Tea - Time.gravify.json".len());
        assert_eq!(text, "{}");
        assert_eq!(answer(SettingsTask::PickTheme, |_| None), None);
    }

    #[test]
    fn a_file_that_cannot_be_read_is_told() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("color.ini");
        assert!(matches!(answer(SettingsTask::PickTheme, |_| Some(missing)), Some(Intent::Exported(Err(_)))));
    }
}
