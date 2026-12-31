//! Platform-neutral facade over OS integration so `main.rs`, `host.rs`, and `frame.rs` do not depend on OS details.

pub mod common;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
mod stub;

#[cfg(windows)]
pub use crate::windows::{end_running, release_pages, screen_size, system, unregister, Native, Pick, Program, PRODUCT};

#[cfg(target_os = "linux")]
pub use linux::{release_pages, unregister, Native, Pick, Program, PRODUCT};

#[cfg(target_os = "macos")]
pub use macos::{release_pages, unregister, Native, Pick, Program, PRODUCT};

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
pub use stub::{release_pages, unregister, Native, Pick, Program, PRODUCT};

use gravify_state::settings::Language;
use gravify_ui::rust_glass::{winit::window::Window, WindowPlacement};

/// Says why the program ends before there is a window to say it in. A program without a console would only be gone.
/// `quiet` when the version before this one waits for the end of this one: it comes back and works.
pub fn complain(words: &str, quiet: bool) {
    gravify_log::trouble!("app", "{words}");
    #[cfg(all(windows, not(feature = "silent")))]
    if !quiet {
        crate::windows::complain(words);
    }
    #[cfg(all(target_os = "macos", not(feature = "silent")))]
    if !quiet {
        let script = "on run words\ndisplay alert \"gravify\" message (item 1 of words) as critical\nend run";
        let _ = std::process::Command::new("osascript").args(["-e", script, words]).status();
    }
    #[cfg(any(feature = "silent", not(any(windows, target_os = "macos"))))]
    let _ = quiet;
}

/// True on platforms where the OS draws window titlebar decorations (Linux, macOS).
pub fn uses_native_frame() -> bool {
    !cfg!(windows)
}

/// Seconds the clock on the wall is ahead of Greenwich now.
#[cfg(windows)]
pub fn utc_offset() -> i64 {
    use windows::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
    let mut zone = TIME_ZONE_INFORMATION::default();
    let season = match unsafe { GetTimeZoneInformation(&mut zone) } {
        1 => zone.StandardBias,
        2 => zone.DaylightBias,
        _ => 0,
    };
    // It says what has to be added to the time here to get the one in Greenwich.
    -60 * i64::from(zone.Bias + season)
}

/// Seconds the clock on the wall is ahead of Greenwich now.
#[cfg(unix)]
pub fn utc_offset() -> i64 {
    let mut here: libc::tm = unsafe { std::mem::zeroed() };
    let now = unsafe { libc::time(std::ptr::null_mut()) };
    if unsafe { libc::localtime_r(&now, &mut here) }.is_null() {
        0
    } else {
        here.tm_gmtoff as i64
    }
}

#[cfg(not(any(windows, unix)))]
pub fn utc_offset() -> i64 {
    0
}

/// The first of the languages of the system that gravify speaks.
pub fn language() -> Option<Language> {
    Language::of_systems(languages())
}

/// What Windows itself is shown in, not how it writes dates and numbers.
#[cfg(windows)]
fn languages() -> Vec<String> {
    use windows::core::PWSTR;
    use windows::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
    let (mut count, mut names, mut len) = (0, [0; 1024], 1024);
    let to = Some(PWSTR(names.as_mut_ptr()));
    if unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &mut count, to, &mut len) }.is_err() {
        return Vec::new();
    }
    names.split(|c| *c == 0).filter(|name| !name.is_empty()).map(String::from_utf16_lossy).collect()
}

#[cfg(target_os = "macos")]
fn languages() -> Vec<String> {
    objc2_foundation::NSLocale::preferredLanguages().iter().map(|name| name.to_string()).collect()
}

/// As gettext looks for them. Without a language there is nothing to translate into.
#[cfg(not(any(windows, target_os = "macos")))]
fn languages() -> Vec<String> {
    let of = |name| std::env::var(name).unwrap_or_default();
    let set = ["LC_ALL", "LC_MESSAGES", "LANG"].map(of).into_iter().find(|v| !v.is_empty()).unwrap_or_default();
    if set.is_empty() || set == "C" || set == "POSIX" {
        return Vec::new();
    }
    of("LANGUAGE").split(':').map(str::to_owned).chain([set]).collect()
}

/// Reads the current window placement in logical points. Returns `None` in fullscreen.
pub fn window_placement(window: &Window) -> Option<WindowPlacement> {
    #[cfg(windows)]
    {
        gravify_ui::rust_glass::window_frame::placement(window)
    }
    #[cfg(not(windows))]
    {
        if window.fullscreen().is_some() {
            return None;
        }
        let scale = window.scale_factor().max(0.5);
        let pos = window.outer_position().ok()?;
        let size = window.inner_size();
        Some(WindowPlacement {
            left: (f64::from(pos.x) / scale).round() as i32,
            top: (f64::from(pos.y) / scale).round() as i32,
            width: (f64::from(size.width) / scale).round().max(1.0) as u32,
            height: (f64::from(size.height) / scale).round().max(1.0) as u32,
            maximized: window.is_maximized(),
        })
    }
}

/// Which system this is, for the log.
#[cfg(target_os = "macos")]
pub fn system() -> String {
    let version = objc2_foundation::NSProcessInfo::processInfo().operatingSystemVersion();
    let processor = std::env::consts::ARCH;
    format!("macOS {}.{}, {processor}", version.majorVersion, version.minorVersion)
}

/// Which system this is, for the log.
#[cfg(not(any(windows, target_os = "macos")))]
pub fn system() -> String {
    let told = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    let name = told.lines().find_map(|line| line.strip_prefix("PRETTY_NAME=")).unwrap_or(std::env::consts::OS);
    format!("{}, {}", name.trim_matches('"'), std::env::consts::ARCH)
}

/// Ends the running program before its file is replaced. Only Windows has an installed copy and needs this.
#[cfg(not(windows))]
pub fn end_running() {}

/// The size of the screen the window is on, in logical points.
#[cfg(not(windows))]
pub fn screen_size(window: &Window) -> Option<(i32, i32)> {
    let size = window.current_monitor()?.size();
    let scale = window.scale_factor().max(0.5);
    let points = |px: u32| (f64::from(px) / scale).round() as i32;
    Some((points(size.width), points(size.height)))
}

/// Keeps lab windows out of the OS taskbar where supported.
pub fn skip_taskbar(window: &Window) {
    #[cfg(windows)]
    {
        gravify_ui::rust_glass::winit::platform::windows::WindowExtWindows::set_skip_taskbar(window, true);
    }
    #[cfg(not(windows))]
    let _ = window;
}
