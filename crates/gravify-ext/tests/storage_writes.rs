//! When what an extension stores reaches the disk. The counters and the slow disk belong to the whole process, so these
//! tests have a program of their own and run one after the other.
use gravify_ext::*;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

const ID: &str = "test.store";

struct Lab {
    dir: tempfile::TempDir,
    _alone: MutexGuard<'static, ()>,
}

impl Drop for Lab {
    fn drop(&mut self) {
        DISK.slower_ms.store(0, Relaxed);
    }
}

impl Lab {
    fn new() -> Self {
        static ONE: Mutex<()> = Mutex::new(());
        let alone = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        Self { dir: tempfile::tempdir().unwrap(), _alone: alone }
    }

    fn data(&self) -> PathBuf {
        self.dir.path().join("data")
    }

    fn config(&self) -> HostConfig {
        HostConfig::new(self.data())
    }

    /// `c(id, run)` registers a command, `s` is the storage and `t` shows a toast.
    fn write(&self, id: &str, code: &str) -> PathBuf {
        let dir = self.dir.path().join(id);
        std::fs::create_dir_all(&dir).unwrap();
        let manifest = serde_json::json!({"id": id, "name": id, "version": "1.0.0", "minApiVersion": 1,
            "main": "main.js",
            "permissions": ["ui.commands", "ui.toasts", "storage.local", "net.fetch:example.com"]});
        std::fs::write(dir.join("manifest.json"), manifest.to_string()).unwrap();
        let code = format!(
            "const s=gravify.storage, t=(m)=>gravify.toasts.show(''+m),
             c=(id,run)=>gravify.commands.register({{id,title:id,run}});
             const fill=(n)=>{{ for(let i=0;i<n;i++) s.set('k'+i,i) }}; {code}"
        );
        std::fs::write(dir.join("main.js"), code).unwrap();
        dir
    }

    fn start(&self, config: HostConfig, code: &str) -> ExtensionHost {
        let mut host = ExtensionHost::new(config);
        host.load_and_enable(&self.write(ID, code)).unwrap();
        until(&mut host, |e| matches!(e, HostEvent::ExtensionLoaded { .. }));
        host
    }

    fn on_disk(&self) -> serde_json::Map<String, serde_json::Value> {
        read(&self.data())
    }

