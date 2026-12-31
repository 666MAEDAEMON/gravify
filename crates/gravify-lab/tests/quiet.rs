//! How often a window asks for a frame while a song plays.
use gravify_lab::{fake, Lab, Setup, Step, Target};
use gravify_model::Uri;
use gravify_state::{Action, Event, Location};
use gravify_ui::rust_glass::paint::Painted;

/// A window in which a song plays, some seconds after it began.
fn playing(page: &str, focus: bool, loudness: Option<f32>) -> Lab {
    playing_from("late-night", page, focus, loudness)
}

fn playing_from(list: &str, page: &str, focus: bool, loudness: Option<f32>) -> Lab {
    let mini = page.starts_with("/miniplayer");
    let (width, height) = if mini { (350, 430) } else { (1440, 900) };
    let mut l = Lab::new(&Setup { page: page.into(), width, height, ..Default::default() }).unwrap();
    l.theme("gravify").unwrap();
    let mut report = fake::playing();
    report.is_playing = true;
    report.context.as_mut().unwrap().uri = Uri::playlist(list);
    l.event(Event::Player(Box::new(report)));
    // He has a test of his own.
    l.prefer(|s| s.dancing = false);
    l.loudness(loudness);
    if !focus {
        l.step(&Step::Focus(false)).unwrap();
    }
    l.wait(3000);
    l
}

/// How many of these frames came right after two others, as in a movement.
fn moving(frames: &[f64]) -> usize {
    frames.windows(3).filter(|w| w[2] - w[0] < 0.04).count()
}

fn go(l: &mut Lab, page: &str) {
    l.act(Action::Go(Location::parse(page).unwrap()));
}

fn nods(l: &Lab) -> bool {
    l.painted().iter().any(|m| matches!(m.what, Painted::Icon("Nodding")))
}

#[test]
fn the_light_behind_the_lyrics_asks_only_for_what_can_be_seen() {
    for fullscreen in [false, true] {
        for focus in [true, false] {
            let mut l = playing("/", focus, Some(0.5));
            if fullscreen {
                l.step(&Step::Click(Target::Name("fullscreen-mode-button".into()))).unwrap();
            } else {
                l.cinema();
            }
            l.wait(3000);
            assert!(!nods(&l), "there is no head that nods");
            let frames = l.live(20.).len();
            println!("full screen {fullscreen}, focus {focus}: {frames} frames in 20 s");
            // The light 10 times a second, also on a second monitor. With the focus there is a blink or two.
            assert!((160..=250).contains(&frames), "{frames}");
        }
    }
}

#[test]
fn nobody_sees_the_steps_of_the_light() {
    let mut l = playing("/lyrics", true, Some(1.));
    let room = l.outcome().elements.iter().find(|e| e.name == "lyrics-room").unwrap().rect;
    // Along the right edge, where no words are.
    let (right, top, bottom) = ((room[0] + room[2]) as usize, room[1] as usize + 80, (room[1] + room[3]) as usize - 20);
    let mut last = Vec::new();
    let mut most = 0;
    for beat in [1., 0., 1., 0.4, 0.9, 0.] {
        for _ in 0..12 {
            l.loudness(Some(beat));
            // The light is not told how loud it was in between.
            l.live(0.12);
            let all = l.pixels();
            let now: Vec<u8> = (top..bottom).flat_map(|y| all[(y * 1440 + right - 60) * 4..][..160].to_vec()).collect();
            most = last.iter().zip(&now).map(|(a, b): (&u8, &u8)| a.abs_diff(*b)).max().unwrap_or(0).max(most);
            last = now;
        }
    }
    println!("the largest change of a color in one step: {most} of 255");
    assert!((1..=4).contains(&most), "{most}");
}

#[test]
fn a_window_in_the_background_follows_the_song_once_a_second() {
    for page in ["/", "/playlist/late-night", "/themes"] {
        let mut l = playing(page, false, None);
        let before = l.pixels();
        let frames = l.live(20.);
        // Grave blinks on the button once at most in that time.
        assert!((19..=33).contains(&frames.len()), "{page}: {}", frames.len());
        assert!(before != l.pixels(), "the time goes on");
    }
}

