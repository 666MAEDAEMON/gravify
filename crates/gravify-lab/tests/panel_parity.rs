//! The control numbers refer to the interaction parity table.
use gravify_lab::{fake, fonts_dir, Lab, Setup, Step, Target};
use gravify_model::{Episode, PlaylistItemContent, Uri, UriKind};
use gravify_state::settings::{Link, Output};
use gravify_state::{
    player::Playing, Action, Chapter, Command, Device, DeviceFeatures, DeviceRequest, DeviceStatus, Dialog, Effect,
    Event, Incarnation, Message, NowPlaying, PlayingKind, RightPanel, Route,
};
use std::collections::HashMap;
use std::sync::Arc;

fn panel(right: RightPanel) -> Lab {
    Lab::new(&Setup { page: "/album/x".into(), right: Some(right), ..Default::default() }).unwrap()
}
fn name(s: &str) -> Target {
    Target::Name(s.into())
}
fn click(l: &mut Lab, s: &str) {
    l.step(&Step::Click(name(s))).unwrap();
}
fn hover(l: &mut Lab, s: &str) {
    l.step(&Step::Hover(name(s))).unwrap();
}
fn seen(l: &Lab, s: &str) -> bool {
    l.find(&name(s)).is_ok()
}
fn key(l: &mut Lab, s: &str) {
    l.step(&Step::Key(s.into())).unwrap();
}

#[test]
fn v1_hide_transfers_keyboard_focus() {
    let mut l = panel(RightPanel::NowPlaying);
    click(&mut l, "close-panel");
    assert!(seen(&l, "npv-peek-focused"));
    key(&mut l, "Enter");
    assert!(seen(&l, "npv-title"));
}
#[test]
fn v2_peek_opens_now_playing() {
    let mut l = Lab::new(&Setup::default()).unwrap();
    hover(&mut l, "NPV_PEEK_EXPAND_BUTTON");
    assert!(seen(&l, "npv-peek-icon"));
    click(&mut l, "NPV_PEEK_EXPAND_BUTTON");
    assert!(seen(&l, "npv-title"));
}
/// The edge of the closed panel is always there. It slides out by 12 px below the pointer.
#[test]
fn the_edge_of_the_closed_panel_slides_out_under_the_pointer() {
    let mut l = Lab::new(&Setup { width: 1440, height: 900, ..Setup::default() }).unwrap();
    let edge = |l: &Lab| {
        let find = |name: &str| l.outcome().elements.iter().find(|e| e.name == name).unwrap().rect;
        (find("npv-peek"), find("npv-peek-icon"), find("main-view"))
    };
    let (strip, icon, main) = edge(&l);
    assert_eq!([strip[0], strip[0] + strip[2]], [main[0] + main[2] + 8., 1440.]);
    assert_eq!([icon[0] + 16., icon[1] + 16.], [strip[0] + 20., strip[1] + strip[3] / 2.]);
    hover(&mut l, "NPV_PEEK_EXPAND_BUTTON");
    l.wait(700);
    let (out, icon, _) = edge(&l);
    assert_eq!([out[0], out[2]], [strip[0] - 12., strip[2] + 12.]);
    assert_eq!(icon[0] + 16., out[0] + 26.);
    l.step(&Step::Hover(name("main-view"))).unwrap();
    l.wait(700);
    assert_eq!(edge(&l).0, strip);
}

