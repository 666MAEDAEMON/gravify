//! Colors and geometry of the album, artist, playlist, Liked Songs and profile pages, read from the pixels and marks of a render.
use gravify_lab::{as_wide_as_words, Lab, Setup, Step, Target};
use gravify_model::{HeaderColors, RgbColor, Uri};
use gravify_state::{Action, Change, Query, View};

fn page(path: &str) -> Lab {
    let mut lab = Lab::new(&Setup { page: path.into(), width: 1440, height: 900, ..Setup::default() }).unwrap();
    // A page fades in.
    lab.wait(1000);
    lab
}

fn place(lab: &Lab, name: &str) -> [f32; 4] {
    lab.outcome().elements.iter().find(|e| e.name == name).unwrap_or_else(|| panic!("no {name}")).rect
}

struct Pixels(Vec<u8>, usize);

impl Pixels {
    fn of(lab: &mut Lab) -> Self {
        let bytes = lab.png().unwrap();
        let mut reader = png::Decoder::new(bytes.as_slice()).read_info().unwrap();
        let mut pixels = vec![0; reader.output_buffer_size()];
        let width = reader.next_frame(&mut pixels).unwrap().width as usize;
        Self(pixels, width)
    }
    fn at(&self, x: f32, y: f32) -> [u8; 3] {
        let i = (y as usize * self.1 + x as usize) * 4;
        [self.0[i], self.0[i + 1], self.0[i + 2]]
    }
}

fn close(got: [u8; 3], expected: [u8; 3], by: u8, what: &str) {
    assert!(got.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= by), "{what}: {got:?}, not {expected:?}");
}

const RED: HeaderColors = HeaderColors {
    top: RgbColor::new(207, 32, 32),
    bottom: RgbColor::new(101, 0, 0),
    quiet: Some(RgbColor::new(255, 190, 179)),
};

#[test]
fn a_header_runs_between_the_colors_of_its_palette_and_fades_below() {
    let mut lab = page("/playlist/small");
    lab.seed_shades(RED);
    // The palette fades in when it comes after the page.
    lab.wait(400);
    let [x, y, w, h] = place(&lab, "entity-header");
    let (x, end) = (x + w - 20., y + h);
    let pixels = Pixels::of(&mut lab);
    // Read from captures of the official client at three sizes.
    close(pixels.at(x, y + 1.), [207, 32, 32], 2, "top");
    close(pixels.at(x, end - 2.), [101, 0, 0], 2, "end of the header");
    close(pixels.at(x, end + 1.), [75, 5, 5], 2, "below the header");
    close(pixels.at(x, end + 60.), [56, 10, 10], 2, "60 below");
    close(pixels.at(x, end + 174.), [18, 18, 18], 1, "174 below");
}

/// Mean of the red channel and the distance from it over 20 pixels of a row, for each row.
fn rows(pixels: &Pixels, x: f32, y: f32, count: usize) -> Vec<(f32, f32)> {
    let row = |y: f32| (0..20).map(move |i| pixels.at(x + i as f32, y)[0] as f32);
    (0..count)
        .map(|n| {
            let mean = row(y + n as f32).sum::<f32>() / 20.;
            (mean, row(y + n as f32).map(|v| (v - mean).abs()).sum::<f32>() / 20.)
        })
        .collect()
}

#[test]
fn the_grain_ends_without_an_edge() {
    let mut lab = page("/");
    let [x, y, _, h] = place(&lab, "home-gradient");
    let pixels = Pixels::of(&mut lab);
    let around = rows(&pixels, x + 1., y + h - 4., 12);
    assert!(around.windows(2).all(|r| (r[0].0 - r[1].0).abs() < 0.6), "{around:?}");
    // The page itself is one color, as in the captures.
    assert!(around[5..].iter().all(|&r| r == (18., 0.)), "{around:?}");

    let mut lab = page("/collection/tracks");
    let [x, y, w, h] = place(&lab, "entity-header");
    let pixels = Pixels::of(&mut lab);
    let grain = |y: f32| rows(&pixels, x + w - 21., y, 8).iter().map(|r| r.1).sum::<f32>() / 8.;
    let (above, below) = (grain(y + h - 9.), grain(y + h + 1.));
    assert!(above > 0.1 && below > above / 2., "{above} above the end of the header, {below} below");
    let page = rows(&pixels, x + w - 21., y + h + 233., 4);
    assert!(page.iter().all(|&r| r == (18., 0.)), "{page:?}");
}

