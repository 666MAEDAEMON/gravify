//! When the supervisor of the extensions wakes, and that it sleeps otherwise. Rounds are counted where that is possible,
//! because times depend on how busy the PC is.
use gravify_addons::{Bridge, Catalog, Request, Update};
use gravify_ext::PageAction;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const COUNTER: &str = "let n=0; const page=()=>({type:'text', text:''+n}); export function activate(){
    gravify.commands.register({id:'a',title:'A',run(){ gravify.toasts.show(''+ ++n) }});
    gravify.pages.register({id:'p',title:'P',render: page, onAction(){ n++; return page() }}); }";
/// Each answer to the program makes the program ask again, without an end.
const ECHO: &str = "let n=0; const p=()=>gravify.pages.register({id:'p',title:'P',
    render(){ p(); return {type:'text', text:''+n++} }});
    export function activate(){ gravify.commands.register({id:'a',title:'A',run(){}}); p(); }";

struct Lab {
    bridge: Bridge,
    last: Arc<Catalog>,
    toasts: Vec<String>,
    dir: tempfile::TempDir,
}

impl Lab {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let bridge = Bridge::start(dir.path().join("profile"), false, || {}).unwrap();
        Self { bridge, last: Arc::default(), toasts: vec![], dir }
    }

    fn read(&mut self) -> usize {
        let mut n = 0;
        while let Ok(update) = self.bridge.read() {
            n += 1;
            match update {
                Update::Catalog(c) => self.last = c,
                Update::Toast(_, t) => self.toasts.push(t.message),
                Update::Control(_) => {}
            }
        }
        n
    }

    fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let start = Instant::now();
        while !done(self) {
            if self.read() == 0 {
                std::thread::sleep(Duration::from_micros(200));
            }
            assert!(start.elapsed() < Duration::from_secs(20), "{what}: {:?}", self.last.error);
        }
    }

    fn write(&self, folder: &str, id: &str, code: &str) -> PathBuf {
        let dir = self.dir.path().join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        let manifest = serde_json::json!({"id": id, "name": id, "version": "1.0.0", "minApiVersion": 1, "main": "main.js",
            "permissions": ["ui.commands", "ui.toasts", "ui.pages"]});
        std::fs::write(dir.join("manifest.json"), manifest.to_string()).unwrap();
        std::fs::write(dir.join("main.js"), code).unwrap();
        dir
    }

    fn allow(&mut self, id: &str) {
        self.until("consent", |l| l.last.installed.get(id).is_some_and(|a| a.pending.is_some()));
        let ticket = self.last.installed[id].pending.unwrap();
        assert!(self.bridge.send(Request::Consent { id: id.into(), ticket, allow: true }));
    }

    fn install(&mut self, folder: &str, id: &str, code: &str) -> PathBuf {
        let dir = self.write(folder, id, code);
        assert!(self.bridge.send(Request::Install(dir.clone())));
        self.allow(id);
        self.until("running", |l| l.last.installed[id].running && !l.last.installed[id].commands.is_empty());
        dir
    }

    fn command(&self, id: &str) {
        assert!(self.bridge.send(Request::Command(id.into(), "a".into())));
    }

    fn title(&self, id: &str) -> Option<&str> {
        self.last.installed[id].commands.first().map(|c| c.title.as_str())
    }

    /// Rounds in the given time, while the window reads or does not.
    fn rounds(&mut self, time: Duration, read: bool) -> u64 {
        let (before, start) = (self.bridge.rounds(), Instant::now());
        while start.elapsed() < time {
            std::thread::sleep(Duration::from_millis(5));
            if read {
                self.read();
            }
        }
        self.bridge.rounds() - before
    }
}

fn titled(title: &str) -> String {
    format!("export function activate(){{ gravify.commands.register({{id:'a',title:'{title}',run(){{}}}}); }}")
}

fn edit(dir: &Path, title: &str) {
    std::fs::write(dir.join("main.js"), titled(title)).unwrap();
}