#[test]
fn v15_video_title_opens_first_artist() {
    let mut l = panel(RightPanel::NowPlaying);
    let mut p = fake::playing();
    std::sync::Arc::make_mut(p.playing.as_mut().unwrap()).kind = PlayingKind::Video;
    let artist = p.playing.as_ref().unwrap().item.as_track().unwrap().artists[0].uri.clone();
    l.event(Event::Player(Box::new(p)));
    click(&mut l, "npv-title");
    assert_eq!(Some(l.app().page().route.clone()), Route::of(&artist));
}
fn episode(is_chapter: bool) -> Lab {
    let mut l = panel(RightPanel::NowPlaying);
    let mut p = fake::playing();
    let episode = Episode {
        uri: Uri::episode("story"),
        name: "Story".into(),
        show_uri: Some(Uri::show("book")),
        is_chapter,
        playable: true,
        ..Default::default()
    };
    p.playing = Some(
        Playing { uid: "part".into(), kind: PlayingKind::Audio, item: PlaylistItemContent::Episode(Box::new(episode)) }
            .into(),
    );
    l.event(Event::Player(Box::new(p)));
    if !is_chapter {
        l.seed_now_playing(NowPlaying {
            chapters: vec![Chapter { title: "Part".into(), start_ms: 15000 }],
            ..Default::default()
        });
    }
    l
}
#[test]
fn v17_chapter_title_opens_book() {
    let mut l = episode(true);
    click(&mut l, "npv-title");
    assert_eq!(l.app().page().route, Route::Show("book".into()));
}
#[test]
fn v20_long_title_moves_instead_of_opening_a_tooltip() {
    let mut l = panel(RightPanel::NowPlaying);
    hover(&mut l, "npv-title");
    l.wait(1150);
    assert!(seen(&l, "npv-marquee"));
    assert!(!seen(&l, "hover-or-focus-tooltip"));
    hover(&mut l, "npv-expand");
    assert!(!seen(&l, "npv-marquee"));
}
#[test]
fn a_line_that_is_too_long_ends_where_the_client_cuts_it() {
    let long: Arc<str> = "M".repeat(80).into();
    let mut l = panel(RightPanel::NowPlaying);
    let mut report = fake::playing();
    let mut playing = report.playing.as_deref().unwrap().clone();
    let PlaylistItemContent::Track(track) = &mut playing.item else { panic!("a song plays") };
    track.name = Arc::clone(&long);
    track.artists = [gravify_model::ArtistRef { uri: Uri::artist("a"), name: Arc::clone(&long) }].into();
    report.playing = Some(Arc::new(playing));
    report.context.as_mut().unwrap().name = long;
    l.event(Event::Player(Box::new(report)));
    l.step(&Step::Hover(Target::At(4., 4.))).unwrap();
    l.wait(600);
    let area = |name: &str| l.outcome().elements.into_iter().find(|e| e.name == name).unwrap().rect;
    let (title, header, add, side) = (area("npv-title"), area("npv-context"), area("npv-save"), area("right-sidebar"));
    let bytes = l.png().unwrap();
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes)).read_info().unwrap();
    let mut data = vec![0; reader.output_buffer_size()];
    let across = reader.next_frame(&mut data).unwrap().width as usize;
    // The last column with ink before `limit`, over the height of a line.
    let end = |top: f32, height: f32, limit: f32| {
        let value = |x: usize, y: usize| data[(y * across + x) * 4];
        let rows = top as usize..(top + height) as usize;
        let ground = value(limit as usize - 1, top as usize);
        (0..limit as usize).rev().find(|&x| rows.clone().any(|y| value(x, y) > ground + 12)).unwrap() as f32
    };
    // 24 px before the icon of the add button for the title and the names, 16 px before the edge of the panel for the
    // context. The mark of the button is what can be pressed, 8 px more than the icon at each side.
    let icon = add[0] + 8.;
    for (what, last, want) in [
        ("title", end(title[1], title[3], add[0]), icon - 25.),
        ("names", end(title[1] + 31., 18., add[0]), icon - 25.),
        ("context", end(header[1], header[3], side[0] + side[2]), side[0] + side[2] - 17.),
    ] {
        // In another font the letters fill the line less well, but there is no room left for one more "M".
        let gap = if fonts_dir().is_some() { 2. } else { 24. };
        assert!((want - gap..=want).contains(&last), "{what} ends at {last}, not {want}");
    }
}
#[test]
fn v26_chapters_pill_opens_episode_tab() {
    let mut l = episode(false);
    click(&mut l, "npv-chapters");
    assert_eq!(l.app().page().route, Route::Episode("story".into()));
    assert_eq!(l.app().page().param("episodeTab"), Some("chapters"));
}
#[test]
fn v30_related_video_plays_and_opens() {
    let mut l = panel(RightPanel::NowPlaying);
    l.song_panels();
    hover(&mut l, "npv-related");
    click(&mut l, "npv-related-play");
    assert!(l.effects().iter().any(|e| matches!(e, Effect::Player(Command::PlayItems { .. }))));
    click(&mut l, "npv-related");
    assert!(matches!(l.app().page().route, Route::Album(_)), "a song leads to its album");
}
#[test]
fn v35_chapter_seeks_and_resumes() {
    let mut l = episode(false);
    click(&mut l, "npv-chapter");
    assert!(l.effects().ends_with(&[Effect::Player(Command::SeekTo(15000)), Effect::Player(Command::Resume)]));
}
#[test]
fn q15_cut_off_title_waits_one_second() {
    let mut l = panel(RightPanel::Queue);
    hover(&mut l, "queue-title");
    l.wait(600);
    assert!(!seen(&l, "hover-or-focus-tooltip"));
    l.wait(500);
    assert!(seen(&l, "hover-or-focus-tooltip"));
}
#[test]
fn q24_sidebar_album_dropped_on_now_playing_appends() {
    let mut l = panel(RightPanel::Queue);
    l.step(&Step::Drag(name("library-item#4"), name("queue-row"))).unwrap();
    assert!(l.effects().iter().any(
        |e| matches!(e,Effect::Player(Command::AddToQueue(items)) if items.len()==1 && items[0].kind()==UriKind::Album)
    ));
}
#[test]
fn q26_dismissing_the_queue_banner_saves_and_explains() {
    let mut l = panel(RightPanel::Queue);
    click(&mut l, "dismiss-jam");
    assert!(l.app().panels.save().jam_dismissed[0]);
    assert_eq!(l.app().toasts.shown()[0].text, Message::Jam(gravify_state::jam::Notice::Dismissed));
    assert!(seen(&l, "snackbar"));
}
fn devices(d: Device, features: HashMap<Arc<str>, DeviceFeatures>) -> Lab {
    let mut l = panel(RightPanel::Devices);
    l.event(Event::Devices(
        [
            Device { local: true, id: "local".into(), name: "Here".into(), ..Default::default() },
            Device { id: "cluster_room".into(), name: "Room".into(), ..d },
        ]
        .into(),
    ));
    l.event(Event::DeviceFeatures(features));
    l
}
#[test]
fn d4_restriction_explains_without_transferring() {
    let mut l = devices(Device { restricted: true, ..Default::default() }, HashMap::new());
    click(&mut l, "device-picker-row");
    assert_eq!(l.app().dialog, Some(Dialog::RestrictedDevice));
    assert!(seen(&l, "Got it"));
    assert!(l.effects().is_empty());
}
#[test]
fn d5_status_gives_the_reason() {
    let mut l = devices(
        Default::default(),
        [(
            "cluster_room".into(),
            DeviceFeatures { status: Some(DeviceStatus::UnsupportedVersion), ..Default::default() },
        )]
        .into(),
    );
    hover(&mut l, "device-picker-row");
    assert!(seen(&l, "No longer works with Spotify"));
    click(&mut l, "device-picker-row");
    assert!(l.effects().is_empty());
}
#[test]
fn d7_choose_connection_and_log_out() {
    let mut l = devices(
        Device { other_network: true, ..Default::default() },
        [(
            "cluster_room".into(),
            DeviceFeatures { supports_logout: true, preferred: Some(Incarnation::Auto), ..Default::default() },
        )]
        .into(),
    );
    // The button is there only under the pointer. The ways to connect stand in the same menu.
    assert!(!seen(&l, "device-more"));
    hover(&mut l, "device-picker-row");
    click(&mut l, "device-more");
    click(&mut l, "menu-item: Google Cast");
    assert_eq!(
        l.take_device_request(),
        Some(DeviceRequest::Prefer { device: "room".into(), incarnation: Incarnation::Cast })
    );
    l.step(&Step::RightClick(name("device-picker-row"))).unwrap();
    click(&mut l, "menu-item: Log out of this device");
    assert_eq!(l.take_device_request(), Some(DeviceRequest::Logout("cluster_room".into())));
}
#[test]
fn p62_connect_bar_changes_when_connected() {
    let mut l = devices(Device { connecting: true, ..Default::default() }, HashMap::new());
    assert!(seen(&l, "connect-bar-connecting"));
    l.event(Event::Devices(
        [Device { id: "room".into(), name: "Room".into(), active: true, ..Default::default() }].into(),
    ));
    assert!(seen(&l, "connect-bar-connected"));
}
#[test]
fn f10_empty_activity_opens_the_highlighted_switch() {
    let mut l = panel(RightPanel::FriendActivity);
    l.seed_empty_activity();
    assert!(l.app().settings.publish_listening_activity);
    click(&mut l, "Settings");
    assert_eq!(l.app().page().param("highlight"), Some("publish_listening_activity"));
    // The longest smooth scroll takes 1.5 seconds.
    l.wait(1550);
    click(&mut l, "desktop.settings.shareListeningActivityInChats");
    assert!(!l.app().settings.publish_listening_activity);
}
#[test]
fn y11_cinema_uses_the_player_title_and_artist_links() {
    for mark in ["cinema-title", "cinema-artist-link"] {
        let mut l = panel(RightPanel::NowPlaying);
        hover(&mut l, "cover-art-slot");
        click(&mut l, "npv-expand");
        l.step(&Step::RightClick(name(mark))).unwrap();
        assert!(seen(&l, "context-menu"));
        key(&mut l, "Escape");
        click(&mut l, mark);
        assert!(!seen(&l, "cinema-player"));
        if mark == "cinema-title" {
            assert!(matches!(l.app().page().route, Route::Album(_)));
        } else {
            assert!(matches!(l.app().page().route, Route::Artist(..)));
        }
    }
}