#[test]
fn the_bar_covers_the_header_step_by_step_and_gets_its_title_when_the_header_is_gone() {
    let mut lab = page("/playlist/public");
    lab.seed_shades(RED);
    let [x, y, w, h] = place(&lab, "entity-header");
    let titled = |lab: &Lab| lab.outcome().elements.iter().any(|e| e.name == "topbar-title");
    lab.step(&Step::Hover(named("entityTitle"))).unwrap();
    let mut partly = 0;
    let mut gone = false;
    for _ in 0..40 {
        lab.wait(600);
        lab.seed_shades(RED);
        let scrolled = y - place(&lab, "entity-header")[1];
        if scrolled >= h {
            gone = true;
            break;
        }
        assert!(!titled(&lab), "a title at {scrolled} of {h}");
        let covers = ((scrolled - 76.) / 110.).clamp(0., 1.);
        partly += usize::from(covers > 0. && covers < 1.);
        let mix = |a: u8, b: u8, part: f32| (f32::from(a) + (f32::from(b) - f32::from(a)) * part).round() as u8;
        let down = (scrolled + 2.) / h;
        let expected = [(207, 101), (32, 0), (32, 0)].map(|(top, end)| mix(mix(top, end, down), end, covers));
        close(Pixels::of(&mut lab).at(x + w - 20., y + 2.), expected, 3, &format!("{scrolled} px down"));
        lab.step(&Step::Wheel(0.3)).unwrap();
    }
    assert!(gone && partly > 1);
    assert!(titled(&lab));
}

#[test]
fn a_header_without_a_palette_ends_at_half_its_light() {
    let mut lab = page("/collection/tracks");
    let [x, y, w, h] = place(&lab, "entity-header");
    let (x, end) = (x + w - 20., y + h);
    let pixels = Pixels::of(&mut lab);
    // Grain lies on such a header.
    close(pixels.at(x, y + 1.), [82, 59, 160], 5, "top");
    close(pixels.at(x, end - 2.), [41, 30, 80], 5, "end of the header");
    close(pixels.at(x, end + 1.), [33, 24, 64], 5, "below the header");
    close(pixels.at(x, end + 116.), [26, 21, 41], 5, "116 below");
}

#[test]
fn a_profile_takes_its_color_from_the_portrait() {
    let mut lab = page("/user/other");
    let store = &lab.app().store;
    let View::Ready(profile) = store.profiles.view(&"other".into()) else { panic!("no profile") };
    let url = lab.requests().iter().find_map(|q| if let Query::Tint(url) = q { Some(url.clone()) } else { None });
    let View::Ready(Some(tint)) = store.tints.view(&url.expect("no color was asked for")) else { panic!("no color") };
    let tint = *tint;
    assert_ne!(Some(tint), profile.color);
    let header = place(&lab, "entity-header");
    let top = Pixels::of(&mut lab).at(header[0] + header[2] - 40., header[1] + 4.);
    close(top, [tint.r, tint.g, tint.b], 14, "the top of the header");

    lab.step(&Step::Hover(gravify_lab::Target::Name("entity-header".into()))).unwrap();
    lab.step(&Step::Wheel(5.)).unwrap();
    lab.wait(1000);
    let bar = place(&lab, "topbar");
    let ground = Pixels::of(&mut lab).at(bar[0] + bar[2] - 40., bar[1] + 8.);
    let dark = |c: u8| (c as f32 * 0.4).round() as u8;
    close(ground, [dark(tint.r), dark(tint.g), dark(tint.b)], 1, "the bar over the scrolled page");
}

#[test]
fn a_profile_without_a_portrait_is_gray() {
    let mut lab = page("/user/empty");
    let header = place(&lab, "entity-header");
    let top = Pixels::of(&mut lab).at(header[0] + header[2] - 40., header[1] + 4.);
    close(top, [0x53; 3], 10, "the top of the header");
}

#[test]
fn the_numbers_of_a_profile_break_after_a_bullet_into_lines_of_twenty_pixels() {
    let mut lab = Lab::new(&Setup { page: "/user/other".into(), width: 800, height: 600, ..Setup::default() }).unwrap();
    lab.act(Action::DragLeft(280));
    lab.wait(1000);
    let (first, second) = (place(&lab, "profile-followers"), place(&lab, "profile-following"));
    let cover = place(&lab, "user-image");
    assert_eq!(second[1] - first[1], 20.);
    assert!(second[0] < first[0], "{first:?} {second:?}");
    assert!((second[1] + 20. - cover[1] - cover[3]).abs() <= 1., "{second:?} {cover:?}");
    // A short name stays large on a narrow page.
    assert!(place(&lab, "h1")[3] > 50.);
}

