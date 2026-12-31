//! The first picture is the one of the last time, and the answers of the server take its place without anybody noticing.
use gravify_lab::{fake, Lab, Setup, Step, Target};
use gravify_state::{Answer, Change, Effect, Event, Failure, Query};
use gravify_ui::rust_glass::{input::Event as Input, vec2, Id};

fn name(s: &str) -> Target {
    Target::Name(s.into())
}

fn answer(l: &Lab, query: &Query) -> Answer {
    match fake::answer(query) {
        Answer::Library(mut page) => {
            // As many as are in the file.
            page.items.truncate(20);
            page.total_count = page.items.len() as u64;
            Answer::Library(page)
        }
        other => {
            assert!(l.app().online);
            other
        }
    }
}

/// Somebody is signed in and nobody answers. The pages of the last time come from the disk.
fn started() -> (Lab, [Query; 2]) {
    let mut l = Lab::new(&Setup { playing: false, width: 1280, height: 720, ..Setup::default() }).unwrap();
    let library = l.requests().iter().find(|q| matches!(q, Query::Library(_, 0))).unwrap().clone();
    let pages = [Query::Home(None), library];
    l.hold_answers(true);
    l.receive(Event::SignedOut);
    l.receive(Event::SignedIn);
    for query in &pages {
        let page = answer(&l, query);
        l.receive(Event::Seed(query.clone(), page));
    }
    (l, pages)
}

fn seen(l: &Lab, what: &str) -> bool {
    l.find(&name(what)).is_ok()
}

fn page_area(l: &Lab) -> Id {
    let middle = l.scroll_areas().into_iter().find(|(_, r, sideways)| !sideways && r.min.x > 200. && r.max.x > 700.);
    middle.expect("the page scrolls").0
}

#[test]
fn the_first_frame_has_home_and_the_library_and_both_are_asked_for_again() {
    let (mut l, pages) = started();
    l.frame(&[]);
    assert!(seen(&l, "home-page") && seen(&l, "card") && seen(&l, "library-item"));
    l.wait(300);
    l.hold_answers(false);
    let before = l.requests().len();
    l.frame(&[]);
    for query in pages {
        assert_eq!(l.requests()[before..].iter().filter(|q| **q == query).count(), 1, "{query:?}");
    }
}

#[test]
fn an_answer_that_says_the_same_changes_no_pixel_and_a_new_one_keeps_the_place() {
    let (mut l, pages) = started();
    l.wait(500);
    l.frame(&[Input::PointerMoved(vec2(800., 400.)), Input::Scroll(vec2(0., -300.))]);
    l.wait(1500);
    let area = page_area(&l);
    let place = l.scrolled(area).unwrap().0;
    assert!(place.y > 100.);
    let before = l.pixels();
    for query in &pages {
        let same = answer(&l, query);
        l.receive(Event::Answer(query.clone(), Ok(same)));
    }
    for frame in 0..30 {
        l.frame(&[]);
        assert!(l.pixels() == before, "frame {frame} is another one");
    }

    // The next answer has other titles.
    l.act(gravify_state::Action::Reload);
    l.frame(&[]);
    let Answer::Home(mut news) = answer(&l, &pages[0]) else { panic!() };
    news.sections.iter_mut().for_each(|s| s.title = "New".into());
    l.receive(Event::Answer(pages[0].clone(), Ok(Answer::Home(news))));
    for _ in 0..30 {
        l.frame(&[]);
        assert_eq!(l.scrolled(area).unwrap().0, place);
        assert!(seen(&l, "home-page") && seen(&l, "card"));
    }
    assert!(l.pixels() != before);
}

#[test]
fn a_failure_leaves_the_saved_pages_where_they_are() {
    let (mut l, pages) = started();
    l.wait(100);
    l.event(Event::Online(false));
    for query in &pages {
        l.event(Event::Answer(query.clone(), Err(Failure::Offline)));
    }
    l.wait(1000);
    assert!(seen(&l, "home-page") && seen(&l, "card") && !seen(&l, "error-page"));
}

fn told(l: &Lab) -> usize {
    l.app().toasts.shown().iter().filter(|t| format!("{:?}", t.text) == "HomeOutdated").count()
}

/// A single failure is not worth a word, a second one is, and only once.
#[test]
fn a_saved_home_that_cannot_be_renewed_says_so_once() {
    let (mut l, pages) = started();
    let fail = |l: &mut Lab| l.receive(Event::Answer(pages[0].clone(), Err(Failure::Other)));
    l.frame(&[]);
    fail(&mut l);
    l.wait(2500);
    assert_eq!(told(&l), 0);
    fail(&mut l);
    l.wait(300);
    assert_eq!(told(&l), 1);
    assert!(seen(&l, "snackbar") && seen(&l, "home-page") && seen(&l, "card") && !seen(&l, "error-page"));
    l.wait(6000);
    assert_eq!(told(&l), 0, "the word is gone");
    fail(&mut l);
    l.wait(300);
    assert_eq!(told(&l), 0, "it was said already");
}

