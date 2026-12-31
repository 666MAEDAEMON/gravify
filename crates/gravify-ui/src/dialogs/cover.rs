//! A cover, large, in front of the page. It turns after the pointer like a card in the hand. docs/spec/windows.md, 1.
use super::*;
use crate::motion::{COVER_BACK, COVER_FLIGHT, COVER_LEAN, COVER_LIFT};
use crate::theme::cover::{self as look, *};
use gravify_model::ImageSet;
use rust_glass::animation::{Spring, Spring2d};
use rust_glass::context::Cursor;

/// The window itself is [`Dialog::Artwork`]. This is what only the picture needs.
#[derive(Default)]
pub(crate) struct Local {
    id: Option<Id>,
    uri: Uri,
    name: String,
    /// Where the clicked cover is, and the frame in which it was there.
    from: Option<(Rect, f32, f64)>,
    open: Spring,
    lean: Spring2d,
    lift: Spring,
    light: Spring,
}

/// Every cover that can be opened calls this in each frame, with what its click was.
#[allow(clippy::too_many_arguments)]
pub(crate) fn source(
    ui: &mut Ui,
    v: &mut View,
    r: &Response,
    images: &ImageSet,
    kind: UriKind,
    radius: f32,
    uri: &Uri,
    name: &str,
) {
    if images.is_empty() {
        return;
    }
    if r.hovered {
        ui.ctx.cursor = Cursor::Pointer;
    }
    let seen = r.rect.intersect(ui.clip);
    let from = (seen.is_positive() && seen.height() > r.rect.height() * 0.5).then_some((r.rect, radius, ui.ctx.time));
    if r.clicked {
        v.local.cover = Local {
            id: Some(r.id),
            uri: uri.clone(),
            name: name.into(),
            from,
            open: Spring::new(0.),
            lean: Spring2d::new(Vec2::ZERO),
            lift: Spring::new(0.),
            light: Spring::new(0.),
        };
        v.act(Action::ShowDialog(Some(Dialog::Artwork(images.clone(), kind))));
    } else if v.local.cover.id == Some(r.id) && from.is_some() {
        v.local.cover.from = from;
    }
}

/// The size the client would give a picture of `real` pixels in a window of `screen`.
fn official(real: Vec2, screen: Vec2) -> Vec2 {
    let shape = real.x / real.y;
    let width = real.x.min(screen.x * ROOM).min((screen.y * ROOM - GAP - BUTTON) * shape).max(1.);
    vec2(width, width / shape)
}

/// Not more pixels than the picture has, but at least the size of the cover it came from.
fn size(real: Vec2, screen: Vec2, scale: f32, from: Option<Rect>) -> Vec2 {
    let most = official(real, screen);
    let sharp = (real.x / scale).max(from.map_or(0., |f| f.width()));
    most * (sharp / most.x).min(1.)
}

/// Where the picture is while it flies: at `from` for 0 and in its place for 1. Kept apart so that the flight of the pages can
/// take over.
fn flight(from: Option<Rect>, to: Rect, part: f32) -> Rect {
    let Some(from) = from else { return to.scale_from_center(0.9 + 0.1 * part, 0.9 + 0.1 * part) };
    Rect::from_center_size(
        from.center() + (to.center() - from.center()) * part,
        from.size() + (to.size() - from.size()) * part,
    )
}

impl Local {
    /// It is back in its place.
    pub fn landed(&self) -> bool {
        self.open.value <= 0.
    }
}

