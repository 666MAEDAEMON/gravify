use gravify_lab::{Lab, Setup, Step, Target};
use gravify_state::{Action, Dialog, Effect, Event, RightPanel, Route};
use gravify_ui::{shell::DesktopCommand, WindowRequest};

fn lab() -> Lab {
    Lab::new(&Setup { page: "/playlist/x".into(), ..Default::default() }).unwrap()
}
fn name(s: &str) -> Target {
    Target::Name(s.into())
}
fn click(l: &mut Lab, s: &str) {
    l.step(&Step::Click(name(s))).unwrap()
}
fn key(l: &mut Lab, s: &str) {
    l.step(&Step::Key(s.into())).unwrap()
}
fn seen(l: &Lab, s: &str) -> bool {
    l.find(&name(s)).is_ok()
}
fn area(l: &Lab, s: &str) -> [f32; 4] {
    l.outcome().elements.into_iter().find(|m| m.name == s).unwrap().rect
}

#[test]
fn drag_snap_double_click_and_repeat() {
    let mut l = lab();
    assert_eq!(area(&l, "LayoutResizer__resize-bar"), [288., 64., 8., 748.]);
    for w in [72, 280] {
        l.step(&Step::DoubleClick(name("left-resizer"))).unwrap();
        assert_eq!(l.app().panels.left_width(), w);
    }
    for (dx, w) in [(120., 72), (220., 280), (342., 342), (620., 420)] {
        l.step(&Step::Drag(name("left-resizer"), Target::At(12. + dx, 320.))).unwrap();
        assert_eq!(l.app().panels.left_width(), w);
    }
    l.step(&Step::DoubleClick(name("left-resizer"))).unwrap();
    assert_eq!(l.app().panels.left_width(), 420);
    key(&mut l, "Alt+Shift+Left");
    l.step(&Step::Repeat("Alt+Shift+Left".into())).unwrap();
    assert_eq!(l.app().panels.left_width(), 400);
    key(&mut l, "Alt+Shift+L");
    assert_eq!(l.app().panels.left_width(), 72);
    for (key_name, w) in [("Right", 280), ("Right", 290), ("Left", 280), ("Left", 72)] {
        key(&mut l, &format!("Alt+Shift+{key_name}"));
        assert_eq!(l.app().panels.left_width(), w);
    }
    assert!(l.effects().contains(&Effect::SavePanels));
}

#[test]
fn peek_drag_resize_and_restore() {
    let mut l = lab();
    assert_eq!(area(&l, "main-view"), [296., 64., 1096., 748.]);
    l.step(&Step::Hover(name("NPV_PEEK_EXPAND_BUTTON"))).unwrap();
    assert!(seen(&l, "npv-peek-icon"));
    click(&mut l, "NPV_PEEK_EXPAND_BUTTON");
    assert_eq!(l.app().panels.right_panel.open(), Some(RightPanel::NowPlaying));
    for (dx, w) in [(700., 420), (230., 280), (340., 340)] {
        l.step(&Step::Drag(name("right-resizer"), Target::At(1428. - dx, 300.))).unwrap();
        assert_eq!(l.app().panels.right_width(), w);
    }
    for (k, w) in [("Up", 350), ("Down", 340)] {
        key(&mut l, &format!("Alt+Shift+{k}"));
        assert_eq!(l.app().panels.right_width(), w);
    }
    for w in [980, 820, 800, 1200] {
        l.step(&Step::Resize(w, 600)).unwrap();
        assert_eq!(l.app().panels.window(), w as i32);
        assert!(area(&l, "main-view")[2] >= 416.);
        assert_eq!(l.app().panels.left_width(), if w < 1200 { 72 } else { 280 });
    }
    key(&mut l, "Alt+Shift+R");
    assert!(seen(&l, "NPV_PEEK_EXPAND_BUTTON"));
}

