//! Windows draws with Direct3D 11, the other systems with wgpu. Both have to give the same pictures.
#![cfg(windows)]

use gravify_lab::{Lab, Setup, Step, Target};
use gravify_state::RightPanel;
use gravify_ui::rust_glass::headless::Card;

const PAGES: [&str; 12] = [
    "/",
    "/playlist/x",
    "/album/x",
    "/artist/x",
    "/search",
    "/search/tea",
    "/user/mira",
    "/collection/tracks",
    "/preferences",
    "/miniplayer",
    "/miniplayer/lyrics",
    "/miniplayer/video",
];

/// Edges of text may be off by two steps of 255, everything else by one.
fn compare(name: &str, setup: &Setup, steps: &[Step]) {
    let [a, b] = [Card::Wgpu, Card::Direct3d11].map(|card| {
        let mut lab = Lab::new(&Setup { card: Some(card), ..setup.clone() }).unwrap();
        for step in steps {
            lab.step(step).unwrap();
        }
        lab.wait(200);
        assert_eq!(lab.drawn_by().contains("Direct3D 11"), card == Card::Direct3d11);
        lab.pixels()
    });
    assert_eq!(a.len(), b.len());
    assert!(a.iter().collect::<std::collections::HashSet<_>>().len() > 100, "{name} is empty");
    let off = |by| a.iter().zip(&b).filter(|(a, b)| a.abs_diff(**b) > by).count();
    let (any, more, much) = (off(0), off(1), off(2));
    println!("{name}: {any} of {} values differ, {more} by more than 1, {much} by more than 2", a.len());
    assert!(much == 0 && more * 1000 < a.len(), "{name}: {more} by more than 1, {much} by more than 2");
}

#[test]
fn pages_look_the_same_on_both_cards() {
    for page in PAGES {
        let (width, height) = if page.starts_with("/miniplayer") { (400, 400) } else { (1100, 700) };
        compare(page, &Setup { page: page.into(), width, height, ..Setup::default() }, &[]);
    }
}

#[test]
fn panels_menus_and_other_scales_look_the_same_on_both_cards() {
    let setup = Setup { page: "/playlist/x".into(), width: 1500, height: 900, scale: 1.25, ..Setup::default() };
    let row = || Target::Name("tracklist-row#2".into());
    compare("scrolled", &setup, &[Step::Hover(row()), Step::Wheel(3.0)]);
    compare("menu", &setup, &[Step::RightClick(row())]);
    compare("queue", &Setup { right: Some(RightPanel::Queue), ..setup.clone() }, &[]);
    compare(
        "playing",
        &Setup { right: Some(RightPanel::NowPlaying), scale: 2.0, width: 2400, height: 1500, ..setup },
        &[],
    );
}
