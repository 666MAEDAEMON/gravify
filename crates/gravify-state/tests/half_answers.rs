//! A server that answers badly takes nothing away that is on the screen: what it cannot describe stays as it was, and it is
//! asked for again a few times.

use gravify_model::*;
use gravify_state::music::{AlbumPage, ArtistDetails};
use gravify_state::{Action, Answer, App, Effect, Event, Failure, LibraryView, Location, Query, Route, SavedPanels};

struct Bench {
    app: App,
    now: f64,
}

/// `?` before an id: the server has it and cannot describe it.
fn parts(name: &str) -> (&str, bool) {
    name.strip_prefix('?').map_or((name, false), |id| (id, true))
}

fn card(name: &str) -> EntityCard {
    let (id, incomplete) = parts(name);
    let title = if incomplete { "" } else { id };
    EntityCard { uri: Uri::playlist(id), title: title.into(), incomplete, ..Default::default() }
}

fn song(name: &str) -> Track {
    let (id, incomplete) = parts(name);
    let name = if incomplete { "" } else { id };
    Track { uri: Uri::track(id), name: name.into(), incomplete, ..Default::default() }
}

fn cards(names: &str) -> Vec<EntityCard> {
    names.split_whitespace().map(card).collect()
}

fn songs(names: &str) -> Vec<Track> {
    names.split_whitespace().map(song).collect()
}

fn titles<'a>(cards: impl IntoIterator<Item = &'a EntityCard>) -> String {
    cards.into_iter().map(|c| &*c.title).collect::<Vec<_>>().join(" ")
}

fn names<'a>(songs: impl IntoIterator<Item = &'a Track>) -> String {
    songs.into_iter().map(|t| &*t.name).collect::<Vec<_>>().join(" ")
}

fn page<T>(items: Vec<T>) -> Page<T> {
    Page { total: Some(items.len() as u64), items, ..Default::default() }
}

impl Bench {
    fn new() -> Self {
        let mut app = App::new(1920, &SavedPanels::default());
        app.handle(Event::SignedIn, 0.);
        app.store.placed = Default::default();
        Self { app, now: 0. }
    }

    fn wants(&mut self, query: &Query) -> bool {
        self.app.act(Action::Want(query.clone()), self.now).contains(&Effect::Fetch(query.clone()))
    }

    fn answer(&mut self, query: &Query, answer: Answer) {
        self.app.handle(Event::Answer(query.clone(), Ok(answer)), self.now);
    }

    /// The page is shown for a while, long enough for its answer to be old, and `answer` is the next one.
    fn next(&mut self, query: &Query, answer: Answer) {
        self.now += 10_000.;
        assert!(self.wants(query), "{query:?}");
        self.answer(query, answer);
    }

    /// Asks as a window does that draws only when it has to. Returns how often.
    fn asks(&mut self, query: &Query, answer: impl Fn() -> Answer) -> usize {
        for count in 0..100 {
            if !self.wants(query) {
                return count;
            }
            self.answer(query, answer());
            self.wants(query);
            let wake = self.app.next_change(self.now);
            // What else the app does in the background is not later than this.
            self.now = wake.filter(|at| *at < self.now + 100.).unwrap_or(self.now + 100.);
        }
        panic!("it asks without end: {query:?}");
    }

    /// The first answer, then one with a hole that is known and one that is not, and what is shown after each.
    fn keeps(&mut self, query: &Query, answers: [(Answer, &str); 3], shown: impl Fn(&App) -> String) {
        let [first, hole, all] = answers;
        for (at, (answer, expected)) in [first, hole].into_iter().enumerate() {
            self.next(query, answer);
            assert_eq!(shown(&self.app), expected, "{query:?}, answer {at}");
        }
        self.next(query, all.0);
        assert_eq!(shown(&self.app), all.1, "{query:?}, the last answer");
        self.now += 2.;
        assert!(self.wants(query), "something is missing, so it is asked for again soon: {query:?}");
    }
}

fn section(uri: &str) -> Option<Uri> {
    Uri::from_api(&format!("spotify:section:{uri}"))
}

