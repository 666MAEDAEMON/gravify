use gravify_lab::{Lab, Setup, Step, Target};
use gravify_state::{Change, Command, Effect};
use gravify_ui::WindowRequest;

fn mini(suffix: &str, w: u32, h: u32) -> Lab {
    Lab::new(&Setup { page: format!("/miniplayer{suffix}"), width: w, height: h, ..Setup::default() }).unwrap()
}
fn named(name: &str) -> Target {
    Target::Name(name.into())
}
fn has(lab: &Lab, name: &str) -> bool {
    lab.find(&named(name)).is_ok()
}
fn bounds(lab: &Lab, name: &str) -> [f32; 4] {
    lab.outcome().elements.into_iter().find(|e| e.name == name).unwrap_or_else(|| panic!("missing {name}")).rect
}
fn click(lab: &mut Lab, name: &str) {
    lab.step(&Step::Click(named(name))).unwrap();
}
fn hover(lab: &mut Lab) {
    lab.step(&Step::Hover(Target::At(100.0, 60.0))).unwrap();
    lab.wait(180);
}

#[test]
fn wn13_miniplayer_hover_play_settings_escape_and_close() {
    let mut lab = mini("", 300, 300);
    assert_eq!(bounds(&lab, "document-pip-cover-art"), [32.0, 0.0, 236.0, 236.0]);
    assert_eq!(bounds(&lab, "miniplayer-edge-progress")[3], 2.0);
    assert!(!has(&lab, "control-button-playpause"));
    hover(&mut lab);
    click(&mut lab, "control-button-playpause");
    click(&mut lab, "control-button-skip-forward");
    click(&mut lab, "add-button");
    assert!(lab.effects().contains(&Effect::Player(Command::Resume)));
    assert!(lab.effects().contains(&Effect::Player(Command::Next)));
    assert!(lab.effects().iter().any(|e| matches!(e, Effect::Change(Change::Save { .. }))));
    click(&mut lab, "miniplayer-settings-button");
    assert!(has(&lab, "miniplayer-settings"));
    lab.step(&Step::Key("Escape".into())).unwrap();
    assert!(!has(&lab, "miniplayer-settings"));
    click(&mut lab, "miniplayer-close");
    assert!(lab.window_requests().iter().any(|e| matches!(e, WindowRequest::Miniplayer(false))));
}

#[test]
fn a_song_of_an_own_playlist_has_the_check_mark() {
    use gravify_state::{Answer, Event, Query};
    let mut lab = mini("", 300, 300);
    let uri = lab.app().player.playing.as_ref().unwrap().item.uri().clone();
    lab.event(Event::Answer(Query::Saved([uri.clone()].into()), Ok(Answer::Saved(vec![(uri.clone(), false)]))));
    hover(&mut lab);
    let before = lab.png().unwrap();
    lab.wait(100);
    assert!(before == lab.png().unwrap(), "the picture changes by itself");
    let songs = [gravify_state::store::mark(&uri)].into_iter().collect();
    lab.event(Event::Answer(Query::Placed, Ok(Answer::Placed(std::sync::Arc::new(songs)))));
    lab.wait(100);
    assert!(before != lab.png().unwrap(), "no check mark");
}

#[test]
fn settings_keys_queue_and_lyrics() {
    let mut lab = mini("", 300, 520);
    lab.step(&Step::Key("?".into())).unwrap();
    assert!(has(&lab, "miniplayer-settings"));
    click(&mut lab, "miniplayer-background");
    click(&mut lab, "miniplayer-show-queue");
    click(&mut lab, "miniplayer-done");
    assert!(has(&lab, "miniplayer-queue-item"));
    lab.step(&Step::Key("shift+/".into())).unwrap();
    assert!(has(&lab, "miniplayer-settings"));
    lab.step(&Step::Key("Escape".into())).unwrap();
    assert!(!has(&lab, "miniplayer-settings"));
    hover(&mut lab);
    click(&mut lab, "miniplayer-lyrics");
    lab.wait(250);
    assert!(has(&lab, "lyrics-page"));
    assert!(has(&lab, "lyrics-line"));
}

#[test]
fn a_middle_click_scrolls_the_queue_and_the_settings() {
    let mut lab = mini("/queue", 300, 520);
    let mut queue = lab.app().player.queue.clone();
    let row = queue.upcoming[0].clone();
    let copy = |i| gravify_state::QueueRow { uid: format!("copy-{i}").as_str().into(), ..row.clone() };
    queue.upcoming = (0..40).map(copy).collect();
    lab.event(gravify_state::Event::Queue(queue));
    lab.wait(100);
    let first = |lab: &Lab| bounds(lab, "miniplayer-queue-item");
    let [x, y, w, h] = first(&lab);
    let at = |dy: f32| Target::At(x + w * 0.5, y + h * 0.5 + dy);
    lab.step(&Step::MiddleClick(at(0.))).unwrap();
    assert!(has(&lab, "autoscroll-origin"));
    lab.step(&Step::Hover(at(80.))).unwrap();
    lab.wait(300);
    assert_ne!(first(&lab), [x, y, w, h]);
    lab.step(&Step::Key("Escape".into())).unwrap();
    assert!(!has(&lab, "autoscroll-origin"));

    let mut lab = mini("", 300, 160);
    lab.step(&Step::Key("?".into())).unwrap();
    lab.step(&Step::MiddleClick(Target::At(150., 100.))).unwrap();
    assert!(has(&lab, "miniplayer-settings") && has(&lab, "autoscroll-origin"));
}

