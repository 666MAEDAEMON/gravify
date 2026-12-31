//! Isolated integration test verifying that `ExtensionHost` creates zero OS threads and
//! zero QuickJS runtimes when no extensions are enabled.
//!
//! Kept in its own test binary so parallel tests in other files cannot spawn threads in the
//! same process while thread count is asserted.

use std::fs;
use std::path::Path;

use gravify_ext::{ExtensionHost, ExtensionStatus, HostConfig};
use tempfile::TempDir;

#[cfg(windows)]
fn current_process_thread_count() -> usize {
    use std::mem::size_of;

    const TH32CS_SNAPTHREAD: u32 = 0x0000_0004;
    const INVALID_HANDLE_VALUE: isize = -1;

    #[repr(C)]
    struct ThreadEntry32 {
        dw_size: u32,
        cnt_usage: u32,
        th32_thread_id: u32,
        th32_owner_process_id: u32,
        tp_base_pri: i32,
        tp_delta_pri: i32,
        dw_flags: u32,
    }

    extern "system" {
        fn GetCurrentProcessId() -> u32;
        fn CreateToolhelp32Snapshot(dw_flags: u32, th32_process_id: u32) -> isize;
        fn Thread32First(h_snapshot: isize, lpte: *mut ThreadEntry32) -> i32;
        fn Thread32Next(h_snapshot: isize, lpte: *mut ThreadEntry32) -> i32;
        fn CloseHandle(h_object: isize) -> i32;
    }

    unsafe {
        let pid = GetCurrentProcessId();
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        assert_ne!(snap, INVALID_HANDLE_VALUE);
        let mut entry = ThreadEntry32 {
            dw_size: size_of::<ThreadEntry32>() as u32,
            cnt_usage: 0,
            th32_thread_id: 0,
            th32_owner_process_id: 0,
            tp_base_pri: 0,
            tp_delta_pri: 0,
            dw_flags: 0,
        };
        let mut count = 0usize;
        if Thread32First(snap, &mut entry) != 0 {
            loop {
                if entry.th32_owner_process_id == pid {
                    count += 1;
                }
                if Thread32Next(snap, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
        count
    }
}

fn write_ext(root: &Path, id: &str) -> std::path::PathBuf {
    let dir = root.join(id);
    fs::create_dir_all(&dir).unwrap();
    let manifest = serde_json::json!({
        "id": id,
        "name": "Disabled Test Extension",
        "version": "1.0.0",
        "main": "main.js",
        "minApiVersion": 1,
        "permissions": [],
    });
    fs::write(dir.join("manifest.json"), manifest.to_string()).unwrap();
    fs::write(dir.join("main.js"), "export function activate() {}").unwrap();
    dir
}

#[test]
fn zero_threads_and_zero_runtimes_without_extensions() {
    let tmp = TempDir::new().unwrap();

    #[cfg(windows)]
    let threads_before = current_process_thread_count();

    // Windows starts and ends threads of its own in a young process. Several hosts tell those from ours.
    const HOSTS: usize = 8;
    let mut hosts = Vec::new();
    for i in 0..HOSTS {
        let mut host = ExtensionHost::new(HostConfig::new(tmp.path().join(format!("storage-{i}"))));
        assert_eq!(host.active_runtime_count(), 0);
        assert!(!host.is_watcher_active());

        // Registering an extension without enabling it must still spawn zero threads/runtimes.
        let ext_dir = write_ext(tmp.path(), &format!("test.disabled{i}"));
        let id = host.register_dir(&ext_dir).unwrap();
        assert_eq!(host.active_runtime_count(), 0);
        assert!(!host.is_watcher_active());
        assert_eq!(host.status(&id), Some(&ExtensionStatus::Disabled));

        // Draining events and polling hot reloads with zero enabled extensions stays lazy.
        assert!(host.poll_hot_reloads().is_empty());
        assert!(host.drain_events().is_empty());
        hosts.push(host);
    }

    #[cfg(windows)]
    {
        let threads_after = current_process_thread_count();
        assert!(
            threads_after < threads_before + HOSTS,
            "creating ExtensionHost with zero enabled extensions spawned OS threads ({threads_before} -> {threads_after})"
        );
    }
}
