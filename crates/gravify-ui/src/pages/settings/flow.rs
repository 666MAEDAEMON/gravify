//! Text with key caps, badges and links between the words. See "Measurements" in docs/spec/settings.md.
use super::*;
use crate::words::pieces;
use rust_glass::text::CLOSING;

pub(super) enum Bit<'a> {
    Text(&'a str),
    /// Letters that may break anywhere, as in a path.
    Path(&'a str),
    Keys([&'static str; 2]),
    Badge(&'static str),
    Link(&'static str, &'static str),
}

enum What<'a> {
    Text(String),
    Keys([&'static str; 2]),
    Badge(&'static str),
    Link(&'a str, &'static str),
}

struct Item<'a> {
    at: Vec2,
    width: f32,
    what: What<'a>,
}

/// Laid out words and what stands between them.
pub(super) struct Flow<'a> {
    items: Vec<Item<'a>>,
    pub height: f32,
}

const KEY: f32 = 28.;
/// Height of a line with key caps.
const KEY_LINE: f32 = 32.;
const KEY_GAP: f32 = 4.5;

fn key_width(ui: &mut Ui, v: &View, key: &str) -> f32 {
    (v.text(ui, key, Text::Body).size.x + 13.).max(24.)
}

/// Lines are `pitch` apart, those with key caps [`KEY_LINE`].
pub(super) fn lay<'a>(ui: &mut Ui, v: &View, bits: &[Bit<'a>], width: f32, pitch: f32) -> Flow<'a> {
    let space = v.text(ui, "a a", Text::Small).size.x - v.text(ui, "aa", Text::Small).size.x;
    let mut items: Vec<Item<'a>> = Vec::new();
    let (mut at, mut line) = (Vec2::ZERO, pitch);
    // Whether a space separates what follows from what stands before it.
    let mut spaced = false;
    // The room for a sign that closes the sentence behind the bit `n`. It never stands alone on the next line.
    let sign = |ui: &mut Ui, n: usize| match bits.get(n + 1) {
        Some(Bit::Text(text)) if text.starts_with(CLOSING) => {
            v.text(ui, pieces(text).next().unwrap_or(text).trim_end(), Text::Small).size.x
        }
        _ => 0.,
    };
    let mut place = |ui: &mut Ui, w: f32, tail: Option<f32>, what: What<'a>, tall: f32, spaced: bool| {
        let before = if spaced && at.x > 0. { space } else { 0. };
        if at.x > 0. && tail.is_some_and(|tail| at.x + before + w + tail > width + 0.5) {
            at = vec2(0., at.y + line);
            line = pitch;
        } else {
            at.x += before;
        }
        line = line.max(tall);
        let y = at.y;
        match (items.last_mut(), &what) {
            (Some(Item { at: first, what: What::Text(text), width: old }), What::Text(word)) if first.y == y => {
                if before > 0. {
                    text.push(' ');
                }
                text.push_str(word);
                *old = v.text(ui, text, Text::Small).size.x;
                at.x = first.x + *old;
            }
            _ => {
                items.push(Item { at, width: w, what });
                at.x += w;
            }
        }
    };
    for (n, bit) in bits.iter().enumerate() {
        match bit {
            Bit::Text(text) => {
                spaced |= text.starts_with(' ');
                let mut closes = !spaced && n > 0 && text.starts_with(CLOSING);
                let mut words = pieces(text).filter(|word| !word.trim().is_empty()).peekable();
                while let Some(piece) = words.next() {
                    let word = piece.trim();
                    let w = v.text(ui, word, Text::Small).size.x;
                    let last = words.peek().is_none() && !text.ends_with(' ');
                    // The room of the sign was kept free before. `None` holds it on its line.
                    let tail = if last { sign(ui, n) } else { 0. };
                    let tail = (!closes || spaced).then_some(tail);
                    place(ui, w, tail, What::Text(word.into()), pitch, spaced);
                    spaced = piece.ends_with(' ');
                    closes = false;
                }
                spaced = text.ends_with(' ');
            }
            Bit::Path(path) => {
                let whole = v.text(ui, path, Text::Small);
                let mut start = 0;
                while start < path.len() {
                    let from = whole.caret(start).0;
                    let ends = path[start..].char_indices().map(|(i, c)| start + i + c.len_utf8());
                    let fits = ends.take_while(|&end| whole.caret(end).0 - from <= width).last();
                    let end = fits.unwrap_or_else(|| start + path[start..].chars().next().map_or(1, char::len_utf8));
                    // A width no other piece fits beside, so that each piece has its own line.
                    place(ui, width, Some(0.), What::Text(path[start..end].into()), pitch, true);
                    start = end;
                }
            }
            Bit::Keys(keys) => {
                let w = 2. + key_width(ui, v, keys[0]) + KEY_GAP + key_width(ui, v, keys[1]);
                let tail = Some(sign(ui, n));
                place(ui, w, tail, What::Keys(*keys), KEY_LINE, spaced);
                spaced = false;
            }
            Bit::Badge(text) => {
                let tail = Some(sign(ui, n));
                place(ui, 16., tail, What::Badge(text), pitch, spaced);
                spaced = false;
            }
            Bit::Link(text, url) => {
                let w = v.text(ui, text, Text::Small).size.x + 18.;
                let tail = Some(sign(ui, n));
                place(ui, w, tail, What::Link(text, url), pitch, spaced);
                spaced = false;
            }
        }
    }
    Flow { items, height: at.y + line }
}

