//! Real QuickJS workers, synthetic playback and a temporary profile. No desktop integrations.
use gravify_lab::{Lab, Setup, Step, Target};
use gravify_state::{Dialog, Message, Route};
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};
use tempfile::TempDir;

fn lab(root: &TempDir, scale: f32) -> Lab {
    let mut lab = Lab::new(&Setup {
        page: "/extensions".into(),
        width: (1280. * scale) as u32,
        height: (850. * scale) as u32,
        scale,
        ..Setup::default()
    })
    .unwrap();
    lab.extensions(root.path().join("profile"));
    click(&mut lab, "extensions-own");
    lab
}

fn mark(id: &str) -> Target {
    Target::Name(id.into())
}

fn click(l: &mut Lab, id: &str) {
    l.step(&Step::Click(mark(id))).unwrap_or_else(|e| panic!("click {id}: {e}"));
}

fn until(l: &mut Lab, why: &str, done: impl Fn(&mut Lab) -> bool) {
    let start = Instant::now();
    while !done(l) {
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "{why}: {:?}, {:?}",
            l.addons().error,
            l.addons().installed.iter().map(|(k, a)| (k, a.running, a.error, a.pending)).collect::<Vec<_>>()
        );
        std::thread::sleep(Duration::from_millis(15));
        l.wait(20);
    }
}

fn script(dir: &Path, permissions: &[&str], code: &str) {
    fs::create_dir_all(dir).unwrap();
    let manifest = serde_json::json!({"id":"lab.tools","name":"Lab Tools","version":"1.0.0","minApiVersion":1,"main":"main.js","permissions":permissions});
    fs::write(dir.join("main.js"), code).unwrap();
    fs::write(dir.join("manifest.json"), manifest.to_string()).unwrap();
}

fn permission(l: &mut Lab) {
    until(l, "permission dialog", |l| matches!(l.app().dialog, Some(Dialog::ExtensionPermissions(..))));
    l.wait(350);
    assert!(l.find(&mark("extension-permissions")).is_ok());
}

fn install(l: &mut Lab, path: &Path) {
    click(l, "extension-install");
    l.wait(350);
    click(l, "extension-path");
    l.step(&Step::Type(path.to_string_lossy().into_owned())).unwrap();
    click(l, "extension-confirm");
    permission(l);
}

fn accept(l: &mut Lab) {
    click(l, "extension-confirm");
    l.wait(350);
}

fn sample(l: &mut Lab, x: usize, y: usize) -> [u8; 3] {
    let bytes = l.png().unwrap();
    let mut reader = png::Decoder::new(bytes.as_slice()).read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size()];
    let frame = reader.next_frame(&mut pixels).unwrap();
    let offset = (y * frame.width as usize + x) * 4;
    pixels[offset..offset + 3].try_into().unwrap()
}

fn toast(l: &Lab, text: &str) -> bool {
    l.app()
        .toasts
        .shown()
        .iter()
        .any(|t| matches!(&t.text,Message::Extension(name,msg) if name=="Lab Tools"&&msg==text))
}

#[test]
fn user_menu_template_cancel_then_enable_and_remove() {
    let root = TempDir::new().unwrap();
    let mut l = lab(&root, 1.25);
    l.act(gravify_state::Action::Go(Route::Home.into()));
    click(&mut l, "user-widget-link");
    l.wait(350);
    click(&mut l, "menu-item: Extensions");
    assert_eq!(l.app().page().route, Route::Extensions);
    click(&mut l, "extension-new");
    permission(&mut l);
    let id = l.addons().installed.keys().next().unwrap().clone();
    assert!(!l.addons().installed[&id].running);
    l.step(&Step::Key("Escape".into())).unwrap();
    until(&mut l, "cancel", |l| l.addons().installed[&id].pending.is_none());
    l.wait(350);
    let toggle = format!("extension-toggle:{id}");
    click(&mut l, &toggle);
    permission(&mut l);
    accept(&mut l);
    let button = format!("extension-button:{id}:hello");
    until(&mut l, "template", |l| l.find(&mark(&button)).is_ok());
    click(&mut l, &button);
    until(&mut l, "template toast", |l| {
        l.app()
            .toasts
            .shown()
            .iter()
            .any(|t| matches!(&t.text,Message::Extension(n,m) if n=="My extension"&&m=="Hello!"))
    });
    click(&mut l, &toggle);
    until(&mut l, "off", |l| !l.addons().installed[&id].running);
    click(&mut l, &toggle);
    until(&mut l, "on with existing grants", |l| l.addons().installed[&id].running);
    // Its commands come a little later and move what is below them, also between the two halves of a click.
    until(&mut l, "its command", |l| l.find(&mark(&format!("extension-command:{id}:hello"))).is_ok());
    click(&mut l, &format!("extension-folder:{id}"));
    click(&mut l, &format!("extension-remove:{id}"));
    l.wait(350);
    assert!(matches!(l.app().dialog, Some(Dialog::RemoveExtension(_))));
    accept(&mut l);
    until(&mut l, "removed", |l| l.addons().installed.is_empty());
    assert!(l.find(&mark(&button)).is_err());
}

