use gravify_lab::{Lab, Setup, Step::*, Target};
use gravify_state::{
    feeds::{Collection, Filter, Release},
    Action, Change, Command, Effect, Failure, Location, Query, Route,
};
use rust_glass::paint::Painted;

fn page(path: &str) -> Lab {
    Lab::new(&Setup { page: path.into(), ..Default::default() }).unwrap()
}
fn mark(name: &str) -> Target {
    Target::Name(name.into())
}
fn click(l: &mut Lab, name: &str) {
    l.step(&Click(mark(name))).unwrap();
}
fn has(l: &Lab, name: &str) -> bool {
    l.find(&mark(name)).is_ok()
}
fn area(l: &Lab, name: &str) -> [f32; 4] {
    l.outcome().elements.iter().find(|e| e.name == name).unwrap_or_else(|| panic!("no {name}")).rect
}
/// Red of the pixel at a place of the window.
fn shot(l: &mut Lab) -> impl Fn(f32, f32) -> u8 {
    let bytes = l.png().unwrap();
    let mut reader = png::Decoder::new(bytes.as_slice()).read_info().unwrap();
    let mut pixels = vec![0; reader.output_buffer_size()];
    let across = reader.next_frame(&mut pixels).unwrap().width as usize;
    move |x, y| pixels[(y as usize * across + x as usize) * 4]
}
fn play(l: &Lab) -> bool {
    l.effects().iter().any(|e| matches!(e, Effect::Player(Command::PlayContext { .. })))
}

#[test]
fn b1_whats_new_filters_and_clear() {
    let mut l = page("/content-feed");
    click(&mut l, "Music");
    assert!(l.requests().contains(&Query::Releases(Filter::Music)));
    assert!(!has(&l, "Podcast & Shows"));
    assert!(l.effects().iter().any(|e| matches!(e,Effect::SeenReleases(ids) if ids.len()==2)));
    click(&mut l, "clear-filter");
    click(&mut l, "Podcast & Shows");
    assert!(l.requests().contains(&Query::Releases(Filter::Podcasts)));
    click(&mut l, "Podcast & Shows");
    assert!(has(&l, "Music"));
    assert!(has(&l, "New"));
    l.step(&Hover(mark("release-0"))).unwrap();
    l.step(&Wheel(6.)).unwrap();
    l.wait(450);
    assert!(has(&l, "Earlier"));
}

/// A click there opened the page of the episode.
#[test]
fn a_click_on_the_wide_picture_of_a_video_plays_it() {
    let look = Setup { page: "/content-feed".into(), width: 1440, height: 2400, ..Default::default() };
    for beside in [0., 60.] {
        let mut l = Lab::new(&look).unwrap();
        l.wait(500);
        let picture = l.outcome().elements.into_iter().find(|e| {
            let [_, _, w, h] = e.rect;
            e.name.starts_with("entity-image") && w > h * 1.5
        });
        let [x, y, w, h] = picture.expect("a video with a picture of its own").rect;
        l.step(&Click(Target::At(x + w / 2. + beside, y + h / 2.))).unwrap();
        assert!(play(&l), "{beside}");
        assert_eq!(l.outcome().page, "/content-feed");
        assert!(has(&l, "release-art-play"));
    }
}

#[test]
fn b2_whats_new_navigation_play_save_and_menu() {
    let mut l = page("/content-feed");
    click(&mut l, "play-button");
    assert!(play(&l));
    click(&mut l, "add-button");
    assert!(l.effects().iter().any(|e| matches!(e, Effect::Change(Change::Save { .. }))));
    l.step(&Hover(mark("release-0"))).unwrap();
    click(&mut l, "more-button");
    assert!(has(&l, "context-menu"));
    l.step(&Key("Escape".into())).unwrap();
    click(&mut l, "release-0");
    assert!(matches!(l.app().page().route, Route::Album(_)));
    l.act(Action::Travel(-1));
    click(&mut l, "release-creator");
    assert!(matches!(l.app().page().route, Route::Artist(..)));
}

#[test]
fn b2_a_release_shows_its_menu_only_under_the_pointer() {
    let mut l = page("/content-feed");
    assert!(has(&l, "add-button") && has(&l, "play-button"));
    assert!(!has(&l, "more-button"));
    l.step(&Hover(mark("release-0"))).unwrap();
    assert!(has(&l, "more-button"));
}