#[test]
fn history_hubs_panels_and_mouse_buttons() {
    let mut l = lab();
    for (k, path) in [
        ("h", "/"),
        ("s", "/collection/tracks"),
        ("y", "/recents"),
        ("m", "/genre/0JQ5DAt0tbjZptfcdMSKl3"),
        ("n", "/genre/0JQ5DAqbMKFz6FAsUtgAab"),
        ("c", "/genre/0JQ5DAudkNjCgYMM0TZXDr"),
    ] {
        key(&mut l, &format!("Alt+Shift+{k}"));
        assert_eq!(l.app().page().route.path(), path);
    }
    key(&mut l, "ctrl+,");
    for (back, next) in [
        (Step::Back, Step::Forward),
        (Step::Key("Alt+Left".into()), Step::Key("Alt+Right".into())),
        (Step::Key("ctrl+alt+Left".into()), Step::Key("ctrl+alt+Right".into())),
    ] {
        l.step(&back).unwrap();
        assert!(matches!(l.app().page().route, Route::Genre(_)));
        l.step(&next).unwrap();
        assert_eq!(l.app().page().route, Route::Settings);
    }
    for (k, p) in [
        ("q", RightPanel::Queue),
        ("d", RightPanel::Devices),
        ("u", RightPanel::FriendActivity),
        ("r", RightPanel::NowPlaying),
    ] {
        key(&mut l, &format!("Alt+Shift+{k}"));
        assert_eq!(l.app().panels.right_panel.open(), Some(p));
    }
}

#[test]
fn shortcuts_suspend_in_fields_and_modals() {
    let mut l = lab();
    key(&mut l, "ctrl+l");
    assert_eq!(l.app().page().route, Route::Browse);
    key(&mut l, "alt+shift+h");
    assert_eq!(l.app().page().route, Route::Browse);
    key(&mut l, "ctrl+k");
    assert!(seen(&l, "quick-search-input"));
    let before = l.effects().len();
    key(&mut l, "Space");
    key(&mut l, "ctrl+/");
    key(&mut l, "alt+shift+h");
    assert_eq!(l.effects().len(), before);
    assert_eq!(l.app().dialog, None);
    key(&mut l, "Escape");
    assert!(!seen(&l, "quick-search-input"));
    click(&mut l, "home-button");
    for k in ["ctrl+/", "?", "Shift+/"] {
        key(&mut l, k);
        l.wait(350);
        assert_eq!(l.app().dialog, Some(Dialog::Shortcuts));
        assert!(seen(&l, "shortcut: Log out"));
        key(&mut l, k);
        l.wait(350);
        assert_eq!(l.app().dialog, None);
    }
}

#[test]
fn native_requests_and_zoom_do_not_scroll() {
    let mut l = lab();
    use DesktopCommand::*;
    for (k, c) in [
        ("Ctrl+n", NewPlaylist),
        ("Ctrl+Shift+n", NewFolder),
        ("Ctrl+0", ResetZoom),
        ("Ctrl+-", ZoomOut),
        ("Ctrl+=", ZoomIn),
        ("Ctrl+Shift+r", Reload),
        ("F1", Help),
    ] {
        key(&mut l, k);
        assert_eq!(l.window_requests().last(), Some(&WindowRequest::Desktop(c)));
    }
    l.step(&Step::Hover(Target::At(600., 200.))).unwrap();
    l.step(&Step::CtrlWheel(-1.)).unwrap();
    assert_eq!(l.window_requests().last(), Some(&WindowRequest::Desktop(ZoomOut)));
    assert_eq!(l.app().scroll_top, 0.);
}

#[test]
fn offline_and_toasts_stay_visible_over_dialogs() {
    let mut l = lab();
    l.event(Event::Online(false));
    assert_eq!(area(&l, "offline-status-indicator"), [1113., 16., 32., 32.]);
    click(&mut l, "offline-status-indicator");
    assert!(seen(&l, "offline-popover"));
    click(&mut l, "offline-status-indicator");
    assert!(!seen(&l, "offline-popover"));
    click(&mut l, "friend-activity-button");
    click(&mut l, "whats-new-feed-button");
    assert!(l.app().panels.right_panel.open().is_none());
    l.event(Event::Online(true));
    assert!(!seen(&l, "offline-status-indicator"));
    l.act(Action::ShowDialog(Some(Dialog::Shortcuts)));
    l.event(Event::PlayerFailed);
    l.event(Event::PlayerFailed);
    l.wait(300);
    let r = area(&l, "snackbar");
    assert_eq!(r[1], 744.);
    assert_eq!(r[3], 48.);
    assert!(!seen(&l, "snackbar#1"));
    click(&mut l, "snackbar");
    l.wait(220);
    assert!(!seen(&l, "snackbar"));
    assert_eq!(l.app().dialog, Some(Dialog::Shortcuts));
}