#[test]
fn v30_concert_and_merch_open_real_destinations() {
    let mut l = panel(RightPanel::NowPlaying);
    let uri = l.app().player.playing.as_ref().unwrap().item.uri().clone();
    l.seed_lyrics(uri, Err(gravify_state::Failure::NotFound));
    let product = Uri::parse("spotify:merch:shirt").unwrap();
    let card = |uri| gravify_model::EntityCard { uri, ..Default::default() };
    l.seed_now_playing(NowPlaying {
        tour: Some(gravify_model::OnTour { artist: Uri::artist("act"), concerts: fake::evenings(1), total: 1 }),
        merch: vec![card(product.clone())],
        merch_links: [(product, "https://example.invalid/shirt".into())].into(),
        ..Default::default()
    });
    hover(&mut l, "cover-art-slot");
    l.step(&Step::Wheel(30.)).unwrap();
    l.wait(700);
    click(&mut l, "npv-related");
    assert!(l.effects().contains(&Effect::OpenUrl("https://example.invalid/shirt".into())));
    click(&mut l, "concert");
    assert_eq!(l.outcome().page, "/concert/0");
    assert!(!l.effects().contains(&Effect::OpenUrl("https://open.spotify.com/concert/0".into())));
}

#[test]
fn v31_the_artist_card_opens_the_whole_text_over_the_page() {
    let mut l = panel(RightPanel::NowPlaying);
    let page = l.app().page().route.clone();
    hover(&mut l, "npv-title");
    for _ in 0..20 {
        if seen(&l, "npv-follow") {
            break;
        }
        l.step(&Step::Wheel(2.)).unwrap();
    }
    click(&mut l, "About the artist");
    assert!(seen(&l, "artist-about"));
    assert_eq!(l.app().page().route, page);
    key(&mut l, "Escape");
    l.wait(400);
    assert!(!seen(&l, "artist-about"));
}

