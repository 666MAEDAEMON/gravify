//! Walks for Part A of missing requests (PL10, M17, M18, M23, artist liked, release type, episode E, watch feed).

use gravify_lab::{Lab, Setup, Step, Target};
use gravify_model::Uri;
use gravify_state::{Effect, Event, Message};
use std::path::PathBuf;

fn maybe_save_png(lab: &mut Lab, file: &str) {
    let Some(dir) = std::env::var_os("GRAVIFY_LAB_OUT") else {
        return;
    };
    let dir = PathBuf::from(dir);
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(bytes) = lab.png() {
        let _ = std::fs::write(dir.join(file), bytes);
    }
}

fn page(path: &str) -> Lab {
    Lab::new(&Setup { page: path.into(), width: 1280, height: 900, ..Setup::default() }).unwrap()
}

fn name(s: &str) -> Target {
    Target::Name(s.into())
}

fn click(lab: &mut Lab, s: &str) {
    lab.step(&Step::Click(name(s))).unwrap_or_else(|e| panic!("{s}: {e}"))
}

fn key(lab: &mut Lab, s: &str) {
    lab.step(&Step::Key(s.into())).unwrap()
}

#[test]
fn pl10_and_m17_inviting_copies_a_link() {
    // 1. Action bar button (PL10) on own playlist
    let mut lab = page("/playlist/own");
    click(&mut lab, "invite-button");
    lab.wait(50);
    assert!(lab.effects().iter().any(|e| matches!(
        e,
        Effect::InviteCollaborators(playlist) if *playlist == Uri::playlist("own")
    )));
    assert!(lab.effects().iter().any(|e| matches!(
        e,
        Effect::Copy(url) if url == "https://open.spotify.com/playlist/own?pt=fakeinvitetoken0123456789abcdef"
    )));
    assert_eq!(lab.app().toasts.shown().last().map(|t| &t.text), Some(&Message::LinkCopied));

    // 2. Header + circle (95863) also invites collaborators without opening Edit details
    let mut lab = page("/playlist/own");
    click(&mut lab, "invite-circle");
    lab.wait(50);
    assert_eq!(lab.app().dialog, None);
    assert!(lab.effects().iter().any(|e| matches!(
        e,
        Effect::Copy(url) if url == "https://open.spotify.com/playlist/own?pt=fakeinvitetoken0123456789abcdef"
    )));

    // 3. Context menu item (M17) enabled online and copies link
    let mut lab = page("/playlist/own");
    click(&mut lab, "more-button");
    click(&mut lab, "menu-item: Invite collaborators");
    lab.wait(50);
    assert!(lab.effects().iter().any(|e| matches!(
        e,
        Effect::Copy(url) if url == "https://open.spotify.com/playlist/own?pt=fakeinvitetoken0123456789abcdef"
    )));
    assert_eq!(lab.app().toasts.shown().last().map(|t| &t.text), Some(&Message::LinkCopied));

    // 4. Context menu item (M17) disabled when offline
    let mut lab = page("/playlist/own");
    lab.event(Event::Online(false));
    click(&mut lab, "more-button");
    click(&mut lab, "menu-item: Invite collaborators");
    lab.wait(50);
    assert!(!lab.effects().iter().any(|e| matches!(e, Effect::InviteCollaborators(_))));
}

#[test]
fn m23_audiobook_mark_as_finished_and_report() {
    let mut lab = page("/show/book");
    click(&mut lab, "more-button");
    click(&mut lab, "menu-item: Mark as finished");
    lab.wait(50);
    let book = Uri::audiobook("book");
    assert!(lab.effects().iter().any(|e| matches!(
        e,
        Effect::Change(gravify_state::Change::Played { episode, to: true }) if *episode == book
    )));
    assert_eq!(lab.app().store.played.get(&book), Some(true));

    // Menu now offers Mark as not started, and Report opens the abuse report page for spotify:show:book
    click(&mut lab, "more-button");
    lab.find(&name("menu-item: Mark as not started")).unwrap();
    click(&mut lab, "menu-item: Report");
    lab.wait(50);
    assert!(lab.effects().iter().any(|e| matches!(
        e,
        Effect::OpenUrl(url) if url.starts_with("https://support.spotify.com/abuse/?uri=spotify%3Ashow%3Abook&")
    )));
}

