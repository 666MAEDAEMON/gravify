//! Whether other windows hide all of ours. A surface of DirectComposition is never told, so the windows in front of it are
//! looked at. Whoever asks stops moving when this says yes, so in doubt it says no.

use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows_sys::Win32::Graphics::Gdi::GetWindowRgnBox;
use windows_sys::Win32::System::StationsAndDesktops::{CloseDesktop, OpenInputDesktop, DESKTOP_READOBJECTS};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetWindow, GetWindowLongPtrW, IsIconic, IsWindowVisible, GWL_EXSTYLE, GW_HWNDPREV, WS_EX_LAYERED,
    WS_EX_NOREDIRECTIONBITMAP, WS_EX_TRANSPARENT,
};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// From one look to the next.
const EVERY: Duration = Duration::from_millis(450);
/// So many windows are looked at. The order may change on the way, and then there is no end.
const MOST: usize = 400;

#[derive(Default)]
pub(super) struct Covered {
    looked: Option<Instant>,
    is: bool,
}

impl Covered {
    /// `used` is a window with the focus: then it can be seen.
    pub fn look(&mut self, window: &impl HasWindowHandle, used: bool, now: Instant) -> bool {
        if used {
            *self = Self::default();
        } else if self.looked.is_none_or(|at| now.saturating_duration_since(at) >= EVERY) {
            self.looked = Some(now);
            self.is = match window.window_handle().map(|h| h.as_raw()) {
                Ok(RawWindowHandle::Win32(handle)) => is_covered(handle.hwnd.get()),
                _ => false,
            };
        }
        self.is
    }
}

fn is_covered(window: HWND) -> bool {
    if is_cloaked(window) || is_locked() {
        return true;
    }
    let Some(ours) = bounds(window) else { return false };
    let mut left = vec![ours];
    let mut above = window;
    for _ in 0..MOST {
        above = unsafe { GetWindow(above, GW_HWNDPREV) };
        if above == 0 {
            return false;
        }
        if let Some(front) = Some(above).filter(|w| hides(*w)).and_then(bounds) {
            left = left.iter().flat_map(|part| without(part, &front)).collect();
            if left.is_empty() {
                return true;
            }
        }
    }
    false
}

/// The PC is locked or asks for a password: what is shown then belongs to Windows, and nobody else may open it.
fn is_locked() -> bool {
    let shown = unsafe { OpenInputDesktop(0, 0, DESKTOP_READOBJECTS) };
    if shown == 0 {
        return true;
    }
    unsafe { CloseDesktop(shown) };
    false
}

/// On another virtual desktop, or an app that is asleep.
fn is_cloaked(window: HWND) -> bool {
    let mut cloaked = 0u32;
    let got = unsafe { DwmGetWindowAttribute(window, DWMWA_CLOAKED as u32, (&raw mut cloaked).cast(), 4) };
    got == 0 && cloaked != 0
}

/// Whether nothing behind it shines through.
fn hides(window: HWND) -> bool {
    let style = unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) } as u32;
    let mut shape = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    let shown = unsafe { IsWindowVisible(window) != 0 && IsIconic(window) == 0 };
    shown
        && style & (WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOREDIRECTIONBITMAP) == 0
        && !is_cloaked(window)
        && unsafe { GetWindowRgnBox(window, &mut shape) } == 0
}

/// Without the invisible edges to pull at.
fn bounds(window: HWND) -> Option<RECT> {
    let mut rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    let size = size_of::<RECT>() as u32;
    let got =
        unsafe { DwmGetWindowAttribute(window, DWMWA_EXTENDED_FRAME_BOUNDS as u32, (&raw mut rect).cast(), size) };
    (got == 0 && rect.left < rect.right && rect.top < rect.bottom).then_some(rect)
}

/// What is left of `part` beside `front`: above, below, left and right of it.
fn without(part: &RECT, front: &RECT) -> Vec<RECT> {
    let (top, bottom) = (part.top.max(front.top), part.bottom.min(front.bottom));
    let (left, right) = (part.left.max(front.left), part.right.min(front.right));
    if top >= bottom || left >= right {
        return vec![*part];
    }
    [
        RECT { bottom: top, ..*part },
        RECT { top: bottom, ..*part },
        RECT { top, bottom, right: left, ..*part },
        RECT { top, bottom, left: right, ..*part },
    ]
    .into_iter()
    .filter(|r| r.left < r.right && r.top < r.bottom)
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn left(ours: (i32, i32, i32, i32), fronts: &[(i32, i32, i32, i32)]) -> i64 {
        let rect = |(left, top, right, bottom)| RECT { left, top, right, bottom };
        let left = fronts.iter().fold(vec![rect(ours)], |parts, front| {
            parts.iter().flat_map(|part| without(part, &rect(*front))).collect()
        });
        left.iter().map(|r| i64::from(r.right - r.left) * i64::from(r.bottom - r.top)).sum()
    }

    #[test]
    fn a_window_is_covered_when_nothing_of_it_is_left() {
        let ours = (100, 100, 1100, 900);
        assert_eq!(left(ours, &[]), 800_000);
        assert_eq!(left(ours, &[(0, 0, 100, 2000), (1100, 0, 3000, 2000)]), 800_000, "beside it");
        assert_eq!(left(ours, &[(0, 0, 1920, 1080)]), 0);
        assert_eq!(left(ours, &[ours]), 0);
        assert_eq!(left(ours, &[(0, 0, 600, 1080), (600, 0, 1920, 1080)]), 0, "by two together");
        assert_eq!(left(ours, &[(0, 0, 600, 1080), (601, 0, 1920, 1080)]), 800, "a gap of one pixel");
        assert_eq!(left(ours, &[(300, 300, 500, 500), (400, 400, 600, 600)]), 800_000 - 70_000, "holes that meet");
        assert_eq!(left(ours, &[(0, 0, 1920, 820)]), 80_000, "the player at the bottom is still there");
    }

    /// Only reads. Prints what a look costs with the windows that are there.
    #[test]
    fn a_look_at_the_windows_takes_no_time() {
        use windows_sys::Win32::UI::WindowsAndMessaging::GetShellWindow;
        let desktop = unsafe { GetShellWindow() };
        if desktop == 0 {
            return;
        }
        let from = Instant::now();
        for _ in 0..20 {
            is_covered(desktop);
        }
        let each = from.elapsed() / 20;
        println!("{each:?} for each look from behind all windows");
        assert!(each < Duration::from_millis(20), "{each:?}");
    }
}
