//! Walks over the panels, the player bar and the menus. The numbers refer to `docs/interaction-parity.md`.
use gravify_lab::{fake, Lab, Setup, Step, Target};
use gravify_model::{Artist, ArtistRef, Episode, PlaylistItemContent, Track, Uri, UriKind};
use gravify_state::{
    player::Playing, Answer, Canvas, Change, Command, Dialog, Effect, Event, Failure, PlayingKind, Query, QueueSource,
    RightPanel, Route,
};
use gravify_ui::{shell::DesktopCommand, WindowRequest};
use std::sync::Arc;

fn open(page: &str, right: Option<RightPanel>) -> Lab {
    Lab::new(&Setup { page: page.into(), right, ..Default::default() }).unwrap()
}
fn panel() -> Lab {
    open("/album/x", Some(RightPanel::NowPlaying))
}
fn name(s: &str) -> Target {
    Target::Name(s.into())
}
fn click(l: &mut Lab, s: &str) {
    l.step(&Step::Click(name(s))).unwrap();
}
fn key(l: &mut Lab, s: &str) {
    l.step(&Step::Key(s.into())).unwrap();
}
fn seen(l: &Lab, s: &str) -> bool {
    l.find(&name(s)).is_ok()
}
fn count(l: &Lab, s: &str) -> usize {
    l.outcome().elements.iter().filter(|e| e.name == s).count()
}
/// Scrolls the panel until `mark` can be pressed.
fn reach(l: &mut Lab, mark: &str) {
    l.step(&Step::Hover(name("right-sidebar"))).unwrap();
    for _ in 0..60 {
        if seen(l, mark) {
            return;
        }
        l.step(&Step::Wheel(1.)).unwrap();
        l.wait(60);
    }
    panic!("{mark} did not appear");
}
fn play(l: &mut Lab, item: PlaylistItemContent, kind: PlayingKind) {
    let mut report = fake::playing();
    report.playing = Some(Arc::new(Playing { item, uid: "other".into(), kind }));
    l.event(Event::Player(Box::new(report)));
    l.wait(100);
}
fn episode() -> PlaylistItemContent {
    PlaylistItemContent::Episode(Box::new(Episode {
        uri: Uri::episode("e"),
        name: "Episode".into(),
        show_name: "Show".into(),
        show_uri: Some(Uri::show("s")),
        description: "What it is about.".into(),
        ..Default::default()
    }))
}
fn local() -> PlaylistItemContent {
    let uri = Uri::parse("spotify:local:Artist:Album:Title:200").unwrap();
    assert_eq!(uri.kind(), UriKind::Local);
    let artists = [ArtistRef { name: "Artist".into(), ..Default::default() }].into();
    PlaylistItemContent::Track(Box::new(Track { artists, ..fake::track(uri, 3) }))
}
fn copied(l: &Lab, part: &str) -> bool {
    l.effects().iter().any(|e| matches!(e, Effect::Copy(text) if text.contains(part)))
}

#[test]
fn v4_v5_the_header_names_the_queue_and_the_autoplay() {
    let mut l = panel();
    let mut queue = fake::queue(1, 2, 0);
    queue.current_source = QueueSource::User;
    l.event(Event::Queue(queue.clone()));
    click(&mut l, "npv-context");
    assert_eq!(l.app().panels.right_panel.open(), Some(RightPanel::Queue));

    let mut l = panel();
    queue.current_source = QueueSource::Autoplay;
    l.event(Event::Queue(queue));
    click(&mut l, "npv-context");
    assert_eq!(l.app().panels.right_panel.open(), Some(RightPanel::NowPlaying));
    assert!(matches!(l.app().page().route, Route::Playlist(_)));
}

/// The server sends no name while Liked Songs play.
#[test]
fn liked_songs_are_named_where_they_play() {
    let mut report = fake::playing();
    report.context = Some(gravify_state::player::Context {
        uri: Uri::parse("spotify:user:someone:collection").unwrap(),
        name: "".into(),
    });
    let mut l = panel();
    l.event(Event::Player(Box::new(report.clone())));
    l.wait(100);
    assert!(l.outcome().elements.iter().any(|e| e.name == "npv-context-name" && e.rect[2] > 60.));
    click(&mut l, "fullscreen-mode-button");
    l.wait(900);
    assert!(l.outcome().elements.iter().any(|e| e.name == "cinema-context" && e.rect[2] > 60.));

    let mut l = open("/album/x", Some(RightPanel::Queue));
    let mut queue = fake::queue(0, 2, 0);
    queue.current_source = QueueSource::Context;
    l.event(Event::Queue(queue));
    l.event(Event::Player(Box::new(report)));
    l.wait(100);
    let words =
        l.outcome().elements.into_iter().find(|e| e.name == "Next from: ").expect("the queue names it too").rect;
    l.step(&Step::Click(Target::At(words[0] + words[2] + 12., words[1] + 11.))).unwrap();
    assert_eq!(l.app().page().route, Route::LikedSongs);
}

