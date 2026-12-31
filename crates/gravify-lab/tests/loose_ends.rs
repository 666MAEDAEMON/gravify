//! Controls that used to lead nowhere: they are not there any more, or they do what they say.
use gravify_lab::{Lab, Setup, Step::*, Target};
use gravify_model::Uri;
use gravify_state::{
    builtin::{BuiltIn, Change},
    Action, Effect, Event, Failure, Query, Route, Setting,
};
use gravify_ui::menus::Subject;

fn lab(path: &str) -> Lab {
    Lab::new(&Setup { page: path.into(), width: 1920, height: 1080, ..Default::default() }).unwrap()
}

fn name(name: &str) -> Target {
    Target::Name(name.into())
}

fn names(l: &Lab) -> Vec<String> {
    l.outcome().elements.into_iter().map(|e| e.name).collect()
}

fn press(l: &mut Lab, key: &str) {
    l.step(&Key(key.into())).unwrap();
}

/// gravify cannot store songs for listening offline, so nothing says that it could.
#[test]
fn nothing_offers_a_download() {
    let offers = |l: &Lab| -> Vec<String> {
        names(l).into_iter().filter(|n| n.to_lowercase().contains("download") || n.ends_with("-offline")).collect()
    };
    let pages = [
        "/",
        "/album/x",
        "/playlist/x",
        "/collection/tracks",
        "/collection/your-episodes",
        "/home?facet=podcasts-following-chip",
        "/episode/demo",
        "/show/book",
        "/artist/x/discography/all",
    ];
    for page in pages {
        let l = lab(page);
        assert_eq!(offers(&l), [""; 0], "{page}");
    }
    let mut l = lab("/settings");
    for one in BuiltIn::ALL {
        l.built_in(one.key(), true).unwrap();
    }
    assert_eq!(offers(&l), [""; 0], "the settings with every extension");
    l.act(Action::Go(Route::Home.into()));
    for uri in [Uri::track("1"), Uri::playlist("own"), Uri::album("x"), Uri::artist("x")] {
        l.open_menu(Subject::one(&uri, "x", None));
        l.wait(100);
        assert!(l.find(&name("context-menu")).is_ok(), "{uri}");
        assert_eq!(offers(&l), [""; 0], "the menu of {uri} with every extension");
        press(&mut l, "Escape");
    }

    let mut l = lab("/content-feed");
    l.step(&Hover(name("release-title"))).unwrap();
    assert_eq!(offers(&l), [""; 0], "a row of What's New under the pointer");

    let mut l = lab("/");
    for uri in [
        Uri::album("x"),
        Uri::playlist("x"),
        Uri::episode("demo"),
        Uri::audiobook("book"),
        Uri::liked_songs(),
        Uri::track("1"),
    ] {
        l.open_menu(Subject::one(&uri, "x", None));
        l.wait(100);
        assert!(l.find(&name("context-menu")).is_ok(), "{uri}");
        assert_eq!(offers(&l), [""; 0], "the menu of {uri}");
        press(&mut l, "Escape");
    }
}

/// The filter would have hidden the whole library as soon as the network was gone.
#[test]
fn the_library_keeps_its_rows_without_a_network() {
    let mut l = lab("/");
    let rows = |l: &Lab| names(l).iter().filter(|n| *n == "library-item").count();
    let before = rows(&l);
    assert!(before > 0);
    l.event(Event::Online(false));
    l.wait(500);
    assert_eq!(rows(&l), before);
    assert!(l.app().panels.library.filters(None).is_empty());
}

/// The invitation needs a link from the server, and nobody has seen the request for it.
#[test]
fn nothing_leads_to_a_blend() {
    let mut l = lab("/");
    l.step(&Click(name("Create"))).unwrap();
    assert!(l.find(&name("menu-item: Folder")).is_ok());
    assert!(l.find(&name("menu-item: Blend")).is_err());
    press(&mut l, "Escape");
    // An address from an older version says that there is no such page.
    assert!(matches!(lab("/blend/invitation").app().page().route, gravify_state::Route::Unknown(_)));
}