#[test]
fn b2_releases_have_the_measures_of_the_official_rows() {
    // The square cover stands in the middle of a box of 176 by 99, or fills a small one.
    for (width, row, cover, left) in [(1440, 201., 99., 50.5), (800, 173., 56.25, 12.)] {
        let mut l =
            Lab::new(&Setup { page: "/content-feed".into(), width, height: 900, ..Default::default() }).unwrap();
        l.wait(400);
        let release = area(&l, "release-0");
        let picture = l
            .outcome()
            .elements
            .iter()
            .map(|e| (e.name.as_str(), e.rect))
            .find(|(name, r)| *name == "entity-image" && r[0] > release[0])
            .unwrap()
            .1;
        assert!((release[3] - row).abs() < 1.5, "{width}: {}", release[3]);
        assert!((picture[2] - cover).abs() < 1.5, "{width}: {}", picture[2]);
        assert_eq!((picture[0] - release[0], picture[1] - release[1]), (left, 18.));
    }
}

#[test]
fn b4_a_loading_feed_shows_two_titles_with_their_text() {
    let mut l = page("/");
    l.hold_answers(true);
    l.act(Action::Go(Location::parse("/content-feed").unwrap()));
    l.wait(400);
    let lines: Vec<_> = l.outcome().elements.iter().filter(|e| e.name == "placeholder").map(|e| e.rect).collect();
    assert_eq!(lines.len(), 8);
    let (chip, column) = (area(&l, "Music"), area(&l, "whats-new-title"));
    assert_eq!(lines[0][1], chip[1] + chip[3] + 48.);
    assert_eq!(lines[1][0], column[0] + 8.);
    assert_eq!(lines[1][1], lines[0][1] + lines[0][3] + 24.);
    assert!((lines[2][2] / lines[1][2] - 2.5).abs() < 0.05, "50 letters and 20");
}

/// Read from pictures of the running client: the row under the pointer, its lines and its title.
#[test]
fn b2_a_release_under_the_pointer_looks_as_in_the_official_client() {
    let mut l = page("/content-feed");
    l.wait(600);
    let [x, y, w, h] = area(&l, "release-0");
    // Between the words and the play button: the two lines above the row, those below it, and the ground.
    let column = |l: &mut Lab| {
        let look = shot(l);
        [y, y + 1., y + h, y + h + 1., y + 20.].map(|y| look(x + w * 0.7, y))
    };
    let near = |a: [u8; 5], b: [u8; 5]| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 1);
    let rest = column(&mut l);
    assert!(near(rest, [33, 42, 33, 42, 18]), "{rest:?}");

    l.step(&Hover(mark("release-title"))).unwrap();
    l.wait(400);
    let over = column(&mut l);
    assert!(near(over, [33, 42, 33, 42, 31]), "the lines stay: {over:?}");
    let ([left, top, _, high], look) = (area(&l, "release-title"), shot(&mut l));
    let lines: Vec<_> = (0..high as usize)
        .map(|n| (0..6).map(|dx| look(left + 1. + dx as f32, top + n as f32)).min().unwrap())
        .filter(|&light| light > 60)
        .collect();
    assert_eq!(lines, [255], "the line under the title is one row high");
    let place = |name| area(&l, name)[0];
    assert_eq!(place("more-button") - place("add-button"), 56.);
    click(&mut l, "release-title");
    assert!(matches!(l.app().page().route, Route::Album(_)));
}

#[test]
fn b2_the_button_that_clears_a_filter_has_a_round_ground() {
    let mut l = page("/content-feed");
    click(&mut l, "Music");
    l.step(&Hover(mark("whats-new-title"))).unwrap();
    l.wait(400);
    let ([x, y, w, _], look) = (area(&l, "clear-filter"), shot(&mut l));
    assert!(look(x + 5., y + w / 2.).abs_diff(42) <= 1);
    assert_eq!(look(x + 1., y + 1.), 18, "round");
}

#[test]
fn b2_the_tooltip_of_a_release_keeps_clear_of_its_higher_button() {
    let mut l = page("/content-feed");
    l.step(&Hover(mark("release-title"))).unwrap();
    l.step(&Hover(mark("more-button"))).unwrap();
    l.wait(1500);
    let (button, tip) = (area(&l, "more-button"), area(&l, "hover-or-focus-tooltip"));
    assert_eq!(button[1] + button[3] / 2. - 24. - (tip[1] + tip[3]), 9.);
}

