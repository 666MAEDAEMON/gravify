//! The round sign beside a song and the sheet behind its check mark. See docs/spec/add-to-playlist.md.

use gravify_lab::{Lab, Setup, Step, Target};
use gravify_model::{Uri, UriKind};
use gravify_state::store::{Destination, DestinationOrder, DestinationPage};
use gravify_state::{Action, Answer, Change, Dialog, Effect, Event, Failure, Message, Query};
use std::time::Instant;

/// Where the pointer rests on nothing of the sign.
const AWAY: Target = Target::At(640., 300.);

fn name(text: &str) -> Target {
    Target::Name(text.into())
}

fn has(lab: &Lab, text: &str) -> bool {
    lab.find(&name(text)).is_ok()
}

fn bounds(lab: &Lab, name: &str) -> [f32; 4] {
    lab.outcome().elements.into_iter().rev().find(|e| e.name == name).unwrap_or_else(|| panic!("no {name}")).rect
}

fn walk(lab: &mut Lab, steps: &[Step]) {
    for step in steps {
        lab.step(step).unwrap_or_else(|e| panic!("{step:?}: {e}"));
    }
}

fn click(lab: &mut Lab, text: &str) {
    walk(lab, &[Step::Click(name(text))]);
}

fn key(lab: &mut Lab, text: &str) {
    walk(lab, &[Step::Key(text.into())]);
}

fn window(width: u32, height: u32) -> Lab {
    Lab::new(&Setup { page: "/playlist/x".into(), width, height, ..Setup::default() }).unwrap()
}

fn song(lab: &Lab) -> Uri {
    lab.app().player.playing.as_ref().unwrap().item.uri().clone()
}

/// Whether the playing song is saved does not matter to the caller.
fn know(lab: &mut Lab, saved: bool) -> Uri {
    let uri = song(lab);
    let known = Answer::Saved(vec![(uri.clone(), saved)]);
    lab.event(Event::Answer(Query::Saved([uri.clone()].into()), Ok(known)));
    if lab.app().store.saved.get(&uri) != Some(saved) {
        let change = Change::Save { uris: [uri.clone()].into(), to: saved };
        lab.act(Action::Do(change.clone()));
        lab.event(Event::Changed(change, Ok(None)));
        lab.wait(12_000);
    }
    assert_eq!(lab.app().store.saved.get(&uri), Some(saved));
    uri
}

/// Opens the sheet at the sign in the player bar.
fn sheet(lab: &mut Lab) -> Uri {
    let uri = know(lab, true);
    click(lab, "player-add-button");
    lab.wait(250);
    assert_eq!(lab.app().dialog, Some(Dialog::Curate(uri.clone())));
    uri
}

fn changes(lab: &Lab) -> Vec<Change> {
    let all = lab.effects().iter();
    all.filter_map(|e| if let Effect::Change(c @ Change::Curate { .. }) = e { Some(c.clone()) } else { None }).collect()
}

/// The rows of the list as it is in the store.
fn rows(lab: &Lab) -> Vec<Destination> {
    let lists = lab.app().store.destinations.values();
    let mut lists: Vec<_> = lists.map(|l| l.rows.loaded().map(|(_, p)| p.clone()).collect::<Vec<_>>()).collect();
    lists.sort_by_key(Vec::len);
    lists.pop().unwrap()
}

/// Puts another answer in the place of the made-up one.
fn answer(lab: &mut Lab, own: UriKind, places: Vec<Destination>) {
    let query = lab.requests().iter().rev().find(|q| matches!(q, Query::Destinations(_, 0))).cloned().unwrap();
    let uri = if own == UriKind::Episode { Uri::your_episodes() } else { Uri::liked_songs() };
    let rows = places.iter().take(50).cloned().collect();
    let page = DestinationPage { total: places.len(), rows, own: Some(Destination { uri, ..Default::default() }) };
    lab.event(Event::Answer(query, Ok(Answer::Destinations(page))));
}

