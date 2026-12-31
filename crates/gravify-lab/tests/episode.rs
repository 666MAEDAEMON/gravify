use gravify_lab::{fake, Lab, Setup, Step::*, Target};
use gravify_model::{PlaylistItemContent, Uri};
use gravify_state::{Action, Answer, Command, Effect, Event, Location, Query, Route};

fn mark(s: &str) -> Target {
    Target::Name(s.into())
}
fn lab() -> Lab {
    Lab::new(&Setup { page: "/episode/demo".into(), ..Default::default() }).unwrap()
}

#[test]
fn e20_deep_link_seeks_only_the_requested_episode_once() {
    let mut l = lab();
    l.act(Action::Go(Location::parse("/episode/demo?keep=yes&t=90").unwrap()));
    assert_eq!(l.app().page().to_string(), "/episode/demo?keep=yes");
    let uri = Uri::episode("demo");
    assert!(l.effects().iter().any(|e| matches!(e,Effect::Player(Command::PlayContext{uri:u,..}) if u==&uri)));
    let seeks = |l: &Lab| l.effects().iter().filter(|e| matches!(e, Effect::Player(Command::SeekTo(90000)))).count();
    let mut report = fake::playing();
    l.event(Event::Player(Box::new(report.clone())));
    assert_eq!(seeks(&l), 0);
    let Answer::Episode(e) = fake::answer(&Query::Episode(uri)) else { unreachable!() };
    report.duration_ms = e.duration_ms;
    std::sync::Arc::make_mut(report.playing.as_mut().unwrap()).item = PlaylistItemContent::Episode(e);
    l.event(Event::Player(Box::new(report.clone())));
    l.event(Event::Player(Box::new(report)));
    assert_eq!(seeks(&l), 1);
}

#[test]
fn description_transcript_chapters_and_parent_link() {
    let mut l = lab();
    l.step(&Click(mark("description-timestamp"))).unwrap();
    l.step(&Click(mark("transcript-tab"))).unwrap();
    l.step(&Click(mark("transcript-timestamp"))).unwrap();
    l.step(&Wheel(6.0)).unwrap();
    l.wait(400);
    l.step(&Click(mark("chapters-tab"))).unwrap();
    l.wait(150);
    l.step(&Click(mark("chapter-1"))).unwrap();
    assert_eq!(l.effects().iter().filter(|e| matches!(e, Effect::Player(Command::PlayContext { .. }))).count(), 3);
    l.step(&Click(mark("description-tab"))).unwrap();
    l.step(&Click(mark("See all episodes"))).unwrap();
    assert!(matches!(l.app().page().route, Route::Show(_)));
}

#[test]
fn e26_no_tabs_without_content_and_chapters_redirect() {
    let mut l = lab();
    l.act(Action::Go(Location::parse("/episode/plain?t=-1").unwrap()));
    assert_eq!(l.app().page().param("t"), Some("-1"));
    assert!(l.find(&mark("description-tab")).is_err());
    l.step(&Click(mark("showTitle"))).unwrap();
    assert!(matches!(l.app().page().route, Route::Show(_)));
    l.act(Action::Go(Route::Episode("chapter".into()).into()));
    assert_eq!(l.app().page().route, Route::Show("book".into()));
}

/// The lines of descriptions ran into each other, and nothing in them led anywhere.
#[test]
fn a_description_has_its_lines_and_links() {
    let mut lab = Lab::new(&Setup { page: "/episode/links".into(), ..Default::default() }).unwrap();
    let places = |lab: &Lab, name: &str| {
        lab.outcome().elements.iter().filter(|e| e.name == name).map(|e| e.rect).collect::<Vec<_>>()
    };
    let (text, links) = (places(&lab, "description")[0], places(&lab, "text-link"));
    assert_eq!(links.len(), 2);
    let line = links[0][3];
    // Four lines are shown at first, and the fourth is empty.
    assert_eq!((text[3] / line).round(), 3.);
    assert_eq!((links[0][1], links[1][1]), (text[1] + line, text[1] + 2. * line));
    lab.step(&Click(mark("Show more"))).unwrap();
    assert_eq!((places(&lab, "description")[0][3] / line).round(), 5., "with the second paragraph");
    lab.step(&Click(mark("text-link"))).unwrap();
    let opened = |lab: &Lab, url: &str| lab.effects().iter().any(|e| matches!(e, Effect::OpenUrl(to) if to == url));
    assert!(opened(&lab, "https://www.example.com/tea"));
    // What Spotify has itself opens here.
    lab.step(&Click(mark("text-link#1"))).unwrap();
    assert_eq!(lab.app().page().route, Route::Show("shop".into()));
}