#[test]
fn b2_the_tooltips_of_a_release_say_what_the_button_does_and_cover_nothing() {
    for width in [1440, 800] {
        let mut l =
            Lab::new(&Setup { page: "/content-feed".into(), width, height: 900, ..Default::default() }).unwrap();
        for (button, words) in [("add-button", "Remove from Your Library"), ("more-button", "More options for")] {
            l.step(&Hover(mark("release-title"))).unwrap();
            l.step(&Hover(mark(button))).unwrap();
            assert!(!has(&l, "hover-or-focus-tooltip"), "{button}: not at once");
            l.wait(1500);
            let (tip, button_area) = (area(&l, "hover-or-focus-tooltip"), area(&l, button));
            let [x, y, w, h] = tip;
            assert!(
                x >= 0. && x + w <= width as f32 && y >= 0. && y + h <= button_area[1],
                "{button} at {width}: {tip:?}"
            );
            // The words are drawn, all of them inside of it.
            let inside = |m: &rust_glass::paint::Mark| {
                let Painted::Text(text) = &m.what else { return false };
                let r = m.rect;
                text.contains(words) && r.min.x >= x && r.max.x <= x + w && r.min.y >= y && r.max.y <= y + h
            };
            assert!(l.painted().iter().any(inside), "{button} at {width}");
            l.step(&Hover(mark("whats-new-title"))).unwrap();
            l.wait(600);
            assert!(!has(&l, "hover-or-focus-tooltip"), "{button}: it goes with the pointer");
        }
    }
}

#[test]
fn b2_a_video_fills_its_box_and_a_square_cover_has_its_colors_beside_it() {
    for (width, boxed) in [(1440, [176., 99.]), (800, [100., 56.25])] {
        let mut l =
            Lab::new(&Setup { page: "/content-feed".into(), width, height: 900, ..Default::default() }).unwrap();
        let mut rows = l.app().store.releases.view(&Filter::All).ready().unwrap().to_vec();
        let mut plain = rows[8].clone();
        plain.shades = Some((gravify_model::RgbColor::new(90, 0, 0), gravify_model::RgbColor::new(30, 0, 0)));
        rows = vec![rows[5].clone(), plain];
        l.seed_releases(Filter::All, Ok(rows));
        l.wait(600);
        let column = area(&l, "release-0")[0];
        let picture = |e: &&gravify_lab::Element| e.name == "entity-image" && e.rect[0] > column;
        let pictures: Vec<_> = l.outcome().elements.iter().filter(picture).map(|e| e.rect).collect();
        let [video, cover] = pictures[..] else { panic!("{pictures:?}") };
        assert_eq!(video[2..], boxed, "{width}");
        assert_eq!(cover[2], cover[3], "{width}");
        if width == 1440 {
            let look = shot(&mut l);
            let x = video[0] + 4.;
            let (top, bottom) = (look(x, cover[1] + 1.), look(x, cover[1] + cover[3] - 2.));
            assert!(top.abs_diff(89) <= 2 && bottom.abs_diff(31) <= 2, "{top} to {bottom}");
        }
    }
}

#[test]
fn b4_a_feed_with_nothing_in_it_can_be_scrolled_a_bit() {
    let mut l = page("/content-feed");
    l.seed_releases(Filter::All, Ok(vec![]));
    let before = area(&l, "empty-feed")[1];
    l.step(&Hover(mark("empty-feed"))).unwrap();
    l.step(&Wheel(5.)).unwrap();
    l.wait(800);
    assert_eq!(before - area(&l, "empty-feed")[1], 40.);
}

#[test]
fn b3_banner_grows_with_its_words() {
    // One line of words is lower than the icon, two lines are 40.
    for (width, height) in [(1440, 48.), (800, 64.)] {
        let l = Lab::new(&Setup { page: "/content-feed".into(), width, height: 900, ..Default::default() }).unwrap();
        assert_eq!(area(&l, "whats-new-banner")[3], height);
    }
}

#[test]
fn b3_the_banner_keeps_both_links_in_turkish() {
    let mut l = page("/content-feed");
    l.act(Action::Set(gravify_state::Setting::Language("tr".into())));
    l.wait(100);
    let (music, podcasts) = (area(&l, "banner-music"), area(&l, "banner-podcasts"));
    assert!(music[1] == podcasts[1] && music[0] + music[2] < podcasts[0], "{music:?} {podcasts:?}");
}

