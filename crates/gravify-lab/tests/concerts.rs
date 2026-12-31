//! Walks through the pages about events. See docs/spec/concerts.md.
use gravify_lab::{Lab, Setup, Step, Target};
use gravify_model::Uri;
use gravify_state::concerts::{Ask, Change as Event_};
use gravify_state::{Action, Change, Effect, Event, Failure, Query, Route};

fn sized(path: &str, width: u32, height: u32) -> Lab {
    let mut lab = Lab::new(&Setup { page: path.into(), width, height, ..Setup::default() }).unwrap();
    lab.wait(400);
    lab
}
fn page(path: &str) -> Lab {
    sized(path, 1440, 900)
}
fn visible(lab: &Lab, s: &str) -> bool {
    lab.find(&Target::Name(s.into())).is_ok()
}
fn click(lab: &mut Lab, s: &str) {
    lab.step(&Step::Click(Target::Name(s.into()))).unwrap_or_else(|e| panic!("{s}: {e}"));
    lab.wait(300);
}
fn reach(lab: &mut Lab, s: &str) {
    for _ in 0..60 {
        if visible(lab, s) {
            return;
        }
        lab.step(&Step::Hover(Target::Name("main-view".into()))).unwrap();
        lab.step(&Step::Wheel(1.)).unwrap();
        lab.wait(300);
    }
    panic!("{s} is nowhere on the page")
}
fn opened(lab: &Lab) -> Vec<&str> {
    lab.effects().iter().filter_map(|e| if let Effect::OpenUrl(url) = e { Some(&**url) } else { None }).collect()
}
fn changes(lab: &Lab) -> Vec<Event_> {
    let own = |e: &Effect| if let Effect::Change(Change::Concerts(c)) = e { Some(c.clone()) } else { None };
    lab.effects().iter().filter_map(own).collect()
}
fn concert(id: &str) -> Uri {
    Uri::parse(&format!("spotify:concert:{id}")).unwrap()
}
fn answer(lab: &mut Lab, change: Event_, ok: bool) {
    let result = if ok { Ok(None) } else { Err(Failure::Other) };
    lab.event(Event::Changed(Change::Concerts(change), result));
    lab.wait(300);
}

#[test]
fn ar17_a_concert_shows_its_tickets_line_up_and_venue() {
    let mut lab = page("/concert/evening");
    for mark in ["event-place", "event-time", "event-saves", "event-save", "event-share", "more-button"] {
        assert!(visible(&lab, mark), "{mark}");
    }
    reach(&mut lab, "event-offer");
    click(&mut lab, "event-offer");
    assert_eq!(opened(&lab), ["https://example.invalid/tickets"]);
    for mark in ["event-artist", "event-link", "venue-info", "event-area", "event-similar", "event-browse"] {
        reach(&mut lab, mark);
    }
    click(&mut lab, "event-browse");
    assert_eq!(lab.outcome().page, "/concerts");
}

#[test]
fn ar17_the_place_opens_the_map() {
    let mut lab = page("/concert/evening");
    click(&mut lab, "event-place");
    assert_eq!(opened(&lab), ["https://maps.google.com/?q=Harbour+Hall%2C+North+Shore%2C+SE&ll=59.5%2C17.25"]);
}

#[test]
fn ar17_the_line_up_leads_to_the_artist_and_the_next_concert() {
    let mut lab = page("/concert/evening");
    reach(&mut lab, "event-link");
    click(&mut lab, "event-link");
    assert!(lab.outcome().page.starts_with("/concert/"));
    assert_ne!(lab.outcome().page, "/concert/evening");
    let mut lab = page("/concert/evening");
    reach(&mut lab, "event-artist");
    click(&mut lab, "event-artist");
    assert!(lab.outcome().page.starts_with("/artist/"));
}