#[test]
fn report_entries_match_official_client_surfaces() {
    // Artist: enabled online
    let mut lab = page("/artist/demo");
    click(&mut lab, "more-button");
    click(&mut lab, "menu-item: Report");
    lab.wait(50);
    assert!(lab.effects().iter().any(|e| matches!(
        e,
        Effect::OpenUrl(url) if url.starts_with("https://support.spotify.com/abuse/?uri=spotify%3Aartist%3Ademo&")
    )));

    // Author: enabled online (enableReportAudiobookAuthors = true)
    let mut lab = page("/author/writer");
    click(&mut lab, "more-button");
    click(&mut lab, "menu-item: Report");
    lab.wait(50);
    assert!(lab.effects().iter().any(|e| matches!(
        e,
        Effect::OpenUrl(url) if url.starts_with("https://support.spotify.com/abuse/?uri=spotify%3Aauthor%3Awriter&")
    )));

    // Foreign playlist with canAbuseReport: enabled online
    let mut lab = page("/playlist/public");
    click(&mut lab, "more-button");
    click(&mut lab, "menu-item: Report");
    lab.wait(50);
    assert!(lab.effects().iter().any(|e| matches!(
        e,
        Effect::OpenUrl(url) if url.starts_with("https://support.spotify.com/abuse/?uri=spotify%3Aplaylist%3Apublic&")
    )));

    // Foreign editorial playlist without canAbuseReport: Report is disabled (no OpenUrl)
    let mut lab = page("/playlist/row-audit");
    click(&mut lab, "more-button");
    click(&mut lab, "menu-item: Report");
    lab.wait(50);
    assert!(!lab.effects().iter().any(|e| matches!(e, Effect::OpenUrl(_))));

    // Album and Show: Report is not shown under live flags
    for path in ["/album/demo", "/show/demo"] {
        let mut lab = page(path);
        click(&mut lab, "more-button");
        assert!(lab.find(&name("menu-item: Report")).is_err(), "{path} should not show Report");
    }
}

#[test]
fn artist_you_liked_loads_via_artist_saved_query_and_opens_saved_subpage() {
    let mut lab = page("/artist/late-saved");
    let artist = Uri::artist("late-saved");
    // ArtistDetails for late-saved has empty saved_tracks/saved_releases, so You Liked must come from Query::ArtistSaved.
    assert!(lab.requests().iter().any(|q| matches!(q, gravify_state::Query::ArtistSaved(u) if *u == artist)));
    assert!(lab.app().store.artists.view(&artist).ready().unwrap().saved_tracks.is_empty());
    let saved = lab.app().store.artist_saved.view(&artist).ready().unwrap();
    assert_eq!((saved.tracks.len(), saved.releases.len()), (3, 2));

    // Scroll until the You Liked card is visible and click it to open /artist/late-saved/saved.
    lab.step(&Step::Hover(name("main-view"))).unwrap();
    for _ in 0..20 {
        if lab.find(&name("saved-tracks-link")).is_ok() {
            break;
        }
        lab.step(&Step::Wheel(3.)).unwrap();
        lab.wait(300);
    }
    click(&mut lab, "saved-tracks-link");
    assert_eq!(lab.outcome().page, "/artist/late-saved/saved");
    assert!(lab.find(&name("tracklist-row")).is_ok());
    assert!(lab.find(&name("card")).is_ok());
}

#[test]
fn home_episode_cards_and_big_card_show_explicit_badge() {
    let mut lab = Lab::new(&Setup {
        page: "/home?facet=explicit-episodes".into(),
        width: 1280,
        height: 1100,
        ..Setup::default()
    })
    .unwrap();
    lab.wait(100);
    let badges: Vec<_> = lab.outcome().elements.into_iter().filter(|e| e.name == "explicit-badge").collect();
    // 2 explicit shelf episode cards (one with release_date, one without) + 1 explicit episode big card = 3 badges.
    assert_eq!(badges.len(), 3, "expected explicit badges on dated card, undated card, and big card");
    for b in &badges {
        assert_eq!((b.rect[2], b.rect[3]), (16., 16.));
    }
    maybe_save_png(&mut lab, "home-explicit.png");
}

