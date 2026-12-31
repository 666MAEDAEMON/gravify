use gravify_lab::{Lab, Setup, Step, Target};
use gravify_state::{Command, Effect, Route};

fn page(address: &str) -> Lab {
    Lab::new(&Setup { page: address.into(), ..Default::default() }).unwrap()
}
fn name(s: &str) -> Target {
    Target::Name(s.into())
}

#[test]
fn library_folder_menu_on_home_uses_the_shared_actions() {
    let mut lab = page("/");
    lab.step(&Step::Click(name("library-item#2"))).unwrap();
    lab.step(&Step::RightClick(name("Rename Folder"))).unwrap();
    lab.find(&name("menu-item: Rename")).unwrap();
}

#[test]
fn c7_home_facets_expand_and_collapse() {
    let mut lab = page("/");
    assert!(lab.find(&name("Following")).is_err());
    for (chip, facet) in [
        ("Music", Some("music-chip")),
        ("Following", Some("music-following-chip")),
        ("Following", Some("music-chip")),
        ("Music", None),
    ] {
        lab.step(&Step::Click(name(chip))).unwrap();
        assert_eq!(lab.app().page().param("facet"), facet);
    }
}

#[test]
fn c3_shortcuts_separate_play_menu_and_navigation() {
    let mut lab = page("/");
    let first = name("shortcut-background");
    lab.step(&Step::Hover(first.clone())).unwrap();
    lab.step(&Step::Click(name("play-button"))).unwrap();
    assert_eq!(lab.app().page().route, Route::Home);
    assert!(lab.effects().iter().any(|e| matches!(e, Effect::Player(Command::PlayContext { .. }))));
    lab.step(&Step::RightClick(first.clone())).unwrap();
    lab.find(&name("context-menu")).unwrap();
    lab.step(&Step::Key("Escape".into())).unwrap();
    lab.step(&Step::Click(first)).unwrap();
    assert!(matches!(lab.app().page().route, Route::Playlist(_)));
}

#[test]
fn x3_search_keeps_shelves_between_results_and_opens_the_matching_album() {
    let mut lab = page("/search/coast");
    let hero = lab.find(&name("mouse-only-link")).unwrap();
    let shelf = lab.find(&name("card-image")).unwrap();
    let song = lab.find(&name("mouse-only-link#1")).unwrap();
    assert!(hero.y < shelf.y && shelf.y < song.y);
    assert_eq!(hero.y, 180.);
    assert!(lab.find(&name("Videos")).is_err());
    lab.step(&Step::Click(name("mouse-only-link#1"))).unwrap();
    assert!(matches!(lab.app().page().route, Route::Album(_)));
    assert_eq!(lab.app().page().param("autoplay_ok"), Some("1"));
    assert!(lab.app().page().param("highlight").unwrap().starts_with("spotify:track:"));
    assert!(lab.effects().iter().any(|e| matches!(e, Effect::Player(Command::PlayItems { .. }))));
    assert!(lab.effects().iter().any(|e| matches!(e, Effect::Change(gravify_state::Change::RememberSearch(_)))));
}

#[test]
fn x2_category_changes_replace_history_and_page_while_scrolling() {
    let mut lab = page("/search/long");
    let entries = lab.app().history.len();
    lab.step(&Step::Click(name("Songs"))).unwrap();
    assert_eq!(lab.app().history.len(), entries);
    assert_eq!(lab.app().page().to_string(), "/search/long/tracks");
    lab.step(&Step::Hover(name("tracklist-row"))).unwrap();
    lab.step(&Step::Wheel(15.)).unwrap();
    lab.wait(400);
    let rows = &lab.app().store.search.view(&("long".into(), gravify_model::SearchTab::Tracks)).ready().unwrap().rows;
    assert_eq!(rows.len(), 10000);
    assert!(rows.loaded().any(|(i, _)| i >= 20));
    assert!(rows.loaded().count() < 100);
    lab.step(&Step::Click(name("search-chip-albums"))).unwrap();
    lab.find(&name("search-category-card-0")).unwrap();
    let tracks = &lab.app().store.search.view(&("long".into(), gravify_model::SearchTab::Tracks)).ready().unwrap().rows;
    assert!(tracks.loaded().all(|(i, _)| i < 40));
    lab.step(&Step::Click(name("search-chip-podcastAndEpisodes"))).unwrap();
    assert_eq!(lab.app().page().to_string(), "/search/long/podcastAndEpisodes");
    lab.find(&name("episode-card")).unwrap();
    lab.step(&Step::Click(name("Show all#1"))).unwrap();
    assert_eq!(lab.app().page().to_string(), "/search/long/episodes");
    assert!(lab.find(&name("Songs")).is_err());
    lab.find(&name("episode-card")).unwrap();
}

#[test]
fn x9_search_empty_and_literal_recent() {
    let mut lab = page("/search/empty/tracks");
    lab.find(&name("search-empty")).unwrap();
    lab.step(&Step::Click(name("See all"))).unwrap();
    assert_eq!(lab.app().page().to_string(), "/search/empty");
    lab.find(&name("search-empty")).unwrap();
    let recent = page("/search/recent");
    assert!(matches!(recent.app().page().route, Route::Search { .. }));
    recent.find(&name("mouse-only-link")).unwrap();
}