#[test]
fn m27_saving_an_event_shows_at_once_and_is_undone_when_refused() {
    let mut lab = page("/concert/evening");
    let save = Event_::Save { concert: concert("evening"), to: true };
    click(&mut lab, "event-save");
    assert_eq!(changes(&lab), std::slice::from_ref(&save));
    assert!(visible(&lab, "event-saved"));
    answer(&mut lab, save, false);
    assert!(visible(&lab, "event-save"));
    assert_eq!(lab.app().toasts.shown().len(), 1);
}

#[test]
fn m27_the_menu_pins_shares_and_says_no() {
    for (item, artist) in [("Not interested in this event", false), ("Not interested in this artist", true)] {
        let mut lab = page("/concert/evening");
        click(&mut lab, "more-button");
        assert!(!visible(&lab, "menu-item: Pin event"), "only the library knows what is pinned");
        lab.step(&Step::Hover(Target::Name("menu-item: Share".into()))).unwrap();
        lab.wait(400);
        assert!(visible(&lab, "menu-item: Copy link to Concert"));
        click(&mut lab, &format!("menu-item: {item}"));
        let [change] = &changes(&lab)[..] else { panic!("{:?}", changes(&lab)) };
        assert!(matches!(change, Event_::Hide { artist: a, to: true, .. } if a.is_some() == artist), "{change:?}");
    }
}

#[test]
fn a_concert_that_is_over_offers_others() {
    let mut lab = page("/concert/past");
    assert!(!visible(&lab, "event-save"));
    click(&mut lab, "more-button");
    assert!(!visible(&lab, "menu-item: Not interested in this event"));
    lab.step(&Step::Key("Escape".into())).unwrap();
    reach(&mut lab, "event-ended");
    assert!(!visible(&lab, "event-offer"));
    reach(&mut lab, "event-more");
    click(&mut lab, "event-more");
    assert_eq!(lab.outcome().page, "/concerts");
}

#[test]
fn a_concert_opens_with_the_title_of_its_card() {
    let mut lab = page("/concert/evening");
    reach(&mut lab, "event-link");
    let next = lab.app().store.concerts.events.view(&concert("evening")).ready().unwrap().lineup[0].near[0].clone();
    lab.hold_answers(true);
    lab.act(Action::Go(Route::of(&next.uri).unwrap().into()));
    lab.wait(400);
    assert_eq!(&*lab.app().store.known(&next.uri).unwrap().name, &*next.title);
    assert!(visible(&lab, "entityTitle"));
    assert!(!visible(&lab, "event-save"));
}

#[test]
fn a_concert_nobody_knows_says_so() {
    let lab = page("/concert/missing");
    assert!(!visible(&lab, "event-save"));
    assert!(visible(&lab, "error-page"));
}

#[test]
fn concerts_fit_every_window() {
    for (width, height) in [(1440, 900), (1920, 1080), (800, 600)] {
        for id in ["evening", "past", "cancelled", "sold", "long", "rtl", "bare"] {
            let mut lab = sized(&format!("/concert/{id}"), width, height);
            let view = lab.outcome().elements.iter().find(|e| e.name == "main-view").unwrap().rect;
            for _ in 0..12 {
                for e in lab.outcome().elements.iter().filter(|e| e.name.starts_with("event-")) {
                    let [x, _, w, _] = e.rect;
                    let inside = x >= view[0] - 1. && x + w <= view[0] + view[2] + 1.;
                    assert!(inside || e.name == "event-genre", "{id} {width}: {} {:?}", e.name, e.rect);
                }
                lab.step(&Step::Hover(Target::Name("main-view".into()))).unwrap();
                lab.step(&Step::Wheel(3.)).unwrap();
                lab.wait(200);
            }
        }
    }
}

/// Wednesday, 3 April 2030.
const TODAY: i64 = 22_007 * 86_400 + 43_200;

