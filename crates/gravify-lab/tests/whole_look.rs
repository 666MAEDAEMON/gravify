//! Grave, the line and the light in one window: what neither of them shows alone.
use gravify_lab::{fake, Lab, Setup, Step, Target};
use gravify_model::Uri;
use gravify_state::theme::built_in;
use gravify_state::Event;

const SIZE: (u32, u32) = (1440, 900);

fn lab(theme: &str, page: &str) -> Lab {
    let setup = Setup { page: page.into(), width: SIZE.0, height: SIZE.1, showcase: true, ..Default::default() };
    let mut l = Lab::new(&setup).unwrap();
    l.theme(theme).unwrap();
    l.wait(1000);
    l
}

fn name(s: &str) -> Target {
    Target::Name(s.into())
}

fn at(pixels: &[u8], x: u32, y: u32) -> [u8; 3] {
    let from = ((y * SIZE.0 + x) * 4) as usize;
    pixels[from..from + 3].try_into().unwrap()
}

fn step(pixels: &[u8], a: (u32, u32), b: (u32, u32)) -> u8 {
    let (a, b) = (at(pixels, a.0, a.1), at(pixels, b.0, b.1));
    a.iter().zip(b).map(|(a, b)| a.abs_diff(b)).max().unwrap()
}

fn in_full_screen(l: &mut Lab) {
    l.step(&Step::Click(name("fullscreen-mode-button"))).unwrap();
    l.wait(1500);
    l.step(&Step::Hover(Target::At(720., 300.))).unwrap();
    l.wait(1000);
}

/// The places where the ground of the song ended before: beside it, above it, and between it and the player.
fn seams(l: &mut Lab) -> Vec<u8> {
    let pixels = l.pixels();
    let mut all = Vec::new();
    for y in [200, 450, 700, 800] {
        all.push(step(&pixels, (4, y), (16, y)));
        all.push(step(&pixels, (1436, y), (1408, y)));
    }
    for x in [300, 720, 1300] {
        all.push(step(&pixels, (x, 804), (x, 813)));
        all.push(step(&pixels, (x, 8), (x, 11)));
        all.push(step(&pixels, (x, 893), (x, 898)));
    }
    all
}

#[test]
fn in_full_screen_the_song_reaches_every_edge_of_the_window() {
    let gravify = built_in().iter().find(|t| t.id == "gravify").unwrap();
    std::thread::scope(|threads| {
        for scheme in &gravify.schemes {
            threads.spawn(|| {
                let theme = format!("gravify/{}", scheme.name);
                let mut l = lab(&theme, "/");
                in_full_screen(&mut l);
                let all = seams(&mut l);
                assert!(all.iter().all(|by| *by <= 4), "{theme}: {all:?}");
                l.step(&Step::Click(name("cinema-lyrics"))).unwrap();
                l.wait(1500);
                let all = seams(&mut l);
                assert!(all.iter().all(|by| *by <= 4), "{theme}, lyrics: {all:?}");
                l.classic_lyrics();
                l.wait(1000);
                let all = seams(&mut l);
                assert!(all.iter().all(|by| *by <= 4), "{theme}, classic lyrics: {all:?}");
            });
        }
    });
}

#[test]
fn the_original_keeps_the_gap_around_the_large_view() {
    let mut l = lab("original", "/");
    in_full_screen(&mut l);
    let pixels = l.pixels();
    for edge in [(3, 450), (1437, 450), (720, 3), (720, 816)] {
        assert_eq!(at(&pixels, edge.0, edge.1), [0; 3], "{edge:?}");
    }
}

#[test]
fn over_the_song_in_full_screen_everything_can_still_be_pressed() {
    for theme in ["gravify/Fog", "original"] {
        let mut l = lab(theme, "/");
        in_full_screen(&mut l);
        l.step(&Step::Click(name("control-button-queue"))).unwrap();
        l.wait(800);
        assert!(l.find(&name("right-sidebar")).is_ok(), "{theme}");
        let before = l.pixels();
        assert!(at(&before, 1380, 80).iter().all(|c| *c < 64), "{theme}: a light sheet beside the song");
        l.step(&Step::Hover(name("queue-row"))).unwrap();
        l.wait(400);
        assert!(before != l.pixels(), "{theme}: the queue is under the song");
        l.step(&Step::Click(name("fullscreen-mode-button"))).unwrap();
        l.wait(1000);
        assert!(l.find(&name("main-view")).is_ok(), "{theme}");
    }
}

#[test]
fn a_window_that_nobody_uses_draws_nothing_for_the_look() {
    let playing = |on: bool| {
        let mut l = lab("gravify/Night", "/playlist/late-night");
        l.shape();
        let mut report = fake::playing();
        report.playing = l.app().player.playing.clone();
        report.context.as_mut().unwrap().uri = Uri::playlist("late-night");
        report.is_playing = on;
        l.event(Event::Player(Box::new(report)));
        l.step(&Step::Hover(Target::At(720., 4.))).unwrap();
        l
    };
    let mut l = playing(false);
    l.wait(3000);
    assert!(!l.moving() && l.next_frame().is_none_or(|s| s > 1.), "paused: {:?}", l.next_frame());

    // In the background only the time and the handle go on, a few times a second.
    let elsewhere = |l: &mut Lab| {
        let still = l.pixels();
        l.wait(700);
        let (now, bar) = (l.pixels(), 780..890);
        let other = still.chunks(4).zip(now.chunks(4)).enumerate().filter(|(_, (a, b))| a != b);
        other.filter(|(i, _)| !bar.contains(&(*i as u32 / SIZE.0))).count()
    };
    let mut l = playing(true);
    assert!(elsewhere(&mut l) > 0, "Grave does not nod with the focus");
    l.step(&Step::Focus(false)).unwrap();
    l.wait(3000);
    let first = l.next_frame().expect("the song goes on");
    println!("the next frame of a window without the focus: {first} s");
    assert!(!l.moving() && first > 0.1, "{first}");
    assert_eq!(elsewhere(&mut l), 0, "something moves outside of the player");
}

#[test]
fn above_the_light_nothing_changes_with_the_song() {
    let mut l = lab("gravify/Night", "/");
    let before = l.pixels();
    l.event(Event::Player(Default::default()));
    l.wait(350);
    let now = l.pixels();
    let row = |p: &[u8], y: u32| (0..8).map(|x| at(p, x, y)).collect::<Vec<_>>();
    assert_eq!(row(&before, 300), row(&now, 300));
    assert_ne!(row(&before, 880), row(&now, 880));
}

#[test]
fn a_switch_that_cannot_be_used_still_shows_its_side() {
    for theme in ["gravify/Night", "gravify/Fog"] {
        let mut l = lab(theme, "/preferences");
        l.step(&Step::Hover(Target::At(720., 500.))).unwrap();
        l.step(&Step::Wheel(6.)).unwrap();
        l.wait(900);
        let slot = |e: &gravify_lab::Element| e.name.starts_with("disabled:");
        let [x, y, w, h] = l.outcome().elements.into_iter().find(slot).unwrap().rect;
        let (right, middle) = ((x + w) as u32, (y + h / 2.) as u32);
        let pixels = l.pixels();
        let by = step(&pixels, (right - 12, middle), (right - 30, middle));
        assert!(by >= 16, "{theme}: {by}");
    }
}
