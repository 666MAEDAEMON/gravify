//! Convert between the saved desktop coordinates, screen pixels and
//! WINDOWPLACEMENT workspace coordinates (which exclude a top/left taskbar).
use super::{WindowPlacement, WindowsFrame};
use windows_sys::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Gdi::*,
    UI::{HiDpi::*, Shell::*, WindowsAndMessaging::*},
};
use winit::{platform::windows::MonitorHandleExtWindows, window::Window};

pub(super) fn monitor(handle: HMONITOR) -> Option<MONITORINFO> {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..unsafe { std::mem::zeroed() } };
    (unsafe { GetMonitorInfoW(handle, &mut info) } != 0).then_some(info)
}

fn inset(mut area: RECT, screen: RECT, hidden: impl Fn(u32) -> bool) -> RECT {
    // Keep the reveal strip on the actual taskbar edge, never twice.
    if area.left == screen.left && hidden(ABE_LEFT) {
        area.left += 2;
    }
    if area.right == screen.right && hidden(ABE_RIGHT) {
        area.right -= 2;
    }
    if area.top == screen.top && hidden(ABE_TOP) {
        area.top += 2;
    }
    if area.bottom == screen.bottom && hidden(ABE_BOTTOM) {
        area.bottom -= 2;
    }
    area
}

pub(super) fn maximized_client(proposed: RECT) -> RECT {
    let handle = unsafe { MonitorFromRect(&proposed, MONITOR_DEFAULTTONEAREST) };
    let Some(info) = monitor(handle) else { return proposed };
    inset(info.rcWork, info.rcMonitor, |edge| {
        let mut data = APPBARDATA {
            cbSize: size_of::<APPBARDATA>() as u32,
            uEdge: edge,
            rc: info.rcMonitor,
            ..unsafe { std::mem::zeroed() }
        };
        unsafe { SHAppBarMessage(ABM_GETAUTOHIDEBAREX, &mut data) != 0 }
    })
}

fn pixels(value: f64, scale: f64) -> i32 {
    (value * scale).round() as i32
}

fn origin(p: WindowPlacement, screen: RECT, scale: f64) -> (i32, i32) {
    // Keep the monitor's desktop origin fixed when scaling its local DIPs.
    let axis = |value: i32, anchor: i32| anchor.saturating_add(pixels(value as f64 - anchor as f64, scale));
    (axis(p.left, screen.left), axis(p.top, screen.top))
}

fn fits((x, y): (i32, i32), area: RECT) -> bool {
    x >= area.left && x < area.right && y >= area.top && y < area.bottom
}

fn bounds(work: RECT, scale: f64, size: (f32, f32), min: (f32, f32), at: Option<(i32, i32)>) -> RECT {
    let extent = |wanted: f32, minimum: f32, room: i32| {
        pixels(wanted as f64, scale).min(room).max(pixels(minimum as f64, scale))
    };
    let width = extent(size.0, min.0, work.right - work.left);
    let height = extent(size.1, min.1, work.bottom - work.top);
    let (left, top) = at.unwrap_or_else(|| {
        (
            work.left + (work.right - work.left - width).max(0) / 2,
            work.top + (work.bottom - work.top - height).max(0) / 2,
        )
    });
    RECT { left, top, right: left.saturating_add(width), bottom: top.saturating_add(height) }
}

// Chromium PictureInPictureWindowManager::CalculateOuterWindowBounds
// (chrome/browser/picture_in_picture/picture_in_picture_window_manager.cc)
// reuses cached bounds or leaves 2% of the average spare width/height
// at bottom right. Calculate locally for monitors with negative origins.
// gravify applies GetMaximumWindowSize's 80% rule to the usable work area.
fn pip_bounds(work: RECT, width: i32, height: i32, at: Option<(i32, i32)>) -> RECT {
    let room = (work.right - work.left, work.bottom - work.top);
    let w = width.clamp(1, (room.0 * 4 / 5).max(1));
    let h = height.clamp(1, (room.1 * 4 / 5).max(1));
    let margin = (room.0 - w + room.1 - h) / 100;
    let (x, y) = at.unwrap_or((work.right - w - margin, work.bottom - h - margin));
    let left = x.clamp(work.left, work.right - w);
    let top = y.clamp(work.top, work.bottom - h);
    RECT { left, top, right: left + w, bottom: top + h }
}

