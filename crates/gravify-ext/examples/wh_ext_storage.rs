//! 10x hunt: what it costs when an extension stores many values one after the other. Only a temporary folder.
//!   wh_ext_storage [milliseconds the disk is slower]
use gravify_ext::*;
use std::path::Path;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

const KIB: usize = 1024;

/// Milliseconds this thread was on a processor: its own work and that of the system for it. In steps of 15.6 ms.
#[cfg(windows)]
fn cpu() -> (f64, f64) {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThread() -> isize;
        fn GetThreadTimes(t: isize, made: *mut u64, end: *mut u64, kernel: *mut u64, user: *mut u64) -> i32;
    }
    let mut t = [0u64; 4];
    let [made, end, kernel, user] = &mut t;
    // SAFETY: four places of 8 bytes each, as large as a FILETIME.
    unsafe { GetThreadTimes(GetCurrentThread(), made, end, kernel, user) };
    (t[3] as f64 / 1e4, t[2] as f64 / 1e4)
}
#[cfg(not(windows))]
fn cpu() -> (f64, f64) {
    (0., 0.)
}

fn wait(host: &mut ExtensionHost, until: &str) -> String {
    let start = Instant::now();
    loop {
        for e in host.drain_events() {
            match e {
                HostEvent::ToastShown { toast, .. } if toast.message == until => return "done".into(),
                HostEvent::ExtensionLoaded { .. } if until == "loaded" => return "done".into(),
                HostEvent::ExtensionFaulted { reason, .. } => return format!("STOPPED {reason:?}"),
                HostEvent::RuntimeError { message, .. } => return format!("ERROR {message}"),
                _ => {}
            }
        }
        assert!(start.elapsed() < Duration::from_secs(30), "no {until}");
        std::thread::sleep(Duration::from_micros(200));
    }
}

fn burst(root: &Path, stored: usize, sets: usize) {
    let (dir, data) = (root.join(format!("ext{stored}-{sets}")), root.join(format!("data{stored}-{sets}")));
    std::fs::create_dir_all(&dir).unwrap();
    let manifest = serde_json::json!({"id": "wh.store", "name": "Store", "version": "1.0.0", "minApiVersion": 1,
        "main": "main.js", "permissions": ["ui.commands", "ui.toasts", "storage.local"]});
    std::fs::write(dir.join("manifest.json"), manifest.to_string()).unwrap();
    // 1,000 keys are allowed. With a large value beside them, 500 are written twice.
    let code = format!(
        "const c=(id,run)=>gravify.commands.register({{id,title:id,run}}); export function activate(){{
            c('fill',()=>{{ if({stored}) gravify.storage.set('big','x'.repeat({stored})); gravify.toasts.show('full') }});
            c('store',()=>{{ for(let i=0;i<{sets};i++) gravify.storage.set('k'+i%{},i) }});
            c('next',()=>gravify.toasts.show('next')); }}",
        if stored > 0 { 500 } else { 1000 }
    );
    std::fs::write(dir.join("main.js"), code).unwrap();
    let mut host = ExtensionHost::new(HostConfig::new(&data));
    host.load_and_enable(&dir).unwrap();
    assert_eq!(wait(&mut host, "loaded"), "done");
    host.invoke_command("wh.store", "fill");
    assert_eq!(wait(&mut host, "full"), "done");
    let (writes, bytes, start) = (DISK.writes.load(Relaxed), DISK.bytes.load(Relaxed), Instant::now());
    host.invoke_command("wh.store", "store");
    // The answer to the next command: the one before is through then, with all that it left to do.
    host.invoke_command("wh.store", "next");
    let end = wait(&mut host, "next");
    let took = start.elapsed().as_secs_f64() * 1e3;
    let (writes, bytes) = (DISK.writes.load(Relaxed) - writes, DISK.bytes.load(Relaxed) - bytes);
    drop(host);
    let file = std::fs::read(data.join("wh.store/store.json")).unwrap_or_else(|_| b"{}".into());
    let kept = serde_json::from_slice::<serde_json::Map<_, _>>(&file).unwrap().keys().filter(|k| *k != "big").count();
    println!(
        "{sets} values with {} KiB stored: {writes} writes, {:.1} KiB, {took:.1} ms, {kept} keys on the disk, {end}",
        stored / KIB,
        bytes as f64 / KIB as f64
    );
}

fn main() {
    let slower = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(0);
    let dir = tempfile::tempdir().unwrap();
    // One store without a script: what is the text, and what is the disk?
    if slower == 0 {
        for stored in [0, 900 * KIB] {
            let mut s =
                ExtensionStorage::open(&dir.path().join(format!("{stored}")), "wh", Default::default()).unwrap();
            s.set("big".into(), "x".repeat(stored).into()).unwrap();
            let map = std::collections::BTreeMap::from([("big", "x".repeat(stored))]);
            let (start, before) = (Instant::now(), cpu());
            for _ in 0..200 {
                std::hint::black_box(serde_json::to_vec(std::hint::black_box(&map)).unwrap());
            }
            let (text, middle, start) = (start.elapsed().as_secs_f64() * 5., cpu(), Instant::now());
            for i in 0..200 {
                s.set("k".into(), i.into()).unwrap();
            }
            let (all, after) = (start.elapsed().as_secs_f64() * 5., cpu());
            println!(
                "one change with {} KiB stored: {all:.3} ms, {:.3} on a processor for us and {:.3} in the system; \
                 only the text: {text:.3} ms, {:.3} on a processor",
                stored / KIB,
                (after.0 - middle.0) / 200.,
                (after.1 - middle.1) / 200.,
                (middle.0 + middle.1 - before.0 - before.1) / 200.
            );
        }
    }
    DISK.slower_ms.store(slower, Relaxed);
    for stored in [0, 900 * KIB] {
        for sets in [1, 10, 100, 1000] {
            burst(dir.path(), stored, sets);
        }
    }
}