#[test]
fn v21_the_artist_below_the_title_opens_has_a_menu_and_can_be_dragged() {
    let mut l = panel();
    l.step(&Step::RightClick(name("npv-artist"))).unwrap();
    assert!(seen(&l, "menu-item: Go to artist radio"));
    key(&mut l, "Escape");
    l.step(&Step::Drag(name("npv-artist"), name("main-view"))).unwrap();
    assert_eq!(l.last_drag().unwrap().kind(), UriKind::Artist);
    click(&mut l, "npv-artist");
    assert!(matches!(l.app().page().route, Route::Artist(..)));
    play(&mut l, episode(), PlayingKind::Audio);
    click(&mut l, "npv-artist");
    assert_eq!(l.app().page().route, Route::Show("s".into()));
}

#[test]
fn v22_share_copies_the_link_and_says_so() {
    let mut l = panel();
    l.step(&Step::Hover(name("npv-title"))).unwrap();
    l.wait(400);
    click(&mut l, "npv-share");
    assert!(copied(&l, "https://open.spotify.com/track/"));
    l.wait(250);
    assert!(seen(&l, "snackbar"));
}

#[test]
fn v32_v33_the_artist_is_followed_and_a_name_in_the_credits_opens() {
    let mut l = panel();
    let saves = |l: &Lab, on: bool| {
        l.effects().iter().filter(|e| matches!(e, Effect::Change(Change::Save { to, .. }) if *to == on)).count()
    };
    reach(&mut l, "npv-follow");
    let before = (saves(&l, true), saves(&l, false));
    click(&mut l, "npv-follow");
    l.wait(100);
    click(&mut l, "npv-follow");
    assert_eq!((saves(&l, true), saves(&l, false)), (before.0 + 1, before.1 + 1));
    reach(&mut l, "npv-credit");
    click(&mut l, "npv-credit");
    assert!(matches!(l.app().page().route, Route::Artist(..)));
}

#[test]
fn v36_the_cards_of_an_episode_open_the_episode_and_the_show() {
    let mut l = panel();
    play(&mut l, episode(), PlayingKind::Audio);
    reach(&mut l, "npv-episode-title");
    click(&mut l, "npv-episode-title");
    assert_eq!(l.app().page().route, Route::Episode("e".into()));
    reach(&mut l, "About the podcast");
    // The text about the show is the first thing below the heading.
    let card = l.outcome().elements.into_iter().find(|e| e.name == "About the podcast").unwrap().rect;
    l.step(&Step::Click(Target::At(card[0] + 40., card[1] + 60.))).unwrap();
    assert_eq!(l.app().page().route, Route::Show("s".into()));
}

#[test]
fn v38_a_click_on_the_next_song_does_not_select_or_play_it() {
    let mut l = panel();
    reach(&mut l, "queue-title");
    let before = l.effects().len();
    let route = l.app().page().route.clone();
    let row = l.outcome().elements.into_iter().find(|e| e.name == "queue-row").unwrap().rect;
    l.step(&Step::Click(Target::At(row[0] + row[2] * 0.7, row[1] + 6.))).unwrap();
    assert!(!seen(&l, "queue-selected"));
    assert_eq!((l.effects().len(), &l.app().page().route), (before, &route));
}

#[test]
fn v40_the_next_song_brings_the_panel_back_to_the_top() {
    let mut l = panel();
    let top = l.find(&name("npv-title")).unwrap();
    reach(&mut l, "npv-credit");
    assert!(l.find(&name("npv-title")).is_err() || l.find(&name("npv-title")).unwrap() != top);
    play(&mut l, PlaylistItemContent::Track(Box::new(fake::track(Uri::track("next"), 8))), PlayingKind::Audio);
    l.wait(400);
    assert_eq!(l.find(&name("npv-title")).unwrap().y, top.y);
}