fn feed(path: &str) -> Lab {
    let mut lab = page(path);
    lab.set_clock(TODAY);
    lab.wait(100);
    lab
}
fn address(lab: &Lab) -> String {
    let at = lab.app().page();
    let params: Vec<_> = at.params.iter().map(|(key, value)| format!("{key}={value}")).collect();
    at.route.path() + if params.is_empty() { "" } else { "?" } + &params.join("&")
}
fn feeds(lab: &Lab) -> Vec<Ask> {
    let own =
        |q: &Query| if let Query::Concerts(a @ (Ask::Feed(_) | Ask::More(..))) = q { Some(a.clone()) } else { None };
    lab.requests().iter().filter_map(own).collect()
}

#[test]
fn ar27_the_feed_shows_shelves_groups_and_venues() {
    let mut lab = feed("/concerts");
    for mark in ["entityTitle", "events-genres", "Select dates", "This weekend", "shelf"] {
        assert!(visible(&lab, mark), "{mark}");
    }
    assert!(!visible(&lab, "events-clear"), "nothing is chosen");
    click(&mut lab, "card");
    assert!(lab.outcome().page.starts_with("/concert/"));
}

#[test]
fn ar27_several_concerts_of_one_artist_open_a_window() {
    let mut lab = feed("/concerts");
    click(&mut lab, "event-group");
    assert!(visible(&lab, "group-event"));
    lab.step(&Step::Key("Escape".into())).unwrap();
    lab.wait(500);
    assert!(!visible(&lab, "group-event"));
    click(&mut lab, "event-group");
    click(&mut lab, "group-event");
    assert!(lab.outcome().page.starts_with("/concert/"));
    lab.wait(500);
    assert!(!visible(&lab, "group-event"));
}

#[test]
fn ar27_a_venue_opens_the_map() {
    let mut lab = feed("/concerts");
    reach(&mut lab, "event-venue");
    click(&mut lab, "event-venue");
    assert_eq!(opened(&lab), ["https://maps.google.com/?q=Room+0"]);
}

#[test]
fn ar27_a_weekend_goes_into_the_address_and_out_again() {
    let mut lab = feed("/concerts");
    click(&mut lab, "This weekend");
    assert_eq!(address(&lab), "/concerts?startDate=2030-04-05&endDate=2030-04-07");
    let Some(Ask::Feed(asked)) = feeds(&lab).pop() else { panic!() };
    assert_eq!(asked.days, Some(("2030-04-05".into(), "2030-04-07".into())));
    assert!(visible(&lab, "events-clear"));
    click(&mut lab, "This weekend");
    assert_eq!(address(&lab), "/concerts");
    click(&mut lab, "Next weekend");
    click(&mut lab, "events-clear");
    assert_eq!(address(&lab), "/concerts");
}

#[test]
fn ar27_days_are_chosen_in_a_calendar() {
    let mut lab = feed("/concerts");
    click(&mut lab, "Select dates");
    click(&mut lab, "day-2030-04-02");
    click(&mut lab, "day-2030-04-10");
    click(&mut lab, "day-2030-04-08");
    assert_eq!(address(&lab), "/concerts", "nothing counts before Done");
    click(&mut lab, "days-done");
    assert_eq!(address(&lab), "/concerts?startDate=2030-04-08&endDate=2030-04-10", "yesterday cannot be chosen");
    lab.wait(500);
    click(&mut lab, "Apr\u{a0}8 - Apr\u{a0}10");
    click(&mut lab, "days-next");
    assert!(visible(&lab, "day-2030-06-01") && !visible(&lab, "day-2030-04-08"));
    click(&mut lab, "days-clear");
    click(&mut lab, "days-done");
    assert_eq!(address(&lab), "/concerts");
}

