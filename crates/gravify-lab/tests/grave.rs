//! Grave in the theme "gravify", and that the theme "Original" knows nothing of him.
use gravify_lab::{fake, Lab, Setup, Step, Strip, Target};
use gravify_model::Uri;
use gravify_state::theme::{Intent, PlayShape};
use gravify_state::{Action, Change, Event, Failure, RightPanel, Route, Setting};
use gravify_ui::rust_glass::paint::Painted;
use std::sync::Arc;

fn lab(theme: &str, page: &str) -> Lab {
    let mut l = Lab::new(&Setup { page: page.into(), ..Default::default() }).unwrap();
    l.theme(theme).unwrap();
    l
}

fn name(s: &str) -> Target {
    Target::Name(s.into())
}

fn area(l: &Lab, mark: &str) -> [f32; 4] {
    l.outcome().elements.iter().find(|e| e.name == mark).map(|e| e.rect).unwrap_or_else(|| panic!("no {mark}"))
}

/// How often this icon was drawn, and the width of the first.
fn icons(l: &Lab, icon: &str) -> (usize, f32) {
    let mut all = l.painted().iter().filter(|m| matches!(m.what, Painted::Icon(n) if n == icon) && m.alpha > 0.);
    let first = all.next().map_or(0., |m| m.rect.width());
    (all.count() + usize::from(first > 0.), first)
}

/// The pixels of an element.
fn seen(l: &mut Lab, mark: &str) -> Vec<u8> {
    let area = area(l, mark);
    pixels(l, area)
}

fn pixels(l: &mut Lab, [x, y, w, h]: [f32; 4]) -> Vec<u8> {
    let all = l.pixels();
    let row = |y: usize| &all[(y * 1440 + x as usize) * 4..][..w as usize * 4];
    (y as usize..(y + h) as usize).flat_map(row).copied().collect()
}

fn plays(l: &mut Lab, on: bool) {
    let mut report = fake::playing();
    report.is_playing = on;
    l.event(Event::Player(Box::new(report)));
    l.wait(700);
}

/// Goes back from the end of the window to the button of the player.
fn focus_play(l: &mut Lab) {
    l.step(&Step::Click(Target::At(2., 300.))).unwrap();
    for _ in 0..40 {
        l.step(&Step::Key("shift+Tab".into())).unwrap();
        l.wait(50);
        if icons(l, "Focus").0 == 1 {
            return;
        }
    }
    panic!("the button does not show the focus");
}

/// A song of the list on screen plays.
fn plays_from(l: &mut Lab, list: &str, row: usize) {
    let uri = Uri::playlist(list);
    let item = l.app().store.playlists.view(&uri).ready().unwrap().rows.get(row).unwrap().clone();
    let mut report = fake::playing();
    let playing = Arc::make_mut(report.playing.as_mut().unwrap());
    (playing.uid, playing.item) = (item.uid.clone(), item.content.clone());
    report.context.as_mut().unwrap().uri = uri;
    report.is_playing = true;
    l.event(Event::Player(Box::new(report)));
    l.wait(600);
}

#[test]
fn the_play_button_is_his_head_and_keeps_its_place_and_size() {
    let mut l = lab("gravify", "/");
    let place = area(&l, "control-button-playpause");
    assert!(icons(&l, "Grave").0 > 0);
    l.act(Action::Set(Setting::Theme(Intent::Edit)));
    let mut draft = l.app().look.draft.clone().unwrap();
    draft.style.play_shape = PlayShape::Circle;
    l.act(Action::Set(Setting::Theme(Intent::Draft(draft))));
    l.wait(1000);
    assert_eq!((icons(&l, "Grave").0, area(&l, "control-button-playpause")), (0, place));
    l.theme("original").unwrap();
    assert_eq!(icons(&l, "Grave").0, 0);
}

/// On a cover and in a row the sign to play has no button around it. He comes there too.
#[test]
fn every_sign_to_play_has_his_head() {
    let signs = |l: &Lab| ["Play", "Pause", "RowPlay", "RowPause"].iter().map(|n| icons(l, n).0).sum::<usize>();
    for (page, right, over) in [
        ("/playlist/x", None, "tracklist-row"),
        ("/artist/x", None, "tracklist-row"),
        ("/search/moon", None, "mouse-only-link#2"),
        ("/", None, "library-item#1"),
        ("/", None, "card-image"),
        ("/playlist/x", Some(RightPanel::Queue), "queue-row"),
        ("/playlist/x", Some(RightPanel::FriendActivity), "buddy-play"),
        ("/recents", None, "entity-image#12"),
    ] {
        for theme in ["gravify", "original"] {
            let mut l = Lab::new(&Setup { page: page.into(), right, ..Default::default() }).unwrap();
            l.theme(theme).unwrap();
            l.wait(600);
            let before = signs(&l);
            l.step(&Step::Hover(name(over))).unwrap();
            l.wait(600);
            let (now, heads) = (signs(&l), icons(&l, "Grave").0);
            assert!(now > before, "{theme} {page}: nothing to play at {over}");
            assert_eq!(heads, if theme == "original" { 0 } else { now }, "{theme} {page} {over}");
        }
    }
}

