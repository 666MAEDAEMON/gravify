//! The window of the program in small, drawn with the colors and the style of a theme.

use super::color;
use gravify_model::RgbColor;
use gravify_state::theme::{mix, Backdrop, Colors, Ground, Panels, PlayerBar, Resolved, Sidebar, Style};
use rust_glass::prelude::*;
use rust_glass::{paint::Feather, Painter};

/// Covers have colors of their own in every theme.
const COVERS: [[u32; 2]; 6] = [
    [0xd9774f, 0x7a2f3a],
    [0x4f86c9, 0x24345f],
    [0x9a6cc4, 0x40275e],
    [0x46a383, 0x1b4a4a],
    [0xd8ad4a, 0x8a4c23],
    [0xc75c86, 0x4d2350],
];

fn cover(p: &mut Painter, area: Rect, n: usize, corner: f32) {
    let [a, b] = COVERS[n % COVERS.len()].map(|c| color(RgbColor::from_u32(c)));
    p.gradient(area, corner, a, b, vec2(1., 1.));
}

/// One color of the ground and one of the accent.
pub(super) fn dot(ui: &mut Ui, center: Vec2, colors: &Colors) {
    let area = Rect::from_center_size(center, Vec2::splat(14.));
    let stops = [(0.5, color(colors.panel.0)), (0.5, color(colors.accent.0))];
    ui.painter().linear_gradient(area, 7., vec2(0.15, 0.15), vec2(0.85, 0.85), &stops);
    ui.painter().stroke(area, 7., 1., crate::theme::DARK.icon_subdued);
}

pub(super) fn draw(ui: &mut Ui, area: Rect, style: &Style, all: &Resolved, corner: f32) {
    // Drawn as if it were 240 wide.
    let s = area.width() / 240.;
    let mut painter = ui.painter();
    let p = &mut painter;
    let mask = p.add_mask(area, corner, false, Feather::default());
    p.with_mask(mask, |p| {
        window(p, area, style, all);
        let gap = (style.gap * 0.45).min(7.) * s;
        let round = |points: f32| (points * 0.5).min(9.) * s;
        let clear = if style.backdrop == Backdrop::Plain { 0. } else { style.clear };
        let nav = 15. * s;
        let floats = style.player != PlayerBar::Full;
        let bar = if floats { 21. * s } else { 19. * s };
        let low = area.max.y - bar - if floats { 2. * gap.max(2. * s) } else { 0. };
        let edge = style.sidebar == Sidebar::Edge;
        let side_w = 46. * s;

        // The library.
        let side = if edge {
            rect(area.min.x, area.min.y, side_w + gap, if floats { area.height() } else { low - area.min.y })
        } else {
            rect(area.min.x + gap, area.min.y + nav, side_w, low - area.min.y - nav)
        };
        let ink = if style.sidebar == Sidebar::Open { &all.window } else { &all.side };
        if style.sidebar != Sidebar::Open {
            panel(p, side, if edge { 0. } else { round(style.panel_radius) }, ink, style, clear);
        }
        rows(p, side, ink, s, round(style.cover_radius));

        // The page.
        let x = side.max.x + gap;
        let right_w = 44. * s;
        let right = rect(area.max.x - gap - right_w, area.min.y + nav, right_w, low - area.min.y - nav);
        let page = rect(x, right.min.y, right.min.x - gap - x, right.height());
        panel(p, page, round(style.panel_radius), &all.page, style, clear);
        content(p, page, style, all, s, &round);
        panel(p, right, round(style.panel_radius), &all.page, style, clear);
        let inner = right.shrink(4. * s);
        cover(p, rect(inner.min.x, inner.min.y, inner.width(), inner.width()), 0, round(style.cover_radius));
        let below = inner.min.y + inner.width() + 5. * s;
        text(p, vec2(inner.min.x, below), 26. * s, 3.5 * s, all.page.text);
        text(p, vec2(inner.min.x, below + 6. * s), 18. * s, 2.5 * s, all.page.subdued);

        // The navigation bar.
        let w = &all.window;
        let middle = area.min.y + nav * 0.5;
        let search = Rect::from_center_size(vec2(area.center().x, middle), vec2(70. * s, 8. * s));
        p.fill(search, 4. * s, color(w.raised));
        text(p, vec2(search.min.x + 6. * s, middle - 1.2 * s), 24. * s, 2.4 * s, w.subdued);
        p.fill(
            Rect::from_center_size(vec2(area.max.x - 9. * s, middle), Vec2::splat(7. * s)),
            3.5 * s,
            color(w.accent),
        );

        player(p, area, style, all, s, (low, bar, gap, clear));
    });
}