#[test]
fn search_choose_two_and_done_sends_exactly_these() {
    let mut lab = window(1280, 800);
    let uri = sheet(&mut lab);
    assert!(!has(&lab, "Done") && has(&lab, "Cancel") && has(&lab, "Saved in"));
    let all = rows(&lab);
    let held = all.iter().find(|p| p.holds).unwrap().clone();
    let new = all.iter().find(|p| !p.holds && p.uri.kind() == UriKind::Playlist).unwrap().clone();
    // One that has the song, and one that is found by its name.
    click(&mut lab, &held.name);
    assert!(has(&lab, "Done"));
    click(&mut lab, "Find a playlist");
    walk(&mut lab, &[Step::Type(new.name.to_string()), Step::Wait(300)]);
    let found = lab.app().store.destinations.values().map(|l| l.rows.len()).min().unwrap();
    assert!(found < all.len());
    let row = rows(&lab).into_iter().find(|p| p.name == new.name && !p.holds).unwrap();
    click(&mut lab, "playlist-destination");
    assert!(changes(&lab).is_empty());
    click(&mut lab, "Done");
    lab.wait(200);
    let sent = changes(&lab);
    assert_eq!(sent.len(), 1);
    let Change::Curate { item, saved, add, remove, placed } = &sent[0] else { unreachable!() };
    assert_eq!((item, saved), (&uri, &None));
    let uris = |of: &[Destination]| of.iter().map(|p| p.uri.clone()).collect::<Vec<_>>();
    assert_eq!((uris(add), uris(remove)), (vec![row.uri], vec![held.uri]));
    assert!(placed[1]);
    assert!(lab.app().dialog.is_none() && !has(&lab, "curation-popover"));

    // One message for all of it.
    let before = lab.app().toasts.shown().len();
    lab.event(Event::Changed(sent[0].clone(), Ok(None)));
    let toasts = lab.app().toasts.shown();
    assert_eq!(toasts.len(), before + 1);
    assert!(toasts.last().unwrap().text == Message::ChangesSaved && toasts.last().unwrap().action.is_none());
}

#[test]
fn cancel_and_a_choice_taken_back_send_nothing() {
    let mut lab = window(1280, 800);
    sheet(&mut lab);
    click(&mut lab, "playlist-destination#1");
    click(&mut lab, "Cancel");
    lab.wait(200);
    assert!(lab.app().dialog.is_none() && changes(&lab).is_empty());
    sheet(&mut lab);
    click(&mut lab, "playlist-destination#1");
    click(&mut lab, "playlist-destination#1");
    assert!(!has(&lab, "Done"));
    // Without changes a press beside it closes the sheet, with one it stays.
    click(&mut lab, "playlist-destination#1");
    walk(&mut lab, &[Step::Click(Target::At(4., 4.))]);
    assert!(lab.app().dialog.is_some());
    click(&mut lab, "playlist-destination#1");
    walk(&mut lab, &[Step::Click(Target::At(4., 4.))]);
    assert!(lab.app().dialog.is_none() && changes(&lab).is_empty());
}

#[test]
fn a_choice_does_not_move_a_row() {
    let mut lab = window(1280, 800);
    sheet(&mut lab);
    let place = bounds(&lab, "Liked Songs");
    click(&mut lab, "Liked Songs");
    lab.wait(400);
    assert_eq!(bounds(&lab, "Liked Songs"), place);
    click(&mut lab, "Done");
    let sent = changes(&lab);
    assert!(
        matches!(&sent[0], Change::Curate { saved: Some(false), add, remove, .. } if add.is_empty() && remove.is_empty())
    );
}

