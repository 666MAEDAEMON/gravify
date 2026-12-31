//! Pixel checks with the local lab fonts. No captured content is needed at test time.

use gravify_lab::{fonts_dir, load_fonts};
use gravify_ui::rust_glass::app::{App, FrameInfo};
use gravify_ui::rust_glass::headless::Headless;
use gravify_ui::rust_glass::{vec2, Context};
use gravify_ui::theme::{self, Text, DARK, FRAME};
use gravify_ui::Icon;

struct Sample;

impl App for Sample {
    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        ctx.clear_color = *FRAME;
        let title = ctx.text.layout("Title", &Text::Small.style(false));
        ctx.background().text(vec2(0., 0.), &title, DARK.text);
        ctx.background().icon(vec2(12., 36.), 16., Icon::CheckCircle, DARK.text);
        ctx.background().icon(vec2(36., 36.), 16., Icon::PlusCircle, DARK.text);
    }
}

#[test]
fn the_track_header_baseline_matches_the_album_at_100_percent() {
    let Some(dir) = fonts_dir() else { return };
    let mut host = Headless::new(64, 48, 1.).unwrap();
    theme::use_fonts(&mut host.ctx, load_fonts(&dir));
    host.step(&mut Sample, 0., &[]);
    let rgba = host.pixels();
    let (scanlines, _) = rgba.as_chunks::<{ 64 * 4 }>();
    let mut rows = scanlines
        .iter()
        .take(20)
        .enumerate()
        .filter(|(_, row)| row.iter().step_by(4).any(|&red| red > 128))
        .map(|(y, _)| y);
    // The 20 px line starts at 339 at 800 and 1440, and at 501 at 1920.
    assert_eq!(rows.next(), Some(5));
    assert_eq!(rows.next_back(), Some(14));
}

#[test]
fn multiple_icons_share_the_atlas_without_sharing_their_pixels() {
    for scale in [1., 1.25, 1.5] {
        let mut host = Headless::new(96, 72, scale).unwrap();
        host.step(&mut Sample, 0., &[]);
        let rgba = host.pixels();
        let ink = |x: f32, y: f32| rgba[((y * scale) as usize * 96 + (x * scale) as usize) * 4];
        assert!(ink(12., 33.) > 200);
        assert!(ink(33., 33.) < 32);
        assert!(ink(36., 36.) > 200);
        host.step(&mut Sample, 0., &[]);
        assert_eq!(host.pixels(), rgba);
    }
}

#[test]
fn shelf_arrows_reveal_more_cards_and_play_does_not_navigate() {
    use gravify_lab::{Lab, Setup, Step, Target};
    let mut lab = Lab::new(&Setup { width: 900, height: 800, ..Setup::default() }).unwrap();
    let target = |s: &str| Target::Name(s.into());
    lab.step(&Step::Hover(target("card-image"))).unwrap();
    assert!(lab.find(&target("shelf-previous")).is_err());
    lab.step(&Step::Click(target("shelf-next"))).unwrap();
    lab.wait(350);
    lab.step(&Step::Click(target("shelf-previous"))).unwrap();
    lab.wait(350);
    assert!(lab.find(&target("shelf-previous")).is_err());
    lab.step(&Step::Hover(target("card-image"))).unwrap();
    lab.wait(250);
    lab.step(&Step::Hover(Target::At(10., 160.))).unwrap();
    assert!(lab.find(&target("play-button")).is_err());
    lab.step(&Step::Hover(target("card-image"))).unwrap();
    lab.wait(250);
    lab.step(&Step::Click(target("play-button"))).unwrap();
    assert_eq!(lab.outcome().page, "/");
    assert!(lab.effects().iter().any(|e| matches!(e, gravify_state::Effect::Player(_))));
}

#[test]
fn toolbar_tips_wait_flip_and_stay_closed_after_click() {
    use gravify_lab::{Lab, Setup, Step, Target};
    let mut lab = Lab::new(&Setup::default()).unwrap();
    let home = Target::Name("home-button".into());
    let tip = Target::Name("hover-or-focus-tooltip".into());
    lab.step(&Step::Hover(home.clone())).unwrap();
    assert!(lab.find(&tip).is_err());
    lab.wait(450);
    assert!(lab.find(&tip).unwrap().y > lab.find(&home).unwrap().y);
    lab.step(&Step::Click(home)).unwrap();
    lab.wait(450);
    assert!(lab.find(&tip).is_err());
}