#[test]
fn ar27_genres_are_chosen_in_a_window() {
    let mut lab = feed("/concerts");
    click(&mut lab, "events-genres");
    click(&mut lab, "genre-Jazz");
    click(&mut lab, "genre-Pop");
    click(&mut lab, "genres-show");
    assert_eq!(address(&lab), "/concerts/genre/7-Jazz?genres=7&genres=2");
    let Some(Ask::Feed(asked)) = feeds(&lab).pop() else { panic!() };
    assert_eq!(asked.genres.iter().map(|g| g.as_str()).collect::<Vec<_>>(), ["spotify:concept:7", "spotify:concept:2"]);
    lab.wait(500);
    click(&mut lab, "events-genres");
    click(&mut lab, "genres-clear");
    click(&mut lab, "genres-show");
    assert_eq!(address(&lab), "/concerts");
}

#[test]
fn ar27_days_go_on_with_load_more() {
    let mut lab = feed("/concerts/genre/7-Jazz");
    reach(&mut lab, "events-more");
    let before = lab.outcome().page;
    click(&mut lab, "events-more");
    assert!(matches!(feeds(&lab).pop(), Some(Ask::More(_, page)) if &*page == "1"));
    assert_eq!(lab.outcome().page, before);
    for _ in 0..2 {
        reach(&mut lab, "events-more");
        if feeds(&lab).len() < 3 {
            click(&mut lab, "events-more");
        }
        lab.wait(300);
        if !visible(&lab, "events-more") {
            break;
        }
    }
    let asked: Vec<_> = feeds(&lab).into_iter().filter(|a| matches!(a, Ask::More(..))).collect();
    assert_eq!(asked.len(), 2, "there are three pages");
}

#[test]
fn ar27_a_place_without_events_says_so_and_a_failure_can_be_tried_again() {
    let lab = feed("/concerts/location/404-Nowhere");
    assert!(visible(&lab, "nothing-yet") && visible(&lab, "events-clear"));
    let mut lab = feed("/concerts/location/500-Nowhere");
    assert!(visible(&lab, "error-page") && visible(&lab, "events-clear"));
    let before = feeds(&lab).len();
    click(&mut lab, "Reload");
    assert_eq!(feeds(&lab).len(), before + 1);
}

#[test]
fn ar27_the_page_stands_before_anything_is_loaded() {
    let mut lab = page("/");
    lab.hold_answers(true);
    lab.act(Action::Go(Route::Concerts.into()));
    lab.wait(400);
    assert!(visible(&lab, "entityTitle") && visible(&lab, "Select dates") && visible(&lab, "loading"));
}

fn typed(lab: &mut Lab, text: &str) {
    lab.step(&Step::Type(text.into())).unwrap();
    lab.wait(400);
}
fn key(lab: &mut Lab, key: &str) {
    lab.step(&Step::Key(key.into())).unwrap();
    lab.wait(100);
}
fn finds(lab: &Lab) -> Vec<String> {
    let own = |q: &Query| if let Query::Concerts(Ask::Find(text)) = q { Some(text.to_string()) } else { None };
    lab.requests().iter().filter_map(own).collect()
}
/// The place of the account in the window, with what can be done about it.
fn home_place(path: &str) -> Lab {
    let mut lab = feed(path);
    click(&mut lab, "events-place");
    click(&mut lab, "place-name");
    lab
}

#[test]
fn ar26_another_place_and_distance_go_into_the_address() {
    let mut lab = home_place("/concerts?startDate=2030-04-26&endDate=2030-04-28");
    assert!(visible(&lab, "place-home"));
    typed(&mut lab, "far");
    assert_eq!(finds(&lab), ["far"], "asked once nobody types anymore");
    assert!(!visible(&lab, "place-home"));
    click(&mut lab, "place-200");
    assert_eq!(address(&lab), "/concerts/location/200-Far-Harbour-NO?startDate=2030-04-26&endDate=2030-04-28");
    assert!(visible(&lab, "stops"), "back at the distance");
    click(&mut lab, "stops");
    click(&mut lab, "place-show");
    let to = "/concerts/location/200-Far-Harbour-NO?startDate=2030-04-26&endDate=2030-04-28&radius=50";
    assert_eq!(address(&lab), to);
    lab.wait(500);
    assert!(!visible(&lab, "stops"));
    assert!(changes(&lab).is_empty(), "the place of the account stays");
    let Some(Ask::Feed(asked)) = feeds(&lab).pop() else { panic!() };
    assert_eq!((asked.place, asked.radius), (Some(("200".into(), "gc7".into())), Some(50)));
}