#[test]
fn b3_everything_on_the_blue_of_the_banner_is_white_in_every_theme() {
    use gravify_model::RgbColor;
    use gravify_state::theme::{built_in, contrast, Intent};
    let blue = RgbColor::new(0x0d, 0x72, 0xea);
    let mut l = page("/content-feed");
    for theme in built_in() {
        for scheme in &theme.schemes {
            let name = format!("{}/{}", theme.id, scheme.name);
            let choice = Intent::Choose { theme: theme.id.clone(), scheme: scheme.name.clone() };
            l.act(Action::Set(gravify_state::Setting::Theme(choice)));
            l.wait(600);
            for over in ["whats-new-title", "dismiss-banner"] {
                l.step(&Hover(mark(over))).unwrap();
                // The tooltip of the cross comes after 200 ms and has a shadow.
                l.wait(180);
                let ([x, y, w, h], width) = (area(&l, "whats-new-banner"), 1440);
                let all = l.pixels();
                let at = |x: usize, y: usize| {
                    let p = &all[(y * width + x) * 4..];
                    RgbColor::new(p[0], p[1], p[2])
                };
                // The sign, the words and the cross. Between white and the blue there is nothing darker than the blue.
                for (from, to) in [(12., 36.), (52., w - 52.), (w - 36., w - 12.)] {
                    let part: Vec<_> = (y as usize + 6..(y + h) as usize - 6)
                        .flat_map(|y| ((x + from) as usize..(x + to) as usize).map(move |x| (x, y)))
                        .map(|(x, y)| at(x, y))
                        .collect();
                    let best = part.iter().map(|c| contrast(*c, blue)).fold(1., f32::max);
                    assert!(best >= 4.5, "{name}: {best} from {from}");
                    let dark = part.iter().find(|c| c.g < 0x68);
                    assert_eq!(dark, None, "{name}: something dark from {from}");
                }
            }
        }
    }
}

#[test]
fn b3_banner_links_and_persistent_dismissal() {
    let mut l = page("/content-feed");
    for facet in ["music", "podcasts"] {
        click(&mut l, &format!("banner-{facet}"));
        assert_eq!(l.app().page().route, Route::Home);
        assert_eq!(l.app().page().param("facet"), Some(facet));
        l.act(Action::Travel(-1));
    }
    click(&mut l, "dismiss-banner");
    assert!(!has(&l, "banner-music"));
    assert!(l.effects().contains(&Effect::SaveSettings));
}

#[test]
fn b4_failed_feed_can_retry_and_empty_feed_has_filters() {
    let mut l = page("/content-feed");
    l.seed_releases(Filter::All, Err(Failure::Other));
    assert!(!has(&l, "Music"));
    click(&mut l, "Try again");
    assert!(has(&l, "release-0"));
    l.seed_releases(Filter::All, Ok(vec![]));
    // Two fifths of the window from the lower edge of the filters on, seen in the running client.
    let (chip, empty) = (area(&l, "Music"), area(&l, "empty-feed"));
    assert_eq!((empty[1], empty[3]), (chip[1] + chip[3], 360.));
    assert!(has(&l, "Music"));
    let mut release = Release { seen_seconds: Some(3600), ..Default::default() };
    assert!(release.recent());
    release.seen_seconds = Some(3601);
    assert!(!release.recent());
}

#[test]
fn recents_filter_play_open_and_scroll() {
    let mut l = page("/recents");
    click(&mut l, "recents-Podcasts");
    assert!(l.requests().contains(&Query::Recents(Filter::Podcasts)));
    assert!(!has(&l, "play-button"), "it lies on the cover of the row under the pointer");
    l.step(&Hover(mark("recent-row"))).unwrap();
    click(&mut l, "play-button");
    assert!(play(&l));
    l.step(&RightClick(mark("recent-row"))).unwrap();
    assert!(has(&l, "context-menu"));
    l.step(&Key("Escape".into())).unwrap();
    click(&mut l, "recent-row");
    assert!(matches!(l.app().page().route, Route::Episode(_)));
}

