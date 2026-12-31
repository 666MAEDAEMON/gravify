//! Browse All and the category grids on genre pages. See docs/spec/search.md §3.
use super::discover;
use crate::motion::{fade, Curve, IMAGE_MS};
use crate::theme::{radius, Text, DARK, TILE_SHADOW};
use crate::widgets::{self, TopBar};
use crate::words::t;
use crate::View;
use gravify_model::BrowseCategory;
use gravify_state::{Action, Query, Route};
use rust_glass::context::Cursor;
use rust_glass::prelude::*;
use std::sync::Arc;

pub fn draw(ui: &mut Ui, v: &mut View) {
    widgets::view(ui, v, Query::Browse, v.app.store.browse.view(&()), |ui, v, items| {
        widgets::scroll_page(ui, v, TopBar::default(), |ui, v| {
            ui.space(48.);
            let bounds = ui.available().shrink2(vec2(((ui.available_width() - 1200.) / 2.).max(0.), 0.));
            let (_, size) = ui.in_rect_sized("browse all", bounds, |ui| tiles(ui, v, t("Browse all"), items));
            ui.space(size.y);
            ui.space(32.);
        });
    });
}

fn columns(grid: f32) -> usize {
    ((grid / 256.) as usize).clamp(2, 4)
}

pub(super) fn tiles(ui: &mut Ui, v: &mut View, title: &str, items: &[BrowseCategory]) {
    let width = ui.available_width();
    let side = discover::side(width);
    if !title.is_empty() {
        discover::heading(ui, v, title, side, None);
    }
    let grid = width - 2. * (side - 12.);
    let n = columns(grid);
    let pitch = grid / n as f32;
    let h = (pitch - 24.) * 9. / 16. + 24.;
    let area = ui.allocate(vec2(width, h * items.len().div_ceil(n) as f32)).shrink2(vec2(side - 12., 0.));
    let style = if width - 2. * side <= 520. { Text::BodyBold } else { Text::TitleSmall };
    let first = ((ui.clip.min.y - area.min.y) / h) as usize * n;
    let last = (((ui.clip.max.y - area.min.y) / h) as usize + 1) * n;
    let ahead_last = (((ui.clip.max.y + ui.clip.height() - area.min.y) / h) as usize + 1) * n;
    for item in items.iter().take(ahead_last).skip(last) {
        let side = (pitch - 24.) * 0.45;
        v.pictures.ahead(ui.ctx, &item.images, Vec2::splat(side.max(1.)));
    }
    v.mark(ui, "grid-container", area);
    let key = ui.next_id();
    for (i, item) in items.iter().enumerate().take(last).skip(first) {
        let tile = rect(area.min.x + (i % n) as f32 * pitch, area.min.y + (i / n) as f32 * h, pitch, h).shrink(12.);
        if !tile.intersects(&ui.clip) {
            continue;
        }
        let id = key.with(i);
        ui.focusable(id);
        let r = ui.interact(id, tile, Sense::Click);
        if r.hovered {
            ui.ctx.cursor = Cursor::Pointer;
        }
        let color = item.color.map_or(DARK.highlight, widgets::solid);
        ui.painter().fill(tile, *radius::PANEL, color);
        let old = ui.mask;
        ui.mask = ui.painter().add_mask(tile, *radius::PANEL, false, Default::default());
        // The color of a tile is that of the service, in every theme.
        let media = crate::theme::enter(crate::theme::Region::Media);
        cover(ui, v, tile, item, id);
        let label = v.wrapped(ui, &item.title, style, (tile.width() * 0.7 - 16.).max(1.), 3);
        ui.painter().text(tile.min + Vec2::splat(16.), &label, DARK.text);
        drop(media);
        ui.mask = old;
        ui.focus_ring(id, tile, *radius::PANEL);
        ui.ctx.access_label(id, &*item.title);
        v.mark(ui, "browse-category", tile);
        let route = match item.uri.as_str() {
            "spotify:concerts" => Some(Route::Concerts),
            address if address.starts_with("spotify:page:") => Some(Route::Genre(item.uri.id().into())),
            _ => Route::of(&item.uri),
        };
        v.local.flight.tile(ui, route.clone(), tile, color);
        if r.clicked {
            if let Some(route) = route {
                v.act(Action::Go(route.into()));
            }
        }
    }
}

fn cover(ui: &mut Ui, v: &mut View, tile: Rect, item: &BrowseCategory, id: Id) {
    let side = tile.width() * 0.45;
    let angle = 25_f32.to_radians();
    let (sin, cos) = angle.sin_cos();
    // Translation is in the cover's local coordinate system.
    let shift = vec2(0.18 * cos + 0.02 * sin, 0.18 * sin - 0.02 * cos) * side;
    let center = tile.max - Vec2::splat(side / 2.) + shift;
    let art = Rect::from_center_size(center, Vec2::splat(side));
    let Some(url) = item.images.pick((side * ui.ctx.pixels_per_point).ceil() as u32).map(Arc::from) else { return };
    let image = v.pictures.get(ui.ctx, &url, art.size());
    let opacity = fade(ui.ctx, id.with("cover"), image.is_some(), IMAGE_MS, Curve::EASE_OUT);
    if let Some(image) = image {
        ui.painter().turned(angle, |p| {
            p.shadow(art.translate(vec2(0., 2.)), *radius::BASE, 4., *TILE_SHADOW);
            p.image(art, *radius::BASE, image, rect(0., 0., 1., 1.), Color::WHITE.alpha(opacity));
        });
    }
    let bounds = Rect::from_center_size(center, Vec2::splat(side * (sin + cos)));
    v.mark(ui, "browse-artwork", bounds);
    if image.is_none() {
        v.mark(ui, "picture-missing", bounds);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn widths_with_both_sidebar_arrangements() {
        for (panel, tile) in [(416., 180.), (568., 256.), (956., 288.), (1048., 232.), (1200., 270.), (1436., 329.)] {
            let grid = panel - 2. * discover::side(panel) + 24.;
            assert!((grid / columns(grid) as f32 - 24. - tile).abs() <= 1.);
        }
    }
}