/// A button that plays something else looks the same beside a song that plays as in silence. It once had a closed eye beside
/// the triangle, like the button that pauses the song under the pointer.
#[test]
fn a_sign_to_play_does_not_change_with_what_plays() {
    let mut l = lab("gravify", "/playlist/x");
    let mut look = |on| {
        plays(&mut l, on);
        l.step(&Step::Hover(name("library-item#2"))).unwrap();
        l.wait(700);
        let row = l.outcome().elements.into_iter().filter(|e| e.name == "library-item").nth(2).unwrap().rect;
        (icons(&l, "Play").0, pixels(&mut l, row))
    };
    let (silent, playing) = (look(false), look(true));
    assert!(silent.0 > playing.0 && playing.0 > 0, "the player shows pause");
    assert!(silent.1 == playing.1);
}

/// Along the edge of the miniplayer there is no room for the thick line and the handle.
#[test]
fn nothing_of_the_line_is_cut_at_the_edge_of_the_miniplayer() {
    let (width, height) = (350, 430);
    for theme in ["gravify/Night", "gravify/Fog"] {
        let setup = Setup { page: "/miniplayer".into(), width, height, showcase: true, ..Default::default() };
        let mut l = Lab::new(&setup).unwrap();
        l.theme(theme).unwrap();
        l.shape();
        l.wait(600);
        let marks = |l: &Lab, mark: &str| l.outcome().elements.iter().filter(|e| e.name == mark).count();
        assert_eq!(marks(&l, "progress-bar-knob"), 0, "{theme}");
        let [_, y, _, h] = area(&l, "miniplayer-edge-progress");
        assert_eq!((y, h), (height as f32 - 2., 2.), "{theme}");
        let pixels = l.pixels();
        for y in height - 10..height - 3 {
            let row = &pixels[(y * width * 4) as usize..][..(width * 4) as usize];
            // The light behind it differs by a step from pixel to pixel.
            let same = |c: &[u8]| c.iter().zip(row).all(|(a, b)| a.abs_diff(*b) <= 3);
            assert!(row.chunks(4).all(same), "{theme}: the line is thicker than its place at {y}");
        }

        l.step(&Step::Hover(Target::At(150., 200.))).unwrap();
        l.wait(600);
        let [x, y, w, h] = area(&l, "progress-bar-knob");
        let [left, top, wide, high] = area(&l, "document-pip-player-controls");
        assert!(x >= left && x + w <= left + wide && y >= top && y + h <= top + high, "{theme}: the handle is cut");
        assert_eq!(icons(&l, "Grave").0, 1, "{theme}");
    }
}

#[test]
fn he_winks_while_the_pointer_rests_on_pause_and_then_nothing_moves() {
    let mut l = lab("gravify", "/themes");
    plays(&mut l, true);
    let eyes = |l: &mut Lab| seen(l, "control-button-playpause");
    let open = eyes(&mut l);
    l.step(&Step::Hover(name("control-button-playpause"))).unwrap();
    l.wait(60);
    let half = eyes(&mut l);
    l.wait(400);
    let closed = eyes(&mut l);
    assert!(open != half && half != closed && open != closed);
    l.wait(200);
    assert!(closed == eyes(&mut l), "the eye stays closed while the pointer rests");
    l.step(&Step::Hover(Target::At(700., 70.))).unwrap();
    l.wait(600);
    assert!(open == eyes(&mut l));
}

#[test]
fn the_keyboard_focus_goes_around_his_head() {
    let mut l = lab("gravify", "/themes");
    plays(&mut l, true);
    assert_eq!(icons(&l, "Focus").0, 0);
    focus_play(&mut l);
}

