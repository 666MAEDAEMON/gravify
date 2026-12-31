//! macOS native file/folder pickers (`NSOpenPanel`) and confirmation dialogs (`NSAlert`).

use crate::platform::common::{Icon, Question};
use dispatch2::DispatchQueue;
use gravify_model::ImageSet;
use gravify_ui::words::t;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSAlert, NSAlertFirstButtonReturn, NSAlertStyle, NSModalResponseOK, NSOpenPanel};
use objc2_foundation::NSString;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

static OPEN: AtomicBool = AtomicBool::new(false);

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
        let mut chosen = None;
        DispatchQueue::main().exec_sync(|| {
            let Some(mtm) = MainThreadMarker::new() else { return };
            let panel = NSOpenPanel::openPanel(mtm);
            panel.setAllowsMultipleSelection(false);
            match what {
                Pick::Folder => {
                    panel.setCanChooseDirectories(true);
                    panel.setCanChooseFiles(false);
                }
                Pick::Icon | Pick::Picture | Pick::Theme => {
                    panel.setCanChooseDirectories(false);
                    panel.setCanChooseFiles(true);
                }
            }
            if panel.runModal() == NSModalResponseOK {
                chosen = panel.URL().and_then(|url| url.path()).map(|p| PathBuf::from(p.to_string()));
            }
        });
        OPEN.store(false, Ordering::Release);
        chosen
    }

    pub fn icon(self) -> Option<(String, ImageSet)> {
        let path = self.open(Pick::Icon)?;
        match Icon::File(path.clone()).preview() {
            Ok(preview) => Some((path.into_os_string().into_string().ok()?, preview)),
            Err(e) => {
                gravify_log::trouble!("app", "The icon cannot be used: {e}");
                let msg = t("This file can't be used as an icon. Choose a PNG or ICO file.").to_string();
                DispatchQueue::main().exec_sync(move || {
                    if let Some(mtm) = MainThreadMarker::new() {
                        let alert = NSAlert::new(mtm);
                        alert.setAlertStyle(NSAlertStyle::Warning);
                        alert.setMessageText(&NSString::from_str("gravify"));
                        alert.setInformativeText(&NSString::from_str(&msg));
                        alert.runModal();
                    }
                });
                None
            }
        }
    }
}

pub fn confirm(question: Question, quiet: bool) -> bool {
    if quiet {
        return true;
    }
    let text = t(question.text()).to_string();
    let mut confirmed = false;
    DispatchQueue::main().exec_sync(|| {
        let Some(mtm) = MainThreadMarker::new() else { return };
        let alert = NSAlert::new(mtm);
        alert.setAlertStyle(NSAlertStyle::Informational);
        alert.setMessageText(&NSString::from_str("gravify"));
        alert.setInformativeText(&NSString::from_str(&text));
        alert.addButtonWithTitle(&NSString::from_str(t("OK")));
        alert.addButtonWithTitle(&NSString::from_str(t("Cancel")));
        confirmed = alert.runModal() == NSAlertFirstButtonReturn;
    });
    confirmed
}