#[test]
fn a_section_page_keeps_its_cards() {
    let query = Query::HomeSection(section("one").unwrap(), 0);
    let answer = |there: &str, missing: &[(usize, &str)]| {
        let missing = missing.iter().map(|(at, id)| (*at, Uri::playlist(id))).collect();
        Answer::HomeSection(HomeSection { items: cards(there), missing, ..Default::default() })
    };
    let shown = |app: &App| {
        let list = app.store.home_sections.view(&section("one").unwrap()).ready().unwrap();
        titles(list.rows.loaded().map(|(_, card)| card))
    };
    let answers = [
        (answer("a b c", &[]), "a b c"),
        (answer("b", &[(0, "c"), (2, "a")]), "c b a"),
        (answer("", &[(0, "x"), (1, "y")]), "c b a"),
    ];
    Bench::new().keeps(&query, answers, shown);
}

#[test]
fn a_browse_page_keeps_its_cards_and_tiles() {
    let uri = Uri::from_api("spotify:page:demo").unwrap();
    let query = Query::BrowsePage(uri.clone());
    let tile = |name: &str| {
        let EntityCard { title, incomplete, .. } = card(name);
        let uri = Uri::from_api(&format!("spotify:page:{}", parts(name).0)).unwrap();
        BrowseCategory { uri, title, incomplete, ..Default::default() }
    };
    let answer = |there: &str, tiles: &str| {
        let subcategories = tiles.split_whitespace().map(tile).collect();
        let section = BrowseSection { uri: section("s"), items: cards(there), subcategories, ..Default::default() };
        Answer::BrowsePage(BrowsePage { uri: uri.clone(), sections: vec![section], ..Default::default() })
    };
    let shown = |app: &App| {
        let section = &app.store.browse_pages.view(&uri).ready().unwrap().sections[0];
        let tiles: Vec<_> = section.subcategories.iter().map(|t| &*t.title).collect();
        format!("{} | {}", titles(&section.items), tiles.join(" "))
    };
    let answers = [
        (answer("a b", "t u"), "a b | t u"),
        (answer("?b a", "?t ?u"), "b a | t u"),
        (answer("?x a", "?v"), "a | t u"),
    ];
    Bench::new().keeps(&query, answers, shown);

    let start = |tiles: &str| Answer::Browse(tiles.split_whitespace().map(tile).collect());
    let answers = [(start("a b"), "a b"), (start("?b ?a"), "b a"), (start("?x"), "b a")];
    Bench::new().keeps(&Query::Browse, answers, |app| {
        let tiles = app.store.browse.view(&()).ready().unwrap();
        tiles.iter().map(|t| &*t.title).collect::<Vec<_>>().join(" ")
    });
}

#[test]
fn the_search_keeps_its_results() {
    let text = "rain";
    let answer = |top: &str, shelf: &str, albums: &str, tracks: &str| {
        let mut found = SearchResults { top_results: cards(top), ..Default::default() };
        found.top_result = found.top_results.first().map(SearchTopResult::from);
        found.sections = vec![SearchSection { after: 2, items: cards(shelf), ..Default::default() }];
        (found.albums, found.tracks) = (page(cards(albums)), page(songs(tracks)));
        Answer::Search(Box::new(found))
    };
    let shown = |app: &App| {
        let r = app.store.search_all.view(&text.into()).ready().unwrap();
        let Some(SearchTopResult::Entity(first)) = &r.top_result else { panic!() };
        let shelves: Vec<_> = r.sections.iter().map(|s| format!("{}@{}", titles(&s.items), s.after)).collect();
        let (albums, tracks) = (titles(&r.albums.items), names(&r.tracks.items));
        format!("{} | {} | {} | {albums} | {tracks}", first.title, titles(&r.top_results), shelves.join(" "))
    };
    let answers = [
        (answer("a b c", "s", "k l", "1 2"), "a | a b c | s@2 | k l | 1 2"),
        (answer("?b a c", "?s", "?l k", "?2 1"), "b | b a c | s@2 | l k | 2 1"),
        (answer("?x a c", "?y", "?z", "?3 1"), "a | a c | s@1 | l k | 1"),
    ];
    Bench::new().keeps(&Query::SearchAll(text.into()), answers, shown);

    let shown = |app: &App| {
        let list = app.store.search.view(&(text.into(), SearchTab::Albums)).ready().unwrap();
        let card = |row: &SearchTopResult| match row {
            SearchTopResult::Entity(card) => card.title.to_string(),
            SearchTopResult::Track(_) => panic!(),
        };
        list.rows.loaded().map(|(_, row)| card(row)).collect::<Vec<_>>().join(" ")
    };
    let answers = [
        (answer("", "", "k l m", ""), "k l m"),
        (answer("", "", "?m k ?l", ""), "m k l"),
        (answer("", "", "?x ?y ?z", ""), "m k l"),
    ];
    Bench::new().keeps(&Query::Search(text.into(), SearchTab::Albums, 0), answers, shown);

    let suggestions =
        |found: &str| Answer::Suggestions(SearchSuggestions { entities: cards(found), ..Default::default() });
    let answers = [(suggestions("a b"), "a b"), (suggestions("?b a"), "b a"), (suggestions("?x"), "b a")];
    Bench::new().keeps(&Query::Suggestions(text.into()), answers, |app| {
        titles(&app.store.suggestions.view(&text.into()).ready().unwrap().entities)
    });

    let recent = |found: &str| {
        let item = |c: EntityCard| RecentSearchItem {
            uri: c.uri,
            title: c.title,
            incomplete: c.incomplete,
            ..Default::default()
        };
        Answer::RecentSearches(cards(found).into_iter().map(item).collect())
    };
    let answers = [(recent("a b"), "a b"), (recent("?b ?a"), "b a"), (recent("?x a"), "a")];
    Bench::new().keeps(&Query::RecentSearches, answers, |app| {
        let items = app.store.recent_searches.view(&()).ready().unwrap();
        items.iter().map(|i| &*i.title).collect::<Vec<_>>().join(" ")
    });
}

