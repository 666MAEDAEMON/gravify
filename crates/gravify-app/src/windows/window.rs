//! Messages to the program's own window that the window library does not know. Runs on the thread that draws, so
//! everything is passed on at once. Behavior: `docs/spec/window-and-native.md` sections 2.2, 3.2 and 3.3.

use super::now::{Press, Way};
use super::thread::{Tell, Teller};
use super::{confirm, taskbar, Ask, Asker, Question};
use ::windows::core::{w, HSTRING, PCWSTR};
use ::windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use ::windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass, THBN_CLICKED};
use ::windows::Win32::UI::WindowsAndMessaging::{
    CheckMenuItem, GetMenuItemCount, GetMenuItemID, GetSystemMenu, InsertMenuW, RegisterWindowMessageW, MF_BYCOMMAND,
    MF_BYPOSITION, MF_CHECKED, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, WM_ACTIVATE, WM_APPCOMMAND, WM_COMMAND,
    WM_DPICHANGED, WM_INITMENU, WM_NCDESTROY, WM_SYSCOMMAND,
};
use gravify_ui::words::t;

/// Our item in the window's own menu. Windows uses the lower four bits itself, and everything from 0xF000 on.
const HARDWARE: usize = 0x0100;
const SUBCLASS: usize = 1;

struct Ours {
    ask: Asker,
    tell: Teller,
    /// Whether the graphics card draws.
    hardware: bool,
    button_created: u32,
    quiet: bool,
}

/// Has to be called on the thread of the window.
pub fn attach(window: HWND, ask: Asker, tell: Teller, hardware: bool, quiet: bool) {
    let button_created = unsafe { RegisterWindowMessageW(w!("TaskbarButtonCreated")) };
    let ours = Box::into_raw(Box::new(Ours { ask, tell, hardware, button_created, quiet }));
    unsafe {
        if !SetWindowSubclass(window, Some(message), SUBCLASS, ours as usize).as_bool() {
            drop(Box::from_raw(ours));
            return;
        }
    }
    add_menu_item(window);
}

fn check_menu_item(window: HWND, on: bool) {
    let state = if on { MF_CHECKED } else { MF_UNCHECKED };
    unsafe { CheckMenuItem(GetSystemMenu(window, false), HARDWARE as u32, (MF_BYCOMMAND | state).0) };
}

/// Above the last line of the window's menu, with a line of its own.
fn add_menu_item(window: HWND) {
    unsafe {
        let menu = GetSystemMenu(window, false);
        let count = GetMenuItemCount(Some(menu));
        let line = (0..count).rev().find(|i| GetMenuItemID(menu, *i) == 0);
        let at = line.map_or(count, |i| i + 1).max(0) as u32;
        let _ = InsertMenuW(menu, at, MF_BYPOSITION | MF_SEPARATOR, 0, PCWSTR::null());
        let text = HSTRING::from(t("Hardware Acceleration"));
        let _ = InsertMenuW(menu, at, MF_BYPOSITION | MF_STRING, HARDWARE, &text);
    }
}

/// The key in the upper half of the number, without the bits that name the device.
fn command(l: LPARAM) -> u32 {
    (l.0 >> 16) as u32 & 0x0FFF
}