#[test]
fn x1_browse_tiles_have_no_player_or_context_menu() {
    let mut lab = page("/search");
    let tile = name("browse-category");
    lab.step(&Step::RightClick(tile.clone())).unwrap();
    assert!(lab.find(&name("context-menu")).is_err());
    let items = lab.outcome().elements;
    let tile_area = items.iter().find(|e| e.name == "browse-category").unwrap().rect;
    assert!((tile_area[2] / tile_area[3] - 16. / 9.).abs() < 0.001);
    let art = items.iter().find(|e| e.name == "browse-artwork").unwrap().rect;
    assert!(art[0] + art[2] > tile_area[0] + tile_area[2]);
    lab.step(&Step::Click(tile)).unwrap();
    assert_eq!(lab.app().page().to_string(), "/genre/fake0");
    assert!(!lab.effects().iter().any(|e| matches!(e, Effect::Player(_))));
}

#[test]
fn genre_shelves_open_browse_sections() {
    let mut lab = page("/genre/quiet");
    lab.find(&name("entity-header")).unwrap();
    lab.find(&name("card-image")).unwrap();
    lab.step(&Step::Click(name("see-all-link"))).unwrap();
    assert!(matches!(lab.app().page().route, Route::Section(_)));
    assert_eq!(lab.app().page().param("source"), Some("browse"));
}

#[test]
fn shelves_of_a_genre_are_24_pixels_apart() {
    let setup = Setup { page: "/genre/quiet".into(), width: 1440, height: 1800, ..Default::default() };
    let elements = Lab::new(&setup).unwrap().outcome().elements;
    let rects = |name: &str| elements.iter().filter(|e| e.name == name).map(|e| e.rect).collect::<Vec<_>>();
    let (cards, headings) = (rects("grid-container"), rects("rich-title-row-shelf-header"));
    assert_eq!((headings[1][1] - cards[0][1] - cards[0][3]).round(), 24.);
}

#[test]
fn c23_home_show_all_stops_after_page_zero() {
    let mut lab = page("/");
    lab.step(&Step::Click(name("see-all-link"))).unwrap();
    assert!(matches!(lab.app().page().route, Route::Section(_)));
    lab.find(&name("home-section-page")).unwrap();
    lab.step(&Step::Hover(name("card-image"))).unwrap();
    lab.step(&Step::Wheel(40.)).unwrap();
    lab.wait(400);
    let uri = gravify_model::Uri::from_api("spotify:section:fake1").unwrap();
    let section = lab.app().store.home_sections.view(&uri).ready().unwrap();
    assert_eq!(section.rows.loaded().count(), 20);
    assert_eq!(section.info.total_count, Some(60));
}

#[test]
fn offline_hides_shortcuts_but_leaves_cached_shelves() {
    let mut lab = page("/");
    lab.event(gravify_state::Event::Online(false));
    assert!(lab.find(&name("shortcut-background")).is_err());
    assert!(lab.find(&name("home-gradient")).is_err());
    lab.find(&name("card-image")).unwrap();
    let mut lab = page("/search/coast");
    lab.event(gravify_state::Event::Online(false));
    lab.find(&name("search-empty")).unwrap();
    assert!(lab.find(&name("mouse-only-link")).is_err());
}

#[test]
fn every_card_category_and_the_direct_podcast_routes_draw() {
    for segment in
        ["artists", "albums", "playlists", "users", "genres", "authors", "audiobooks", "podcasts", "episodes"]
    {
        let mut lab = Lab::new(&Setup {
            width: 800,
            height: 600,
            page: format!("/search/coast/{segment}"),
            ..Default::default()
        })
        .unwrap();
        let label = if segment == "episodes" { "episode-card" } else { "search-category-card-0" };
        lab.find(&name(label)).unwrap();
        // Later categories can open with Songs off the left edge. It must still be reachable.
        for _ in 0..4 {
            if lab.find(&name("carousel-prev-button")).is_err() {
                break;
            }
            lab.step(&Step::Click(name("carousel-prev-button"))).unwrap();
            lab.wait(600);
        }
        assert_eq!(lab.find(&name("Songs")).is_err(), matches!(segment, "episodes" | "podcasts"));
    }
}

#[test]
fn c4_shortcut_menu_and_drag() {
    let mut lab = page("/");
    lab.step(&Step::RightClick(name("shortcut-background"))).unwrap();
    lab.find(&name("context-menu")).unwrap();
    lab.step(&Step::Key("Escape".into())).unwrap();
    lab.step(&Step::Drag(name("shortcut-background"), name("shortcut-background#1"))).unwrap();
    assert_eq!(lab.app().page().route, Route::Home);
}

fn feed() -> Lab {
    let mut lab = page("/");
    lab.step(&Step::Hover(name("shortcut-background"))).unwrap();
    lab.step(&Step::Wheel(9.)).unwrap();
    lab.wait(500);
    lab.find(&name("big-card")).unwrap();
    lab
}

#[test]
fn expand_feed_description() {
    let mut lab = feed();
    lab.step(&Step::Click(name("big-card-expand"))).unwrap();
    assert_eq!(lab.app().page().route, Route::Home);
    lab.find(&name("All")).unwrap();
}