#[test]
fn v42_a_video_opens_the_panel() {
    let mut l = open("/album/x", None);
    assert_eq!(l.app().panels.right_panel.open(), None);
    play(&mut l, PlaylistItemContent::Track(Box::new(fake::track(Uri::track("video"), 8))), PlayingKind::Video);
    assert_eq!(l.app().panels.right_panel.open(), Some(RightPanel::NowPlaying));
}

#[test]
fn n14_p49_p52_d13_a_panel_that_a_button_opens_takes_the_focus() {
    for (button, right) in [
        ("control-button-queue", RightPanel::Queue),
        ("connect-device-button", RightPanel::Devices),
        ("friend-activity-button", RightPanel::FriendActivity),
    ] {
        let mut l = open("/album/x", None);
        click(&mut l, button);
        l.wait(400);
        assert_eq!(l.app().panels.right_panel.open(), Some(right));
        assert!(seen(&l, "right-focused"), "{button}");
        // Q30: the focus goes away with the panel.
        click(&mut l, "close-panel");
        l.wait(400);
        assert!(!seen(&l, "right-focused") && !seen(&l, "main-focused"), "{button}");
    }
}

#[test]
fn p5_p16_the_title_can_be_dragged_and_the_cover_of_a_local_file_cannot() {
    let mut l = open("/album/x", None);
    let playing = l.app().player.playing.as_ref().unwrap().item.uri().clone();
    l.step(&Step::Drag(name("context-item-link"), name("main-view"))).unwrap();
    assert_eq!(l.last_drag(), Some(&playing));

    let mut l = open("/album/x", None);
    play(&mut l, local(), PlayingKind::Audio);
    l.step(&Step::Drag(name("cover-art-container"), name("main-view"))).unwrap();
    assert_eq!(l.last_drag(), None);
    // P21: its artist is plain text.
    let route = l.app().page().route.clone();
    let line = l.find(&name("now-playing-widget-v2-byline")).unwrap();
    l.step(&Step::Click(Target::At(line.x, line.y))).unwrap();
    assert_eq!(l.app().page().route, route);
}

#[test]
fn p24_plus_saves_an_episode_and_offers_to_change_it() {
    let mut l = open("/album/x", None);
    play(&mut l, episode(), PlayingKind::Audio);
    click(&mut l, "player-add-button");
    let save = Change::Save { uris: [Uri::episode("e")].into(), to: true };
    assert!(l.effects().contains(&Effect::Change(save.clone())));
    l.event(Event::Changed(save, Ok(None)));
    l.wait(250);
    click(&mut l, "Change");
    assert_eq!(l.app().dialog, Some(Dialog::Curate(Uri::episode("e"))));
}

#[test]
fn p57_the_arrow_keys_move_the_volume_by_a_tenth() {
    let mut l = open("/album/x", None);
    click(&mut l, "volume-slider");
    let volume = |l: &Lab| l.app().player.volume.get().unwrap();
    let start = volume(&l);
    key(&mut l, "Right");
    assert!((volume(&l) - start - 0.1).abs() < 0.001);
    key(&mut l, "Left");
    key(&mut l, "Left");
    assert!((volume(&l) - start + 0.1).abs() < 0.001);
}

#[test]
fn q21_the_heading_of_the_context_leads_to_it() {
    let mut l = open("/album/x", Some(RightPanel::Queue));
    let context = l.app().player.context.clone().unwrap();
    // The name of the context stands behind the words.
    let words = l.outcome().elements.into_iter().find(|e| e.name == "Next from: ").unwrap().rect;
    l.step(&Step::Click(Target::At(words[0] + words[2] + 12., words[1] + 11.))).unwrap();
    assert_eq!(Some(l.app().page().route.clone()), Route::of(&context.uri));
}

#[test]
fn m9_alt_turns_the_link_into_the_address_for_the_program() {
    let mut l = open("/album/x", None);
    l.step(&Step::RightClick(name("tracklist-row-title"))).unwrap();
    l.step(&Step::Hover(name("menu-item: Share"))).unwrap();
    l.wait(300);
    l.step(&Step::ModifiedClick("alt".into(), name("menu-item: Copy link to Song"))).unwrap();
    assert!(copied(&l, "spotify:track:"));
    l.wait(250);
    assert!(seen(&l, "snackbar"));
}

