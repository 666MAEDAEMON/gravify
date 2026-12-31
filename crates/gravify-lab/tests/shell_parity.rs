//! Shell rows in the interaction parity table, using only synthetic data.
use gravify_lab::{Lab, Setup, Step, Target};
use gravify_state::{Action, Change, Dialog, Effect, Event, Route};

fn lab() -> Lab {
    Lab::new(&Setup { page: "/album/x".into(), ..Default::default() }).unwrap()
}
fn name(s: &str) -> Target {
    Target::Name(s.into())
}
fn click(l: &mut Lab, s: &str) {
    l.step(&Step::Click(name(s))).unwrap()
}
fn hover(l: &mut Lab, s: &str) {
    l.step(&Step::Hover(name(s))).unwrap()
}
fn key(l: &mut Lab, s: &str) {
    l.step(&Step::Key(s.into())).unwrap()
}
fn seen(l: &Lab, s: &str) -> bool {
    l.find(&name(s)).is_ok()
}

#[test]
fn the_artists_of_the_playing_song_stand_side_by_side() {
    let l = Lab::new(&Setup::default()).unwrap();
    let at = |s: &str| l.find(&name(s)).unwrap().x;
    assert!(at("now-playing-artist#1") > at("now-playing-artist") + 50.);
}

#[test]
fn s5_quick_search_keeps_the_previous_query_and_blocks_the_page() {
    let mut l = lab();
    click(&mut l, "search-input");
    l.step(&Step::Type("previous".into())).unwrap();
    key(&mut l, "Ctrl+k");
    assert!(seen(&l, "quick-search-input") && !seen(&l, "search-dropdown"));
    key(&mut l, "Alt+Shift+h");
    key(&mut l, "Escape");
    assert!(seen(&l, "clear-button"));
    assert_eq!(l.app().page().route, Route::Album("x".into()));
    l.event(Event::Online(false));
    key(&mut l, "Ctrl+k");
    assert!(seen(&l, "quick-search-offline") && !seen(&l, "quick-search-results"));
}

#[test]
fn w16_quick_search_navigates_a_result_with_arrows_and_enter() {
    let mut l = lab();
    key(&mut l, "Ctrl+k");
    l.step(&Step::Type("lights".into())).unwrap();
    assert!(seen(&l, "quick-search-results"));
    for k in ["Down", "Down", "Up", "Enter"] {
        key(&mut l, k);
    }
    assert!(matches!(l.app().page().route, Route::Artist(..)));
    assert!(!seen(&l, "quick-search-input"));
    assert!(l.effects().iter().any(|e| matches!(e, Effect::Change(Change::RememberSearch(_)))));
}

#[test]
fn s12_browse_keeps_typing_in_the_field() {
    let mut l = lab();
    click(&mut l, "browse-button");
    assert!(seen(&l, "browse-active"));
    assert_eq!(l.app().page().route, Route::Browse);
    l.step(&Step::Type("tea".into())).unwrap();
    key(&mut l, "Enter");
    assert_eq!(l.app().page().route.path(), "/search/tea");
}

#[test]
fn s17_follow_is_a_toggle_and_saved_audio_opens_curation() {
    for (i, button) in [(0, "suggestion-follow-artist"), (1, "suggestion-save-track"), (2, "suggestion-save-episode")] {
        let mut l = lab();
        click(&mut l, "search-input");
        l.step(&Step::Type("lights".into())).unwrap();
        let uri = l.app().store.suggestions.view(&"lights".into()).ready().unwrap().entities[i].uri.clone();
        let save = Change::Save { uris: [uri.clone()].into(), to: true };
        if !l.app().store.saved.get(&uri).unwrap_or(false) {
            l.act(gravify_state::Action::Do(save.clone()));
            l.event(Event::Changed(save, Ok(None)));
        }
        hover(&mut l, "search-dropdown");
        l.step(&Step::Wheel(2.)).unwrap();
        l.wait(450);
        click(&mut l, button);
        if i == 0 {
            assert!(l.effects().contains(&Effect::Change(Change::Save { uris: [uri].into(), to: false })));
        } else {
            assert_eq!(l.app().dialog, Some(Dialog::Curate(uri)));
            assert!(!seen(&l, "search-dropdown"));
        }
    }
}

