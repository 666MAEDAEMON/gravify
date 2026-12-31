//! Links inside long texts: descriptions of podcasts and biographies.

use crate::theme::{radius, DARK};
use crate::View;
use gravify_model::{TextLink, Uri};
use gravify_state::{Action, Route};
use rust_glass::accessibility::Role;
use rust_glass::context::Cursor;
use rust_glass::prelude::*;
use rust_glass::text::TextLayout;

/// Underlines the links of a text that was drawn at `at` and opens them. What Spotify has itself opens here.
pub(crate) fn text_links(
    ui: &mut Ui,
    v: &mut View,
    key: Id,
    (text, links): (&str, &[TextLink]),
    layout: &TextLayout,
    at: Vec2,
) {
    for link in links {
        let place = |(left, right, top, height)| rect(at.x + left, at.y + top, right - left, height);
        let places: Vec<Rect> = layout.pieces(link.from, link.end).into_iter().map(place).collect();
        let Some(whole) = places.iter().copied().reduce(|a, b| a.union(b)) else { continue };
        if !whole.intersects(&ui.clip) {
            continue;
        }
        let id = key.with(("link", link.from));
        ui.focusable(id);
        if let Some(node) = ui.access(id, Role::Link, whole) {
            node.label(text.get(link.from..link.end).unwrap_or_default());
        }
        // Only its words are the link, not the ends of its lines.
        let on = places.iter().find(|place| ui.pointer_in(**place)).copied();
        let r = ui.interact(id, on.unwrap_or(places[0]), Sense::Click);
        if r.hovered {
            ui.ctx.cursor = Cursor::Pointer;
        }
        if r.clicked {
            match Uri::parse(&link.to).ok().filter(|uri| Route::of(uri).is_some()) {
                Some(uri) => v.act(Action::Open(uri)),
                // An address that only Spotify knows would start the official client.
                None if link.to.starts_with("http") => v.act(Action::OpenUrl(link.to.to_string())),
                None => {}
            }
        }
        let ink = if r.hovered { DARK.text } else { DARK.subdued };
        for place in &places {
            ui.painter().line(vec2(place.min.x, place.max.y - 2.), place.max - vec2(0., 2.), 1., ink);
            v.mark(ui, "text-link", *place);
        }
        ui.focus_ring(id, whole, *radius::BASE);
    }
}