#[test]
fn b2_a_picture_that_fills_its_box_has_no_dark_edge_in_a_light_theme() {
    for width in [1440, 800] {
        let mut l =
            Lab::new(&Setup { page: "/content-feed".into(), width, height: 900, ..Default::default() }).unwrap();
        // A video, and a square cover where that is what fills the box.
        let rows = l.app().store.releases.view(&Filter::All).ready().unwrap().to_vec();
        l.seed_releases(Filter::All, Ok(vec![rows[if width == 1440 { 5 } else { 8 }].clone()]));
        l.theme("gravify/Fog").unwrap();
        l.step(&Hover(mark("whats-new-title"))).unwrap();
        l.wait(600);
        let column = area(&l, "release-0")[0];
        let all = l.outcome().elements;
        let [x, y, w, h] = all.iter().find(|e| e.name == "entity-image" && e.rect[0] > column).unwrap().rect;
        let look = shot(&mut l);
        let inside = look(x + w / 2., y + 2.).min(look(x + 2., y + h / 2.));
        let corner = (0..6).flat_map(|i| (0..6).map(move |j| (i as f32, j as f32))).map(|(i, j)| look(x + i, y + j));
        let darkest = corner.min().unwrap();
        assert!(darkest + 12 >= inside, "{width}: {darkest} in the corner, {inside} in the picture");
    }
}

#[test]
fn recents_stack_the_covers_of_a_group_without_a_name() {
    let mut l = page("/recents");
    let of = |l: &Lab, name: &str, n: usize| {
        let row = l.outcome().elements.into_iter().filter(|e| e.name == "recent-row").nth(n).unwrap().rect;
        let inside =
            |e: &gravify_lab::Element| e.rect[0] >= row[0] && e.rect[1] >= row[1] && e.rect[1] < row[1] + row[3];
        l.outcome().elements.into_iter().filter(|e| e.name == name && inside(e)).map(|e| e.rect).collect::<Vec<_>>()
    };
    assert!(of(&l, "recent-stack", 0).is_empty(), "one that has a name shows its own cover");
    for (row, own) in [(3, false), (6, true)] {
        l.step(&Hover(mark(&format!("recent-row#{row}")))).unwrap();
        let area = of(&l, "entity-image", row)[0];
        let stack = of(&l, "recent-stack", row);
        assert_eq!((stack.len(), area[2]), (3, 64.));
        // The last one is painted first. Each stands further to the right than the one before it and shows at the right.
        for pair in stack.windows(2) {
            let ([behind, before], right) = ([pair[0], pair[1]], |r: [f32; 4]| r[0] + r[2]);
            assert!(behind[0] > before[0] && behind[2] < before[2] && right(behind) > right(before) + 2., "{pair:?}");
        }
        for r in &stack {
            assert!(r[0] >= area[0] && r[1] >= area[1] && r[0] + r[2] <= area[0] + 66. && r[1] + r[3] <= area[1] + 64.);
        }
        assert_eq!(of(&l, "recent-stack-parent", row).len(), usize::from(own));
        assert!(of(&l, "play-button", row).is_empty());
    }
}

#[test]
fn recents_group_opens_and_closes_what_was_played() {
    let mut l = page("/recents");
    let rows = |l: &Lab| area(l, "infinite-scroll-list")[3];
    let closed = rows(&l);
    assert!(!has(&l, "recent-child"));
    click(&mut l, "recent-expand");
    l.wait(500);
    assert_eq!(l.app().page().route, Route::Recents);
    assert!(has(&l, "recent-child"));
    assert_eq!(rows(&l), closed + 3. * 72.);
    click(&mut l, "recent-expand");
    l.wait(500);
    assert!(!has(&l, "recent-child"));
    assert_eq!(rows(&l), closed);
}

#[test]
fn recents_days_keep_a_distance() {
    use gravify_state::feeds::{History, Recent};
    let day = || Recent::Date("Today".into());
    let item = || Recent::Item(std::sync::Arc::new(gravify_model::EntityCard::default().into()));
    let list = History::new(vec![day(), item(), item(), day(), item()]);
    let tops: Vec<f32> = (0..=5).map(|i| list.top(i, &[])).collect();
    assert_eq!(tops, [0., 45., 117., 213., 258., 330.]);
    // The second entry shows 100 px of what is below it.
    assert_eq!(list.top(3, &[(2, 100.)]), 313.);
    for (i, top) in tops.into_iter().take(5).enumerate() {
        assert_eq!(list.first(top, &[]), i);
    }
}

