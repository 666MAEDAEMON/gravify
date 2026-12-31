//! Wrapped text whose letters are all in the interface font. cosmic-text shapes it word by word, which loses the
//! kerning between a comma and the space after it. A browser shapes the paragraph and then breaks it.

use super::*;

/// What a line may exceed the room by. The advances are sums of many small numbers.
const SLACK: f32 = 0.01;

impl TextEngine {
    /// Nothing for text that needs the general path.
    pub(super) fn wrapped_run(
        &mut self,
        text: &str,
        style: &TextStyle,
        face: FaceMetrics,
        height: f32,
        baseline: f32,
    ) -> Option<TextLayout> {
        let limit = style.wrap?;
        let mut all = TextLayout {
            size: vec2(0., 0.),
            font_size: style.size,
            baseline,
            glyphs: Vec::with_capacity(text.len()),
            lines: Vec::new(),
            #[cfg(feature = "marks")]
            text: text.into(),
            #[cfg(feature = "marks")]
            cut: false,
        };
        let mut from = 0;
        for paragraph in text.split('\n') {
            let base = from;
            from += paragraph.len() + 1;
            if paragraph.is_empty() {
                all.lines.push(Line::empty(all.lines.len() as f32 * height, height, base));
                continue;
            }
            let shaped = self.label_run(paragraph, style, face, height, baseline)?;
            let cells = &shaped.lines[0].cells;
            let mut glyphs = shaped.glyphs.iter().peekable();
            for (first, end) in rows(paragraph, cells, limit) {
                let row = &cells[first..end];
                let ink = row.iter().rposition(|c| paragraph[c.start..c.end] != *" ").map_or(0, |i| i + 1);
                let (left, last) = (row[0].left, end == cells.len());
                // The space a line was broken at hangs behind it and has no room of its own.
                let right = if last { row[row.len() - 1].right } else { row[..ink].last().map_or(left, |c| c.right) };
                let width = right - left;
                let shift = match style.align {
                    TextAlign::Left => 0.,
                    TextAlign::Center => (limit - width) / 2.,
                    TextAlign::Right => limit - width,
                };
                let top = all.lines.len() as f32 * height;
                let place = |x: f32| x.min(right) - left + shift;
                let stop = row[row.len() - 1].end;
                while let Some(g) = glyphs.next_if(|g| g.start < stop) {
                    all.glyphs.push(Glyph {
                        start: base + g.start,
                        pos: vec2(g.pos.x - left + shift, g.pos.y + top),
                        ..*g
                    });
                }
                let cell = |c: &Cell| Cell {
                    start: base + c.start,
                    end: base + c.end,
                    left: place(c.left),
                    right: place(c.right),
                    rtl: false,
                };
                all.size.x = all.size.x.max(width);
                all.lines.push(Line {
                    top,
                    height,
                    start: base + row[0].start,
                    end: base + stop,
                    cells: row.iter().map(cell).collect(),
                    rtl: false,
                });
            }
        }
        if style.align != TextAlign::Left {
            all.size.x = limit;
        }
        all.size.y = all.lines.len() as f32 * height;
        Some(all)
    }
}

/// Signs that never stand at the start of a line.
pub const CLOSING: [char; 14] = ['.', ',', ';', ':', '!', '?', ')', ']', '}', '%', '…', '»', '”', '’'];

/// The cells of each line, as a browser breaks them: after the last word that fits, and inside of a word only where
/// the line has nothing else.
fn rows(text: &str, cells: &[Cell], limit: f32) -> Vec<(usize, usize)> {
    let ends: Vec<usize> = unicode_linebreak::linebreaks(text).map(|(at, _)| at).collect();
    let mut rows = Vec::new();
    let mut first = 0;
    // The last place where the line can end, and how far the letters reach.
    let mut fits = None;
    let mut next_end = 0;
    let mut i = 0;
    while i < cells.len() {
        let cell = &cells[i];
        let blank = text[cell.start..cell.end] == *" ";
        if !blank && cell.right - cells[first].left > limit + SLACK && i > first {
            let end = fits.take().unwrap_or_else(|| {
                // A word that has to be broken keeps a letter in front of the sign that closes it.
                let closes = |i: usize| text[cells[i].start..].starts_with(CLOSING);
                (first + 1..=i).rev().find(|&i| !closes(i)).unwrap_or(i)
            });
            rows.push((first, end));
            first = end;
            i = end;
            next_end = ends.partition_point(|&e| e <= cells[end].start);
            continue;
        }
        i += 1;
        while ends.get(next_end).is_some_and(|&e| e <= cell.end) {
            if ends[next_end] == cell.end {
                fits = Some(i);
            }
            next_end += 1;
        }
    }
    rows.push((first, cells.len()));
    rows
}
