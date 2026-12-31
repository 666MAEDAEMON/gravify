use gravify_ui::Mark;
use image::{Rgb, RgbImage};
use serde::Deserialize;
use std::collections::HashMap;

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Layout {
    pub captured_at: String,
    pub elements: Vec<Node>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Node {
    pub tag: Option<String>,
    pub test_id: Option<String>,
    pub role: Option<String>,
    pub id: Option<String>,
    pub rect: BoxPx,
    pub text: Option<String>,
    #[serde(default)]
    pub style: Style,
    /// It was under the pointer. Only newer captures say so.
    #[serde(default)]
    pub hover: bool,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Style {
    pub bg: String,
    pub font_size: String,
    pub color: String,
}

#[derive(Default, Deserialize)]
pub struct BoxPx {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Node {
    pub fn name(&self) -> Option<&str> {
        match self.id.as_deref() {
            Some("Desktop_LeftSidebar_Id") => Some("left-sidebar"),
            Some("Desktop_PanelContainer_Id") => Some("right-sidebar"),
            Some(id @ ("main-view" | "global-nav-bar")) => Some(id),
            _ => match self.role.as_deref() {
                Some("columnheader") => Some("columnheader"),
                Some("menu") => Some("context-menu"),
                Some("dialog") => Some("dialog"),
                Some("menuitem") => Some("menu-item"),
                _ if self.test_id.as_deref() == Some("context-menu") => None,
                _ => self.test_id.as_deref(),
            },
        }
    }
}

// Only UI names known to be fixed literals can appear in the report. Some marks contain URIs.
pub fn fixed(name: &str) -> bool {
    matches!(
        name,
        "main-view"
            | "left-sidebar"
            | "right-sidebar"
            | "global-nav-bar"
            | "now-playing-bar"
            | "player-controls"
            | "general-controls"
            | "now-playing-widget-v2"
            | "cover-art-container"
            | "now-playing-widget-v2-byline"
            | "context-item-link"
            | "playback-position"
            | "playback-duration"
            | "progress-bar"
            | "progress-bar-background"
            | "topbar"
            | "entity-header"
            | "adaptiveEntityTitle"
            | "action-bar"
            | "watch-feed-entity-button"
            | "playlist-tracklist"
            | "track-list"
            | "columnheader"
            | "creator-link"
            | "action-bar-row"
            | "tracklist-row"
            | "play-button"
            | "more-button"
            | "search-input"
            | "user-widget-link"
            | "home-button"
            | "search-button"
            | "volume-bar"
            | "volume-bar-toggle-mute-button"
            | "library-page"
            | "library-filter"
            | "library-sort"
            | "library-item"
            | "queue-panel"
            | "queue-row"
            | "card-container"
            | "card-image"
            | "carousel-scroller"
            | "sort-and-view-menu"
            | "expand-button"
            | "library-search"
            | "library-grid"
            | "card-title"
            | "shelf"
            | "entityTitle"
            | "entityImage"
            | "control-button-playpause"
            | "control-button-skip-forward"
            | "control-button-skip-back"
            | "control-button-shuffle"
            | "control-button-repeat"
            | "control-button-queue"
            | "control-button-lyrics"
            | "control-button-npv"
            | "control-button-connect-picker"
            | "control-button-fullscreen"
            | "top-bar-back-button"
            | "top-bar-forward-button"
            | "whats-new-feed-button"
            | "lyrics-button"
            | "connect-device-button"
            | "pip-toggle-button"
            | "fullscreen-mode-button"
            | "cover-art-button"
            | "browse-button"
            | "friend-activity-button"
            | "shortcut-image"
            | "shortcut-background"
            | "rich-title-row-shelf-header"
            | "grid-container"
            | "entity-image"
            | "entityAuthor"
            | "show-title"
            | "episodeTitle"
            | "showTitle"
            | "context-menu"
            | "menu-item"
            | "dialog"
            | "hover-or-focus-tooltip"
            | "settings-page"
    )
}

fn rgb(css: &str) -> Option<[u8; 3]> {
    css.strip_prefix("rgb(")?
        .strip_suffix(')')?
        .split(',')
        .map(|v| v.trim().parse().ok())
        .collect::<Option<Vec<_>>>()?
        .try_into()
        .ok()
}

#[derive(serde::Serialize)]
pub struct Row {
    pub name: String,
    pub delta: [f32; 4],
    pub text: Option<bool>,
    pub font: Option<f32>,
    pub color: Option<u8>,
}

impl Row {
    pub fn distance(&self) -> f32 {
        self.delta.iter().copied().map(f32::abs).fold(0., f32::max)
    }
}

pub struct Comparison {
    pub rows: Vec<Row>,
    pub unmatched: Vec<String>,
}

pub fn elements(layout: &Layout, marks: &[Mark]) -> Comparison {
    // Pair repeated names in visual order, independent of paint/DOM order.
    let mut groups: HashMap<&str, (Vec<&Node>, Vec<&Mark>)> = HashMap::new();
    let find = |name| layout.elements.iter().find(|e| e.name() == Some(name)).map(|e| &e.rect);
    let inside =
        |area: &BoxPx, r: &BoxPx| r.x >= area.x && r.x < area.x + area.w && r.y + r.h > area.y && r.y < area.y + area.h;
    // The capture walks the shell in DOM order. A horizontally overflowing
    // shelf can have boxes behind a neighboring panel even while clipped.
    let mut section = None;
    for el in &layout.elements {
        let mut name = el.name();
        if el.id.is_some() {
            section = name;
        }
        if el.role.as_deref() == Some("row") {
            for (panel, row) in [("left-sidebar", "library-item"), ("right-sidebar", "queue-row")] {
                if section == Some(panel) && find(panel).is_some_and(|area| inside(area, &el.rect)) {
                    name = Some(row);
                }
            }
        }
        // The collapsed right panel keeps its full offscreen DOM width.
        if name == Some("right-sidebar") && find("global-nav-bar").is_some_and(|bar| el.rect.x + el.rect.w > bar.w) {
            continue;
        }
        if name == Some("card-image") && find("main-view").is_some_and(|area| !inside(area, &el.rect)) {
            continue;
        }
        if let Some(name) = name.filter(|n| fixed(n)) {
            groups.entry(name).or_default().0.push(el);
        }
    }
    for mark in marks.iter().filter(|m| m.visible.is_positive()) {
        let name = match mark.name.as_str() {
            "next-item-tooltip" => "hover-or-focus-tooltip",
            "sort-and-view-menu" if layout.elements.iter().any(|e| e.role.as_deref() == Some("menu")) => "context-menu",
            n if n.starts_with("menu-item: ") => "menu-item",
            n => n,
        };
        if fixed(name) {
            groups.entry(name).or_default().1.push(mark);
        }
    }
    let mut rows = vec![];
    let mut unmatched = vec![];
    for (name, (mut refs, mut actual)) in groups {
        // Play and overflow buttons recur in unrelated parts of the interface.
        // Do not compare them across panels when the scopes differ.
        if matches!(name, "play-button" | "more-button") {
            refs.retain(|e| find("action-bar-row").is_some_and(|area| inside(area, &e.rect)));
            actual.retain(|m| marks.iter().any(|a| a.name == "main-view" && a.rect.contains(m.rect.center())));
            if actual.len() > 1 {
                actual.clear();
            }
        }
        // Child menus may open above or to the left. Root precedes child in both traversals.
        if name != "context-menu" {
            refs.sort_by(|a, b| a.rect.y.total_cmp(&b.rect.y).then(a.rect.x.total_cmp(&b.rect.x)));
            actual.sort_by(|a, b| a.rect.min.y.total_cmp(&b.rect.min.y).then(a.rect.min.x.total_cmp(&b.rect.min.x)));
        }
        if refs.len() != actual.len() {
            unmatched.push(format!("{name} {} {}", refs.len(), actual.len()));
        }
        let pairs: Vec<_> = if matches!(name, "card-image" | "shortcut-background" | "shortcut-image") {
            refs.chunk_by(|a, b| (a.rect.y - b.rect.y).abs() < 1.)
                .zip(actual.chunk_by(|a, b| (a.rect.min.y - b.rect.min.y).abs() < 1.))
                .flat_map(|(a, b)| a.iter().copied().zip(b.iter().copied()))
                .collect()
        } else {
            refs.into_iter().zip(actual).collect()
        };
        for (n, (el, m)) in pairs.into_iter().enumerate() {
            let r = &el.rect;
            let label = m.label.as_ref();
            let mut row = Row {
                name: format!("{name}#{n}"),
                delta: [m.rect.min.x - r.x, m.rect.min.y - r.y, m.rect.width() - r.w, m.rect.height() - r.h],
                text: None,
                font: None,
                color: None,
            };
            if let Some((s, size, c)) = label {
                row.text = el.text.as_ref().map(|t| t.trim() != s.trim());
                row.font = el.style.font_size.strip_suffix("px").and_then(|v| v.parse::<f32>().ok()).map(|v| size - v);
                row.color = rgb(&el.style.color).map(|v| {
                    [c.r, c.g, c.b]
                        .into_iter()
                        .zip(v)
                        .map(|(x, y)| ((x * 255.).round() as u8).abs_diff(y))
                        .max()
                        .unwrap_or_default()
                });
            }
            rows.push(row);
        }
    }
    rows.sort_by(|a, b| b.distance().total_cmp(&a.distance()).then(a.name.cmp(&b.name)));
    unmatched.sort();
    Comparison { rows, unmatched }
}

pub struct Pixels {
    pub heat: RgbImage,
    pub compared: u64,
    pub changed: u64,
}

fn error(a: Rgb<u8>, b: Rgb<u8>) -> u8 {
    a.0.into_iter().zip(b.0).map(|(x, y)| x.abs_diff(y)).max().unwrap()
}

// Only soften partially blended pixels on a local edge. Never translate either image.
fn masked(masks: &[[u32; 4]], x: u32, y: u32) -> bool {
    masks.iter().any(|&[l, t, w, h]| x >= l && y >= t && x - l < w && y - t < h)
}

fn edge(img: &RgbImage, x: u32, y: u32, masks: &[[u32; 4]]) -> bool {
    let [r, g, b] = img[(x, y)].0;
    let lum = u16::from(r) + u16::from(g) + u16::from(b);
    let mut dark = false;
    let mut light = false;
    for j in y.saturating_sub(1)..=(y + 1).min(img.height() - 1) {
        for i in x.saturating_sub(1)..=(x + 1).min(img.width() - 1) {
            if masked(masks, i, j) {
                continue;
            }
            let value: u16 = img[(i, j)].0.into_iter().map(u16::from).sum();
            dark |= value + 36 < lum;
            light |= value > lum + 36;
        }
    }
    dark && light
}

pub fn pixels(a: &RgbImage, b: &RgbImage, masks: &[[u32; 4]]) -> Result<Pixels, &'static str> {
    if a.dimensions() != b.dimensions() {
        return Err("size mismatch");
    }
    let mut compared = 0;
    let mut changed = 0;
    let heat = RgbImage::from_fn(a.width(), a.height(), |x, y| {
        if masked(masks, x, y) {
            return Rgb([20, 50, 88]);
        }
        compared += 1;
        let d = error(a[(x, y)], b[(x, y)]);
        if d <= 8 || (d <= 40 && (edge(a, x, y, masks) || edge(b, x, y, masks))) {
            return Rgb([0; 3]);
        }
        changed += 1;
        Rgb([d.saturating_add(72), d / 2, 0])
    });
    if compared == 0 {
        return Err("empty comparison");
    }
    Ok(Pixels { heat, compared, changed })
}

// Never persist either set of strings. Count occurrences, consuming a native label only once.
#[derive(Default, serde::Serialize)]
pub struct Words {
    reference: usize,
    native: usize,
    matched: usize,
    shifted: usize,
    max_shift: f32,
}
pub fn words(page: &serde_json::Value, paint: &[rust_glass::paint::Mark], masks: &[[u32; 4]]) -> Option<Words> {
    let content = page["content"].as_array()?;
    let normal = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut labels = Vec::new();
    for mark in paint {
        let rust_glass::paint::Painted::Text(t) = &mark.what else { continue };
        let r = mark.rect.intersect(mark.clip);
        if mark.alpha <= 0. || !r.is_positive() || masked(masks, r.min.x as u32, r.min.y as u32) {
            continue;
        }
        let t = normal(t);
        if !t.is_empty() {
            labels.push((t, mark.rect.min));
        }
    }
    let mut result = Words { native: labels.len(), ..Default::default() };
    for e in content {
        let Some(t) = e["text"].as_str() else { continue };
        let t = normal(t);
        let x = e["x"].as_f64().unwrap_or_default() as f32;
        let y = e["y"].as_f64().unwrap_or_default() as f32;
        if t.is_empty() || masked(masks, x as u32, y as u32) {
            continue;
        }
        result.reference += 1;
        let best = labels
            .iter()
            .enumerate()
            .filter(|(_, (s, _))| *s == t)
            .map(|(i, (_, p))| (i, (p.x - x).abs().max((p.y - y).abs())))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((i, d)) = best {
            labels.swap_remove(i);
            result.matched += 1;
            result.shifted += usize::from(d > 4.);
            result.max_shift = result.max_shift.max(d);
        }
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gravify_ui::rust_glass::{vec2, Color, Rect};

    #[test]
    fn repeated_paint_text_is_consumed_once_and_redacted() {
        let rect = Rect::from_min_size(vec2(10., 12.), vec2(20., 10.));
        let mark = rust_glass::paint::Mark {
            what: rust_glass::paint::Painted::Text("private  text".into()),
            rect,
            clip: rect,
            alpha: 1.,
            layer: 0,
            cut: false,
        };
        let page = serde_json::json!({"content":[{"text":"private text","x":24,"y":12},{"text":"private text","x":24,"y":14}]});
        let result = words(&page, &[mark], &[]).unwrap();
        assert_eq!((result.reference, result.native, result.matched, result.shifted), (2, 1, 1, 1));
        assert!(!serde_json::to_string(&result).unwrap().contains("private"));
        assert!(words(&serde_json::Value::Null, &[], &[]).is_none());
    }

    #[test]
    fn edges_masks_and_flat_areas() {
        let a = RgbImage::from_fn(6, 1, |x, _| Rgb([[0, 120, 255, 255, 255, 255][x as usize]; 3]));
        let mut b = a.clone();
        for (x, v) in [(1, 150), (2, 249), (4, 225), (5, 0)] {
            b[(x, 0)] = Rgb([v; 3])
        }
        let p = pixels(&a, &b, &[[5, 0, 1, 1]]).unwrap();
        assert_eq!((p.compared, p.changed), (5, 1));
        assert_eq!(pixels(&a, &a, &[]).unwrap().changed, 0);
        assert!(pixels(&a, &b, &[[0, 0, 6, 1]]).is_err());
        assert!(pixels(&a, &RgbImage::new(2, 1), &[]).is_err());
    }

    #[test]
    fn clipped_shelf_behind_queue_is_not_a_queue_item() {
        let row = || Node {
            role: Some("row".into()),
            rect: BoxPx { x: 250., y: 100., w: 100., h: 64. },
            ..Default::default()
        };
        let panel = Node {
            id: Some("Desktop_PanelContainer_Id".into()),
            rect: BoxPx { x: 240., y: 64., w: 120., h: 360. },
            ..Default::default()
        };
        let cmp = elements(&Layout { elements: vec![row(), panel, row()], ..Default::default() }, &[]);
        assert!(cmp.unmatched.iter().any(|s| s == "queue-row 1 0"));
    }

    #[test]
    fn custom_next_tip_matches_the_recorded_tooltip() {
        let rect = Rect::from_min_size(vec2(100., 20.), vec2(200., 40.));
        let mark = Mark { name: "next-item-tooltip".into(), rect, visible: rect, label: None };
        let tip = Node {
            test_id: Some("hover-or-focus-tooltip".into()),
            rect: BoxPx { x: 100., y: 20., w: 200., h: 40. },
            ..Default::default()
        };
        let cmp = elements(&Layout { elements: vec![tip], ..Default::default() }, &[mark]);
        assert!(cmp.unmatched.is_empty());
        assert_eq!(cmp.rows[0].distance(), 0.);
    }

    #[test]
    fn menu_wrapper_is_not_a_second_menu_and_popup_order_survives_flips() {
        let node =
            |x, y| Node { role: Some("menu".into()), rect: BoxPx { x, y, w: 100., h: 40. }, ..Default::default() };
        let mark = |x, y| {
            let rect = Rect::from_min_size(vec2(x, y), vec2(100., 40.));
            Mark { name: "context-menu".into(), rect, visible: rect, label: None }
        };
        let wrapper = Node { test_id: Some("context-menu".into()), ..Default::default() };
        let cmp = elements(
            &Layout { elements: vec![wrapper, node(300., 100.), node(200., 99.)], ..Default::default() },
            &[mark(300., 100.), mark(200., 101.)],
        );
        assert!(cmp.unmatched.is_empty());
        assert_eq!(cmp.rows[0].name, "context-menu#1");
        assert_eq!(cmp.rows[0].delta, [0., 2., 0., 0.]);
    }

    #[test]
    fn cards_never_wrap_into_the_next_shelf() {
        let card = |x, y| Node {
            test_id: Some("card-image".into()),
            rect: BoxPx { x, y, w: 20., h: 20. },
            ..Default::default()
        };
        let mark = |x, y| {
            let rect = Rect::from_min_size(vec2(x, y), vec2(20., 20.));
            Mark { name: "card-image".into(), rect, visible: rect, label: None }
        };
        let layout = Layout { elements: vec![card(0., 10.), card(22., 10.), card(0., 50.)], ..Default::default() };
        let cmp = elements(&layout, &[mark(0., 10.), mark(0., 50.)]);
        assert_eq!(cmp.rows.len(), 2);
        assert!(cmp.rows.iter().all(|r| r.distance() == 0.));
    }

    #[test]
    fn repeated_marks_and_private_text() {
        let mark = |y| {
            let rect = Rect::from_min_size(vec2(4., y), vec2(10., 10.));
            Mark {
                name: "context-item-link".into(),
                rect,
                visible: rect,
                label: Some(("secret".into(), 14., Color::WHITE)),
            }
        };
        let node = |y| Node {
            test_id: Some("context-item-link".into()),
            text: Some("other".into()),
            style: Style { font_size: "12px".into(), color: "rgb(240, 255, 255)".into(), ..Default::default() },
            rect: BoxPx { x: 4., y, w: 10., h: 10. },
            ..Default::default()
        };
        let cmp =
            elements(&Layout { elements: vec![node(1.), node(20.)], ..Default::default() }, &[mark(24.), mark(2.)]);
        let r = &cmp.rows[0];
        assert_eq!((r.distance(), r.font, r.color, r.text), (4., Some(2.), Some(15), Some(true)));
        assert_eq!(cmp.rows[1].distance(), 1.);
        assert!(!fixed("menu-item: secret"));
    }
}