#[test]
fn back_and_forward_show_a_tip_below_on_hover_and_keyboard_focus() {
    use gravify_lab::{Lab, Setup, Step, Target};
    use gravify_state::{Action, Route};
    let mut lab = Lab::new(&Setup::default()).unwrap();
    let name = |s: &str| Target::Name(s.into());
    let tip = name("hover-or-focus-tooltip");
    // One page back and one forward, so both buttons work.
    lab.act(Action::Go(Route::LocalFiles.into()));
    lab.act(Action::Go(Route::YourEpisodes.into()));
    lab.act(Action::Travel(-1));
    lab.wait(100);
    for button in ["top-bar-back-button", "top-bar-forward-button"] {
        lab.step(&Step::Hover(Target::At(720., 500.))).unwrap();
        lab.wait(450);
        assert!(lab.find(&tip).is_err());
        lab.step(&Step::Hover(name(button))).unwrap();
        assert!(lab.find(&tip).is_err(), "{button}: the tip waits");
        lab.wait(450);
        assert!(lab.find(&tip).unwrap().y > lab.find(&name(button)).unwrap().y, "{button}: the tip is below");
    }
    lab.step(&Step::Hover(Target::At(720., 500.))).unwrap();
    lab.wait(450);
    // The keyboard reaches both, one after the other.
    let mut reached = Vec::new();
    for _ in 0..12 {
        lab.step(&Step::Key("Tab".into())).unwrap();
        lab.wait(450);
        let Ok(at) = lab.find(&tip) else { continue };
        for button in ["top-bar-back-button", "top-bar-forward-button"] {
            if (lab.find(&name(button)).unwrap().x - at.x).abs() < 12. {
                reached.push(button);
            }
        }
    }
    assert_eq!(reached, ["top-bar-back-button", "top-bar-forward-button"]);
}

#[test]
fn a_card_menu_can_be_opened_from_the_keyboard_and_tab_returns_to_the_page() {
    use gravify_lab::{Lab, Setup, Step, Target};
    let mut lab = Lab::new(&Setup { width: 900, height: 600, ..Setup::default() }).unwrap();
    let key = |s: &str| Step::Key(s.into());
    let menu = Target::Name("context-menu".into());
    for _ in 0..40 {
        lab.step(&key("Tab")).unwrap();
        if lab.find(&Target::Name("play-button".into())).is_ok() {
            lab.step(&key("alt+j")).unwrap();
            if lab.find(&menu).is_ok() {
                break;
            }
        }
    }
    assert!(lab.find(&menu).is_ok());
    lab.step(&key("Down")).unwrap();
    lab.step(&key("Tab")).unwrap();
    assert!(lab.find(&menu).is_err());
}

#[test]
fn playlist_search_has_a_visible_hint_and_transfers_focus_to_the_list() {
    use gravify_lab::{Lab, Setup, Step, Target};
    let mut lab = Lab::new(&Setup { width: 800, height: 600, page: "/playlist/x".into(), ..Setup::default() }).unwrap();
    let key = |s: &str| Step::Key(s.into());
    let search = Target::Name("Find a playlist".into());
    let open = [Step::RightClick(Target::Name("tracklist-row-title".into())), key("Down"), key("Right")];
    for step in &open {
        lab.step(step).unwrap();
    }
    let center = lab.find(&search).unwrap();
    let png = lab.png().unwrap();
    let mut reader = png::Decoder::new(png.as_slice()).read_info().unwrap();
    let mut rgba = vec![0; reader.output_buffer_size()];
    reader.next_frame(&mut rgba).unwrap();
    // Inside the hint, away from the magnifier, caret, and outline.
    let x = center.x as usize - 75;
    let y = center.y as usize - 8;
    let ink = rgba
        .as_chunks::<{ 800 * 4 }>()
        .0
        .iter()
        .skip(y)
        .take(16)
        .flat_map(|line| line[4 * x..4 * (x + 65)].iter().step_by(4))
        .filter(|&&red| red > 125)
        .count();
    assert!(ink > 20, "low-contrast search hint");
    lab.step(&key("Down")).unwrap();
    lab.step(&key("Left")).unwrap();
    assert!(lab.find(&search).is_err());
    lab.step(&key("Right")).unwrap();
    assert!(lab.find(&search).is_ok());
    lab.step(&key("Tab")).unwrap();
    assert!(lab.find(&Target::Name("context-menu".into())).is_err());
}