fn all(lab: &Lab, name: &str) -> Vec<[f32; 4]> {
    lab.outcome().elements.iter().filter(|e| e.name == name).map(|e| e.rect).collect()
}
/// Left edge of the 24 px artwork of the buttons, from the left edge of the row.
fn bar(lab: &Lab, names: &[&str]) -> Vec<f32> {
    let row = place(lab, "action-bar-row");
    names
        .iter()
        .map(|name| {
            let own = lab.outcome().elements.into_iter().find(|e| e.name == *name && e.rect[1] >= row[1] - 8.);
            let r = own.unwrap_or_else(|| panic!("no {name}")).rect;
            r[0] - row[0]
        })
        .collect()
}
fn step(lab: &mut Lab, step: Step) {
    lab.step(&step).unwrap();
    lab.wait(300);
}
fn named(name: &str) -> Target {
    Target::Name(name.into())
}

#[test]
fn the_buttons_stand_in_the_order_and_places_of_the_desktop_client() {
    // The spacing of a page this wide. The comparison with the desktop client checks the narrower ones.
    let own = page("/playlist/small");
    let names = ["watch-feed-entity-button", "shuffle-button", "invite-button", "more-button"];
    assert_eq!(bar(&own, &names), [80., 142., 198., 254.]);
    let foreign = page("/playlist/public");
    let names = ["shuffle-button", "mix-button", "add-button", "more-button"];
    assert_eq!(bar(&foreign, &names), [142., 198., 254., 310.]);
    let album = page("/album/x");
    let names = ["watch-feed-entity-button", "shuffle-button", "add-button", "more-button"];
    assert_eq!(bar(&album, &names), [80., 142., 198., 254.]);
}

#[test]
fn a_list_that_can_be_edited_has_a_row_of_pills_above_its_songs() {
    let own = page("/playlist/small");
    let (mix, details) = (place(&own, "toolbar-mix"), place(&own, "toolbar-details"));
    assert_eq!((mix[3], details[3]), (32., 32.));
    assert!(as_wide_as_words(mix[2], 76.) && as_wide_as_words(details[2], 149.), "{mix:?} {details:?}");
    let row = place(&own, "action-bar");
    let list = place(&own, "columnheader");
    let gap = |lab: &Lab| place(lab, "columnheader")[1] - place(lab, "action-bar")[1] - place(lab, "action-bar")[3];
    assert_eq!(list[1] - row[1] - row[3], gap(&page("/playlist/public")) + 42.);
}

#[test]
fn songs_carry_badges_for_explicit_words_and_for_videos() {
    let tall = page("/playlist/small");
    let (title, badge) = (all(&tall, "tracklist-row-title")[1], place(&tall, "explicit-badge"));
    assert_eq!((badge[0], badge[2], badge[3]), (title[0], 16., 16.));
    assert!(badge[1] > title[1] + title[3]);
    place(&tall, "video-badge");

    let mut album = page("/album/x");
    step(&mut album, Step::Click(named("combobox")));
    step(&mut album, Step::Click(named("menu-item: Compact")));
    step(&mut album, Step::Key("Escape".into()));
    let (title, badge) = (all(&album, "tracklist-row-title")[1], place(&album, "explicit-badge"));
    assert!((badge[0] - title[0] - title[2] - 8.).abs() < 0.1, "8 px behind the title");
    let row = all(&album, "tracklist-row")[1];
    assert_eq!(badge[1] - row[1], 9.);
}

#[test]
fn selected_neighbors_join_into_one_lighter_block() {
    let mut lab = page("/playlist/small");
    step(&mut lab, Step::Click(named("tracklist-row")));
    step(&mut lab, Step::ModifiedClick("shift".into(), named("tracklist-row#1")));
    step(&mut lab, Step::Hover(named("entityTitle")));
    let rows = all(&lab, "tracklist-row");
    let pixels = Pixels::of(&mut lab);
    let [x, y, _, h] = rows[0];
    let light = pixels.at(x + 5., y + h / 2.);
    // White at 30 % over the page, which is nearly 18 there.
    close(light, [89, 89, 89], 12, "a selected row");
    close(pixels.at(x + 1., y + h - 1.), light, 6, "no corner between two selected rows");
    let end = rows[1];
    assert!(pixels.at(x, end[1] + end[3] - 1.)[1] < light[1] - 20, "a corner at the end of the block");
}