#[test]
fn explicit_history_view_removes_a_card_and_clears_the_rest() {
    let mut lab = page("/");
    lab.act(gravify_state::Action::Go(Route::RecentSearches.into()));
    let count = lab.app().store.recent_searches.view(&()).ready().unwrap().len();
    lab.step(&Step::Click(name("Remove"))).unwrap();
    assert_eq!(lab.app().store.recent_searches.view(&()).ready().unwrap().len(), count - 1);
    lab.step(&Step::Click(name("Clear recent searches"))).unwrap();
    assert_eq!(lab.app().page().route, Route::Browse);
}

#[test]
fn played_episode_leaves_shortcuts_but_not_regular_shelves() {
    use gravify_state::{Change, Event};
    let mut lab = page("/");
    let episode = lab.app().store.home.view(&None).ready().unwrap().sections[0].items[7].uri.clone();
    lab.event(Event::Changed(Change::Played { episode: episode.clone(), to: true }, Ok(None)));
    let sections = &lab.app().store.home.view(&None).ready().unwrap().sections;
    assert_eq!((sections[0].items.len(), sections[1].items.len()), (7, 10));
    assert!(sections[1].items.iter().any(|c| c.uri == episode));
    lab.find(&name("shortcut-background#6")).unwrap();
}

fn opens_once(address: &str, target: &str, double: bool) -> Route {
    let mut lab = page(address);
    let before = lab.app().history.len();
    let t = name(target);
    lab.step(&if double { Step::DoubleClick(t) } else { Step::Click(t) }).unwrap();
    assert_eq!(lab.app().history.len(), before + 1);
    assert!(!lab.effects().iter().any(|e| matches!(e, Effect::Player(_))));
    lab.app().page().route.clone()
}

#[test]
fn c1_shortcut_opens_playlist() {
    assert!(matches!(opens_once("/", "shortcut-background", false), Route::Playlist(_)));
}

#[test]
fn c2_double_clicking_a_shortcut_opens_once() {
    assert!(matches!(opens_once("/", "shortcut-background", true), Route::Playlist(_)));
}

#[test]
fn the_home_gradient_ends_in_the_color_of_the_page() {
    let mut lab = page("/");
    lab.wait(1100);
    let middle = lab.find(&name("home-gradient")).unwrap();
    let png = lab.png().unwrap();
    let mut reader = png::Decoder::new(std::io::Cursor::new(png)).read_info().unwrap();
    let mut bytes = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut bytes).unwrap();
    let at = |y: f32| i32::from(bytes[(middle.x as usize + y as usize * info.width as usize) * 4]);
    assert!((at(middle.y + 126.) - at(middle.y + 130.)).abs() <= 1);
}

#[test]
fn c5_hover_changes_the_gradient_and_leaving_restores_it() {
    let mut lab = page("/");
    lab.wait(1100);
    let point = lab.find(&name("home-gradient")).unwrap();
    let sample = |lab: &mut Lab| {
        let png = lab.png().unwrap();
        let mut reader = png::Decoder::new(std::io::Cursor::new(png)).read_info().unwrap();
        let mut bytes = vec![0; reader.output_buffer_size()];
        let info = reader.next_frame(&mut bytes).unwrap();
        let i = (point.x as usize + (point.y as usize - 110) * info.width as usize) * 4;
        bytes[i..i + 3].to_vec()
    };
    let initial = sample(&mut lab);
    lab.step(&Step::Hover(name("shortcut-background#1"))).unwrap();
    lab.wait(1100);
    lab.find(&name("play-button")).unwrap();
    assert_ne!(sample(&mut lab), initial);
    lab.step(&Step::Hover(name("home-button"))).unwrap();
    lab.wait(1100);
    assert_eq!(sample(&mut lab), initial);
}

#[test]
fn c6_episode_cover_and_badge_have_delayed_tips() {
    let mut lab = page("/");
    for mark in ["shortcut-image#7", "new-episode"] {
        lab.step(&Step::Hover(name(mark))).unwrap();
        lab.wait(500);
        lab.find(&name("hover-or-focus-tooltip")).unwrap();
    }
}

#[test]
fn c8_chosen_chip_returns_to_root() {
    let mut lab = page("/home?facet=music-chip");
    lab.step(&Step::Click(name("Music"))).unwrap();
    assert_eq!(lab.app().page().to_string(), "/");
    assert!(lab.find(&name("Following")).is_err());
}

#[test]
fn c9_shelf_card_opens_playlist() {
    assert!(matches!(opens_once("/", "card-image", false), Route::Playlist(_)));
}

#[test]
fn c10_double_clicking_a_shelf_card_opens_once() {
    assert!(matches!(opens_once("/", "card-image", true), Route::Playlist(_)));
}

#[test]
fn c11_shelf_card_play_stays_on_home() {
    let mut lab = page("/");
    lab.step(&Step::Hover(name("card-image"))).unwrap();
    lab.wait(300);
    lab.step(&Step::Click(name("play-button"))).unwrap();
    assert!(lab.effects().iter().any(|e| matches!(e, Effect::Player(Command::PlayContext { .. }))));
    assert_eq!(lab.app().page().route, Route::Home);
}