#[test]
fn ar26_places_are_reached_with_the_keyboard_and_remembered() {
    let mut lab = home_place("/concerts");
    typed(&mut lab, "zz");
    assert!(visible(&lab, "places-none"));
    key(&mut lab, "Backspace");
    key(&mut lab, "Backspace");
    typed(&mut lab, "fa");
    for k in ["Down", "Down", "Up", "Enter"] {
        key(&mut lab, k);
    }
    lab.wait(300);
    assert_eq!(address(&lab), "/concerts/location/200-Far-Harbour-NO");
    click(&mut lab, "place-name");
    assert!(visible(&lab, "place-200"), "a recent search");
    click(&mut lab, "forget-200");
    assert!(!visible(&lab, "place-200") && lab.app().settings.recent_places.is_empty());
    click(&mut lab, "place-back");
    assert!(visible(&lab, "stops"));
}

#[test]
fn ar26_the_place_of_the_account_is_changed_after_a_question() {
    let mut lab = home_place("/concerts/location/404-Nowhere");
    click(&mut lab, "place-change");
    typed(&mut lab, "far");
    click(&mut lab, "place-200");
    assert!(visible(&lab, "place-question") && changes(&lab).is_empty());
    click(&mut lab, "place-confirm");
    let [change] = &changes(&lab)[..] else { panic!("one change") };
    assert!(matches!(change, Event_::Place(Some(to)) if &*to.id == "200"));
    click(&mut lab, "place-confirm");
    assert_eq!(changes(&lab).len(), 1, "it waits for the answer");
    answer(&mut lab, change.clone(), false);
    assert!(visible(&lab, "place-refused") && address(&lab) == "/concerts/location/404-Nowhere");
    click(&mut lab, "place-confirm");
    assert_eq!(changes(&lab).len(), 2);
    answer(&mut lab, change.clone(), true);
    lab.wait(500);
    assert!(!visible(&lab, "place-question"));
    assert_eq!(address(&lab), "/concerts?radius=100");
}

#[test]
fn ar26_the_place_of_the_account_is_cleared() {
    let mut lab = home_place("/concerts");
    click(&mut lab, "place-clear");
    assert_eq!(changes(&lab), [Event_::Place(None)]);
    answer(&mut lab, Event_::Place(None), false);
    assert!(visible(&lab, "place-refused"));
    click(&mut lab, "place-clear");
    answer(&mut lab, Event_::Place(None), true);
    lab.wait(500);
    assert!(!visible(&lab, "place-home") && address(&lab) == "/concerts");
}

#[test]
fn ar18_all_concerts_of_an_artist_come_from_their_own_request() {
    let mut lab = page("/artist/x/concerts");
    let tours = |lab: &Lab| lab.requests().iter().filter(|q| matches!(q, Query::Concerts(Ask::Tour(_)))).count();
    assert_eq!(tours(&lab), 1);
    assert!(visible(&lab, "change-location") && visible(&lab, "concert"));
    click(&mut lab, "share-concerts");
    let copied = |e: &Effect| matches!(e, Effect::Copy(text) if text.ends_with("/artist/x/concerts"));
    assert!(lab.effects().iter().any(copied) || lab.copied().ends_with("/artist/x/concerts"));
    reach(&mut lab, "find-events");
    click(&mut lab, "find-events");
    assert_eq!(address(&lab), "/concerts");
}

