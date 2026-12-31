//! A list that has to be complete before it is shown in another order says that something went wrong when a part does not
//! come. It goes on by itself once the server answers again, without a hand on the mouse.

use gravify_lab::{Lab, Setup, Step, Target};
use gravify_model::Uri;
use gravify_state::app::Dialog;
use gravify_state::music::{EpisodeOrder, Setting, Sort};
use gravify_state::{Action, BuiltIn, Failure, Route};

fn complete(lab: &Lab) -> bool {
    let store = &lab.app().store;
    let playlists = store.playlists.values().all(|l| l.rows.is_complete());
    playlists
        && store.collections.values().all(|l| l.rows.is_complete())
        && store.discographies.values().all(|l| l.rows.is_complete())
}

#[test]
fn a_sorted_list_goes_on_by_itself_after_a_failure() {
    let episodes = Setting::Episodes(EpisodeOrder::Title);
    for (page, sort) in [
        ("/playlist/x", Setting::Sort(Sort::Title)),
        ("/collection/your-episodes", episodes),
        ("/artist/x/discography/all", Setting::DiscographyByName(true)),
    ] {
        let mut lab = Lab::new(&Setup { page: page.into(), width: 1280, height: 900, ..Setup::default() }).unwrap();
        assert!(!complete(&lab), "{page} is too short for this test");
        lab.fail_answers(Some(Failure::Other));
        lab.act(Action::Music(sort));
        lab.live(3.);
        assert!(!complete(&lab), "{page}");
        lab.fail_answers(None);
        lab.live(12.);
        assert!(complete(&lab), "{page} stays as it is");
    }
}

/// The page of a discography is an error while a part is missing. It must not come and go with each question.
#[test]
fn a_discography_does_not_flicker_between_its_tries() {
    let page = "/artist/x/discography/all";
    let mut lab = Lab::new(&Setup { page: page.into(), width: 1280, height: 900, ..Setup::default() }).unwrap();
    let error = |lab: &Lab| lab.find(&Target::Name("error-page".into())).is_ok();
    let complete = |lab: &Lab| lab.app().store.discographies.values().all(|l| l.rows.is_complete());
    lab.fail_answers(Some(Failure::Other));
    lab.act(Action::Music(Setting::DiscographyByName(true)));
    lab.wait(500);
    assert!(error(&lab) && !complete(&lab));
    let asked = lab.requests().len();
    lab.hold_answers(true);
    for _ in 0..300 {
        lab.frame(&[]);
        assert!(error(&lab), "it is gone while the next question is on its way");
    }
    lab.fail_answers(None);
    lab.hold_answers(false);
    lab.live(12.);
    assert!(lab.requests().len() > asked, "nothing was asked for");
    assert!(complete(&lab), "the rest does not come");
    assert!(!error(&lab), "the error stays");
}

/// The list is there, but too old to look for duplicates in it, and nothing on the screen moves.
#[test]
fn the_search_for_duplicates_goes_on_by_itself_after_a_failure() {
    let mut lab = Lab::new(&Setup { page: "/collection/tracks".into(), playing: false, ..Setup::default() }).unwrap();
    lab.built_in(BuiltIn::Duplicates.key(), true).unwrap();
    let found = |lab: &Lab| matches!(lab.app().dialog, Some(Dialog::Duplicates { found: Some(_), .. }));
    let look = Action::ShowDialog(Some(Dialog::Duplicates { playlist: Uri::liked_songs(), found: None }));
    lab.act(look.clone());
    lab.wait(2000);
    assert!(found(&lab));
    lab.act(Action::ShowDialog(None));
    lab.act(Action::Go(Route::Extensions.into()));
    // Old enough to be read again, and nothing else is missing that would wake the window.
    lab.wait(40_000);
    lab.fail_answers(Some(Failure::Other));
    lab.act(look);
    lab.live(5.);
    assert!(!found(&lab));
    lab.fail_answers(None);
    lab.live(20.);
    assert!(found(&lab), "it waits for ever");
}

/// Only an empty place says that these rows are missing, and there is nothing to press.
#[test]
fn rows_in_the_middle_of_a_playlist_come_after_a_failure() {
    for failure in [Failure::Other, Failure::Busy(None), Failure::Busy(Some(3))] {
        let mut lab = Lab::new(&Setup { page: "/playlist/x".into(), ..Setup::default() }).unwrap();
        let loaded = |lab: &Lab| -> usize { lab.app().store.playlists.values().map(|l| l.rows.loaded().count()).sum() };
        let before = loaded(&lab);
        lab.fail_answers(Some(failure));
        lab.step(&Step::Hover(Target::Name("main-view".into()))).unwrap();
        lab.step(&Step::Wheel(400.)).unwrap();
        lab.live(5.);
        assert!(lab.app().store.playlists.values().any(|l| l.rows.any_failed()), "the wheel ends where nothing is");
        assert_eq!(loaded(&lab), before);
        lab.fail_answers(None);
        // Who is told to wait and not for how long waits a minute.
        lab.live(if failure == Failure::Busy(None) { 70. } else { 16. });
        assert!(loaded(&lab) > before, "{failure:?}: the rows stay empty");
        // Parts that the wheel only passed may still be missing. One on the screen would be asked for again within 8 s.
        let asked = lab.requests().len();
        lab.live(10.);
        assert_eq!(lab.requests().len(), asked, "{failure:?}: something on the screen is still missing");
    }
}

/// An hour in front of a server that fails: requests and frames, with a page that is there and with one that never was.
#[test]
fn an_hour_of_failures_is_quiet_on_every_page() {
    for failure in [Failure::Other, Failure::Busy(None), Failure::Busy(Some(5))] {
        for (page, broken_from_the_start) in [("/playlist/x", false), ("/artist/new", true), ("/", true)] {
            let start = if broken_from_the_start { "/preferences" } else { page };
            let mut lab = Lab::new(&Setup { page: start.into(), ..Setup::default() }).unwrap();
            lab.live(10.);
            lab.fail_answers(Some(failure));
            if broken_from_the_start {
                lab.act(Action::Go(gravify_state::Location::parse(page).unwrap()));
            }
            let before = lab.requests().len();
            let frames = lab.live(3600.).len();
            let requests = lab.requests().len() - before;
            println!("{failure:?}, {page}: {requests} requests and {frames} frames in an hour");
            assert!(requests <= 700, "{failure:?}, {page}: {requests} requests");
            assert!(!broken_from_the_start || requests >= 50, "{failure:?}, {page}: it was given up");
        }
    }
}
