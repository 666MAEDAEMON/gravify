//! Whoever owns a host sleeps on its signal. Nothing here looks after the host unless it was told to.
use gravify_ext::*;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

fn write(root: &Path, id: &str, code: &str) -> PathBuf {
    let dir = root.join(id);
    std::fs::create_dir_all(&dir).unwrap();
    let manifest = serde_json::json!({"id": id, "name": id, "version": "1.0.0", "minApiVersion": 1, "main": "main.js",
        "permissions": ["ui.commands", "ui.toasts", "net.fetch:slow.example.com"]});
    std::fs::write(dir.join("manifest.json"), manifest.to_string()).unwrap();
    std::fs::write(dir.join("main.js"), code).unwrap();
    dir
}

/// Sleeps until the script is through with something and drains once, until the event is there.
fn until(host: &mut ExtensionHost, signal: &Signal, want: impl Fn(&HostEvent) -> bool) {
    let mut seen = vec![];
    loop {
        let mut known = Said::default();
        while !known.now {
            let more = signal.wait(known, Some(Instant::now() + Duration::from_secs(10)));
            assert_ne!(more, known, "nobody said anything after {seen:?}");
            known = more;
        }
        signal.take();
        seen.extend(host.drain_events());
        if seen.iter().any(&want) {
            return;
        }
    }
}

fn loaded(e: &HostEvent) -> bool {
    matches!(e, HostEvent::ExtensionLoaded { .. })
}
fn toast(e: &HostEvent) -> bool {
    matches!(e, HostEvent::ToastShown { .. })
}

/// Holds every request until the gate opens.
struct Never(Arc<(Mutex<Gate>, Condvar)>);

#[derive(Default)]
struct Gate {
    reached: bool,
    open: bool,
}

impl HttpFetcher for Never {
    fn fetch(&self, _: &HttpRequest) -> Result<HttpResponse, HttpFetchError> {
        let mut gate = self.0 .0.lock().unwrap();
        gate.reached = true;
        self.0 .1.notify_all();
        drop(self.0 .1.wait_timeout_while(gate, Duration::from_secs(30), |g| !g.open));
        Err(HttpFetchError::Timeout)
    }
}

#[test]
fn every_way_a_script_can_speak_or_end_raises_the_signal() {
    let tmp = tempfile::tempdir().unwrap();
    let signal = Arc::<Signal>::default();
    let gate = Arc::new((Mutex::new(Gate::default()), Condvar::new()));
    let dns = StaticDnsResolver::new().with_host("slow.example.com", vec!["93.184.216.34".parse().unwrap()]);
    let mut host = ExtensionHost::new(
        HostConfig::new(tmp.path().join("data"))
            .with_signal(signal.clone())
            .with_fetcher(Arc::new(Never(gate.clone())))
            .with_dns_resolver(Arc::new(dns)),
    );
    let code = "const c=(id,run)=>gravify.commands.register({id,title:id,run}); export function activate(){
        c('toast', ()=>gravify.toasts.show('x'));
        c('throw', ()=>{ throw new Error('x') });
        c('later', async ()=>{ await null; throw new Error('x') });
        c('loop', ()=>{ for(;;); });
        c('flood', ()=>{ for(;;) gravify.toasts.show('x') });
        c('fetch', async ()=>{ gravify.toasts.show('x'); await gravify.net.fetch('https://slow.example.com/') }); }";
    let id = host.register_dir(&write(tmp.path(), "test.all", code)).unwrap();
    let faulted = |e: &HostEvent| matches!(e, HostEvent::ExtensionFaulted { .. });
    let error = |e: &HostEvent| matches!(e, HostEvent::RuntimeError { .. });
    host.enable(&id).unwrap();
    until(&mut host, &signal, loaded);
    for (command, want) in [("toast", &toast as &dyn Fn(&HostEvent) -> bool), ("throw", &error), ("later", &error)] {
        assert!(host.invoke_command(&id, command));
        until(&mut host, &signal, want);
    }
    for command in ["loop", "flood"] {
        assert!(host.invoke_command(&id, command));
        until(&mut host, &signal, faulted);
        host.enable(&id).unwrap();
        until(&mut host, &signal, loaded);
    }
    // The server never answers. What was said before is there all the same, and quickly.
    let start = Instant::now();
    assert!(host.invoke_command(&id, "fetch"));
    until(&mut host, &signal, toast);
    assert!(start.elapsed() < Duration::from_secs(5));
    // Switched off, the thread is still held by the request. Its end is said too, so that it can be put away.
    let (state, wait) = (gate.0.lock().unwrap(), Duration::from_secs(10));
    assert!(gate.1.wait_timeout_while(state, wait, |g| !g.reached).unwrap().0.reached);
    host.disable(&id).unwrap();
    host.drain_events();
    signal.take();
    gate.0.lock().unwrap().open = true;
    gate.1.notify_all();
    assert!(signal.wait(Said::default(), Some(Instant::now() + Duration::from_secs(10))).now);
}