#[test]
fn he_nods_beside_what_plays_wherever_he_can_be_seen() {
    let mut l = lab("gravify", "/playlist/x");
    plays(&mut l, false);
    assert_eq!(icons(&l, "Nodding").0, 0, "nothing plays");
    plays_from(&mut l, "x", 0);
    assert!(icons(&l, "Nodding").0 > 0);
    let next = l.next_frame().expect("he goes on");
    assert!(next > 0., "between two steps nothing is drawn");
    // Beside the window that somebody works in too, but not behind it.
    l.step(&Step::Focus(false)).unwrap();
    l.wait(100);
    assert!(icons(&l, "Nodding").0 > 0 && icons(&l, "Standing still").0 == 0);
    l.step(&Step::Covered(true)).unwrap();
    l.wait(100);
    assert_eq!(icons(&l, "Nodding").0, 0);
    assert!(icons(&l, "Standing still").0 > 0);
    l.step(&Step::Covered(false)).unwrap();
    assert!(icons(&l, "Nodding").0 > 0);
    l.step(&Step::Focus(true)).unwrap();
    l.reduce_motion(true);
    l.wait(100);
    assert_eq!(icons(&l, "Nodding").0, 0);
    l.reduce_motion(false);

    // Paused, he stays where he is, with his eyes shut. The bars of Original are gone then.
    let mut report = fake::playing();
    report.playing = l.app().player.playing.clone();
    report.context.as_mut().unwrap().uri = Uri::playlist("x");
    l.event(Event::Player(Box::new(report)));
    l.wait(1300);
    assert!(icons(&l, "Dozing").0 > 0 && icons(&l, "Nodding").0 == 0);
    l.theme("original").unwrap();
    assert_eq!(icons(&l, "Dozing").0 + icons(&l, "Standing still").0, 0);
    assert!(l.find(&name("equalizer-still")).is_err());
}

#[test]
fn the_menu_button_has_the_logo_and_ends_before_the_arrows() {
    let mut l = lab("original", "/");
    let arrows = |l: &Lab| (area(l, "top-bar-back-button"), area(l, "top-bar-forward-button"));
    let (before, places) = (area(&l, "application-menu-button"), arrows(&l));
    l.theme("gravify").unwrap();
    let logo = area(&l, "application-menu-button");
    assert_eq!((logo[2], logo[3]), (66., 40.));
    assert!(logo[2] >= before[2] && logo[3] >= before[3], "the area for clicks is no smaller");
    let now = arrows(&l);
    assert!(logo[0] + logo[2] <= now.0[0]);
    assert_eq!((now.0[0] - places.0[0], now.1[0] - places.1[0]), (6., 6.));
    l.step(&Step::Click(name("application-menu-button"))).unwrap();
    l.wait(300);
    assert!(l.find(&name("shell-menu")).is_ok(), "it opens the menu");
}

/// The logo, three dots and the arrow back, as they are on the screen.
#[test]
fn the_dots_do_not_stick_to_the_logo() {
    for (scale, theme) in [1., 1.25, 1.5].into_iter().flat_map(|s| [(s, "gravify/Night"), (s, "gravify/Fog")]) {
        let (width, height) = ((800. * scale) as u32, (600. * scale) as u32);
        let mut l = Lab::new(&Setup { page: "/".into(), width, height, scale, ..Default::default() }).unwrap();
        l.theme(theme).unwrap();
        l.wait(300);
        let all = l.pixels();
        let at = |x: usize, y: usize| &all[(y * width as usize + x) * 4..][..3];
        let rows = (22. * scale) as usize..(42. * scale) as usize;
        let ground = at(2, rows.start).to_vec();
        let inked = |x: usize| rows.clone().any(|y| at(x, y).iter().zip(&ground).any(|(a, b)| a.abs_diff(*b) > 24));
        let edges: Vec<f32> =
            (1..(100. * scale) as usize).filter(|x| inked(*x) != inked(x - 1)).map(|x| x as f32 / scale).collect();
        let [_, logo, first, _, _, _, _, last, arrow, ..] = edges[..] else { panic!("{edges:?}") };
        assert!((first - logo - 8.).abs() <= 1., "{theme} {scale}: {} from the logo to the dots", first - logo);
        assert!(arrow - last >= 14., "{theme} {scale}: {} from the dots to the arrow", arrow - last);
    }
}

#[test]
fn only_this_theme_marks_the_open_page_with_a_line() {
    let mut l = lab("gravify", "/");
    let first = l.outcome().elements.iter().find(|e| e.name == "library-item").map(|e| e.rect).unwrap();
    assert!(l.find(&name("library-open")).is_err());
    l.step(&Step::Click(name("library-item"))).unwrap();
    l.wait(800);
    let line = area(&l, "library-open");
    assert_eq!((line[2], line[3]), (3., 26.));
    assert!(((line[1] + 13.) - (first[1] + first[3] / 2.)).abs() <= 1.);
    l.theme("original").unwrap();
    assert!(l.find(&name("library-open")).is_err());
}

#[test]
fn what_is_missing_has_a_face_of_its_own_in_every_theme() {
    for theme in ["original", "gravify", "gravify/Fog"] {
        for (failure, face) in
            [(Failure::NotFound, "Looking aside"), (Failure::Offline, "Lost"), (Failure::Other, "Hurt")]
        {
            let mut l = lab(theme, "/");
            l.hold_answers(true);
            let query = gravify_state::Query::Album(Uri::album("gone"), 0);
            l.act(Action::Go(Route::Album("gone".into()).into()));
            l.wait(100);
            l.event(Event::Answer(query, Err(failure)));
            l.wait(300);
            let (count, _) = icons(&l, face);
            assert_eq!(count, 1, "{theme}: {face}");
            let now = seen(&mut l, "grave");
            l.wait(200);
            assert!(now == seen(&mut l, "grave"), "{theme}: {face} stands still");
        }
    }
}

