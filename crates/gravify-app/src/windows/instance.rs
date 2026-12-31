//! One running program at a time. A second start hands over what it was given and ends. Behavior:
//! `docs/spec/window-and-native.md` section 4.1.

use super::args;
use ::windows::core::{HSTRING, PCWSTR};
use ::windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, HWND, LPARAM, WPARAM};
use ::windows::Win32::System::DataExchange::COPYDATASTRUCT;
use ::windows::Win32::System::Threading::CreateMutexW;
use ::windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, FindWindowW, GetWindowThreadProcessId, SendMessageTimeoutW, SMTO_BLOCK, WM_COPYDATA,
};
use gravify_model::Uri;
use std::time::{Duration, Instant};

/// Tells our messages from those of other programs: `GRAV`.
const OPEN: usize = 0x4752_4156;
/// Asks the program to end, for an installer that replaces or removes it: `GRAQ`.
const END: usize = 0x4752_4151;
const LARGEST: usize = 65_536;

/// The names under which the programs find each other. Two with different names know nothing of one another.
#[derive(Clone, Debug)]
pub struct Names {
    pub mutex: String,
    pub class: String,
}

impl Names {
    pub fn new(apart: Option<&str>) -> Self {
        let end = apart.map_or(String::new(), |a| format!("_{a}"));
        Self { mutex: format!(r"Local\GravifyProcessMutex{end}"), class: format!("GravifyMessages{end}") }
    }
}

/// Holding this makes this process the one.
pub struct Instance(HANDLE);

impl Instance {
    /// `None` when another one runs already.
    pub fn claim(names: &Names) -> Option<Self> {
        let name = HSTRING::from(&names.mutex);
        unsafe {
            let made = CreateMutexW(None, false, &name);
            let there = GetLastError() == ERROR_ALREADY_EXISTS;
            // Without a mutex it is better to start twice than never.
            let Ok(mutex) = made else { return Some(Self(HANDLE::default())) };
            if there {
                let _ = CloseHandle(mutex);
                return None;
            }
            Some(Self(mutex))
        }
    }

    /// For a start by a program that is about to end: waits until it has.
    pub fn claim_soon(names: &Names, patience: Duration) -> Option<Self> {
        let end = Instant::now() + patience;
        loop {
            if let Some(instance) = Self::claim(names) {
                return Some(instance);
            }
            if Instant::now() >= end {
                return None;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

/// Gives `uri` to the running program, which shows its window. Waits a little for one that is just starting.
pub fn hand_over(names: &Names, uri: Option<&Uri>, give_focus: bool) -> bool {
    let Some(window) = find(names) else { return false };
    if give_focus {
        let mut process = 0;
        unsafe {
            GetWindowThreadProcessId(window, Some(&mut process));
            let _ = AllowSetForegroundWindow(process);
        }
    }
    send(window, OPEN, uri.map_or("", |u| u.as_str()).as_bytes())
}

/// Ends the running program and waits until it is gone. `false` when it is still there after `patience`.
pub fn end(names: &Names, patience: Duration) -> bool {
    if Instance::claim(names).is_some() {
        return true;
    }
    find(names).is_some_and(|window| send(window, END, b"")) && Instance::claim_soon(names, patience).is_some()
}

fn find(names: &Names) -> Option<HWND> {
    let class = HSTRING::from(&names.class);
    (0..50).find_map(|i| {
        if i > 0 {
            std::thread::sleep(Duration::from_millis(100));
        }
        unsafe { FindWindowW(&class, PCWSTR::null()) }.ok()
    })
}

fn message(what: usize, text: &[u8]) -> COPYDATASTRUCT {
    COPYDATASTRUCT { dwData: what, cbData: text.len() as u32, lpData: text.as_ptr() as *mut _ }
}

/// What [`hand_over`] sends, for the tests of the one that gets it.
#[cfg(test)]
pub fn handed_over(text: &str) -> COPYDATASTRUCT {
    message(OPEN, text.as_bytes())
}

fn send(window: HWND, what: usize, text: &[u8]) -> bool {
    let data = message(what, text);
    let (mut answer, data) = (0usize, LPARAM(&raw const data as isize));
    unsafe { SendMessageTimeoutW(window, WM_COPYDATA, WPARAM(0), data, SMTO_BLOCK, 5000, Some(&mut answer)) };
    answer == 1
}

/// Whether an installer wants this program to end.
///
/// # Safety
/// `data` has to come from `WM_COPYDATA`.
pub unsafe fn asks_to_end(data: *const COPYDATASTRUCT) -> bool {
    unsafe { data.as_ref() }.is_some_and(|d| d.dwData == END && d.cbData == 0)
}

/// What another start handed over. `None` when the message is not one of ours, `Some(None)` when only the window is wanted.
///
/// # Safety
/// `data` has to come from `WM_COPYDATA`.
pub unsafe fn received(data: *const COPYDATASTRUCT) -> Option<Option<Uri>> {
    let data = unsafe { data.as_ref()? };
    let size = data.cbData as usize;
    if data.dwData != OPEN || size > LARGEST || (size > 0 && data.lpData.is_null()) {
        return None;
    }
    if size == 0 {
        return Some(None);
    }
    let bytes = unsafe { std::slice::from_raw_parts(data.lpData.cast::<u8>(), size) };
    Some(Some(args::page(std::str::from_utf8(bytes).ok()?)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_second_one_is_refused_until_the_first_has_ended() {
        let names = Names::new(Some(&format!("test{}", std::process::id())));
        let first = Instance::claim(&names).unwrap();
        assert!(Instance::claim(&names).is_none());
        assert!(Instance::claim(&Names::new(Some(&format!("other{}", std::process::id())))).is_some());
        drop(first);
        assert!(Instance::claim(&names).is_some());
    }

    #[test]
    fn an_updated_program_waits_for_the_old_one() {
        let names = Names::new(Some(&format!("updated{}", std::process::id())));
        let old = Instance::claim(&names).unwrap();
        assert!(Instance::claim_soon(&names, Duration::from_millis(60)).is_none());
        let (sender, ready) = std::sync::mpsc::channel();
        std::thread::scope(|s| {
            s.spawn(|| sender.send(Instance::claim_soon(&names, Duration::from_secs(10)).is_some()));
            std::thread::sleep(Duration::from_millis(120));
            drop(old);
            assert!(ready.recv().unwrap());
        });
    }

    #[test]
    fn only_our_messages_of_a_sane_size_are_read() {
        let read = |kind: usize, text: &[u8], size: usize| unsafe {
            let data = COPYDATASTRUCT { dwData: kind, cbData: size as u32, lpData: text.as_ptr() as *mut _ };
            received(&data)
        };
        let uri = b"spotify:album:a";
        assert_eq!(read(OPEN, uri, uri.len()), Some(Some(Uri::album("a"))));
        assert_eq!(read(OPEN, b"", 0), Some(None));
        assert_eq!(read(0x4F50_454E, uri, uri.len()), None, "the official client's");
        assert_eq!(read(END, b"", 0), None);
        let ends = |kind: usize, size: u32| unsafe {
            asks_to_end(&COPYDATASTRUCT { dwData: kind, cbData: size, lpData: std::ptr::null_mut() })
        };
        assert!(ends(END, 0) && !ends(END, 1) && !ends(OPEN, 0));
        assert_eq!(read(OPEN, b"\xff\xff", 2), None);
        assert_eq!(read(OPEN, b"calc.exe", 8), None);
        assert_eq!(read(OPEN, &vec![b'a'; LARGEST + 1], LARGEST + 1), None);
        assert_eq!(unsafe { received(std::ptr::null()) }, None);
    }
}