#[test]
fn m12_a_new_playlist_gets_the_songs() {
    let mut l = open("/album/x", None);
    l.step(&Step::RightClick(name("tracklist-row-title"))).unwrap();
    l.step(&Step::Hover(name("menu-item: Add to playlist"))).unwrap();
    l.wait(300);
    click(&mut l, "New playlist");
    let made = |e: &Effect| matches!(e, Effect::Change(Change::CreatePlaylist { items, .. }) if items.len() == 1);
    assert!(l.effects().iter().any(made));
}

#[test]
fn w8_a_folder_needs_a_name() {
    let folder = Uri::parse("spotify:user:me:folder:f").unwrap();
    let mut l = open("/album/x", None);
    let ask = gravify_state::Action::ShowDialog(Some(Dialog::Rename { folder: folder.clone(), name: "Old".into() }));
    l.act(ask);
    l.wait(350);
    let renamed = |l: &Lab, to: &str| {
        l.effects().iter().any(
            |e| matches!(e, Effect::Change(Change::RenameFolder { folder: f, name }) if *f == folder && &**name == to),
        )
    };
    key(&mut l, "ctrl+a");
    key(&mut l, "Delete");
    key(&mut l, "Enter");
    assert!(l.app().dialog.is_some() && !renamed(&l, ""));
    l.step(&Step::Type("New".into())).unwrap();
    key(&mut l, "Enter");
    assert!(renamed(&l, "New"));
}

#[test]
fn w13_the_embed_code_follows_the_choices_and_is_copied() {
    let mut l = Lab::new(&Setup { width: 1440, height: 900, ..Default::default() }).unwrap();
    l.act(gravify_state::Action::ShowDialog(Some(Dialog::Embed(Uri::track("a")))));
    l.wait(350);
    click(&mut l, "embed-dark");
    click(&mut l, "Copy");
    assert!(l.copied().starts_with("<iframe") && l.copied().contains("theme=0"));
    assert_eq!(count(&l, "dialog"), 1);
}

fn rect_of(l: &Lab, s: &str) -> [f32; 4] {
    l.outcome().elements.into_iter().find(|e| e.name == s).unwrap_or_else(|| panic!("missing {s}")).rect
}

#[test]
fn cinema_offers_only_the_views_that_the_song_has() {
    let mut l = open("/album/x", None);
    let uri = l.app().player.playing.as_ref().unwrap().item.uri().clone();
    l.seed_lyrics(uri.clone(), Err(Failure::NotFound));
    click(&mut l, "fullscreen-mode-button");
    l.wait(900);
    for mark in ["cinema-canvas", "cinema-lyrics"] {
        click(&mut l, mark);
        assert_eq!(rect_of(&l, "cinema-chosen"), rect_of(&l, "cinema-artwork"), "{mark}");
        assert!(seen(&l, "cinema-cover"), "{mark}");
    }
    l.seed_canvas(uri, Canvas { url: "fake://loop".into(), poster: Default::default() });
    l.wait(100);
    click(&mut l, "cinema-canvas");
    assert_eq!(rect_of(&l, "cinema-chosen"), rect_of(&l, "cinema-canvas"));
    assert!(!seen(&l, "cinema-cover"));
    click(&mut l, "cinema-artist");
    assert!(seen(&l, "cinema-artist-image"));
    // The artist of the next song has only a round picture, so its cover shows.
    l.hold_answers(true);
    let artist = Uri::parse("spotify:artist:plain").unwrap();
    let artists = [ArtistRef { uri: artist.clone(), name: "Plain".into() }].into();
    let next = Track { artists, ..fake::track(Uri::track("next"), 8) };
    play(&mut l, PlaylistItemContent::Track(Box::new(next)), PlayingKind::Audio);
    let avatar = fake::track(Uri::track("picture"), 5).images;
    let plain = Artist { uri: artist.clone(), name: "Plain".into(), avatar, ..Default::default() };
    l.event(Event::Answer(Query::Artist(artist), Ok(Answer::Artist(Box::new(plain)))));
    // The cover comes from the player bar.
    l.wait(900);
    assert!(seen(&l, "cinema-cover") && !seen(&l, "cinema-artist-image"));
    assert_eq!(rect_of(&l, "cinema-chosen"), rect_of(&l, "cinema-artwork"));
}

