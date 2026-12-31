//! Words and signs in the light themes of gravify. What stands on a picture, on black or on a color of the service
//! must not take the dark ink of the theme.
use gravify_lab::{Lab, Setup, Step, Target};
use gravify_model::{HeaderColors, RgbColor, Uri};
use gravify_state::{Action, Canvas, Dialog, Query, RightPanel, Route, Setting};
use rust_glass::paint::{Mark, Painted};
use std::collections::BTreeSet;

const WIDE: u32 = 1440;

fn light(pixel: &[u8]) -> f32 {
    let one = |v: u8| {
        let v = f32::from(v) / 255.;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * one(pixel[0]) + 0.7152 * one(pixel[1]) + 0.0722 * one(pixel[2])
}

/// How far the pixels inside of a mark are from the most common one among them.
fn contrast(pixels: &[u8], across: usize, mark: &Mark) -> Option<f32> {
    let seen = mark.rect.intersect(mark.clip);
    let whole = seen.width() >= mark.rect.width() - 0.5 && seen.height() >= mark.rect.height() - 0.5;
    if !whole || seen.width() < 4. || seen.height() < 4. {
        return None;
    }
    let down = pixels.len() / 4 / across;
    if seen.min.x < 0. || seen.min.y < 0. || seen.max.x > across as f32 || seen.max.y > down as f32 {
        return None;
    }
    let mut levels = Vec::new();
    for y in seen.min.y as usize..seen.max.y as usize {
        for x in seen.min.x as usize..seen.max.x as usize {
            levels.push(light(&pixels[(y * across + x) * 4..]));
        }
    }
    levels.sort_by(f32::total_cmp);
    let (least, middle, most) = (levels[0], levels[levels.len() / 2], levels[levels.len() - 1]);
    Some(((most + 0.05) / (middle + 0.05)).max((middle + 0.05) / (least + 0.05)))
}

/// Words and signs that can hardly be told from their ground, each with `place`.
fn faint(lab: &mut Lab, across: u32, place: &str, out: &mut BTreeSet<String>) {
    let pixels = lab.pixels();
    let marks = lab.painted();
    for (i, mark) in marks.iter().enumerate() {
        let name = match &mark.what {
            Painted::Text(text) if text.trim().chars().count() > 2 => text.trim().to_owned(),
            // It stands for a missing portrait and is quiet in every theme.
            Painted::Icon(name) if *name != "User" => format!("icon {name}"),
            _ => continue,
        };
        // Windows and menus lie over the page, and later things over earlier ones.
        let over = |(n, m): (usize, &Mark)| {
            (m.layer > mark.layer || m.layer == mark.layer && n > i)
                && matches!(m.what, Painted::Cover)
                && m.alpha > 0.05
                && m.rect.intersect(m.clip).intersects(&mark.rect)
        };
        if mark.alpha < 0.5 || marks.iter().enumerate().any(over) {
            continue;
        }
        if contrast(&pixels, across as usize, mark).is_some_and(|ratio| ratio < 2.) {
            out.insert(format!("{place}: {name}"));
        }
    }
}

fn lab(page: &str, right: Option<RightPanel>, theme: &str, width: u32) -> Lab {
    let setup = Setup { page: page.into(), right, width, height: 900, ..Setup::default() };
    let mut lab = Lab::new(&setup).unwrap_or_else(|e| panic!("{page}: {e}"));
    lab.theme(theme).unwrap();
    lab.wait(900);
    lab
}

const PAGES: &[&str] = &[
    "/",
    "/home?facet=watch",
    "/home?facet=music",
    "/home?facet=podcasts-following-chip",
    "/search",
    "/search/rain",
    "/search/rain/tracks",
    "/search/rain/artists",
    "/album/x",
    "/playlist/own",
    "/playlist/mixed",
    "/playlist/public",
    "/collection/tracks",
    "/collection/your-episodes",
    "/collection/local-files",
    "/artist/x",
    "/artist/x/concerts",
    "/concerts",
    "/concert/x",
    "/show/demo",
    "/show/book",
    "/episode/demo",
    "/track/x",
    "/user/mira",
    "/user/other",
    "/genre/quiet",
    "/content-feed",
    "/recents",
    "/top/tracks",
    "/author/x",
    "/section/x",
    "/prerelease/x",
    "/preferences",
    "/themes",
    "/extensions",
    "/lyrics",
];

/// What is clicked on a page. `~` only gets the pointer.
const WALKS: &[(&str, &[&str])] = &[
    ("/", &["~card"]),
    ("/home?facet=preview", &["~feed-preview"]),
    ("/home?facet=watch", &["watch-card"]),
    ("/concerts", &["Select dates"]),
    ("/concerts", &["events-genres"]),
    ("/concerts", &["events-place"]),
    ("/concerts", &["event-group", "~Close#1"]),
    ("/playlist/x", &["player-add-button"]),
    ("/playlist/own", &["~entity-image", "more-button"]),
    ("/playlist/mixed", &["transition-chip:Rise"]),
    ("/user/mira", &["~user-image", "more-button", "menu-item: Edit profile", "~profile-picture"]),
    ("/extensions", &["built-in:key-tempo", "key-tempo-button", "key-tempo-semi-inc"]),
];

fn walk(theme: &str, page: &str, steps: &[&str], out: &mut BTreeSet<String>) {
    let mut l = lab(page, None, theme, WIDE);
    for step in steps {
        let name = |name: &str| Target::Name(name.into());
        let done = l.step(&match step.strip_prefix('~') {
            Some(at) => Step::Hover(name(at)),
            None => Step::Click(name(step)),
        });
        done.unwrap_or_else(|e| panic!("{page} {step}: {e}"));
        l.wait(900);
        faint(&mut l, WIDE, &format!("{theme}, {page} {step}"), out);
    }
}

#[test]
fn words_and_signs_on_pages_can_be_read() {
    let mut out = BTreeSet::new();
    for page in PAGES {
        let mut l = lab(page, None, "gravify/Fog", WIDE);
        faint(&mut l, WIDE, page, &mut out);
        // On that page the theme under the pointer comes over the window.
        let turns = if *page == "/themes" { 0 } else { 6 };
        for _ in 0..turns {
            l.step(&Step::Hover(Target::At(700., 500.))).unwrap();
            l.step(&Step::Wheel(9.)).unwrap();
            l.wait(400);
            faint(&mut l, WIDE, page, &mut out);
        }
    }
    assert!(out.is_empty(), "{out:#?}");
}

#[test]
fn words_and_signs_in_panels_and_windows_can_be_read() {
    let mut out = BTreeSet::new();
    let list = || Uri::playlist("x");
    for theme in ["gravify/Fog", "paper"] {
        for right in [RightPanel::NowPlaying, RightPanel::Queue, RightPanel::Devices, RightPanel::FriendActivity] {
            let mut l = lab("/album/x", Some(right), theme, WIDE);
            for _ in 0..4 {
                faint(&mut l, WIDE, &format!("{theme}, {right:?}"), &mut out);
                l.step(&Step::Hover(Target::At(1300., 500.))).unwrap();
                l.step(&Step::Wheel(8.)).unwrap();
                l.wait(400);
            }
        }
        for page in ["", "/empty", "/remote", "/episode", "/lyrics", "/queue"] {
            let place = format!("/miniplayer{page}");
            let mut l = lab(&place, None, theme, 400);
            l.step(&Step::Hover(Target::At(100., 60.))).unwrap();
            l.wait(400);
            faint(&mut l, 400, &format!("{theme}, {place}"), &mut out);
        }
        let mut l = lab("/playlist/own", None, theme, WIDE);
        for (dialog, over) in [
            (Dialog::About, None),
            (Dialog::Shortcuts, None),
            (Dialog::EditPlaylist(list()), Some("playlist-picture")),
            (Dialog::Artist(Uri::artist("x")), None),
            (Dialog::RateShow(Uri::show("demo")), None),
            (Dialog::Credits(Uri::track("x")), None),
            (Dialog::Share(list()), None),
            (Dialog::Embed(list()), None),
            (Dialog::Subscription, None),
        ] {
            let place = format!("{theme}, {dialog:?}");
            l.act(Action::ShowDialog(Some(dialog)));
            l.wait(600);
            if let Some(name) = over {
                l.step(&Step::Hover(Target::Name(name.into()))).unwrap();
                l.wait(300);
            }
            faint(&mut l, WIDE, &place, &mut out);
            l.act(Action::ShowDialog(None));
            l.wait(350);
        }
        for (page, steps) in WALKS {
            walk(theme, page, steps, &mut out);
        }
        let mut l = lab("/album/x", None, theme, WIDE);
        l.act(Action::Go(Route::RecentSearches.into()));
        l.wait(900);
        faint(&mut l, WIDE, &format!("{theme}, recent searches"), &mut out);
        l.cinema();
        l.wait(900);
        faint(&mut l, WIDE, &format!("{theme}, cinema"), &mut out);
    }
    assert!(out.is_empty(), "{out:#?}");
}

/// The service sends dark shades of a cover with a pale ink for them. A light theme makes the ground light.
#[test]
fn headers_with_the_shades_of_a_cover_can_be_read() {
    let mut out = BTreeSet::new();
    for theme in ["gravify/Night", "gravify/Fog", "paper"] {
        for page in
            ["/playlist/public", "/playlist/own", "/album/x", "/show/demo", "/artist/x", "/episode/demo", "/track/x"]
        {
            let mut l = lab(page, None, theme, WIDE);
            let gray = |level| RgbColor::new(level, level, level);
            let shades = HeaderColors { top: gray(0x60), bottom: gray(0x30), quiet: Some(gray(0xc8)) };
            l.seed_shades(shades);
            l.wait(900);
            faint(&mut l, WIDE, &format!("{theme}, {page}"), &mut out);
        }
    }
    assert!(out.is_empty(), "{out:#?}");
}

/// The least and the most of each color inside of what is called `name`, without its round corners.
fn range(l: &mut Lab, name: &str) -> [[u8; 3]; 2] {
    let [x, y, w, h] = l.outcome().elements.iter().find(|e| e.name == name).unwrap_or_else(|| panic!("{name}")).rect;
    let pixels = l.pixels();
    let mut out = [[255; 3], [0; 3]];
    for y in y as usize + 5..(y + h) as usize - 4 {
        for x in x as usize + 5..(x + w) as usize - 4 {
            for (n, v) in pixels[(y * WIDE as usize + x) * 4..][..3].iter().enumerate() {
                out[0][n] = out[0][n].min(*v);
                out[1][n] = out[1][n].max(*v);
            }
        }
    }
    out
}

#[test]
fn a_moving_picture_keeps_its_colors() {
    for theme in ["gravify/Night", "gravify/Fog", "paper"] {
        let mut l = lab("/home?facet=watch", None, theme, WIDE);
        l.step(&Step::Hover(Target::Name("watch-card".into()))).unwrap();
        l.wait(100);
        let song = l.requests().iter().rev().find_map(|q| match q {
            Query::Canvas(uri) => Some(uri.clone()),
            _ => None,
        });
        l.seed_canvas(song.expect("no clip"), Canvas { url: "clip".into(), ..Canvas::default() });
        l.seed_canvas_frame("clip", [250, 200, 240, 255]);
        l.wait(600);
        let most = range(&mut l, "watch-canvas")[1];
        assert!(most.iter().zip([250u8, 200, 240]).all(|(is, was)| is.abs_diff(was) < 3), "{theme}: {most:?}");
    }
}

#[test]
fn counters_and_notices_on_blue_and_red_are_white() {
    for theme in ["gravify/Night", "gravify/Fog"] {
        let mut l = lab("/preferences", None, theme, WIDE);
        l.act(Action::Set(Setting::Band(0, 2.)));
        l.act(Action::ShowDialog(Some(Dialog::SavePreset)));
        l.wait(600);
        l.step(&Step::Type("e".repeat(95))).unwrap();
        l.wait(100);
        assert!(range(&mut l, "preset-count")[1].iter().all(|v| *v > 200), "{theme}: the counter of a preset");

        let mut l = lab("/user/mira", None, theme, WIDE);
        l.act(Action::ShowDialog(Some(Dialog::EditProfile(Uri::from_api("spotify:user:mira").unwrap()))));
        l.wait(600);
        l.step(&Step::Click(Target::Name("user-edit-name-input".into()))).unwrap();
        l.step(&Step::Key("Ctrl+A".into())).unwrap();
        l.step(&Step::Type("  ".into())).unwrap();
        l.step(&Step::Key("Enter".into())).unwrap();
        l.wait(200);
        let notice = range(&mut l, "Display name is required.");
        assert!(notice[1].iter().all(|v| *v > 200), "{theme}: the notice of a form");
    }
}