#[test]
fn the_eyes_come_late_and_blink_at_once() {
    let mut l = lab("original", "/");
    l.hold_answers(true);
    l.act(Action::Go(Route::Recents.into()));
    l.frame(&[]);
    l.wait(150);
    assert_eq!(icons(&l, "Loading").0, 0, "what arrives soon needs no sign");
    l.wait(100);
    assert_eq!(icons(&l, "Loading").0, 2);
    let now = seen(&mut l, "loadingIcon");
    l.wait(100);
    assert!(now != seen(&mut l, "loadingIcon"), "nobody takes them for the bars of pause");
    l.reduce_motion(true);
    l.wait(50);
    let now = seen(&mut l, "loadingIcon");
    l.wait(100);
    assert!(icons(&l, "Loading").0 == 2 && now == seen(&mut l, "loadingIcon"));
}

/// Whether an element changes from one frame to the next.
fn moving(l: &mut Lab, mark: &str) -> bool {
    let now = seen(l, mark);
    l.frame(&[]);
    now != seen(l, mark)
}

#[test]
fn a_press_changes_the_state_at_once_and_only_the_picture_takes_its_time() {
    let button = "control-button-playpause";
    let mut l = lab("gravify", "/themes");
    plays(&mut l, true);
    for playing in [false, true] {
        l.step(&Step::Click(name(button))).unwrap();
        assert_eq!(l.app().player.is_playing.get(), playing);
        assert!(moving(&mut l, button));
        // In the middle of it, too.
        l.wait(80);
        l.step(&Step::Click(name(button))).unwrap();
        assert_eq!(l.app().player.is_playing.get(), !playing);
        l.wait(80);
        l.step(&Step::Click(name(button))).unwrap();
        l.wait(900);
        assert!(!moving(&mut l, button));
        assert_eq!(icons(&l, "Pause").0 > 0, playing);
    }
}

#[test]
fn he_smiles_when_the_song_is_saved_and_only_then() {
    let button = "control-button-playpause";
    let mut l = lab("gravify", "/themes");
    plays(&mut l, true);
    let uri = l.app().player.playing.as_ref().unwrap().item.uri().clone();
    let save = |to| Change::Save { uris: [uri.clone()].into(), to };
    l.act(Action::Do(save(false)));
    l.wait(1200);
    let rest = seen(&mut l, button);
    l.step(&Step::Click(name("player-add-button"))).unwrap();
    l.wait(300);
    assert!(l.app().store.is_curated(&uri));
    assert!(rest != seen(&mut l, button), "he smiles");
    l.wait(1000);
    l.step(&Step::Hover(Target::At(700., 70.))).unwrap();
    l.wait(600);
    assert!(rest == seen(&mut l, button));
    // Also from a menu.
    l.act(Action::Do(save(false)));
    l.open_menu(gravify_ui::menus::Subject::one(&uri, "", None));
    l.wait(200);
    l.step(&Step::Click(name("menu-item: Add to Liked Songs"))).unwrap();
    l.wait(300);
    assert!(l.app().store.is_curated(&uri) && rest != seen(&mut l, button));
    l.wait(1000);
    // Away again, and back without a press.
    for to in [false, true] {
        l.act(Action::Do(save(to)));
        l.wait(300);
        assert_eq!(l.app().store.is_curated(&uri), to);
        assert!(rest == seen(&mut l, button), "{to}");
    }
}

/// Only the row that is seen moves, and a row that comes into view later is already as it should be.
#[test]
fn he_moves_in_the_row_that_was_pressed() {
    let mut l = lab("gravify", "/playlist/x");
    plays_from(&mut l, "x", 0);
    l.step(&Step::Hover(name("tracklist-row"))).unwrap();
    l.wait(600);
    assert!(!moving(&mut l, "row-play-button"), "he was there before");
    l.step(&Step::Click(name("row-play-button"))).unwrap();
    assert!(moving(&mut l, "row-play-button"));
    l.wait(900);
    assert!(!moving(&mut l, "row-play-button"));
    l.step(&Step::Hover(Target::At(700., 20.))).unwrap();
    l.wait(600);
    assert!(icons(&l, "Dozing").0 > 0 && icons(&l, "Nodding").0 == 0);
}