#[test]
fn cinema_has_no_views_to_choose_for_an_episode_or_a_video() {
    let song = || PlaylistItemContent::Track(Box::new(fake::track(Uri::track("video"), 8)));
    for (item, kind) in [(episode(), PlayingKind::Audio), (song(), PlayingKind::Video)] {
        let mut l = open("/album/x", None);
        click(&mut l, "fullscreen-mode-button");
        let last = rect_of(&l, "cinema-fullscreen");
        let line = rect_of(&l, "cinema-divider");
        assert_eq!(line, [last[0] - 58., last[1] + 4., 2., 24.]);
        play(&mut l, item, kind);
        for mark in ["cinema-artwork", "cinema-canvas", "cinema-artist", "cinema-lyrics", "cinema-divider"] {
            assert!(!seen(&l, mark), "{mark}");
        }
        assert_eq!(rect_of(&l, "cinema-fullscreen"), last);
    }
}

#[test]
fn p20_the_byline_of_a_chapter_opens_the_book() {
    let mut l = open("/album/x", None);
    let PlaylistItemContent::Episode(mut chapter) = episode() else { unreachable!() };
    chapter.is_chapter = true;
    play(&mut l, PlaylistItemContent::Episode(chapter), PlayingKind::Audio);
    click(&mut l, "now-playing-widget-v2-byline");
    assert_eq!(l.app().page().route, Route::Show("s".into()));
}

#[test]
fn p51_a_song_held_over_the_queue_button_opens_the_queue() {
    let mut l = open("/album/x", None);
    l.step(&Step::Carry(name("tracklist-row-title"), name("control-button-queue"))).unwrap();
    l.wait(200);
    assert_eq!(l.app().panels.right_panel.open(), None);
    l.wait(500);
    assert_eq!(l.app().panels.right_panel.open(), Some(RightPanel::Queue));
    let added = |l: &Lab| l.effects().iter().any(|e| matches!(e, Effect::Player(Command::AddToQueue(_))));
    assert!(!added(&l));
    l.step(&Step::Release).unwrap();
    assert!(added(&l));
}

#[test]
fn y2_y3_a_line_is_underlined_and_ignores_the_click_that_brings_the_window_to_the_front() {
    let mut l = open("/album/x", None);
    l.classic_lyrics();
    l.cinema_lyrics();
    let line = l.find(&name("lyrics-active-line")).unwrap();
    let at = || Target::At(line.x, line.y);
    assert!(!seen(&l, "lyrics-underline"));
    l.step(&Step::Hover(at())).unwrap();
    assert!(seen(&l, "lyrics-underline"));
    let seeks = |l: &Lab| l.effects().iter().filter(|e| matches!(e, Effect::Player(Command::SeekTo(_)))).count();
    l.step(&Step::Focus(false)).unwrap();
    l.wait(200);
    l.step(&Step::ClickIntoWindow(at())).unwrap();
    assert_eq!(seeks(&l), 0);
    l.wait(200);
    l.step(&Step::Click(at())).unwrap();
    assert_eq!(seeks(&l), 1);
}

fn asked(l: &Lab, what: DesktopCommand) -> bool {
    l.window_requests().contains(&WindowRequest::Desktop(what))
}

#[test]
fn n5_n10_the_tip_of_a_button_waits_and_home_is_filled_on_home() {
    let mut l = open("/album/x", None);
    l.step(&Step::Hover(name("top-bar-back-button"))).unwrap();
    l.wait(100);
    assert!(!seen(&l, "hover-or-focus-tooltip"));
    l.wait(300);
    let (tip, button) = (rect_of(&l, "hover-or-focus-tooltip"), rect_of(&l, "top-bar-back-button"));
    assert!(tip[1] >= button[1] + button[3]);
    assert!(!seen(&l, "home-filled"));
    click(&mut l, "home-button");
    assert!(seen(&l, "home-filled"));
}

#[test]
fn n20_n21_the_user_menu_asks_the_program() {
    for (entry, what) in [
        ("menu-item: Account", DesktopCommand::Account),
        ("menu-item: Support", DesktopCommand::Help),
        ("menu-item: Private session", DesktopCommand::PrivateSession),
    ] {
        let mut l = open("/album/x", None);
        click(&mut l, "user-widget-link");
        l.wait(200);
        assert!(!asked(&l, what));
        click(&mut l, entry);
        assert!(asked(&l, what), "{entry}");
        assert!(!seen(&l, "user-widget-menu"));
    }
}