#[test]
fn s20_only_clipped_suggestion_titles_show_a_delayed_tip() {
    let mut l = lab();
    click(&mut l, "search-input");
    hover(&mut l, "search-suggestion-title");
    l.wait(1100);
    assert!(!seen(&l, "hover-or-focus-tooltip"));
    l.step(&Step::Type("title ".repeat(20))).unwrap();
    hover(&mut l, "search-suggestion-title");
    l.wait(850);
    assert!(!seen(&l, "hover-or-focus-tooltip"));
    l.wait(250);
    assert!(seen(&l, "hover-or-focus-tooltip"));
}

#[test]
fn n1_skip_link_is_first_and_focus_moves_into_main() {
    let mut l = lab();
    key(&mut l, "Tab");
    assert!(seen(&l, "skip-to-content"));
    key(&mut l, "Enter");
    assert!(seen(&l, "main-focused"));
}

#[test]
fn only_tab_brings_the_skip_link() {
    let link = |l: &Lab| seen(l, "skip-to-content");
    // The first focus of the window, and the focus that comes back.
    let mut l = lab();
    for focused in [true, false, true] {
        l.step(&Step::Focus(focused)).unwrap();
        assert!(!link(&l));
    }
    // Alt+Tab, and Tab that is still held when the window is back.
    key(&mut l, "Alt+Tab");
    assert!(!link(&l));
    l.step(&Step::Focus(false)).unwrap();
    l.step(&Step::Focus(true)).unwrap();
    l.step(&Step::Repeat("Tab".into())).unwrap();
    assert!(!link(&l));
    // Closing a layer that was opened by the mouse or by a key.
    for (open, layer) in [("user-widget-link", "user-widget-menu"), ("connect-device-button", "device-picker-header")] {
        click(&mut l, open);
        assert!(seen(&l, layer), "{layer}");
        key(&mut l, "Escape");
        l.wait(400);
        assert!(!link(&l), "after {layer}");
        key(&mut l, "Ctrl+k");
        key(&mut l, "Escape");
        l.wait(400);
        assert!(!link(&l), "after the quick search");
    }
    // Tab brings it, also right after the focus came back.
    let mut l = lab();
    l.step(&Step::Focus(false)).unwrap();
    l.step(&Step::Focus(true)).unwrap();
    key(&mut l, "Tab");
    assert!(link(&l));
}

#[test]
fn the_skip_link_goes_away_with_any_press_and_with_the_focus_of_the_window() {
    let away = Target::At(700., 500.);
    let on_it = Target::At(100., 30.);
    let presses: [(&str, Step); 5] = [
        ("left", Step::Click(away.clone())),
        ("right", Step::RightClick(away.clone())),
        ("middle", Step::MiddleClick(away)),
        ("right on the link", Step::RightClick(on_it.clone())),
        ("focus lost", Step::Focus(false)),
    ];
    for (what, step) in presses {
        let mut l = lab();
        key(&mut l, "Tab");
        assert!(seen(&l, "skip-to-content"));
        l.step(&step).unwrap();
        assert!(!seen(&l, "skip-to-content"), "{what}");
        l.step(&Step::Focus(true)).unwrap();
        l.wait(300);
        assert!(!seen(&l, "skip-to-content"), "{what}: it stays away");
    }
    // A click on it goes to the page, and not to the menu button below it.
    let mut l = lab();
    key(&mut l, "Tab");
    l.step(&Step::Click(on_it)).unwrap();
    assert!(!seen(&l, "skip-to-content") && !seen(&l, "shell-menu"));
    key(&mut l, "Tab");
    assert!(!seen(&l, "skip-to-content"), "the next Tab goes on from the page");
}

#[test]
fn n6_mouse_history_buttons_on_the_player_bar() {
    let mut l = lab();
    click(&mut l, "home-button");
    hover(&mut l, "volume-bar");
    l.step(&Step::Back).unwrap();
    assert_eq!(l.app().page().route, Route::Album("x".into()));
    l.step(&Step::Forward).unwrap();
    assert_eq!(l.app().page().route, Route::Home);
}