#[test]
fn lyrics_in_the_background_are_as_smooth_as_with_the_focus() {
    // From a list that is not in the library, so that no head nods beside them.
    let lyrics = |focus, loudness| playing_from("elsewhere", "/lyrics", focus, loudness).live(20.);
    let [with, without] = [true, false].map(|focus| lyrics(focus, None));
    println!("{} frames with the focus, {} without", with.len(), without.len());
    // With the focus he blinks once or twice, and the handle moves in between.
    assert!(moving(&without) > 100 && moving(&without) + 40 >= moving(&with), "{} {}", moving(&without), moving(&with));
    // The light behind them goes on between the lines, at its own pace.
    let lit = lyrics(false, Some(0.5));
    assert!(lit.len() > without.len() && lit.len() < without.len() + 200, "{} {}", lit.len(), without.len());
    assert!(lit.windows(2).all(|w| w[1] - w[0] < 0.13), "it never stops");
}

/// He draws while he is on his way and rests before the next nod. Without a beat he swings, slowly enough for fewer.
#[test]
fn the_dancer_asks_for_no_more_than_he_needs() {
    let frames = |dancing: bool, focus: bool, covered: bool, nods: Option<f64>| {
        // From a list that is not in the library, so that only he moves.
        let mut l = playing_from("elsewhere", "/playlist/x", focus, None);
        l.prefer(|s| s.dancing = dancing);
        l.beat(nods);
        l.step(&Step::Covered(covered)).unwrap();
        l.wait(1000);
        let all = l.live(20.);
        // The time and a blink have frames of their own.
        let most = all.iter().map(|from| all.iter().filter(|t| (*from..from + 1.).contains(*t)).count()).max();
        assert!(focus || most < Some(40), "about 30 times a second at most without the focus: {most:?}");
        all.len()
    };
    let still = frames(false, true, false, Some(90.));
    let (beside, behind) = (frames(true, false, false, Some(90.)), frames(true, false, true, Some(90.)));
    let [slow, usual, fast, none] = [Some(60.), Some(90.), Some(110.), None].map(|n| frames(true, true, false, n));
    println!("in 20 s {slow}, {usual}, {fast} frames with 60, 90, 110 nods a minute, {none} without a beat");
    println!("{still} while he does not dance, {beside} without the focus, {behind} behind other windows");
    assert!(
        slow < usual && usual < fast && (550..=800).contains(&fast) && still < 250,
        "{slow} {usual} {fast} {still}"
    );
    assert!(none < slow, "{none}");
    assert!(beside > 250 && beside < usual, "{beside}");
    assert!((19..=62).contains(&behind), "{behind}");
}

/// The beat takes seconds to be found, so it is looked for as long as he may nod when somebody looks.
#[test]
fn the_beat_is_looked_for_unless_nobody_would_nod() {
    let asks = |change: &dyn Fn(&mut Lab)| {
        let mut l = playing_from("elsewhere", "/playlist/x", true, None);
        l.prefer(|s| s.dancing = true);
        l.beat(Some(90.));
        l.wait(200);
        assert!(l.asks_for_the_beat());
        change(&mut l);
        l.wait(1500);
        l.asks_for_the_beat()
    };
    assert!(asks(&|_| {}));
    assert!(!asks(&|l| l.reduce_motion(true)));
    assert!(asks(&|l| l.prefer(|s| s.dancing = false)), "the small ones nod too");
    assert!(asks(&|l| l.step(&Step::Focus(false)).unwrap()));
    assert!(asks(&|l| l.step(&Step::Covered(true)).unwrap()));
    assert!(asks(&|l| go(l, "/lyrics")), "nobody nods there");
    assert!(asks(&|l| {
        let mut report = fake::playing();
        report.is_playing = false;
        l.event(Event::Player(Box::new(report)));
    }));
    // The small one in a list nods as well.
    let mut l = playing("/playlist/x", true, None);
    assert!(!nods(&l) && l.asks_for_the_beat());
    let uri = Uri::playlist("x");
    let row = l.app().store.playlists.view(&uri).ready().unwrap().rows.get(0).unwrap().clone();
    let mut report = fake::playing();
    let song = std::sync::Arc::make_mut(report.playing.as_mut().unwrap());
    (song.uid, song.item) = (row.uid.clone(), row.content.clone());
    report.context.as_mut().unwrap().uri = uri;
    report.is_playing = true;
    l.event(Event::Player(Box::new(report)));
    l.wait(600);
    assert!(nods(&l) && l.asks_for_the_beat());
    l.theme("original").unwrap();
    l.wait(200);
    assert!(!nods(&l) && !l.asks_for_the_beat(), "bars know no beat");
}

