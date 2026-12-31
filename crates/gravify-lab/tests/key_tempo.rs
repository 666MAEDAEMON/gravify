//! Headless UI walks for the built-in "Key & tempo" extension.

use gravify_lab::{Lab, Setup, Step, Target};
use gravify_model::key_tempo::KeyTempoSetting;
use gravify_state::{BuiltIn, Device, Effect, Event};
use gravify_ui::rust_glass::paint::{Mark, Painted};

fn mark(name: &str) -> Target {
    Target::Name(name.into())
}

fn click(l: &mut Lab, name: &str) {
    l.step(&Step::Click(mark(name))).unwrap_or_else(|e| panic!("click {name}: {e}"));
}

#[test]
fn builtin_extension_toggle_popup_controls_scope_and_remote_notice() {
    let mut l = Lab::new(&Setup { page: "/extensions".into(), width: 1440, height: 900, ..Setup::default() }).unwrap();

    // Off by default: listed on Extensions page ("Come with gravify"), nothing in the player bar.
    assert!(!l.app().has(BuiltIn::KeyTempo));
    assert!(l.find(&mark("built-in:key-tempo")).is_ok());
    assert!(l.find(&mark("key-tempo-button")).is_err());

    // Turn on the built-in extension from the Extensions page switch.
    click(&mut l, "built-in:key-tempo");
    l.wait(200);
    assert!(l.app().has(BuiltIn::KeyTempo));
    assert!(l.find(&mark("key-tempo-button")).is_ok(), "quiet pair must appear in player bar");

    // Open the pop-up from the player bar.
    click(&mut l, "key-tempo-button");
    l.wait(200);
    assert!(l.find(&mark("key-tempo-popup")).is_ok());
    assert!(l.find(&mark("key-tempo-camelot")).is_ok());
    assert!(l.find(&mark("key-tempo-remote-notice")).is_err());

    let uri = l.app().player.playing.as_ref().unwrap().item.uri().clone();

    // Step semitone up +2 and fine tune +5 cents.
    click(&mut l, "key-tempo-semi-inc");
    click(&mut l, "key-tempo-semi-inc");
    click(&mut l, "key-tempo-cents-inc");
    l.wait(50);
    let s = l.app().effective_key_tempo(&uri);
    assert_eq!((s.semitones, s.cents), (2, 5));
    assert!(l.effects().contains(&Effect::SaveKeyTempo));

    // Click a piano key (root 0 = C) -> shifts to shortest semitone interval from song's base key.
    click(&mut l, "key-tempo-piano-0");
    l.wait(50);
    let audio_for_key = l.app().store.audio.get(&uri).unwrap().clone();
    let base_key = gravify_model::key_tempo::PitchKey::from_musical(audio_for_key.key.as_ref().unwrap()).unwrap();
    let want_semi = gravify_model::key_tempo::shortest_shift(base_key.root, 0);
    assert_eq!(l.app().effective_key_tempo(&uri).semitones, want_semi);

    // Click BPM field to type an exact BPM and press Enter.
    click(&mut l, "key-tempo-bpm-field");
    l.wait(50);
    l.step(&Step::Key("Ctrl+a".into())).unwrap();
    l.step(&Step::Type("140".into())).unwrap();
    l.step(&Step::Key("Enter".into())).unwrap();
    l.wait(50);
    let expected_140 = KeyTempoSetting::tempo_for_bpm(audio_for_key.bpm.unwrap(), 140.0);
    assert!((l.app().effective_key_tempo(&uri).tempo - expected_140).abs() < 0.01);

    // Drag BPM field horizontally to the right -> increases tempo smoothly.
    let before_drag = l.app().effective_key_tempo(&uri).tempo;
    let bpm_pos = l.find(&mark("key-tempo-bpm-field")).unwrap();
    l.step(&Step::Drag(Target::At(bpm_pos.x, bpm_pos.y), Target::At(bpm_pos.x + 30.0, bpm_pos.y))).unwrap();
    l.wait(50);
    assert!(l.app().effective_key_tempo(&uri).tempo > before_drag, "horizontal drag must increase BPM");

    // Step BPM up and toggle Vinyl.
    click(&mut l, "key-tempo-bpm-inc");
    click(&mut l, "key-tempo-vinyl");
    l.wait(50);
    let s = l.app().effective_key_tempo(&uri);
    assert!(s.tempo > 1.0 && s.vinyl);

    // Switch scope to "All songs" -> promotes current setting to global default.
    click(&mut l, "key-tempo-scope-all");
    l.wait(50);
    assert_eq!(l.app().key_tempo.all, s);
    assert!(!l.app().key_tempo.has_override(uri.as_str()));

    // Tap tempo twice at ~0.5 s interval (~120 BPM; each click step advances ~100 ms in frames).
    click(&mut l, "key-tempo-tap");
    l.wait(400);
    click(&mut l, "key-tempo-tap");
    l.wait(50);
    let audio = l.app().store.audio.get(&uri).unwrap();
    let expected_tempo = KeyTempoSetting::tempo_for_bpm(audio.bpm.unwrap(), 120.0);
    assert!(
        (l.app().key_tempo.all.tempo - expected_tempo).abs() < 0.05,
        "tap tempo got {} vs expected ~{expected_tempo}",
        l.app().key_tempo.all.tempo
    );

    // Reset clears adjustments.
    click(&mut l, "key-tempo-reset");
    l.wait(50);
    assert_eq!(l.app().effective_key_tempo(&uri), KeyTempoSetting::NEUTRAL);

    // Remote device active: pop-up explains it works on this computer only and blocks edits.
    l.event(Event::Devices(
        [
            Device { id: "local".into(), name: "This PC".into(), local: true, active: false, ..Default::default() },
            Device { id: "phone".into(), name: "Phone".into(), local: false, active: true, ..Default::default() },
        ]
        .into(),
    ));
    l.wait(50);
    assert!(l.find(&mark("key-tempo-remote-notice")).is_ok());
    click(&mut l, "key-tempo-semi-inc");
    l.wait(50);
    assert_eq!(l.app().effective_key_tempo(&uri).semitones, 0);

    // Turn the extension off: bar pill and pop-up disappear completely.
    l.event(Event::Devices(
        [Device { id: "local".into(), name: "This PC".into(), local: true, active: true, ..Default::default() }].into(),
    ));
    l.step(&Step::Key("Escape".into())).unwrap();
    l.wait(100);
    click(&mut l, "built-in:key-tempo");
    l.wait(100);
    assert!(!l.app().has(BuiltIn::KeyTempo));
    assert!(l.find(&mark("key-tempo-button")).is_err());
    assert!(l.find(&mark("key-tempo-popup")).is_err());
}