#[test]
fn he_falls_asleep_beside_a_song_that_is_paused() {
    let mut l = lab("gravify", "/playlist/x");
    plays_from(&mut l, "x", 0);
    let mut report = fake::playing();
    report.playing = l.app().player.playing.clone();
    report.context.as_mut().unwrap().uri = Uri::playlist("x");
    l.receive(Event::Player(Box::new(report.clone())));
    l.wait(600);
    assert!(icons(&l, "Falling asleep").0 > 0 && icons(&l, "Dozing").0 == 0);
    l.wait(800);
    assert!(icons(&l, "Dozing").0 > 0 && icons(&l, "Falling asleep").0 == 0);
    report.is_playing = true;
    l.receive(Event::Player(Box::new(report)));
    l.wait(200);
    assert!(icons(&l, "Nodding").0 > 0 && icons(&l, "Dozing").0 + icons(&l, "Falling asleep").0 == 0);
}

#[test]
fn the_window_rests_after_he_moved() {
    for large in [false, true] {
        let mut l = lab("gravify", "/playlist/x");
        plays_from(&mut l, "x", 0);
        if large {
            l.cinema();
        }
        l.wait(1500);
        l.step(&Step::Click(name("control-button-playpause"))).unwrap();
        let mut report = fake::playing();
        report.playing = l.app().player.playing.clone();
        report.context.as_mut().unwrap().uri = Uri::playlist("x");
        report.is_playing = false;
        l.receive(Event::Player(Box::new(report)));
        let all = l.live(8.);
        println!("large {large}: {} frames after pause, the last at {:?} s", all.len(), all.last());
        assert!(all.len() > 10 && *all.last().unwrap() < 1.6, "{all:?}");
        assert!(l.next_frame().is_none_or(|s| s > 1.), "{:?}", l.next_frame());
    }
}

/// The bars of pause stay on the button, as nobody pressed it.
#[test]
fn a_click_on_the_dancer_pleases_only_him() {
    let looks = |clicked: bool| {
        let mut l = lab("gravify/Night", "/themes");
        plays(&mut l, true);
        l.step(&Step::Hover(name("dancer"))).unwrap();
        if clicked {
            l.step(&Step::Click(name("dancer"))).unwrap();
        } else {
            l.step(&Step::Hover(name("dancer"))).unwrap();
        }
        l.wait(300);
        (seen(&mut l, "dancer"), seen(&mut l, "control-button-playpause"))
    };
    let (clicked, left_alone) = (looks(true), looks(false));
    assert!(clicked.0 != left_alone.0, "he smiles");
    assert!(clicked.1 == left_alone.1, "the button has nothing to do with it");
}

/// The large one stands behind the song. Beside the button of the player, which has his shape too, two of him are one
/// too many.
#[test]
fn the_dancer_stands_beside_the_song_and_covers_nothing() {
    let over = |a: [f32; 4], b: [f32; 4]| {
        a[0] < b[0] + b[2] - 0.5 && b[0] < a[0] + a[2] - 0.5 && a[1] < b[1] + b[3] - 0.5 && b[1] < a[1] + a[3] - 0.5
    };
    for (width, height, scale, name) in [
        (1600, 900, 1.25, "Hi"),
        (1280, 800, 1., "A song with a name that is far too long for the panel"),
        (1920, 1080, 1.5, "A song with a name that is far too long for the panel"),
        (1920, 1080, 1., "Hi"),
    ] {
        let setup = Setup { page: "/".into(), width, height, scale, showcase: true, ..Default::default() };
        let mut l = Lab::new(&setup).unwrap();
        l.theme("gravify/Night").unwrap();
        let mut report = fake::playing();
        let playing = std::sync::Arc::make_mut(report.playing.as_mut().unwrap());
        let gravify_model::PlaylistItemContent::Track(song) = &mut playing.item else { panic!() };
        song.name = name.into();
        l.event(Event::Player(Box::new(report)));
        l.wait(700);
        let all = l.outcome().elements;
        let him = area(&l, "dancer");
        let (buttons, song) = (area(&l, "player-controls"), area(&l, "now-playing-widget-v2"));
        assert!(him[0] >= song[0] && him[0] + him[2] <= buttons[0], "{width}: {him:?} {song:?} {buttons:?}");
        assert!(him[1] >= song[1] - 1. && him[1] + him[3] <= height as f32 / scale, "{width}: {him:?}");
        let save = area(&l, "player-add-button");
        for e in all.iter().filter(|e| {
            e.name.starts_with("control-button")
                || ["player-add-button", "hide-button", "cover-art-button"].contains(&&*e.name)
        }) {
            assert!(!over(him, e.rect), "{width} at {scale}: he covers {}", e.name);
        }
        assert!(save[0] + save[2] <= him[0] && save[0] >= song[0] + 100., "{width}: {save:?} {him:?}");
    }
}