unsafe extern "system" fn message(window: HWND, m: u32, w: WPARAM, l: LPARAM, _: usize, ours: usize) -> LRESULT {
    let pointer = ours as *mut Ours;
    // SAFETY: freed below with the last message the window gets.
    let ours = unsafe { &*pointer };
    match m {
        WM_APPCOMMAND => {
            if let Some(press) = Press::from_command(command(l), true) {
                ours.ask.ask(Ask::Press(press, Way::Focus));
                // Otherwise Windows tells it to every window that listens, us included.
                return LRESULT(1);
            }
        }
        WM_COMMAND if (w.0 >> 16) as u32 & 0xFFFF == THBN_CLICKED => {
            if let Some(press) = taskbar::clicked(w.0 as u32 & 0xFFFF) {
                ours.ask.ask(Ask::Press(press, Way::Controls));
            }
            return LRESULT(0);
        }
        WM_SYSCOMMAND if w.0 & 0xFFF0 == HARDWARE => {
            confirm(Question::hardware(ours.hardware), ours.quiet, &ours.ask);
            return LRESULT(0);
        }
        WM_INITMENU => check_menu_item(window, ours.hardware),
        WM_ACTIVATE if w.0 & 0xFFFF != 0 => ours.tell.tell(Tell::Focus),
        WM_DPICHANGED => ours.tell.tell(Tell::Scale),
        WM_NCDESTROY => unsafe {
            let _ = RemoveWindowSubclass(window, Some(message), SUBCLASS);
            drop(Box::from_raw(pointer));
        },
        m if m == ours.button_created => ours.tell.tell(Tell::Button),
        _ => {}
    }
    unsafe { DefSubclassProc(window, m, w, l) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, GetMenuState, GetMenuStringW, SendMessageW, HWND_MESSAGE, SC_CLOSE,
        WINDOW_EX_STYLE, WS_OVERLAPPEDWINDOW,
    };
    use std::sync::{mpsc, Arc};

    const PASSED_ON: LRESULT = LRESULT(77);

    /// Stands between us and Windows, which does what a key says even when a hidden window of a test gets it: the one
    /// for mute silences the whole PC.
    unsafe extern "system" fn caught(window: HWND, m: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
        if m == WM_APPCOMMAND {
            return PASSED_ON;
        }
        unsafe { DefSubclassProc(window, m, w, l) }
    }

    /// A window that no desktop shows and that gets only what is sent to it.
    fn unseen(hardware: bool, f: impl FnOnce(HWND, &dyn Fn(u32, usize, isize) -> Vec<Ask>)) {
        let (to, asks) = mpsc::channel();
        let ask = Asker { to, wake: Arc::new(|| {}) };
        let (class, style) = (w!("STATIC"), WS_OVERLAPPEDWINDOW);
        let window = unsafe {
            CreateWindowExW(WINDOW_EX_STYLE(0), class, None, style, 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None)
        };
        let window = window.unwrap();
        // Before ours, so that it comes after it.
        assert!(unsafe { SetWindowSubclass(window, Some(caught), SUBCLASS + 1, 0) }.as_bool());
        attach(window, ask, Teller::to_nobody(), hardware, true);
        f(window, &|m, w, l| {
            unsafe { SendMessageW(window, m, Some(WPARAM(w)), Some(LPARAM(l))) };
            asks.try_iter().collect()
        });
        unsafe { DestroyWindow(window) }.unwrap();
    }

    #[test]
    fn keys_and_taskbar_buttons_become_a_press_each() {
        unseen(true, |window, send| {
            let key = |code: isize| send(WM_APPCOMMAND, 0, code << 16);
            for (code, press) in [
                (1, Press::Back),
                (2, Press::Onward),
                (11, Press::Next),
                (12, Press::Previous),
                (13, Press::Stop),
                (14, Press::PlayPause),
                (16, Press::Show),
                (46, Press::Play),
                (47, Press::Pause),
            ] {
                assert_eq!(key(code), [Ask::Press(press, Way::Focus)]);
            }
            // The volume belongs to Windows. These codes are never sent, not even here.
            assert!((8..=10).all(|code| Press::from_command(code, true).is_none()));
            // One without a meaning shows that what we do not take is passed on.
            let nothing = LPARAM(99 << 16);
            assert_eq!(unsafe { SendMessageW(window, WM_APPCOMMAND, None, Some(nothing)) }, PASSED_ON);
            let button = |id: usize| send(WM_COMMAND, (THBN_CLICKED as usize) << 16 | id, 0);
            for (id, press) in [(1, Press::Like), (2, Press::Previous), (3, Press::PlayPause), (4, Press::Next)] {
                assert_eq!(button(id), [Ask::Press(press, Way::Controls)]);
            }
            assert_eq!(button(5), []);
        });
    }

    #[test]
    fn the_menu_of_the_window_has_hardware_acceleration_above_close() {
        for hardware in [true, false] {
            unseen(hardware, |window, send| unsafe {
                let menu = GetSystemMenu(window, false);
                let count = GetMenuItemCount(Some(menu));
                let ids: Vec<u32> = (0..count).map(|i| GetMenuItemID(menu, i)).collect();
                assert_eq!(ids[ids.len() - 4..], [0, HARDWARE as u32, 0, SC_CLOSE], "{ids:x?}");
                let mut text = [0; 64];
                let length = GetMenuStringW(menu, HARDWARE as u32, Some(&mut text), MF_BYCOMMAND) as usize;
                assert_eq!(String::from_utf16_lossy(&text[..length]), "Hardware Acceleration");
                assert_eq!(send(WM_INITMENU, menu.0 as usize, 0), []);
                assert_eq!(GetMenuState(menu, HARDWARE as u32, MF_BYCOMMAND) & MF_CHECKED.0 != 0, hardware);
                // A quiet run takes the question as answered with yes.
                assert_eq!(send(WM_SYSCOMMAND, HARDWARE, 0), [Ask::ToggleHardware]);
            });
        }
    }

    #[test]
    fn the_device_is_cut_off_the_command() {
        // Play and pause from the keyboard, from the mouse and from another device, with a key held.
        for device in [0u32, 0x8000, 0x1000] {
            assert_eq!(command(LPARAM(((device | 14) << 16 | 4) as isize)), 14);
            assert_eq!(command(LPARAM(((device | 14) << 16) as i32 as isize)), 14);
        }
    }
}