#[test]
fn playback_rail_and_knob_follow_hover_and_availability() {
    use gravify_lab::{Lab, Setup, Step, Target};
    let mut lab = Lab::new(&Setup::default()).unwrap();
    let seek = Target::Name("playback-progressbar".into());
    let knob = Target::Name("progress-bar-knob".into());
    assert!(lab.find(&knob).is_err());
    lab.step(&Step::Hover(seek.clone())).unwrap();
    let mark = |lab: &Lab, name: &str| lab.outcome().elements.into_iter().find(|e| e.name == name).unwrap().rect;
    let track = mark(&lab, "progress-bar-background");
    let handle = mark(&lab, "progress-bar-knob");
    assert_eq!(track[3], 4.);
    assert_eq!(handle[2..], [12., 12.]);
    assert_eq!(handle[1] + 6., track[1] + 2.);
    lab.event(gravify_state::Event::Player(Default::default()));
    assert!(lab.find(&knob).is_err());
}

#[test]
fn narrow_player_keeps_lyrics_and_sidebar_buttons_full_width() {
    use gravify_lab::{Lab, Setup};
    let lab = Lab::new(&Setup { width: 800, height: 600, page: "/album/x".into(), ..Setup::default() }).unwrap();
    let out = lab.outcome();
    for (name, x, w) in [
        ("lyrics-button", 557., 32.),
        ("control-button-queue", 589., 32.),
        ("volume-slider", 685., 47.),
        ("pip-toggle-button", 740., 26.),
        ("fullscreen-mode-button", 766., 26.),
    ] {
        let r = out.elements.iter().find(|e| e.name == name).unwrap().rect;
        assert!((r[0] - x).abs() < 1. && (r[2] - w).abs() < 1., "{name} {r:?}");
    }
}

/// Render all 16 Encore presets at native and fractional Windows scale.
/// Compare the rasterized line to the device-snapped baseline, allowing for
/// outline hinting. The reference captures themselves are at 100 percent.
#[test]
fn all_presets_keep_their_line_boxes_and_ink_at_fractional_scale() {
    use Text::*;
    let Some(dir) = fonts_dir() else { return };
    const PRESETS: [(Text, usize); 16] = [
        (HeadlineLarge, 116),
        (HeadlineMedium, 77),
        (TitleLarge, 58),
        (TitleMedium, 39),
        (TitleSmall, 29),
        (TitleExtraSmall, 24),
        (Body, 22),
        (BodyBold, 22),
        (BodyMono, 22),
        (Small, 20),
        (SmallBold, 20),
        (SmallMono, 20),
        (Marginal, 17),
        (MarginalBold, 17),
        (Tiny, 14),
        (TinyBold, 14),
    ];
    struct Lines(Vec<f32>);
    impl App for Lines {
        fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
            ctx.clear_color = *FRAME;
            self.0.clear();
            let mut top = 0.;
            for (preset, h) in PRESETS {
                let style = preset.style(false);
                let ink = ctx.text.layout("Hgy", &style);
                assert_eq!(ink.size.y, h as f32, "{preset:?}");
                if matches!(preset, BodyMono | SmallMono) {
                    let width = |s: &str, ctx: &mut Context| ctx.text.layout(s, &style).size.x;
                    assert!((width("iiii", ctx) - width("WWWW", ctx)).abs() < 0.01);
                }
                self.0.push((top + ink.baseline()) * ctx.pixels_per_point);
                ctx.background().text(vec2(0., top), &ink, DARK.text);
                top += h as f32 + 8.;
            }
        }
    }
    for scale in [1., 1.25, 1.5] {
        let mut host = Headless::new(400, 1100, scale).unwrap();
        theme::use_fonts(&mut host.ctx, load_fonts(&dir));
        let mut lines = Lines(vec![]);
        host.step(&mut lines, 0., &[]);
        let pixels = host.pixels();
        let mut top = 0;
        for (index, (preset, height)) in PRESETS.into_iter().enumerate() {
            let start = (top as f32 * scale).round() as usize;
            let end = ((top + height) as f32 * scale).round() as usize;
            let mut rows =
                (start..end).filter(|&y| pixels[y * 1600..(y + 1) * 1600].iter().step_by(4).any(|&r| r > 128));
            let first = rows.next().unwrap();
            let last = rows.next_back().unwrap();
            let baseline = lines.0[index].round();
            // H reaches 710 font units above the baseline in every Mix
            // face. The g descender varies with the face. Compare each
            // raster to the outline, not to a second hinted raster.
            let descent = match preset {
                BodyMono | SmallMono => 0.203,
                HeadlineLarge | Body | Small | Marginal | Tiny => 0.208,
                _ => 0.211,
            };
            let px = preset.size(false) * scale;
            let cap = baseline - first as f32;
            let tail = (last + 1) as f32 - baseline;
            assert!((cap - 0.710 * px).abs() <= 1.5, "{preset:?} at {scale}: cap {cap}");
            assert!((tail - descent * px).abs() <= 1.5, "{preset:?} at {scale}: tail {tail}");
            top += height + 8;
        }
    }
}