#[test]
fn c12_shows_have_no_card_play_control() {
    let mut lab = page("/home?facet=podcasts-chip");
    lab.step(&Step::Hover(name("card-image"))).unwrap();
    lab.wait(300);
    assert!(lab.find(&name("play-button")).is_err());
}

fn focus_card(lab: &mut Lab) {
    for _ in 0..60 {
        lab.step(&Step::Key("Tab".into())).unwrap();
        if lab.find(&name("card-focus")).is_ok() {
            return;
        }
    }
    panic!("Tab did not reach a card");
}

#[test]
fn c13_card_menu_from_mouse_and_keyboard() {
    let mut lab = page("/");
    lab.step(&Step::RightClick(name("card-image"))).unwrap();
    lab.find(&name("context-menu")).unwrap();
    let mut lab = page("/");
    focus_card(&mut lab);
    lab.step(&Step::Key("alt+j".into())).unwrap();
    lab.find(&name("context-menu")).unwrap();
}

#[test]
fn c14_card_drag_stays_on_home() {
    let mut lab = page("/");
    lab.step(&Step::Drag(name("card-image"), name("card-image#1"))).unwrap();
    assert_eq!(lab.app().page().route, Route::Home);
}

#[test]
fn c16_enter_opens_focused_card() {
    let mut lab = page("/");
    focus_card(&mut lab);
    lab.step(&Step::Key("Enter".into())).unwrap();
    assert!(matches!(lab.app().page().route, Route::Playlist(_)));
}

#[test]
fn c18_shelf_title_and_show_all_open_the_same_section() {
    let title = opens_once("/", "shelf-title", false);
    assert!(matches!(title, Route::Section(_)));
    assert_eq!(title, opens_once("/", "see-all-link", false));
}

#[test]
fn c19_arrows_page_forward_and_back() {
    let mut lab = page("/");
    lab.step(&Step::Hover(name("card-image"))).unwrap();
    assert!(lab.find(&name("shelf-previous")).is_err());
    lab.step(&Step::Click(name("shelf-next"))).unwrap();
    lab.wait(400);
    lab.step(&Step::Click(name("shelf-previous"))).unwrap();
    lab.wait(400);
    assert!(lab.find(&name("shelf-previous")).is_err());
}

fn save_and_more(lab: &mut Lab) {
    lab.step(&Step::Click(name("save-button"))).unwrap();
    assert!(lab.effects().iter().any(|e| matches!(e, Effect::Change(gravify_state::Change::Save { .. }))));
    lab.step(&Step::Click(name("discover-more"))).unwrap();
    lab.find(&name("context-menu")).unwrap();
}

#[test]
fn c21_feed_card_save_and_menu() {
    let mut lab = feed();
    save_and_more(&mut lab);
    assert_eq!(lab.app().page().route, Route::Home);
}

#[test]
fn x4_artist_opens_from_all() {
    assert!(matches!(opens_once("/search/coast", "mouse-only-link", false), Route::Artist(..)));
}

#[test]
fn x5_top_result_double_click_opens_once() {
    assert!(matches!(opens_once("/search/coast", "mouse-only-link", true), Route::Artist(..)));
}

#[test]
fn x6_double_click_song_plays_it() {
    let mut lab = page("/search/coast/tracks");
    lab.step(&Step::DoubleClick(name("tracklist-row"))).unwrap();
    assert!(lab.effects().iter().any(|e| matches!(e, Effect::Player(Command::PlayItems { .. }))));
    assert_eq!(lab.app().page().to_string(), "/search/coast/tracks");
}

#[test]
fn x7_play_save_and_menu_leave_results_open() {
    let mut lab = page("/search/coast");
    lab.step(&Step::Click(name("play-button"))).unwrap();
    assert!(lab.effects().iter().any(|e| matches!(e, Effect::Player(Command::PlayContext { .. }))));
    save_and_more(&mut lab);
    assert_eq!(lab.app().page().to_string(), "/search/coast");
}

#[test]
fn x8_results_and_cards_open_menus_and_drag() {
    for (address, target) in [("/search/coast", "mouse-only-link"), ("/search/coast/albums", "card-image")] {
        let mut lab = page(address);
        lab.step(&Step::RightClick(name(target))).unwrap();
        lab.find(&name("context-menu")).unwrap();
        lab.step(&Step::Key("Escape".into())).unwrap();
        lab.step(&Step::Drag(name(target), name(&format!("{target}#1")))).unwrap();
        assert_eq!(lab.app().page().to_string(), address);
    }
}

fn measured_page(page: &str, width: u32, height: u32) -> Lab {
    let mut lab = Lab::new(&Setup {
        page: page.into(),
        width,
        height,
        right: Some(gravify_state::RightPanel::Queue),
        ..Default::default()
    })
    .unwrap();
    if width > 800 {
        lab.step(&Step::Panels(420, 420)).unwrap();
        lab.wait(400);
    }
    lab
}

fn close(actual: [f32; 4], expected: [f32; 4]) {
    assert!(actual.iter().zip(expected).all(|(a, b)| (a - b).abs() <= 1.), "{actual:?} differs from {expected:?}");
}