#[test]
fn the_keyboard_alone_is_enough() {
    let mut lab = window(1280, 800);
    sheet(&mut lab);
    walk(&mut lab, &[Step::Type("zzz".into()), Step::Wait(100)]);
    assert!(has(&lab, "no-results"));
    key(&mut lab, "Escape");
    lab.wait(100);
    assert!(lab.app().dialog.is_some() && !has(&lab, "no-results"));
    // Clear cross aside, the rows follow the field and the row for a new playlist.
    for _ in 0..12 {
        key(&mut lab, "Down");
        if lab.outcome().elements.iter().any(|e| e.name == "Done") {
            break;
        }
        key(&mut lab, "Space");
        lab.wait(50);
        if lab.app().dialog.is_none() {
            break;
        }
    }
    let done = has(&lab, "Done") || !changes(&lab).is_empty();
    assert!(done || lab.app().dialog.is_none());
    key(&mut lab, "Escape");
    lab.wait(200);
    assert!(lab.app().dialog.is_none(), "Escape closes it also with changes");
    assert!(changes(&lab).is_empty());
}

#[test]
fn a_folder_opens_beside_the_sheet() {
    let mut lab = window(1280, 800);
    sheet(&mut lab);
    walk(&mut lab, &[Step::Type("weekend".into()), Step::Wait(200)]);
    key(&mut lab, "Escape");
    lab.wait(100);
    let mut tries = 0;
    while !has(&lab, "Weekend") {
        walk(&mut lab, &[Step::Hover(name("playlist-destination")), Step::Wheel(2.), Step::Wait(300)]);
        tries += 1;
        assert!(tries < 40, "no folder in the list");
    }
    walk(&mut lab, &[Step::Hover(name("Weekend")), Step::Wait(500)]);
    let (sheet, folder) = (bounds(&lab, "curation-popover"), bounds(&lab, "curation-folder"));
    assert!(folder[0] >= sheet[0] + sheet[2] || folder[0] + folder[2] <= sheet[0], "{sheet:?} {folder:?}");
    key(&mut lab, "Escape");
    assert!(!has(&lab, "curation-folder") && lab.app().dialog.is_some());
}

#[test]
fn without_room_beside_the_sheet_a_folder_opens_on_a_click_and_keeps_the_footer() {
    let mut lab = window(800, 600);
    sheet(&mut lab);
    walk(&mut lab, &[Step::Type("weekend".into()), Step::Wait(300), Step::Hover(name("Weekend")), Step::Wait(700)]);
    assert!(!has(&lab, "curation-folder"), "the list must not go away under the pointer");
    click(&mut lab, "Weekend");
    lab.wait(400);
    assert_eq!(bounds(&lab, "curation-folder"), bounds(&lab, "curation-popover"));
    click(&mut lab, "playlist-destination");
    lab.wait(100);
    click(&mut lab, "Done");
    assert_eq!(changes(&lab).len(), 1);
}

#[test]
fn the_order_goes_round_and_is_kept() {
    let mut lab = window(1280, 800);
    sheet(&mut lab);
    let mut seen = vec![lab.app().settings.save_order];
    for _ in 0..4 {
        let mut tries = 0;
        while !has(&lab, "sort-order") {
            walk(&mut lab, &[Step::Hover(name("playlist-destination")), Step::Wheel(2.), Step::Wait(300)]);
            tries += 1;
            assert!(tries < 40, "no order in the list");
        }
        click(&mut lab, "sort-order");
        lab.wait(100);
        seen.push(lab.app().settings.save_order);
    }
    use DestinationOrder::*;
    assert_eq!(seen, [Updated, Added, Alphabetical, Recents, Updated]);
}

#[test]
fn the_sheet_stays_in_a_small_window_with_long_names() {
    for (width, height) in [(800, 600), (1280, 800), (1920, 1080)] {
        let mut lab = window(width, height);
        sheet(&mut lab);
        let long = |i: usize| Destination {
            uri: Uri::playlist(&format!("long{i}")),
            name: "A very long name that goes on and on without an end in sight ".repeat(4).into(),
            songs: Some(12_345),
            holds: i < 2,
            from: (i == 0).then(|| "A folder with a long name as well ".repeat(3).into()),
            ..Default::default()
        };
        answer(&mut lab, UriKind::Track, (0..9).map(long).collect());
        lab.wait(300);
        let [x, y, w, h] = bounds(&lab, "curation-popover");
        assert!(x >= 10. && y >= 10. && x + w <= width as f32 - 10. && y + h <= height as f32 - 10., "{x} {y} {w} {h}");
        assert!((w - 292.).abs() < 0.01, "{w}");
        assert!((300. ..=490.).contains(&h), "{h}");
        let sign = bounds(&lab, "player-add-button");
        assert!(y + h <= sign[1], "the sheet covers the sign");
    }
}

