//! What says that there is a newer version. Offline, the update itself is not touched.
use gravify_lab::update::UpdateWindow;
use gravify_lab::{Lab, Setup, Step, Target};
use gravify_state::settings::{SettingsTask, UpdateChannel};
use gravify_state::Effect;
use gravify_ui::shell::{DesktopCommand, Progress, Release};
use gravify_ui::update_window::Wish;
use gravify_ui::WindowRequest;
use rust_glass::input::{Event, Key};
use rust_glass::vec2;

fn rect(lab: &Lab, name: &str) -> Option<[f32; 4]> {
    lab.outcome().elements.into_iter().find(|e| e.name == name).map(|e| e.rect)
}
fn click(lab: &mut Lab, name: &str) {
    lab.step(&Step::Click(Target::Name(name.into()))).unwrap();
}
fn release(progress: Progress) -> Release {
    Release {
        running: "0.1.0-nightly.202612300105".into(),
        next: "0.1.0-nightly.202612310105".into(),
        progress,
        checked: Some(3),
    }
}
fn asked_to_update(lab: &Lab) -> bool {
    lab.window_requests().contains(&WindowRequest::Desktop(DesktopCommand::Update))
}

#[test]
fn the_title_bar_offers_the_restart_only_when_a_version_is_ready() {
    let mut lab = Lab::new(&Setup { width: 1440, height: 900, ..Default::default() }).unwrap();
    assert_eq!(rect(&lab, "update-button"), None);
    let search = rect(&lab, "search-input");
    lab.newer_version();
    let wide = rect(&lab, "update-button").unwrap();
    assert!(wide[2] > 100., "with its words: {wide:?}");
    assert_eq!(rect(&lab, "search-input"), search, "the search field stays where it is");
    click(&mut lab, "update-button");
    assert!(asked_to_update(&lab));

    let mut narrow = Lab::new(&Setup { width: 800, height: 600, ..Default::default() }).unwrap();
    narrow.newer_version();
    assert_eq!(rect(&narrow, "update-button").unwrap()[2], 32., "no room for words");
}

#[test]
fn the_profile_menu_has_the_restart_too() {
    let mut lab = Lab::new(&Setup::default()).unwrap();
    lab.newer_version();
    click(&mut lab, "user-widget-link");
    lab.wait(300);
    click(&mut lab, "menu-item: Restart to update");
    assert!(asked_to_update(&lab));
}

#[test]
fn the_settings_look_for_a_version_and_change_the_channel() {
    let mut lab = Lab::new(&Setup { page: "/preferences".into(), ..Default::default() }).unwrap();
    lab.window_state().release = release(Progress::Current);
    click(&mut lab, "settings-search-button");
    lab.step(&Step::Type("updates".into())).unwrap();
    click(&mut lab, "gravify.version");
    assert!(lab.effects().contains(&Effect::SettingsTask(SettingsTask::LookForUpdate)));
    lab.window_state().release = release(Progress::Ready);
    lab.wait(100);
    click(&mut lab, "gravify.version");
    assert!(lab.effects().contains(&Effect::SettingsTask(SettingsTask::Update)));
    assert_eq!(release(Progress::Current).channel(), UpdateChannel::Nightly, "a nightly build follows its own channel");
}

#[test]
fn the_icon_rises_and_opens_also_when_the_version_is_there_at_once() {
    let mut window = UpdateWindow::new(1.).unwrap();
    window.show("Opening gravify 0.2.0", 1., true);
    window.step(&[], 0);
    let first = window.pixels();
    window.step(&[], 150);
    let rising = window.pixels();
    window.step(&[], 1200);
    let open = window.pixels();
    assert!(first != rising && rising != open);
    window.step(&[], 300);
    assert!(window.pixels() == open, "nothing moves any more");
    assert!(!window.context().wants_repaint(), "and nothing is drawn for nothing");
}

#[test]
fn an_update_can_be_put_off_until_the_new_version_opens() {
    let mut window = UpdateWindow::new(1.).unwrap();
    window.show("Downloading gravify 0.2.0", 0.3, false);
    window.step(&[], 100);
    assert_eq!(window.step(&[Event::Key(Key::Escape)], 0), [Wish::Skip]);
    window.step(&[Event::PointerMoved(vec2(276., 24.))], 0);
    let wishes = [window.step(&[Event::PointerDown], 0), window.step(&[Event::PointerUp], 0)].concat();
    assert_eq!(wishes, [Wish::Skip], "the cross");
    window.step(&[Event::PointerMoved(vec2(100., 100.))], 0);
    assert_eq!(window.step(&[Event::PointerDown], 0), [Wish::Drag]);
    window.step(&[Event::PointerUp], 0);
    window.show("Opening gravify 0.2.0", 1., true);
    assert_eq!(window.step(&[Event::Key(Key::Escape)], 100), []);
}