#[test]
fn an_album_keeps_its_songs_in_their_places() {
    let uri = Uri::album("a");
    let answer = |tracks: &str, more: &str| {
        let tracks = songs(tracks);
        let album = Album { uri: uri.clone(), total_tracks: tracks.len() as u64, tracks, ..Default::default() };
        Answer::AlbumPage(Box::new(AlbumPage { album, more: cards(more), ..Default::default() }))
    };
    let shown = |app: &App| {
        let list = app.store.albums.view(&uri).ready().unwrap();
        format!("{} | {}", names(list.rows.loaded().map(|(_, song)| song)), titles(&list.info.more))
    };
    let answers = [
        (answer("1 2 3", "m n"), "1 2 3 | m n"),
        (answer("?1 2 ?3", "?m n"), "1 2 3 | m n"),
        // The number of a song is its place, so an unknown one keeps it without a name.
        (answer("1 ?4 3", "?x"), "1  3 | m n"),
    ];
    Bench::new().keeps(&Query::Album(uri.clone(), 0), answers, shown);
}

#[test]
fn an_artist_keeps_songs_and_shelves() {
    let uri = Uri::artist("a");
    let answer = |top: &str, related: &str, videos: &str| {
        let artist = Artist { top_tracks: songs(top), related_artists: cards(related), ..Default::default() };
        Answer::ArtistDetails(Box::new(ArtistDetails { artist, videos: cards(videos), ..Default::default() }))
    };
    let shown = |app: &App| {
        let a = app.store.artists.view(&uri).ready().unwrap();
        format!("{} | {} | {}", names(&a.artist.top_tracks), titles(&a.artist.related_artists), titles(&a.videos))
    };
    let answers = [
        (answer("1 2", "a b", "v"), "1 2 | a b | v"),
        (answer("?2 1", "?a b", "?v"), "2 1 | a b | v"),
        (answer("1 ?3", "?x ?y", "w"), "1 | a b | w"),
    ];
    Bench::new().keeps(&Query::Artist(uri.clone()), answers, shown);

    let key = (uri.clone(), ArtistShelfKind::Related);
    let shelf = |there: &str| Answer::Cards(cards(there));
    let answers = [(shelf("a b"), "a b"), (shelf("?b a"), "b a"), (shelf("?x"), "b a")];
    Bench::new().keeps(&Query::Shelf(uri.clone(), ArtistShelfKind::Related), answers, |app| {
        titles(app.store.shelves.view(&key).ready().unwrap())
    });
}

