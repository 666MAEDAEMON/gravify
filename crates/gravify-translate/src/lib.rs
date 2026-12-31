//! Small post-norm Marian transformer models used by Mozilla Translations.
//! No worker pool or model is allocated until the caller loads a language pair.
mod file;
mod math;
mod net;
mod vocab;
pub use net::Model;
pub type Result<T> = std::result::Result<T, &'static str>;
const INVALID: &str = "Unsupported or corrupt translation model";

#[cfg(windows)]
fn low_priority() {
    use windows_sys::Win32::System::Threading::*;
    // SAFETY: pseudo handle to this worker, never owned or closed by us.
    unsafe {
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
}
#[cfg(not(windows))]
fn low_priority() {}

#[cfg(test)]
mod tests;