impl Flow<'_> {
    /// `opacity` dims the row of a disabled setting. `query` is what the search field marks.
    pub fn draw(self, ui: &mut Ui, v: &mut View, origin: Vec2, query: &str, opacity: f32) {
        let tall: Vec<f32> = self.items.iter().filter(|i| matches!(i.what, What::Keys(_))).map(|i| i.at.y).collect();
        let ink = DARK.subdued.alpha(opacity);
        for item in self.items {
            // Beside key caps the words stand 7 px below the top of the line.
            let at = origin + item.at + vec2(0., if tall.contains(&item.at.y) { 7. } else { 0. });
            match item.what {
                What::Text(text) => {
                    let layout = v.text(ui, &text, Text::Small);
                    highlighted(ui, &layout, at, &text, query, ink);
                }
                What::Keys(keys) => {
                    let mut x = at.x + 2.;
                    for key in keys {
                        let layout = v.text(ui, key, Text::Body);
                        let cap = rect(x, at.y - 5., key_width(ui, v, key), KEY);
                        ui.painter().stroke(cap, *radius::BASE, 1., DARK.icon_subdued);
                        ui.painter().text_centered(cap, &layout, DARK.text, 1.);
                        v.mark(ui, "key-cap", cap);
                        x = cap.max.x + KEY_GAP;
                    }
                }
                What::Badge(text) => {
                    let badge = rect(at.x, at.y + 3., 16., 16.);
                    ui.painter().fill(badge, *radius::BASE, TINTED.base);
                    let layout = v.text(ui, text, Text::MarginalBold);
                    ui.painter().text_centered(badge, &layout, DARK.text, 1.);
                    v.mark(ui, "explicit-badge", badge);
                }
                What::Link(text, url) => {
                    let layout = v.text(ui, text, Text::Small);
                    let area = rect(at.x, at.y, item.width, 20.);
                    let id = ui.make_id(("link", url));
                    ui.focusable(id);
                    if let Some(node) = ui.access(id, rust_glass::accessibility::Role::Link, area) {
                        node.label(text);
                    }
                    let r = ui.interact(id, area, Sense::Click);
                    if r.hovered {
                        ui.ctx.cursor = Cursor::Pointer;
                        ui.painter().fill(rect(at.x, at.y + 17., layout.size.x, 1.), 0., DARK.text);
                    }
                    highlighted(ui, &layout, at, text, query, DARK.text);
                    let icon = vec2(area.max.x - 8., area.center().y);
                    ui.painter().icon(icon, 12., Icon::ExternalLink, DARK.text);
                    ui.focus_ring(id, area, *radius::BASE);
                    v.mark(ui, format!("link: {text}"), area);
                    if r.clicked {
                        v.act(Action::OpenUrl(url.into()));
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_closing_sign_never_begins_a_line() {
        let sentence = |keys| {
            [
                Bit::Text("You can also zoom in or out by pressing "),
                Bit::Keys(["Ctrl", "+"]),
                Bit::Text(" or "),
                Bit::Keys(keys),
                Bit::Text("."),
            ]
        };
        let plain = [Bit::Text("Read "), Bit::Link("this page", "https://a.test"), Bit::Text(", or"), Bit::Text(".")];
        let mut moved = 0;
        crate::widgets::tests::frame(&mut Context::new(), 0., &[], |ui, v| {
            for bits in [&sentence(["Ctrl", "-"])[..], &plain] {
                for width in 90..420 {
                    let flow = lay(ui, v, bits, width as f32, 20.);
                    let mut lines: Vec<f32> = Vec::new();
                    for item in &flow.items {
                        let first = item.at.x == 0.;
                        if let What::Text(text) = &item.what {
                            assert!(!first || !text.starts_with(['.', ',']), "{width}: {text}");
                        }
                        // Lines with key caps are higher, and only those.
                        if first {
                            lines.push(item.at.y);
                        }
                    }
                    let keys = |y: f32| flow.items.iter().any(|i| i.at.y == y && matches!(i.what, What::Keys(_)));
                    let heights: Vec<f32> = lines.iter().map(|y| if keys(*y) { KEY_LINE } else { 20. }).collect();
                    assert_eq!(flow.height, heights.iter().sum::<f32>(), "{width}");
                    moved += usize::from(
                        matches!(flow.items.as_slice(), [.., Item { at, what: What::Keys(_), .. }, _] if at.x == 0.),
                    );
                }
            }
        });
        assert!(moved > 0, "no width was tried at which the last keys go down with the full stop");
    }
}
