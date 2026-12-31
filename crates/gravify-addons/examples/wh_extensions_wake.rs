//! 10x hunt: how long the answers of extensions wait, and what extensions cost while nobody does anything.
//! Made-up extensions in temporary folders. No window, no network.
//!   wh_extensions_wake <how many> [flood]
use gravify_addons::{Bridge, Catalog, Request, Update};
use gravify_ext::PageAction;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Threads of this process, how often they were put to work so far, and its cycles.
#[cfg(windows)]
fn work() -> (usize, u64, u64) {
    use std::ffi::c_void;
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtQuerySystemInformation(class: i32, into: *mut c_void, len: u32, need: *mut u32) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn QueryProcessCycleTime(process: *mut c_void, cycles: *mut u64) -> i32;
    }
    let (mut buf, mut need, mut cycles) = (vec![0u64; 1 << 18], 0, 0);
    // SAFETY: the buffer has the size that is given, and the offsets are those of 64-bit Windows.
    unsafe {
        while NtQuerySystemInformation(5, buf.as_mut_ptr().cast(), (buf.len() * 8) as u32, &mut need) != 0 {
            assert!(buf.len() < 1 << 24);
            buf = vec![0; buf.len() * 2];
        }
        QueryProcessCycleTime(GetCurrentProcess(), &mut cycles);
        let mut p = buf.as_ptr().cast::<u8>();
        loop {
            let next = p.cast::<u32>().read_unaligned() as usize;
            let n = p.add(4).cast::<u32>().read_unaligned() as usize;
            if p.add(0x50).cast::<u64>().read_unaligned() == u64::from(std::process::id()) {
                let turns = |i| u64::from(p.add(0x140 + i * 0x50).cast::<u32>().read_unaligned());
                return (n, (0..n).map(turns).sum(), cycles);
            }
            assert!(next != 0);
            p = p.add(next);
        }
    }
}
#[cfg(not(windows))]
fn work() -> (usize, u64, u64) {
    (0, 0, 0)
}

/// Rounds of the supervisor, wakeups and processor time of the whole process per second.
fn rest(b: &Bridge, what: &str, seconds: f64, mut meanwhile: impl FnMut()) {
    let (r, w, at) = (b.rounds(), work(), Instant::now());
    while at.elapsed().as_secs_f64() < seconds {
        meanwhile();
    }
    let (took, r, after) = (at.elapsed().as_secs_f64(), b.rounds() - r, work());
    println!(
        "{what}: {:.1} rounds, {:.1} wakeups and {:.2} million cycles per second, {} threads",
        r as f64 / took,
        (after.1 - w.1) as f64 / took,
        (after.2 - w.2) as f64 / took / 1e6,
        after.0
    );
}

fn three(mut v: Vec<f64>) -> String {
    v.sort_by(f64::total_cmp);
    format!("{:.2} ({:.2} to {:.2})", v[v.len() / 2], v[0], v[v.len() - 1])
}

fn wait(b: &Bridge, last: &mut Arc<Catalog>, why: &str, mut done: impl FnMut(Option<&Update>, &Catalog) -> bool) {
    let start = Instant::now();
    loop {
        let update = b.read().ok();
        if let Some(Update::Catalog(c)) = &update {
            *last = c.clone();
        }
        if done(update.as_ref(), last) {
            return;
        }
        if update.is_none() {
            // Nearly at once, and on one core the others get their turn.
            std::thread::yield_now();
        }
        assert!(start.elapsed() < Duration::from_secs(20), "{why}: {:?}", last.error);
    }
}

fn install(b: &Bridge, last: &mut Arc<Catalog>, dir: std::path::PathBuf, id: &str, code: &str) {
    std::fs::create_dir_all(&dir).unwrap();
    let m = serde_json::json!({"id": id, "name": "Side", "version": "1.0.0", "minApiVersion": 1, "main": "main.js",
        "permissions": ["ui.commands", "ui.toasts", "ui.pages"]});
    std::fs::write(dir.join("manifest.json"), m.to_string()).unwrap();
    std::fs::write(dir.join("main.js"), code).unwrap();
    assert!(b.send(Request::Install(dir)));
    wait(b, last, "consent", |_, c| c.installed.get(id).is_some_and(|a| a.pending.is_some()));
    let ticket = last.installed[id].pending.unwrap();
    assert!(b.send(Request::Consent { id: id.into(), ticket, allow: true }));
    wait(b, last, "running", |_, c| c.installed.get(id).is_some_and(|a| a.running && !a.commands.is_empty()));
}