pub(crate) fn place_player(window: &Window, spec: &mut crate::MiniWindow) -> Option<()> {
    let saved = spec.frame.placement;
    let mut display = window.current_monitor().or_else(|| window.primary_monitor())?;
    let mut at = None;
    if let Some(p) = saved {
        for m in window.available_monitors() {
            let Some(info) = monitor(m.hmonitor() as _) else { continue };
            let point = origin(p, info.rcMonitor, m.scale_factor());
            if fits(point, info.rcWork) {
                display = m;
                at = Some(point);
                break;
            }
        }
    }
    let info = monitor(display.hmonitor() as _)?;
    let scale = display.scale_factor();
    let work = info.rcWork;
    let cap = |px: i32| ((px * 4 / 5) as f64 / scale).floor().max(1.) as f32;
    spec.min_size.0 = spec.min_size.0.min(cap(work.right - work.left));
    spec.min_size.1 = spec.min_size.1.min(cap(work.bottom - work.top));
    let mut size = saved.map_or(spec.size, |p| (p.width as f32, p.height as f32));
    size.0 = size.0.clamp(spec.min_size.0, spec.max_size.0).min(cap(work.right - work.left));
    size.1 = size.1.clamp(spec.min_size.1, spec.max_size.1).min(cap(work.bottom - work.top));
    let rect = pip_bounds(work, pixels(size.0 as f64, scale), pixels(size.1 as f64, scale), at);
    let screen = info.rcMonitor;
    spec.size = size;
    spec.frame.placement = Some(WindowPlacement {
        left: screen.left + pixels((rect.left - screen.left) as f64, 1. / scale),
        top: screen.top + pixels((rect.top - screen.top) as f64, 1. / scale),
        width: size.0.round() as u32,
        height: size.1.round() as u32,
        maximized: false,
    });
    Some(())
}

pub(super) fn initial(window: &Window, options: WindowsFrame, size: (f32, f32), min: (f32, f32)) -> Option<RECT> {
    let primary = window.primary_monitor()?;
    let mut display = primary;
    let mut size = size;
    let mut at = None;
    if let Some(p) = options.placement {
        size = (p.width as f32, p.height as f32);
        for m in window.available_monitors() {
            let Some(info) = monitor(m.hmonitor() as _) else { continue };
            let point = origin(p, info.rcMonitor, m.scale_factor());
            if fits(point, info.rcWork) {
                display = m;
                at = Some(point);
                break;
            }
        }
        if at.is_none() && !options.recover_offscreen {
            at = Some(origin(p, monitor(display.hmonitor() as _)?.rcMonitor, display.scale_factor()));
        }
    }
    let area = monitor(display.hmonitor() as _)?.rcWork;
    Some(bounds(area, display.scale_factor(), size, min, at))
}

pub(super) fn normal(hwnd: HWND) -> Option<WINDOWPLACEMENT> {
    let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..unsafe { std::mem::zeroed() } };
    (unsafe { GetWindowPlacement(hwnd, &mut p) } != 0).then_some(p)
}

pub(super) fn read(hwnd: HWND) -> Option<WindowPlacement> {
    let p = normal(hwnd)?;
    let r = p.rcNormalPosition;
    let handle = unsafe { MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST) };
    let info = monitor(handle)?;
    let (mut x, mut y) = (96, 96);
    unsafe {
        GetDpiForMonitor(handle, MDT_EFFECTIVE_DPI, &mut x, &mut y);
    }
    let scale = 96. / x.max(1) as f64;
    let screen = info.rcMonitor;
    Some(WindowPlacement {
        left: screen.left + pixels((r.left - screen.left + info.rcWork.left - screen.left) as f64, scale),
        top: screen.top + pixels((r.top - screen.top + info.rcWork.top - screen.top) as f64, scale),
        width: pixels((r.right - r.left) as f64, scale) as u32,
        height: pixels((r.bottom - r.top) as f64, scale) as u32,
        maximized: p.showCmd == SW_SHOWMAXIMIZED as u32
            || (unsafe { IsIconic(hwnd) } != 0 && p.flags & WPF_RESTORETOMAXIMIZED != 0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pip_position_and_saved_bounds_on_secondary_work_area() {
        let work = RECT { left: -2000, right: 0, top: 50, bottom: 1050 };
        let r = pip_bounds(work, 400, 200, None);
        assert_eq!((r.left, r.top, r.right, r.bottom), (-424, 826, -24, 1026));
        let r = pip_bounds(work, 9999, 9999, Some((-50, 980)));
        assert_eq!((r.left, r.top, r.right, r.bottom), (-1600, 250, 0, 1050));
        let r = pip_bounds(work, 400, 200, Some((-1600, 250)));
        assert_eq!((r.left, r.top), (-1600, 250));
    }
    #[test]
    fn taskbar_edges_and_secondary_dpi() {
        let screen = RECT { left: -2560, top: 0, right: 0, bottom: 1440 };
        let work = RECT { top: 48, ..screen };
        assert_eq!(inset(work, screen, |_| true).top, 48);
        for edge in [ABE_LEFT, ABE_TOP, ABE_RIGHT, ABE_BOTTOM] {
            let r = inset(screen, screen, |e| e == edge);
            assert_eq!([r.left - screen.left, r.top, -r.right, screen.bottom - r.bottom][edge as usize], 2);
        }
        let p = WindowPlacement { left: -2460, top: 90, width: 1200, height: 800, maximized: false };
        assert_eq!(origin(p, screen, 1.5), (-2410, 135));
        assert!(!fits((50, 50), work));
        let small = bounds(work, 1.25, (1600., 900.), (800., 600.), None);
        assert_eq!((small.left, small.top, small.right, small.bottom), (-2280, 181, -280, 1306));
        let big = bounds(work, 1.5, (3000., 2000.), (800., 600.), None);
        assert_eq!((big.left, big.top, big.right, big.bottom), (-2560, 48, 0, 1440));
    }
}