#[test]
fn cinema_big_player_and_narrow_window_show_key_tempo_pill_and_popup() {
    let mut l = Lab::new(&Setup { page: "/".into(), width: 1440, height: 900, ..Setup::default() }).unwrap();
    l.built_in("key-tempo", true).unwrap();
    l.wait(100);
    l.cinema_lyrics();
    l.wait(150);
    assert!(l.find(&mark("cinema-key-tempo-button")).is_ok());
    click(&mut l, "cinema-key-tempo-button");
    l.wait(200);
    assert!(l.find(&mark("key-tempo-popup")).is_ok());

    // Narrow 800x600 viewport keeps the bar button and pop-up on screen even after shifting to a
    // wider readout (e.g. "F♯m · 111") without crowding the volume slider or trailing controls.
    let mut narrow =
        Lab::new(&Setup { page: "/extensions".into(), width: 800, height: 600, ..Setup::default() }).unwrap();
    click(&mut narrow, "built-in:key-tempo");
    narrow.wait(150);
    assert!(narrow.find(&mark("key-tempo-button")).is_ok(), "button fits in 800x600 bar");
    click(&mut narrow, "key-tempo-button");
    narrow.wait(150);
    assert!(narrow.find(&mark("key-tempo-popup")).is_ok(), "pop-up fits in 800x600");
    click(&mut narrow, "key-tempo-semi-inc");
    click(&mut narrow, "key-tempo-semi-inc");
    click(&mut narrow, "key-tempo-bpm-inc");
    narrow.wait(100);
    assert!(narrow.find(&mark("key-tempo-button")).is_ok(), "button must not vanish when shifted at 800x600");
}

fn open(width: u32, height: u32) -> Lab {
    let mut l = Lab::new(&Setup { width, height, ..Setup::default() }).unwrap();
    l.built_in("key-tempo", true).unwrap();
    l.wait(100);
    click(&mut l, "key-tempo-button");
    l
}

fn area(l: &Lab, name: &str) -> Option<[f32; 4]> {
    l.outcome().elements.into_iter().find(|e| e.name == name).map(|e| e.rect)
}

fn key(l: &mut Lab, name: &str) {
    l.step(&Step::Key(name.into())).unwrap();
    l.wait(50);
}

fn now(l: &Lab) -> KeyTempoSetting {
    let uri = l.app().player.playing.as_ref().unwrap().item.uri().clone();
    l.app().effective_key_tempo(&uri)
}