#[test]
fn a_saved_home_that_is_renewed_or_offline_says_nothing() {
    let (mut l, pages) = started();
    l.frame(&[]);
    l.receive(Event::Answer(pages[0].clone(), Err(Failure::Other)));
    l.wait(2500);
    let new = answer(&l, &pages[0]);
    l.receive(Event::Answer(pages[0].clone(), Ok(new)));
    // Later failures are about a page of this run.
    for _ in 0..2 {
        l.act(gravify_state::Action::Reload);
        l.wait(5000);
        l.receive(Event::Answer(pages[0].clone(), Err(Failure::Other)));
        l.wait(300);
        assert_eq!(told(&l), 0);
    }

    let (mut l, pages) = started();
    l.frame(&[]);
    l.receive(Event::Online(false));
    for _ in 0..3 {
        l.receive(Event::Answer(pages[0].clone(), Err(Failure::Offline)));
        l.wait(5000);
        assert_eq!(told(&l), 0, "the top bar says it");
    }
}

#[test]
fn a_saved_card_plays_and_opens_before_the_server_has_answered() {
    let (mut l, _) = started();
    l.wait(200);
    l.step(&Step::Hover(name("shortcut-background"))).unwrap();
    l.step(&Step::Click(name("play-button"))).unwrap();
    l.hold_answers(false);
    l.wait(50);
    assert!(l.effects().iter().any(|e| matches!(e, Effect::Player(_))), "{:?}", l.effects());

    let (mut l, _) = started();
    l.wait(200);
    let home = l.app().page().route.clone();
    l.step(&Step::Click(name("card-title"))).unwrap();
    assert_ne!(l.app().page().route, home);
    assert!(!seen(&l, "error-page"), "it waits for its page");
    l.hold_answers(false);
    l.wait(300);
    assert!(!seen(&l, "error-page"));
}

/// The wrong account cannot be shown as far as anybody knows. If the server says so, nothing of it is left.
#[test]
fn another_account_begins_with_nothing_of_the_saved_pages() {
    let (mut l, _) = started();
    l.wait(200);
    l.receive(Event::SignedOut);
    l.receive(Event::SignedIn);
    l.frame(&[]);
    assert!(!seen(&l, "card") && !seen(&l, "shortcut-background") && !seen(&l, "library-item"));
}

#[test]
fn a_saved_card_goes_into_the_library_before_the_server_has_answered() {
    let (mut l, _) = started();
    l.wait(200);
    l.step(&Step::RightClick(name("shortcut-background"))).unwrap();
    l.wait(200);
    let items: Vec<_> =
        l.outcome().elements.into_iter().map(|e| e.name).filter(|n| n.starts_with("menu-item")).collect();
    l.step(&Step::Click(name("menu-item: Add to Your Library"))).unwrap_or_else(|e| panic!("{e}: {items:?}"));
    l.hold_answers(false);
    l.wait(50);
    let saves = l.effects().iter().filter(|e| matches!(e, Effect::Change(Change::Save { to: true, .. }))).count();
    assert_eq!(saves, 1, "{:?}", l.effects());
}

type Place = (String, f32, f32);

/// Name, left and top of everything that is in view on the page.
fn in_view(l: &Lab) -> Vec<Place> {
    let on_page = |e: &gravify_lab::Element| e.visible[0] > 300. && e.visible[2] > 0. && e.visible[3] > 0.;
    let named = |e: &gravify_lab::Element| e.name.contains("card") || e.name == "shelf";
    l.outcome()
        .elements
        .into_iter()
        .filter(|e| on_page(e) && named(e))
        .map(|e| (e.name, e.rect[0], e.rect[1]))
        .collect()
}

