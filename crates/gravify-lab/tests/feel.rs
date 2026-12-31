//! What makes the program feel quick: pages that begin with what is known, and lyrics that follow every jump.
use gravify_lab::{fake, Lab, Setup, Step, Target};
use gravify_model::Uri;
use gravify_state::{Action, Event, Route};

fn name(s: &str) -> Target {
    Target::Name(s.into())
}
fn lab(page: &str) -> Lab {
    Lab::new(&Setup { page: page.into(), ..Default::default() }).unwrap()
}
fn rect(l: &Lab, name: &str) -> Option<[f32; 4]> {
    l.outcome().elements.iter().find(|e| e.name == name && e.visible[3] > 0.).map(|e| e.rect)
}
fn shown(l: &Lab, name: &str) -> bool {
    rect(l, name).is_some()
}
/// The first thing on Home of that kind.
fn on_home(l: &Lab, kind: fn(&Uri) -> Option<Route>) -> Route {
    let home = l.app().store.home.view(&None).ready().unwrap();
    home.sections.iter().flat_map(|s| &s.items).find_map(|c| kind(&c.uri)).unwrap()
}

#[test]
fn a_page_begins_with_the_name_and_cover_that_led_to_it() {
    use gravify_model::UriKind::{Album, Artist, Playlist};
    for kind in [
        (|u| (u.kind() == Playlist).then(|| Route::of(u)).flatten()) as fn(&Uri) -> Option<Route>,
        |u| (u.kind() == Album).then(|| Route::of(u)).flatten(),
        |u| (u.kind() == Artist).then(|| Route::of(u)).flatten(),
    ] {
        let mut l = lab("/");
        let route = on_home(&l, kind);
        l.hold_answers(true);
        l.act(Action::Go(route.clone().into()));
        l.wait(400);
        let artist = matches!(route, Route::Artist(..));
        // The name in the middle of the header may get another size, and the cover stays where it is.
        let fixed = if artist { "entity-header" } else { "entity-image" };
        let before = rect(&l, fixed).unwrap_or_else(|| panic!("no header while {route:?} is loading"));
        assert!(artist || shown(&l, "h1"));
        assert!(shown(&l, "loading"), "the rows are still on their way");
        l.hold_answers(false);
        for _ in 0..30 {
            l.wait(16);
            assert_eq!(rect(&l, fixed), Some(before), "the header of {route:?} jumps");
        }
        assert!(!shown(&l, "loading"));
    }
}

#[test]
fn a_header_stands_from_the_first_frame_and_typing_a_search_moves_nothing() {
    let mut l = lab("/");
    let route = on_home(&l, |u| (u.kind() == gravify_model::UriKind::Playlist).then(|| Route::of(u)).flatten());
    let y = |l: &Lab, n: &str| rect(l, n).unwrap()[1];
    l.act(Action::Go(route.into()));
    assert!(shown(&l, "flying-page"));
    let first = y(&l, "entity-header");
    l.wait(400);
    assert_eq!(y(&l, "entity-header"), first);
    l.act(Action::Go(Route::LikedSongs.into()));
    l.wait(400);
    l.act(Action::Travel(-1));
    assert_eq!(y(&l, "entity-header"), first);
    l.wait(400);

    let search = |q: &str| Route::Search { query: q.into(), category: Default::default() };
    l.act(Action::Go(search("pap").into()));
    l.wait(400);
    let before = y(&l, "card-image");
    l.act(Action::Go(search("pape").into()));
    assert_eq!(y(&l, "card-image"), before);
    assert!(!shown(&l, "flying-page"));
}

#[test]
fn the_title_of_the_last_page_is_not_carried_into_the_next() {
    let mut l = lab("/");
    let a = on_home(&l, |u| (u.kind() == gravify_model::UriKind::Playlist).then(|| Route::of(u)).flatten());
    let b = on_home(&l, |u| (u.kind() == gravify_model::UriKind::Album).then(|| Route::of(u)).flatten());
    l.act(Action::Go(a.into()));
    l.wait(400);
    // Seen for the first time while it is loading, left, and opened again after it has arrived.
    l.hold_answers(true);
    l.act(Action::Go(b.clone().into()));
    l.act(Action::Travel(-1));
    l.hold_answers(false);
    l.wait(400);
    l.act(Action::Go(b.into()));
    let first = rect(&l, "h1").unwrap()[1] - rect(&l, "entity-header").unwrap()[1];
    l.wait(400);
    let rest = rect(&l, "h1").unwrap()[1] - rect(&l, "entity-header").unwrap()[1];
    assert!((first - rest).abs() < 0.1, "the title starts {first} below the header and ends at {rest}");
}