#[test]
fn the_facts_of_a_header_go_to_a_line_of_their_own_when_there_is_no_room() {
    let line = |width: u32| {
        let mut lab =
            Lab::new(&Setup { page: "/playlist/small".into(), width, height: 600, ..Setup::default() }).unwrap();
        lab.wait(1000);
        let title = lab.outcome().elements.into_iter().find(|e| e.name == "entityTitle").unwrap().rect;
        let link = place(&lab, "creator-link");
        link[1] - title[1] - title[3]
    };
    // The name of the owner moves up by a line.
    assert!(line(800) < line(1440));
}

#[test]
fn the_badge_of_an_artist_stands_between_the_name_and_the_listeners() {
    let mut lab = page("/artist/x");
    lab.wait(300);
    let (name, badge, listeners) = (
        place(&lab, "adaptiveEntityTitle"),
        place(&lab, "artist-verified-badge"),
        place(&lab, "artist-monthly-listeners"),
    );
    assert_eq!(badge[1] + badge[3] + 4. + 5., listeners[1]);
    assert!((name[1] + name[3] - 2. - badge[1]).abs() < 1.1, "{name:?} {badge:?}");
}

#[test]
fn the_tags_of_liked_songs_end_in_a_round_white_arrow() {
    let mut lab =
        Lab::new(&Setup { page: "/collection/tracks".into(), width: 800, height: 600, ..Setup::default() }).unwrap();
    lab.wait(1000);
    let next = place(&lab, "carousel-next-button");
    assert_eq!((next[2], next[3]), (32., 32.));
    close(Pixels::of(&mut lab).at(next[0] + 5., next[1] + 16.), [255, 255, 255], 2, "the arrow");
    assert!(all(&lab, "carousel-prev-button").is_empty());
    step(&mut lab, Step::Click(named("carousel-next-button")));
    lab.wait(500);
    place(&lab, "carousel-prev-button");
}

#[test]
fn choices_name_their_group_and_mark_the_chosen_one_in_green() {
    let mut lab = page("/album/x");
    let picker = place(&lab, "combobox");
    step(&mut lab, Step::Click(named("combobox")));
    let menu = place(&lab, "context-menu");
    // Compact, List: 8 + 33 + 2 x 32 + 8, ending where the button ends.
    assert_eq!(menu[3], 113.);
    assert!((menu[0] + menu[2] - picker[0] - picker[2]).abs() < 0.6);
    let (compact, list) = (place(&lab, "menu-item: Compact"), place(&lab, "menu-item: List"));
    assert_eq!((compact[1] - menu[1], list[1] - menu[1]), (41., 73.));
    let pixels = Pixels::of(&mut lab);
    let green = |row: [f32; 4]| {
        let spot = |i: i32| pixels.at(row[0] + 40. + i as f32, row[1] + 16.);
        (0..60).any(|i| matches!(spot(i), [r, g, _] if g > 150 && r < 100))
    };
    assert!(green(list) && !green(compact));
}

#[test]
fn the_sort_menu_of_the_library_marks_the_order_and_the_view_in_green() {
    let mut lab = page("/");
    step(&mut lab, Step::Click(named("sort-and-view-picker")));
    lab.wait(500);
    let [x, y, w, h] = place(&lab, "sort-and-view-menu");
    let pixels = Pixels::of(&mut lab);
    let green = |x: f32, y: f32| matches!(pixels.at(x, y), [r, g, _] if g > 120 && r < 90);
    // The arrow has a shaft in the middle of the row.
    assert!((-6..6).all(|i| green(x + w - 28., y + 57. + i as f32)));
    // The chosen view stands on a small square with its icon in green.
    let cell = [x + 12. + 48., y + h - 44.];
    close(pixels.at(cell[0] + 3., cell[1] + 3.), [54, 54, 54], 2, "a corner");
    assert!((0..16).any(|i| green(cell[0] + 28., cell[1] + 8. + i as f32)));
}