#[test]
fn l51_local_files_use_the_paged_library_table() {
    let mut l = page("/collection/local-files");
    assert!(l.requests().contains(&Query::Collection(Collection::Local, 0)));
    assert!(has(&l, "tracklist-row"));
    assert!(l.outcome().elements.iter().filter(|e| e.name == "tracklist-row").count() < 32);
    l.step(&DoubleClick(mark("tracklist-row"))).unwrap();
    assert!(l.effects().iter().any(|e| matches!(e, Effect::Player(_))));
}

/// They were a table of songs, without filters and with an order by artist and album.
#[test]
fn saved_episodes_have_rows_filters_and_orders_of_their_own() {
    let mut l = page("/collection/your-episodes");
    assert!(l.requests().contains(&Query::Collection(Collection::Episodes, 0)));
    let rows = |l: &Lab| l.outcome().elements.iter().filter(|e| e.name == "episode-card").count();
    assert!((1..12).contains(&rows(&l)), "{} rows", rows(&l));
    assert!(!has(&l, "tracklist-row"));
    assert!(has(&l, "creator-link"));

    // Without an order of its own the list plays from this episode on.
    click(&mut l, "episode-row-play");
    let start = l.effects().iter().find_map(|e| match e {
        Effect::Player(Command::PlayContext { uri, start, .. }) => Some((uri.is_your_episodes(), start.is_some())),
        _ => None,
    });
    assert_eq!(start, Some((true, true)));

    // One filter at a time. It needs all of the episodes.
    let filters = ["episodes-unplayed", "episodes-progress", "episodes-video"];
    assert!(filters.iter().all(|f| has(&l, f)));
    click(&mut l, "episodes-progress");
    l.wait(3000);
    assert_eq!(filters.map(|f| has(&l, f)), [false, true, false]);
    let shown = l.outcome().elements.iter().filter(|e| e.name == "episode-progress").count();
    assert!(rows(&l) > 0 && shown >= rows(&l) - 1, "{shown} of {} have begun", rows(&l));
    click(&mut l, "clear-filter");
    assert!(filters.iter().all(|f| has(&l, f)));

    click(&mut l, "combobox");
    for order in ["Title", "Recently added", "Release date", "Creator"] {
        assert!(has(&l, &format!("menu-item: {order}")), "{order}");
    }
    click(&mut l, "menu-item: Title");
    l.wait(3000);
    click(&mut l, "episode-row-play");
    let items = l.effects().iter().find_map(|e| match e {
        Effect::Player(Command::PlayItems { items, start, .. }) => Some((items.len(), *start)),
        _ => None,
    });
    assert_eq!(items, Some((3000, 0)), "they play in the order that is shown");
}

#[test]
fn e27_author_header_follow_menu_and_books() {
    let mut l = page("/author/writer");
    click(&mut l, "follow-button");
    assert!(l.effects().iter().any(|e| matches!(e, Effect::Change(Change::Save { .. }))));
    click(&mut l, "more-button");
    assert!(has(&l, "menu-item: Share"));
    l.step(&Key("Escape".into())).unwrap();
    click(&mut l, "play-button");
    assert!(play(&l));
    l.step(&RightClick(mark("author-book-0"))).unwrap();
    assert!(has(&l, "context-menu"));
    l.step(&Key("Escape".into())).unwrap();
    // The buttons for sharing and the menu come with the pointer.
    click(&mut l, "book-more");
    assert!(has(&l, "context-menu"));
    l.step(&Key("Escape".into())).unwrap();
    click(&mut l, "share-button");
    assert!(l.effects().iter().any(|e| matches!(e, Effect::Copy(_))));
    click(&mut l, "author-book-0");
    assert!(matches!(l.app().page().route, Route::Show(_)));
}

#[test]
fn e27_five_books_stand_on_the_author_page_and_all_on_their_own() {
    let mut l = page("/author/writer");
    let row =
        |l: &Lab, n: usize| l.outcome().elements.iter().find(|e| e.name == format!("author-book-{n}")).map(|e| e.rect);
    let first = row(&l, 0).unwrap();
    assert_eq!((first[2], first[3]), (816., 184.));
    click(&mut l, "see-all-link");
    assert!(matches!(l.app().page().route, Route::Bibliography(_)));
    l.step(&Hover(mark("author-book-1"))).unwrap();
    l.step(&Wheel(20.)).unwrap();
    l.wait(800);
    assert!(row(&l, 6).is_some());
    l.act(Action::Go(Route::Author("writer".into()).into()));
    l.wait(300);
    l.step(&Hover(mark("author-book-1"))).unwrap();
    l.step(&Wheel(20.)).unwrap();
    l.wait(800);
    assert!(row(&l, 4).is_some() && row(&l, 5).is_none());
}