const CODE: &str = "let n=0; const page=()=>({type:'text', text:''+n}); export function activate(){
    gravify.commands.register({id:'a',title:'A',run(){ gravify.toasts.show('x') }});
    gravify.pages.register({id:'p',title:'P',render: page, onAction(){ n++; return page() }}); }";
/// Each answer to the program makes the program ask again.
const FLOOD: &str = "let n=0; const p=()=>gravify.pages.register({id:'p',title:'P',
    render(){ for (let i=0;i<20;i++) gravify.log.info('x'); p(); return {type:'text', text:''+n++} }});
    export function activate(){ gravify.commands.register({id:'a',title:'A',run(){}}); p(); }";

fn main() {
    let n: usize = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(1);
    let flood = std::env::args().nth(2).is_some();
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path().join("profile");
    let (b, mut last) = (Bridge::start(profile.clone(), false, || {}).unwrap(), Arc::default());
    for i in 0..n {
        install(&b, &mut last, dir.path().join(format!("e{i}")), &format!("wh.side{i:02}"), CODE);
    }
    if flood {
        install(&b, &mut last, dir.path().join("flood"), "wh.flood", FLOOD);
        std::thread::sleep(Duration::from_millis(1500));
        rest(&b, &format!("{n} and one that floods, updates read"), 5., || {
            while b.read().is_ok() {}
            std::thread::sleep(Duration::from_millis(16));
        });
    } else {
        std::thread::sleep(Duration::from_millis(1500));
        while b.read().is_ok() {}
        rest(&b, &format!("{n} at rest"), 5., || std::thread::sleep(Duration::from_secs(5)));
    }
    if n == 0 {
        return;
    }
    let click = || Request::Page("wh.side00".into(), "p".into(), PageAction::ButtonClick { id: "x".into() });
    b.send(Request::Render("wh.side00".into(), "p".into()));
    wait(&b, &mut last, "first page", |_, c| c.installed["wh.side00"].content.contains_key("p"));
    let (mut command, mut page) = (vec![], vec![]);
    let (rounds, count) = (b.rounds(), 60);
    for i in 0..count {
        // Not in step with a timer of the supervisor.
        let pause = Duration::from_micros(40_000 + 1_370 * (i % 17));
        std::thread::sleep(pause);
        while b.read().is_ok() {}
        let start = Instant::now();
        b.send(Request::Command("wh.side00".into(), "a".into()));
        wait(&b, &mut last, "toast", |u, _| matches!(u, Some(Update::Toast(..))));
        command.push(start.elapsed().as_secs_f64() * 1e3);
        std::thread::sleep(pause);
        while let Ok(u) = b.read() {
            if let Update::Catalog(c) = u {
                last = c;
            }
        }
        let before = last.installed["wh.side00"].content["p"].clone();
        let start = Instant::now();
        b.send(click());
        wait(&b, &mut last, "page", |_, c| c.installed["wh.side00"].content.get("p").is_some_and(|x| *x != before));
        page.push(start.elapsed().as_secs_f64() * 1e3);
    }
    println!("{n}: ms from a command to the toast of the script {}", three(command));
    println!("{n}: ms from a click on a page to its new content {}", three(page));
    println!("{n}: {:.1} rounds for each of the two", (b.rounds() - rounds) as f64 / count as f64 / 2.);
    drop(b);
    if flood {
        return;
    }
    std::thread::sleep(Duration::from_millis(500));
    // The next start of the program, with everything switched on.
    let mut t = vec![];
    for _ in 0..7 {
        let start = Instant::now();
        let (b, mut last) = (Bridge::start(profile.clone(), false, || {}).unwrap(), Arc::default());
        wait(&b, &mut last, "start", |_, c| {
            c.installed.len() == n && c.installed.values().all(|a| a.running && !a.commands.is_empty())
        });
        t.push(start.elapsed().as_secs_f64() * 1e3);
        drop(b);
        std::thread::sleep(Duration::from_millis(300));
    }
    println!("{n}: ms from the start of the supervisor until all commands are known {}", three(t));
}