#[test]
fn five_hundred_playlists_draw_as_few_rows_as_nine() {
    let mut lab = window(1280, 800);
    sheet(&mut lab);
    let place = |i: usize| Destination {
        uri: Uri::playlist(&format!("many{i}")),
        name: format!("List {i}").into(),
        ..Default::default()
    };
    answer(&mut lab, UriKind::Track, (0..500).map(place).collect());
    lab.wait(300);
    let rows = |lab: &Lab| lab.outcome().elements.iter().filter(|e| e.name == "playlist-destination").count();
    assert!((4..12).contains(&rows(&lab)), "{}", rows(&lab));
    let start = Instant::now();
    walk(&mut lab, &[Step::Hover(name("playlist-destination")), Step::Wheel(200.), Step::Wait(600)]);
    assert!(rows(&lab) < 12);
    let asked = lab.requests().iter().filter(|q| matches!(q, Query::Destinations(_, at) if *at > 0)).count();
    assert!((1..=10).contains(&asked), "{asked} pages");
    assert!(start.elapsed().as_secs() < 30);
}

#[test]
fn rows_that_are_on_their_way_have_the_same_height() {
    let mut lab = window(1280, 800);
    know(&mut lab, true);
    lab.hold_answers(true);
    click(&mut lab, "player-add-button");
    lab.wait(250);
    assert!(has(&lab, "loading"));
    let waiting = bounds(&lab, "curation-popover");
    lab.hold_answers(false);
    lab.wait(300);
    assert!(has(&lab, "playlist-destination"));
    assert_eq!(bounds(&lab, "curation-popover"), waiting);
}

#[test]
fn resting_on_the_check_asks_for_the_sheet_before_the_click() {
    let mut lab = window(1280, 800);
    know(&mut lab, true);
    let asked = |lab: &Lab| lab.requests().iter().any(|q| matches!(q, Query::Destinations(..)));
    assert!(!asked(&lab));
    walk(&mut lab, &[Step::Hover(name("player-add-button")), Step::Wait(250)]);
    assert!(asked(&lab));
    walk(&mut lab, &[Step::Click(name("player-add-button"))]);
    assert!(has(&lab, "playlist-destination") && !has(&lab, "loading"));
}

#[test]
fn the_covers_are_there_when_the_sheet_opens() {
    let mut lab = window(1280, 800);
    know(&mut lab, true);
    walk(&mut lab, &[Step::Hover(name("player-add-button")), Step::Wait(400)]);
    walk(&mut lab, &[Step::Tap(name("player-add-button"))]);
    while !has(&lab, "playlist-destination") {
        walk(&mut lab, &[Step::Frames(1)]);
    }
    let [x, y, w, h] = bounds(&lab, "curation-popover");
    let inside = |r: [f32; 4]| r[0] >= x && r[1] >= y && r[0] < x + w && r[1] < y + h;
    let missing = lab.outcome().elements.into_iter().filter(|e| e.name == "picture-missing" && inside(e.rect));
    assert_eq!(missing.count(), 0);
}