fn window(p: &mut Painter, area: Rect, style: &Style, all: &Resolved) {
    let base = color(all.window.base);
    match style.backdrop {
        Backdrop::Plain => p.fill(area, 0., base),
        Backdrop::Gradient => p.gradient(area, 0., color(all.glow), base, vec2(0.6, 1.)),
        Backdrop::Playing => {
            // The light of the song on the cover below.
            let light = color(RgbColor::from_u32(COVERS[0][0]));
            let lower = rect(area.min.x, area.center().y, area.width(), area.height() / 2.);
            let part = if all.window.dark { 0.45 } else { 0.3 };
            p.fill(area, 0., base);
            p.gradient(lower, 0., base, base.lerp(light, part), vec2(0., 1.));
            p.gradient(lower, 0., base.alpha(0.), base.alpha(0.6), vec2(1., 0.));
        }
        Backdrop::Cover | Backdrop::Picture => {
            p.fill(area, 0., base);
            let [a, b] = COVERS[0].map(|c| color(RgbColor::from_u32(c)).alpha(0.6));
            p.gradient(area, 0., a, b, vec2(1., 0.8));
        }
    }
}

fn panel(p: &mut Painter, area: Rect, corner: f32, g: &Ground, style: &Style, clear: f32) {
    if style.panels == Panels::Floating {
        p.shadow(area, corner, 8., Color::BLACK.alpha(if g.dark { 0.5 } else { 0.2 }));
    }
    p.fill(area, corner, color(g.base).alpha(1. - clear));
    if style.panels == Panels::Outlined {
        p.stroke(area, corner, 1., color(g.line));
    }
}

/// A line of text, too small to be read.
fn text(p: &mut Painter, at: Vec2, width: f32, height: f32, ink: RgbColor) {
    p.fill(rect(at.x, at.y, width, height), height * 0.5, color(ink));
}

fn rows(p: &mut Painter, side: Rect, g: &Ground, s: f32, corner: f32) {
    let x = side.min.x + 5. * s;
    text(p, vec2(x, side.min.y + 6. * s), 20. * s, 3. * s, g.text);
    let mut y = side.min.y + 15. * s;
    for (n, width) in [20., 15., 22., 13., 18., 16., 21.].into_iter().enumerate() {
        if y + 9. * s > side.max.y - 2. * s {
            break;
        }
        cover(p, rect(x, y, 9. * s, 9. * s), n + 1, corner.min(4.5 * s));
        let ink = if n == 0 { g.accent } else { g.text };
        text(p, vec2(x + 12. * s, y + 1.5 * s), width * s, 2.5 * s, ink);
        text(p, vec2(x + 12. * s, y + 5.8 * s), width * 0.7 * s, 2. * s, g.subdued);
        y += 13. * s;
    }
}

fn content(p: &mut Painter, page: Rect, style: &Style, all: &Resolved, s: f32, round: &dyn Fn(f32) -> f32) {
    let g = &all.page;
    let x = page.min.x + 7. * s;
    let head = rect(page.min.x, page.min.y, page.width(), page.height() * 0.5);
    let tint = color(mix(g.base, g.accent, 0.4)).alpha(0.8 * style.tint);
    let corner = round(style.panel_radius);
    let top = Corner::Radii([corner, corner, 0., 0.]);
    p.gradient(head, top, tint, color(g.base).alpha(0.), vec2(0., 1.));
    text(p, vec2(x, page.min.y + 9. * s), 52. * s, 6. * s, g.text);
    text(p, vec2(x, page.min.y + 19. * s), 34. * s, 2.5 * s, g.subdued);
    p.fill(rect(x, page.min.y + 26. * s, 10. * s, 10. * s), 5. * s, color(g.accent));
    p.fill(rect(x + 14. * s, page.min.y + 28. * s, 18. * s, 6. * s), 3. * s, color(g.raised));

    let room = page.width() - 14. * s;
    let w = (room - 3. * 4. * s) / 4.;
    let y = page.min.y + 42. * s;
    for n in 0..4 {
        let card = rect(x + n as f32 * (w + 4. * s), y, w, w + 13. * s);
        p.fill(card, round(style.card_radius), color(g.raised));
        let inner = card.shrink(2.5 * s);
        cover(p, rect(inner.min.x, inner.min.y, inner.width(), inner.width()), n + 2, round(style.cover_radius));
        let below = inner.min.y + inner.width() + 3. * s;
        text(p, vec2(inner.min.x, below), inner.width() * 0.8, 2.4 * s, g.text);
        text(p, vec2(inner.min.x, below + 4. * s), inner.width() * 0.55, 1.8 * s, g.subdued);
    }
}