#[test]
fn playback_keys_obey_permissions_and_ignore_repeat() {
    use gravify_state::{Change, Command, Repeat, Shuffle};
    let mut l = lab();
    key(&mut l, "Space");
    assert!(l.app().player.is_playing.get());
    l.step(&Step::Repeat("Space".into())).unwrap();
    assert!(l.app().player.is_playing.get());
    key(&mut l, "Space");
    assert!(!l.app().player.is_playing.get());
    key(&mut l, "Alt+Shift+b");
    assert!(l.effects().iter().any(|e| matches!(e, Effect::Change(Change::Save { .. }))));
    key(&mut l, "Ctrl+s");
    assert_eq!(l.app().player.shuffle.get(), Shuffle::On);
    key(&mut l, "Ctrl+r");
    assert_eq!(l.app().player.repeat.get(), Repeat::Context);
    for (k, cmd) in [("Ctrl+Right", Command::Next), ("Ctrl+Left", Command::Previous)] {
        key(&mut l, k);
        assert_eq!(l.effects().last(), Some(&Effect::Player(cmd)));
    }
    let pos = l.app().player.position_ms(0.);
    key(&mut l, "Shift+Right");
    assert_eq!(l.app().player.position_ms(0.), pos + 5000);
    l.wait(120);
    key(&mut l, "Shift+Left");
    assert_eq!(l.app().player.position_ms(0.), pos);
    for (k, to) in [("Ctrl+Up", 0.72), ("Ctrl+Down", 0.62)] {
        key(&mut l, k);
        assert!((l.app().player.volume.get().unwrap() - to).abs() < 0.001);
        l.wait(110);
    }
    key(&mut l, "Alt+Shift+j");
    assert!(l.app().page().to_string().contains("uid=now"));
    l.event(Event::Player(Default::default()));
    let n = l.effects().len();
    for k in [
        "Space",
        "Ctrl+Left",
        "Ctrl+Right",
        "Ctrl+r",
        "Ctrl+s",
        "Ctrl+Up",
        "Shift+Right",
        "Shift+.",
        "Shift+c",
        "Alt+Shift+b",
    ] {
        key(&mut l, k)
    }
    assert_eq!(l.effects().len(), n);
}

#[test]
fn episodes_use_fifteen_seconds_and_five_hundredths() {
    use gravify_model::{Episode, PlaylistItemContent, Uri};
    use gravify_state::{player::Playing, PlayingKind};
    let mut l = lab();
    let mut p = gravify_lab::fake::playing();
    p.allowed.speed = true;
    p.playing = Some(
        Playing {
            uid: "ep".into(),
            kind: PlayingKind::Audio,
            item: PlaylistItemContent::Episode(Box::new(Episode { uri: Uri::episode("ep"), ..Default::default() })),
        }
        .into(),
    );
    l.event(Event::Player(Box::new(p)));
    key(&mut l, "Shift+Right");
    assert_eq!(l.app().player.position_ms(0.), 87000);
    key(&mut l, "Shift+.");
    assert_eq!(l.app().player.speed.get(), 1.05);
    key(&mut l, "Shift+,");
    assert_eq!(l.app().player.speed.get(), 1.);
    key(&mut l, "Shift+Left");
    assert_eq!(l.app().player.position_ms(0.), 72000);
}

