//! The cover, large, and the window about an artist. docs/spec/windows.md
use gravify_lab::{Lab, Setup, Step, Target};
use gravify_model::Uri;
use gravify_state::{Action, Dialog, Effect, RightPanel, Setting};

fn page(path: &str, width: u32, height: u32) -> Lab {
    Lab::new(&Setup { page: path.into(), width, height, ..Default::default() }).unwrap()
}
fn name(s: &str) -> Target {
    Target::Name(s.into())
}
fn seen(l: &Lab, s: &str) -> bool {
    l.find(&name(s)).is_ok()
}
fn bounds(l: &Lab, s: &str) -> [f32; 4] {
    l.outcome().elements.into_iter().find(|e| e.name == s).unwrap_or_else(|| panic!("no {s}")).rect
}
fn click(l: &mut Lab, s: &str) {
    l.step(&Step::Click(name(s))).unwrap_or_else(|e| panic!("{s}: {e}"))
}
fn key(l: &mut Lab, s: &str) {
    l.step(&Step::Key(s.into())).unwrap()
}
fn close(a: [f32; 4], b: [f32; 4], by: f32) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() <= by)
}

/// The cover of an album, open and at rest, with the pointer away from it.
fn cover(width: u32, height: u32) -> Lab {
    let mut l = page("/album/x", width, height);
    click(&mut l, "cover-art-image");
    l.step(&Step::Hover(Target::At(3., 300.))).unwrap();
    l.wait(1500);
    l
}

#[test]
fn a_cover_has_the_size_of_the_official_client() {
    let at = bounds(&cover(1440, 900), "cover-art-modal");
    assert!(close(at, [400., 94., 640., 640.], 1.), "{at:?}");
    let at = bounds(&cover(800, 600), "cover-art-modal");
    assert!(close(at, [196., 60., 408., 408.], 1.), "{at:?}");
}

#[test]
fn a_small_cover_stays_small() {
    let mut l = page("/album/x", 1440, 900);
    let small = gravify_model::Image::new("fake://small/120", Some(120), Some(120));
    let images = gravify_model::ImageSet::from_vec(vec![small]);
    l.act(Action::ShowDialog(Some(Dialog::Artwork(images, gravify_model::UriKind::Album))));
    l.wait(1500);
    assert_eq!(bounds(&l, "cover-art-modal")[2..], [120., 120.]);
}

#[test]
fn a_cover_grows_out_of_the_one_that_was_clicked_and_goes_back() {
    let mut l = page("/album/x", 1440, 900);
    let from = bounds(&l, "cover-art-image");
    let mut sizes = Vec::new();
    click(&mut l, "cover-art-image");
    for _ in 0..90 {
        sizes.push(bounds(&l, "cover-flight"));
        l.wait(16);
    }
    assert!(sizes[0][2] < 500., "it starts near {from:?}, not at {:?}", sizes[0]);
    assert!(sizes.windows(2).all(|w| (w[1][2] - w[0][2]).abs() < 90.), "it jumps");
    assert!(sizes.iter().all(|s| s[2] < 680.), "it overshoots");
    key(&mut l, "Escape");
    assert!(!seen(&l, "cover-art-modal"));
    let mut last = None;
    for _ in 0..90 {
        if seen(&l, "cover-flight") {
            last = Some(bounds(&l, "cover-flight"));
        }
        l.wait(16);
    }
    assert!(close(last.unwrap(), from, 12.), "it ends at {last:?}, not at {from:?}");
    assert!(!seen(&l, "cover-flight"));
}

#[test]
fn a_cover_leans_after_the_pointer_and_comes_back() {
    let mut l = cover(1440, 900);
    let flat = l.png().unwrap();
    assert!(!l.moving(), "it moves while nobody touches it");
    let [x, y, w, h] = bounds(&l, "cover-art-modal");
    l.step(&Step::Hover(Target::At(x + w * 0.9, y + h * 0.1))).unwrap();
    assert!(l.moving());
    l.wait(1500);
    assert!(l.png().unwrap() != flat);
    assert!(!l.moving(), "it never settles");
    l.step(&Step::Hover(Target::At(3., 300.))).unwrap();
    l.wait(2000);
    assert!(l.png().unwrap() == flat, "it does not come back");
}