    /// A busy PC may need a moment longer than the host waits for a script.
    fn keeps(&self, n: usize, why: &str) {
        let (start, file) = (Instant::now(), self.data().join(ID).join("store.json"));
        while !file.exists() || self.on_disk().len() != n {
            assert!(start.elapsed() < Duration::from_secs(10), "{why}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

fn read(data: &Path) -> serde_json::Map<String, serde_json::Value> {
    serde_json::from_slice(&std::fs::read(data.join(ID).join("store.json")).unwrap()).unwrap()
}

fn until(host: &mut ExtensionHost, want: impl Fn(&HostEvent) -> bool) -> Vec<HostEvent> {
    let (start, mut seen) = (Instant::now(), vec![]);
    while !seen.iter().any(&want) {
        assert!(start.elapsed() < Duration::from_secs(20), "{seen:?}");
        std::thread::sleep(Duration::from_millis(1));
        seen.extend(host.drain_events());
    }
    seen
}

fn toast(text: &'static str) -> impl Fn(&HostEvent) -> bool {
    move |e| matches!(e, HostEvent::ToastShown { toast, .. } if toast.message == text)
}

#[test]
fn many_values_in_one_callback_are_not_a_write_each() {
    let lab = Lab::new();
    let mut host = lab.start(
        lab.config(),
        "export function activate(){ c('fill',()=>fill(100)); c('one',()=>s.set('one',1)); c('next',()=>t('next')) }",
    );
    let writes = DISK.writes.load(Relaxed);
    host.invoke_command(ID, "fill");
    host.invoke_command(ID, "next");
    until(&mut host, toast("next"));
    assert_eq!(lab.on_disk().len(), 100);
    assert_eq!(DISK.writes.load(Relaxed) - writes, 2);
    // A single one is written as ever, once.
    host.invoke_command(ID, "one");
    host.invoke_command(ID, "next");
    until(&mut host, toast("next"));
    assert_eq!(lab.on_disk().len(), 101);
    assert_eq!(DISK.writes.load(Relaxed) - writes, 3);
}

#[test]
fn a_value_that_waits_can_be_read_and_the_limit_answers_at_its_call() {
    let lab = Lab::new();
    let mut host = lab.start(
        lab.config(),
        "export function activate(){ c('a',()=>{
            s.set('a',1); s.set('b',{x:[2]}); s.set('c',3); s.set('c',4);
            const gone=s.remove('a'), no=s.remove('a');
            let full='none'; try { s.set('big','x'.repeat(1048570)) } catch(e) { full='refused' }
            let many=0; try { for(;;many++) s.set('m'+many,0) } catch(e) {}
            t(JSON.stringify([s.get('b'),s.get('c'),s.get('a')===undefined,gone,no,full,s.get('big')===undefined,many]));
            s.clear(); s.set('last',s.keys().length) }); c('b',()=>t('through')) }",
    );
    host.invoke_command(ID, "a");
    host.invoke_command(ID, "b");
    let seen = until(&mut host, toast("through"));
    assert!(seen.iter().any(toast(r#"[{"x":[2]},4,true,true,false,"refused",true,998]"#)), "{seen:?}");
    assert_eq!(serde_json::Value::from(lab.on_disk()), serde_json::json!({"last": 0}));
}

/// Starts a script that never comes back after it has stored 50 values. Each way to stop it must keep them.
fn endless(lab: &Lab) -> ExtensionHost {
    let mut host = lab.start(
        lab.config()
            .with_runtime_limits(RuntimeLimits { callback_timeout: Duration::from_secs(5), ..Default::default() }),
        "export function activate(){ c('a',()=>{ fill(50); t('stored'); for(;;); }) }",
    );
    host.invoke_command(ID, "a");
    until(&mut host, toast("stored"));
    host
}

#[test]
fn whoever_stops_a_script_what_it_stored_is_kept() {
    let lab = Lab::new();
    endless(&lab).disable(ID).unwrap();
    lab.keeps(50, "switched off");
    let lab = {
        drop(lab);
        Lab::new()
    };
    drop(endless(&lab));
    lab.keeps(50, "the end of the program");
    let lab = {
        drop(lab);
        Lab::new()
    };
    // Too slow, an error in the start, and values of the last moment.
    let mut host = lab.start(lab.config(), "export function activate(){ c('a',()=>{ fill(50); for(;;); }) }");
    host.invoke_command(ID, "a");
    until(&mut host, |e| matches!(e, HostEvent::ExtensionFaulted { reason: FaultReason::Timeout { .. }, .. }));
    lab.keeps(50, "too slow");
    lab.write(ID, "export function activate(){ fill(60); throw new Error('no'); }");
    host.reload(ID).unwrap();
    until(&mut host, |e| matches!(e, HostEvent::ExtensionFaulted { .. }));
    lab.keeps(60, "an error in the start");
    lab.write(ID, "export function activate(){} export function deactivate(){ fill(70) }");
    host.reload(ID).unwrap();
    until(&mut host, |e| matches!(e, HostEvent::ExtensionReloaded { .. }));
    host.disable(ID).unwrap();
    lab.keeps(70, "the last moment");
}

#[test]
fn an_updated_script_finds_what_the_old_one_is_still_writing() {
    let lab = Lab::new();
    let mut host = endless(&lab);
    // Longer than anybody waits for the end of the old one.
    DISK.slower_ms.store(400, Relaxed);
    lab.write(ID, "export function activate(){ t(s.keys().length===50 ? 'all' : 'lost'); s.set('new',1) }");
    host.reload(ID).unwrap();
    let seen = until(&mut host, |e| matches!(e, HostEvent::ToastShown { .. }));
    assert!(seen.iter().any(toast("all")), "{seen:?}");
    lab.keeps(51, "the old values and the new one");
}

/// The first value too, while its write is under way.
#[test]
fn an_updated_script_finds_the_value_that_is_being_written() {
    let lab = Lab::new();
    let mut host = lab.start(lab.config(), "export function activate(){ c('a',()=>s.set('only',1)) }");
    DISK.slower_ms.store(400, Relaxed);
    let (writes, start) = (DISK.writes.load(Relaxed), Instant::now());
    host.invoke_command(ID, "a");
    while DISK.writes.load(Relaxed) == writes {
        assert!(start.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(1));
    }
    lab.write(ID, "export function activate(){ t(s.get('only')===1 ? 'all' : 'lost') }");
    host.reload(ID).unwrap();
    let seen = until(&mut host, |e| matches!(e, HostEvent::ToastShown { .. }));
    assert!(seen.iter().any(toast("all")), "{seen:?}");
}

#[test]
fn what_a_script_stores_in_its_start_does_not_wait_for_the_next_callback() {
    let lab = Lab::new();
    let _host = lab.start(lab.config(), "export function activate(){ fill(5) }");
    assert_eq!(lab.on_disk().len(), 5);
}

#[test]
fn a_slow_disk_holds_up_nobody_else() {
    let lab = Lab::new();
    let mut host = lab.start(lab.config(), "export function activate(){ c('a',()=>fill(50)); c('b',()=>t('slow')) }");
    let other = "export function activate(){ c('a',()=>t('other')) }";
    host.load_and_enable(&lab.write("test.other", other)).unwrap();
    until(&mut host, |e| matches!(e, HostEvent::ExtensionLoaded { .. }));
    DISK.slower_ms.store(500, Relaxed);
    let start = Instant::now();
    host.invoke_command(ID, "a");
    host.invoke_command(ID, "b");
    host.invoke_command("test.other", "a");
    let seen = until(&mut host, toast("other"));
    assert!(!seen.iter().any(toast("slow")));
    until(&mut host, toast("slow"));
    assert!(start.elapsed() >= Duration::from_millis(1000));
}

/// Looks at the file while a script waits for an answer, and breaks the folder at the second one.
struct Looks(PathBuf, Mutex<Vec<usize>>);

impl HttpFetcher for Looks {
    fn fetch(&self, _: &HttpRequest) -> Result<HttpResponse, HttpFetchError> {
        let mut seen = self.1.lock().unwrap();
        seen.push(read(&self.0).len());
        if seen.len() == 2 {
            let file = self.0.join(ID).join("store.json");
            std::fs::remove_file(&file).unwrap();
            std::fs::create_dir(file).unwrap();
        }
        Err(HttpFetchError::Timeout)
    }
}

#[test]
fn nothing_waits_for_the_network_and_errors_of_the_disk_are_reported() {
    let lab = Lab::new();
    let looks = std::sync::Arc::new(Looks(lab.data(), Mutex::default()));
    let config = lab.config().with_fetcher(looks.clone()).with_dns_resolver(std::sync::Arc::new(
        StaticDnsResolver::new().with_host("example.com", vec!["93.184.216.34".parse().unwrap()]),
    ));
    let mut host = lab.start(
        config,
        "const ask=()=>{ try { gravify.net.fetch('https://example.com/') } catch(e) {} };
         export function activate(){
            c('a',()=>{ fill(30); ask(); fill(40) });
            c('b',()=>{ ask(); let e=''; try { s.set('x',1) } catch(x) { e='heard' } t(e+s.keys().length) });
            c('c',()=>t('alive')) }",
    );
    host.invoke_command(ID, "a");
    host.invoke_command(ID, "b");
    // As before: whoever stores the first value hears of the error, and the value is not kept.
    let seen = until(&mut host, toast("heard40"));
    assert!(!seen.iter().any(|e| matches!(e, HostEvent::RuntimeError { .. })), "{seen:?}");
    assert_eq!(*looks.1.lock().unwrap(), [30, 40]);
    host.invoke_command(ID, "c");
    until(&mut host, toast("alive"));
}

#[test]
fn values_that_the_disk_refuses_after_the_callback_are_reported_and_tried_again() {
    let lab = Lab::new();
    let limits = RuntimeLimits { callback_timeout: Duration::from_secs(5), ..Default::default() };
    let mut host = lab.start(
        lab.config().with_runtime_limits(limits),
        "export function activate(){ c('b',()=>t('next')); c('d',()=>t('after'));
            c('a',()=>{ fill(20); t('stored'); const end=Date.now()+400; while(Date.now()<end); }) }",
    );
    host.invoke_command(ID, "a");
    until(&mut host, toast("stored"));
    let file = lab.data().join(ID).join("store.json");
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    let seen = until(&mut host, |e| matches!(e, HostEvent::RuntimeError { .. }));
    let report = |e: &HostEvent| {
        matches!(e, HostEvent::RuntimeError { phase, message, .. }
        if phase == "command:a" && message.starts_with("storage I/O error"))
    };
    assert!(seen.iter().any(report), "{seen:?}");
    std::fs::remove_dir(&file).unwrap();
    host.invoke_command(ID, "b");
    host.invoke_command(ID, "d");
    until(&mut host, toast("after"));
    assert_eq!(lab.on_disk().len(), 20);
}

const CRASH: &str = "GRAVIFY_TEST_CRASH";

/// Not a test by itself: the program that [`a_crash_leaves_a_whole_file`] stops in the middle of a write.
#[test]
fn the_program_that_crashes() {
    let Some(data) = std::env::var_os(CRASH) else { return };
    let lab = Lab::new();
    let code = "export function activate(){ c('a',()=>{ s.clear(); s.set('big','x'.repeat(500000)); fill(200) }) }";
    let mut host = lab.start(HostConfig::new(data), code);
    DISK.slower_ms.store(15, Relaxed);
    loop {
        host.invoke_command(ID, "a");
        host.drain_events();
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_crash_leaves_a_whole_file() {
    let lab = Lab::new();
    let file = lab.data().join(ID).join("store.json");
    for round in 0..4 {
        let mut program = std::process::Command::new(std::env::current_exe().unwrap());
        program.args(["--exact", "the_program_that_crashes"]).env(CRASH, lab.data());
        program.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut program, 0x0800_0000); // no window
        let mut program = program.spawn().unwrap();
        let start = Instant::now();
        while !file.exists() {
            assert!(start.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(1));
        }
        std::thread::sleep(Duration::from_millis(60 + 17 * round));
        program.kill().unwrap();
        program.wait().unwrap();
        let kept = lab.on_disk().len();
        // Before the callback stored something, after its first value, or all of it.
        assert!([0, 1, 201].contains(&kept), "{kept}");
        std::fs::remove_file(&file).unwrap();
    }
}
