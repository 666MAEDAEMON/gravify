//! Diagnostics for one offline review. Keep raw pixels private.
use super::{
    compare::{fixed, Comparison, Layout, Pixels},
    render::Render,
    Metrics,
};
use std::{fs, path::Path};

fn regions(layout: &Layout, case: &str) -> Vec<[u32; 4]> {
    let names: &[&str] = match case.split('/').next() {
        Some("menus") => &["context-menu"],
        Some("dialogs") => &["dialog"],
        Some("shell") => &["global-nav-bar", "now-playing-bar", "hover-or-focus-tooltip"],
        Some("library") => &["left-sidebar", "context-menu"],
        Some("panels") => &["right-sidebar"],
        _ => &["main-view"],
    };
    layout
        .elements
        .iter()
        .filter(|e| e.name().is_some_and(|n| names.contains(&n)))
        .map(|e| {
            let r = &e.rect;
            [r.x, r.y, r.w, r.h].map(|v| v.round() as u32)
        })
        .collect()
}

// Count a pixel in overlapping menu boxes just once. Blue means excluded by the fixture.
fn local(diff: &Pixels, areas: &[[u32; 4]]) -> [u64; 2] {
    let mut total = 0;
    let mut changed = 0;
    for (index, &[x, y, w, h]) in areas.iter().enumerate() {
        for j in y..y.saturating_add(h).min(diff.heat.height()) {
            for i in x..x.saturating_add(w).min(diff.heat.width()) {
                if areas[..index].iter().any(|&[l, t, a, b]| i >= l && j >= t && i - l < a && j - t < b) {
                    continue;
                }
                let [red, _, blue] = diff.heat[(i, j)].0;
                if blue == 0 {
                    total += 1;
                    changed += u64::from(red > 0);
                }
            }
        }
    }
    [changed, total]
}
pub fn save(
    dest: &Path,
    case: &str,
    layout: &Layout,
    render: &Render,
    metrics: &Metrics,
    cmp: &Comparison,
    diff: &Pixels,
) -> Result<(), &'static str> {
    let boxes = render
        .marks
        .iter()
        .filter(|m| m.visible.is_positive() && (fixed(&m.name) || m.name == "next-item-tooltip"))
        .map(|m| {
            (
                if m.name == "next-item-tooltip" { "hover-or-focus-tooltip" } else { m.name.as_str() },
                [m.rect.min.x, m.rect.min.y, m.rect.width(), m.rect.height()],
            )
        })
        .collect::<Vec<_>>();
    let areas = regions(layout, case);
    let data = serde_json::json!({"metrics":metrics,"rows":cmp.rows,"unmatched":cmp.unmatched,
        "words":render.words,"loaded":render.loaded,"boxes":boxes,"scroll":render.scroll,
        "focus":local(diff,&areas),"areas":areas});
    render.pixels.save(dest.join("native.png")).map_err(|_| "native image")?;
    diff.heat.save(dest.join("heat.png")).map_err(|_| "heat image")?;
    fs::write(dest.join("review.json"), serde_json::to_vec(&data).unwrap()).map_err(|_| "review")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};
    #[test]
    fn overlapping_areas_and_masks_do_not_count_twice() {
        let mut heat = RgbImage::new(4, 1);
        heat[(0, 0)] = Rgb([20, 50, 88]);
        heat[(2, 0)] = Rgb([255, 10, 0]);
        let diff = Pixels { heat, compared: 3, changed: 1 };
        assert_eq!(local(&diff, &[[0, 0, 3, 1], [2, 0, 5, 1]]), [1, 3]);
    }
}
