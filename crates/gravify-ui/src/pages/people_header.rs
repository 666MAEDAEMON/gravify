//! Shared geometry of the profile, show, episode and book headers.
use crate::words::{put, t};
use crate::{
    widgets::{self, Fill, Header, Size},
    Icon, View,
};
use gravify_model::Uri;
use gravify_state::{Action, Change};
use rust_glass::prelude::*;

pub use crate::theme::space::content as inset;

pub fn height(ui: &Ui) -> f32 {
    widgets::header_size(ui.available_width(), ui.ctx.screen.height()).1
}

/// Height of a line of the numbers under the name of a person.
pub const PROFILE_LINE: f32 = 20.;

pub struct Head {
    pub cover: Rect,
    pub title: Rect,
    pub by: Rect,
}

pub fn header(
    ui: &mut Ui,
    v: &mut View,
    h: Header,
    verified: bool,
    lines: usize,
    behind: Option<&gravify_model::ImageSet>,
) -> Head {
    let height = match h.kind {
        gravify_model::UriKind::User => PROFILE_LINE,
        _ if ui.available_width() < 600. => 22.,
        _ => 29.,
    };
    let (cover, title, by) = widgets::header_parts(ui, v, &h, height * lines as f32, verified, behind);
    Head { cover, title, by }
}

pub fn actions(ui: &mut Ui, v: &mut View, metadata: bool, book: bool, progress: bool) -> Rect {
    let width = ui.available_width();
    let side = inset(width);
    let height = if width < 768.0 { 48.0 } else { 56.0 };
    let extra = if metadata { side + if progress { 14.0 } else { 12.0 } } else { 0.0 };
    let area = ui.allocate(vec2(width, side + extra + height + if book { 8.0 } else { side }));
    let row = rect(area.min.x + side, area.min.y + side + extra, width - 2.0 * side, height);
    v.mark(ui, "action-bar", area);
    v.mark(ui, "action-bar-row", row);
    row
}

pub fn follow(ui: &mut Ui, v: &mut View, uri: &Uri, at: Vec2, following: bool) -> f32 {
    let on = v.app.store.saved.get(uri).unwrap_or(following);
    let label = if on { t("Following") } else { t("Follow") };
    let r = ui.add_enabled(v.app.online, |ui| {
        widgets::button(ui, v, "follow", at - vec2(0.0, 16.0), label, Fill::Outline, Size::Small)
    });
    if r.clicked {
        v.act(Action::Do(Change::Save { uris: [uri.clone()].into(), to: !on }));
    }
    v.mark(ui, "follow-button", r.rect);
    r.rect.max.x
}

/// Size of the icons in the row of buttons of a page, and the distance between two of them.
pub fn button_step(width: f32) -> (f32, f32) {
    let px = if width < 768.0 { 24.0 } else { 32.0 };
    (px, px + inset(width))
}

/// The dots behind the last button of a page, which ends at `after`.
pub fn page_more(ui: &mut Ui, v: &mut View, after: Vec2, name: &str) -> bool {
    let (px, step) = button_step(ui.available_width());
    more_sized(ui, v, after + vec2(step - px / 2.0, 0.0), name, px)
}

pub fn more(ui: &mut Ui, v: &mut View, at: Vec2, name: &str) -> bool {
    more_sized(ui, v, at, name, 24.0)
}

pub fn more_sized(ui: &mut Ui, v: &mut View, at: Vec2, name: &str, px: f32) -> bool {
    let r = widgets::icon_button(ui, v, "more", at, Icon::More, px, false, true, &put("More options for {0}", name));
    v.mark(ui, "more-button", r.rect);
    r.clicked || r.secondary_clicked
}