#[test]
fn with_reduced_motion_a_cover_is_there_at_once_and_flat() {
    let mut l = page("/album/x", 1440, 900);
    l.reduce_motion(true);
    click(&mut l, "cover-art-image");
    assert!(close(bounds(&l, "cover-art-modal"), [400., 94., 640., 640.], 1.));
    l.step(&Step::Hover(Target::At(3., 300.))).unwrap();
    l.wait(1500);
    let flat = l.png().unwrap();
    l.step(&Step::Hover(Target::At(980., 140.))).unwrap();
    l.wait(500);
    assert!(l.png().unwrap() == flat);
    key(&mut l, "Escape");
    assert!(!seen(&l, "cover-flight"));
}

#[test]
fn a_cover_closes_beside_it_with_escape_and_with_the_cross_but_not_on_itself() {
    for how in ["beside", "Escape", "Close"] {
        let mut l = cover(1440, 900);
        click(&mut l, "cover-art-modal");
        assert!(l.app().dialog.is_some());
        match how {
            "beside" => l.step(&Step::Click(Target::At(100., 500.))).unwrap(),
            "Close" => click(&mut l, "Close"),
            _ => key(&mut l, how),
        }
        assert!(l.app().dialog.is_none(), "{how}");
        assert_eq!(l.outcome().page, "/album/x", "the click went through to the page");
    }
}

#[test]
fn a_cover_has_the_menu_of_its_album() {
    let mut l = cover(1440, 900);
    l.step(&Step::RightClick(name("cover-art-modal"))).unwrap();
    assert!(seen(&l, "context-menu"));
    key(&mut l, "Escape");
    assert!(!seen(&l, "context-menu") && l.app().dialog.is_some(), "Escape closes the menu first");
    key(&mut l, "Escape");
    assert!(l.app().dialog.is_none());
}

#[test]
fn covers_open_from_everywhere() {
    for (path, mark) in
        [("/album/x", "cover-art-image"), ("/playlist/public", "playlist-image"), ("/show/demo", "show-artwork")]
    {
        let mut l = page(path, 1280, 900);
        click(&mut l, mark);
        l.wait(800);
        assert!(seen(&l, "cover-art-modal"), "{path}");
    }
    let right = Some(RightPanel::NowPlaying);
    let mut l = Lab::new(&Setup { right, ..Default::default() }).unwrap();
    click(&mut l, "cover-art-slot");
    l.wait(800);
    assert!(seen(&l, "cover-art-modal"), "Now Playing");
}

/// The window about an artist, with the pointer over it.
fn about(id: &str, width: u32, height: u32) -> Lab {
    let mut l = page(&format!("/artist/{id}"), width, height);
    l.act(Action::ShowDialog(Some(Dialog::Artist(Uri::artist(id)))));
    l.wait(600);
    l.step(&Step::Hover(name("artist-about"))).unwrap();
    l
}

#[test]
fn the_window_about_an_artist_is_not_higher_than_its_contents() {
    let l = about("x", 1440, 900);
    let [x, y, w, h] = bounds(&l, "artist-about");
    assert_eq!([x, y, w, h], [336., 135., 768., 630.], "70 % of the window");
    let l = about("quiet", 1440, 900);
    let ([_, y, _, h], text) = (bounds(&l, "artist-about"), bounds(&l, "artist-bio"));
    assert!(h < 500., "{h}");
    assert!(text[1] + text[3] <= y + h - 36., "40 px of room below");
    let [x, _, w, h] = bounds(&about("x", 800, 600), "artist-about");
    assert_eq!([x, w, h], [16., 768., 420.]);
}

#[test]
fn the_pictures_of_an_artist_end_at_the_first_and_the_last() {
    let mut l = about("x", 1440, 900);
    assert!(!seen(&l, "gallery-previous"), "nothing before the first one");
    let first = bounds(&l, "gallery-picture");
    assert!((first[2] / first[3] - 16. / 9.).abs() < 0.01);
    click(&mut l, "gallery-next");
    l.wait(200);
    let turning = l.outcome().elements.iter().filter(|e| e.name == "gallery-picture").count();
    assert_eq!(turning, 2, "one pushes the other out");
    l.wait(600);
    let square = bounds(&l, "gallery-picture");
    assert_eq!(square[2], square[3], "the whole picture");
    key(&mut l, "Right");
    l.wait(700);
    assert!(!seen(&l, "gallery-next") && seen(&l, "gallery-previous"));
    key(&mut l, "Left");
    l.wait(700);
    assert!(seen(&l, "gallery-next"));
}