#[test]
fn settings_explicit_content_shows_full_text_locked_title_and_search_matches() {
    let mut lab = page("/preferences");
    click(&mut lab, "settings-search-button");
    lab.step(&Step::Type("audiobooks".into())).unwrap();
    lab.wait(50);
    lab.find(&name("desktop.settings.explicitContentFilter")).unwrap();
    maybe_save_png(&mut lab, "settings-explicit.png");

    // Locked by Family plan manager: shows Family account title and matches "family account".
    let mut locked = page("/preferences");
    locked.event(Event::SettingsInfo(Box::new(gravify_state::settings::Info {
        explicit_locked: true,
        ..Default::default()
    })));
    click(&mut locked, "settings-search-button");
    locked.step(&Step::Type("family account".into())).unwrap();
    locked.wait(50);
    locked.find(&name("desktop.settings.explicitContentFilter")).unwrap();
    locked.find(&name("disabled:desktop.settings.explicitContentFilter")).unwrap();
    maybe_save_png(&mut locked, "settings-explicit-locked.png");
}

fn paused_page(path: &str) -> Lab {
    Lab::new(&Setup { page: path.into(), width: 1280, height: 900, playing: false, ..Setup::default() }).unwrap()
}

#[test]
fn pl6_a7_ar6_watch_feed_opens_navigates_saves_queues_and_closes() {
    use gravify_state::{Change, Command, Query};
    use gravify_ui::panel::VideoSource;

    // 1. Playlist (PL6): open Watch Feed, verify watchFeedEntity, Canvas demand while paused, controls & keys.
    let mut lab = paused_page("/playlist/small");
    click(&mut lab, "watch-feed-entity-button");
    lab.wait(100);
    let pl_feed = Uri::from_api("spotify:watch-feed:playlist:small").unwrap();
    assert!(lab.requests().iter().any(|q| matches!(q, Query::WatchFeed(u, 0) if *u == pl_feed)));
    lab.find(&name("watch-feed-overlay")).unwrap();
    lab.find(&name("watch-feed-card")).unwrap();
    assert!(lab.video().animate_while_paused, "watch feed must animate Canvas while main player is paused");
    assert!(matches!(lab.video().wanted, Some(VideoSource::Canvas(ref u)) if u.contains("/watch-feed/0.mp4")));
    maybe_save_png(&mut lab, "watch-feed.png");

    // Step to next card via keyboard Down, then back via Up, and also via buttons.
    key(&mut lab, "Down");
    lab.wait(50);
    assert!(matches!(lab.video().wanted, Some(VideoSource::Canvas(ref u)) if u.contains("/watch-feed/1.mp4")));
    // Odd card (index 1) has explicit=true, so explicit-badge is shown.
    lab.find(&name("explicit-badge")).unwrap();
    click(&mut lab, "watch-feed-previous-button");
    lab.wait(50);
    assert!(matches!(lab.video().wanted, Some(VideoSource::Canvas(ref u)) if u.contains("/watch-feed/0.mp4")));
    click(&mut lab, "watch-feed-next-button");
    lab.wait(50);
    assert!(matches!(lab.video().wanted, Some(VideoSource::Canvas(ref u)) if u.contains("/watch-feed/1.mp4")));
    key(&mut lab, "Up");
    lab.wait(50);
    assert!(matches!(lab.video().wanted, Some(VideoSource::Canvas(ref u)) if u.contains("/watch-feed/0.mp4")));

    // Save via Left key, Queue via Right key, Copy link via button, Shortcuts card via help button.
    key(&mut lab, "Left");
    lab.wait(50);
    assert!(lab.effects().iter().any(|e| matches!(e, Effect::Change(Change::Save { .. }))));
    key(&mut lab, "Right");
    lab.wait(50);
    assert!(lab.effects().iter().any(|e| matches!(e, Effect::Player(Command::AddToQueue(_)))));
    click(&mut lab, "watch-feed-copy-button");
    lab.wait(50);
    assert!(lab
        .effects()
        .iter()
        .any(|e| matches!(e, Effect::Copy(url) if url.starts_with("https://open.spotify.com/track/"))));
    click(&mut lab, "watch-feed-shortcuts-button");
    lab.wait(50);
    lab.find(&name("watch-feed-shortcuts-card")).unwrap();

    // Nothing played by the main player.
    assert!(!lab.app().player.is_playing.get());
    assert!(!lab.effects().iter().any(|e| matches!(
        e,
        Effect::Player(Command::PlayContext { .. } | Command::PlayItems { .. } | Command::Resume)
    )));

    // Escape closes the overlay.
    key(&mut lab, "Escape");
    lab.wait(800);
    assert!(lab.find(&name("watch-feed-overlay")).is_err());

    // 2. Album (A7): opens watchFeedEntity and closes via Close button.
    let mut lab = paused_page("/album/x");
    click(&mut lab, "watch-feed-entity-button");
    lab.wait(100);
    let al_feed = Uri::from_api("spotify:watch-feed:album:x").unwrap();
    assert!(lab.requests().iter().any(|q| matches!(q, Query::WatchFeed(u, 0) if *u == al_feed)));
    lab.find(&name("watch-feed-overlay")).unwrap();
    click(&mut lab, "watch-feed-close-button");
    lab.wait(800);
    assert!(lab.find(&name("watch-feed-overlay")).is_err());

    // 3. Artist (AR6): opens watchFeedEntity and clicking the track link navigates & closes.
    let mut lab = paused_page("/artist/demo");
    click(&mut lab, "watch-feed-entity-button");
    lab.wait(100);
    let ar_feed = Uri::from_api("spotify:watch-feed:artist:demo").unwrap();
    assert!(lab.requests().iter().any(|q| matches!(q, Query::WatchFeed(u, 0) if *u == ar_feed)));
    lab.find(&name("watch-feed-overlay")).unwrap();
    click(&mut lab, "watch-feed-track-link");
    lab.wait(50);
    assert!(lab.find(&name("watch-feed-overlay")).is_err());
    assert_ne!(lab.outcome().page, "/artist/demo");
}