#[test]
fn library_and_playlist_keep_their_scoped_keys() {
    use gravify_model::LibraryFilter::*;
    let mut l = lab();
    for (i, f) in [Playlists, PodcastsAndShows, Artists, Albums, Audiobooks, Authors, Events].into_iter().enumerate() {
        key(&mut l, &format!("Alt+Shift+{}", i + 1));
        assert_eq!(l.app().panels.library.filters(None), [f]);
    }
    key(&mut l, "Alt+Shift+0");
    assert!(l.app().panels.library.filters(None).is_empty());
    key(&mut l, "Ctrl+Alt+f");
    l.step(&Step::Type("nomatch_343434".into())).unwrap();
    assert!(seen(&l, "library-no-results"));
    // The first one clears the text, the second one closes the field.
    key(&mut l, "Escape");
    assert!(seen(&l, "library-search"));
    key(&mut l, "Escape");
    assert!(!seen(&l, "library-search"));
    key(&mut l, "Ctrl+f");
    assert!(seen(&l, "searchbox"));
    key(&mut l, "Escape");
    l.act(Action::LibraryFullscreen(true));
    assert!(!seen(&l, "main-view"));
    key(&mut l, "Alt+Shift+h");
    assert!(seen(&l, "main-view"));
}

#[test]
fn fullscreen_requests_and_focus_order() {
    let mut l = lab();
    key(&mut l, "Tab");
    assert!(seen(&l, "skip-to-content"));
    key(&mut l, "Enter");
    assert!(!seen(&l, "skip-to-content"));
    l.step(&Step::Hover(Target::At(305., 200.))).unwrap();
    l.step(&Step::Wheel(2.)).unwrap();
    l.wait(400);
    let pos = l.app().scroll_top;
    assert!(pos > 0.);
    l.cinema_lyrics();
    assert!(!seen(&l, "left-sidebar") && !seen(&l, "main-view"));
    assert_eq!(l.app().scroll_top, pos);
    click(&mut l, "fullscreen-mode-button");
    assert!(seen(&l, "fullscreen-player"));
    assert!(!seen(&l, "global-nav-bar"));
    assert!(l.fullscreen());
    key(&mut l, "ctrl+/");
    key(&mut l, "Escape");
    l.wait(320);
    assert!(seen(&l, "fullscreen-player"));
    key(&mut l, "Escape");
    assert!(!l.fullscreen());
    assert!(seen(&l, "global-nav-bar"));
    assert!((l.app().scroll_top - pos).abs() < 1.);
    assert_eq!(l.app().page().route.path(), "/playlist/x");
}

#[test]
fn toasts_stack_dismiss_and_expire_without_focus() {
    let mut l = lab();
    l.event(Event::PlayerFailed);
    l.act(Action::Copy { text: "test".into(), is_link: true });
    l.act(Action::Copy { text: "test".into(), is_link: false });
    assert!(seen(&l, "snackbar#2"));
    l.act(Action::Player(gravify_state::Command::AddToQueue([gravify_model::Uri::track("test")].into())));
    assert!(!seen(&l, "snackbar#3"));
    let alerts = l.outcome().elements.into_iter().filter(|e| e.name == "alert").collect::<Vec<_>>();
    assert_eq!(alerts.len(), 3);
    for (i, alert) in alerts.iter().enumerate() {
        assert_eq!(alert.rect[1], 744. - 60. * i as f32);
        assert_eq!(alert.rect[0] + alert.rect[2] * 0.5, 720.);
    }
    l.step(&Step::Focus(false)).unwrap();
    l.wait(5250);
    assert!(!seen(&l, "snackbar"));
}

#[test]
fn a_long_message_goes_on_in_a_second_line() {
    let mut l = lab();
    let change = gravify_state::Change::AddToPlaylist {
        playlist: gravify_model::Uri::playlist("p"),
        name: "A playlist with a name that is much too long for a single line of the message".into(),
        items: [gravify_model::Uri::track("a")].into(),
        at: gravify_model::PlaylistPosition::Bottom,
    };
    l.event(Event::Changed(change, Ok(None)));
    l.wait(300);
    let r = area(&l, "snackbar");
    assert!(r[2] <= 450. && r[3] > 60., "{r:?}");
    assert_eq!(r[1] + r[3], 792.);
}

#[test]
fn menu_keys_choose_only_entries_of_the_open_context() {
    let mut l = Lab::new(&Setup { page: "/playlist/small".into(), ..Default::default() }).unwrap();
    l.step(&Step::RightClick(name("tracklist-row-title"))).unwrap();
    // The menu shows no key for the credits, so the key does nothing.
    key(&mut l, "i");
    assert!(seen(&l, "context-menu") && l.app().dialog.is_none());
    key(&mut l, "q");
    assert!(!seen(&l, "context-menu"));
    assert!(l.effects().iter().any(|e| matches!(e, Effect::Player(gravify_state::Command::AddToQueue(_)))));
}

