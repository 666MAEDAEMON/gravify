//! macOS login item (user LaunchAgent plist), `spotify:` default URL scheme handler, and Dock icon.

use crate::platform::common::{self, Icon};
use gravify_runtime::Autostart;
use objc2::{AnyThread, MainThreadMarker};
use objc2_app_kit::{NSApplication, NSImage};
use objc2_foundation::{NSBundle, NSData};
use std::ffi::c_void;
use std::fs;
use std::path::{Path, PathBuf};

const BUNDLE_ID: &str = "com.loreanxavier.gravify";

#[link(name = "CoreServices", kind = "framework")]
extern "C" {
    fn LSSetDefaultHandlerForURLScheme(in_url_scheme: *const c_void, in_handler_bundle_id: *const c_void) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFStringCreateWithBytes(
        alloc: *const c_void,
        bytes: *const u8,
        num_bytes: isize,
        encoding: u32,
        is_external_representation: bool,
    ) -> *const c_void;
    fn CFRelease(cf: *const c_void);
}

const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;

fn launch_agent_file() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    Some(home.join("Library/LaunchAgents/com.loreanxavier.gravify.plist"))
}

pub fn set_autostart(mode: Autostart, exe: &Path) -> std::io::Result<()> {
    let Some(path) = launch_agent_file() else { return Ok(()) };
    match common::launch_agent_plist(&exe.display().to_string(), mode) {
        Some(plist) => {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(path, plist)
        }
        None => match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        },
    }
}

pub fn set_spotify_links(enable: bool) {
    if !enable {
        return;
    }
    let bundle_id =
        NSBundle::mainBundle().bundleIdentifier().map(|s| s.to_string()).unwrap_or_else(|| BUNDLE_ID.into());
    unsafe {
        let scheme =
            CFStringCreateWithBytes(std::ptr::null(), b"spotify".as_ptr(), 7, K_CF_STRING_ENCODING_UTF8, false);
        let handler = CFStringCreateWithBytes(
            std::ptr::null(),
            bundle_id.as_ptr(),
            bundle_id.len() as isize,
            K_CF_STRING_ENCODING_UTF8,
            false,
        );
        if !scheme.is_null() && !handler.is_null() {
            LSSetDefaultHandlerForURLScheme(scheme, handler);
        }
        if !scheme.is_null() {
            CFRelease(scheme);
        }
        if !handler.is_null() {
            CFRelease(handler);
        }
    }
}

pub fn apply_dock_icon(mtm: MainThreadMarker, icon: &Icon) {
    let Ok(png) = icon.png_bytes(512) else { return };
    let data = NSData::with_bytes(&png);
    let image = NSImage::initWithData(NSImage::alloc(), &data);
    if let Some(image) = image {
        let app = NSApplication::sharedApplication(mtm);
        unsafe { app.setApplicationIconImage(Some(&image)) };
    }
}

pub fn unregister() {
    if let Some(path) = launch_agent_file() {
        let _ = fs::remove_file(path);
    }
}