#[test]
fn the_own_profile_keeps_what_is_heard_most() {
    let range = TimeRange::default();
    let answer = |artists: &str, tracks: &str| {
        Answer::TopContent(TopContent { artists: page(cards(artists)), tracks: page(songs(tracks)) })
    };
    let shown = |app: &App| {
        let top = app.store.top_content.view(&range).ready().unwrap();
        format!("{} | {}", titles(&top.artists.items), names(&top.tracks.items))
    };
    let answers = [
        (answer("a b", "1 2"), "a b | 1 2"),
        (answer("?b a", "?2 ?1"), "b a | 2 1"),
        (answer("?x", "?3 1"), "b a | 1"),
    ];
    Bench::new().keeps(&Query::TopContent(range), answers, shown);
}

/// One row of an account may belong to something that the server will never describe.
#[test]
fn what_never_comes_is_given_up_until_the_page_is_opened_again() {
    let row = |name: &str| LibraryItem { uri: Uri::playlist(name), name: name.into(), ..Default::default() };
    let odd = || LibraryItem { uri: Uri::playlist("odd"), incomplete: true, ..Default::default() };
    let library =
        move || Answer::Library(LibraryPage { items: vec![row("a"), odd()], total_count: 2, ..Default::default() });
    let missing =
        |uri: Option<Uri>| HomeSection { uri, missing: vec![(0, Uri::playlist("odd"))], ..Default::default() };
    let home = move || {
        let sections = vec![HomeSection { items: cards("a"), ..missing(section("s")) }];
        Answer::Home(HomePage { sections, ..Default::default() })
    };
    let nothing = || Answer::Cards(cards("?odd"));
    let tab = || {
        let albums = page(cards("?odd ?other"));
        Answer::Search(Box::new(SearchResults { albums, ..Default::default() }))
    };
    let pages: [(Query, &dyn Fn() -> Answer); 4] = [
        (Query::Home(None), &home),
        (Query::Shelf(Uri::artist("a"), ArtistShelfKind::Related), &nothing),
        (Query::Search("x".into(), SearchTab::Albums, 0), &tab),
        (Query::Library(LibraryView::default(), 0), &library),
    ];
    for (query, answer) in pages {
        let mut b = Bench::new();
        assert_eq!(b.asks(&query, answer), 8, "{query:?}");
        b.now += 3600.;
        assert!(!b.wants(&query), "{query:?}");
        // Another page, and back. The library is beside both, and it was given up long ago.
        b.app.act(Action::Go(Location::from(Route::WhatsNew)), b.now);
        assert_eq!(b.asks(&query, answer), 1, "{query:?}");
        b.app.handle(Event::Online(false), b.now);
        b.app.handle(Event::Online(true), b.now);
        assert_eq!(b.asks(&query, answer), 8, "{query:?}");
        // The library is not asked for with every page.
        b.app.act(Action::Go(Location::from(Route::Home)), b.now);
        let again = usize::from(!matches!(query, Query::Library(..)));
        assert_eq!(b.asks(&query, answer), again, "{query:?}");
    }
}

#[test]
fn a_later_page_of_which_nothing_can_be_shown_is_given_up_too() {
    let first = Query::Search("x".into(), SearchTab::Albums, 0);
    let answer = |at: usize| {
        let name = |i: usize| if at > 0 { format!("?{i}") } else { i.to_string() };
        let items: Vec<_> = (at..at + 30).map(|i| card(&name(i))).collect();
        let albums = Page { items, total: Some(60), ..Default::default() };
        Answer::Search(Box::new(SearchResults { albums, ..Default::default() }))
    };
    let mut b = Bench::new();
    let (mut start, mut later, mut end) = (0, 0, false);
    while !end {
        for effect in b.app.act(Action::WantRows(first.clone(), 0..60), b.now) {
            let Effect::Fetch(query) = effect else { continue };
            let Query::Search(_, _, at) = &query else { continue };
            start += usize::from(*at == 0);
            later += usize::from(*at > 0);
            assert!(later < 50, "it asks without end");
            let answer = answer(*at);
            b.answer(&query, answer);
        }
        // A window draws after an answer, and then when the app says so.
        let more = b.app.act(Action::WantRows(first.clone(), 0..60), b.now);
        assert!(more.iter().all(|e| !matches!(e, Effect::Fetch(Query::Search(_, _, 0)))), "{more:?}");
        for effect in more {
            let Effect::Fetch(query) = effect else { continue };
            later += 1;
            b.answer(&query, answer(30));
        }
        b.app.act(Action::WantRows(first.clone(), 0..60), b.now);
        match b.app.next_change(b.now).filter(|at| *at < b.now + 100.) {
            Some(at) => b.now = at,
            None => end = true,
        }
    }
    let list = b.app.store.search.view(&("x".into(), SearchTab::Albums)).ready().unwrap();
    assert_eq!(list.rows.loaded().count(), 30, "after {later} questions");
    assert_eq!((start, later), (1, 8), "nothing is wrong with the first page");
}