#[test]
fn d8_the_sound_outputs_of_the_computer_are_not_in_the_list() {
    let mut l = devices(Device { active: true, local: true, ..Default::default() }, HashMap::new());
    let output = |id: &str, usual, link, headphones| Output {
        id: id.into(),
        name: format!("Output {id}"),
        available: true,
        usual,
        link,
        headphones,
    };
    let two = |link, headphones| {
        Event::Outputs(vec![output("a", true, link, headphones), output("b", false, Link::Display, false)])
    };
    for (link, headphones, title, below) in [
        (Link::BuiltIn, false, "This computer", false),
        (Link::BuiltIn, true, "Wired Connection", false),
        (Link::Usb, false, "Wired Connection", false),
        (Link::Bluetooth, true, "Output a", true),
        (Link::Display, false, "This computer", false),
    ] {
        l.event(two(link, headphones));
        assert!(seen(&l, title), "{link:?}");
        assert_eq!(below, title != "This computer" && seen(&l, "This computer"), "{link:?}");
        assert!(!seen(&l, "system-audio-output") && !seen(&l, "Output b"));
        assert!(seen(&l, "Start a Jam"));
    }
    // The pill of the Jam begins where the device icon does.
    let left = |name: &str| l.outcome().elements.into_iter().find(|e| e.name == name).unwrap().rect[0];
    assert!((left("Start a Jam") - left("device-icon")).abs() < 0.1);
}