#[test]
fn n8_clicking_home_again_animates_to_the_top() {
    let mut l = lab();
    click(&mut l, "home-button");
    hover(&mut l, "main-view");
    l.step(&Step::Wheel(4.)).unwrap();
    l.wait(600);
    let top = l.app().scroll_top;
    assert!(top > 0.);
    click(&mut l, "home-button");
    assert!(l.app().scroll_top > 0. && l.app().scroll_top < top);
    l.wait(800);
    assert_eq!(l.app().scroll_top, 0.);
}

#[test]
fn n15_closing_activity_returns_focus_to_its_button() {
    let mut l = lab();
    click(&mut l, "friend-activity-button");
    click(&mut l, "friend-activity-button");
    assert!(l.app().panels.right_panel.open().is_none());
    key(&mut l, "Enter");
    assert_eq!(l.app().panels.right_panel.open(), Some(gravify_state::RightPanel::FriendActivity));
}

#[test]
fn n16_offline_activity_has_a_tooltip_and_cannot_open() {
    let mut l = lab();
    l.event(Event::Online(false));
    hover(&mut l, "friend-activity-button");
    l.wait(500);
    assert!(seen(&l, "hover-or-focus-tooltip"));
    click(&mut l, "friend-activity-button");
    key(&mut l, "Alt+Shift+u");
    assert!(l.app().panels.right_panel.open().is_none());
}

#[test]
fn n24_opened_update_loses_its_dot_and_keeps_its_time() {
    let mut l = lab();
    l.window_state().notifications = [gravify_ui::shell::Update {
        item: gravify_model::EntityCard {
            uri: gravify_model::Uri::artist("other"),
            kind: gravify_model::UriKind::Artist,
            title: "New release".into(),
            ..Default::default()
        },
        age: "2 h".into(),
        unread: true,
    }]
    .into();
    click(&mut l, "user-widget-link");
    for mark in ["user-update-time", "user-update-unread", "updates-unread"] {
        assert!(seen(&l, mark));
    }
    click(&mut l, "user-update");
    assert_eq!(l.app().page().route.path(), "/artist/other");
    assert!(!seen(&l, "updates-unread"));
    click(&mut l, "user-widget-link");
    assert!(seen(&l, "user-update-time") && !seen(&l, "user-update-unread"));
}

#[test]
fn n31_ctrl_wheel_zoom_does_not_touch_the_volume() {
    use gravify_ui::{shell::DesktopCommand, WindowRequest};
    let mut l = lab();
    let level = l.app().player.volume.get();
    hover(&mut l, "volume-bar");
    l.step(&Step::CtrlWheel(1.)).unwrap();
    assert_eq!(l.app().player.volume.get(), level);
    assert_eq!(l.window_requests().last(), Some(&WindowRequest::Desktop(DesktopCommand::ZoomIn)));
}

#[test]
fn n28_alt_uses_the_same_menu_as_the_dots() {
    let mut l = lab();
    click(&mut l, "search-input");
    key(&mut l, "Alt");
    assert!(seen(&l, "menu-item: File") && !seen(&l, "search-dropdown"));
    key(&mut l, "Alt");
    assert!(!seen(&l, "shell-menu"));
    click(&mut l, "application-menu-button");
    assert!(seen(&l, "menu-item: File"));
}
#[test]
fn n29_hovering_across_application_submenus_keeps_the_parent() {
    let mut l = lab();
    key(&mut l, "Alt");
    hover(&mut l, "menu-item: File");
    assert!(seen(&l, "menu-item: Exit") && seen(&l, "menu-item: Help"));
    hover(&mut l, "menu-item: Help");
    assert!(seen(&l, "menu-item: About gravify") && !seen(&l, "menu-item: Exit"));
    hover(&mut l, "menu-item: Troubleshooting");
    assert!(seen(&l, "menu-item: Reload") && seen(&l, "menu-item: Help"));
    key(&mut l, "Left");
    assert!(seen(&l, "menu-item: About gravify") && !seen(&l, "menu-item: Reload"));
}
/// Moves the pointer in small steps, as a hand does.
fn slide(l: &mut Lab, from: rust_glass::Vec2, to: rust_glass::Vec2, step: f32, ms: u32) {
    let way = to - from;
    let n = (way.length() / step).ceil();
    for i in 0..=n as usize {
        let p = from + way * (i as f32 / n);
        l.step(&Step::Point(Target::At(p.x, p.y))).unwrap();
        l.wait(ms);
    }
}

