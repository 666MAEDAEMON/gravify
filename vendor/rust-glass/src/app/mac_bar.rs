//! The three round buttons of macOS inside a top bar that the app draws.

use objc2_app_kit::{NSView, NSWindowButton};
use objc2_foundation::NSPoint;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

/// From the edge of the window to the first button.
const LEFT: f64 = 20.;
/// What they take in all, with room behind them.
pub(super) const WIDTH: f32 = 72.;

/// Puts them in the middle of a bar of this height, in points. macOS moves them back when the window gets another size
/// or look, so this is for every frame. Says whether they are there.
pub(super) fn place(window: &Window, bar: f64) -> bool {
    let Ok(handle) = window.window_handle() else { return false };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else { return false };
    // SAFETY: the view of a window that is alive. Windows are only drawn on the main thread.
    let view: &NSView = unsafe { handle.ns_view.cast().as_ref() };
    let Some(window) = view.window() else { return false };
    let kinds = [NSWindowButton::CloseButton, NSWindowButton::MiniaturizeButton, NSWindowButton::ZoomButton];
    let [Some(close), Some(small), Some(zoom)] = kinds.map(|k| window.standardWindowButton(k)) else { return false };
    // What holds them is as high as the title bar was. Below its edge they would take no clicks.
    // SAFETY: only looked at here.
    let Some(holder) = (unsafe { close.superview().and_then(|v| v.superview()) }) else { return false };
    let mut area = holder.frame();
    let top = window.frame().size.height - bar;
    if area.size.height != bar || area.origin.y != top {
        (area.size.height, area.origin.y) = (bar, top);
        holder.setFrame(area);
    }
    let step = small.frame().origin.x - close.frame().origin.x;
    for (i, button) in [close, small, zoom].iter().enumerate() {
        let now = button.frame();
        let to = NSPoint::new(LEFT + step * i as f64, ((bar - now.size.height) / 2.).round());
        if now.origin != to {
            button.setFrameOrigin(to);
        }
    }
    true
}