#[test]
fn the_rows_of_the_devices_have_the_official_measures() {
    let device = |id: &str, kind: &str, used| Device {
        id: id.into(),
        name: id.into(),
        kind: kind.into(),
        last_transfer_ms: used,
        ..Default::default()
    };
    let mut l = panel(RightPanel::Devices);
    let here = Device { local: true, active: true, id: "local".into(), ..Default::default() };
    let far = Device { other_network: true, ..device("far", "TV", None) };
    l.event(Event::Devices(
        [
            here,
            device("zeta", "SPEAKER", None),
            device("used", "SMARTPHONE", Some(5)),
            device("alpha", "CAST_AUDIO", None),
            far,
        ]
        .into(),
    ));
    let all = |l: &Lab, mark: &str| -> Vec<[f32; 4]> {
        l.outcome().elements.into_iter().filter(|e| e.name == mark).map(|e| e.rect).collect()
    };
    let rows = all(&l, "device-picker-row");
    assert_eq!(rows.len(), 4);
    let edge = all(&l, "right-sidebar")[0];
    // What was used last comes first, then the name counts.
    let tops = [rows[0][1], rows[1][1], rows[2][1]];
    assert!(tops.windows(2).all(|t| t[0] < t[1]), "{tops:?}");
    // 56 px, and 60 px with a line below the name.
    let heights = [rows[0][3], rows[1][3], rows[2][3]];
    assert_eq!(heights, [56., 60., 56.]);
    for row in &rows {
        assert_eq!((row[0], row[2]), (edge[0] + 8., edge[2] - 16.));
    }
    // The first icon belongs to the card of the current device.
    let (icon, title) = (all(&l, "device-icon")[1], all(&l, "device-name")[0]);
    assert_eq!((icon[0], icon[1], icon[2]), (rows[0][0] + 12., rows[0][1] + 16., 24.));
    assert_eq!((title[0], title[1]), (rows[0][0] + 48., rows[0][1] + 16.));
    let cast = all(&l, "Google Cast")[0];
    assert_eq!((cast[0], cast[1]), (rows[1][0] + 48. + 20., rows[1][1] + 32.));
    // The heading of the other networks has 16 px more above it, and 8 px below its line of 22 px.
    let heading = all(&l, "other-networks-heading")[0];
    assert_eq!((heading[1] - rows[2][1] - 56., rows[3][1] - heading[1]), (16., 30.));
    assert!(!seen(&l, "local-network-heading"));
}

