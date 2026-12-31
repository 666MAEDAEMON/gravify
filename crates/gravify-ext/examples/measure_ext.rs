//! Release benchmark harness for `gravify-ext`.
//!
//! Measures:
//! - Cold process private memory (`PrivateUsage`) and working set with 0, 1, and 3 extensions
//! - Startup latency per extension (worker thread + QuickJS runtime + parse + `activate()`)
//! - Time until an endless loop (`while (true) {}`) is interrupted and faulted
//! - 1,000 hot-reload latency and private memory delta

// Memory is only measured on Windows. Elsewhere the numbers around it have no use.
#![cfg_attr(not(windows), allow(unused))]

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use gravify_ext::{ExtensionHost, FaultReason, HostConfig, HostEvent, RuntimeLimits};

#[cfg(windows)]
#[derive(Debug, Clone, Copy)]
struct ProcMem {
    private_bytes: usize,
    working_set_bytes: usize,
}

#[cfg(windows)]
fn process_memory() -> ProcMem {
    use std::mem::size_of;

    #[repr(C)]
    #[derive(Default)]
    struct ProcessMemoryCountersEx {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
        private_usage: usize,
    }

    extern "system" {
        fn GetCurrentProcess() -> isize;
        fn K32GetProcessMemoryInfo(process: isize, ppsmem_counters: *mut ProcessMemoryCountersEx, cb: u32) -> i32;
    }

    unsafe {
        let mut pmc = ProcessMemoryCountersEx { cb: size_of::<ProcessMemoryCountersEx>() as u32, ..Default::default() };
        let ok = K32GetProcessMemoryInfo(GetCurrentProcess(), &mut pmc, size_of::<ProcessMemoryCountersEx>() as u32);
        assert_ne!(ok, 0, "K32GetProcessMemoryInfo failed");
        ProcMem { private_bytes: pmc.private_usage, working_set_bytes: pmc.working_set_size }
    }
}