#[test]
fn a_page_of_the_library_that_was_given_up_comes_when_the_server_is_well_again() {
    let first = Query::Library(LibraryView::default(), 0);
    let answer = |at: usize, well: bool| {
        let row = |i: usize| {
            let known = well || at == 0;
            let name = if known { i.to_string().into() } else { Default::default() };
            LibraryItem { uri: Uri::album(&i.to_string()), name, incomplete: !known, ..Default::default() }
        };
        Answer::Library(LibraryPage { items: (at..at + 50).map(row).collect(), total_count: 100, ..Default::default() })
    };
    // Draws when it has to until nothing more is due. Returns how often the second page was asked for.
    let rounds = |b: &mut Bench, well: bool| {
        let mut later = 0;
        loop {
            let effects = b.app.act(Action::WantRows(first.clone(), 0..100), b.now);
            let asked: Vec<_> = effects
                .into_iter()
                .filter_map(|e| if let Effect::Fetch(q @ Query::Library(..)) = e { Some(q) } else { None })
                .collect();
            for query in &asked {
                let Query::Library(_, at) = query else { unreachable!() };
                later += usize::from(*at > 0);
                assert!(later < 50, "it asks without end");
                b.answer(query, answer(*at, well));
            }
            if asked.is_empty() {
                match b.app.next_change(b.now).filter(|at| *at < b.now + 100.) {
                    Some(at) => b.now = at,
                    None => return later,
                }
            }
        }
    };
    let rows = |b: &Bench| b.app.store.library.view(&Default::default()).ready().unwrap().rows.loaded().count();
    let mut b = Bench::new();
    assert_eq!((rounds(&mut b, false), rows(&b)), (8, 50));
    // The library is on every page, so not each of them asks.
    b.now += 10.;
    b.app.act(Action::Go(Location::from(Route::WhatsNew)), b.now);
    assert_eq!(rounds(&mut b, true), 0);
    b.now += 400.;
    assert_eq!(rounds(&mut b, true), 0);
    b.app.act(Action::Go(Location::from(Route::Home)), b.now);
    assert_eq!((rounds(&mut b, true), rows(&b)), (1, 100));
}

#[test]
fn an_answer_that_comes_after_the_page_was_left_does_not_give_it_up_for_good() {
    let query = Query::Shelf(Uri::artist("a"), ArtistShelfKind::Related);
    let half = || Answer::Cards(cards("a ?odd"));
    let mut b = Bench::new();
    assert_eq!(b.asks(&query, half), 8);
    let go = |b: &mut Bench, to| drop(b.app.act(Action::Go(Location::from(to)), b.now));
    go(&mut b, Route::WhatsNew);
    assert!(b.wants(&query));
    b.now += 1.;
    go(&mut b, Route::Home);
    b.answer(&query, half());
    b.now += 1.;
    go(&mut b, Route::WhatsNew);
    assert!(b.wants(&query));
}

#[test]
fn a_part_that_is_missing_does_not_shorten_the_rest_the_server_asked_for() {
    let first = Query::Search("x".into(), SearchTab::Albums, 0);
    let answer = |names: String| {
        let albums = Page { items: cards(&names), total: Some(60), ..Default::default() };
        Answer::Search(Box::new(SearchResults { albums, ..Default::default() }))
    };
    let names = |at: usize| (at..at + 30).map(|i| i.to_string()).collect::<Vec<_>>().join(" ");
    let mut b = Bench::new();
    assert!(b.wants(&first));
    b.answer(&first, answer(names(0)));
    let second = Query::Search("x".into(), SearchTab::Albums, 30);
    let later = b.app.act(Action::WantRows(first.clone(), 0..60), b.now);
    assert!(later.contains(&Effect::Fetch(second.clone())));
    b.now = 301.;
    assert!(b.wants(&first));
    b.app.handle(Event::Answer(first.clone(), Err(Failure::Busy(Some(60)))), b.now);
    b.answer(&second, answer(format!("?odd {}", names(31))));
    b.now += 59.;
    assert!(!b.wants(&first));
    b.now += 1.;
    assert!(b.wants(&first));
}

