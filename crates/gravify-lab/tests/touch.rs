//! The small answers: they move, but what they lead to counts from the first frame, and they are soon over.
use gravify_lab::{Lab, Setup, Step, Target};
use gravify_state::RightPanel;

fn name(s: &str) -> Target {
    Target::Name(s.into())
}

fn lab(page: &str, right: Option<RightPanel>) -> Lab {
    let mut l = Lab::new(&Setup { page: page.into(), right, ..Setup::default() }).unwrap();
    l.wait(800);
    assert!(!l.moving(), "{page} never rests");
    l
}

fn at(l: &Lab, mark: &str) -> Option<[f32; 4]> {
    l.outcome().elements.iter().find(|e| e.name == mark).map(|e| e.rect)
}

/// Frames until nothing moves.
fn rest(l: &mut Lab) -> usize {
    (0..60)
        .find(|_| !{
            l.frame(&[]);
            l.moving()
        })
        .expect("it never rests")
}

#[test]
fn a_menu_takes_a_click_while_it_unfolds() {
    let mut l = lab("/playlist/public", None);
    l.step(&Step::RightClick(name("tracklist-row"))).unwrap();
    l.frame(&[]);
    let item = "menu-item: Add to queue";
    let first = at(&l, item).expect("the menu is not there in the first frame");
    assert!(l.moving());
    l.step(&Step::Frames(20)).unwrap();
    assert_eq!(at(&l, item), Some(first), "its rows move for the pointer");
    l.step(&Step::Key("Escape".into())).unwrap();
    l.wait(300);
    l.step(&Step::RightClick(name("tracklist-row"))).unwrap();
    l.frame(&[]);
    l.step(&Step::Tap(name(item))).unwrap();
    l.frame(&[]);
    assert!(at(&l, item).is_none() && !l.effects().is_empty(), "the click was lost");
}

#[test]
fn panels_come_in_and_rest() {
    let mut l = lab("/", None);
    l.step(&Step::Tap(name("control-button-queue"))).unwrap();
    l.frame(&[]);
    let first = at(&l, "right-sidebar").expect("the panel is not there in the first frame");
    let frames = rest(&mut l);
    assert!((5..=22).contains(&frames), "{frames} frames");
    assert_eq!(at(&l, "right-sidebar"), Some(first));
}

#[test]
fn the_cover_grows_into_the_large_view_and_goes_back() {
    let mut l = lab("/", Some(RightPanel::NowPlaying));
    // Ours has a movement of its own, see `our_lyrics`.
    l.classic_lyrics();
    l.cinema();
    let page = at(&l, "flying-page").expect("nothing flies");
    let stage = at(&l, "cinema-player").unwrap();
    assert!(page[2] < 0.8 * stage[2], "{page:?} begins as large as {stage:?}");
    let cover = at(&l, "flying-cover").unwrap();
    let end = at(&l, "cinema-cover").unwrap();
    assert!(cover[2] < end[2]);
    assert!(rest(&mut l) <= 27);
    assert!(at(&l, "flying-page").is_none());
    l.step(&Step::Key("Escape".into())).unwrap();
    l.frame(&[]);
    assert!(at(&l, "cinema-player").is_none() && at(&l, "flying-page").is_some() && at(&l, "main-view").is_some());
    assert!(rest(&mut l) <= 27);
}

#[test]
fn the_song_is_shown_once_while_the_large_view_closes() {
    let mut l = lab("/", Some(RightPanel::NowPlaying));
    let bright = |l: &mut Lab, [x, y]: [f32; 2]| {
        let bytes = l.png().unwrap();
        let mut reader = png::Decoder::new(bytes.as_slice()).read_info().unwrap();
        let mut out = vec![0; reader.output_buffer_size()];
        let info = reader.next_frame(&mut out).unwrap();
        let at = y as usize * info.line_size + x as usize * info.color_type.samples();
        out[at..at + 3].iter().map(|c| u32::from(*c)).sum::<u32>()
    };
    // In ours it goes back into the bar, see `our_lyrics`.
    l.classic_lyrics();
    // The lower right of the cover in the panel, which the one that comes back reaches last.
    let [x, y, w, h] = at(&l, "cover-art-slot").unwrap();
    let place = [x + w - 14., y + h - 14.];
    let there = bright(&mut l, place);
    l.cinema();
    l.wait(600);
    l.step(&Step::Key("Escape".into())).unwrap();
    l.step(&Step::Frames(2)).unwrap();
    assert!(bright(&mut l, place) < there / 3, "its cover is there before it arrives");
    l.wait(600);
    assert_eq!(bright(&mut l, place), there);
}