#[test]
fn quick_search_opens_without_changing_the_page_and_submits() {
    let mut l = lab();
    key(&mut l, "Ctrl+k");
    assert!(seen(&l, "quick-search-input"));
    assert_eq!(l.app().page().route.path(), "/playlist/x");
    l.step(&Step::Type("test".into())).unwrap();
    key(&mut l, "Enter");
    assert!(!seen(&l, "quick-search-input"));
    assert_eq!(l.app().page().route.path(), "/search/test");
}

#[test]
fn the_layout_section_is_reachable_and_help_can_be_dismissed() {
    let mut l = lab();
    key(&mut l, "ctrl+/");
    l.wait(330);
    assert_eq!(area(&l, "shortcut-list"), [470., 213., 500., 597.]);
    assert_eq!(area(&l, "shortcut: Create new playlist"), [470., 275., 500., 48.]);
    l.step(&Step::Hover(name("shortcut-list"))).unwrap();
    l.step(&Step::Wheel(35.)).unwrap();
    l.wait(700);
    assert!(seen(&l, "shortcut: Toggle subtitles"));
    key(&mut l, "Home");
    l.wait(700);
    assert!(seen(&l, "shortcut: Create new playlist"));
    key(&mut l, "End");
    l.wait(700);
    assert!(seen(&l, "shortcut: Toggle subtitles"));
    click(&mut l, "Close");
    l.wait(330);
    assert_eq!(l.app().dialog, None);
    key(&mut l, "?");
    l.wait(330);
    l.step(&Step::Click(Target::At(300., 200.))).unwrap();
    assert_eq!(l.app().dialog, None);
}

#[test]
fn logout_and_exit_commands() {
    for (k, e) in [("Alt+Shift+F6", Effect::LogOut), ("Ctrl+Shift+w", Effect::LogOut), ("Ctrl+Shift+q", Effect::Exit)] {
        let mut l = lab();
        key(&mut l, k);
        assert!(l.effects().contains(&e));
    }
}

#[test]
fn player_choices_survive_a_saved_settings_round_trip() {
    use gravify_state::{Panels, Shuffle};
    let mut l = lab();
    click(&mut l, "playback-duration");
    for i in 1..=3 {
        click(&mut l, "control-button-shuffle");
        assert!(seen(&l, "menu-item: Smart Shuffle"));
        key(&mut l, "Escape");
        assert_eq!(l.app().panels.shuffle_menu_count, i);
    }
    let saved = l.app().panels.save();
    let restored = Panels::new(1440, &saved);
    assert!(restored.remaining);
    assert_eq!(restored.shuffle_menu_count, 3);
    assert!(l.effects().contains(&Effect::SavePanels));
    for target in [Shuffle::On, Shuffle::Smart, Shuffle::Off] {
        click(&mut l, "control-button-shuffle");
        assert_eq!(l.app().player.shuffle.get(), target);
        assert!(!seen(&l, "menu-item: Smart Shuffle"));
    }
    assert!(seen(&l, "snackbar"));
}

#[test]
fn metadata_clicks_and_feedback_target_the_playing_item() {
    use gravify_state::{Change, Command, NowPlaying};
    let mut l = lab();
    l.seed_now_playing(NowPlaying { can_hide: true, audio_quality: Some("High".into()), ..Default::default() });
    click(&mut l, "context-item-info-quality");
    assert!(seen(&l, "audio-quality-panel"));
    key(&mut l, "Escape");
    click(&mut l, "hide-button");
    let uri = l.app().player.playing.as_ref().unwrap().item.uri().clone();
    let context = l.app().player.context.as_ref().map(|c| c.uri.clone());
    let change = Change::Hide { uri: uri.clone(), context: context.clone(), to: true };
    assert!(l.effects().contains(&Effect::Change(change.clone())));
    assert!(l.effects().contains(&Effect::Player(Command::Next)));
    l.event(Event::Changed(change, Ok(None)));
    click(&mut l, "Undo");
    assert!(l.effects().contains(&Effect::Change(Change::Hide { uri, context, to: false })));
    l.event(Event::Online(false));
    click(&mut l, "context-item-info-quality");
    assert!(!seen(&l, "audio-quality-panel"));
    assert!(!seen(&l, "hide-button"));
}