#[test]
fn the_closing_sheet_fades_and_does_not_vanish_at_once() {
    let mut lab = window(1280, 800);
    sheet(&mut lab);
    let [x, y, w, _] = bounds(&lab, "curation-popover");
    // A place in the empty part of the title line.
    let at = ((x + w - 40.) as usize, (y + 20.) as usize);
    let open = pixel(&mut lab, at);
    walk(&mut lab, &[Step::Tap(name("Cancel")), Step::Frames(1)]);
    let near = |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) < 8);
    assert!(near(pixel(&mut lab, at), open), "{open:?}");
    lab.wait(300);
    assert!(!near(pixel(&mut lab, at), open));

    // The buttons stay where they are on the way out.
    sheet(&mut lab);
    click(&mut lab, "playlist-destination#1");
    let cancel = bounds(&lab, "Cancel");
    walk(&mut lab, &[Step::Tap(name("Done")), Step::Frames(1)]);
    assert!(has(&lab, "Done") && bounds(&lab, "Cancel") == cancel);
    lab.wait(300);
    assert!(!has(&lab, "curation-popover") && !near(pixel(&mut lab, at), open));
}

#[test]
fn with_reduced_motion_everything_is_there_at_once() {
    let mut lab = window(1280, 800);
    lab.reduce_motion(true);
    know(&mut lab, false);
    walk(&mut lab, &[Step::Tap(name("player-add-button")), Step::Frames(2), Step::Point(AWAY)]);
    lab.wait(200);
    let check = shot(&mut lab);
    lab.wait(1000);
    assert!(shot(&mut lab) == check, "the sign moved");
    walk(&mut lab, &[Step::Hover(name("player-add-button")), Step::Wait(400)]);
    walk(&mut lab, &[Step::Tap(name("player-add-button")), Step::Frames(2)]);
    let [x, y, ..] = bounds(&lab, "curation-popover");
    let corner = ((x + 20.) as usize, (y + 6.) as usize);
    let open = pixel(&mut lab, corner);
    lab.wait(500);
    assert_eq!(pixel(&mut lab, corner), open);
    walk(&mut lab, &[Step::Tap(name("Cancel")), Step::Frames(2)]);
    assert!(!has(&lab, "curation-popover"));
}

/// Set `SAVE_PICTURES` to a folder to look at the messages.
#[test]
fn the_message_has_the_cover_of_the_place_and_offers_a_change() {
    let mut lab = window(1280, 800);
    let uri = know(&mut lab, false);
    click(&mut lab, "player-add-button");
    lab.event(Event::Changed(Change::Save { uris: [uri].into(), to: true }, Ok(None)));
    lab.wait(400);
    let ([x, y, w, h], change) = (bounds(&lab, "snackbar"), bounds(&lab, "Change"));
    let cover = bounds(&lab, "liked-songs-cover");
    assert!(cover[0] >= x && cover[0] < x + 30. && cover[1] > y && change[0] > x + w / 2. && change[1] < y + h);
    if let Some(folder) = std::env::var_os("SAVE_PICTURES") {
        std::fs::write(std::path::Path::new(&folder).join("message.png"), lab.png().unwrap()).unwrap();
    }
    click(&mut lab, "Change");
    lab.wait(300);
    let (sheet, sign) = (bounds(&lab, "curation-popover"), bounds(&lab, "player-add-button"));
    assert!((sheet[0] - sign[0]).abs() < 1. && sheet[1] + sheet[3] <= sign[1], "{sheet:?} {sign:?}");
}

fn picture(lab: &mut Lab) -> (Vec<u8>, usize, usize) {
    let png = lab.png().unwrap();
    let mut reader = png::Decoder::new(std::io::Cursor::new(png)).read_info().unwrap();
    let mut all = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut all).unwrap();
    (all, info.width as usize, info.buffer_size() / (info.width as usize * info.height as usize))
}

fn pixel(lab: &mut Lab, (x, y): (usize, usize)) -> [u8; 3] {
    let (all, width, bytes) = picture(lab);
    all[(y * width + x) * bytes..][..3].try_into().unwrap()
}

