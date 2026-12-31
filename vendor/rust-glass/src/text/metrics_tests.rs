//! Chrome headless, Windows, device scales 1, 1.25 and 1.5. A zero-height
//! inline block after each sample marks the baseline. Width and character
//! positions come from DOM Range bounding boxes. Keep font data outside Git.

use super::*;

#[test]
#[ignore = "set RUST_GLASS_TEST_FONTS to a directory of decompressed lab fonts"]
fn chrome_line_boxes_and_advances() {
    let directory = std::path::PathBuf::from(std::env::var_os("RUST_GLASS_TEST_FONTS").unwrap());
    let mut t = TextEngine::new();
    for stem in [
        "SpotifyMixUI-Regular",
        "SpotifyMixUI-Bold",
        "SpotifyMixUITitle-Bold",
        "SpotifyMixUITitle-Extrabold",
        "SpotifyMixUITitleVariable",
    ] {
        t.add_font(std::fs::read(directory.join(format!("{stem}.ttf"))).unwrap());
    }
    let body = TextStyle::new(14.).family("Spotify Mix UI");
    let line = TextStyle::new(16.).family("Spotify Mix UI").line_height(22.);
    let title = TextStyle::new(32.).family("Spotify Mix UI Title");
    let large = TextStyle::new(48.).family("Spotify Mix UI Title").line_height(56.).letter_spacing(-0.04);
    let variable = TextStyle::new(24.).family("Spotify Mix UI Title Var").line_height(32.);
    let mut worst = 0f32;
    for (i, scale) in [1., 1.25, 1.5].into_iter().enumerate() {
        t.begin_frame(scale, 0.);
        let mut check =
            |text: &str, style: TextStyle, width: f32, height: [f32; 3], baseline: [f32; 3], first: f32| {
                let layout = t.layout(text, &style);
                let errors = [
                    layout.size.x - width,
                    layout.size.y - height[i],
                    layout.baseline() - baseline[i],
                    layout.caret(1).0 - first,
                ];
                worst = errors.into_iter().map(|d| d.abs() * scale).fold(worst, f32::max);
                println!("{scale} {text} {errors:?}");
                if std::env::var_os("RUST_GLASS_TRACE_GLYPHS").is_some() {
                    println!(
                        "positions {:?}",
                        text.char_indices().map(|(i, _)| layout.caret(i).0).collect::<Vec<_>>()
                    );
                }
            };
        let song = "Midnight Echoes — Track 01";
        let line_sample = "Hello gravify 12345";
        let normal = [20., 19.2, 19.333];
        let ascent = [15., 14.4, 14.667];
        check(song, body, 173.141, normal, ascent, 12.266);
        check(song, body.numeric_weight(700), 176.391, normal, ascent, 12.672);
        check(line_sample, line, 138.313, [22.; 3], [17., 16., 16.667], 10.984);
        check(
            line_sample,
            line.numeric_weight(700).letter_spacing(0.05),
            159.016,
            [22.; 3],
            [17., 16., 16.667],
            12.031,
        );
        check(
            "Liked Songs",
            title.numeric_weight(700),
            172.719,
            [39., 38.4, 38.667],
            [31., 30.4, 30.667],
            16.891,
        );
        check("Liked Songs", large.numeric_weight(800), 242.703, [56.; 3], [45., 44.8, 44.667], 23.938);
        for (w, advance, first) in [
            (400, 180.188, 22.969),
            (500, 181.234, 23.516),
            (600, 182.906, 23.781),
            (700, 182.5, 24.063),
            (800, 187.875, 24.891),
            (900, 192.344, 25.734),
        ] {
            check(
                &format!("Weight Test {w}"),
                variable.numeric_weight(w),
                advance,
                [32.; 3],
                [24., 24.8, 24.],
                first,
            );
        }
    }
    assert!(worst <= 0.5, "maximum physical pixel error {worst}");
    let digits = t.layout("0123456789", &body.tabular());
    let widths: Vec<_> = digits.lines[0].cells.iter().map(|c| c.right - c.left).collect();
    assert!(widths.iter().all(|w| (w - widths[0]).abs() < 0.01), "{widths:?}");
}
