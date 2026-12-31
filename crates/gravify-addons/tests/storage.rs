//! What a script stores survives the end of the program. The slow disk belongs to the whole process, so this has a
//! program of its own.
use gravify_addons::{Bridge, Catalog, Request, Update};
use gravify_ext::{wait_for_stores, DISK};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn until(b: &Bridge, what: &str, mut done: impl FnMut(&Update) -> bool) {
    let start = Instant::now();
    loop {
        match b.read() {
            Ok(u) if done(&u) => return,
            Ok(_) => {}
            Err(_) => std::thread::sleep(Duration::from_micros(200)),
        }
        assert!(start.elapsed() < Duration::from_secs(20), "{what}");
    }
}

#[test]
fn the_end_of_the_program_waits_for_what_scripts_have_stored() {
    let dir = tempfile::tempdir().unwrap();
    let (script, profile) = (dir.path().join("script"), dir.path().join("profile"));
    std::fs::create_dir_all(&script).unwrap();
    let id = "test.store";
    let manifest = serde_json::json!({"id": id, "name": id, "version": "1.0.0", "minApiVersion": 1, "main": "main.js",
        "permissions": ["ui.commands", "ui.toasts", "storage.local"]});
    std::fs::write(script.join("manifest.json"), manifest.to_string()).unwrap();
    std::fs::write(
        script.join("main.js"),
        "export function activate(){ gravify.commands.register({id:'a',title:'A',run(){
            for(let i=0;i<50;i++) gravify.storage.set('k'+i,i); gravify.toasts.show('stored') }}) }",
    )
    .unwrap();
    let b = Bridge::start(profile.clone(), false, || {}).unwrap();
    let mut last = Arc::<Catalog>::default();
    let mut keep = |u: &Update| {
        if let Update::Catalog(c) = u {
            last = c.clone();
        }
        last.installed.get(id).map(|a| (a.pending, a.running && !a.commands.is_empty()))
    };
    b.send(Request::Install(script));
    let mut ticket = None;
    until(&b, "consent", |u| {
        ticket = keep(u).and_then(|a| a.0);
        ticket.is_some()
    });
    b.send(Request::Consent { id: id.into(), ticket: ticket.unwrap(), allow: true });
    until(&b, "running", |u| keep(u).is_some_and(|a| a.1));
    DISK.slower_ms.store(700, Relaxed);
    b.send(Request::Command(id.into(), "a".into()));
    until(&b, "toast", |u| matches!(u, Update::Toast(..)));
    // Signing out does this in a frame, which must not wait.
    let start = Instant::now();
    drop(b);
    assert!(start.elapsed() < Duration::from_millis(700));
    wait_for_stores(Duration::from_secs(5));
    let data = std::fs::read_dir(profile.join("data")).unwrap().next().unwrap().unwrap().path();
    let file = std::fs::read(data.join(id).join("store.json")).unwrap();
    assert_eq!(serde_json::from_slice::<serde_json::Map<_, _>>(&file).unwrap().len(), 50);
    // With nothing to write nobody waits.
    let start = Instant::now();
    wait_for_stores(Duration::from_secs(5));
    assert!(start.elapsed() < Duration::from_secs(1));
}
