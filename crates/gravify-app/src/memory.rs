//! Aggregate diagnostics for a silent lab build. Count requested Rust bytes, not heap capacity.
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
#[cfg(windows)]
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
#[cfg(windows)]
use windows::Win32::System::Threading::GetCurrentProcess;

#[global_allocator]
static HEAP: Counted = Counted;
static LIVE: AtomicUsize = AtomicUsize::new(0);
static HIGH: AtomicUsize = AtomicUsize::new(0);

struct Counted;

fn added(bytes: usize) {
    let now = LIVE.fetch_add(bytes, Relaxed) + bytes;
    if now > HIGH.load(Relaxed) {
        HIGH.fetch_max(now, Relaxed);
    }
}

// SAFETY: all pointers and layouts go unchanged to System. Accounting never allocates.
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(layout) };
        if !p.is_null() {
            added(layout.size());
        }
        p
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let p = unsafe { System.alloc_zeroed(layout) };
        if !p.is_null() {
            added(layout.size());
        }
        p
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Relaxed);
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let p = unsafe { System.realloc(ptr, layout, size) };
        if !p.is_null() {
            if size > layout.size() {
                added(size - layout.size());
            } else {
                LIVE.fetch_sub(layout.size() - size, Relaxed);
            }
        }
        p
    }
}

pub fn sample(stage: &str) {
    let live = LIVE.load(Relaxed);
    let high = HIGH.swap(live, Relaxed);
    #[cfg(windows)]
    {
        let mut counters = PROCESS_MEMORY_COUNTERS_EX::default();
        let size = std::mem::size_of_val(&counters) as u32;
        counters.cb = size;
        let raw = &mut counters as *mut PROCESS_MEMORY_COUNTERS_EX;
        if unsafe { GetProcessMemoryInfo(GetCurrentProcess(), raw.cast(), size) }.is_ok() {
            println!(
                "memory {stage} private={} peak={} rust={live} high={high}",
                counters.PrivateUsage, counters.PeakPagefileUsage
            );
        }
    }
    #[cfg(not(windows))]
    {
        println!("memory {stage} rust={live} high={high}");
    }
}