#[test]
fn the_ground_of_a_device_grows_under_the_pointer() {
    let mut l = devices(Default::default(), HashMap::new());
    let row = l.outcome().elements.into_iter().find(|e| e.name == "device-picker-row").unwrap().rect;
    let at = |l: &mut Lab, x: f32| pixel(l, (row[0] + x) as usize, (row[1] + row[3] / 2.) as usize);
    assert_eq!(at(&mut l, 4.), [18; 3]);
    hover(&mut l, "device-picker-row");
    l.wait(200);
    assert_eq!(at(&mut l, 4.), [31; 3]);
    assert_eq!(at(&mut l, -2.), [18; 3]);
    l.step(&Step::MiddleClick(name("device-picker-header"))).unwrap();
    l.wait(300);
    assert_eq!(at(&mut l, 4.), [18; 3], "it goes back");
}

fn pixel(l: &mut Lab, x: usize, y: usize) -> [u8; 3] {
    let bytes = l.png().unwrap();
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes)).read_info().unwrap();
    let mut out = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut out).unwrap();
    let at = y * info.line_size + x * info.color_type.samples();
    [out[at], out[at + 1], out[at + 2]]
}

/// Numbers of the rows with the layout that the account has: three lines of 19 px beside a picture of 40 px.
#[test]
fn a_row_of_the_listening_activity_has_the_official_measures() {
    let mut l = panel(RightPanel::FriendActivity);
    l.act(Action::DragRight(420));
    l.wait(400);
    let marks = l.outcome().elements;
    let all = |mark: &str| -> Vec<[f32; 4]> { marks.iter().filter(|e| e.name == mark).map(|e| e.rect).collect() };
    let rows = all("buddy-feed-row");
    let edge = all("right-sidebar")[0];
    assert!(rows.len() > 2);
    assert_eq!((rows[0][0], rows[0][2]), (edge[0] + 16., edge[2] - 40.));
    // The playing sign makes the first line 1 px higher.
    let live = |r: &[f32; 4]| all("buddy-live").iter().any(|i| i[1] == r[1]);
    assert!(live(&rows[0]) && !live(&rows[2]));
    for pair in rows.windows(2) {
        assert_eq!(pair[0][3], if live(&pair[0]) { 58. } else { 57. });
        assert_eq!(pair[1][1] - pair[0][1], pair[0][3] + 24.);
    }
    // The banner has 16 px above it and below it.
    let banner = all("jam-banner")[0];
    assert_eq!((banner[0], banner[2]), (edge[0] + 16., edge[2] - 32.));
    assert_eq!((banner[3], rows[0][1] - banner[1] - banner[3]), (112., 16.));
    let close = all("dismiss-jam")[0];
    assert_eq!(close[0] + close[2] / 2., banner[0] + banner[2] - 27.);
    assert_eq!(close[1] + close[3] / 2., banner[1] + 28.);
    for (i, row) in rows.iter().enumerate() {
        let (picture, icon, text) = (all("buddy-play")[i], all("buddy-context-icon")[i], all("buddy-context")[i]);
        assert_eq!((picture[0], picture[1], picture[2]), (row[0], row[1] + 2., 40.));
        // 12 px of icon and 4 px of room.
        assert_eq!((icon[0], icon[2], text[0]), (row[0] + 52., 12., row[0] + 68.));
        let line = row[1] + row[3] - 19.;
        assert_eq!((icon[1] + 6., text[1]), (line + 8., line));
    }
    let (badge, live) = (all("buddy-badge")[0], all("buddy-live")[0]);
    let i = rows.iter().position(|r| (r[1]..r[1] + r[3]).contains(&badge[1])).unwrap();
    assert_eq!((badge[0], badge[1], badge[2]), (rows[i][0] + 32., rows[i][1] + 4., 8.));
    assert_eq!((live[0] + 16., live[1]), (rows[i][0] + rows[i][2], rows[i][1]));
    // The whole last line leads to the context, also behind its name.
    let last = rows[2];
    l.step(&Step::Click(Target::At(last[0] + last[2] - 4., last[1] + 46.))).unwrap();
    assert!(matches!(l.app().page().route, Route::Album(_) | Route::Playlist(_)));
}

