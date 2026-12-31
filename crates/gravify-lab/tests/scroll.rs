//! Whatever scrolls moves alike: the page, the library, menus, panels and shelves.
use gravify_lab::{Lab, Setup, Step, Target};
use gravify_state::RightPanel;
use gravify_ui::rust_glass::input::{Event, Key};
use gravify_ui::rust_glass::widgets::scroll::FOLLOW;
use gravify_ui::rust_glass::{animation::Spring, vec2, Id, Vec2};

fn name(s: &str) -> Target {
    Target::Name(s.into())
}

fn lab(page: &str, right: Option<RightPanel>) -> Lab {
    Lab::new(&Setup { page: page.into(), width: 1280, height: 640, right, ..Setup::default() }).unwrap()
}

/// What stands on screen with a short window: the page, both sides, menus and dialogs.
fn places() -> Vec<(&'static str, Option<RightPanel>, Vec<Step>)> {
    use RightPanel::*;
    let menu = |of: &str| Step::RightClick(name(of));
    vec![
        ("/", Some(NowPlaying), vec![]),
        ("/playlist/public", Some(Queue), vec![]),
        ("/album/one", Some(FriendActivity), vec![]),
        ("/artist/one", Some(Devices), vec![]),
        ("/collection/tracks", None, vec![]),
        ("/search/pap", None, vec![]),
        ("/search", None, vec![]),
        ("/lyrics", None, vec![]),
        ("/preferences", None, vec![]),
        ("/playlist/public", None, vec![menu("tracklist-row")]),
        ("/playlist/public", None, vec![menu("tracklist-row"), Step::Hover(name("menu-item: Add to playlist"))]),
        ("/", None, vec![Step::Click(name("Expand Your Library"))]),
        ("/", None, vec![Step::Key("ctrl+K".into())]),
        ("/", None, vec![Step::Key("ctrl+/".into())]),
    ]
}

/// How far the area is after each frame that follows `event`, and where it comes to rest.
fn follow(l: &mut Lab, id: Id, sideways: bool, event: Event) -> (Vec<f32>, f32) {
    let one = |v: Vec2| if sideways { v.x } else { v.y };
    let start = one(l.scrolled(id).unwrap().0);
    l.frame(&[event]);
    let mut way = vec![one(l.scrolled(id).unwrap().0) - start];
    let to = one(l.scrolled(id).unwrap().1) - start;
    for _ in 0..24 {
        l.frame(&[]);
        way.push(one(l.scrolled(id).unwrap().0) - start);
    }
    (way, to)
}

fn assert_glides(what: &str, way: &[f32], to: f32) {
    let mut spring = Spring::new(0.);
    for (i, at) in way.iter().enumerate() {
        spring.step_within(to, FOLLOW, 1. / 60., 0.01);
        assert!((at - spring.value).abs() <= 1., "{what} is at {at} in frame {i}, not at {}: {way:?}", spring.value);
    }
    // It rests on a whole pixel.
    assert!((way[way.len() - 1] - to).abs() <= 0.5, "{what} does not arrive");
}

#[test]
fn a_notch_moves_every_area_on_the_same_spring() {
    let mut seen = 0;
    for (page, right, steps) in places() {
        let mut l = lab(page, right);
        steps.iter().for_each(|s| l.step(s).unwrap_or_else(|e| panic!("{page} {s:?}: {e}")));
        l.wait(500);
        let mut areas = l.scroll_areas();
        areas.dedup_by_key(|a| a.0);
        for (id, area, sideways) in areas {
            let what = format!("{page} {steps:?} {area:?}");
            assert!(l.scrolled(id).is_some(), "{what} does not use the shared motion");
            let at = area.center();
            l.frame(&[Event::PointerMoved(at)]);
            l.frame(&[]);
            let notch = Event::Scroll(if sideways { vec2(-100., 0.) } else { vec2(0., -100.) });
            let (way, to) = follow(&mut l, id, sideways, notch);
            // Something else lies on its middle, or there is less than a pixel to go.
            if to < 1. {
                continue;
            }
            assert_glides(&what, &way, to);
            seen += 1;
        }
    }
    println!("{seen} areas");
    assert!(seen >= 20, "only {seen} areas were scrolled");
}

