//! Offline walks for the common overlays. No desktop input, clipboard or browser.
use gravify_lab::{Lab, Setup, Step, Target};
use gravify_state::{Action, Dialog, Effect};
use gravify_ui::{shell::DesktopCommand, WindowRequest};
use rust_glass::paint::{Mark, Painted};

fn key(lab: &mut Lab, k: &str) {
    lab.step(&Step::Key(k.into())).unwrap();
}
fn seen(lab: &Lab, name: &str) -> bool {
    lab.find(&Target::Name(name.into())).is_ok()
}
fn click(lab: &mut Lab, name: &str) {
    lab.step(&Step::Click(Target::Name(name.into()))).unwrap();
}
fn about(lab: &mut Lab) {
    lab.act(Action::ShowDialog(Some(Dialog::About)));
    lab.wait(350);
    assert!(seen(lab, "about-dialog") && seen(lab, "about-version") && seen(lab, "gravify-logo"));
}

#[test]
fn about_traps_focus_copies_the_version_and_sends_only_the_chosen_request() {
    let mut lab = Lab::new(&Setup { width: 800, height: 600, ..Default::default() }).unwrap();
    key(&mut lab, "Alt");
    click(&mut lab, "menu-item: Help");
    click(&mut lab, "menu-item: About gravify");
    lab.wait(350);
    assert!(seen(&lab, "about-dialog"));
    assert!(!seen(&lab, "Restart to update"));
    key(&mut lab, "Tab");
    key(&mut lab, "Enter");
    assert!(seen(&lab, "version-copied"));
    key(&mut lab, "Tab");
    key(&mut lab, "Space");
    // They are shown here, not on a page that needs a connection.
    assert_eq!(lab.app().dialog, Some(Dialog::Licenses));
    lab.wait(350);
    assert!(seen(&lab, "licenses") && !seen(&lab, "about-dialog"));
    let words = "gravify is free software under the GNU General Public License";
    assert!(lab.painted().iter().any(|m| matches!(&m.what, Painted::Text(t) if t.starts_with(words))));
    key(&mut lab, "Escape");
    lab.wait(350);
    about(&mut lab);
    for _ in 0..3 {
        key(&mut lab, "Tab");
    }
    key(&mut lab, "Enter");
    assert!(lab.effects().contains(&Effect::OpenUrl("https://www.patreon.com/loreanxavier".into())));
    key(&mut lab, "Tab");
    key(&mut lab, "Space");
    assert_eq!(lab.app().dialog, None);
    lab.wait(320);
    assert!(!seen(&lab, "about-dialog"));
}

#[test]
fn the_licenses_scroll_with_the_keys_and_a_frame_costs_the_lines_in_view() {
    let mut lab = Lab::new(&Setup { width: 1000, height: 750, ..Default::default() }).unwrap();
    lab.act(Action::ShowDialog(Some(Dialog::Licenses)));
    lab.wait(500);
    let area = lab.outcome().elements.iter().find(|e| e.name == "licenses").unwrap().rect;
    let mut seen = std::collections::BTreeSet::new();
    let mut look = |lab: &Lab| {
        let mut lines = 0;
        let title = |m: &&_| matches!(m, Mark { what: Painted::Text(t), .. } if &**t == "Third-party licenses");
        let layer = lab.painted().iter().find(title).unwrap().layer;
        for mark in lab.painted().iter().filter(|m| m.layer == layer && m.clip.min.y >= area[1]) {
            let Painted::Text(text) = &mark.what else { continue };
            let end = mark.rect.max.x;
            assert!(end <= area[0] + area[2] - 8., "{text} ends at {end}, under the bar or cut off");
            seen.insert(text.to_string());
            lines += 1;
        }
        assert!((10..=(area[3] / 20.) as usize + 4).contains(&lines), "{lines} lines");
    };
    look(&lab);
    for _ in 0..60 {
        key(&mut lab, "PageDown");
        lab.wait(200);
        look(&lab);
    }
    key(&mut lab, "End");
    for _ in 0..40 {
        lab.wait(16);
        look(&lab);
    }
    lab.wait(1000);
    look(&lab);
    assert!(seen.contains("<https://www.gnu.org/licenses/why-not-lgpl.html>."), "the end of the GPL");
    assert!(seen.iter().any(|t| t.starts_with("- windows-sys")) && seen.len() > 1000, "{}", seen.len());
    key(&mut lab, "Home");
    lab.wait(1500);
    let first = "gravify is free software";
    assert!(lab.painted().iter().any(|m| matches!(&m.what, Painted::Text(t) if t.starts_with(first))));
}

#[test]
fn about_exposes_only_a_staged_update_and_escape_preserves_it() {
    let mut lab = Lab::new(&Setup { width: 1000, height: 750, scale: 1.25, ..Default::default() }).unwrap();
    lab.window_state().update_available = true;
    about(&mut lab);
    key(&mut lab, "Escape");
    assert_eq!(lab.app().dialog, None);
    lab.wait(320);
    assert!(!lab.window_requests().contains(&WindowRequest::Desktop(DesktopCommand::Update)));
    about(&mut lab);
    click(&mut lab, "Restart to update");
    assert!(lab.window_requests().contains(&WindowRequest::Desktop(DesktopCommand::Update)));
}

fn bounds(lab: &Lab, name: &str) -> [f32; 4] {
    lab.outcome().elements.into_iter().find(|e| e.name == name).unwrap().rect
}

