//! Keeps Windows from suspending the program while it plays. The screen may still turn off. Behavior:
//! `docs/spec/window-and-native.md` section 5.5.

use ::windows::core::PWSTR;
use ::windows::Win32::Foundation::{CloseHandle, HANDLE};
use ::windows::Win32::System::Power::{
    PowerClearRequest, PowerCreateRequest, PowerRequestExecutionRequired, PowerSetRequest,
};
use ::windows::Win32::System::SystemServices::POWER_REQUEST_CONTEXT_VERSION;
use ::windows::Win32::System::Threading::{POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT, REASON_CONTEXT_0};

#[derive(Default)]
pub struct Awake {
    request: Option<HANDLE>,
    on: bool,
}

impl Awake {
    pub fn set(&mut self, on: bool) {
        if on == self.on {
            return;
        }
        if self.request.is_none() {
            // Shown by `powercfg /requests`.
            let mut why: Vec<u16> = "gravify is playing".encode_utf16().chain([0]).collect();
            let context = REASON_CONTEXT {
                Version: POWER_REQUEST_CONTEXT_VERSION,
                Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
                Reason: REASON_CONTEXT_0 { SimpleReasonString: PWSTR(why.as_mut_ptr()) },
            };
            self.request = unsafe { PowerCreateRequest(&context) }.ok();
        }
        let Some(request) = self.request else { return };
        let done = unsafe {
            if on {
                PowerSetRequest(request, PowerRequestExecutionRequired)
            } else {
                PowerClearRequest(request, PowerRequestExecutionRequired)
            }
        };
        if done.is_ok() {
            self.on = on;
        }
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        self.set(false);
        if let Some(request) = self.request.take() {
            let _ = unsafe { CloseHandle(request) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_accepts_the_request_and_its_end() {
        let mut awake = Awake::default();
        awake.set(true);
        assert!(awake.on);
        awake.set(false);
        assert!(!awake.on && awake.request.is_some());
    }
}
