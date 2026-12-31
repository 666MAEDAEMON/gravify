use gravify_lab::{Lab, Setup, Step::*, Target};
use gravify_state::{Action, Command, Effect, Query, Route, Setting, StartAt};
use rust_glass::paint::Painted;

fn mark(s: &str) -> Target {
    Target::Name(s.into())
}
fn book(id: &str) -> Lab {
    Lab::new(&Setup { page: format!("/show/{id}"), height: 1080, width: 1920, ..Default::default() }).unwrap()
}

#[test]
fn e23_resume_sample_author_and_chapter_actions() {
    let mut l = book("book");
    l.step(&Click(mark("play-button"))).unwrap();
    l.step(&Click(mark("trailer-play-button"))).unwrap();
    l.step(&DoubleClick(mark("chapter-0"))).unwrap();
    let starts: Vec<_> = l
        .effects()
        .iter()
        .filter_map(|e| match e {
            Effect::Player(Command::PlayContext { uri, start, .. }) => Some((uri.id(), start)),
            _ => None,
        })
        .collect();
    assert_eq!(starts.len(), 3);
    assert!(matches!(starts[0], ("book", Some(StartAt::Item(_)))));
    assert!(matches!(starts[1], ("sample", None)));
    assert_ne!(starts[0], starts[2]);
    l.step(&RightClick(mark("chapter-0"))).unwrap();
    l.find(&mark("menu-item: Add to queue")).unwrap();
    assert!(l.find(&mark("menu-item: Mark as finished")).is_err());
    l.step(&Key("Escape".into())).unwrap();
    l.step(&Click(mark("author-link"))).unwrap();
    assert!(matches!(l.app().page().route, Route::Author(_)));
}

#[test]
fn restricted_chapters_do_not_play_or_open_a_menu() {
    for id in ["locked", "capped"] {
        let mut l = book(id);
        l.find(&mark("locked")).unwrap();
        l.step(&DoubleClick(mark("chapter-0"))).unwrap();
        l.step(&RightClick(mark("chapter-0"))).unwrap();
        assert!(l.find(&mark("context-menu")).is_err());
        assert!(!l.effects().iter().any(|e| matches!(e, Effect::Player(_))));
    }
}

#[test]
fn typed_books_keep_their_kind_at_the_shared_show_address() {
    let mut l = book("demo");
    let uri = gravify_model::Uri::audiobook("another");
    l.act(gravify_state::Action::Open(uri.clone()));
    l.wait(100);
    assert_eq!(l.app().page().to_string(), "/show/another");
    l.find(&mark("chapter-0")).unwrap();
    assert!(l.app().store.audiobooks.view(&uri).ready().is_some());
    assert!(!l.app().store.shows.contains(&gravify_model::Uri::show("another")));
}

#[test]
#[cfg_attr(not(windows), ignore = "positions measured with the fonts of Windows")]
fn sample_follows_the_description_until_columns_split() {
    // Measured at 693 and 512, the chapters at 750. This book has a line about Premium above, which takes 32.
    for (width, height, sample_y) in [(1440, 900, 725.), (1920, 1080, 512.)] {
        let mut l = Lab::new(&Setup { page: "/show/book".into(), width, height, ..Default::default() }).unwrap();
        l.act(gravify_state::Action::DragLeft(420));
        l.wait(100);
        let o = l.outcome();
        let rect = |name: &str| o.elements.iter().find(|e| e.name == name).unwrap().rect;
        let sample = rect("trailer-component");
        assert!((sample[1] - sample_y).abs() <= 1., "{width}: {sample:?}");
        if width == 1920 {
            assert_eq!(rect("infinite-scroll-list")[1], 782.);
        }
    }
}

#[test]
fn a_book_that_is_not_out_yet_counts_down() {
    let release = 1_823_472_000;
    for (width, turkish) in [(1440, false), (800, false), (800, true)] {
        let mut l = Lab::new(&Setup { page: "/show/coming".into(), width, ..Default::default() }).unwrap();
        if turkish {
            l.act(Action::Set(Setting::Language("tr".into())));
        }
        l.set_clock(release - 90_061);
        l.wait(100);
        let said =
            |l: &Lab, what: &str| l.painted().iter().any(|m| matches!(&m.what, Painted::Text(s) if &**s == what));
        assert!(said(&l, "25:01:01"), "{width}");
        let date = if turkish { "Yayın tarihi: 14 Eki 2027" } else { "Releases on Oct 14, 2027" };
        assert!(said(&l, date), "{width}");
        let countdown = l.outcome().elements.into_iter().find(|e| e.name == "countdown").unwrap().rect;
        let header = l.outcome().elements.into_iter().find(|e| e.name == "entityAuthor").unwrap().rect;
        assert!(countdown[1] - (header[1] + header[3]) >= 24., "{width}: {countdown:?} {header:?}");
        // Nothing can be played, saved or rated.
        for name in ["play-button", "locked", "rating", "chapter-0", "go-to-audiobook"] {
            assert!(l.find(&mark(name)).is_err(), "{name} at {width}");
        }
        // The bar of the player has a button of this name too.
        let save = |e: &&gravify_lab::Element| e.name == "add-button" && e.visible[3] > 0. && e.rect[1] < 780.;
        assert_eq!(l.outcome().elements.iter().filter(save).count(), 0, "{width}");
        l.step(&Click(mark("more-button"))).unwrap();
        let (share, rate) =
            if turkish { ("Paylaş", "Bu sesli kitabı puanla") } else { ("Share", "Rate this audiobook") };
        l.find(&mark(&format!("menu-item: {share}"))).unwrap();
        assert!(l.find(&mark(&format!("menu-item: {rate}"))).is_err());
        l.step(&Key("Escape".into())).unwrap();
        l.set_clock(release + 1);
        l.wait(100);
        assert!(l.find(&mark("countdown")).is_err());
        l.find(&mark("go-to-audiobook")).unwrap();
        let asked = |l: &Lab| {
            l.requests().iter().filter(|q| matches!(q, Query::Audiobook(uri, 0) if uri.id() == "coming")).count()
        };
        let before = asked(&l);
        l.step(&Click(mark("go-to-audiobook"))).unwrap();
        l.wait(100);
        assert_eq!(asked(&l), before + 1, "the book is asked for again");
    }
}