#[test]
fn section_covers_and_wrapped_rows_match_the_three_reference_sizes() {
    // The recorded rows hold episodes. Their line of text stands two pixels lower, so these rows are shorter by two.
    for (width, height, x, side, cols, y) in
        [(800, 600, 104., 180., 2, 502.), (1440, 900, 452., 163., 3, 485.), (1920, 1080, 460., 181., 5, 503.)]
    {
        let lab = measured_page("/section/fake1", width, height);
        let elements = lab.outcome().elements;
        let covers: Vec<_> = elements.iter().filter(|e| e.name == "card-image").map(|e| e.rect).collect();
        close(covers[0], [x, 220., side, side]);
        close(covers[cols], [x, y, side, side]);
        if width == 1440 {
            close(covers[6], [x, 772., side, side]);
        }
    }
}

#[test]
fn search_carousel_has_fractional_pitch_and_no_gap_before_the_first_song() {
    let lab = measured_page("/search/coast", 1920, 1080);
    let elements = lab.outcome().elements;
    let rect = |label: &str, i: usize| elements.iter().filter(|e| e.name == label).nth(i).unwrap().rect;
    close(rect("card-image", 6), [1272., 316., 109., 109.]);
    // Recorded with words down to 501, two lines of a name and one of an artist, and the song at 513.
    let words = elements.iter().filter(|e| e.name == "card-subtitle").map(|e| e.rect);
    let end = words.clone().map(|r| r[1] + r[3]).fold(0., f32::max);
    let more = words.map(|r| r[3]).fold(0., f32::max) - 20.;
    close([end, 0., 0., 0.], [501. + more, 0., 0., 0.]);
    close(rect("mouse-only-link", 1), [460., 513. + more, 1000., 80.]);
}

#[test]
fn a_shelf_between_the_results_is_as_tall_as_its_tallest_card() {
    let setup = Setup { page: "/search/glass".into(), width: 1440, height: 900, showcase: true, ..Default::default() };
    let mut lab = Lab::new(&setup).unwrap();
    lab.wait(600);
    let elements = lab.outcome().elements;
    let all = |label: &str| elements.iter().filter(|e| e.name == label).map(|e| e.rect).collect::<Vec<_>>();
    let end = all("card-subtitle").iter().map(|r| r[1] + r[3]).fold(0., f32::max);
    let (shelf, song) = (all("carousel-scroller")[1], all("mouse-only-link")[1]);
    assert!(all("card-title").iter().any(|r| r[3] > 40.) && all("card-subtitle").iter().any(|r| r[3] > 30.));
    // The padding of the card below its words, and the song right after it.
    assert!((11.0..=12.5).contains(&(song[1] - end)), "the words end at {end}, the song begins at {}", song[1]);
    assert_eq!(shelf[1] + shelf[3], song[1]);
}

#[test]
fn a_result_says_its_kind_once_and_hides_its_menu_button() {
    // The tag stands at the left of the last column: a quarter of the row, at least 250 px.
    for (width, height, right) in [(1440, 900, None), (1920, 1080, Some(244.))] {
        let mut lab = measured_page("/search/coast", width, height);
        let find = |lab: &Lab, label: &str, i: usize| {
            lab.outcome().elements.iter().filter(|e| e.name == label).nth(i).map(|e| e.rect)
        };
        let row = find(&lab, "mouse-only-link", 1).unwrap();
        // The big first result has the button only from 700 px on.
        let save = (0..3).filter_map(|i| find(&lab, "save-button", i)).find(|b| b[1] > row[1]).unwrap();
        close(
            [save[0] + save[2] / 2., save[1] + save[3] / 2., 0., 0.],
            [row[0] + row[2] - 20., row[1] + row[3] / 2., 0., 0.],
        );
        let tag = find(&lab, "result-type", 0);
        if let Some(right) = right {
            let tag = tag.unwrap();
            close([tag[0], tag[1], 0., tag[3]], [row[0] + row[2] - 12. - right, row[1] + row[3] / 2. - 6., 0., 16.]);
        } else {
            assert!(tag.is_none(), "a narrow row has the kind below its title");
        }
        assert!(find(&lab, "discover-more", 0).is_none());
        lab.step(&Step::Hover(name("mouse-only-link#1"))).unwrap();
        assert!(find(&lab, "discover-more", 0).is_some());
        lab.step(&Step::Click(name("discover-more"))).unwrap();
        lab.find(&name("context-menu")).unwrap();
    }
}

#[test]
fn home_starts_the_shelf_below_the_last_shortcut_row() {
    for (width, height, y, side) in [(1440, 900, 448., 154.), (1920, 1080, 344., 172.)] {
        let lab = measured_page("/", width, height);
        let elements = lab.outcome().elements;
        let first = elements.iter().find(|e| e.name == "card-image").unwrap();
        close(first.rect, [476., y, side, side]);
    }
}

#[test]
fn c15_middle_and_control_click_leave_the_shelf_in_place() {
    let mut lab = page("/");
    lab.step(&Step::MiddleClick(name("card-image"))).unwrap();
    lab.step(&Step::ModifiedClick("ctrl".into(), name("card-image"))).unwrap();
    assert_eq!(lab.app().page().route, Route::Home);
    assert!(!lab.effects().iter().any(|e| matches!(e, Effect::Player(_))));
}