/// It rises when it opens, every time, and stands still at once when motion is not wanted.
#[test]
fn the_pop_up_comes_in_each_time_it_opens() {
    let mut l = Lab::new(&Setup::default()).unwrap();
    l.built_in("key-tempo", true).unwrap();
    l.wait(100);
    for reduced in [false, false, true] {
        l.reduce_motion(reduced);
        l.step(&Step::Tap(mark("key-tempo-button"))).unwrap();
        let places = l.places("key-tempo-popup", 20);
        let tops: Vec<f32> = places.iter().flatten().map(|r| r[1]).collect();
        let way = tops[0] - tops[tops.len() - 1];
        assert!(if reduced { way == 0. } else { way > 2. }, "it moved by {way}: {tops:?}");
        assert!(tops.windows(2).all(|w| w[1] <= w[0]), "{tops:?}");
        l.wait(300);
        assert!(!l.moving(), "it rests");
        key(&mut l, "Escape");
        assert!(l.find(&mark("key-tempo-popup")).is_err());
    }
}

#[test]
fn the_keyboard_reaches_everything_in_the_pop_up() {
    let mut l = open(1440, 900);
    l.wait(300);
    // The readout has the focus after the click, and its pop-up comes next.
    key(&mut l, "Tab");
    key(&mut l, "Enter");
    let first = now(&l);
    assert!(first.semitones != 0 || first.cents != 0 || first.tempo != 1., "Tab leads into the pop-up: {first:?}");
    // One key further is one semitone up.
    key(&mut l, "Tab");
    key(&mut l, "Enter");
    assert_eq!(now(&l).semitones, first.semitones + 1);
    // Nothing takes the arrows but the rail.
    let mut on_the_rail = false;
    for _ in 0..30 {
        let before = now(&l).tempo;
        key(&mut l, "Right");
        if now(&l).tempo > before {
            on_the_rail = true;
            break;
        }
        key(&mut l, "Tab");
    }
    assert!(on_the_rail, "the rail is not reached");
    key(&mut l, "End");
    assert_eq!(now(&l).tempo, 2.);
    key(&mut l, "Home");
    assert_eq!(now(&l).tempo, 0.5);
    let bpm = |l: &Lab| {
        let uri = l.app().player.playing.as_ref().unwrap().item.uri().clone();
        now(l).shifted_bpm(l.app().store.audio.get(&uri).unwrap().bpm.unwrap())
    };
    let before = bpm(&l);
    key(&mut l, "Up");
    assert_eq!(bpm(&l), before + 1);
    key(&mut l, "Escape");
    assert!(l.find(&mark("key-tempo-popup")).is_err());
    // The focus is on the readout again.
    key(&mut l, "Enter");
    assert!(l.find(&mark("key-tempo-popup")).is_ok());
}

#[test]
fn escape_ends_typing_first() {
    let mut l = open(1440, 900);
    click(&mut l, "key-tempo-bpm-field");
    l.wait(50);
    key(&mut l, "ctrl+a");
    l.step(&Step::Type("199".into())).unwrap();
    key(&mut l, "Escape");
    assert!(l.find(&mark("key-tempo-popup")).is_ok(), "only the field is left");
    assert_eq!(now(&l), KeyTempoSetting::NEUTRAL);
    key(&mut l, "Escape");
    assert!(l.find(&mark("key-tempo-popup")).is_err());
}

#[test]
fn it_fits_into_a_small_window() {
    for (width, height, piano) in [(1440, 900, true), (800, 600, true), (800, 400, false)] {
        let mut l = open(width, height);
        l.wait(300);
        let r = area(&l, "key-tempo-popup").unwrap();
        assert!(r[0] >= 0. && r[1] >= 0., "{width}x{height}: {r:?}");
        assert!(r[0] + r[2] <= width as f32 && r[1] + r[3] <= height as f32, "{width}x{height}: {r:?}");
        assert_eq!(area(&l, "key-tempo-piano-0").is_some(), piano, "{width}x{height}");
        click(&mut l, "key-tempo-semi-inc");
        l.wait(50);
        assert_eq!(now(&l).semitones, 1, "{width}x{height}");
        let last = area(&l, "key-tempo-scope-all").unwrap();
        assert!(last[1] + last[3] <= r[1] + r[3], "{width}x{height}: {last:?} in {r:?}");
    }
}