/// The suggestions of the test data, scrolled down to the rows with a picture.
fn suggestions() -> Lab {
    let mut l = open("/album/x", None);
    click(&mut l, "search-input");
    l.step(&Step::Type("lights".into())).unwrap();
    l.step(&Step::Hover(name("search-dropdown"))).unwrap();
    l.step(&Step::Wheel(2.)).unwrap();
    l.wait(450);
    l
}

#[test]
fn a_suggested_music_video_has_a_wide_picture() {
    for width in [1440, 800] {
        let mut l = Lab::new(&Setup { page: "/album/x".into(), width, ..Default::default() }).unwrap();
        click(&mut l, "search-input");
        l.step(&Step::Type("film".into())).unwrap();
        l.step(&Step::Hover(name("search-dropdown"))).unwrap();
        l.step(&Step::Wheel(2.)).unwrap();
        l.wait(450);
        let all = l.outcome().elements;
        let covers: Vec<_> = all.iter().filter(|e| e.name == "search-suggestion-cover").map(|e| e.rect).collect();
        assert!(covers.len() > 2 && covers.iter().all(|r| r[3] == 48.), "{covers:?}");
        let wide = covers.iter().filter(|r| (r[2] - 256. / 3.).abs() < 0.1).count();
        assert_eq!((wide, covers.iter().filter(|r| r[2] == 48.).count()), (1, covers.len() - 1), "{covers:?}");
    }
}

#[test]
fn s15_s16_s26_a_suggestion_plays_has_a_menu_and_can_be_dragged() {
    let route = Route::Album("x".into());
    let mut l = suggestions();
    click(&mut l, "suggestion-play");
    let plays =
        |e: &Effect| matches!(e, Effect::Player(Command::PlayContext { uri, .. }) if uri.kind() == UriKind::Artist);
    assert!(l.effects().iter().any(plays));
    assert_eq!(l.app().page().route, route);

    let mut l = suggestions();
    click(&mut l, "suggestion-more");
    assert!(seen(&l, "context-menu"));
    assert_eq!(l.app().page().route, route);

    let mut l = suggestions();
    l.step(&Step::Drag(name("search-suggestion-title"), name("control-button-queue"))).unwrap();
    assert_eq!(l.last_drag().unwrap().kind(), UriKind::Artist);
    assert_eq!(l.app().page().route, route);
}

#[test]
fn s22_the_arrows_reach_the_parts_of_a_marked_suggestion() {
    let marked = || {
        let mut l = open("/album/x", None);
        click(&mut l, "search-input");
        l.step(&Step::Type("lights".into())).unwrap();
        // The rows without a picture have only their title.
        for _ in 0..12 {
            key(&mut l, "Down");
            if seen(&l, "suggestion-marked-entity") {
                // The first is an artist and has no menu. The song below it has all four parts.
                key(&mut l, "Down");
                return l;
            }
        }
        panic!("no row with a picture");
    };
    let played = |l: &Lab| l.effects().iter().any(|e| matches!(e, Effect::Player(Command::PlayContext { .. })));
    // The way ends at the play button.
    for steps in [1, 4] {
        let mut l = marked();
        (0..steps).for_each(|_| key(&mut l, "Left"));
        key(&mut l, "Enter");
        assert!(played(&l));
    }
    let mut l = marked();
    key(&mut l, "Right");
    key(&mut l, "Enter");
    assert!(seen(&l, "context-menu") && !played(&l));
    let mut l = marked();
    (0..4).for_each(|_| key(&mut l, "Right"));
    key(&mut l, "Enter");
    // A song that is saved already opens the list of playlists.
    let saves = l.effects().iter().any(|e| matches!(e, Effect::Change(Change::Save { .. })));
    assert!(saves || matches!(l.app().dialog, Some(Dialog::Curate(_))));
}

#[test]
fn r1_the_border_of_the_library_shows_a_line_under_the_pointer() {
    let mut l = open("/album/x", None);
    assert!(!seen(&l, "resize-hairline"));
    l.step(&Step::Hover(name("LayoutResizer__resize-bar"))).unwrap();
    l.wait(400);
    assert_eq!(rect_of(&l, "resize-hairline")[2], 1.);
}

#[test]
fn f7_the_picture_of_a_friend_plays_their_song() {
    let mut l = open("/album/x", Some(RightPanel::FriendActivity));
    click(&mut l, "buddy-play");
    assert!(l
        .effects()
        .iter()
        .any(|e| matches!(e, Effect::Player(Command::PlayItems { items, .. }) if items.len() == 1)));
}