fn player(
    p: &mut Painter,
    area: Rect,
    style: &Style,
    all: &Resolved,
    s: f32,
    (low, bar, gap, clear): (f32, f32, f32, f32),
) {
    let (area, g) = if style.player == PlayerBar::Full {
        (rect(area.min.x, low, area.width(), bar), &all.window)
    } else {
        let side = gap.max(3. * s);
        let left = if style.sidebar == Sidebar::Edge { area.min.x + 46. * s + 2. * gap } else { area.min.x + side };
        let area = rect(left, low + gap.max(2. * s), area.max.x - side - left, bar);
        let corner =
            if style.player == PlayerBar::Rounded { bar * 0.5 } else { (style.panel_radius * 0.5).min(9.) * s };
        if style.player == PlayerBar::Columns {
            return columns(p, area, corner, style, all, s, clear);
        }
        panel(p, area, corner, &all.player, style, clear);
        (area, &all.player)
    };
    let y = area.center().y;
    let x = area.min.x + if style.player == PlayerBar::Rounded { 10. } else { 5. } * s;
    cover(p, rect(x, y - 6. * s, 12. * s, 12. * s), 0, (style.cover_radius * 0.5).min(6.) * s);
    text(p, vec2(x + 15. * s, y - 4. * s), 22. * s, 2.6 * s, g.text);
    text(p, vec2(x + 15. * s, y + 1.5 * s), 15. * s, 2. * s, g.subdued);
    let middle = area.center().x;
    p.fill(Rect::from_center_size(vec2(middle, y - 3. * s), Vec2::splat(7. * s)), 3.5 * s, color(g.text));
    let track = rect(middle - 32. * s, y + 4. * s, 64. * s, 2. * s);
    p.fill(track, s, color(g.faint).alpha(0.6));
    p.fill(rect(track.min.x, track.min.y, 26. * s, 2. * s), s, color(g.accent));
    text(p, vec2(area.max.x - 30. * s, y - s), 20. * s, 2. * s, g.subdued);
}

/// The player in three panels, with a line that is as thick as the song is loud.
fn columns(p: &mut Painter, area: Rect, corner: f32, style: &Style, all: &Resolved, s: f32, clear: f32) {
    let (g, gap, y) = (&all.player, (style.gap * 0.45).min(7.) * s, area.center().y);
    let (first, last) = (46. * s, 40. * s);
    let middle = rect(area.min.x + first + gap, area.min.y, area.width() - first - last - 2. * gap, area.height());
    let right = rect(area.max.x - last, area.min.y, last, area.height());
    for card in [rect(area.min.x, area.min.y, first, area.height()), middle, right] {
        panel(p, card, corner, g, style, clear);
    }
    let x = area.min.x + 4. * s;
    cover(p, rect(x, y - 6. * s, 12. * s, 12. * s), 0, (style.cover_radius * 0.5).min(6.) * s);
    text(p, vec2(x + 15. * s, y - 4. * s), 22. * s, 2.6 * s, g.text);
    text(p, vec2(x + 15. * s, y + 1.5 * s), 15. * s, 2. * s, g.subdued);
    p.fill(Rect::from_center_size(vec2(middle.min.x + 9. * s, y), Vec2::splat(8. * s)), 4. * s, color(g.text));
    let line = rect(middle.min.x + 18. * s, y, middle.width() - 24. * s, 0.);
    let part = line.width() / 24.;
    for (i, loud) in [2., 3., 3., 6., 7., 6., 3., 4., 7., 8., 8., 7., 4., 3., 5., 8., 8., 8., 7., 6., 6., 4., 3., 2.]
        .iter()
        .enumerate()
    {
        let ink = if i < 10 { color(g.text) } else { color(g.faint).alpha(0.6) };
        p.fill(rect(line.min.x + i as f32 * part, y - loud * s / 2., part, loud * s), 0., ink);
    }
    p.fill(rect(line.min.x + 10. * part, y - 5. * s, 1.6 * s, 10. * s), 0.6 * s, color(g.accent));
    text(p, vec2(right.min.x + 6. * s, y - s), last - 12. * s, 2. * s, g.subdued);
}
