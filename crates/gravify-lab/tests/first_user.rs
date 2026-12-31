//! Somebody who has nothing yet, or whose network, server, session or sound is missing. Every place says so and shows a
//! way on, in both languages.
use gravify_lab::{fake, Lab, Setup, Step::*, Target};
use gravify_model::Uri;
use gravify_state::{settings::Language, Action, Answer, Effect, Event, Failure, Location, Query, RightPanel, Route};

fn lab(setup: Setup, turkish: bool) -> Lab {
    let mut l = Lab::new(&setup).unwrap();
    if turkish {
        l.prefer(|s| s.language = Some(Language::Turkish.code().into()));
        l.wait(100);
    }
    l
}

fn seen(l: &Lab, name: &str) -> bool {
    l.find(&Target::Name(name.into())).is_ok()
}

fn click(l: &mut Lab, name: &str) {
    l.step(&Click(Target::Name(name.into()))).unwrap_or_else(|e| panic!("{name}: {e}"));
}

fn empty() -> Setup {
    Setup { playing: false, ..Setup::default() }
}

fn language(turkish: bool, english: &'static str, own: &'static str) -> &'static str {
    if turkish {
        own
    } else {
        english
    }
}

#[test]
fn a_new_account_finds_a_sentence_and_a_button_where_its_music_will_be() {
    for turkish in [false, true] {
        let mut l = lab(empty(), turkish);
        l.hold_answers(true);
        l.act(Action::Reload);
        l.wait(100);
        for query in l.requests().to_vec() {
            let answer = match (&query, fake::answer(&query)) {
                (Query::Home(None), Answer::Home(mut home)) => {
                    home.sections.clear();
                    Answer::Home(home)
                }
                (Query::Library(..), Answer::Library(mut page)) => {
                    page.items.clear();
                    page.total_count = 0;
                    Answer::Library(page)
                }
                _ => continue,
            };
            l.event(Event::Answer(query, Ok(answer)));
        }
        l.wait(500);
        assert!(seen(&l, "home-empty"));
        assert!(!seen(&l, "error-page"), "an account without anything is no fault");
        assert!(!seen(&l, "library-item"));
        assert!(seen(&l, "library-empty") && seen(&l, "Create playlist"), "{:?}", names(&l));
        click(&mut l, language(turkish, "Find songs", "Şarkı bul"));
        assert_eq!(l.app().page().route, Route::Browse);

        l.hold_answers(true);
        l.act(Action::Go(Location::parse("/collection/tracks").unwrap()));
        l.wait(300);
        l.seed_empty_liked();
        l.wait(300);
        assert!(seen(&l, "nothing-yet"));
        click(&mut l, language(turkish, "Find songs", "Şarkı bul"));
        assert_eq!(l.app().page().route, Route::Browse);
    }
}

fn names(l: &Lab) -> Vec<String> {
    l.outcome().elements.into_iter().map(|e| e.name).collect()
}

#[test]
fn while_nothing_plays_the_panels_and_the_lyrics_say_so() {
    for turkish in [false, true] {
        let mut l = lab(Setup { right: Some(RightPanel::NowPlaying), ..empty() }, turkish);
        click(&mut l, language(turkish, "Search", "Ara"));
        assert_eq!(l.app().page().route, Route::Browse);
        let l = lab(Setup { page: "/lyrics".into(), ..empty() }, turkish);
        assert!(seen(&l, "lyrics-nothing"));
        assert!(!seen(&l, "lyrics-error"), "nothing went wrong");
    }
}

#[test]
fn a_slow_server_is_named_after_a_while_and_only_then() {
    let pages = ["/collection/tracks", "/album/x", "/artist/x", "/home?facet=music-chip", "/content-feed"];
    for (page, turkish) in pages.iter().flat_map(|page| [(*page, false), (*page, true)]) {
        let mut l = lab(empty(), turkish);
        l.hold_answers(true);
        l.act(Action::Go(Location::parse(page).unwrap()));
        l.wait(2000);
        assert!(!seen(&l, "slow"), "{page}: too early");
        l.wait(7000);
        assert!(seen(&l, "slow"), "{page}");
        // Another page begins to wait anew.
        l.act(Action::Go(Location::parse("/album/other").unwrap()));
        l.wait(1000);
        assert!(!seen(&l, "slow"), "{page}: the next page did not wait yet");
    }
}

#[test]
fn without_a_network_every_page_says_so_and_tries_again() {
    let pages = [
        ("/collection/tracks", Query::LikedSongs(0)),
        ("/album/x", Query::Album(Uri::album("x"), 0)),
        ("/artist/x", Query::Artist(Uri::artist("x"))),
        ("/playlist/x", Query::Playlist(Uri::playlist("x"), 0)),
        ("/content-feed", Query::Releases(Default::default())),
        ("/search/coast", Query::SearchAll("coast".into())),
    ];
    for turkish in [false, true] {
        for (page, query) in &pages {
            let mut l = lab(empty(), turkish);
            l.hold_answers(true);
            l.event(Event::Online(false));
            l.act(Action::Go(Location::parse(page).unwrap()));
            l.wait(100);
            // What the runtime answers without a network.
            l.event(Event::Answer(query.clone(), Err(Failure::Offline)));
            l.wait(300);
            let failed = |l: &Lab| {
                seen(l, "error-page")
                    || seen(l, "search-empty")
                    || seen(l, language(turkish, "Try again", "Tekrar dene"))
            };
            assert!(failed(&l) && seen(&l, "offline-status-indicator"), "{page}: {:?}", names(&l));
            l.hold_answers(false);
            l.event(Event::Online(true));
            l.wait(500);
            assert!(!failed(&l), "{page}: it asks by itself when the network is back");
        }
    }
}

/// It said that nothing was found.
#[test]
fn a_search_that_fails_on_the_server_can_be_tried_again() {
    let mut l = lab(empty(), false);
    l.hold_answers(true);
    l.act(Action::Go(Location::parse("/search/coast").unwrap()));
    l.wait(100);
    l.event(Event::Answer(Query::SearchAll("coast".into()), Err(Failure::Other)));
    l.wait(300);
    assert!(seen(&l, "error-page") && !seen(&l, "search-empty"));
}

#[test]
fn an_ended_session_is_explained_and_a_first_start_is_not_called_one() {
    for turkish in [false, true] {
        let mut l = lab(empty(), turkish);
        l.event(Event::SignedOut);
        l.wait(400);
        assert!(seen(&l, "login-ended"));
        click(&mut l, "login-button");
        assert!(l.effects().contains(&Effect::SignIn));
    }
    let mut l = lab(empty(), false);
    l.sign_out();
    assert!(seen(&l, "login-page") && !seen(&l, "login-ended"));
}

#[test]
fn a_missing_sound_output_leaves_the_window_open_and_says_what_to_do() {
    for turkish in [false, true] {
        let mut l = lab(empty(), turkish);
        l.event(Event::Outputs(Vec::new()));
        l.wait(300);
        assert!(seen(&l, "alert"));
        assert!(seen(&l, "library-item"), "everything else is there");
        click(&mut l, language(turkish, "Try again", "Tekrar dene"));
        assert!(l.effects().contains(&Effect::LookForPlayer));
    }
}