#[test]
fn a_song_that_cannot_be_played_stands_at_forty_percent() {
    let mut lab = page("/playlist/public");
    let list = Uri::playlist("public");
    let song = lab.app().store.playlists.view(&list).ready().unwrap().rows.get(0).unwrap().content.uri().clone();
    let row = place(&lab, "tracklist-row");
    let cover = (place(&lab, "tracklist-row-title")[0] - 32., row[1] + row[3] / 2.);
    let read = |lab: &mut Lab| {
        let pixels = Pixels::of(lab);
        (pixels.at(cover.0, cover.1), pixels.at(cover.0 - 26., cover.1))
    };
    let (full, ground) = read(&mut lab);
    assert!(full.iter().zip(ground).any(|(a, b)| a.abs_diff(b) > 30), "{full:?} on {ground:?}");
    lab.act(Action::Do(Change::Hide { uri: song, context: Some(list), to: true }));
    lab.wait(400);
    let (dim, ground) = read(&mut lab);
    let expected = std::array::from_fn(|i| {
        let (cover, ground) = (f32::from(full[i]), f32::from(ground[i]));
        (ground + (cover - ground) * 0.4).round() as u8
    });
    close(dim, expected, 2, "cover");
}

#[test]
fn a_pill_of_the_toolbar_grows_under_the_pointer_and_keeps_its_color() {
    let mut lab = page("/playlist/small");
    let [x, y, w, h] = place(&lab, "toolbar-add");
    let read = |lab: &mut Lab| {
        let pixels = Pixels::of(lab);
        (pixels.at(x + 27. + 4., y + 3.), pixels.at(x - 1., y + h / 2.))
    };
    let (inside, beside) = read(&mut lab);
    step(&mut lab, Step::Hover(named("toolbar-add")));
    let (hovered, edge) = read(&mut lab);
    close(hovered, inside, 1, "the pill under the pointer");
    assert!(edge.iter().zip(beside).any(|(a, b)| *a > b + 5), "{w}x{h} does not grow: {edge:?}, {beside:?}");
}

#[test]
fn a_row_named_in_the_address_is_chosen_without_a_ring_and_a_visible_one_does_not_scroll() {
    let lab = page("/album/x");
    let song = lab.app().store.albums.view(&Uri::album("x")).ready().unwrap().rows.get(0).unwrap().uri.clone();
    let mut lab = page(&format!("/album/x?highlight={song}"));
    assert_eq!(lab.app().scroll_top, 0.);
    let row = place(&lab, "selected-track-row");
    assert_eq!(row, place(&lab, "tracklist-row"));
    // The row has the focus, so that its button and its dots show without the pointer.
    let play = place(&lab, "row-play-button");
    place(&lab, "row-more-button");
    let cell = place(&lab, "focused-track-cell");
    let pixels = Pixels::of(&mut lab);
    let ground = pixels.at(row[0] + row[2] / 2., row[1] + 4.);
    close(pixels.at(cell[0] + cell[2] / 2., cell[1] + 2.), ground, 6, "where the ring would be");
    // The triangle is 10 wide and 11 high.
    let middle = (play[0] + play[2] / 2., play[1] + play[3] / 2.);
    let white = |x: f32, y: f32| pixels.at(middle.0 + x, middle.1 + y)[0] > 200;
    assert!(white(-3., 0.) && white(3., 0.) && !white(-6., 0.) && !white(-3., -6.5));
    // The arrow keys bring the ring.
    step(&mut lab, Step::Key("Down".into()));
    let cell = place(&lab, "focused-track-cell");
    let pixels = Pixels::of(&mut lab);
    close(pixels.at(cell[0] + cell[2] / 2., cell[1] + 2.), [255, 255, 255], 40, "ring");
}

#[test]
fn the_length_of_a_selected_song_keeps_its_color() {
    let mut lab = page("/playlist/small");
    // The middle of the row is the link of the album.
    let [x, y, _, h] = place(&lab, "tracklist-row");
    step(&mut lab, Step::Click(Target::At(x + 3., y + h / 2.)));
    let row = place(&lab, "selected-track-row");
    let dots = place(&lab, "row-more-button");
    let pixels = Pixels::of(&mut lab);
    let brightest = (0..36)
        .flat_map(|x| (0..20).map(move |y| (x, y)))
        .map(|(x, y)| pixels.at(dots[0] - 40. + x as f32, row[1] + 18. + y as f32)[0])
        .max()
        .unwrap();
    assert!((150..=195).contains(&brightest), "{brightest}");
}

#[test]
fn the_letter_of_an_explicit_song_is_ten_pixels_high() {
    let mut lab = page("/playlist/small");
    let [x, y, w, h] = place(&lab, "explicit-badge");
    let pixels = Pixels::of(&mut lab);
    let lines = (0..h as usize).filter(|i| (0..w as usize).any(|n| pixels.at(x + n as f32, y + *i as f32)[0] > 150));
    assert_eq!(lines.count(), 10);
}