const TOOLS: &str = r##"
export function activate(){
  const show=message=>gravify.toasts.show({message});
  gravify.commands.register({id:"bar",title:"Bar",button:"player",shortcut:"Ctrl+Alt+Shift+B",run(){show("bar")}});
  gravify.commands.register({id:"reserved",title:"No",shortcut:"Ctrl+K",run(){show("reserved")}});
  gravify.menus.register({id:"now",target:"player",label:"Current",when:"playing",run(ctx){show(ctx.uri?"playing":"no track")}});
  gravify.menus.register({id:"paused",target:"player",label:"Paused",when:"paused",run(){show("paused")}});
  gravify.themes.register({id:"slate",name:"Slate",tokens:{"bg.base":"#0b1018","bg.highlight":"#04101a","text.primary":"#0b1018"}});
  gravify.pages.register({id:"test",title:"Sample page",render(){return {type:"column",children:[
    {type:"text",text:"Lab heading",style:"heading"},
    {type:"button",label:"Press",id:"press"},
    {type:"input",id:"note"},
    {type:"list",items:Array.from({length:40},(_,i)=>({id:"row"+i,title:"Row "+i}))}
  ]}},onAction(a){
        if(a.id==="press"){gravify.playback.pause();gravify.playback.pause();}
        show(a.value || a.id)
    }});
}"##;
const GRANTS: &[&str] =
    &["ui.commands", "ui.menus", "ui.toasts", "ui.pages", "theme.write", "playback.read", "playback.control"];

#[test]
fn command_shortcut_conditional_menu_and_clipped_page() {
    let root = TempDir::new().unwrap();
    let dir = root.path().join("tools");
    script(&dir, GRANTS, TOOLS);
    let mut l = lab(&root, 1.);
    let mut playing = gravify_lab::fake::playing();
    playing.is_playing = true;
    l.event(gravify_state::Event::Player(Box::new(playing)));
    let before = sample(&mut l, 500, 720);
    install(&mut l, &dir.join("manifest.json"));
    let prompt = sample(&mut l, 408, 380);
    accept(&mut l);
    until(&mut l, "commands", |l| l.find(&mark("extension-button:lab.tools:bar")).is_ok());
    until(&mut l, "theme", |l| sample(l, 500, 720) != before);
    click(&mut l, "extension-new");
    permission(&mut l);
    assert_eq!(sample(&mut l, 408, 380), prompt, "theme must not affect permission prompts");
    click(&mut l, "extension-cancel");
    l.wait(350);
    l.step(&Step::Key("Ctrl+Alt+Shift+B".into())).unwrap();
    until(&mut l, "shortcut", |l| toast(l, "bar"));
    l.step(&Step::Key("Ctrl+K".into())).unwrap();
    l.step(&Step::Key("Escape".into())).unwrap();
    click(&mut l, "extension-button:lab.tools:bar");
    l.step(&Step::RightClick(mark("context-item-link"))).unwrap();
    l.wait(300);
    assert!(l.find(&mark("menu-item: Lab Tools · Paused")).is_err());
    click(&mut l, "menu-item: Lab Tools · Current");
    until(&mut l, "menu context", |l| toast(l, "playing"));
    click(&mut l, "extension-page:lab.tools:test");
    until(&mut l, "page", |l| l.find(&mark("extension-action:press")).is_ok());
    click(&mut l, "extension-action:press");
    until(&mut l, "page event", |l| toast(l, "press"));
    // Screen collects effects on the frame after the state change.
    l.wait(50);
    assert!(!l.app().player.is_playing.get());
    assert!(l.effects().contains(&gravify_state::Effect::Player(gravify_state::Command::Pause)));
    assert!(!l.effects().contains(&gravify_state::Effect::Player(gravify_state::Command::Resume)));
    assert!(!toast(&l, "reserved"));
    click(&mut l, "extension-input:note");
    l.step(&Step::Type("a".into())).unwrap();
    l.step(&Step::Type("b".into())).unwrap();
    until(&mut l, "input draft", |l| toast(l, "ab"));
    let banner = l.find(&mark("extension-banner")).unwrap();
    l.step(&Step::Hover(mark("extension-item:row1"))).unwrap();
    l.step(&Step::Wheel(5.)).unwrap();
    l.wait(400);
    assert_eq!(banner, l.find(&mark("extension-banner")).unwrap());
    assert!(l.find(&mark("extension-item:row0")).is_err());
    click(&mut l, "extension-disable");
    until(&mut l, "page disabled", |l| !l.addons().installed["lab.tools"].running);
    assert_eq!(l.app().page().route, Route::Extensions);
    assert!(l.find(&mark("extension-button:lab.tools:bar")).is_err());
}