#[test]
fn ar18_an_artist_without_concerts_leads_to_all_events() {
    for artist in ["quiet", "nowhere"] {
        let mut lab = page(&format!("/artist/{artist}/concerts"));
        assert!(!visible(&lab, "concert"));
        reach(&mut lab, "browse-events");
        click(&mut lab, "browse-events");
        assert_eq!(address(&lab), "/concerts", "{artist}");
    }
    let mut lab = page("/artist/far/concerts");
    reach(&mut lab, "concert");
    click(&mut lab, "concert");
    assert!(address(&lab).starts_with("/concert/"));
}

#[test]
fn ar26_the_page_of_an_artist_changes_the_place_of_the_account() {
    let mut lab = page("/artist/x/concerts");
    click(&mut lab, "change-location");
    assert!(!visible(&lab, "place-home") && !visible(&lab, "place-back"));
    typed(&mut lab, "far");
    click(&mut lab, "place-200");
    click(&mut lab, "place-confirm");
    let [change] = &changes(&lab)[..] else { panic!("one change") };
    answer(&mut lab, change.clone(), true);
    lab.wait(500);
    assert!(!visible(&lab, "place-question"));
    assert_eq!(address(&lab), "/artist/x/concerts", "the page stays");
    let tours = lab.requests().iter().filter(|q| matches!(q, Query::Concerts(Ask::Tour(_)))).count();
    assert_eq!(tours, 2, "asked again around the new place");
}

#[test]
fn ar18_the_header_stands_before_the_concerts_are_loaded() {
    let mut lab = page("/artist/x");
    lab.hold_answers(true);
    lab.act(Action::Go(Route::Artist("x".into(), gravify_state::ArtistPage::Concerts).into()));
    lab.wait(400);
    assert!(visible(&lab, "entity-header") && visible(&lab, "share-concerts") && visible(&lab, "loading"));
}

#[test]
fn ar18_a_long_name_makes_its_row_higher() {
    let rows = |width, height| {
        let mut lab = sized("/artist/x/concerts", width, height);
        reach(&mut lab, "concert#1");
        let rows = lab.outcome().elements;
        rows.iter().filter(|e| e.name == "concert").take(2).map(|e| e.rect[3]).collect::<Vec<_>>()
    };
    let [short, long] = rows(1920, 1080)[..] else { panic!("two rows") };
    assert!((short - 64.).abs() < 1. && long > short, "two lines: {short} and {long}");
    let narrow = rows(800, 600)[1];
    assert!(narrow > long + 20., "a narrow window needs more lines: {long} and {narrow}");
}

#[test]
fn the_filters_stand_where_they_stay_before_the_places_are_known() {
    let mut lab = page("/home");
    lab.hold_answers(true);
    lab.act(Action::Go(Route::Concerts.into()));
    lab.wait(1000);
    assert!(visible(&lab, "events-place"), "the button for the place comes later and pushes the others aside");
    lab.hold_answers(false);
    lab.wait(1000);
    assert!(visible(&lab, "events-place"));
}

#[test]
fn a_week_of_the_calendar_begins_as_the_language_has_it() {
    for (language, button) in [("en", "Select dates"), ("tr", "Tarih seç")] {
        let mut lab = feed("/concerts");
        lab.act(Action::Set(gravify_state::Setting::Language(language.into())));
        lab.wait(400);
        click(&mut lab, button);
        // The 7th of April 2030 is a Sunday.
        let at = |day: &str| lab.find(&Target::Name(format!("day-2030-04-{day}"))).unwrap();
        let [monday, saturday, sunday, next] = ["01", "06", "07", "08"].map(at);
        if language == "tr" {
            assert!(sunday.y == monday.y && sunday.x == saturday.x + 40. && sunday.x == monday.x + 240.);
            assert!(next.x == monday.x && next.y == monday.y + 40.);
        } else {
            assert!(saturday.y == monday.y && sunday.x == monday.x - 40. && sunday.y == monday.y + 40.);
            assert!(next.y == sunday.y && next.x == monday.x);
        }
    }
}