/// A bar in one piece has the buttons in its middle. There he stays with the song too.
#[test]
fn the_dancer_is_beside_the_song_in_a_bar_of_one_piece() {
    use gravify_state::theme::Intent;
    let mut theme = gravify_state::theme::built_in().iter().find(|t| t.id == "gravify").unwrap().clone();
    theme.style.player = gravify_state::theme::PlayerBar::Rounded;
    let setup = Setup { page: "/".into(), width: 1920, height: 1080, ..Default::default() };
    let mut l = Lab::new(&setup).unwrap();
    l.theme("gravify/Night").unwrap();
    for intent in [Intent::Edit, Intent::Draft(Box::new(theme))] {
        l.act(gravify_state::Action::Set(gravify_state::Setting::Theme(intent)));
    }
    l.wait(700);
    plays(&mut l, true);
    let (him, save, buttons) = (area(&l, "dancer"), area(&l, "player-add-button"), area(&l, "player-controls"));
    assert!(him[0] >= save[0] + save[2] && him[0] + him[2] <= buttons[0], "{save:?} {him:?} {buttons:?}");
}

#[test]
fn an_ad_has_neither_a_dancer_nor_a_shape() {
    let mut l = lab("gravify/Night", "/");
    let asks = |l: &Lab| l.requests().iter().filter(|q| matches!(q, gravify_state::Query::Shape(_))).count();
    plays(&mut l, true);
    assert!(l.outcome().elements.iter().any(|e| e.name == "dancer"));
    let before = asks(&l);
    let mut report = fake::playing();
    let ad = std::sync::Arc::make_mut(report.playing.as_mut().unwrap());
    ad.kind = gravify_state::PlayingKind::Ad;
    let gravify_model::PlaylistItemContent::Track(song) = &mut ad.item else { panic!() };
    song.uri = Uri::track("sponsored");
    l.event(Event::Player(Box::new(report)));
    l.wait(700);
    assert!(!l.outcome().elements.iter().any(|e| e.name == "dancer"));
    assert!(!l.requests()[..].iter().any(|q| *q == gravify_state::Query::Shape(Uri::track("sponsored"))));
    assert!(asks(&l) >= before);
}

/// On pause and with "Reduce motion" he costs nothing. Behind other windows he only looks twice a second whether they are
/// still there.
#[test]
fn the_dancer_rests_when_nobody_wants_to_see_him_move() {
    for case in ["pause", "reduce", "away"] {
        let mut l = lab("gravify/Night", "/playlist/late-night");
        let mut count = |dancing: bool| {
            l.prefer(|s| s.dancing = dancing);
            plays(&mut l, true);
            l.loudness(Some(0.5));
            match case {
                "pause" => plays(&mut l, false),
                "reduce" => l.reduce_motion(true),
                _ => {
                    l.step(&Step::Focus(false)).unwrap();
                    l.step(&Step::Covered(true)).unwrap();
                }
            }
            l.wait(3000);
            l.live(10.).len()
        };
        let (with, without) = (count(true), count(false));
        // Without him the line of the song is longer, so that its end moves a little more often.
        let looks = if case == "away" { 20 } else { 0 };
        assert!(with <= without + looks && without <= with + 3, "{case}: {with} {without}");
    }
}

#[test]
fn a_blink_costs_its_own_frames_and_none_between() {
    let mut l = lab("gravify", "/");
    plays(&mut l, true);
    l.cinema();
    // The large one beside the song has a test of his own.
    l.prefer(|s| s.dancing = false);
    l.wait(1500);
    let all = l.live(31.);
    let near = |at: f64| all.iter().filter(|t| (at..at + 0.25).contains(*t)).count();
    let mut blinks = Vec::new();
    for &at in &all {
        if near(at) > 5 && blinks.last().is_none_or(|(last, _)| at > last + 1.) {
            blinks.push((at, near(at)));
        }
    }
    println!("{} frames in 31 s, blinks {blinks:?}", all.len());
    assert!((1..=2).contains(&blinks.len()) && blinks.iter().all(|b| b.1 <= 15), "{blinks:?}");
    let other = all.len() - blinks.iter().map(|b| b.1).sum::<usize>();
    assert!(other < 31 * 4, "{other} frames without a blink");
}

/// Everything he is seen in, with invented data, for people who want to look: `GRAVIFY_LAB_OUT` is the folder.
#[test]
#[ignore = "writes pictures"]
fn pictures() {
    let out = std::path::PathBuf::from(std::env::var_os("GRAVIFY_LAB_OUT").expect("GRAVIFY_LAB_OUT"));
    std::fs::create_dir_all(&out).unwrap();
    let sizes = [("large", 1440, 900, 1., "en"), ("small", 800, 600, 1., "tr"), ("large-150", 2160, 1350, 1.5, "tr")];
    let all: Vec<_> =
        ["original", "gravify/Night", "gravify/Fog"].iter().flat_map(|t| sizes.iter().map(move |s| (*t, *s))).collect();
    std::thread::scope(|threads| {
        for (theme, size) in all {
            let out = &out;
            threads.spawn(move || states(out, theme, size));
        }
    });
}