#[test]
fn row_arrows_select_cells_and_only_space_plays_and_only_once() {
    let mut lab = Lab::new(&Setup { page: "/playlist/small".into(), ..Default::default() }).unwrap();
    click(&mut lab, "tracklist-row-title");
    let initial = bounds(&lab, "focused-track-cell");
    key(&mut lab, "Right");
    assert!(bounds(&lab, "focused-track-cell")[0] > initial[0]);
    key(&mut lab, "Left");
    assert_eq!(bounds(&lab, "focused-track-cell"), initial);
    key(&mut lab, "shift+Down");
    assert!(seen(&lab, "selected-track-row#1"));
    assert_eq!(bounds(&lab, "focused-track-cell")[1], initial[1] + 56.);
    key(&mut lab, "Up");
    assert!(!seen(&lab, "selected-track-row#1"));
    let commands = |l: &Lab| l.effects().iter().filter(|e| matches!(e, Effect::Player(_))).count();
    let before = commands(&lab);
    key(&mut lab, "Enter");
    assert_eq!(commands(&lab), before);
    key(&mut lab, "Space");
    assert_eq!(commands(&lab), before + 1);
    key(&mut lab, "Escape");
    assert!(!seen(&lab, "selected-track-row"));
}

#[test]
fn menus_start_on_the_container_and_wrap_and_return_to_the_page() {
    let mut lab = Lab::new(&Setup { page: "/playlist/small".into(), ..Default::default() }).unwrap();
    lab.step(&Step::RightClick(Target::Name("tracklist-row-title".into()))).unwrap();
    assert!(!seen(&lab, "focused-menu-item"));
    key(&mut lab, "Down");
    let first = bounds(&lab, "focused-menu-item");
    key(&mut lab, "Up");
    assert!(bounds(&lab, "focused-menu-item")[1] > first[1]);
    key(&mut lab, "Down");
    assert_eq!(first, bounds(&lab, "focused-menu-item"));
    key(&mut lab, "Escape");
    assert!(!seen(&lab, "context-menu"));
}

#[test]
fn toast_dismissal_and_modal_backdrop_do_not_fall_through() {
    let mut lab = Lab::new(&Setup { width: 1200, height: 900, scale: 1.5, ..Default::default() }).unwrap();
    lab.act(Action::Copy { text: "example".into(), is_link: true });
    lab.wait(240);
    let [_, top, _, height] = bounds(&lab, "snackbar");
    assert_eq!((top, height), (444., 48.));
    click(&mut lab, "snackbar");
    lab.wait(210);
    assert!(!seen(&lab, "snackbar"));
    about(&mut lab);
    lab.step(&Step::Click(Target::At(12., 90.))).unwrap();
    lab.wait(310);
    assert!(!seen(&lab, "dialog"));
    assert_eq!(lab.outcome().page, "/");
}

#[test]
fn mid_width_album_anchors_the_title_above_a_full_metadata_line() {
    let mut lab = Lab::new(&Setup { page: "/album/x".into(), width: 1440, height: 900, ..Default::default() }).unwrap();
    lab.step(&Step::Panels(420, 280)).unwrap();
    lab.wait(350);
    let [x, y, width, height] = bounds(&lab, "h1");
    assert!((x - 697.).abs() < 1. && (width - 669.).abs() < 1., "{x} {width}");
    assert!((y + height - 279.).abs() < 1., "{}", y + height);
}

#[test]
fn space_accepts_the_default_confirmation_but_shift_tab_can_cancel_it() {
    let mut lab = Lab::new(&Setup::default()).unwrap();
    lab.act(Action::ShowDialog(Some(Dialog::ConfirmClearQueue)));
    lab.wait(320);
    key(&mut lab, "shift+Tab");
    key(&mut lab, "Space");
    let clear = Effect::Player(gravify_state::Command::ClearQueue);
    assert!(lab.app().dialog.is_none() && !lab.effects().contains(&clear));
    lab.wait(320);
    lab.act(Action::ShowDialog(Some(Dialog::ConfirmClearQueue)));
    lab.wait(320);
    key(&mut lab, "Space");
    assert!(lab.effects().contains(&clear));
}

/// Every menu that a button opens gives the focus back to it: after Escape, Enter opens the menu again.
#[test]
fn escape_gives_the_focus_back_to_the_button_that_opened_a_menu() {
    let cases: [(&str, &str, &str); 9] = [
        ("/album/x", "user-widget-link", "user-widget-menu"),
        ("/album/x", "Create", "global-create-playlist"),
        ("/album/x", "sort-and-view-picker", "sort-and-view-menu"),
        ("/album/x", "more-button", "context-menu"),
        ("/playlist/small", "combobox", "context-menu"),
        ("/playlist/small", "column-header-context-menu", "menuitemcheckbox"),
        ("/show/x", "episode-sort", "context-menu"),
        ("/show/x", "episode-filter", "context-menu"),
        ("/artist/x", "more-button", "context-menu"),
    ];
    for (page, button, menu) in cases {
        let mut lab = Lab::new(&Setup { page: page.into(), width: 1440, height: 900, ..Default::default() }).unwrap();
        lab.wait(400);
        if button == "column-header-context-menu" {
            lab.step(&Step::Hover(Target::Name("tracklist-header".into()))).unwrap();
        }
        click(&mut lab, button);
        assert!(seen(&lab, menu), "{button} opens {menu}");
        key(&mut lab, "Escape");
        lab.wait(100);
        assert!(!seen(&lab, menu), "{button}: Escape closes");
        key(&mut lab, "Enter");
        assert!(seen(&lab, menu), "{button}: Enter opens it again");
    }
}