/// Chapters that are not given out in this country came as empty rows.
#[test]
fn withheld_chapters_of_a_book_have_no_row() {
    let rows = |book: &str| -> Vec<(usize, [f32; 4])> {
        let l = Lab::new(&Setup { page: format!("/show/{book}"), width: 1440, height: 4000, ..Default::default() });
        let all = l.unwrap().outcome().elements.into_iter();
        all.filter_map(|e| Some((e.name.strip_prefix("chapter-")?.parse().ok()?, e.rect))).collect()
    };
    let numbers = |rows: &[(usize, [f32; 4])]| rows.iter().map(|(i, _)| *i).collect::<Vec<_>>();
    assert_eq!(numbers(&rows("book")), (0..24).collect::<Vec<_>>());
    let gaps = rows("gaps");
    assert_eq!(numbers(&gaps), (0..24).filter(|i| i % 3 != 1).collect::<Vec<_>>());
    for two in gaps.windows(2) {
        assert_eq!(two[1].1[1] - two[0].1[1], 108., "the next chapter moves up");
    }
}

/// The page had rows of one height, whatever stood below the covers.
#[test]
fn the_grid_of_a_discography_is_as_high_as_its_words() {
    let mut l = Lab::new(&Setup { page: "/artist/x/discography/all".into(), ..Default::default() }).unwrap();
    l.wait(500);
    l.step(&Click(name("combobox"))).unwrap();
    l.step(&Click(name("menu-item: Grid"))).unwrap();
    l.wait(500);
    let cards: Vec<_> = l.outcome().elements.into_iter().filter(|e| e.name == "card").map(|e| e.rect).collect();
    let next = cards.iter().find(|c| c[1] > cards[0][1]).unwrap();
    let first: Vec<_> = cards.iter().filter(|c| c[1] == cards[0][1]).collect();
    assert_eq!(next[1], first[0][1] + first[0][3], "no gap between the rows");
    // Below the cover: one or two lines of title and one of year and kind.
    let words = first[0][3] - first[0][2];
    assert!((words - 54.).abs() < 0.6 || (words - 76.).abs() < 0.6, "{words}");
}

/// The menu asked only for the mixing, so "Report" stayed gray for every list whose page had not been open.
#[test]
fn a_list_that_was_never_open_can_be_reported() {
    let url =
        |l: &Lab| l.effects().iter().any(|e| matches!(e, gravify_state::Effect::OpenUrl(u) if u.contains("abuse")));
    let mut l = lab("/");
    l.hold_answers(true);
    l.open_menu(Subject::one(&Uri::playlist("public"), "x", None));
    l.wait(200);
    l.step(&Click(name("menu-item: Report"))).unwrap();
    l.wait(200);
    assert!(!url(&l) && l.find(&name("context-menu")).is_ok(), "nothing is known about the list yet");
    let place = l.find(&name("menu-item: Report")).unwrap();
    l.hold_answers(false);
    l.wait(300);
    assert_eq!(l.find(&name("menu-item: Report")).unwrap(), place, "the rows stay where they are");
    l.step(&Click(name("menu-item: Report"))).unwrap();
    l.wait(200);
    assert!(url(&l));
}

fn has(l: &Lab, entry: &str) -> bool {
    l.find(&name(&format!("menu-item: {entry}"))).is_ok()
}

/// A failed question left "Exclude from your taste profile" gray for half an hour.
#[test]
fn the_taste_profile_is_asked_for_again_when_a_menu_needs_it() {
    const ROW: &str = "Exclude from your taste profile";
    let asked = |l: &Lab| l.requests().iter().filter(|q| **q == Query::Taste).count();
    let change =
        |l: &Lab| l.effects().iter().any(|e| matches!(e, Effect::Change(gravify_state::Change::Exclude { .. })));
    for (failure, quiet) in [(Failure::Other, 1000), (Failure::Busy(Some(6)), 5000)] {
        let mut l = lab("/");
        l.seed_taste_failure(failure);
        let before = asked(&l);
        l.wait(quiet);
        l.open_menu(Subject::one(&Uri::track("1"), "x", None));
        l.wait(300);
        assert_eq!(asked(&l), before, "{failure:?}: too early");
        let place = l.find(&name(&format!("menu-item: {ROW}"))).unwrap();
        l.step(&Click(name(&format!("menu-item: {ROW}")))).unwrap();
        assert!(!change(&l) && has(&l, ROW), "{failure:?}: not known yet");
        l.wait(3000);
        assert_eq!(asked(&l), before + 1, "{failure:?}");
        assert_eq!(l.find(&name(&format!("menu-item: {ROW}"))).unwrap(), place, "the row stays where it is");
        l.step(&Click(name(&format!("menu-item: {ROW}")))).unwrap();
        l.wait(200);
        assert!(change(&l), "{failure:?}");
    }
    // Long after the failure the first menu gets its answer at once. Without a menu nobody asks.
    let mut l = lab("/");
    l.seed_taste_failure(Failure::Other);
    let before = asked(&l);
    l.wait(5000);
    assert_eq!(asked(&l), before);
    l.open_menu(Subject::one(&Uri::playlist("x"), "x", None));
    l.wait(100);
    assert_eq!(asked(&l), before + 1);
    l.step(&Click(name(&format!("menu-item: {ROW}")))).unwrap();
    l.wait(200);
    assert!(change(&l));
}