#[test]
fn a_submenu_of_the_application_menu_stays_while_the_pointer_goes_there() {
    let mut l = lab();
    let mut way = |from: &str, to: &str, step: f32| {
        key(&mut l, "Alt");
        hover(&mut l, from);
        let (a, b) = (l.find(&name(from)).unwrap(), l.find(&name(to)).unwrap());
        slide(&mut l, a, b, step, 8);
        assert!(seen(&l, to), "{from} to {to} in steps of {step}");
        assert!((l.find(&name(to)).unwrap() - b).length() < 1., "the same menu");
        key(&mut l, "Alt");
        assert!(!seen(&l, from));
    };
    for step in [1., 3., 11.] {
        // Straight to the side, over the edge of the first menu.
        way("menu-item: Help", "menu-item: Spotify Help", step);
        way("menu-item: File", "menu-item: New Playlist", step);
        // Down to the last entry, over the rows below.
        way("menu-item: Help", "menu-item: About gravify", step);
        way("menu-item: File", "menu-item: Exit", step);
        way("menu-item: Edit", "menu-item: Preferences...", step);
    }
}

#[test]
fn a_submenu_goes_when_the_pointer_rests_on_another_row_or_turns_away() {
    let mut l = lab();
    key(&mut l, "Alt");
    hover(&mut l, "menu-item: File");
    let (file, edit) = (l.find(&name("menu-item: File")).unwrap(), l.find(&name("menu-item: Edit")).unwrap());
    slide(&mut l, file, edit, 3., 8);
    assert!(seen(&l, "menu-item: Undo") && !seen(&l, "menu-item: Exit"), "straight down opens the next one");
    slide(&mut l, edit, file, 3., 8);
    assert!(seen(&l, "menu-item: Exit") && !seen(&l, "menu-item: Undo"));
    slide(&mut l, file, edit + rust_glass::vec2(60., 0.), 3., 8);
    assert!(seen(&l, "menu-item: Exit"), "on its way");
    l.wait(600);
    assert!(seen(&l, "menu-item: Undo") && !seen(&l, "menu-item: Exit"), "it stopped on another row");
}

#[test]
fn a_pointer_that_rests_does_not_close_a_submenu_that_a_key_opened() {
    let mut l = lab();
    key(&mut l, "Alt");
    hover(&mut l, "menu-item: Edit");
    assert!(seen(&l, "menu-item: Undo"));
    key(&mut l, "Left");
    key(&mut l, "Down");
    key(&mut l, "Right");
    l.wait(600);
    assert!(seen(&l, "menu-item: Zoom In") && !seen(&l, "menu-item: Undo"));
    // As soon as it moves, its row counts again.
    let edit = l.find(&name("menu-item: Edit")).unwrap();
    slide(&mut l, edit, edit + rust_glass::vec2(6., 0.), 3., 8);
    assert!(seen(&l, "menu-item: Undo") && !seen(&l, "menu-item: Zoom In"));
}

#[test]
fn n30_commands_show_accelerators_and_dispatch_once() {
    use gravify_ui::{shell::DesktopCommand, WindowRequest};
    let mut l = lab();
    key(&mut l, "Alt");
    hover(&mut l, "menu-item: View");
    assert!(seen(&l, "menu-shortcut: Ctrl++") && seen(&l, "menu-shortcut: Ctrl+0"));
    click(&mut l, "menu-item: Zoom In");
    assert_eq!(l.window_requests().iter().filter(|r| **r == WindowRequest::Desktop(DesktopCommand::ZoomIn)).count(), 1);
    assert!(!seen(&l, "shell-menu"));
    key(&mut l, "Alt");
    hover(&mut l, "menu-item: Playback");
    assert!(seen(&l, "menu-shortcut: Ctrl+Right"));
    click(&mut l, "menu-item: Next");
    assert!(l.effects().contains(&Effect::Player(gravify_state::Command::Next)));
}