/// Returns whether it asks to be closed.
pub(super) fn draw(ctx: &mut Context, v: &mut View, images: &ImageSet, kind: UriKind, open: bool, fresh: bool) -> bool {
    // It lies on the dark of the backdrop, whatever the theme is.
    let _dark = enter(Region::Media);
    let id = Id::new("cover");
    let layer = ctx.layer(id, Order::Modal);
    let screen = ctx.screen;
    let (dt, still, scale) = (ctx.dt, ctx.theme.reduce_motion, ctx.pixels_per_point);
    let mut c = std::mem::take(&mut v.local.cover);
    if still {
        c.open.set(if open { 1. } else { 0. });
    }
    let aim = if open { 1. } else { 0. };
    let mut moving = c.open.step(aim, if open { COVER_FLIGHT } else { COVER_BACK }, dt);
    let part = c.open.value;
    let shade = part.clamp(0., 1.);

    // The largest file. How large it really is may only be known once it is here.
    let best = images.sources.iter().max_by_key(|i| i.width.or(i.height).unwrap_or(0));
    let claimed = best.and_then(|i| i.width.zip(i.height)).filter(|(w, h)| *w > 0 && *h > 0);
    let whole = claimed.map_or(Vec2::splat(UNKNOWN), |(w, h)| vec2(w as f32, h as f32));
    let most = official(whole, screen.size());
    let url = best.map(|i| std::sync::Arc::clone(&i.url)).unwrap_or_default();
    let image = v.pictures.get(ctx, &url, most);
    let real = v.pictures.real_size(ctx, &url, most).map_or(whole, |(w, h)| vec2(w as f32, h as f32).min(whole));

    let mut ui = Ui::new(ctx, layer, id, screen);
    ui.inert = !open;
    if open {
        ui.ctx.clear_focus_list();
        let back = ui.interact(id.with("backdrop"), screen, Sense::Click);
        ui.arrow(&back);
    }
    ui.painter().fill(screen, 0., BACKDROP.fade(shade));
    let now = ui.ctx.time;
    let from = c.from.filter(|(_, _, seen)| *seen == now);
    if let Some((slot, radius, _)) = from.filter(|_| !still) {
        ui.painter().fill(slot, radius, SLOT.fade(shade));
    }
    let from_rect = from.map(|f| f.0);
    let size = size(real, screen.size(), scale, c.from.map(|f| f.0));
    let place = Rect::from_center_size(screen.center() - vec2(0., (GAP + BUTTON) / 2.), size);
    let flying = flight(from_rect.filter(|_| !still), place, part);
    let radius = from.map_or(*radius::PANEL, |f| f.1 + (*radius::PANEL - f.1) * shade);

    // On its way back it does not take clicks from the page.
    let grip = if open { place } else { Rect::from_min_size(place.min, Vec2::ZERO) };
    let r = ui.interact(id.with("card"), grip, Sense::Drag);
    let reach = |p: Vec2| {
        let far = (p - place.center()) * 2.;
        vec2(far.x / place.width(), far.y / place.height())
    };
    let to = r.pointer.map(reach).filter(|_| open && !still && (r.hovered || r.held));
    let most_lean = if r.held { LEAN_HELD } else { LEAN };
    let to_lean = to.map_or(Vec2::ZERO, |p| vec2(-p.y.clamp(-1., 1.), p.x.clamp(-1., 1.)) * most_lean);
    let (lift, light) = match (to.is_some(), r.held) {
        (false, _) => (0., 0.),
        (_, false) => (LIFT, look::LIGHT),
        _ => (LIFT_HELD, LIGHT_HELD),
    };
    moving |= c.lean.step_within(to_lean, COVER_LEAN, dt, LEAN_REST);
    moving |= c.lift.step_within(lift, COVER_LIFT, dt, LEAN_REST);
    moving |= c.light.step(light, COVER_LIFT, dt);
    if moving {
        ui.ctx.request_repaint();
    }
    let lean = c.lean.value() * shade;
    let card = flying.scale_from_center(1. + c.lift.value, 1. + c.lift.value);
    // Without a place to land in it fades.
    ui.opacity = if still || from.is_none() { shade } else { 1. };
    let away = vec2(-lean.y, lean.x) * SHADOW_SWAY;
    let low = card.shrink(20. * shade).translate(vec2(0., 52. * shade) + away);
    ui.painter().shadow(low, *radius::PANEL, 52., look::SHADOW.fade(shade));
    ui.painter().shadow(card.translate(vec2(0., 4.) + away * 0.3), *radius::PANEL, 20., NEAR_SHADOW.fade(shade));
    match image {
        Some(image) => {
            let all = rect(0., 0., 1., 1.);
            ui.painter().leaning(card, radius, image, all, Color::WHITE, lean, EYE, LEAN, c.light.value.max(0.));
        }
        None => widgets::picture(&mut ui, v, card, images, kind, widgets::Shape::Square(radius)),
    }
    v.mark(&ui, "cover-flight", card);

    let mut close = false;
    if open {
        v.mark(&ui, "cover-art-modal", card);
        ui.opacity = shade;
        if r.hovered || r.held {
            ui.ctx.cursor = Cursor::Grab;
        }
        if r.secondary_clicked {
            v.open_menu(&ui, crate::menus::Subject::one(&c.uri, &c.name, None));
        }
        let at = vec2(place.center().x, place.max.y + GAP + BUTTON / 2.);
        let x = widgets::icon_button(&mut ui, v, "close-dialog", at, Icon::Close, 16., false, true, t("Close"));
        v.mark(&ui, "Close", x.rect);
        if fresh {
            ui.ctx.set_focus(Some(x.id));
        }
        let beside = ui.ctx.pressable_at_pointer() != Some(Order::Toast)
            && ui.ctx.input.pressed
            && ui.ctx.input.pointer.is_some_and(|p| !place.contains(p) && !x.rect.contains(p));
        close = x.clicked || beside || ui.ctx.input.take_key(Key::Escape);
    }
    v.local.cover = c;
    close
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cover_has_the_size_of_the_client_and_never_more_pixels_than_the_file() {
        let window = vec2(1440., 900.);
        assert_eq!(official(vec2(640., 640.), window), Vec2::splat(640.));
        assert_eq!(official(vec2(2000., 2000.), window), Vec2::splat(648.));
        assert_eq!(official(vec2(640., 640.), vec2(800., 600.)), Vec2::splat(408.));
        assert_eq!(official(vec2(1280., 720.), window), vec2(1152., 648.));
        let from = Some(rect(0., 0., 232., 232.));
        assert_eq!(size(vec2(640., 640.), window, 1., from), Vec2::splat(640.));
        assert_eq!(size(vec2(640., 640.), window, 1.6, from), Vec2::splat(400.));
        assert_eq!(size(vec2(300., 300.), window, 1.5, from), Vec2::splat(232.), "not smaller than on the page");
        assert_eq!(size(vec2(64., 64.), window, 1., from), Vec2::splat(64.));
    }

    #[test]
    fn the_flight_starts_at_the_cover_and_ends_in_the_middle() {
        let (a, b) = (rect(24., 80., 232., 232.), rect(400., 100., 640., 640.));
        assert_eq!(flight(Some(a), b, 0.), a);
        assert_eq!(flight(Some(a), b, 1.), b);
        let half = flight(Some(a), b, 0.5);
        assert_eq!((half.width(), half.center()), (436., (a.center() + b.center()) * 0.5));
        assert_eq!(flight(None, b, 1.), b);
        assert!(flight(None, b, 0.).width() < b.width());
    }
}
