//! Jam walks. Screen replaces every effect with an invented server response.
use gravify_lab::{jam, Lab, Setup, Step, Target};
use gravify_model::{
    jam::{Invite, Push, Request, Role},
    Uri,
};
use gravify_state::{
    jam::{Intent, Notice, Prompt},
    Action, Command, Dialog, Effect, Event, Message, RightPanel,
};
fn page(mode: &str) -> Lab {
    Lab::new(&Setup { page: format!("/jam/{mode}"), width: 1100, height: 900, ..Setup::default() }).unwrap()
}
fn mark(name: &str) -> Target {
    Target::Name(name.into())
}
fn found(l: &Lab, name: &str) -> bool {
    l.find(&mark(name)).is_ok()
}
fn click(l: &mut Lab, name: &str) {
    l.step(&Step::Click(mark(name))).unwrap();
    l.wait(320);
}
fn key(l: &mut Lab, key: &str) {
    l.step(&Step::Key(key.into())).unwrap();
}
fn open(l: &mut Lab, token: &str) {
    l.act(Action::Jam(Intent::Open(Invite::parse(token).unwrap())));
    l.wait(350);
}
fn started(l: &Lab) {
    assert_eq!(l.app().jam.role(), Role::Host);
    assert_eq!(l.app().panels.right_panel.open(), Some(RightPanel::Queue));
    assert!(l.effects().iter().any(|e| matches!(e,Effect::Copy(link) if link.ends_with("/socialsession/exampleJam"))));
    assert!(l.app().toasts.shown().iter().any(|n| n.text == Message::LinkCopied));
    assert!(found(l, "jam-qr-code"));
}
#[test]
fn j1_start_from_playlist_menu() {
    let mut l = page("start");
    l.open_menu(gravify_ui::menus::Subject::one(&Uri::playlist("x"), "", None));
    click(&mut l, "menu-item: Start a Jam");
    started(&l);
    assert!(l.effects().iter().any(|e| matches!(e, Effect::Player(Command::PlayContext { .. }))));
}
#[test]
fn j2_open_link_then_explicitly_join_or_cancel() {
    let mut l = page("start");
    open(&mut l, "https://open.spotify.com/intl-pl/socialsession/demo?si=0");
    assert_eq!(l.app().page().route.path(), "/");
    assert!(matches!(l.app().dialog, Some(Dialog::Jam(Prompt::Join))));
    assert!(!l.effects().iter().any(|e| matches!(e, Effect::Jam(_, Request::Join { .. }))));
    key(&mut l, "Escape");
    l.wait(300);
    assert!(l.app().dialog.is_none());
    click(&mut l, "search-input");
    l.step(&Step::Type("spotify:socialsession:demo".into())).unwrap();
    key(&mut l, "Enter");
    l.wait(400);
    click(&mut l, "jam-modal-confirm-button");
    assert_eq!(l.app().jam.role(), Role::Guest);
}
#[test]
fn j3_invite_card_copy_end_and_leave() {
    for (mode, label) in [("one", Prompt::End), ("guest", Prompt::Leave)] {
        let mut l = page(mode);
        click(&mut l, "jam-invite");
        assert!(!found(&l, "jam-qr-code"));
        click(&mut l, "jam-invite");
        click(&mut l, "jam-copy");
        assert!(l.effects().iter().any(|e| matches!(e, Effect::Copy(_))));
        click(&mut l, "jam-end");
        assert_eq!(l.app().dialog, Some(Dialog::Jam(label)));
        click(&mut l, "jam-modal-cancel");
        assert!(l.app().jam.session.is_some());
        click(&mut l, "jam-end");
        click(&mut l, "jam-modal-confirm-button");
        assert_eq!(l.app().jam.role(), Role::None);
    }
}
#[test]
fn j4_host_permissions_and_guest_queue_only() {
    let mut l = page("host");
    click(&mut l, "queueOnlyMode");
    click(&mut l, "participantVolumeControl");
    let s = l.app().jam.session.as_ref().unwrap();
    assert!(s.queue_only);
    assert_eq!(s.volume, Some(false));
    assert!(l.app().toasts.shown().iter().any(|n| matches!(n.text, Message::Jam(Notice::Control { only: true, .. }))));
    let mut guest = page("queue-only");
    assert!(!found(&guest, "queueOnlyMode"));
    guest.act(Action::TogglePlay);
    guest.act(Action::SetVolume(0.8));
    guest.act(Action::Player(Command::AddToQueue([Uri::track("test")].into())));
    assert!(guest.effects().iter().any(|e| matches!(e, Effect::Player(Command::AddToQueue(_)))));
    assert!(!guest.effects().iter().any(|e| matches!(e, Effect::Player(Command::Resume | Command::SetVolume(_)))));
}
#[test]
fn j5_guest_profile_menu_and_removal() {
    let mut l = page("many");
    click(&mut l, "jam-avatars");
    assert!(found(&l, "jam-member#1"));
    assert!(l.outcome().elements.iter().filter(|e| e.name == "jam-member").count() < 32);
    l.step(&Step::RightClick(mark("jam-member#1"))).unwrap();
    assert!(found(&l, "context-menu"));
    key(&mut l, "Escape");
    click(&mut l, "jam-member#1");
    assert!(l.app().page().route.path().starts_with("/user/"));
    click(&mut l, "jam-remove");
    assert!(matches!(l.app().dialog, Some(Dialog::Jam(Prompt::Remove(_)))));
    click(&mut l, "jam-modal-confirm-button");
    assert_eq!(l.app().jam.session.as_ref().unwrap().members.len(), 31);
    let mut small = page("members");
    click(&mut small, "jam-remove-all");
    assert_eq!(small.app().jam.session.as_ref().unwrap().members.len(), 1);
}
#[test]
fn j6_connect_bar_reopens_shared_queue() {
    let mut l = page("host");
    click(&mut l, "close-panel");
    click(&mut l, "connect-bar-jam");
    assert_eq!(l.app().panels.right_panel.open(), Some(RightPanel::Queue));
    assert!(found(&l, "jam-added-by"));
}
#[test]
fn d6_nearby_starts_with_the_speaker() {
    let mut l = page("nearby");
    click(&mut l, "jam-nearby");
    assert!(!l.app().jam.remote);
    click(&mut l, "jam-modal-confirm-button");
    assert!(l
        .effects()
        .iter()
        .any(|e| matches!(e, Effect::Jam(_, Request::Join { discovered: true, remote: false, .. }))));
}
#[test]
fn d9_device_start_checks_tier_and_network() {
    for mode in ["none", "offline"] {
        let l = page(mode);
        assert!(!found(&l, "Start a Jam"));
    }
    let mut l = page("start");
    click(&mut l, "Start a Jam");
    started(&l);
}
#[test]
fn d10_broadcast_changes_only_on_user_action() {
    let mut l = page("nearby");
    assert_eq!(l.app().jam.broadcast.enabled, Some(false));
    click(&mut l, "jam.broadcasting");
    assert_eq!(l.app().jam.broadcast.enabled, Some(true));
    assert!(l.effects().iter().any(|e| matches!(e, Effect::Jam(_, Request::Broadcast { on: true, .. }))));
}
#[test]
fn f11_friends_start_and_dismiss() {
    let new = || Lab::new(&Setup { right: Some(RightPanel::FriendActivity), ..Setup::default() }).unwrap();
    let mut l = new();
    click(&mut l, "dismiss-jam");
    assert!(l.app().panels.save().jam_dismissed[1]);
    let mut l = new();
    click(&mut l, "Start a Jam");
    started(&l);
}
#[test]
fn l8_create_jam() {
    let mut l = page("start");
    click(&mut l, "Create");
    click(&mut l, "global-create-jam");
    started(&l);
}
#[test]
fn q26_banner_message_and_persistent_dismissal() {
    let new = || Lab::new(&Setup { right: Some(RightPanel::Queue), ..Setup::default() }).unwrap();
    let mut l = new();
    click(&mut l, "dismiss-jam");
    assert!(l.app().panels.save().jam_dismissed[0]);
    assert!(l.app().toasts.shown().iter().any(|t| t.text == Message::Jam(Notice::Dismissed)));
    let mut l = new();
    click(&mut l, "Start a Jam");
    started(&l);
}
#[test]
fn ended_session_and_disabled_remote_join() {
    let l = page("ended");
    assert_eq!(l.app().dialog, Some(Dialog::Jam(Prompt::Ended)));
    let mut l = page("free");
    open(&mut l, "spotify:socialsession:demo");
    click(&mut l, "jam-modal-confirm-button");
    assert!(!l.effects().iter().any(|e| matches!(e, Effect::Jam(_, Request::Join { .. }))));
    click(&mut l, "jam-in-person");
    click(&mut l, "jam-modal-confirm-button");
    assert_eq!(l.app().dialog, Some(Dialog::Jam(Prompt::Joined)));
    let mut newer = jam::session(false, 5);
    newer.timestamp = 20;
    l.event(Event::Social(Push::Session(newer.into())));
    l.event(Event::Social(Push::Session(jam::session(false, 2).into())));
    assert_eq!(l.app().jam.session.as_ref().unwrap().members.len(), 5);
}