#[test]
fn direction_changes_scrubbing_but_not_volume() {
    for suffix in ["", "/rtl"] {
        let mut lab = mini(suffix, 300, 300);
        hover(&mut lab);
        let [x, y, w, h] = bounds(&lab, "playback-progressbar");
        lab.step(&Step::Drag(Target::At(x + w * 0.5, y + h * 0.5), Target::At(x + w * 0.25, y + h * 0.5))).unwrap();
        let expected = lab.app().player.duration_ms as f64 * if suffix.is_empty() { 0.25 } else { 0.75 };
        let mut seeks =
            lab.effects()
                .iter()
                .filter_map(|e| if let Effect::Player(Command::SeekTo(ms)) = e { Some(*ms) } else { None });
        assert!((seeks.next().unwrap() as f64 - expected).abs() <= 1.0);
        assert_eq!(seeks.next(), None);
        click(&mut lab, "volume-slider");
        assert_eq!(lab.app().player.volume.get(), Some(0.5));
        click(&mut lab, "volume-bar-toggle-mute-button");
        assert_eq!(lab.app().player.volume.get(), Some(0.0));
    }
}

#[test]
fn size_boundaries_and_media_states() {
    for (height, strip, always, queue) in [
        (132, true, true, false),
        (133, false, true, false),
        (170, false, true, false),
        (171, false, false, false),
        (498, false, false, false),
        (499, false, false, true),
    ] {
        let lab = mini("/queue", 425, height);
        assert_eq!(has(&lab, "miniplayer-divider"), strip);
        assert_eq!(has(&lab, "document-pip-player-controls"), always);
        assert_eq!(has(&lab, "miniplayer-queue"), queue);
    }
    let mut video = mini("/video", 425, 300);
    assert!(has(&video, "video-player-document-pip"));
    assert!(!has(&video, "document-pip-cover-art"));
    hover(&mut video);
    click(&mut video, "control-button-seek-forward");
    assert!(video.effects().contains(&Effect::Player(Command::SeekTo(87000))));
    assert!(has(&mini("/remote", 300, 300), "desktop-connect-bar"));
    assert!(has(&mini("/empty", 300, 300), "document-pip-cover-art-placeholder"));
    let mut ad = mini("/ad", 300, 300);
    hover(&mut ad);
    assert!(has(&ad, "miniplayer-ad"));
    assert!(!has(&ad, "add-button") && !has(&ad, "control-button-skip-forward"));
    click(&mut ad, "playback-progressbar");
    assert!(!ad.effects().iter().any(|e| matches!(e, Effect::Player(Command::SeekTo(_)))));
}

#[test]
fn logical_size_survives_scaling_and_the_queue_is_virtualized() {
    use gravify_ui::miniplayer::initial_size;
    assert_eq!(initial_size(true, true).x, 425.0);
    assert_eq!(initial_size(false, true).x, 300.0);
    assert_eq!(initial_size(true, false).x, 300.0);
    for scale in [1.25, 1.5] {
        let width = (300.0 * scale) as u32;
        let mut lab =
            Lab::new(&Setup { page: "/miniplayer".into(), width, height: width, scale, ..Setup::default() }).unwrap();
        hover(&mut lab);
        assert_eq!(bounds(&lab, "document-pip-cover-art"), [32.0, 0.0, 236.0, 236.0]);
        assert_eq!(bounds(&lab, "control-button-playpause")[2], 32.0);
    }
    let mut lab = mini("/queue", 300, 520);
    assert!(lab.outcome().elements.iter().filter(|e| e.name == "miniplayer-queue-item").count() < 10);
    click(&mut lab, "miniplayer-queue-item");
    assert!(lab.effects().iter().any(|e| matches!(e, Effect::Player(Command::PlayQueued(_)))));
}

/// With the keyboard nobody had the focus after the settings had opened or closed.
#[test]
fn the_focus_goes_into_the_settings_and_back_to_their_button() {
    let mut lab = mini("", 300, 520);
    let press = |lab: &mut Lab, key: &str| {
        lab.step(&Step::Key(key.into())).unwrap();
        lab.wait(50);
    };
    press(&mut lab, "?");
    // From the first switch it is one step to the second.
    press(&mut lab, "Tab");
    press(&mut lab, "Space");
    press(&mut lab, "Escape");
    assert!(!has(&lab, "miniplayer-settings"));
    assert!(has(&lab, "miniplayer-queue-item"), "the focus was not in the settings");
    // The button that opened them has the focus, so Enter opens them again and Done closes them.
    press(&mut lab, "Enter");
    assert!(has(&lab, "miniplayer-settings"), "the focus did not go back to the button");
    press(&mut lab, "shift+Tab");
    press(&mut lab, "Escape");
    press(&mut lab, "Space");
    assert!(has(&lab, "miniplayer-settings"));
}