#[test]
fn answers_do_not_wait_for_a_timer() {
    let mut l = Lab::new();
    l.install("one", "test.one", COUNTER);
    let mut times = vec![];
    for i in 0..40u64 {
        // Not in step with a timer of the supervisor.
        std::thread::sleep(Duration::from_micros(30_000 + 1_370 * (i % 17)));
        let start = Instant::now();
        l.command("test.one");
        l.until("toast", |l| l.toasts.len() as u64 > i);
        times.push(start.elapsed());
    }
    times.sort();
    // The timer made it 25 ms. The half that was quicker says it, however busy the PC is with something else.
    assert!(times[20] < Duration::from_millis(5), "{:?}", times[20]);
}

#[test]
fn nothing_is_looked_at_while_nothing_happens() {
    let mut l = Lab::new();
    for i in 0..3 {
        l.install(&format!("e{i}"), &format!("test.e{i}"), COUNTER);
    }
    l.rounds(Duration::from_millis(700), true);
    let rounds = l.rounds(Duration::from_secs(2), true);
    assert!(rounds <= 2, "{rounds}");
}

#[test]
fn a_window_that_does_not_read_costs_no_rounds_and_gets_the_newest_state() {
    let mut l = Lab::new();
    l.install("one", "test.one", COUNTER);
    l.read();
    let click = || Request::Page("test.one".into(), "p".into(), PageAction::ButtonClick { id: "x".into() });
    for _ in 0..60 {
        assert!(l.bridge.send(click()));
        std::thread::sleep(Duration::from_millis(5));
    }
    l.rounds(Duration::from_millis(300), false);
    let rounds = l.rounds(Duration::from_secs(1), false);
    assert!(rounds <= 2, "{rounds}");
    // The first ones that waited may be older than the page.
    let last =
        |l: &Lab| l.last.installed["test.one"].content.get("p").is_some_and(|p| format!("{p:?}").contains("\"60\""));
    l.until("the last of 60 clicks", last);
}

#[test]
fn a_script_without_a_pause_gets_no_more_rounds_than_a_timer_would_give() {
    let mut l = Lab::new();
    l.install("one", "test.one", COUNTER);
    l.install("echo", "test.echo", ECHO);
    let rounds = l.rounds(Duration::from_secs(3), true);
    // 40 a second, and those that were saved up before.
    assert!((10..=150).contains(&rounds), "{rounds}");
    assert!(l.last.installed["test.echo"].running);
    l.command("test.one");
    l.until("the other one still answers", |l| !l.toasts.is_empty());
}

#[test]
fn no_answer_is_lost() {
    let mut l = Lab::new();
    for i in 0..8 {
        l.install(&format!("e{i}"), &format!("test.e{i}"), COUNTER);
    }
    for round in 1..=150 {
        for i in 0..8 {
            l.command(&format!("test.e{i}"));
            if (round + i) % 3 == 0 {
                std::thread::yield_now();
            }
        }
        l.until("8 toasts", |l| l.toasts.len() == round * 8);
    }
}

#[test]
fn edited_files_reload_the_extensions_they_belong_to() {
    let mut l = Lab::new();
    let outer = l.install("outer", "test.outer", &titled("first"));
    let inner = l.install("outer/inner", "test.inner", &titled("first"));
    let other = l.install("other", "test.other", &titled("first"));
    // Many times in a row, as an editor or a build does it.
    for i in 0..20 {
        edit(&other, &format!("other {i}"));
        std::thread::sleep(Duration::from_millis(10));
    }
    l.until("other", |l| l.title("test.other") == Some("other 19"));
    assert_eq!(l.title("test.outer"), Some("first"));
    // The folder of one lies in that of another: both hear of it, as each did with a watcher of its own.
    edit(&outer, "outer");
    l.until("outer", |l| l.title("test.outer") == Some("outer"));
    edit(&inner, "inner");
    l.until("inner", |l| l.title("test.inner") == Some("inner"));
    // A script that stopped starts again when it is repaired.
    std::fs::write(other.join("main.js"), "export function activate(){ for(;;); }").unwrap();
    l.until("stopped", |l| !l.last.installed["test.other"].running && l.last.installed["test.other"].error.is_some());
    edit(&other, "repaired");
    l.until("repaired", |l| l.last.installed["test.other"].running && l.title("test.other") == Some("repaired"));
    // Nobody watches what is switched off or removed.
    assert!(l.bridge.send(Request::Disable("test.other".into())));
    assert!(l.bridge.send(Request::Remove("test.inner".into())));
    l.until("off", |l| !l.last.installed["test.other"].running && !l.last.installed.contains_key("test.inner"));
    edit(&other, "off");
    std::thread::sleep(Duration::from_millis(600));
    l.read();
    assert!(!l.last.installed["test.other"].running);
    edit(&outer, "last");
    l.until("the one that is left", |l| l.title("test.outer") == Some("last"));
}