/// Haze keeps its bar away from the edges, which leaves less room than the others at the same size.
#[test]
fn every_theme_shows_the_readout_at_800() {
    for theme in ["original", "paper", "haze"] {
        let mut l = Lab::new(&Setup { width: 800, height: 600, ..Setup::default() }).unwrap();
        l.theme(theme).unwrap();
        l.built_in("key-tempo", true).unwrap();
        l.wait(100);
        let r = area(&l, "key-tempo-button").unwrap_or_else(|| panic!("{theme}: no readout"));
        let rail = area(&l, "volume-slider").unwrap();
        assert!(r[0] + r[2] <= rail[0] && rail[2] >= 20., "{theme}: {r:?} {rail:?}");
    }
}

#[test]
fn the_menu_of_the_song_opens_it_where_the_bar_has_no_room_for_the_readout() {
    let mut l = open(1440, 900);
    l.wait(300);
    l.step(&Step::Resize(700, 500)).unwrap();
    l.wait(100);
    assert!(l.find(&mark("key-tempo-button")).is_err());
    assert!(area(&l, "key-tempo-popup").is_some(), "an open one stays");
    l.step(&Step::Key("Escape".into())).unwrap();
    assert!(area(&l, "key-tempo-popup").is_none());

    l.step(&Step::RightClick(mark("cover-art-button"))).unwrap();
    click(&mut l, "menu-item: Key & tempo");
    l.wait(300);
    let [x, y, w, h] = area(&l, "key-tempo-popup").expect("the menu opens it");
    let bar = area(&l, "now-playing-bar").unwrap();
    assert!(x >= 0. && y >= 0. && x + w <= 700. && y + h <= bar[1], "{:?} {bar:?}", [x, y, w, h]);
    click(&mut l, "key-tempo-semi-inc");
    l.wait(50);
    assert_eq!(now(&l).semitones, 1);
    l.step(&Step::Key("Escape".into())).unwrap();
    assert!(area(&l, "key-tempo-popup").is_none());

    // Nor does it cover the bar in the narrowest window that has the button.
    let mut small = open(800, 600);
    small.wait(300);
    let ([_, y, _, h], bar) = (area(&small, "key-tempo-popup").unwrap(), area(&small, "now-playing-bar").unwrap());
    assert!(y + h <= bar[1], "{y} {h} {bar:?}");

    // Without the extension the menu says nothing of it.
    l.built_in("key-tempo", false).unwrap();
    l.step(&Step::RightClick(mark("cover-art-button"))).unwrap();
    assert!(l.find(&mark("menu-item: Add to queue")).is_ok() && l.find(&mark("menu-item: Key & tempo")).is_err());
}

#[test]
fn the_fine_tuning_says_that_shift_moves_it_by_one_cent() {
    let mut l = open(1440, 900);
    l.wait(300);
    l.step(&Step::Hover(mark("key-tempo-cents-inc"))).unwrap();
    l.wait(1000);
    let says = |m: &Mark| matches!(&m.what, Painted::Text(words) if words.contains("with Shift by 1"));
    assert!(l.painted().iter().any(says));
    l.step(&Step::ModifiedClick("shift".into(), mark("key-tempo-cents-inc"))).unwrap();
    l.wait(50);
    assert_eq!(now(&l).cents, 1);
}

#[test]
fn all_songs_can_be_put_back_without_losing_one() {
    let mut l = open(1440, 900);
    l.wait(300);
    let other = KeyTempoSetting { semitones: 4, ..Default::default() };
    let uri = gravify_model::Uri::track("another");
    l.act(gravify_state::Action::KeyTempo(gravify_state::key_tempo::Intent::SetSong {
        uri: uri.clone(),
        setting: other,
    }));
    click(&mut l, "key-tempo-scope-all");
    for _ in 0..5 {
        click(&mut l, "key-tempo-semi-inc");
    }
    l.wait(50);
    assert_eq!((now(&l).semitones, l.app().key_tempo.all.semitones), (5, 5));
    click(&mut l, "key-tempo-reset");
    l.wait(50);
    assert_eq!(now(&l), KeyTempoSetting::NEUTRAL);
    assert_eq!(l.app().key_tempo.of(uri.as_str()), other, "it passed four semitones on its way");
    // A song that was put back to normal follows the others again when it is told to.
    click(&mut l, "key-tempo-semi-inc");
    click(&mut l, "key-tempo-scope-song");
    click(&mut l, "key-tempo-reset");
    l.wait(50);
    assert_eq!(now(&l), KeyTempoSetting::NEUTRAL);
    click(&mut l, "key-tempo-scope-all");
    l.wait(50);
    assert_eq!((now(&l).semitones, l.app().key_tempo.all.semitones), (1, 1), "what is shown is what is heard");
}