#[test]
fn s28_enter_during_a_composition_does_not_search() {
    let mut l = Lab::new(&Setup::default()).unwrap();
    let start = l.app().page().route.clone();
    click(&mut l, "search-input");
    l.step(&Step::Type("a".into())).unwrap();
    l.step(&Step::Compose("ni".into())).unwrap();
    key(&mut l, "Enter");
    assert_eq!(l.app().page().route, start);
    l.step(&Step::Compose(String::new())).unwrap();
    l.step(&Step::Type("\u{306b}".into())).unwrap();
    assert_eq!(l.app().page().route, start);
    // The next one is meant for the field.
    key(&mut l, "Enter");
    let route = l.app().page().route.clone();
    assert!(matches!(&route, Route::Search { query, .. } if &**query == "a\u{306b}"), "{route:?}");
}

#[test]
fn artist_card_keeps_the_listener_count_clear_of_both_follow_labels() {
    use rust_glass::paint::Painted;
    let mut l = panel();
    l.act(gravify_state::Action::Set(gravify_state::Setting::Language("tr".into())));
    l.wait(400);
    reach(&mut l, "npv-follow");
    l.wait(500);
    for _ in 0..2 {
        let listener = l
            .painted()
            .iter()
            .find(|m| matches!(&m.what, Painted::Text(text) if text.as_ref() == "Aylık 4.381.022 dinleyici"))
            .expect("full count and unit");
        let [x, y, _, _] = l.outcome().elements.iter().find(|m| m.name == "npv-follow").unwrap().rect;
        assert!(listener.rect.max.x + 8. <= x || listener.rect.max.y + 4. <= y);
        click(&mut l, "npv-follow");
        l.wait(300);
    }
}

#[test]
fn fog_uses_panel_ink_above_the_scrolled_canvas_and_white_over_the_artist_photo() {
    let mut l =
        Lab::new(&Setup { width: 800, height: 600, right: Some(RightPanel::NowPlaying), ..Setup::default() }).unwrap();
    l.theme("gravify/Fog").unwrap();
    l.song_panels();
    l.step(&Step::Hover(name("right-sidebar"))).unwrap();
    l.step(&Step::Wheel(4.)).unwrap();
    l.wait(500);
    let marks = l.outcome().elements;
    let pixels = l.pixels();
    let ink = |name: &str, inset: usize, light: bool| {
        let [x, y, _, _] = marks.iter().find(|m| m.name == name).unwrap().rect;
        let (x, y) = (x as usize + inset, y as usize + inset);
        (y..y + 22).any(|row| {
            (x..x + 120).any(|col| {
                let at = (row * 800 + col) * 4;
                pixels[at..at + 3].iter().all(|&c| if light { c > 220 } else { c < 60 })
            })
        })
    };
    assert!(ink("npv-context", 0, false), "white header on the Fog panel");
    assert!(ink("About the artist", 16, true), "dark title on the shaded photo");
}

/// The shade for the words had rounder corners than the photo below it, which showed as bright tips at the top.
#[test]
fn the_artist_photo_has_the_corners_of_its_card_and_of_its_shade() {
    let mut l =
        Lab::new(&Setup { width: 800, height: 600, right: Some(RightPanel::NowPlaying), ..Setup::default() }).unwrap();
    l.theme("gravify/Night").unwrap();
    l.song_panels();
    l.step(&Step::Hover(name("right-sidebar"))).unwrap();
    l.step(&Step::Wheel(4.)).unwrap();
    l.wait(500);
    let [x, y, w, _] = l.outcome().elements.iter().find(|m| m.name == "About the artist").unwrap().rect;
    let pixels = l.pixels();
    let at = |x: f32, y: f32| -> [i32; 3] {
        let at = (y as usize * 800 + x as usize) * 4;
        [0, 1, 2].map(|n| i32::from(pixels[at + n]))
    };
    let apart = |a: [i32; 3], b: [i32; 3]| (0..3).map(|n| (a[n] - b[n]).abs()).max().unwrap();
    let ground = at(x + 1., y + 1.);
    // Inside of a corner of 8 and outside of one of 16.
    for tip in [at(x + 3., y + 3.), at(x + w - 4., y + 3.)] {
        assert!(apart(tip, ground) < 6, "{tip:?} on {ground:?}");
    }
    assert!(apart(at(x + 40., y + 3.), ground) > 12, "there is a photo");
}
