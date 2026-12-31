//! Show all opens just the first page of a Home section (docs/spec/home.md §7).
use super::{browse, discover};
use crate::theme::{radius, Text, DARK};
use crate::widgets::{self, TopBar};
use crate::View;
use gravify_model::{EntityCard, Uri};
use gravify_state::{Action, Failure, Query, View as Stored};
use rust_glass::prelude::*;

pub fn draw(ui: &mut Ui, v: &mut View, id: &str) {
    let id = id.strip_prefix("spotify:section:").unwrap_or(id);
    let Some(uri) = Uri::from_api(&format!("spotify:section:{id}")) else { return };
    if v.app.page().param("source") == Some("browse") {
        let stored = v.app.store.browse_pages.view(&uri);
        return widgets::view(ui, v, Query::BrowsePage(uri), stored, |ui, v, page| {
            let Some(s) = page.sections.first() else { return widgets::failed(ui, v, &Failure::Other) };
            if !s.subcategories.is_empty() {
                widgets::scroll_page(ui, v, TopBar::default(), |ui, v| {
                    ui.space(64.);
                    browse::tiles(ui, v, &s.title, &s.subcategories);
                });
            } else {
                grid(ui, v, &s.title, s.items.len(), false, |i| s.items.get(i));
            }
        });
    }
    v.act(Action::Want(Query::HomeSection(uri.clone(), 0)));
    match v.app.store.home_sections.view(&uri) {
        Stored::Waiting => skeleton(ui, v),
        Stored::Failed(why) => widgets::failed(ui, v, &why),
        Stored::Ready(s) => {
            let video = match &*s.info.section_type {
                "" | "HomeGenericSectionData" => false,
                "HomeMusicVideosSectionData" => true,
                _ => return,
            };
            grid(ui, v, &s.info.title, s.rows.len().min(20), video, |i| s.rows.get(i));
        }
    }
}

fn grid<'a>(
    ui: &mut Ui,
    v: &mut View,
    title: &str,
    count: usize,
    video: bool,
    of: impl Fn(usize) -> Option<&'a EntityCard>,
) {
    if count == 0 {
        return widgets::failed(ui, v, &Failure::Other);
    }
    let area = ui.available();
    v.mark(ui, "home-section-page", area);
    let bar = TopBar { title, from: 112., ..Default::default() };
    widgets::scroll_page(ui, v, bar, |ui, v| {
        ui.space(64.);
        let width = ui.available_width();
        let side = discover::side(width);
        let top = ui.allocate(vec2(width, 48.)).shrink2(vec2(side, 0.));
        let text = v.fit(ui, title, Text::TitleMedium, top.width());
        ui.painter().text(vec2(top.min.x, top.max.y - text.size.y), &text, DARK.text);
        v.mark(ui, "rich-title-row-shelf-header", top);
        ui.space(32.);
        if video {
            let n = (((width - 2. * side + 24.) / 264.) as usize).max(1);
            let pitch = (width - 2. * side + 24.) / n as f32;
            let h = (pitch - 24.) * 9. / 16. + 80.;
            let body = ui.allocate(vec2(width, h * count.div_ceil(n) as f32));
            for i in 0..count {
                let at = body.min + vec2(side + (i % n) as f32 * pitch, (i / n) as f32 * h);
                let cell = Rect::from_min_size(at, vec2(pitch - 24., h - 24.));
                if cell.intersects(&ui.clip) {
                    if let Some(card) = of(i) {
                        discover::media(ui, v, cell, card);
                    }
                }
            }
        } else {
            widgets::grid(ui, v, count, of);
        }
        ui.space(32.);
    });
}

fn skeleton(ui: &mut Ui, v: &mut View) {
    let area = ui.available();
    let inner = area.shrink2(vec2(discover::side(area.width()), 0.));
    widgets::skeleton(ui, Rect::from_min_size(inner.min + vec2(0., 72.), vec2(inner.width() / 2., 32.)), *radius::BASE);
    let n = widgets::columns(inner.width() + 24.);
    let step = (inner.width() + 24.) / n as f32;
    for i in 0..10 {
        let at = inner.min + vec2((i % n) as f32 * step, 156. + (i / n) as f32 * widgets::card_height(step));
        widgets::skeleton(ui, Rect::from_min_size(at, Vec2::splat(step - 24.)), *radius::CARD);
    }
    v.mark(ui, "home-section-skeleton", area);
    widgets::slow(ui, v, area);
}