#[test]
fn c17_shelf_arrows_enter_and_leave_the_card_button() {
    let mut lab = page("/");
    focus_card(&mut lab);
    let position = |lab: &Lab| lab.find(&name("card-focus")).unwrap().x;
    let x = position(&lab);
    lab.step(&Step::Key("Down".into())).unwrap();
    assert!(position(&lab) > x);
    lab.step(&Step::Key("Right".into())).unwrap();
    lab.find(&name("card-button-focus")).unwrap();
    lab.step(&Step::Key("Left".into())).unwrap();
    lab.step(&Step::Key("Up".into())).unwrap();
    assert_eq!(position(&lab), x);
    lab.step(&Step::Key("End".into())).unwrap();
    lab.wait(500);
    assert!(position(&lab) > x);
    lab.step(&Step::Key("Home".into())).unwrap();
    lab.wait(500);
    assert_eq!(position(&lab), x);
}

#[test]
fn c18_recently_played_opens_a_populated_history() {
    let mut lab = page("/");
    lab.step(&Step::Click(name("see-all-link#1"))).unwrap();
    assert_eq!(lab.app().page().route, Route::Recents);
    lab.find(&name("recent-row")).unwrap();
    lab.step(&Step::Click(name("recent-row"))).unwrap();
    assert!(matches!(lab.app().page().route, Route::Playlist(..)));
}

#[test]
fn the_history_is_on_its_way_while_the_pointer_rests_on_its_link() {
    let mut lab = page("/");
    let known = |lab: &Lab| lab.app().store.recents.view(&Default::default()).ready().is_some();
    assert!(!known(&lab));
    lab.step(&Step::Hover(name("see-all-link#1"))).unwrap();
    lab.step(&Step::Wait(300)).unwrap();
    assert!(known(&lab));
}

#[test]
fn recents_fall_back_to_the_home_shelf_when_the_history_fails() {
    let mut lab = page("/recents");
    lab.seed_recents_failure();
    lab.find(&name("recents-title")).unwrap();
    // The filters belong to the history service.
    assert!(lab.find(&name("recents-Music")).is_err());
    lab.find(&name("recent-row")).unwrap();
    assert!(lab.find(&name("error-page")).is_err());
}

#[test]
fn followed_episodes_stand_below_their_heading() {
    for (width, height) in [(800, 600), (1440, 900)] {
        let lab = measured_page("/home?facet=podcasts-following-chip", width, height);
        let outcome = lab.outcome();
        let left = |name: &str| outcome.elements.iter().find(|e| e.name == name).unwrap().rect[0];
        assert_eq!(left("episode-card"), left("following-unplayed"), "{width}");
    }
}

#[test]
fn following_podcasts_wrap_filter_sort_and_play_in_order() {
    let mut lab = measured_page("/home?facet=podcasts-following-chip", 800, 600);
    let mark = |key: &str| lab.find(&name(key)).unwrap();
    assert!(mark("following-video").y > mark("following-search").y);
    lab.step(&Step::Click(name("following-sort"))).unwrap();
    lab.step(&Step::Key("Down".into())).unwrap();
    lab.step(&Step::Key("Enter".into())).unwrap();
    lab.step(&Step::Click(name("following-search"))).unwrap();
    lab.step(&Step::Type("city walks".into())).unwrap();
    lab.step(&Step::Click(name("following-video"))).unwrap();
    lab.step(&Step::Click(name("play-button"))).unwrap();
    let items = lab
        .effects()
        .iter()
        .find_map(|effect| match effect {
            Effect::Player(Command::PlayItems { items, start: 0, .. }) => Some(items),
            _ => None,
        })
        .unwrap();
    assert_eq!(items.len(), 5);
    let data = lab.app().store.home.view(&Some("podcasts-following-chip".into())).ready().unwrap();
    assert_eq!(items[0], data.sections[0].items[27].uri);
    lab.step(&Step::Click(name("following-search"))).unwrap();
    lab.step(&Step::Type(" no such words".into())).unwrap();
    assert!(lab.find(&name("episode-card")).is_err());
    lab.step(&Step::Click(name("browse-podcasts"))).unwrap();
    assert!(matches!(lab.app().page().route, Route::Genre(_)));
}

#[test]
fn c20_the_silent_preview_and_its_words_leave_the_player_paused() {
    use gravify_state::Query;
    let mut lab = page("/home?facet=preview");
    assert!(lab.requests().iter().any(|q| matches!(q,Query::HomePreviews(ids) if ids.len()>1)));
    let control = name("feed-preview");
    lab.step(&Step::Hover(control.clone())).unwrap();
    lab.wait(100);
    lab.find(&name("feed-preview-active")).unwrap();
    lab.find(&name("preview-waveform")).unwrap();
    lab.find(&name("preview-transcript")).unwrap();
    // It ends when the pointer leaves the card.
    lab.step(&Step::Hover(name("home-button"))).unwrap();
    assert!(lab.find(&name("feed-preview-active")).is_err());
    lab.wait(600);
    assert!(lab.find(&name("preview-waveform")).is_err());
    // A button for its sound turned its speaker on, and nothing was heard.
    let speaker = |m: &rust_glass::paint::Mark| {
        matches!(m.what, rust_glass::paint::Painted::Icon("VolumeOff" | "VolumeHigh")) && m.alpha > 0.
    };
    lab.step(&Step::Hover(control)).unwrap();
    lab.find(&name("feed-preview-active")).unwrap();
    let picture = lab.find(&name("feed-preview")).unwrap();
    let below = |m: &rust_glass::paint::Mark| (m.rect.center().y - picture.y).abs() < 400. && m.rect.center().x < 1300.;
    assert!(!lab.painted().iter().any(|m| speaker(m) && below(m)));
    lab.step(&Step::Focus(false)).unwrap();
    assert!(lab.find(&name("feed-preview-active")).is_err());
    assert!(!lab.app().player.is_playing.get());
    assert!(!lab.effects().iter().any(|e| matches!(e, Effect::Player(_))));
}