fn states(out: &std::path::Path, theme: &str, (size, width, height, scale, language): (&str, u32, u32, f32, &str)) {
    let of = |page: &str, playing| {
        let setup = Setup { page: page.into(), width, height, scale, playing, showcase: true, ..Default::default() };
        let mut l = Lab::new(&setup).unwrap();
        l.theme(theme).unwrap();
        l.act(Action::Set(Setting::Language(language.into())));
        l.wait(300);
        l
    };
    let save = |l: &mut Lab, state: &str| {
        let theme = theme.rsplit('/').next().unwrap().to_lowercase();
        std::fs::write(out.join(format!("{state}-{theme}-{size}.png")), l.png().unwrap()).unwrap();
    };
    let click = |l: &mut Lab, mark: &str| l.step(&Step::Click(name(mark))).unwrap_or_else(|e| panic!("{mark}: {e}"));

    let mut l = of("/", true);
    click(&mut l, "library-item#3");
    l.wait(800);
    l.step(&Step::Hover(name("control-button-playpause"))).unwrap();
    l.wait(400);
    save(&mut l, "open-and-wink");
    l.act(Action::Go(Route::Home.into()));
    l.wait(800);
    l.step(&Step::Hover(name("card"))).unwrap();
    l.wait(500);
    save(&mut l, "card");
    l.step(&Step::Hover(name("application-menu-button"))).unwrap();
    l.wait(400);
    save(&mut l, "menu");
    if theme != "original" {
        focus_play(&mut l);
        save(&mut l, "focus");
    }
    l.cinema();
    l.wait(1500);
    l.step(&Step::Hover(Target::At(width as f32 / scale / 2., height as f32 / scale - 120.))).unwrap();
    l.wait(500);
    save(&mut l, "full-screen");

    for (state, failure) in [("gone", Failure::NotFound), ("offline", Failure::Offline), ("error", Failure::Other)] {
        let mut l = of("/", false);
        l.hold_answers(true);
        if failure == Failure::Offline {
            l.event(Event::Online(false));
        }
        l.act(Action::Go(Route::Album("gone".into()).into()));
        l.wait(100);
        l.event(Event::Answer(gravify_state::Query::Album(Uri::album("gone"), 0), Err(failure)));
        l.wait(500);
        save(&mut l, state);
    }

    let mut l = of("/playlist/late-night", true);
    plays_from(&mut l, "late-night", 1);
    save(&mut l, "song-row");
    l.event(Event::Player(Box::new(gravify_state::player::Report {
        playing: l.app().player.playing.clone(),
        context: l.app().player.context.clone(),
        ..fake::playing()
    })));
    l.wait(400);
    save(&mut l, "song-row-paused");
    let mut l = of("/search/empty", false);
    l.wait(600);
    save(&mut l, "search-empty");
    let mut l = of("/", false);
    l.event(Event::Online(false));
    l.act(Action::Go(gravify_state::Location::parse("/search/nothing").unwrap()));
    l.wait(600);
    save(&mut l, "search-offline");

    let mut l = of("/collection/tracks", false);
    l.seed_empty_liked();
    l.wait(500);
    save(&mut l, "liked-empty");
    let mut l = of("/", false);
    l.hold_answers(true);
    l.act(Action::Go(Route::Recents.into()));
    l.wait(450);
    save(&mut l, "loading");

    let mut l = of("/", false);
    l.event(Event::SignedOut);
    l.wait(800);
    save(&mut l, "sign-in");
    click(&mut l, "login-button");
    l.wait(120);
    save(&mut l, "sign-in-waits");
}