/// Somebody has scrolled down before the answer came, and it has a row more above, one less and another order.
#[test]
fn rows_that_come_or_go_above_do_not_move_what_somebody_looks_at() {
    for (far, change) in [(300., 0), (900., 0), (900., 1), (900., 2)] {
        let (mut l, pages) = started();
        l.wait(500);
        l.frame(&[Input::PointerMoved(vec2(800., 400.)), Input::Scroll(vec2(0., -far))]);
        l.wait(1500);
        let Answer::Home(mut news) = answer(&l, &pages[0]) else { panic!() };
        match change {
            0 => {
                let mut more = news.sections[1].clone();
                (more.title, more.uri) =
                    ("One more".into(), Some(gravify_model::Uri::parse("spotify:section:more").unwrap()));
                news.sections.insert(1, more);
            }
            1 => drop(news.sections.remove(1)),
            _ => news.sections.swap(0, 1),
        }
        let before = in_view(&l);
        assert!(before.len() > 3, "{before:?}");
        l.receive(Event::Answer(pages[0].clone(), Ok(Answer::Home(news))));
        for frame in 0..10 {
            l.frame(&[]);
            // Fractions of a point are rounded for each row.
            let now = in_view(&l);
            let same = |(a, b): (&Place, &Place)| a.0 == b.0 && a.1 == b.1 && (a.2 - b.2).abs() <= 1.01;
            assert!(before.iter().zip(&now).all(same), "{far}, change {change}, frame {frame}: {before:?} {now:?}");
        }
    }
}

/// The press began on a card of the last time. The one that has taken its place was not meant.
#[test]
fn a_press_that_began_before_the_answer_opens_nothing_else() {
    for (n, what) in ["card-title", "library-item#5"].into_iter().enumerate() {
        let (mut l, pages) = started();
        l.wait(500);
        let at = l.find(&name(what)).unwrap();
        let before = l.app().page().route.clone();
        l.frame(&[Input::PointerMoved(at)]);
        l.frame(&[Input::PointerDown]);
        let news = match answer(&l, &pages[n]) {
            Answer::Home(mut home) => {
                home.sections.iter_mut().for_each(|s| s.items.rotate_left(1));
                Answer::Home(home)
            }
            Answer::Library(mut page) => {
                page.items.rotate_left(1);
                Answer::Library(page)
            }
            _ => panic!(),
        };
        l.receive(Event::Answer(pages[n].clone(), Ok(news)));
        l.frame(&[]);
        l.frame(&[Input::PointerUp]);
        l.wait(100);
        assert_eq!(l.app().page().route, before, "{what}");
        // The next one counts.
        l.step(&Step::Click(name(what))).unwrap();
        assert_ne!(l.app().page().route, before, "{what}");
    }
}

/// What was on Home or in the library the last time does not exist any more.
#[test]
fn a_saved_card_of_something_that_is_gone_leads_to_the_page_that_says_so() {
    let (mut l, _) = started();
    l.wait(200);
    // It is asked for like anything else, and the page says what came of it.
    l.step(&Step::Click(name("card-title"))).unwrap();
    let gravify_state::Route::Playlist(id) = l.app().page().route.clone() else { panic!() };
    let query = Query::Playlist(gravify_model::Uri::playlist(&id), 0);
    l.event(Event::Answer(query, Err(Failure::NotFound)));
    l.wait(300);
    assert!(seen(&l, "error-page"));
    l.act(gravify_state::Action::Travel(-1));
    l.wait(300);
    assert!(seen(&l, "home-page") && seen(&l, "card"));
}

/// With and without the filter chips above it.
#[test]
fn the_first_row_begins_where_its_placeholder_was_or_near_the_edge_without_chips() {
    let corner = |l: &Lab, what: &str| {
        let first = l.outcome().elements.into_iter().find(|e| e.name == what);
        first.map(|e| [e.rect[0], e.rect[1]]).unwrap_or_else(|| panic!("no {what}"))
    };
    for chips in [true, false] {
        let mut l = Lab::new(&Setup { playing: false, width: 1280, height: 720, ..Setup::default() }).unwrap();
        l.hold_answers(true);
        l.receive(Event::SignedOut);
        l.receive(Event::SignedIn);
        l.wait(300);
        assert!(seen(&l, "home-page-skeleton"));
        let before = corner(&l, "home-first-row");
        let Answer::Home(mut home) = answer(&l, &Query::Home(None)) else { unreachable!() };
        assert!(!home.chips.is_empty());
        if !chips {
            home.chips.clear();
        }
        l.receive(Event::Answer(Query::Home(None), Ok(Answer::Home(home))));
        l.wait(1000);
        if let Ok(folder) = std::env::var("GRAVIFY_LAB_PICTURES") {
            let name = if chips { "chips" } else { "no-chips" };
            std::fs::write(format!("{folder}/home-{name}.png"), l.png().unwrap()).unwrap();
        }
        // Without chips there is nothing above the row, and the place for them would be an empty strip.
        let up = if chips { 0. } else { 48. };
        assert_eq!(corner(&l, "shortcut-background"), [before[0], before[1] - up], "chips: {chips}");
    }
}