#[test]
fn c22_watch_requests_canvas_on_hover_and_opens_a_keyboard_viewer() {
    let mut lab = page("/home?facet=watch");
    lab.find(&name("watch-poster")).unwrap();
    let card = name("watch-card");
    lab.step(&Step::Hover(card.clone())).unwrap();
    let count = |lab: &Lab| lab.requests().iter().filter(|q| matches!(q, gravify_state::Query::Canvas(_))).count();
    let before = count(&lab);
    assert!(before > 0);
    lab.step(&Step::Click(card)).unwrap();
    lab.find(&name("watch-overlay")).unwrap();
    lab.step(&Step::Key("Down".into())).unwrap();
    assert!(count(&lab) > before);
    lab.step(&Step::Click(name("watch-previous"))).unwrap();
    lab.step(&Step::Key("Escape".into())).unwrap();
    // It goes back into its card.
    lab.wait(600);
    assert!(lab.find(&name("watch-overlay")).is_err());
    assert_eq!(lab.app().page().route, Route::Home);
    assert!(!lab.effects().iter().any(|e| matches!(e, Effect::Player(_))));
}

#[test]
fn an_empty_promotion_leaves_no_space_above_the_chips_or_shortcuts() {
    let home = page("/");
    let no_promo = page("/home?facet=empty-promotion");
    for target in ["All", "shortcut-background", "home-gradient"] {
        assert_eq!(home.find(&name(target)).unwrap(), no_promo.find(&name(target)).unwrap());
    }
}

#[test]
fn a_page_of_cards_comes_back_to_its_place_after_a_long_time() {
    let mut lab = page("/search/coast/albums");
    lab.wait(500);
    let cards = |lab: &Lab| -> Vec<(String, [f32; 4])> {
        let named = |e: &gravify_lab::Element| e.name.starts_with("search-category-card-");
        lab.outcome().elements.into_iter().filter(named).map(|e| (e.name, e.rect)).collect()
    };
    lab.step(&Step::Hover(name("search-category-card-0"))).unwrap();
    for _ in 0..6 {
        lab.step(&Step::Wheel(6.)).unwrap();
        lab.wait(400);
    }
    let before = cards(&lab);
    assert!(before.iter().all(|(name, _)| name != "search-category-card-0"), "it did not scroll");
    lab.act(gravify_state::Action::Go(Route::Home.into()));
    lab.wait(500);
    lab.forget_widgets();
    lab.act(gravify_state::Action::Travel(-1));
    lab.wait(500);
    assert_eq!(cards(&lab), before);
}

#[test]
fn found_episodes_begin_at_the_margin_of_the_cards() {
    for (width, height) in [(1440, 900), (1920, 1080)] {
        let lab = measured_page("/search/coast/podcastAndEpisodes", width, height);
        let elements = lab.outcome().elements;
        let rect = |label: &str| elements.iter().find(|e| e.name == label).unwrap().rect;
        // The cover stands 12 inside its row.
        let cover = elements.iter().find(|e| e.name == "entity-image" && e.rect[1] > 500. && e.rect[0] > 430.).unwrap();
        close(cover.rect, [rect("card-image")[0] + 12., cover.rect[1], cover.rect[2], cover.rect[3]]);
    }
}

#[test]
fn songs_of_a_search_start_on_a_whole_pixel() {
    for width in [1440, 1560, 1680, 1800, 1920] {
        let lab = measured_page("/search/coast/tracks", width, 900);
        let row = lab.outcome().elements.into_iter().find(|e| e.name == "tracklist-row").unwrap().rect;
        assert_eq!(row[1].fract(), 0., "{width}");
    }
}

fn decoded(l: &mut Lab) -> (usize, Vec<u8>) {
    let bytes = l.png().unwrap();
    let mut reader = png::Decoder::new(bytes.as_slice()).read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size()];
    let frame = reader.next_frame(&mut pixels).unwrap();
    (frame.width as usize, pixels)
}

/// Measured in the client at 1440 and 1920 px: white at 10 % on the tile, 64 on 42.
#[test]
fn the_rest_of_a_started_episode_is_a_quiet_line_on_its_tile() {
    let mut lab = page("/");
    let bar = lab.outcome().elements.into_iter().find(|e| e.name == "progressbar").unwrap().rect;
    let (width, pixels) = decoded(&mut lab);
    let at = |x: f32, y: f32| f32::from(pixels[(y as usize * width + x as usize) * 4]);
    let x = bar[0] + bar[2] - 6.;
    let (line, tile) = (at(x, bar[1] + 2.), at(x, bar[1] + 7.));
    assert!((line - (tile + (255. - tile) * 0.1)).abs() <= 1.5, "{line} on {tile}");
}