#[test]
fn a_locked_book_opens_its_page_instead_of_playing() {
    let mut l = page("/author/writer");
    l.step(&Hover(mark("author-book-0"))).unwrap();
    l.step(&Wheel(3.)).unwrap();
    l.wait(800);
    click(&mut l, "locked");
    assert!(!play(&l));
    assert!(matches!(l.app().page().route, Route::Show(_)));
}

#[test]
#[cfg_attr(not(windows), ignore = "positions measured with the fonts of Windows")]
fn paired_reference_layout() {
    let folder = std::env::var_os("GRAVIFY_PEOPLE_RENDERS").map(std::path::PathBuf::from);
    for (width, height, scale) in
        [(800, 600, 1.), (1440, 900, 1.), (1920, 1080, 1.), (1440, 900, 1.25), (1440, 900, 1.5)]
    {
        let mut l = Lab::new(&Setup { width, height, scale, ..Default::default() }).unwrap();
        l.act(Action::DragLeft(if width == 800 { 320 } else { 420 }));
        for (name, path) in [
            ("whats-new", "/content-feed"),
            ("recents", "/recents"),
            ("author", "/author/writer"),
            ("show", "/show/demo"),
            ("episode", "/episode/demo"),
            ("audiobook", "/show/book"),
            ("profile", "/user/mira"),
            ("foreign", "/user/other"),
            ("following", "/user/mira/following"),
            ("followers", "/user/mira/followers"),
            ("local", "/collection/local-files"),
            ("your-episodes", "/collection/your-episodes"),
        ] {
            l.act(Action::Go(Location::parse(path).unwrap()));
            l.wait(300);
            let o = l.outcome();
            if let Some(folder) = &folder {
                let stem = format!("paired-{name}-{width}x{height}-{}", scale * 100.);
                std::fs::write(folder.join(format!("{stem}.json")), serde_json::to_vec(&o).unwrap()).unwrap();
                if scale == 1. && matches!(name, "whats-new" | "recents" | "author" | "local" | "your-episodes") {
                    std::fs::write(folder.join(format!("{stem}.png")), l.png().unwrap()).unwrap();
                }
            }
            assert!(!has(&l, "error-page"), "{name}");
            if scale != 1. {
                continue;
            }
            let rect = |key: &str| {
                o.elements.iter().find(|e| e.name == key).unwrap_or_else(|| panic!("missing {name}/{key}")).rect
            };
            if name == "show" && width == 1440 {
                assert!((rect("trailer-component")[2] - 911.).abs() <= 1.);
            }
            let title = match name {
                "whats-new" => "whats-new-title",
                "recents" => "recents-title",
                "following" | "followers" => {
                    assert_eq!(rect("rich-title-row-shelf-header")[1], 128.);
                    assert_eq!(rect("grid-container")[1], if name == "followers" { 208. } else { 260. });
                    continue;
                }
                _ => "entity-header",
            };
            let [_, y, w, h] = rect(title);
            if title == "entity-header" {
                assert_eq!(
                    w,
                    match width {
                        800 => 416.,
                        1440 => 956.,
                        _ => 1436.,
                    }
                );
            }
            match name {
                "whats-new" => assert!((y - if width == 800 { 236. } else { 200. }).abs() <= 1., "{width} {y}"),
                "recents" => assert_eq!(y, 112.),
                _ => assert_eq!(
                    (y, h),
                    (
                        64.,
                        match width {
                            800 => 186.,
                            1440 => 270.,
                            _ => 324.,
                        }
                    ),
                    "{name}"
                ),
            }
        }
    }
}

