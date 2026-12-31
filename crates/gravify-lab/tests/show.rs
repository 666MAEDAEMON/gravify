use gravify_lab::{Lab, Setup, Step::*, Target};
use gravify_model::Uri;
use gravify_state::{store::EpisodeFilter, Change, Dialog, Effect, Event, Route};

fn mark(s: &str) -> Target {
    Target::Name(s.into())
}
fn lab() -> Lab {
    Lab::new(&Setup { page: "/show/demo".into(), ..Default::default() }).unwrap()
}

#[test]
fn art_follow_and_trailer() {
    let mut l = lab();
    l.step(&Click(mark("show-artwork"))).unwrap();
    l.wait(300);
    assert!(matches!(l.app().dialog, Some(Dialog::Artwork(..))));
    l.step(&Key("Escape".into())).unwrap();
    l.wait(300);
    l.step(&Click(mark("follow-button"))).unwrap();
    assert_eq!(l.app().store.saved.get(&Uri::show("demo")), Some(true));
    l.step(&Click(mark("trailer-play-button"))).unwrap();
    assert!(l.effects().iter().any(|e| matches!(e, Effect::Player(_))));
    l.step(&Click(mark("Show more"))).unwrap();
    assert!(l.outcome().elements.iter().any(|e| e.name == "Show less"));
    l.step(&Wheel(3.0)).unwrap();
    l.wait(350);
    l.step(&Click(mark("Show less"))).unwrap();
}

#[test]
fn a_long_description_ends_after_four_lines_and_the_button_stands_below() {
    let mut l = lab();
    let find = |l: &Lab, name: &str| l.outcome().elements.iter().find(|e| e.name == name).unwrap().rect;
    let (text, button) = (find(&l, "description"), find(&l, "Show more"));
    assert_eq!(text[3].round(), 88.0);
    assert_eq!((button[0].round(), button[1].round()), (text[0].round(), (text[1] + text[3]).round()));
    assert_eq!(button[3].round(), 22.0);
    l.step(&Click(mark("Show more"))).unwrap();
    let text = find(&l, "description");
    assert!(text[3] > 88.0);
}

#[test]
fn e7_sort_filter_and_mark_an_episode() {
    let mut l = lab();
    l.step(&Click(mark("episode-sort"))).unwrap();
    l.step(&Click(mark("menu-item: Oldest to Newest"))).unwrap();
    assert!(l.app().episode_view.oldest);
    l.step(&Click(mark("episode-filter"))).unwrap();
    l.step(&Click(mark("menu-item: In Progress"))).unwrap();
    l.wait(100);
    assert_eq!(l.app().episode_view.filter, EpisodeFilter::InProgress);
    l.find(&mark("episode-progress")).unwrap();
    l.step(&RightClick(mark("episode-0"))).unwrap();
    l.step(&Click(mark("menu-item: Mark as finished"))).unwrap();
    let change = l
        .effects()
        .iter()
        .find_map(|e| match e {
            Effect::Change(c @ Change::Played { to: true, .. }) => Some(c.clone()),
            _ => None,
        })
        .unwrap();
    let Change::Played { episode, .. } = &change else { unreachable!() };
    assert_eq!(l.app().store.played.get(episode), Some(true));
    l.event(Event::Changed(change.clone(), Err(gravify_state::Failure::Other)));
    assert_eq!(l.app().store.played.get(episode), None);
    l.step(&Click(mark("episode-0"))).unwrap();
    assert!(matches!(l.app().page().route, Route::Episode(_)));
}

#[test]
fn e4_search_and_sticky_menu() {
    let mut l = lab();
    l.step(&Click(mark("show-search-button"))).unwrap();
    l.step(&Click(mark("episode-search"))).unwrap();
    l.step(&Type("Northern".into())).unwrap();
    assert_eq!(&*l.app().episode_view.text, "Northern");
    l.step(&Hover(mark("episode-0"))).unwrap();
    l.step(&Wheel(7.0)).unwrap();
    l.wait(500);
    l.step(&RightClick(mark("sticky-title"))).unwrap();
    l.find(&mark("context-menu")).unwrap();
}

#[test]
fn the_order_of_the_episodes_has_room_for_its_words() {
    let l = Lab::new(&Setup { page: "/show/demo".into(), width: 1920, height: 1080, ..Default::default() }).unwrap();
    let find = |name: &str| l.outcome().elements.iter().find(|e| e.name == name).unwrap().rect;
    let (area, label) = (find("episode-sort"), find("episode-sort-label"));
    assert_eq!(area[2], (label[2] + 40.).ceil());
}

#[test]
fn the_line_above_an_episode_or_chapter_is_two_pixels_high() {
    let look = |page: &str, row: &str| {
        let mut l = Lab::new(&Setup { page: page.into(), width: 1920, height: 1080, ..Default::default() }).unwrap();
        l.wait(1000);
        let place = |name: &str| l.outcome().elements.iter().find(|e| e.name == name).map(|e| e.rect);
        let (row, tools) = (place(row).unwrap(), place("show-search-button"));
        let bytes = l.png().unwrap();
        let mut reader = png::Decoder::new(bytes.as_slice()).read_info().unwrap();
        let mut pixels = vec![0; reader.output_buffer_size()];
        let across = reader.next_frame(&mut pixels).unwrap().width as usize;
        // In the second row the ground has no color of the page any more.
        (row, tools, move |x: f32, y: f32| pixels[(y as usize * across + x as usize) * 4])
    };
    let near = |a: [u8; 4], b: [u8; 4]| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 1);

    let (row, tools, red) = look("/show/demo", "episode-1");
    let line = [-2., -1., 0., 1.].map(|dy| red(row[0] + 300., row[1] + dy));
    assert!(near(line, [18, 33, 42, 18]), "{line:?}");
    let (first, ..) = look("/show/demo", "episode-0");
    assert_eq!(first[1] - 1. - tools.unwrap()[1], 48., "from the search button to the first line");

    // The mark of a chapter is the place of its buttons.
    let (row, _, red) = look("/show/book", "chapter-1");
    let line = [-1., 0., 1., 2.].map(|dy| red(row[0] + 300., row[1] - 68. + dy));
    assert!(near(line, [18, 33, 42, 18]), "{line:?}");
}

/// Two episodes of this show came without a name: one stood as an empty row above all others.
#[test]
fn episodes_that_are_not_allowed_here_have_no_row() {
    let row = |id: &str, name: &str| {
        let lab = Lab::new(&Setup { page: format!("/show/{id}"), height: 1600, ..Default::default() }).unwrap();
        lab.outcome().elements.iter().find(|e| e.name == name).map(|e| (e.rect[1], e.rect[1] + e.rect[3]))
    };
    assert_eq!((row("withheld", "episode-0"), row("withheld", "episode-2")), (None, None));
    let (first, second) = (row("withheld", "episode-1").unwrap(), row("withheld", "episode-3").unwrap());
    assert_eq!(first.0, row("demo", "episode-0").unwrap().0, "the list begins with it");
    assert_eq!(second.0, first.1, "nothing stands between them");
}