#[test]
fn a_search_of_which_nothing_can_be_described_does_not_say_that_nothing_was_found() {
    let query = Query::SearchAll("rain".into());
    let answer = |top: &str, after: usize, shelf: &str| {
        let sections = vec![SearchSection { after, items: cards(shelf), ..Default::default() }];
        Answer::Search(Box::new(SearchResults { top_results: cards(top), sections, ..Default::default() }))
    };
    let mut b = Bench::new();
    assert!(b.wants(&query));
    b.answer(&query, answer("?a ?b", 1, "?c"));
    assert_eq!(b.app.store.search_all.view(&"rain".into()), gravify_state::View::Failed(Failure::Other));
    b.next(&query, answer("a b", 1, "s"));
    // Other results than before: the old ones stay, and the shelf stays between them.
    b.next(&query, answer("?x ?y", 1, "s"));
    let found = b.app.store.search_all.view(&"rain".into()).ready().unwrap();
    assert_eq!((titles(&found.top_results).as_str(), found.sections[0].after), ("a b", 1));
    // And a search without results has none.
    b.next(&query, Answer::Search(Box::default()));
    assert!(b.app.store.search_all.view(&"rain".into()).ready().unwrap().top_results.is_empty());
}

#[test]
fn hearts_stay_until_the_server_says_something_else() {
    let mut b = Bench::new();
    let songs = [Uri::track("1"), Uri::track("2")];
    let query = Query::Saved(songs.clone().into());
    let said = |list: &[(usize, bool)]| Answer::Saved(list.iter().map(|(i, on)| (songs[*i].clone(), *on)).collect());
    let shown = |b: &Bench| songs.each_ref().map(|song| b.app.store.saved.get(song));
    assert!(b.wants(&query));
    b.answer(&query, said(&[(0, true), (1, false)]));
    assert_eq!(shown(&b), [Some(true), Some(false)]);

    // Something was saved on another device, and the server is in trouble at the same time.
    b.app.handle(Event::LibraryChanged, 10.);
    assert_eq!(shown(&b), [Some(true), Some(false)]);
    assert!(b.wants(&query), "nothing of it counts as new");
    b.answer(&query, said(&[(1, true)]));
    assert_eq!(shown(&b), [Some(true), Some(true)]);
    b.app.handle(Event::LibraryChanged, 20.);
    assert!(b.wants(&query));
    b.app.handle(Event::Answer(query.clone(), Err(Failure::Other)), 20.);
    assert_eq!(shown(&b), [Some(true), Some(true)]);

    // Not in every frame, but when a page is opened.
    assert!(!b.wants(&query));
    b.app.act(Action::Go(Location::from(Route::WhatsNew)), 30.);
    assert!(b.wants(&query));
    b.answer(&query, said(&[(0, false), (1, false)]));
    assert_eq!(shown(&b), [Some(false), Some(false)]);
}

#[test]
fn a_library_from_the_disk_with_incomplete_rows_shows_what_it_knows() {
    let row = |id: &str, name: &str, incomplete| LibraryItem {
        uri: Uri::playlist(id),
        name: name.into(),
        incomplete,
        ..Default::default()
    };
    let library =
        |items: Vec<LibraryItem>| Answer::Library(LibraryPage { items, total_count: 3, ..Default::default() });
    let query = Query::Library(LibraryView::default(), 0);
    let shown = |b: &Bench| {
        let list = b.app.store.library.view(&LibraryView::default()).ready().unwrap();
        list.rows.loaded().map(|(_, row)| row.name.to_string()).collect::<Vec<_>>().join(" ")
    };
    let mut b = Bench::new();
    // A name may be known from elsewhere although the row is not.
    let saved = vec![row("a", "Rain", false), row("b", "", true), row("c", "Fog", true)];
    b.app.store.seed(&query, library(saved), 0.);
    assert_eq!(shown(&b), "Rain Fog");
    assert!(b.wants(&query));
    b.answer(&query, library(vec![row("a", "", true), row("b", "", true), row("c", "", true)]));
    assert_eq!(shown(&b), "Rain Fog");
}