#[test]
fn the_empty_listening_activity_has_people_of_48_px() {
    let mut l = panel(RightPanel::FriendActivity);
    l.seed_empty_activity();
    let people: Vec<_> =
        l.outcome().elements.into_iter().filter(|e| e.name == "buddy-feed-placeholder").map(|e| e.rect).collect();
    assert_eq!(people.len(), 3);
    assert_eq!((people[0][2], people[1][1] - people[0][1]), (48., 64.));
}

/// The rows of the window in which something changes inside `area`, given as left, top, width and height.
fn changed_rows(before: &[u8], after: &[u8], area: [f32; 4]) -> Vec<u32> {
    let read = |bytes: &[u8]| image::load_from_memory(bytes).unwrap().into_rgb8();
    let (a, b) = (read(before), read(after));
    let [x, y, w, h] = area.map(|v| v as u32);
    (y..y + h).filter(|y| (x..x + w).any(|x| a.get_pixel(x, *y) != b.get_pixel(x, *y))).collect()
}

#[test]
fn the_line_below_a_link_is_one_sharp_row() {
    let mut l = panel(RightPanel::FriendActivity);
    let area = l.outcome().elements.into_iter().find(|e| e.name == "buddy-context").unwrap().rect;
    // The row is lit wherever the pointer is on it. Beside the name nothing else answers.
    l.step(&Step::Hover(Target::At(area[0] + area[2], area[1] - 31.))).unwrap();
    l.wait(300);
    let before = l.png().unwrap();
    hover(&mut l, "buddy-context");
    l.wait(300);
    // This link keeps its ink, so only the line is new.
    assert_eq!(changed_rows(&before, &l.png().unwrap(), area).len(), 1);
}

#[test]
fn the_pill_of_the_jam_lights_up_and_keeps_its_size() {
    let mut l = panel(RightPanel::Devices);
    let [x, y, w, h] = l.outcome().elements.into_iter().find(|e| e.name == "Start a Jam").unwrap().rect;
    let before = l.png().unwrap();
    hover(&mut l, "Start a Jam");
    l.wait(400);
    let after = l.png().unwrap();
    assert!(changed_rows(&before, &after, [x + 20., y - 2., w - 40., 2.]).is_empty(), "above");
    assert!(changed_rows(&before, &after, [x + 20., y + h + 1., w - 40., 2.]).is_empty(), "below");
    assert!(!changed_rows(&before, &after, [x + 20., y + 3., w - 40., 3.]).is_empty(), "inside");
}

/// The answer has no pictures of concerts. They used to be cards with an empty picture.
#[test]
fn the_concerts_beside_a_song_have_their_day_and_lead_to_their_pages() {
    let tour = |total| {
        let mut l = panel(RightPanel::NowPlaying);
        let tour = gravify_model::OnTour { artist: Uri::artist("act"), concerts: fake::evenings(3), total };
        l.seed_now_playing(NowPlaying { tour: Some(tour), ..Default::default() });
        let uri = l.app().player.playing.as_ref().unwrap().item.uri().clone();
        l.seed_lyrics(uri, Err(gravify_state::Failure::NotFound));
        hover(&mut l, "cover-art-slot");
        l.step(&Step::Wheel(30.)).unwrap();
        l.wait(700);
        l
    };
    let mut l = tour(12);
    assert!(!seen(&l, "video-card-image"));
    click(&mut l, "npv-all-concerts");
    assert_eq!(l.outcome().page, "/artist/act/concerts");
    if let Some(to) = std::env::var_os("GRAVIFY_LAB_OUT") {
        std::fs::write(std::path::Path::new(&to).join("tour.png"), tour(12).png().unwrap()).unwrap();
    }
    let mut l = tour(3);
    assert!(!seen(&l, "npv-all-concerts"), "nothing more to show");
    click(&mut l, "concert#1");
    assert_eq!(l.outcome().page, "/concert/1");
}