#[test]
fn a_script_that_does_not_load_raises_the_signal() {
    let tmp = tempfile::tempdir().unwrap();
    for (id, code) in [("test.syntax", "export function {"), ("test.throws", "throw new Error('x')")] {
        let signal = Arc::<Signal>::default();
        let mut host = ExtensionHost::new(HostConfig::new(tmp.path().join("data")).with_signal(signal.clone()));
        host.load_and_enable(&write(tmp.path(), id, code)).unwrap();
        until(&mut host, &signal, |e| matches!(e, HostEvent::ExtensionFaulted { .. }));
    }
}

/// Sleeps as the supervisor does: until a file changes, then until it is quiet.
fn next(w: &mut ExtensionWatcher, signal: &Signal) -> Vec<String> {
    let limit = Instant::now() + Duration::from_secs(10);
    loop {
        signal.wait(Said::default(), Some(w.deadline().unwrap_or(limit)));
        assert!(Instant::now() < limit, "nothing was told");
        signal.take();
        let ready = w.poll_ready();
        if !ready.is_empty() {
            return ready;
        }
    }
}

/// On Linux and macOS a folder that is not watched any more takes the watches of those inside it along.
#[test]
fn of_two_folders_inside_each_other_the_one_that_stays_is_still_told() {
    let tmp = tempfile::tempdir().unwrap();
    let (outer, inner) = (tmp.path().join("a"), tmp.path().join("a/b"));
    std::fs::create_dir_all(&inner).unwrap();
    let signal = Arc::<Signal>::default();
    let mut w = ExtensionWatcher::new(Duration::from_millis(60)).with_signal(signal.clone());
    for (goes, stays) in [("outer", "inner"), ("inner", "outer")] {
        w.watch("outer", &outer).unwrap();
        w.watch("inner", &inner).unwrap();
        w.unwatch(goes);
        std::fs::write(inner.join("x"), goes).unwrap();
        assert_eq!(next(&mut w, &signal), [stays]);
        w.unwatch(stays);
        signal.take();
    }
}

#[test]
fn one_watcher_serves_folders_that_lie_in_each_other() {
    let tmp = tempfile::tempdir().unwrap();
    let (outer, inner, other) = (tmp.path().join("a"), tmp.path().join("a/b"), tmp.path().join("c"));
    for dir in [&inner, &other] {
        std::fs::create_dir_all(dir).unwrap();
    }
    let signal = Arc::<Signal>::default();
    let mut w = ExtensionWatcher::new(Duration::from_millis(60)).with_signal(signal.clone());
    w.watch("outer", &outer).unwrap();
    w.watch("inner", &inner).unwrap();
    w.watch("other", &other).unwrap();
    w.watch("same", &other).unwrap();
    let next = |w: &mut ExtensionWatcher| next(w, &signal);
    std::fs::write(inner.join("x"), "1").unwrap();
    assert_eq!(next(&mut w), ["inner", "outer"]);
    std::fs::write(outer.join("x"), "1").unwrap();
    // Windows also tells of the folder itself, and only the outer one hears of a file beside the inner one.
    assert_eq!(next(&mut w), ["outer"]);
    std::fs::write(other.join("x"), "1").unwrap();
    assert_eq!(next(&mut w), ["other", "same"]);
    // One of two in the same folder goes. The other one is still told.
    w.unwatch("same");
    std::fs::write(other.join("x"), "2").unwrap();
    assert_eq!(next(&mut w), ["other"]);
    // Edited, switched off and on again: that needs no reload.
    std::fs::write(other.join("x"), "3").unwrap();
    std::thread::sleep(Duration::from_millis(30));
    w.unwatch("other");
    assert_eq!(w.deadline(), None);
    w.watch("other", &other).unwrap();
    std::thread::sleep(Duration::from_millis(150));
    assert!(w.poll_ready().is_empty());
    for id in ["outer", "inner", "other"] {
        w.unwatch(id);
    }
    assert!(!w.is_active());
}

#[test]
fn a_file_that_is_only_read_wakes_nobody() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("main.js");
    std::fs::write(&file, "1").unwrap();
    let signal = Arc::<Signal>::default();
    let mut w = ExtensionWatcher::new(Duration::from_millis(60)).with_signal(signal.clone());
    w.watch("a", tmp.path()).unwrap();
    for _ in 0..3 {
        std::fs::read(&file).unwrap();
    }
    assert_eq!(signal.wait(Said::default(), Some(Instant::now() + Duration::from_millis(100))), Said::default());
}