#[test]
fn liked_songs_keep_their_heart_and_color_while_they_load() {
    let mut l = lab("/");
    l.hold_answers(true);
    l.act(Action::Go(Route::LikedSongs.into()));
    l.wait(400);
    let [x, y, w, h] = rect(&l, "entity-image").unwrap();
    let points = [[x + w * 0.1, y + h * 0.1], [x + w / 2., y + h / 2.], [x + w + 8., y + 4.]];
    let look = |l: &mut Lab| {
        let png = l.png().unwrap();
        let mut reader = png::Decoder::new(std::io::Cursor::new(png)).read_info().unwrap();
        let mut all = vec![0; reader.output_buffer_size()];
        let info = reader.next_frame(&mut all).unwrap();
        points.map(|[x, y]| {
            let at = (y as usize * info.width as usize + x as usize) * 4;
            <[u8; 4]>::try_from(&all[at..at + 4]).unwrap()
        })
    };
    let before = look(&mut l);
    l.hold_answers(false);
    for _ in 0..4 {
        l.wait(16);
        assert_eq!(look(&mut l), before);
    }
}

fn play_at(l: &mut Lab, ms: u64) {
    let mut report = fake::playing();
    report.position_ms = ms;
    report.is_playing = true;
    l.event(Event::Player(Box::new(report)));
}

/// How far the active line is from the middle of the view.
fn off_center(l: &Lab) -> f32 {
    let area = rect(l, "lyrics-page").unwrap();
    let line = rect(l, "lyrics-active-line").expect("the active line is in view");
    (line[1] + line[3] / 2. - area[1] - area[3] / 2.).abs()
}

#[test]
fn lyrics_follow_a_song_that_is_moved_or_begins_again() {
    let mut l = lab("/lyrics");
    l.classic_lyrics();
    // As another device reports it. The line before the first starts at four seconds.
    play_at(&mut l, 100_000);
    l.wait(600);
    assert!(off_center(&l) < 40.);
    // Two lines on is no jump for the list, but it is one for the listener who scrolled away.
    l.step(&Step::Hover(name("lyrics-page"))).unwrap();
    l.step(&Step::Wheel(6.0)).unwrap();
    l.wait(800);
    play_at(&mut l, 110_000);
    l.wait(600);
    assert!(off_center(&l) < 40.);
    // From the start: nothing is sung yet, and the first line is where it was at the beginning.
    play_at(&mut l, 0);
    l.wait(200);
    assert!(!shown(&l, "lyrics-active-line"));
    let area = rect(&l, "lyrics-page").unwrap();
    let first = rect(&l, "lyrics-line").unwrap();
    assert!((first[1] - area[1] - 64.).abs() < 2., "the first line stands at {}", first[1] - area[1]);
}

#[test]
fn each_row_of_a_wrapped_line_has_its_own_underline() {
    use gravify_model::{LyricLine, Lyrics, LyricsSyncType};
    let words =
        "Every light along the harbor wall is waiting for the paper boats to carry all the evening home again tonight";
    let lines = vec![LyricLine { words: words.into(), start_ms: 1000, ..Default::default() }];
    let lyrics = Lyrics { sync_type: LyricsSyncType::LineSynced, lines, ..Default::default() };
    let mut l = lab("/album/x");
    l.classic_lyrics();
    let uri = l.app().player.playing.as_ref().unwrap().item.uri().clone();
    l.seed_lyrics(uri, Ok(gravify_state::Answer::Lyrics(lyrics)));
    l.act(Action::Go(Route::Lyrics.into()));
    l.wait(400);
    l.step(&Step::Hover(name("lyrics-line"))).unwrap();
    l.wait(200);
    let rows: Vec<_> =
        l.outcome().elements.into_iter().filter(|e| e.name == "lyrics-underline").map(|e| e.rect).collect();
    let line = rect(&l, "lyrics-line").unwrap();
    assert!(rows.len() > 1, "{rows:?}");
    assert!(rows.windows(2).all(|r| r[1][1] > r[0][1] + 20.));
    // Balanced: no row is much shorter than the longest, and none is as wide as the whole column.
    let widest = rows.iter().map(|r| r[2]).fold(0., f32::max);
    assert!(rows.iter().all(|r| r[2] > widest * 0.6 && r[2] < line[2]), "{rows:?}");
}

#[test]
fn a_page_is_fetched_while_the_pointer_rests_on_what_leads_to_it() {
    use gravify_state::Query;
    let asked = |l: &Lab| l.requests().iter().filter(|q| matches!(q, Query::Album(..) | Query::Playlist(..))).count();
    let mut l = lab("/");
    let before = asked(&l);
    // Passing by.
    for card in ["card-image#1", "card-image#2", "card-image#0"] {
        l.step(&Step::Hover(name(card))).unwrap();
    }
    assert_eq!(asked(&l), before);
    l.wait(200);
    let after = asked(&l);
    assert_eq!(after, before + 1);
    l.wait(1000);
    assert_eq!(asked(&l), after, "once is enough");
    l.hold_answers(true);
    l.step(&Step::Click(name("card-image#0"))).unwrap();
    l.wait(50);
    assert!(!shown(&l, "loading") && shown(&l, "h1"));
}