/// From a shelf nobody knows whose list it is. The open menu is put right as soon as its page has answered.
#[test]
fn the_menu_of_an_own_list_is_put_right_in_place() {
    let own = |l: &Lab| ["Edit details", "Delete", "Report"].map(|entry| has(l, entry));
    let mut l = lab("/");
    l.act(Action::Set(Setting::BuiltIn(Change::Turn(BuiltIn::Duplicates, true))));
    l.hold_answers(true);
    l.open_menu(Subject::one(&Uri::playlist("own"), "x", None));
    l.wait(200);
    assert_eq!(own(&l), [false, false, true]);
    // A list in it is open meanwhile.
    l.step(&Click(name("menu-item: Share"))).unwrap();
    l.wait(200);
    let menus = |l: &Lab| names(l).iter().filter(|n| *n == "context-menu").count();
    assert_eq!(menus(&l), 2);
    l.hold_answers(false);
    l.wait(300);
    assert_eq!(own(&l), [true, true, false]);
    assert!(has(&l, "Remove duplicates"), "what the extensions add for own lists is there too");
    assert_eq!(menus(&l), 2, "the open list stays open");
    assert!(has(&l, "Copy link to playlist"));
    l.step(&Click(name("menu-item: Edit details"))).unwrap();
    l.wait(200);
    assert!(l.app().dialog.is_some());
}

/// Every entry of the menus does something, or it is gray because of a state that is named here.
#[test]
fn no_entry_of_a_menu_ends_in_nothing() {
    fn entries(l: &Lab) -> Vec<String> {
        names(l).into_iter().filter_map(|n| n.strip_prefix("menu-item: ").map(str::to_owned)).collect()
    }
    /// As from a shelf: nobody has opened its page yet.
    fn open(uri: &Uri) -> Lab {
        let mut l = lab("/");
        for one in BuiltIn::ALL {
            l.act(Action::Set(Setting::BuiltIn(Change::Turn(*one, true))));
        }
        l.open_menu(Subject::one(uri, "x", None));
        l.wait(200);
        l
    }
    fn dead(uri: &Uri) -> Vec<String> {
        let rows = entries(&open(uri));
        let own = match uri.as_str() {
            "spotify:track:1" => &["Copy title and artist", "Song details", "Skip songs"][..],
            "spotify:artist:x" => &["Skip songs"],
            "spotify:playlist:own" => &["Remove duplicates"],
            _ => &[],
        };
        assert!(!rows.is_empty() && own.iter().all(|o| rows.iter().any(|r| r == o)), "{uri}: {rows:?}");
        let ends = |entry: &&String| {
            let mut l = open(uri);
            let state = |l: &Lab| (l.effects().len(), l.app().page().clone(), l.app().dialog.is_some());
            let before = state(&l);
            l.step(&Click(name(&format!("menu-item: {entry}")))).unwrap();
            l.wait(400);
            let menus = names(&l).iter().filter(|n| *n == "context-menu").count();
            state(&l) == before && menus < 2 && l.find(&name("alert")).is_err()
        };
        // Spotify says which playlists may be reported. Of those in the lab that is only "public".
        let gray = |entry: &&String| *entry == "Report" && *uri == Uri::playlist("x");
        rows.iter()
            .filter(|entry| !gray(entry))
            .filter(ends)
            .map(|entry| format!("{:?}: {entry}", uri.kind()))
            .collect()
    }
    let all = [
        Uri::track("1"),
        Uri::album("x"),
        Uri::artist("x"),
        Uri::playlist("x"),
        Uri::playlist("own"),
        Uri::playlist("public"),
        Uri::episode("demo"),
        Uri::show("series"),
        Uri::audiobook("book"),
        Uri::user("someone"),
        Uri::liked_songs(),
    ];
    let found: Vec<String> = std::thread::scope(|s| {
        let walks: Vec<_> = all.iter().map(|uri| s.spawn(move || dead(uri))).collect();
        walks.into_iter().flat_map(|walk| walk.join().unwrap()).collect()
    });
    assert_eq!(found, [""; 0]);
}