/// His movements frame by frame, on real buttons of 32, 48 and 56 points: `GRAVIFY_LAB_OUT` is the folder.
#[test]
#[ignore = "writes pictures"]
fn moves() {
    let out = std::path::PathBuf::from(std::env::var_os("GRAVIFY_LAB_OUT").expect("GRAVIFY_LAB_OUT"));
    std::fs::create_dir_all(&out).unwrap();
    // The place of the button, what makes him move, and how many frames that takes.
    let states: &[(&str, &str, &str, &str, u32)] = &[
        ("32", "/miniplayer", "control-button-playpause", "press", 0),
        ("32", "/miniplayer", "control-button-playpause", "control-button-skip-forward", 34),
        ("32", "/miniplayer", "control-button-playpause", "add-button", 62),
        ("36", "/", "control-button-playpause", "press", 0),
        ("36", "/", "control-button-playpause", "control-button-skip-forward", 34),
        ("36", "/", "control-button-playpause", "control-button-skip-back", 34),
        ("36", "/", "control-button-playpause", "player-add-button", 62),
        ("36", "/", "control-button-playpause", "blink", 16),
        ("48", "/", "play-button", "press", 0),
        ("56", "/playlist/late-night", "play-button", "far", 0),
        ("small", "/playlist/late-night", "equalizer-moving", "far", 80),
    ];
    std::thread::scope(|threads| {
        for (theme, scale) in ["Night", "Fog"].into_iter().flat_map(|t| [1., 1.25, 1.5].map(|s| (t, s))) {
            let out = &out;
            threads.spawn(move || {
                for (size, page, mark, press, count) in states {
                    let small = *page == "/miniplayer";
                    let (width, height) = if small { (350., 430.) } else { (1440., 1200.) };
                    let (width, height) = ((width * scale) as u32, (height * scale) as u32);
                    let setup = Setup {
                        page: (*page).into(),
                        width,
                        height,
                        scale,
                        playing: true,
                        showcase: true,
                        ..Default::default()
                    };
                    let mut l = Lab::new(&setup).unwrap();
                    l.theme(&format!("gravify/{theme}")).unwrap();
                    if *page == "/playlist/late-night" {
                        plays_from(&mut l, "late-night", 1);
                    }
                    if small {
                        l.step(&Step::Hover(Target::At(150., 200.))).unwrap();
                    }
                    l.wait(600);
                    let [x, y, w, h] = area(&l, mark);
                    let room = w * 0.25;
                    let crop = [x - room, y - room, w + 2. * room, h + 2. * room].map(|v| (v * scale) as u32);
                    let film = |l: &mut Lab, name: &str, count: u32| {
                        let every = if count > 45 { 2 } else { 1 };
                        let strip =
                            Strip { crop: Some(crop), count: count / every, every, columns: count / every, shrink: 1 };
                        let name = format!("{name}-{size}-{}-{}.png", theme.to_lowercase(), scale * 100.);
                        std::fs::write(out.join(name), l.strip(&strip).unwrap()).unwrap();
                    };
                    if *press == "blink" {
                        let open = icons(&l, "Pause").0;
                        while icons(&l, "Pause").0 == open {
                            l.frame(&[]);
                        }
                    }
                    let step = match *press {
                        "blink" => Step::Frames(0),
                        "press" => Step::Tap(name(mark)),
                        "far" => Step::Tap(name("control-button-playpause")),
                        other => Step::Tap(name(other)),
                    };
                    if press.ends_with("add-button") {
                        let playing = l.app().player.playing.as_ref().unwrap().item.uri().clone();
                        l.act(Action::Do(Change::Save { uris: [playing].into(), to: false }));
                        l.wait(1000);
                    }
                    if *count > 0 && *press != "far" {
                        l.step(&step).unwrap();
                        film(&mut l, press, *count);
                        continue;
                    }
                    l.step(&step).unwrap();
                    film(&mut l, "pause", (*count).max(24));
                    l.wait(if *count > 0 { 100 } else { 600 });
                    l.step(&step).unwrap();
                    film(&mut l, "play", (*count).max(42));
                }
            });
        }
    });
}

/// Pictures of a nod for somebody to look at, from `GRAVE_PICTURES`: where they go.
#[test]
#[ignore = "writes pictures"]
fn a_nod_to_look_at() {
    let folder = std::path::PathBuf::from(std::env::var("GRAVE_PICTURES").unwrap());
    for (theme, scale) in [("gravify/Night", 1.), ("gravify/Fog", 1.), ("gravify/Night", 2.)] {
        let (width, height) = ((1440. * scale) as u32, (900. * scale) as u32);
        let setup = Setup { page: "/playlist/x".into(), width, height, scale, ..Default::default() };
        let mut l = Lab::new(&setup).unwrap();
        l.theme(theme).unwrap();
        plays_from(&mut l, "x", 0);
        // A nod in every second frame, then the lowest moment of eight in a row, then a swing.
        for (name, nods, count, frames) in
            [("nod", Some(90.), 24, 2), ("low", Some(90.), 8, 40), ("sway", None, 16, 24)]
        {
            l.beat(nods);
            for _ in 0..if name == "nod" { 260 } else { 240 } {
                l.frame(&[]);
            }
            for i in 0..count {
                let to = folder.join(format!("{}-{scale}-{name}-{i:02}.png", theme.replace('/', "-")));
                std::fs::write(to, l.png().unwrap()).unwrap();
                for _ in 0..frames {
                    l.frame(&[]);
                }
            }
        }
        println!(
            "{theme} {scale}: {:?} {:?}",
            area(&l, "dancer"),
            l.painted()
                .iter()
                .filter(|m| matches!(m.what, Painted::Icon("Nodding")))
                .map(|m| m.rect)
                .collect::<Vec<_>>()
        );
    }
}