#[test]
fn b5_notification_time_read_transition_navigation_and_close() {
    use gravify_model::{EntityCard, Uri, UriKind};
    use gravify_state::{
        feeds::{Update, Updates},
        Event,
    };
    let mut l = page("/");
    l.event(Event::Updates(Updates {
        items: vec![Update {
            item: EntityCard {
                uri: Uri::parse("spotify:internal:podcast:episode:demo").unwrap(),
                title: "New episode".into(),
                kind: UriKind::Episode,
                ..Default::default()
            },
            age: "5 min".into(),
            unread: true,
            ..Default::default()
        }],
        latest: Some("latest".into()),
        next: Some("next".into()),
        ..Default::default()
    }));
    assert!(has(&l, "updates-unread"));
    click(&mut l, "user-widget-link");
    assert!(has(&l, "user-update-time"));
    assert!(has(&l, "user-update-unread"));
    assert!(l.effects().contains(&Effect::FetchUpdates(Some("next".into()))));
    click(&mut l, "user-update");
    assert!(!has(&l, "user-widget-menu"));
    assert!(!l.app().updates.items[0].unread);
    assert!(l.effects().contains(&Effect::ResetUpdates("latest".into())));
    assert_eq!(l.app().page().route, Route::Episode("demo".into()));
}

#[test]
fn a_long_update_wraps_and_a_person_stands_on_a_smaller_picture() {
    use gravify_state::{
        feeds::{Update, Updates},
        Event,
    };
    let entry = |title: &str, people: usize| {
        let mut entry = Update { age: "2 w".into(), avatars: vec![Default::default(); people], ..Default::default() };
        entry.item.title = title.into();
        entry
    };
    let long = "Somebody with a long name saved your playlist with a long name";
    let mut l = Lab::new(&Setup { width: 1440, height: 900, page: "/".into(), ..Default::default() }).unwrap();
    l.event(Event::Updates(Updates { items: vec![entry("Short", 0), entry(long, 1)], ..Default::default() }));
    click(&mut l, "user-widget-link");
    l.wait(200);
    let rects = |name: &str| -> Vec<[f32; 4]> {
        l.outcome().elements.into_iter().filter(|e| e.name == name).map(|e| e.rect).collect()
    };
    let (rows, texts, times) = (rects("user-update"), rects("user-update-text"), rects("user-update-time"));
    assert_eq!(rows[1][1] - rows[0][1], 64.);
    assert!(texts[0][3] < 20. && texts[1][3] > 30., "{texts:?}");
    // On the last line, wherever that ends.
    assert!((times[1][1] + times[1][3] - texts[1][1] - texts[1][3]).abs() < 2., "{texts:?} {times:?}");
    assert!((texts[1][1] + texts[1][3] / 2. - rows[1][1] - 32.).abs() < 1.);
}

#[test]
fn b6_empty_updates() {
    let mut l = page("/");
    click(&mut l, "user-widget-link");
    assert!(has(&l, "updates-empty"));
    assert!(!has(&l, "user-update"));
}

#[test]
fn failed_updates_wait_for_the_menu_to_reopen() {
    use gravify_state::{
        feeds::{Update, Updates},
        Event,
    };
    let mut l = page("/");
    l.event(Event::Updates(Updates {
        items: vec![Update::default()],
        next: Some("next".into()),
        ..Default::default()
    }));
    click(&mut l, "user-widget-link");
    let requests = |l: &Lab| l.effects().iter().filter(|e| matches!(e, Effect::FetchUpdates(_))).count();
    assert_eq!(requests(&l), 1);
    l.event(Event::UpdatesFailed);
    l.wait(150);
    assert_eq!(requests(&l), 1);
    assert!(has(&l, "user-update"));
    l.step(&Key("Escape".into())).unwrap();
    click(&mut l, "user-widget-link");
    assert_eq!(requests(&l), 2);
    assert!(l.effects().contains(&Effect::FetchUpdates(None)));
}

#[test]
fn the_dots_of_recents_stand_where_the_official_ones_do() {
    // Measured in a window of 1440x900: the middle at 509.
    let mut l = gravify_lab::Lab::new(&gravify_lab::Setup { width: 1440, height: 900, ..Default::default() }).unwrap();
    l.hold_answers(true);
    l.act(gravify_state::Action::Go(gravify_state::Route::Recents.into()));
    l.wait(600);
    let dots = l.outcome().elements.iter().find(|e| e.name == "loadingIcon").map(|e| e.rect).unwrap();
    assert!((dots[1] + dots[3] / 2. - 509.).abs() <= 1., "{dots:?}");
}