#[test]
fn advertiser_links_are_only_opened_when_supplied() {
    let mut l = lab();
    let mut report = gravify_lab::fake::playing();
    std::sync::Arc::make_mut(report.playing.as_mut().unwrap()).kind = gravify_state::PlayingKind::Ad;
    l.event(Event::Player(Box::new(report)));
    click(&mut l, "cover-art-button");
    click(&mut l, "context-item-link");
    assert!(!l.effects().iter().any(|e| matches!(e, Effect::OpenUrl(_))));
    let link = "https://example.invalid/";
    l.seed_now_playing(gravify_state::NowPlaying { advertiser_url: Some(link.into()), ..Default::default() });
    click(&mut l, "cover-art-button");
    click(&mut l, "context-item-link");
    assert_eq!(l.effects().iter().filter(|e| matches!(e,Effect::OpenUrl(u) if u==link)).count(), 2);
}

#[test]
fn long_video_titles_move_only_on_hover_and_scrubbing_requests_a_frame() {
    let mut l = lab();
    let mut report = gravify_lab::fake::playing();
    let item = std::sync::Arc::make_mut(report.playing.as_mut().unwrap());
    item.kind = gravify_state::PlayingKind::Video;
    if let gravify_model::PlaylistItemContent::Track(t) = &mut item.item {
        t.name = "A very long title that does not fit in the space reserved for the playing song".into();
    }
    l.event(Event::Player(Box::new(report)));
    let start = area(&l, "player-title-overflow")[0];
    l.step(&Step::Hover(name("context-item-link"))).unwrap();
    l.wait(300);
    assert!(area(&l, "player-title-overflow")[0] < start);
    l.step(&Step::Hover(name("playback-progressbar"))).unwrap();
    assert_eq!(area(&l, "player-title-overflow")[0], start);
    assert_eq!(area(&l, "thumbnail-preview")[2], 170.);
    let duration = l.app().player.duration_ms;
    assert!(l.video().preview_wanted.as_ref().unwrap().1.abs_diff(duration / 2) < 2);
    l.video().languages = ["English".into()].into();
    key(&mut l, "Shift+c");
    assert_eq!(l.video().subtitle.as_deref(), Some("English"));
    key(&mut l, "Shift+c");
    assert!(l.video().subtitle.is_none());
}

#[test]
fn chapter_mark_highlights_seeks_and_resumes() {
    use gravify_model::{Episode, PlaylistItemContent, Uri};
    use gravify_state::{player::Playing, Chapter, Command, NowPlaying, PlayingKind};
    let mut l = lab();
    let mut p = gravify_lab::fake::playing();
    p.playing = Some(
        Playing {
            uid: "story".into(),
            kind: PlayingKind::Audio,
            item: PlaylistItemContent::Episode(Box::new(Episode { uri: Uri::episode("story"), ..Default::default() })),
        }
        .into(),
    );
    l.event(Event::Player(Box::new(p)));
    l.seed_now_playing(NowPlaying {
        chapters: vec![
            Chapter { title: "Intro".into(), start_ms: 0 },
            Chapter { title: "The road".into(), start_ms: 30000 },
        ],
        ..Default::default()
    });
    l.step(&Step::Hover(name("chapter-marker#1"))).unwrap();
    assert!(seen(&l, "chapter-preview"));
    click(&mut l, "chapter-marker#1");
    assert!(l.effects().contains(&Effect::Player(Command::SeekTo(30000))));
    assert!(l.effects().contains(&Effect::Player(Command::Resume)));
}

#[test]
fn unmute_after_starting_silent_uses_the_fallback() {
    let mut l = lab();
    let mut report = gravify_lab::fake::playing();
    report.volume = Some(0.);
    l.event(Event::Player(Box::new(report)));
    click(&mut l, "volume-bar-toggle-mute-button");
    assert_eq!(l.app().player.volume.get(), Some(0.35));
}