/// The first area of `l` that lies at `x` and can go down.
fn area_at(l: &Lab, x: f32) -> (Id, Vec2) {
    let areas = l.scroll_areas();
    let found = areas.iter().find(|(_, r, sideways)| !sideways && r.min.x <= x && r.max.x >= x);
    let (id, area, _) = found.expect("nothing scrolls there");
    (*id, area.center())
}

#[test]
fn a_touchpad_and_the_middle_button_move_every_area_without_a_jump() {
    let mut seen = [0; 2];
    for (page, right, steps) in places() {
        let mut l = lab(page, right);
        steps.iter().for_each(|s| l.step(s).unwrap());
        l.wait(500);
        for (id, area, sideways) in l.scroll_areas() {
            if sideways {
                continue;
            }
            let what = format!("{page} {steps:?} {area:?}");
            let at = area.center();
            l.frame(&[Event::PointerMoved(at)]);
            l.frame(&[]);
            let Some((start, _)) = l.scrolled(id) else { continue };
            l.frame(&[Event::ScrollPrecise(vec2(0., -12.))]);
            let by = l.scrolled(id).unwrap().0.y - start.y;
            // The finger moves it, not a spring.
            if by != 0. {
                assert!((by - 12.).abs() < 0.5 || l.scrolled(id).unwrap().1.y - start.y < 12., "{what}: {by}");
                seen[0] += 1;
            }
            l.frame(&[Event::MiddleDown]);
            l.frame(&[Event::MiddleUp]);
            l.frame(&[Event::PointerMoved(at + vec2(0., 60.))]);
            let mut before = l.scrolled(id).map_or(0., |s| s.0.y);
            let mut steps = Vec::new();
            for _ in 0..12 {
                l.frame(&[]);
                let now = l.scrolled(id).map_or(before, |s| s.0.y);
                steps.push(now - before);
                before = now;
            }
            l.step(&Step::Key("Escape".into())).unwrap();
            let longest = steps.iter().copied().fold(0., f32::max);
            assert!(longest < 12., "{what} jumps: {steps:?}");
            seen[1] += usize::from(longest > 0.);
            if !steps.iter().any(|s| *s > 0.) {
                break;
            }
        }
    }
    println!("{seen:?} areas");
    assert!(seen[0] >= 12 && seen[1] >= 8, "{seen:?}");
}

#[test]
fn page_keys_and_the_scrollbar_glide_like_the_wheel() {
    let key = |l: &mut Lab, id: Id, key: Key| {
        let start = l.scrolled(id).unwrap().0.y;
        l.frame(&[Event::Key(key)]);
        let mut way = vec![l.scrolled(id).unwrap().0.y - start];
        for _ in 0..40 {
            l.frame(&[]);
            way.push(l.scrolled(id).unwrap().0.y - start);
        }
        let to = way[way.len() - 1];
        assert!(to.abs() > 100., "{key:?} moves by {to}");
        let longest = way.windows(2).map(|w| (w[1] - w[0]).abs()).fold(way[0].abs(), f32::max);
        assert!(longest < to.abs() * 0.4, "{key:?} jumps: {way:?}");
    };
    for (page, x) in [("/", 700.), ("/playlist/public", 700.), ("/", 100.)] {
        let mut l = lab(page, None);
        l.wait(300);
        let (id, at) = area_at(&l, x);
        l.frame(&[Event::PointerMoved(at)]);
        l.frame(&[]);
        for which in [Key::PageDown, Key::PageUp, Key::End, Key::Home] {
            key(&mut l, id, which);
        }
    }
}

#[test]
fn a_press_stops_the_list_so_that_the_click_hits_the_row() {
    let mut l = lab("/", None);
    l.wait(300);
    let (id, at) = area_at(&l, 100.);
    l.frame(&[Event::PointerMoved(at)]);
    l.frame(&[]);
    l.frame(&[Event::Scroll(vec2(0., -1000.))]);
    l.step(&Step::Frames(3)).unwrap();
    l.frame(&[Event::PointerDown]);
    let held = l.scrolled(id).unwrap().0;
    l.step(&Step::Frames(4)).unwrap();
    l.frame(&[Event::PointerUp]);
    assert_eq!(l.scrolled(id).unwrap().0, held, "the list went on under the press");
    l.frame(&[]);
    assert_ne!(l.app().page().route.path(), "/", "the click was lost");
}
