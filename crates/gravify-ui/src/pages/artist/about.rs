use super::*;
use crate::motion::{self, Curve};
use crate::theme::{ABOUT, ARTIST_SHADE};
use rust_glass::context::Cursor;

pub(super) fn card(ui: &mut Ui, v: &mut View, a: &ArtistDetails) {
    music::heading(ui, v, t("About"));
    let side = music::side(ui.available_width());
    let area = ui.allocate(vec2(ui.available_width(), 516.)).shrink2(vec2(side, 0.));
    ui.space(32.);
    if !area.intersects(&ui.clip) {
        return;
    }
    let id = ui.make_id("about");
    let r = ui.interact(id, area, Sense::Click);
    if r.hovered {
        ui.ctx.cursor = Cursor::Pointer;
    }
    let zoom = motion::transition(ui.ctx, id, if r.hovered { 1.01 } else { 1. }, motion::ABOUT_ZOOM, Curve::LINEAR);
    let place = area.scale_from_center(zoom, zoom);
    let image =
        a.gallery.iter().find(|set| set.sources.iter().any(|s| s.width.zip(s.height).is_some_and(|(w, h)| w >= h)));
    let wide = image.is_some();
    if let Some(image) = image {
        widgets::picture(ui, v, place, image, UriKind::Artist, Shape::Ground(*radius::PANEL));
        ui.painter().gradient(place, *radius::PANEL, ARTIST_SHADE.alpha(0.), ARTIST_SHADE, vec2(0., 1.));
    } else {
        ui.painter().fill(place, *radius::PANEL, *ABOUT);
        widgets::picture(
            ui,
            v,
            Rect::from_min_size(place.min + Vec2::splat(40.), Vec2::splat(204.)),
            &a.avatar,
            UriKind::Artist,
            Shape::Round,
        );
    }
    if let Some(rank) = a.rank.filter(|r| *r > 0) {
        crate::dialogs::rank_disk(ui, v, vec2(place.max.x - 120., place.min.y + 40.), rank);
    }
    let _picture = wide.then(|| crate::theme::enter(crate::theme::Region::Media));
    let bio = v.wrapped(ui, &opening(&a.bio), Text::Body, place.width() - 80., 3);
    let at = vec2(place.min.x + 40., place.max.y - 40. - bio.size.y);
    ui.painter().text(at, &bio, DARK.text);
    let listeners = count("{0} monthly listener", "{0} monthly listeners", a.monthly_listeners);
    v.write(ui, at - vec2(0., 36.), &listeners, Text::BodyBold, DARK.text);
    v.mark(ui, "about-card", area);
    if r.clicked {
        v.act(Action::ShowDialog(Some(Dialog::Artist(a.uri.clone()))));
    }
}

/// The start of a text without its paragraphs, more than the few lines of a card can show.
pub(crate) fn opening(text: &str) -> String {
    let end = text.char_indices().nth(600).map_or(text.len(), |(i, _)| i);
    text[..end].split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(super) fn dialogs(ctx: &mut Context, v: &mut View) {
    if v.local.music.badges {
        let artist = match &v.app.page().route {
            Route::Artist(id, _) => Some(Uri::artist(id)),
            _ => None,
        };
        let known = artist.as_ref().and_then(|u| v.app.store.artist_facts.view(u).ready()).filter(|f| !f.is_empty());
        if let Some(artist) = &artist {
            v.act(Action::Want(Query::ArtistFacts(artist.clone())));
        }
        // It is as high as what is in it, which is known once that was drawn.
        let high = Id::new("artist-badges-height");
        let height = known.map_or(216., |_| ctx.try_get(high).unwrap_or(400f32));
        let size = vec2((ctx.screen.width() - 32.).min(500.), height);
        v.local.music.badges = music::modal(ctx, v, "artist-badges", size, |ui, v, place| {
            let at = place.min + Vec2::splat(32.);
            v.write(ui, at, t("Artist badges"), Text::TitleSmall, DARK.text);
            if let Some(known) = known {
                let end = crate::dialogs::facts(ui, v, at + vec2(0., 64.), place.width() - 64., known, false);
                let height = end - place.min.y + 32.;
                if ui.ctx.try_get(high) != Some(height) {
                    ui.ctx.set(high, height);
                    ui.ctx.request_repaint();
                }
                return;
            }
            let line = v.wrapped(ui, t("Verified by Spotify"), Text::Body, place.width() - 64., 3);
            ui.painter().text(at + vec2(0., 64.), &line, DARK.text);
        });
    }
}