#[test]
fn the_check_stays_round_while_it_is_larger_under_the_pointer() {
    let setup = Setup { page: "/playlist/x".into(), width: 1440, height: 900, scale: 1.25, ..Setup::default() };
    let mut lab = Lab::new(&setup).unwrap();
    know(&mut lab, true);
    walk(&mut lab, &[Step::Hover(name("player-add-button")), Step::Wait(1000)]);
    let [x, y, w, h] = bounds(&lab, "player-add-button");
    let (cx, cy) = ((x + w / 2.) * 1.25, (y + h / 2.) * 1.25);
    let (all, width, bytes) = picture(&mut lab);
    let green = |x: i32, y: i32| {
        let at = ((cy as i32 + y) as usize * width + (cx as i32 + x) as usize) * bytes;
        all[at + 1] > 21
    };
    let count = |f: &dyn Fn(i32) -> bool| (-13..13).filter(|i| f(*i)).count();
    let rows: Vec<usize> = (-13..13).map(|y| count(&|x| green(x, y))).filter(|n| *n > 0).collect();
    let columns: Vec<usize> = (-13..13).map(|x| count(&|y| green(x, y))).filter(|n| *n > 0).collect();
    // A disk that is cut has long straight sides.
    let sides = [rows[0], rows[rows.len() - 1], columns[0], columns[columns.len() - 1]];
    assert!(sides.iter().all(|n| *n <= 10), "{rows:?} {columns:?}");
}

/// The part of the picture around the sign of the player bar.
fn shot(lab: &mut Lab) -> Vec<u8> {
    let [x, y, w, h] = bounds(lab, "player-add-button");
    let (cx, cy) = ((x + w / 2.) as usize, (y + h / 2.) as usize);
    let (all, width, bytes) = picture(lab);
    (cy - 20..cy + 20).flat_map(|y| all[(y * width + cx - 20) * bytes..][..40 * bytes].to_vec()).collect()
}

#[test]
fn the_sign_moves_for_a_click_and_not_for_an_answer() {
    let mut lab = window(1280, 800);
    let uri = know(&mut lab, false);
    let away = [Step::Hover(AWAY), Step::Wait(600)];
    walk(&mut lab, &away);
    let plus = shot(&mut lab);
    // It starts with the click and does not wait for the server.
    lab.step(&Step::Click(name("player-add-button"))).unwrap();
    lab.wait(80);
    let middle = shot(&mut lab);
    walk(&mut lab, &away);
    lab.wait(1000);
    let check = shot(&mut lab);
    assert!(plus != middle && middle != check && check != plus);
    lab.wait(500);
    assert!(shot(&mut lab) == check, "it rests");

    // Refused: it turns back, and is at rest as before.
    let change = Change::Save { uris: [uri.clone()].into(), to: true };
    lab.event(Event::Changed(change, Err(Failure::Offline)));
    let back = shot(&mut lab);
    assert!(back != check && back != plus, "it turns back on a way");
    lab.wait(1000);
    assert!(shot(&mut lab) == plus);

    // An answer from the server switches the sign at once.
    let songs = [gravify_state::store::mark(&uri)].into_iter().collect();
    lab.event(Event::Answer(Query::Placed, Ok(Answer::Placed(std::sync::Arc::new(songs)))));
    let switched = shot(&mut lab);
    lab.wait(200);
    assert!(shot(&mut lab) == switched);
}

#[test]
fn the_sheet_of_the_small_window_opens_in_it() {
    let mut lab = Lab::new(&Setup { page: "/miniplayer".into(), width: 300, height: 300, ..Setup::default() }).unwrap();
    let uri = know(&mut lab, true);
    walk(&mut lab, &[Step::Hover(Target::At(100., 60.)), Step::Wait(200), Step::Click(name("add-button"))]);
    lab.wait(250);
    assert_eq!(lab.app().dialog, Some(Dialog::Curate(uri)));
    let [x, y, w, h] = bounds(&lab, "curation-popover");
    assert!(x >= 0. && y >= 0. && x + w <= 300. && y + h <= 300., "{x} {y} {w} {h}");
    click(&mut lab, "playlist-destination#1");
    click(&mut lab, "Done");
    lab.wait(200);
    assert!(changes(&lab).len() == 1 && !has(&lab, "curation-popover"));
}