#[cfg(windows)]
fn process_thread_count() -> usize {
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

fn wait_for_loaded(host: &mut ExtensionHost, expected: usize) {
    let mut loaded = 0usize;
    let deadline = Instant::now() + Duration::from_secs(5);
    while loaded < expected && Instant::now() < deadline {
        for evt in host.drain_events() {
            match evt {
                HostEvent::ExtensionLoaded { .. } | HostEvent::ExtensionReloaded { .. } => {
                    loaded += 1;
                }
                HostEvent::ExtensionFaulted { id, reason } => {
                    panic!("extension '{id}' faulted during benchmark: {reason:?}");
                }
                _ => {}
            }
        }
        if loaded < expected {
            std::thread::yield_now();
        }
    }
    assert_eq!(loaded, expected, "timed out waiting for extensions to load");
}

fn examples_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap().join("examples").join("extensions")
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("gravify-ext-bench-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn to_kib(bytes: usize) -> f64 {
    bytes as f64 / 1024.0
}

fn to_mib(bytes: usize) -> f64 {
    bytes as f64 / (1024.0 * 1024.0)
}

fn main() {
    let mode = std::env::args().nth(1).unwrap_or_else(|| "help".to_owned());

    match mode.as_str() {
        "mem0" => {
            let root = temp_dir("mem0");
            let host = ExtensionHost::new(HostConfig::new(root.join("storage")));
            assert_eq!(host.active_runtime_count(), 0);
            #[cfg(windows)]
            {
                let mem = process_memory();
                let threads = process_thread_count();
                println!(
                    "mode=mem0 runtimes={} threads={} private_bytes={} private_kib={:.1} private_mib={:.2} ws_mib={:.2}",
                    host.active_runtime_count(),
                    threads,
                    mem.private_bytes,
                    to_kib(mem.private_bytes),
                    to_mib(mem.private_bytes),
                    to_mib(mem.working_set_bytes),
                );
            }
            drop(host);
            let _ = fs::remove_dir_all(&root);
        }

        "mem1" => {
            let root = temp_dir("mem1");
            let ex = examples_dir();
            let mut host = ExtensionHost::new(HostConfig::new(root.join("storage")));
            let t0 = Instant::now();
            host.load_and_enable(&ex.join("track-logger")).unwrap();
            wait_for_loaded(&mut host, 1);
            let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
            #[cfg(windows)]
            {
                let mem = process_memory();
                let threads = process_thread_count();
                println!(
                    "mode=mem1 runtimes={} threads={} startup_ms={:.3} private_bytes={} private_kib={:.1} private_mib={:.2} ws_mib={:.2}",
                    host.active_runtime_count(),
                    threads,
                    elapsed_ms,
                    mem.private_bytes,
                    to_kib(mem.private_bytes),
                    to_mib(mem.private_bytes),
                    to_mib(mem.working_set_bytes),
                );
            }
            drop(host);
            let _ = fs::remove_dir_all(&root);
        }

        "mem3" => {
            let root = temp_dir("mem3");
            let ex = examples_dir();
            let mut host = ExtensionHost::new(HostConfig::new(root.join("storage")));
            let t0 = Instant::now();
            host.load_and_enable(&ex.join("track-logger")).unwrap();
            host.load_and_enable(&ex.join("midnight-theme")).unwrap();
            host.load_and_enable(&ex.join("track-inspector")).unwrap();
            wait_for_loaded(&mut host, 3);
            let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
            #[cfg(windows)]
            {
                let mem = process_memory();
                let threads = process_thread_count();
                println!(
                    "mode=mem3 runtimes={} threads={} total_startup_ms={:.3} private_bytes={} private_kib={:.1} private_mib={:.2} ws_mib={:.2}",
                    host.active_runtime_count(),
                    threads,
                    elapsed_ms,
                    mem.private_bytes,
                    to_kib(mem.private_bytes),
                    to_mib(mem.private_bytes),
                    to_mib(mem.working_set_bytes),
                );
            }
            drop(host);
            let _ = fs::remove_dir_all(&root);
        }

        "startup" => {
            let root = temp_dir("startup");
            let ex = examples_dir();
            let mut host = ExtensionHost::new(HostConfig::new(root.join("storage")));
            let dirs = [ex.join("track-logger"), ex.join("midnight-theme"), ex.join("track-inspector")];

            // Register all 3 once (in disabled state)
            let ids: Vec<String> = dirs.iter().map(|d| host.register_dir(d).unwrap()).collect();

            // Warm up 1 cycle
            for id in &ids {
                host.enable(id).unwrap();
                wait_for_loaded(&mut host, 1);
                host.disable(id).unwrap();
                let _ = host.drain_events();
            }

            let mut samples_ms = Vec::new();
            for _ in 0..10 {
                for id in &ids {
                    let t0 = Instant::now();
                    host.enable(id).unwrap();
                    wait_for_loaded(&mut host, 1);
                    samples_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
                    host.disable(id).unwrap();
                    let _ = host.drain_events();
                }
            }
            samples_ms.sort_by(|a, b| a.total_cmp(b));
            let mean = samples_ms.iter().sum::<f64>() / samples_ms.len() as f64;
            let median = samples_ms[samples_ms.len() / 2];
            let p95 = samples_ms[(samples_ms.len() * 95) / 100];
            println!(
                "mode=startup n={} min_ms={:.3} median_ms={:.3} mean_ms={:.3} p95_ms={:.3} max_ms={:.3}",
                samples_ms.len(),
                samples_ms[0],
                median,
                mean,
                p95,
                samples_ms[samples_ms.len() - 1],
            );
            drop(host);
            let _ = fs::remove_dir_all(&root);
        }

        "loop-interrupt" => {
            let root = temp_dir("loop");
            let ext_dir = root.join("evil.loop");
            fs::create_dir_all(&ext_dir).unwrap();
            fs::write(
                ext_dir.join("manifest.json"),
                r#"{
                    "id": "bench.loop",
                    "name": "Loop Bench",
                    "version": "1.0.0",
                    "main": "main.js",
                    "minApiVersion": 1,
                    "permissions": ["ui.commands"]
                }"#,
            )
            .unwrap();
            fs::write(
                ext_dir.join("main.js"),
                r#"
                export function activate() {
                  gravify.commands.register({
                    id: "hang",
                    title: "Hang",
                    run() { while (true) {} }
                  });
                }
                "#,
            )
            .unwrap();

            for &budget_ms in &[100u64, 50u64] {
                let mut samples_ms = Vec::new();
                for _ in 0..10 {
                    let limits = RuntimeLimits {
                        callback_timeout: Duration::from_millis(budget_ms),
                        ..RuntimeLimits::default()
                    };
                    let mut host =
                        ExtensionHost::new(HostConfig::new(root.join("storage")).with_runtime_limits(limits));
                    let id = host.load_and_enable(&ext_dir).unwrap();
                    wait_for_loaded(&mut host, 1);

                    let t0 = Instant::now();
                    assert!(host.invoke_command(&id, "hang"));
                    let deadline = Instant::now() + Duration::from_secs(3);
                    let mut faulted = false;
                    while Instant::now() < deadline {
                        for evt in host.drain_events() {
                            if matches!(evt, HostEvent::ExtensionFaulted { reason: FaultReason::Timeout { .. }, .. }) {
                                faulted = true;
                                break;
                            }
                        }
                        if faulted {
                            break;
                        }
                        std::thread::yield_now();
                    }
                    assert!(faulted, "endless loop was not interrupted");
                    samples_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
                }
                samples_ms.sort_by(|a, b| a.total_cmp(b));
                let mean = samples_ms.iter().sum::<f64>() / samples_ms.len() as f64;
                let median = samples_ms[samples_ms.len() / 2];
                println!(
                    "mode=loop-interrupt budget_ms={} n={} min_ms={:.3} median_ms={:.3} mean_ms={:.3} max_ms={:.3} median_overhead_ms={:.3}",
                    budget_ms,
                    samples_ms.len(),
                    samples_ms[0],
                    median,
                    mean,
                    samples_ms[samples_ms.len() - 1],
                    median - budget_ms as f64,
                );
            }
            let _ = fs::remove_dir_all(&root);
        }

        "reload1000" => {
            let root = temp_dir("reload1000");
            let ex = examples_dir();
            let mut host = ExtensionHost::new(HostConfig::new(root.join("storage")));
            let id = host.load_and_enable(&ex.join("track-logger")).unwrap();
            wait_for_loaded(&mut host, 1);

            for _ in 0..10 {
                host.reload(&id).unwrap();
                wait_for_loaded(&mut host, 1);
            }

            #[cfg(windows)]
            let (mem_before, threads_before) = (process_memory(), process_thread_count());

            let t0 = Instant::now();
            for _ in 0..1000 {
                host.reload(&id).unwrap();
                wait_for_loaded(&mut host, 1);
            }
            let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;

            #[cfg(windows)]
            {
                let mem_after = process_memory();
                let threads_after = process_thread_count();
                let delta_bytes = mem_after.private_bytes as isize - mem_before.private_bytes as isize;
                println!(
                    "mode=reload1000 total_ms={:.1} per_reload_ms={:.3} threads_before={} threads_after={} private_before_kib={:.1} private_after_kib={:.1} delta_kib={:.1}",
                    elapsed_ms,
                    elapsed_ms / 1000.0,
                    threads_before,
                    threads_after,
                    to_kib(mem_before.private_bytes),
                    to_kib(mem_after.private_bytes),
                    delta_bytes as f64 / 1024.0,
                );
            }
            drop(host);
            let _ = fs::remove_dir_all(&root);
        }

        _ => {
            eprintln!("Usage: measure_ext <mem0|mem1|mem3|startup|loop-interrupt|reload1000>");
            std::process::exit(2);
        }
    }
}