#[test]
fn switching_quickly_ends_in_the_last_state() {
    let mut l = Lab::new();
    l.install("one", "test.one", COUNTER);
    l.install("two", "test.two", COUNTER);
    for _ in 0..10 {
        assert!(l.bridge.send(Request::Disable("test.one".into())));
        assert!(l.bridge.send(Request::Enable("test.one".into())));
        l.read();
        std::thread::sleep(Duration::from_millis(3));
    }
    l.until("on", |l| l.last.installed["test.one"].running && !l.last.installed["test.one"].commands.is_empty());
    let toasts = l.toasts.len();
    l.command("test.one");
    l.until("toast", |l| l.toasts.len() > toasts);
    assert!(l.bridge.send(Request::Enable("test.one".into())));
    assert!(l.bridge.send(Request::Remove("test.one".into())));
    l.until("gone", |l| !l.last.installed.contains_key("test.one"));
    l.command("test.two");
    l.until("the other one", |l| l.toasts.len() > toasts + 1);
}

#[test]
fn the_supervisor_ends_with_the_program() {
    for busy in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let alive = Arc::new(());
        let held = alive.clone();
        let bridge = Bridge::start(dir.path().join("profile"), false, move || {
            let _ = &held;
        })
        .unwrap();
        let mut l = Lab { bridge, last: Arc::default(), toasts: vec![], dir };
        let endless = "export function activate(){ gravify.commands.register({id:'a',title:'A',run(){ for(;;); }}); }";
        l.install("one", "test.one", endless);
        std::thread::sleep(Duration::from_millis(100));
        if busy {
            l.command("test.one");
            std::thread::sleep(Duration::from_millis(20));
        }
        drop(l.bridge);
        let start = Instant::now();
        while Arc::strong_count(&alive) > 1 {
            assert!(start.elapsed() < Duration::from_secs(5), "busy: {busy}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

/// Its answer is still out when it is switched off, and it would never come.
#[test]
fn a_script_that_is_switched_off_in_the_middle_of_its_work_holds_nobody_up() {
    let mut l = Lab::new();
    l.install("one", "test.one", COUNTER);
    let endless = "export function activate(){ gravify.commands.register({id:'a',title:'A',run(){
        gravify.toasts.show('begun'); for(;;); }}); }";
    l.install("busy", "test.busy", endless);
    for round in 1..=5 {
        let begun = Instant::now();
        l.command("test.busy");
        l.until("begun", |l| l.toasts.iter().filter(|t| *t == "begun").count() == round);
        assert!(l.bridge.send(Request::Disable("test.busy".into())));
        l.command("test.one");
        l.until("off", |l| !l.last.installed["test.busy"].running);
        // A slow computer may switch it off only after its 100 ms are over, and then it has failed.
        if begun.elapsed() < Duration::from_millis(100) {
            assert_eq!(l.last.installed["test.busy"].error, None, "it was switched off and has not failed");
        }
        l.until("the other one", |l| l.toasts.iter().any(|t| *t == round.to_string()));
        assert!(l.bridge.send(Request::Enable("test.busy".into())));
        l.until("on", |l| l.last.installed["test.busy"].running && l.title("test.busy").is_some());
    }
    l.rounds(Duration::from_millis(600), true);
    let rounds = l.rounds(Duration::from_secs(1), true);
    assert!(rounds <= 2, "{rounds} rounds while nothing happens");
}