#[test]
fn a_music_video_among_the_results_has_a_wide_picture_and_the_names_stay_in_line() {
    let near = |a: f32, b: f32| (a - b).abs() < 0.6;
    // Width of the window, height of the picture of a row and of the first result, and whether all rows get the box.
    for (width, row, first, boxed) in [(1440, 64., 88., true), (1200, 48., 64., true), (800, 48., 48., false)] {
        for (query, hero) in [("film", false), ("film first", true)] {
            let lab = Lab::new(&Setup { page: format!("/search/{query}"), width, height: 1080, ..Default::default() })
                .unwrap();
            let all = |name: &str| -> Vec<[f32; 4]> {
                lab.outcome().elements.iter().filter(|e| e.name == name).map(|e| e.rect).collect()
            };
            let (rows, pictures, titles) = (all("mouse-only-link"), all("media"), all("title"));
            assert!(rows.len() > 3 && rows.len() == pictures.len() && rows.len() == titles.len());
            let film = if hero { 0 } else { 2 };
            let high = if hero { first } else { row };
            let [_, _, w, h] = pictures[film];
            assert!(near(h, high) && near(w, high * 16. / 9.), "{query} at {width}: {:?}", pictures[film]);
            for i in 0..rows.len() {
                let ([rx, ry, rw, rh], [x, y, w, h]) = (rows[i], pictures[i]);
                assert!(x >= rx && y >= ry && x + w <= rx + rw && y + h <= ry + rh, "{i} at {width}");
                assert!(x + w <= titles[i][0], "{i} at {width}: the name is beside it");
                assert!(titles[i][0] + titles[i][2] <= rx + rw, "{i} at {width}");
                if i != film {
                    assert!(near(w, h), "{i} at {width}: a cover stays square");
                }
            }
            if boxed && !hero {
                assert!(titles[1..].iter().all(|t| near(t[0], titles[1][0])), "{width}: {titles:?}");
            }
        }
    }
    let plain = page("/search/coast");
    let seen = plain.outcome();
    let pictures: Vec<_> = seen.elements.iter().filter(|e| e.name == "media").map(|e| e.rect).collect();
    assert!(pictures.len() > 3 && pictures.iter().all(|r| r[2] == r[3]));
}

#[test]
fn empty_search_keeps_grave_below_the_filters() {
    for (path, width) in [("/search/empty", 800), ("/search/empty/tracks", 1100)] {
        let lab = Lab::new(&Setup { page: path.into(), width, height: 600, ..Setup::default() }).unwrap();
        let marks = lab.outcome().elements;
        let grave = marks.iter().find(|m| m.name == "grave").unwrap();
        assert_eq!(grave.visible, grave.rect, "{path}");
        let title = marks.iter().find(|m| m.name == "search-empty").unwrap();
        assert!(grave.rect[1] + grave.rect[3] < title.rect[1]);
    }
}

#[test]
fn the_selected_search_filter_stays_visible_after_resizing() {
    let mut lab = page("/search/tea/authors");
    for width in [800, 1440, 800] {
        lab.step(&Step::Resize(width, 700)).unwrap();
        lab.wait(600);
        let marks = lab.outcome().elements;
        let selected = marks.iter().find(|m| m.name == "search-chip-authors").unwrap();
        assert_eq!(selected.rect, selected.visible, "{width}");
    }
    lab.step(&Step::Click(name("carousel-prev-button"))).unwrap();
    lab.wait(600);
    let marks = lab.outcome().elements;
    let selected = marks.iter().find(|m| m.name == "search-chip-authors").unwrap();
    assert!(selected.visible[2] <= 0., "manual scrolling must still work");
}

#[test]
fn the_last_filter_is_not_hidden_by_a_useless_next_arrow() {
    for (path, width, height, scale) in [("/search/tea/authors", 800, 600, 1.), ("/collection/tracks", 1000, 750, 1.25)]
    {
        let mut lab = Lab::new(&Setup { page: path.into(), width, height, scale, ..Setup::default() }).unwrap();
        lab.act(gravify_state::Action::Set(gravify_state::Setting::Language("tr".into())));
        lab.theme("gravify/Night").unwrap();
        for _ in 0..5 {
            if lab.find(&name("carousel-next-button")).is_err() {
                break;
            }
            lab.step(&Step::Click(name("carousel-next-button"))).unwrap();
            lab.wait(600);
        }
        lab.find(&name("carousel-prev-button")).unwrap();
        assert!(lab.find(&name("carousel-next-button")).is_err(), "{path}");
    }
}

#[test]
fn a_result_with_its_whole_title_in_sight_has_no_tooltip_over_the_row_above() {
    let mut lab = page("/search/coast");
    let row = lab.find(&name("mouse-only-link#2")).unwrap();
    lab.step(&Step::Hover(Target::At(row.x, row.y))).unwrap();
    lab.wait(2000);
    assert!(lab.find(&name("hover-or-focus-tooltip")).is_err());
}