#[test]
fn c22_and_c20_home_watch_and_preview_animate_canvas_while_paused() {
    use gravify_state::{Answer, Canvas, Change, Command, Query};
    use gravify_ui::panel::VideoSource;

    // C22: Home watch card viewer saves with Left, queues with Right, animates Canvas while paused.
    let mut lab = paused_page("/home?facet=watch");
    click(&mut lab, "watch-card");
    lab.wait(100);
    lab.find(&name("watch-overlay")).unwrap();
    // Hold fake answers while stepping to the next watch item so we can deliver a Canvas URL to the waiting query.
    let second_uri = lab.app().store.home.view(&Some("watch".into())).ready().unwrap().sections[0].items[1].uri.clone();
    lab.hold_answers(true);
    key(&mut lab, "Down");
    lab.wait(50);
    lab.event(Event::Answer(
        Query::Canvas(second_uri),
        Ok(Answer::Canvas(Some(Canvas {
            url: "https://example.invalid/home-watch.mp4".into(),
            poster: Default::default(),
        }))),
    ));
    lab.hold_answers(false);
    assert!(lab.video().animate_while_paused);
    assert!(matches!(lab.video().wanted, Some(VideoSource::Canvas(ref u)) if u.contains("home-watch.mp4")));
    key(&mut lab, "Left");
    lab.wait(50);
    assert!(lab.effects().iter().any(|e| matches!(e, Effect::Change(Change::Save { .. }))));
    key(&mut lab, "Right");
    lab.wait(50);
    assert!(lab.effects().iter().any(|e| matches!(e, Effect::Player(Command::AddToQueue(_)))));
    assert!(!lab.app().player.is_playing.get());
    assert!(!lab.effects().iter().any(|e| matches!(
        e,
        Effect::Player(Command::PlayContext { .. } | Command::PlayItems { .. } | Command::Resume)
    )));

    // C20: Home big card preview requests Canvas animation while main player stays paused.
    let mut lab = paused_page("/home?facet=preview");
    lab.step(&Step::Hover(name("feed-preview"))).unwrap();
    lab.wait(100);
    lab.find(&name("feed-preview-active")).unwrap();
    assert!(lab.video().animate_while_paused);
    assert!(matches!(lab.video().wanted, Some(VideoSource::Canvas(_))));
    assert!(!lab.app().player.is_playing.get());
}