/// The whole way from the sound to the frames that the window draws. The drums rest for a while, and other windows, pages
/// and menus come and go. Without a beat he swings, in about 6 frames a second.
#[test]
fn he_dances_on_whatever_happens() {
    const RATE: usize = 44_100;
    let kick = |t: f64| ((t * 55. * std::f64::consts::TAU).sin() * (-t * 18.).exp()) as f32;
    // 100 kicks in a minute, then a rest of 20 seconds, and the same a third of a beat later.
    let sound: Vec<f32> = (0..RATE * 150)
        .map(|n| n as f64 / RATE as f64)
        .map(|t| {
            if t < 60. {
                kick(t % 0.6)
            } else if t < 80. {
                0.
            } else {
                kick((t + 0.2) % 0.6)
            }
        })
        .collect();
    let mut l = playing_from("elsewhere", "/playlist/x", true, None);
    l.prefer(|s| s.dancing = true);
    l.listen(sound);
    l.act(Action::Seek(0));
    let dances = |l: &mut Lab, what: &str| {
        let frames = l.live(2.1).len();
        println!("{what}: {frames} frames in 2.1 s");
        assert!(frames > 26, "{what}: {frames}");
    };
    l.live(6.);
    dances(&mut l, "at first");
    l.step(&Step::Focus(false)).unwrap();
    l.live(8.);
    dances(&mut l, "without the focus");
    l.step(&Step::Covered(true)).unwrap();
    assert!(l.live(10.).len() < 40);
    l.step(&Step::Covered(false)).unwrap();
    dances(&mut l, "in front again");
    l.step(&Step::Focus(true)).unwrap();
    dances(&mut l, "with the focus again");
    go(&mut l, "/lyrics");
    l.live(4.);
    go(&mut l, "/playlist/x");
    dances(&mut l, "from another page");
    let pause = |l: &mut Lab, on: bool| {
        let mut report = fake::playing();
        report.playing = l.app().player.playing.clone();
        (report.is_playing, report.position_ms) = (on, 40_000);
        report.context.as_mut().unwrap().uri = Uri::playlist("elsewhere");
        l.event(Event::Player(Box::new(report)));
    };
    pause(&mut l, false);
    l.live(4.);
    pause(&mut l, true);
    l.live(0.4);
    dances(&mut l, "after a pause");
    l.step(&Step::Focus(false)).unwrap();
    l.act(Action::Seek(50_000));
    // Until two bars after the drums are back.
    let mut place = 50.;
    while place < 84.8 {
        place += l.live(1.).last().copied().unwrap_or(1.);
    }
    dances(&mut l, "after a part without drums");
}

#[test]
fn in_the_miniplayer_he_moves_only_when_something_happens() {
    let button = || Target::Name("control-button-playpause".into());
    let mut l = playing("/miniplayer", true, None);
    // Its buttons are there only while the pointer is.
    l.step(&Step::Hover(Target::At(175., 200.))).unwrap();
    l.wait(1500);
    let frames = l.live(60.);
    println!("miniplayer: {} frames in 60 s", frames.len());
    assert_eq!(moving(&frames), 0, "he does not blink");
    // The pointer on him: one eye is shut at once, for no more frames than on the button beside him.
    let mut on = |target: Target| {
        l.step(&Step::Hover(Target::At(175., 200.))).unwrap();
        l.wait(1500);
        let at = l.find(&target).unwrap();
        l.frame(&[gravify_ui::rust_glass::input::Event::PointerMoved(at)]);
        moving(&l.live(2.))
    };
    let (his, other) = (on(button()), on(Target::Name("control-button-skip-forward".into())));
    assert_eq!(his, other);
    // A press still moves him.
    l.step(&Step::Click(button())).unwrap();
    assert!(moving(&l.live(0.5)) > 15);
}
