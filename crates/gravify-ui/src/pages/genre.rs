//! Genre headers, playlist shelves and subcategory grids.
use super::{browse, discover};
use crate::theme::{self, Text, DARK};
use crate::widgets::{self, TopBar};
use crate::View;
use gravify_model::{BrowseSection, Uri};
use gravify_state::{Failure, Location, Query, Route};
use rust_glass::prelude::*;

pub fn draw(ui: &mut Ui, v: &mut View, id: &str) {
    let Some(uri) = Uri::from_api(&format!("spotify:page:{id}")) else { return };
    let stored = v.app.store.browse_pages.view(&uri);
    widgets::view(ui, v, Query::BrowsePage(uri), stored, |ui, v, page| {
        if page.sections.is_empty() {
            return widgets::failed(ui, v, &Failure::Other);
        }
        let width = ui.available_width();
        let side = discover::side(width);
        let (_, height) = widgets::header_size(width, ui.ctx.screen.height());
        let bar = TopBar { title: &page.title, color: page.color, from: height, ..Default::default() };
        widgets::scroll_page(ui, v, bar, |ui, v| {
            let area = ui.allocate(vec2(width, height));
            widgets::backdrop(ui, v, area, page.color.map_or(DARK.line, widgets::solid), None);
            let inner = area.shrink(side);
            let mut bottom = inner.max.y;
            if let Some(subtitle) = page.subtitle.as_deref().filter(|s| !s.is_empty()) {
                let sub = v.fit(ui, subtitle, Text::Small, inner.width());
                bottom -= sub.size.y;
                ui.painter().text(vec2(inner.min.x, bottom), &sub, DARK.text);
                bottom -= 8.;
            }
            let room = inner.width() - 4.;
            let steps = theme::entity_steps(false);
            let (_, mut title) = widgets::entity_title(ui, &page.title, room, bottom - inner.min.y, steps);
            if title.size.y < theme::genre_title().line_height.unwrap_or_default() {
                let middle = ui.layout_text(&page.title, &theme::genre_title());
                if middle.size.x <= room && middle.size.y <= bottom - inner.min.y {
                    title = middle;
                }
            }
            let pos = vec2(inner.min.x, bottom - title.size.y);
            ui.painter().text(pos, &title, DARK.text);
            v.mark(
                ui,
                "entityTitle",
                Rect::from_min_size(pos - Vec2::splat(2.), vec2(inner.width(), title.size.y + 4.)),
            );
            v.mark(ui, "entity-header", area);
            ui.space(48.);
            for s in &page.sections {
                shelf(ui, v, s, side);
            }
            ui.space(32.);
        });
    });
}

fn shelf(ui: &mut Ui, v: &mut View, s: &BrowseSection, side: f32) {
    if !s.items.is_empty() {
        let width = ui.available_width() - 2. * (side - 12.);
        let n = widgets::columns(width);
        let more = s.total_count.unwrap_or(s.items.len() as u64) > n as u64;
        let link = s
            .uri
            .as_ref()
            .filter(|_| more)
            .map(|u| Location::from(Route::Section(u.id().into())).with("source", "browse"));
        discover::heading(ui, v, &s.title, side, link);
        widgets::grid(ui, v, n.min(s.items.len()), |i| s.items.get(i));
        ui.space(24.);
    }
    if !s.subcategories.is_empty() {
        browse::tiles(ui, v, &s.title, &s.subcategories);
        ui.space(32.);
    }
}