#[test]
fn wn12_native_title_follows_playback_even_in_cinema() {
    let mut l = lab();
    let mut report = gravify_lab::fake::playing();
    let gravify_model::PlaylistItemContent::Track(song) = &report.playing.as_ref().unwrap().item else {
        unreachable!()
    };
    let playing = format!("{} - {}", song.artist_names(), song.name);
    assert_eq!(l.window_title(), "gravify");
    report.is_playing = true;
    l.event(Event::Player(Box::new(report.clone())));
    assert_eq!(l.window_title(), playing);
    l.cinema_lyrics();
    report.is_playing = false;
    l.event(Event::Player(Box::new(report)));
    assert_eq!(l.window_title(), "gravify");
}

#[test]
fn tt2_change_opens_the_saved_item_and_retires_the_notification() {
    let mut l = lab();
    let uri = gravify_model::Uri::track("new");
    let save = Change::Save { uris: [uri.clone()].into(), to: true };
    l.act(gravify_state::Action::Do(save.clone()));
    l.event(Event::Changed(save, Ok(None)));
    click(&mut l, "Change");
    assert_eq!(l.app().dialog, Some(Dialog::Curate(uri)));
    l.wait(400);
    assert!(!seen(&l, "Change"));
}

#[test]
fn tt4_undo_restores_the_hidden_artist_or_song_in_its_own_context() {
    for (uri, context) in [
        (gravify_model::Uri::artist("x"), None),
        (gravify_model::Uri::track("song"), Some(gravify_model::Uri::album("x"))),
    ] {
        let mut l = lab();
        let hide = Change::Hide { uri: uri.clone(), context: context.clone(), to: true };
        l.act(gravify_state::Action::Do(hide.clone()));
        l.event(Event::Changed(hide, Ok(None)));
        click(&mut l, "Undo");
        assert!(l.effects().contains(&Effect::Change(Change::Hide { uri, context, to: false })));
        l.wait(400);
        assert!(!seen(&l, "Undo"));
    }
}

#[test]
fn tt6_offline_status_stays_at_the_recorded_position_and_explains_itself() {
    let mut l = lab();
    l.event(Event::Online(false));
    for (w, h, x) in [(800, 600, 473.), (1440, 900, 1113.), (1920, 1080, 1593.)] {
        l.step(&Step::Resize(w, h)).unwrap();
        let badge = l.outcome().elements.into_iter().find(|m| m.name == "offline-status-indicator").unwrap();
        assert_eq!(badge.rect, [x, 16., 32., 32.]);
        click(&mut l, "offline-status-indicator");
        assert!(seen(&l, "offline-popover"));
        key(&mut l, "Escape");
        assert!(!seen(&l, "offline-popover"));
    }
    l.event(Event::Online(true));
    assert!(!seen(&l, "offline-status-indicator"));
}

#[test]
fn p26_hide_uses_the_recommendation_context_and_respects_next_permission() {
    let mut l = lab();
    let mut report = gravify_lab::fake::playing();
    report.allowed.next = false;
    let uri = report.playing.as_ref().unwrap().item.uri().clone();
    let context = report.context.as_ref().map(|c| c.uri.clone());
    l.event(Event::Player(Box::new(report)));
    l.seed_now_playing(gravify_state::NowPlaying { can_hide: true, ..Default::default() });
    click(&mut l, "hide-button");
    let change = Change::Hide { uri, context, to: true };
    assert!(l.effects().contains(&Effect::Change(change.clone())));
    assert!(!l.effects().contains(&Effect::Player(gravify_state::Command::Next)));
    l.event(Event::Changed(change, Err(gravify_state::Failure::Other)));
    assert!(!seen(&l, "Undo"));
}

