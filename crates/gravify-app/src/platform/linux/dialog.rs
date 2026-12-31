//! Linux file/folder pickers via XDG Desktop Portal (`org.freedesktop.portal.FileChooser`)
//! with `zenity` / `kdialog` fallback, plus confirmation dialogs.

use crate::platform::common::{self, Icon, Question};
use gravify_model::ImageSet;
use gravify_ui::words::t;
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use zbus::blocking::{Connection, MessageIterator, Proxy};
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};
use zbus::MatchRule;

static OPEN: AtomicBool = AtomicBool::new(false);
static TOKEN_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Folder,
    Icon,
    Picture,
    Theme,
}

#[derive(Clone, Copy, Debug)]
pub struct Picker {
    pub quiet: bool,
}

impl Picker {
    pub fn open(self, what: Pick) -> Option<PathBuf> {
        if self.quiet || OPEN.swap(true, Ordering::AcqRel) {
            return None;
        }
        let chosen = portal_open(what).unwrap_or_else(|| fallback_open(what));
        OPEN.store(false, Ordering::Release);
        chosen
    }

    pub fn icon(self) -> Option<(String, ImageSet)> {
        let path = self.open(Pick::Icon)?;
        match Icon::File(path.clone()).preview() {
            Ok(preview) => Some((path.into_os_string().into_string().ok()?, preview)),
            Err(e) => {
                gravify_log::trouble!("app", "The icon cannot be used: {e}");
                warn(t("This file can't be used as an icon. Choose a PNG or ICO file."));
                None
            }
        }
    }
}

pub fn confirm(question: Question, quiet: bool) -> bool {
    if quiet {
        return true;
    }
    let text = t(question.text());
    if let Ok(status) = Command::new("zenity")
        .args(["--question", "--title=gravify", "--text", text])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
    {
        return status.success();
    }
    if let Ok(status) = Command::new("kdialog")
        .args(["--title", "gravify", "--yesno", text])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
    {
        return status.success();
    }
    gravify_log::trouble!("app", "Confirmation dialog unavailable (install zenity or kdialog): {text}");
    false
}

fn warn(text: &str) {
    if Command::new("zenity")
        .args(["--warning", "--title=gravify", "--text", text])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok()
    {
        return;
    }
    let _ = Command::new("kdialog")
        .args(["--title", "gravify", "--sorry", text])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// Opens a file or directory chooser through `org.freedesktop.portal.FileChooser`. `None` without a portal,
/// `Some(None)` when the dialog was cancelled.
fn portal_open(what: Pick) -> Option<Option<PathBuf>> {
    let conn = Connection::session().ok()?;
    let unique = conn.unique_name()?.as_str().trim_start_matches(':').replace('.', "_");
    let token = format!("gravify_{}_{}", std::process::id(), TOKEN_SEQ.fetch_add(1, Ordering::Relaxed));
    let expected_path = format!("/org/freedesktop/portal/desktop/request/{unique}/{token}");

    let rule = MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface("org.freedesktop.portal.Request")
        .ok()?
        .member("Response")
        .ok()?
        .path(expected_path.as_str())
        .ok()?
        .build();
    let mut iter = MessageIterator::for_match_rule(rule, &conn, None).ok()?;

    let proxy = Proxy::new(
        &conn,
        "org.freedesktop.portal.Desktop",
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.FileChooser",
    )
    .ok()?;

    let title = match what {
        Pick::Folder => t("Choose a folder"),
        Pick::Icon => t("Choose an icon"),
        Pick::Picture => t("Choose a picture"),
        Pick::Theme => t("Choose a theme"),
    };

    let mut options: HashMap<&str, Value<'_>> = HashMap::new();
    options.insert("handle_token", Value::from(token.as_str()));
    options.insert("modal", Value::from(true));
    options.insert("multiple", Value::from(false));
    if what == Pick::Folder {
        options.insert("directory", Value::from(true));
    } else {
        let filters: Vec<(String, Vec<(u32, String)>)> = match what {
            Pick::Icon => vec![(t("Icons and PNG files").to_string(), vec![(0, "*.png".into()), (0, "*.ico".into())])],
            Pick::Picture => vec![
                (
                    t("Image files").to_string(),
                    ["*.jpg", "*.jpeg", "*.jfif", "*.png", "*.gif", "*.webp", "*.bmp", "*.avif", "*.tif", "*.tiff"]
                        .into_iter()
                        .map(|p| (0, p.to_string()))
                        .collect(),
                ),
                (t("All files").to_string(), vec![(0, "*".into())]),
            ],
            Pick::Theme => vec![(t("Themes").to_string(), vec![(0, "*.json".into()), (0, "*.ini".into())])],
            Pick::Folder => Vec::new(),
        };
        if !filters.is_empty() {
            options.insert("filters", Value::from(filters));
        }
    }

    let _handle: OwnedObjectPath = proxy.call("OpenFile", &("", title, options)).ok()?;

    let msg = iter.next()?.ok()?;
    let (code, results): (u32, HashMap<String, OwnedValue>) = msg.body().deserialize().ok()?;
    if code != 0 {
        return Some(None);
    }
    let uris: Vec<String> = results.get("uris")?.clone().try_into().ok()?;
    Some(uris.first().and_then(|u| common::decode_file_uri(u)))
}

fn fallback_open(what: Pick) -> Option<PathBuf> {
    let mut cmd = Command::new("zenity");
    cmd.args(["--file-selection", "--title=gravify"]);
    match what {
        Pick::Folder => {
            cmd.arg("--directory");
        }
        Pick::Icon => {
            cmd.arg("--file-filter=Icons and PNG files | *.png *.ico");
        }
        Pick::Picture => {
            cmd.arg("--file-filter=Image files | *.jpg *.jpeg *.png *.webp *.gif *.bmp *.avif *.tif *.tiff");
            cmd.arg("--file-filter=All files | *");
        }
        Pick::Theme => {
            cmd.arg("--file-filter=Themes | *.json *.ini");
        }
    }
    if let Ok(out) = cmd.stdin(Stdio::null()).stderr(Stdio::null()).output() {
        if out.status.success() {
            let line = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !line.is_empty() {
                return Some(PathBuf::from(line));
            }
        }
        return None;
    }

    let mut kdialog = Command::new("kdialog");
    match what {
        Pick::Folder => {
            kdialog.arg("--getexistingdirectory");
        }
        Pick::Icon => {
            kdialog.args(["--getopenfilename", ".", "*.png *.ico|Icons and PNG files"]);
        }
        Pick::Picture => {
            kdialog.args(["--getopenfilename", ".", "*.jpg *.jpeg *.png *.webp *.gif *.bmp|Image files"]);
        }
        Pick::Theme => {
            kdialog.args(["--getopenfilename", ".", "*.json *.ini|Themes"]);
        }
    }
    let out = kdialog.stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let line = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!line.is_empty()).then(|| PathBuf::from(line))
}
