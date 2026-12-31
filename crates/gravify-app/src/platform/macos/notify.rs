//! macOS track-change notifications: uses `UNUserNotificationCenter` when running inside a `.app`
//! bundle (with authorization check), and falls back safely to `osascript` for unbundled binaries.

use super::{Ask, Asker};
use crate::platform::common::Now;
use block2::{Block, RcBlock};
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2_foundation::{NSBundle, NSString};
use std::process::{Command, Stdio};

#[link(name = "UserNotifications", kind = "framework")]
extern "C" {}

pub struct Notifier {
    bundled: bool,
    last_key: Option<String>,
    asked_permission: bool,
}

impl Notifier {
    pub fn new() -> Self {
        let bundled = NSBundle::mainBundle().bundleIdentifier().is_some();
        Self { bundled, last_key: None, asked_permission: false }
    }

    pub fn request_permission(&mut self, ask: Asker) {
        if !self.bundled || self.asked_permission {
            return;
        }
        self.asked_permission = true;
        let Some(cls) = AnyClass::get(c"UNUserNotificationCenter") else { return };
        unsafe {
            let center: Retained<AnyObject> = msg_send![cls, currentNotificationCenter];
            // UNAuthorizationOptionAlert (4)
            let options: usize = 1 << 2;
            let block = RcBlock::new(move |granted: Bool, _err: *mut AnyObject| {
                ask.ask(Ask::NotificationsBlocked(!granted.as_bool()));
            });
            let _: () = msg_send![&*center, requestAuthorizationWithOptions: options, completionHandler: &*block];
        }
    }

    pub fn wants(&mut self, now: &Now, enabled: bool, focused: bool) -> bool {
        if !enabled || !now.is_playing || now.is_ad() || now.title().is_empty() {
            return false;
        }
        let key = format!("{}:{}:{}", now.uri().map_or("", |u| u.as_str()), now.title(), now.artist());
        if self.last_key.as_deref() == Some(&key) {
            return false;
        }
        self.last_key = Some(key);
        !focused
    }

    pub fn show(&self, now: &Now) {
        let title = now.title().to_string();
        let artist = now.artist();
        let album = now.album();
        let body = if album.is_empty() { artist } else { format!("{artist} — {album}") };

        if self.bundled {
            if let (Some(center_cls), Some(content_cls), Some(req_cls)) = (
                AnyClass::get(c"UNUserNotificationCenter"),
                AnyClass::get(c"UNMutableNotificationContent"),
                AnyClass::get(c"UNNotificationRequest"),
            ) {
                unsafe {
                    let center: Retained<AnyObject> = msg_send![center_cls, currentNotificationCenter];
                    let content: Retained<AnyObject> = msg_send![content_cls, new];
                    let ns_title = NSString::from_str(&title);
                    let ns_body = NSString::from_str(&body);
                    let _: () = msg_send![&*content, setTitle: &*ns_title];
                    let _: () = msg_send![&*content, setBody: &*ns_body];
                    let id = NSString::from_str("gravify-now-playing");
                    let req: Retained<AnyObject> = msg_send![
                        req_cls,
                        requestWithIdentifier: &*id,
                        content: &*content,
                        trigger: std::ptr::null::<AnyObject>()
                    ];
                    let done: Option<&Block<dyn Fn(*mut AnyObject)>> = None;
                    let _: () = msg_send![&*center, addNotificationRequest: &*req, withCompletionHandler: done];
                    return;
                }
            }
        }

        // Unbundled dev binary fallback via AppleScript (never throws ObjC bundle exception).
        std::thread::spawn(move || {
            let esc = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
            let script = format!("display notification \"{}\" with title \"{}\"", esc(&body), esc(&title));
            let _ = Command::new("osascript")
                .args(["-e", &script])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        });
    }

    pub fn open_settings() {
        let _ = Command::new("open")
            .arg("x-apple.systempreferences:com.apple.preference.notifications")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
}