#[test]
fn p27_quality_shows_the_current_device_and_only_reported_limits() {
    let mut l = lab();
    l.seed_now_playing(gravify_state::NowPlaying {
        audio_quality: Some("High".into()),
        playback_signifier: Some("Stereo".into()),
        track_quality_limit: Some("Very High".into()),
        ..Default::default()
    });
    click(&mut l, "context-item-info-quality");
    assert_eq!(l.app().panels.right_panel.open(), Some(gravify_state::RightPanel::Puffin));
    for mark in ["audio-quality-panel", "quality-current-device", "playing-quality", "track-quality-limit"] {
        assert!(seen(&l, mark), "{mark}");
    }
    assert!(!seen(&l, "device-quality-limit"));
    click(&mut l, "context-item-info-quality");
    assert!(seen(&l, "audio-quality-panel"));
    click(&mut l, "change-quality-settings");
    assert_eq!(l.app().page().route, Route::Settings);
    assert!(!seen(&l, "audio-quality-panel"));
}

#[test]
fn p62_connecting_takes_precedence_over_the_previous_remote_and_then_turns_green() {
    use gravify_state::Device;
    let mut l = lab();
    let old = Device { name: "Office".into(), kind: "COMPUTER".into(), active: true, ..Default::default() };
    let mut next = Device { name: "Kitchen".into(), kind: "SPEAKER".into(), connecting: true, ..Default::default() };
    let mut report = gravify_lab::fake::playing();
    std::sync::Arc::make_mut(report.playing.as_mut().unwrap()).kind = gravify_state::PlayingKind::Video;
    l.event(Event::Player(Box::new(report)));
    l.event(Event::Devices([old, next.clone()].into()));
    assert!(seen(&l, "npv-connecting"));
    assert!(seen(&l, "connect-bar-connecting") && !seen(&l, "connect-bar-connected"));
    next.connecting = false;
    next.active = true;
    l.event(Event::Devices([next].into()));
    assert!(seen(&l, "npv-connected"));
    assert!(seen(&l, "connect-bar-connected") && !seen(&l, "connect-bar-connecting"));
    click(&mut l, "connect-bar");
    assert_eq!(l.app().panels.right_panel.open(), Some(gravify_state::RightPanel::Devices));
    l.event(Event::Devices([Device { local: true, active: true, ..Default::default() }].into()));
    assert!(!seen(&l, "connect-bar"));
}

fn spoken(chapter: bool) -> gravify_state::Report {
    let mut report = gravify_lab::fake::playing();
    let episode = gravify_model::Episode {
        uri: gravify_model::Uri::episode("one"),
        name: "Chapter or episode".into(),
        show_name: "A story".into(),
        show_uri: Some(if chapter { gravify_model::Uri::audiobook("book") } else { gravify_model::Uri::show("show") }),
        playable: true,
        is_chapter: chapter,
        ..Default::default()
    };
    std::sync::Arc::make_mut(report.playing.as_mut().unwrap()).item =
        gravify_model::PlaylistItemContent::Episode(Box::new(episode));
    report.allowed.speed = true;
    report
}

#[test]
fn podcast_and_audiobook_use_the_right_timer_and_metadata() {
    use gravify_state::dialogs::TimerOptions;
    for (chapter, mark, end, route) in [
        (false, "podcast-item", "menu-item: End of episode", "/show/show"),
        (true, "audiobook-item", "menu-item: End of chapter", "/show/book"),
    ] {
        let mut l = lab();
        l.event(Event::Player(Box::new(spoken(chapter))));
        l.event(Event::TimerOptions(Some(TimerOptions { duration: true, end: true, ..Default::default() })));
        l.seed_now_playing(gravify_state::NowPlaying { promotional_content: true, ..Default::default() });
        assert!(seen(&l, mark));
        assert_eq!(seen(&l, "promotional-content"), !chapter);
        assert!(seen(&l, "control-button-playback-speed") && !seen(&l, "control-button-shuffle"));
        click(&mut l, "control-button-sleep-timer");
        assert!(seen(&l, end));
        key(&mut l, "Escape");
        click(&mut l, "now-playing-artist");
        assert_eq!(l.app().page().route.path(), route);
    }
}