/// How often the viewers wrote something or added to the queue.
fn writes(lab: &Lab) -> usize {
    use gravify_state::{Change, Command};
    let write = |e: &&Effect| matches!(e, Effect::Change(Change::Save { .. }) | Effect::Player(Command::AddToQueue(_)));
    lab.effects().iter().filter(write).count()
}

fn clip(lab: &mut Lab) -> String {
    match &lab.video().wanted {
        Some(gravify_ui::panel::VideoSource::Canvas(url)) => url.to_string(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_keys_of_a_viewer_belong_to_the_search_field_while_it_is_typed_in() {
    let mut lab = paused_page("/playlist/small");
    click(&mut lab, "watch-feed-entity-button");
    lab.wait(600);
    let (first, before) = (clip(&mut lab), writes(&lab));
    click(&mut lab, "search-input");
    lab.step(&Step::Type("rain".into())).unwrap();
    for k in ["Left", "Right", "Down", "Escape"] {
        key(&mut lab, k);
        lab.wait(50);
    }
    assert_eq!(writes(&lab), before, "typing wrote to the library or the queue");
    lab.find(&name("watch-feed-overlay")).unwrap();
    assert_eq!(clip(&mut lab), first);
}

#[test]
fn the_keys_of_a_viewer_count_once_and_without_modifiers() {
    for (path, open) in [("/playlist/small", "watch-feed-entity-button"), ("/home?facet=watch", "watch-card")] {
        let mut lab = paused_page(path);
        click(&mut lab, open);
        lab.wait(600);
        let before = writes(&lab);
        for k in ["ctrl+Left", "shift+Left", "ctrl+Right", "shift+Right"] {
            key(&mut lab, k);
        }
        for k in ["Left", "Right", "Left", "Right"] {
            lab.step(&Step::Repeat(k.into())).unwrap();
        }
        assert_eq!(writes(&lab), before, "{path}");
        key(&mut lab, "Left");
        key(&mut lab, "Right");
        assert_eq!(writes(&lab), before + 2, "{path}");
    }
}

#[test]
fn a_viewer_does_not_save_before_it_knows_what_is_saved() {
    let mut lab = Lab::new(&Setup {
        page: "/home?facet=watch".into(),
        width: 1280,
        height: 900,
        playing: false,
        ..Setup::default()
    })
    .unwrap();
    lab.hold_answers(true);
    click(&mut lab, "watch-card");
    lab.wait(600);
    let before = writes(&lab);
    key(&mut lab, "Left");
    // What was asked for meanwhile goes out now.
    lab.hold_answers(false);
    lab.wait(50);
    assert_eq!(writes(&lab), before);
}

#[test]
fn a_viewer_has_no_button_for_a_sound_that_does_not_exist() {
    let mut lab = paused_page("/playlist/small");
    click(&mut lab, "watch-feed-entity-button");
    lab.wait(600);
    assert!(lab.find(&name("watch-feed-mute-button")).is_err());
    let mut lab = paused_page("/home?facet=watch");
    click(&mut lab, "watch-card");
    lab.wait(600);
    assert!(lab.find(&name("watch-mute")).is_err());
}

#[test]
fn a_page_stays_where_it_was_below_a_viewer() {
    let mut lab =
        Lab::new(&Setup { page: "/playlist/own".into(), width: 1280, height: 700, ..Setup::default() }).unwrap();
    lab.step(&Step::Hover(name("main-view"))).unwrap();
    lab.step(&Step::Wheel(1.)).unwrap();
    lab.wait(1000);
    let top = lab.app().scroll_top;
    assert!(top > 50., "{top}");
    click(&mut lab, "watch-feed-entity-button");
    lab.wait(1000);
    assert_eq!(lab.app().scroll_top, top);
    // Longer than the state of a page is kept that is not drawn.
    lab.wait(45_000);
    key(&mut lab, "Escape");
    lab.wait(1000);
    assert!(lab.find(&name("watch-feed-overlay")).is_err());
    assert_eq!(lab.app().scroll_top, top);
}

#[test]
fn inviting_twice_makes_one_link() {
    let mut lab = page("/playlist/own");
    lab.hold_answers(true);
    click(&mut lab, "invite-button");
    click(&mut lab, "invite-button");
    click(&mut lab, "invite-circle");
    lab.hold_answers(false);
    lab.wait(50);
    let grants = lab.effects().iter().filter(|e| matches!(e, Effect::InviteCollaborators(_))).count();
    assert_eq!(grants, 1);
}

#[test]
fn liked_songs_that_come_late_do_not_make_the_page_of_an_artist_jump() {
    use gravify_state::{Action, Answer, Query, Route};
    let artist = Uri::artist("late-saved");
    let known = page("/artist/late-saved");
    let store = &known.app().store;
    let details = store.artists.view(&artist).ready().unwrap().clone();
    let full = store.artist_saved.view(&artist).ready().unwrap().clone();

    let mut lab = Lab::new(&Setup { page: "/home".into(), width: 1440, height: 1200, ..Setup::default() }).unwrap();
    lab.hold_answers(true);
    lab.act(Action::Go(Route::of(&artist).unwrap().into()));
    lab.event(Event::Answer(Query::Artist(artist.clone()), Ok(Answer::ArtistDetails(Box::new(details)))));
    lab.wait(1500);
    assert!(lab.find(&name("saved-tracks-link")).is_err());
    let before = lab.places("artist-pick", 1)[0].expect("the pick of the artist is on the screen");
    lab.receive(Event::Answer(Query::ArtistSaved(artist), Ok(Answer::ArtistSaved(Box::new(full)))));
    let way = lab.places("artist-pick", 60);
    let last = way[59].unwrap();
    let far = |a: [f32; 4], b: [f32; 4]| (a[0] - b[0]).abs() + (a[1] - b[1]).abs();
    assert!(far(before, last) > 50., "it has to make room: {before:?} {last:?}");
    let mut at = before;
    for (i, place) in way.iter().enumerate() {
        let place = place.unwrap_or_else(|| panic!("the pick is gone in frame {i}"));
        assert!(far(at, place) < far(before, last) / 2., "frame {i} jumps from {at:?} to {place:?}");
        at = place;
    }
    lab.find(&name("saved-tracks-link")).unwrap();
}

#[test]
fn a_viewer_does_not_keep_the_tooltip_of_the_button_that_opened_it() {
    let mut lab = paused_page("/playlist/small");
    // Faster than the tooltip, which would come while the pointer rests above the viewer.
    click(&mut lab, "watch-feed-entity-button");
    let tips = lab.places("hover-or-focus-tooltip", 120);
    lab.find(&name("watch-feed-overlay")).unwrap();
    assert_eq!(tips.iter().position(Option::is_some), None);
}

#[test]
fn the_page_below_a_viewer_takes_clicks_as_soon_as_it_closes() {
    let mut lab = page("/playlist/own");
    click(&mut lab, "watch-feed-entity-button");
    lab.wait(1000);
    key(&mut lab, "Escape");
    lab.find(&name("watch-feed-overlay")).expect("it is still on its way back");
    click(&mut lab, "invite-button");
    assert!(lab.effects().iter().any(|e| matches!(e, Effect::InviteCollaborators(_))));
}