/// In the theme of a new installation Grave stands in the same panel.
#[test]
fn a_button_in_the_player_has_room_beside_the_dancer() {
    let root = TempDir::new().unwrap();
    let dir = root.path().join("tools");
    script(&dir, GRANTS, TOOLS);
    let mut l = lab(&root, 1.);
    l.theme("gravify/Night").unwrap();
    l.event(gravify_state::Event::Player(Box::new(gravify_lab::fake::playing())));
    install(&mut l, &dir.join("manifest.json"));
    accept(&mut l);
    until(&mut l, "running", |l| l.addons().installed["lab.tools"].running);
    until(&mut l, "its button", |l| l.find(&mark("extension-button:lab.tools:bar")).is_ok());
    l.wait(500);
    let all = l.outcome().elements;
    let find = |name: &str| all.iter().find(|e| e.name == name).map(|e| e.rect).unwrap_or_else(|| panic!("no {name}"));
    let (him, button) = (find("dancer"), find("extension-button:lab.tools:bar"));
    assert!(him[0] + him[2] <= button[0], "{him:?} {button:?}");
    // With one more sign there is no room for him, and the title keeps its own.
    l.seed_now_playing(gravify_state::NowPlaying { can_hide: true, ..Default::default() });
    l.wait(500);
    let all = l.outcome().elements;
    let find = |name: &str| all.iter().find(|e| e.name == name).map(|e| e.rect);
    let (cover, hide, save) = (find("cover-art-button"), find("hide-button"), find("player-add-button"));
    let (cover, hide, save) = (cover.unwrap(), hide.unwrap(), save.unwrap());
    assert!(find("dancer").is_none() && find("extension-button:lab.tools:bar").is_some());
    assert!(hide[0] - cover[0] - cover[2] >= 90. && save[0] + save[2] <= button[0], "{cover:?} {hide:?} {save:?}");
}

#[test]
fn file_changes_reload_and_new_grants_are_never_implicit() {
    let root = TempDir::new().unwrap();
    let dir = root.path().join("tools");
    let code = "export function activate(){gravify.toasts.show({message:'first'})}";
    script(&dir, &["ui.toasts"], code);
    let mut l = lab(&root, 1.5);
    install(&mut l, &dir.join("main.js"));
    accept(&mut l);
    until(&mut l, "first load", |l| toast(l, "first"));
    fs::write(dir.join("main.js"), code.replace("first", "updated")).unwrap();
    until(&mut l, "hot reload", |l| toast(l, "updated"));
    script(&dir, &["ui.toasts", "playback.control"], &code.replace("first", "more"));
    permission(&mut l);
    assert!(!l.addons().installed["lab.tools"].running);
    assert_eq!(l.addons().installed["lab.tools"].granted, ["ui.toasts"]);
    assert!(!toast(&l, "more"));
    click(&mut l, "extension-cancel");
    until(&mut l, "declined", |l| l.addons().installed["lab.tools"].pending.is_none());
    assert!(!l.addons().installed["lab.tools"].running);
}

#[test]
fn hostile_scripts_stop_without_taking_the_shell_with_them() {
    for code in [
        "export function activate(){while(true){}}",
        "export function activate(){for(let i=0;i<10000;i++){try{gravify.toasts.show('spam'+i)}catch(e){}}}",
        "export function activate(){gravify.net.fetch('https://forbidden.example/path')}",
        "export function activate(){throw new Error('bad script')}",
    ] {
        let root = TempDir::new().unwrap();
        let dir = root.path().join("hostile");
        script(&dir, &["ui.toasts"], code);
        let mut l = lab(&root, 1.);
        install(&mut l, &dir);
        accept(&mut l);
        until(&mut l, "fault", |l| l.find(&mark("extension-error:lab.tools")).is_ok());
        assert!(!l.addons().installed["lab.tools"].running);
        click(&mut l, "extension-remove:lab.tools");
        l.wait(300);
        accept(&mut l);
        until(&mut l, "removed", |l| l.addons().installed.is_empty());
        assert!(dir.join("main.js").is_file());
    }
}
