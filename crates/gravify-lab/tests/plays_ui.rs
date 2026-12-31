//! Headless UI walks for Private Session (shell badge, popover, Profile menu, Settings)
//! and Listening Activity controls.

use gravify_lab::{Lab, Setup, Step, Target};
use gravify_state::Event;

fn click(l: &mut Lab, id: &str) {
    l.step(&Step::Click(Target::Name(id.into()))).unwrap();
}

fn has(l: &Lab, id: &str) -> bool {
    l.outcome().elements.iter().any(|e| e.name == id)
}

fn rect(l: &Lab, id: &str) -> [f32; 4] {
    l.outcome().elements.iter().find(|e| e.name == id).unwrap_or_else(|| panic!("missing {id}")).rect
}

#[test]
fn private_session_badge_appears_in_shell_and_turns_off_from_popover() {
    let mut lab =
        Lab::new(&Setup { page: "/preferences".into(), width: 1280, height: 800, ..Default::default() }).unwrap();
    assert!(!has(&lab, "private-session-indicator"), "indicator must be hidden initially");

    // Search for Private session so the toggle is visible in the viewport, then turn it ON.
    click(&mut lab, "settings-search-button");
    lab.step(&Step::Type("private session".into())).unwrap();
    click(&mut lab, "desktop.settings.privateSession");
    assert!(lab.app().settings.private_session);
    assert!(has(&lab, "private-session-indicator"), "shell badge must show when private session is on");
    if let Ok(dir) = std::env::var("GRAVIFY_OWN_PLAYS_PNG") {
        let dir = std::path::Path::new(&dir);
        let _ = std::fs::create_dir_all(dir);
        let _ = std::fs::write(dir.join("private-badge.png"), lab.png().unwrap());
    }

    // Clicking the badge opens its popover with a quick "Turn off" action.
    click(&mut lab, "private-session-indicator");
    assert!(has(&lab, "private-session-popover"));
    assert!(has(&lab, "private-session-turn-off"));
    if let Ok(dir) = std::env::var("GRAVIFY_OWN_PLAYS_PNG") {
        let _ = std::fs::write(std::path::Path::new(&dir).join("private-popover.png"), lab.png().unwrap());
    }

    // Clicking "Turn off" disables Private Session and hides the badge.
    click(&mut lab, "private-session-turn-off");
    assert!(!lab.app().settings.private_session);
    assert!(!has(&lab, "private-session-indicator"));
}

#[test]
fn private_session_and_offline_badges_do_not_overlap() {
    let mut lab =
        Lab::new(&Setup { page: "/preferences".into(), width: 1280, height: 800, ..Default::default() }).unwrap();
    click(&mut lab, "settings-search-button");
    lab.step(&Step::Type("private session".into())).unwrap();
    click(&mut lab, "desktop.settings.privateSession");
    lab.event(Event::Online(false));

    let private = rect(&lab, "private-session-indicator");
    let offline = rect(&lab, "offline-status-indicator");
    assert!(private[0] + private[2] <= offline[0], "badges must not overlap: private={private:?} offline={offline:?}");
}
