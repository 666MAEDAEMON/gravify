//! Inline labels and opt-in selection for read-only text such as transcripts.

use crate::accessibility::Role;
use crate::context::Cursor;
use crate::input::Key;
use crate::text::TextStyle;
use crate::{Color, Rect, Response, Sense, Ui, Vec2, rect, vec2};
use std::{hash::Hash, ops::Range};
use unicode_segmentation::UnicodeSegmentation;

/// One independently styled and hit-tested fragment in a line.
#[derive(Clone, Copy)]
pub struct Inline<'a> {
    /// Text without hard breaks.
    pub text: &'a str,
    /// Font, size and tracking. Wrapping is disabled for inline fragments.
    pub style: TextStyle,
    /// Text and underline color.
    pub color: Color,
    /// Links are focusable, clickable and underlined on hover or keyboard focus.
    pub link: bool,
}

/// Allocate one line with a shared baseline. Fragments are in visual order.
/// The response at each index belongs to the corresponding part.
pub fn inline_line(ui: &mut Ui, key: impl Hash, parts: &[Inline<'_>]) -> Vec<Response> {
    let id = ui.make_id(key);
    let mut width: f32 = 0.;
    let mut above: f32 = 0.;
    let mut below: f32 = 0.;
    let layouts: Vec<_> = parts
        .iter()
        .map(|part| {
            let style = TextStyle { wrap: None, max_lines: None, ..part.style };
            let layout = ui.layout_text(part.text, &style);
            above = above.max(layout.baseline());
            below = below.max(layout.size.y - layout.baseline());
            width += layout.size.x;
            layout
        })
        .collect();
    let area = ui.allocate(vec2(width, above + below));
    let mut x = area.min.x;
    let baseline = area.min.y + above;
    parts
        .iter()
        .zip(layouts)
        .enumerate()
        .map(|(index, (part, layout))| {
            let id = id.with(index);
            let at = vec2(x, baseline - layout.baseline());
            let bounds = Rect::from_min_size(at, layout.size);
            let r = ui.interact(id, bounds, if part.link { Sense::Click } else { Sense::Hover });
            let role = if part.link { Role::Link } else { Role::Label };
            if let Some(node) = ui.access(id, role, bounds) {
                node.label(part.text);
            }
            ui.painter().text(at, &layout, part.color);
            if part.link {
                ui.focusable(id);
                if r.hovered {
                    ui.ctx.cursor = Cursor::Pointer;
                }
                if r.hovered || ui.ctx.shows_focus(id) {
                    let line = rect(x, baseline + 1., layout.size.x, 1.);
                    ui.painter().fill(line, 0., part.color);
                }
            }
            x += layout.size.x;
            r
        })
        .collect()
}

#[derive(Default, Clone, Copy)]
struct Selection {
    anchor: usize,
    head: usize,
}

/// Draw selectable read-only text and return the selected UTF-8 byte range.
/// Handles drag, Shift-click, double-click, Select All and Copy. The host
/// receives the copy command, so a headless walk never touches the clipboard.
pub fn selectable_text(
    ui: &mut Ui,
    key: impl Hash,
    text: &str,
    style: TextStyle,
    color: Color,
    highlight: Color,
) -> Range<usize> {
    let layout = ui.layout_text(text, &style);
    let area = ui.allocate(layout.size);
    let id = ui.make_id(key);
    let r = ui.interact(id, area, Sense::Drag);
    if let Some(n) = ui.access(id, Role::Label, area) {
        n.label(text);
    }
    ui.focusable(id);
    if r.hovered {
        ui.ctx.cursor = Cursor::Text;
    }
    let mut s: Selection = ui.ctx.get(id);
    if !text.is_char_boundary(s.anchor) || !text.is_char_boundary(s.head) || !r.focused {
        s = Selection::default();
    }
    if r.pressed {
        ui.ctx.set_focus(Some(id));
    }
    if r.held
        && (r.pressed || r.delta != Vec2::ZERO)
        && let Some(p) = r.pointer
    {
        let at = layout.hit(p - area.min).min(text.len());
        if r.pressed && !ui.ctx.input.modifiers.shift {
            s.anchor = at;
        }
        s.head = at;
        if r.double_clicked
            && let Some((start, word)) = text.split_word_bound_indices().find(|(i, w)| *i + w.len() > at)
        {
            s = Selection { anchor: start, head: start + word.len() };
        }
    }
    let shortcut = ui.enabled && ui.ctx.has_focus(id) && ui.ctx.input.modifiers.command;
    if shortcut && ui.ctx.input.take_key(Key::Char('a')) {
        s = Selection { anchor: 0, head: text.len() };
    }
    let selected = s.anchor.min(s.head)..s.anchor.max(s.head);
    if !selected.is_empty() {
        if shortcut && ui.ctx.input.take_key(Key::Char('c')) {
            ui.ctx.copy_text(&text[selected.clone()]);
        }
        for (left, right, top, height) in layout.pieces(selected.start, selected.end) {
            ui.painter().fill(rect(area.min.x + left, area.min.y + top, right - left, height), 0., highlight);
        }
    }
    ui.ctx.set(id, s);
    ui.painter().text(area.min, &layout, color);
    selected
}

#[cfg(test)]
mod tests {
    use super::{Inline, inline_line, selectable_text};
    use crate::input::{Event, Key, Modifiers};
    use crate::prelude::*;

    #[test]
    fn inline_hits_and_selection_use_the_painted_positions() {
        let mut ctx = Context::new();
        let mut frame = |now: f64, events: &[Event]| {
            ctx.begin_frame(vec2(400., 160.), 1., now, events);
            let result = region(&mut ctx, "labels", rect(0., 0., 400., 160.), |ui| {
                let base =
                    Inline { text: "By ", style: TextStyle::new(14.), color: Color::WHITE, link: false };
                let link = Inline { text: "Artist", style: TextStyle::new(22.), link: true, ..base };
                let r = inline_line(ui, "line", &[base, link]);
                assert_eq!(r[0].rect.max.x, r[1].rect.min.x);
                let y1 = ui.layout_text(base.text, &base.style).baseline() + r[0].rect.min.y;
                let y2 = ui.layout_text(link.text, &link.style).baseline() + r[1].rect.min.y;
                assert_eq!(y1, y2);
                let start = ui.next_pos();
                let selected =
                    selectable_text(ui, "transcript", "café one", base.style, base.color, Color::BLUE);
                (r, start, selected)
            });
            ctx.end_frame();
            result
        };
        let (r, start, _) = frame(0., &[]);
        let (r, _, _) = frame(0.1, &[Event::PointerMoved(r[1].rect.center())]);
        assert!(!r[0].hovered && r[1].hovered);
        frame(0.2, &[Event::PointerDown]);
        assert!(frame(0.3, &[Event::PointerUp]).0[1].clicked);
        frame(0.8, &[Event::PointerMoved(start + vec2(0.1, 5.))]);
        frame(0.9, &[Event::PointerDown]);
        let selection = frame(1., &[Event::PointerMoved(start + vec2(300., 5.))]).2;
        assert_eq!(selection, 0.."café one".len());
        frame(1.1, &[Event::PointerUp]);
        let copy =
            [Event::Modifiers(Modifiers { command: true, ..Default::default() }), Event::Key(Key::Char('c'))];
        assert_eq!(frame(1.2, &copy).2, selection);
        assert!(
            ctx.host_commands
                .iter()
                .any(|cmd| matches!(cmd, crate::context::HostCommand::Copy(s) if s == "café one"))
        );
    }
}

#[cfg(test)]
#[test]
#[ignore = "requires a graphics adapter"]
fn inline_snapshot() {
    use crate::prelude::*;
    struct Page;
    impl App for Page {
        fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
            ctx.theme.dark = true;
            ctx.clear_color = Color::hex(0x121212);
            region(ctx, "page", rect(20., 15., 400., 195.), |ui| {
                ui.spacing = 12.;
                let title = TextStyle::new(26.).numeric_weight(800).letter_spacing(-0.025);
                let small = TextStyle::new(15.);
                let first = Inline { text: "Episode 12", color: Color::WHITE, style: title, link: false };
                let byline = Inline { text: "  by ", color: Color::hex(0xb3b3b3), style: small, link: false };
                inline_line(
                    ui,
                    "heading",
                    &[
                        first,
                        byline,
                        Inline { text: "gravify", color: Color::hex(0x1ed760), link: true, ..byline },
                    ],
                );
                let text = "A long title with a trailing ellipsis when there is no more room";
                let line = ui.layout_text(text, &small.clamp_lines(285., 1));
                let area = ui.allocate(line.size);
                ui.painter().text(area.min, &line, Color::WHITE);
                let lines = ui.layout_text(text, &small.clamp_lines(185., 2));
                let area = ui.allocate(lines.size);
                ui.painter().text(area.min, &lines, Color::hex(0xb3b3b3));
                selectable_text(
                    ui,
                    "sample",
                    "Select a passage in this transcript.",
                    small,
                    Color::WHITE,
                    Color::hex(0x315cad),
                );
            });
        }
    }
    let mut host = crate::headless::Headless::new(660, 330, 1.5).unwrap();
    if let Some(dir) = std::env::var_os("RUST_GLASS_TEST_FONTS") {
        for stem in ["SpotifyMixUI-Regular", "SpotifyMixUITitle-Extrabold"] {
            let path = std::path::PathBuf::from(&dir).join(format!("{stem}.ttf"));
            host.ctx.text.add_font(std::fs::read(path).unwrap());
        }
        host.ctx.text.set_families("Spotify Mix UI", "Spotify Mix UI Title", "", "");
    }
    use crate::input::Event;
    for events in [
        vec![],
        vec![Event::PointerMoved(vec2(24., 158.))],
        vec![Event::PointerDown],
        vec![Event::PointerMoved(vec2(132., 158.))],
        vec![Event::PointerUp],
        vec![Event::PointerMoved(vec2(207., 36.))],
    ] {
        host.step(&mut Page, 0.02, &events);
    }
    let pixels = host.pixels();
    assert_eq!(pixels.len(), 660 * 330 * 4);
    if let Some(dir) = std::env::var_os("RUST_GLASS_SNAPSHOT_DIR") {
        std::fs::write(std::path::PathBuf::from(dir).join("inline.rgba"), pixels).unwrap();
    }
}
