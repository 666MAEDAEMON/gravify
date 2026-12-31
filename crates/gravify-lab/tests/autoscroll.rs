use gravify_lab::{Lab, Setup, Step, Target};

/// Someone else's playlist: its title is no button, so a press on it scrolls the page.
fn playlist() -> Lab {
    Lab::new(&Setup { page: "/playlist/public".into(), width: 1000, height: 650, ..Setup::default() }).unwrap()
}

#[test]
fn middle_click_locks_on_the_page_and_swallows_the_stop_click() {
    let mut lab = playlist();
    let origin = Target::At(600.0, 200.0);
    lab.step(&Step::MiddleClick(origin)).unwrap();
    assert!(lab.find(&Target::Name("autoscroll-origin".into())).is_ok());
    let top = lab.app().scroll_top;
    lab.step(&Step::Hover(Target::At(600.0, 215.0))).unwrap();
    lab.wait(100);
    assert_eq!(lab.app().scroll_top, top);
    lab.step(&Step::Hover(Target::At(600.0, 300.0))).unwrap();
    lab.wait(200);
    assert!(lab.app().scroll_top > top + 100.0);
    let home = Target::Name("home-button".into());
    lab.step(&Step::Click(home.clone())).unwrap();
    assert_eq!(lab.app().page().route.path(), "/playlist/public");
    assert!(lab.find(&Target::Name("autoscroll-origin".into())).is_err());
    lab.step(&Step::Click(home)).unwrap();
    assert_eq!(lab.app().page().route.path(), "/");
}

fn marked(lab: &Lab, id: &str) -> bool {
    lab.find(&Target::Name(id.into())).is_ok()
}

#[test]
fn holding_and_dragging_stops_on_release_even_after_returning_to_the_origin() {
    let mut lab = playlist();
    let origin = Target::At(600.0, 200.0);
    lab.step(&Step::MiddleDown(origin.clone())).unwrap();
    assert!(marked(&lab, "autoscroll-origin"));
    lab.step(&Step::Hover(Target::At(600.0, 300.0))).unwrap();
    assert!(marked(&lab, "autoscroll-down"));
    lab.wait(100);
    assert!(lab.app().scroll_top > 0.0);
    lab.step(&Step::Hover(origin)).unwrap();
    lab.step(&Step::MiddleUp).unwrap();
    assert!(!marked(&lab, "autoscroll-origin"));
    let top = lab.app().scroll_top;
    lab.wait(150);
    assert_eq!(lab.app().scroll_top, top);
}

#[test]
fn ignore_controls_and_stop_on_escape_focus_loss_or_another_button() {
    let mut lab = playlist();
    lab.step(&Step::MiddleClick(Target::Name("play-button".into()))).unwrap();
    assert!(!marked(&lab, "autoscroll-origin"));
    assert!(lab.effects().is_empty());
    for stop in [
        Step::Key("Escape".into()),
        Step::RightClick(Target::Name("cover-art-button".into())),
        Step::MiddleClick(Target::At(600.0, 200.0)),
        Step::Focus(false),
    ] {
        // Crossing the player on the way to a stop click can scroll a row under the origin.
        let mut lab = playlist();
        lab.step(&Step::MiddleClick(Target::At(600.0, 200.0))).unwrap();
        assert!(marked(&lab, "autoscroll-origin"));
        lab.step(&stop).unwrap();
        assert!(!marked(&lab, "autoscroll-origin"), "{stop:?}");
        assert!(!marked(&lab, "context-menu"));
    }
}

#[test]
fn a_locked_target_does_not_follow_the_pointer_to_a_different_region() {
    let mut lab = playlist();
    lab.step(&Step::MiddleClick(Target::At(600.0, 200.0))).unwrap();
    lab.step(&Step::Hover(Target::At(60.0, 300.0))).unwrap();
    let start = lab.app().scroll_top;
    lab.wait(200);
    let moved = lab.app().scroll_top - start;
    assert!((moved - 200.95).abs() < 2.0, "{moved}");
    lab.step(&Step::Hover(Target::At(60.0, 100.0))).unwrap();
    assert!(marked(&lab, "autoscroll-up"));
    lab.wait(600);
    assert_eq!(lab.app().scroll_top, 0.0);
    assert!(marked(&lab, "autoscroll-origin"));
}

#[test]
fn leaving_the_page_removes_the_origin() {
    let mut lab = playlist();
    lab.step(&Step::MiddleClick(Target::At(600.0, 200.0))).unwrap();
    assert!(marked(&lab, "autoscroll-origin"));
    lab.event(gravify_state::Event::SignedOut);
    assert!(!marked(&lab, "autoscroll-origin"));
}

#[test]
fn a_wheel_notch_preserves_locked_motion_at_the_measured_rate() {
    let mut lab = playlist();
    lab.step(&Step::MiddleDown(Target::At(600.0, 200.0))).unwrap();
    lab.step(&Step::Hover(Target::At(600.0, 215.0))).unwrap();
    lab.step(&Step::MiddleUp).unwrap();
    lab.step(&Step::Hover(Target::At(600.0, 260.0))).unwrap();
    lab.step(&Step::Wheel(1.0)).unwrap();
    assert!(marked(&lab, "autoscroll-down"));
    let before = lab.app().scroll_top;
    lab.wait(600);
    assert!((lab.app().scroll_top - before - 196.0).abs() < 2.0);
    lab.step(&Step::MiddleClick(Target::At(600.0, 260.0))).unwrap();
    lab.step(&Step::MiddleDown(Target::At(600.0, 200.0))).unwrap();
    lab.step(&Step::Hover(Target::At(600.0, 216.0))).unwrap();
    lab.step(&Step::MiddleUp).unwrap();
    assert!(!marked(&lab, "autoscroll-origin"));
}

#[test]
fn a_middle_press_on_a_row_scrolls_its_list() {
    for row in ["tracklist-row#1", "library-item#1"] {
        let mut lab = playlist();
        lab.step(&Step::MiddleClick(Target::Name(row.into()))).unwrap();
        assert!(marked(&lab, "autoscroll-origin"), "{row}");
    }
}