#[test]
fn ads_display_the_supplied_subtitle_and_do_not_seek_or_skip() {
    for talk in [false, true] {
        let mut l = lab();
        let mut report = if talk { spoken(false) } else { gravify_lab::fake::playing() };
        std::sync::Arc::make_mut(report.playing.as_mut().unwrap()).kind = gravify_state::PlayingKind::Ad;
        l.event(Event::Player(Box::new(report)));
        l.seed_now_playing(gravify_state::NowPlaying {
            advertiser_subtitle: Some("A sponsor".into()),
            advertiser_url: Some("https://example.invalid/ad".into()),
            ..Default::default()
        });
        for mark in ["ad-controls", "ad-negative-feedback", "ad-positive-feedback", "advertiser-subtitle"] {
            assert!(seen(&l, mark), "{mark}");
        }
        for mark in [
            "player-add-button",
            "hide-button",
            "control-button-sleep-timer",
            "control-button-shuffle",
            "control-button-repeat",
        ] {
            assert!(!seen(&l, mark), "{mark}");
        }
        assert_eq!(seen(&l, "control-button-playback-speed"), talk);
        click(&mut l, "advertiser-subtitle");
        assert!(l.effects().contains(&Effect::OpenUrl("https://example.invalid/ad".into())));
        click(&mut l, if talk { "control-button-seek-forward-15" } else { "control-button-skip-forward" });
        click(&mut l, "playback-progressbar");
        key(&mut l, "Ctrl+Right");
        key(&mut l, "Shift+Right");
        assert!(!l.effects().iter().any(|e| matches!(e, Effect::Player(_))));
    }
}

#[test]
fn an_unavailable_track_keeps_its_title_but_cannot_be_played_saved_or_scrubbed() {
    let mut l = lab();
    let mut report = gravify_lab::fake::playing();
    let gravify_model::PlaylistItemContent::Track(track) =
        &mut std::sync::Arc::make_mut(report.playing.as_mut().unwrap()).item
    else {
        unreachable!()
    };
    track.playable = false;
    l.event(Event::Player(Box::new(report)));
    assert!(seen(&l, "unavailable-item") && seen(&l, "context-item-link"));
    for mark in ["player-add-button", "control-button-playpause", "playback-progressbar"] {
        click(&mut l, mark);
    }
    assert!(!l.effects().iter().any(|e| matches!(e, Effect::Player(_) | Effect::Change(_))));
}

#[test]
fn n30_edit_menu_targets_the_editor_that_had_focus() {
    let mut l = lab();
    click(&mut l, "search-input");
    l.step(&Step::Type("before".into())).unwrap();
    key(&mut l, "Alt");
    hover(&mut l, "menu-item: Edit");
    click(&mut l, "menu-item: Select All");
    l.step(&Step::Type("after".into())).unwrap();
    key(&mut l, "Enter");
    assert_eq!(l.app().page().route.path(), "/search/after");
}

#[test]
fn h5_a_visit_moves_the_focus_to_the_page_except_from_the_library() {
    let mut l = lab();
    click(&mut l, "now-playing-artist");
    assert!(seen(&l, "main-focused"));
    click(&mut l, "library-item#3");
    assert_ne!(l.app().page().route, Route::Album("x".into()));
    assert!(!seen(&l, "main-focused"));
    l.step(&Step::Back).unwrap();
    assert!(seen(&l, "main-focused"));
}

#[test]
fn h10_an_unknown_address_stays_in_the_history_and_says_so() {
    let mut l = lab();
    l.act(Action::Go(gravify_state::Location::parse("/nope").unwrap()));
    l.wait(300);
    assert_eq!(l.app().page().to_string(), "/nope");
    // The official client shows an empty page.
    assert!(seen(&l, "error-page"));
    l.step(&Step::Back).unwrap();
    assert_eq!(l.app().page().route, Route::Album("x".into()));
    l.step(&Step::Forward).unwrap();
    assert_eq!(l.app().page().to_string(), "/nope");
}