/// What the service says about the artist stands below the text, and Report below the links.
#[test]
fn the_window_about_an_artist_shows_its_details_and_can_report() {
    for language in ["en", "tr"] {
        let setup = Setup { page: "/artist/x".into(), width: 1440, height: 2000, ..Default::default() };
        let mut l = Lab::new(&setup).unwrap();
        l.act(Action::Set(Setting::Language(language.into())));
        l.act(Action::ShowDialog(Some(Dialog::Artist(Uri::artist("x")))));
        l.wait(800);
        let (bio, facts, more) = (bounds(&l, "artist-bio"), bounds(&l, "artist-facts"), bounds(&l, "verified-more"));
        assert!(facts[1] >= bio[1] + bio[3] + 32. && facts[0] == bio[0], "{bio:?} {facts:?}");
        assert!(
            more[0] > facts[0] && more[0] + more[2] < facts[0] + facts[2] && more[1] + more[3] < facts[1] + facts[3]
        );
        click(&mut l, "verified-more");
        click(&mut l, "artist-report");
        let opened = |what: &str| l.effects().iter().any(|e| matches!(e, Effect::OpenUrl(u) if u.contains(what)));
        assert!(opened("verified-by-spotify") && opened("spotify%3Aartist%3Ax"));
    }
    assert!(!seen(&about("quiet", 1440, 900), "artist-facts"), "nothing is known about them");
}

#[test]
fn links_of_an_artist_have_signs_and_leave_the_program() {
    let mut l = about("x", 1440, 900);
    for _ in 0..12 {
        if seen(&l, "artist-link") {
            break;
        }
        l.step(&Step::Wheel(2.)).unwrap();
        l.wait(300);
    }
    let links: Vec<_> = l.outcome().elements.into_iter().filter(|e| e.name == "artist-link").collect();
    assert_eq!(links[1].rect[1] - links[0].rect[1], 40.);
    click(&mut l, "artist-link");
    assert!(l.effects().iter().any(|e| matches!(e, Effect::OpenUrl(_))));
    assert!(l.app().dialog.is_some());
}

/// Closing switched the window off, and what is switched off is painted at 40 %.
#[test]
fn a_window_fades_out_without_a_jump() {
    let mut l = page("/", 1440, 900);
    l.act(Action::ShowDialog(Some(Dialog::Shortcuts)));
    l.wait(600);
    // The surface of the window, left of its text. The window moves up, and what is wider in another font would pass by.
    let light = |l: &mut Lab| {
        let mut reader = png::Decoder::new(std::io::Cursor::new(l.png().unwrap())).read_info().unwrap();
        let mut pixels = vec![0; reader.output_buffer_size()];
        reader.next_frame(&mut pixels).unwrap();
        i32::from(pixels[(105 * 1440 + 482) * 4])
    };
    let open = light(&mut l);
    l.act(Action::ShowDialog(None));
    let mut last = open;
    for _ in 0..24 {
        l.wait(16);
        let now = light(&mut l);
        assert!((now - last).abs() <= 12, "from {last} to {now} in one frame, {open} while it is open");
        last = now;
    }
}

#[test]
fn follow_ends_where_the_text_of_the_credits_begins_on_the_other_side() {
    let mut l = page("/", 1440, 900);
    l.act(Action::ShowDialog(Some(Dialog::Credits(Uri::track("a")))));
    l.wait(600);
    let ([x, _, w, _], follow) = (bounds(&l, "dialog"), bounds(&l, "npv-follow"));
    let room = x + w - follow[0] - follow[2];
    assert!((room - 24.).abs() < 0.6, "{room}");
}

/// Biographies name other artists. Their names were plain words.
#[test]
fn a_name_in_the_text_about_an_artist_opens_its_page() {
    let mut l = about("x", 1440, 900);
    let uri = Uri::artist("x");
    let mut artist = l.app().store.artists.view(&uri).ready().unwrap().clone();
    let link = |from, end, to: &str| gravify_model::TextLink { from, end, to: to.into() };
    artist.artist.bio = "Formed by One and Two.".into();
    artist.artist.bio_links = vec![link(10, 13, "spotify:artist:one"), link(18, 21, "spotify:internal:two")];
    l.set_artist(&uri, artist);
    l.wait(50);
    // No page of ours: the system would give it to the official client.
    click(&mut l, "text-link#1");
    assert!(l.app().dialog.is_some() && !l.effects().iter().any(|e| matches!(e, Effect::OpenUrl(_))));
    click(&mut l, "text-link");
    assert_eq!(
        (l.app().page().route.clone(), &l.app().dialog),
        (gravify_state::Route::Artist("one".into(), Default::default()), &None)
    );
}
