//! Feedback inside pages, panels and dialogs.
use super::grave::{blink, WHOLE};
use super::{button, columns, Fill, Grave, Mood, Size};
use crate::{
    motion,
    theme::{feedback::*, radius, space, Text, COUNTER, DARK, ELEVATED, GREEN, NOTICE_ERROR, TINTED},
    words::t,
    Icon, View,
};
use gravify_state::{Action, Failure, Query, Route};
use rust_glass::{prelude::*, text::TextAlign, widgets::scroll::scroll_metrics};

/// Paints a line that is longer than `area`. It fades out over 6 px past the edges that cut it off.
pub(crate) fn run_out(ui: &mut Ui, area: Rect, left: bool, paint: impl FnOnce(&mut Ui)) {
    let over = rect(area.min.x - 6., area.min.y, area.width() + 12., area.height());
    let feather = rust_glass::paint::Feather { left: if left { 6. } else { 0. }, right: 6., ..Default::default() };
    let (clip, mask) = (ui.clip, ui.mask);
    ui.clip = clip.intersect(over);
    ui.mask = ui.painter().add_mask(over, 0., false, feather);
    paint(ui);
    (ui.clip, ui.mask) = (clip, mask);
}

/// The body of a panel. Its header casts a shadow on what was scrolled below it.
pub fn panel_body(ui: &mut Ui, id: &'static str, body: impl FnOnce(&mut Ui)) {
    let area = ui.available();
    ScrollArea::new().id(id).show(ui, body);
    let shown = (scroll_metrics(ui, id).position.y / 32.).min(1.);
    if shown > 0. {
        let shadow = crate::theme::shade(0.5 * shown);
        ui.painter().gradient(
            rect(area.min.x, area.min.y, area.width(), 14.),
            0.,
            shadow,
            shadow.alpha(0.),
            vec2(0., 1.),
        );
    }
}

/// The sweep moves by two placeholder widths per cycle, clipped to the corners.
pub fn skeleton(ui: &mut Ui, area: Rect, radius: f32) {
    if !area.is_positive() || !area.intersects(&ui.clip) {
        return;
    }
    let corner = Corner::Circular(radius);
    ui.painter().fill(area, corner, TINTED.base);
    if ui.ctx.theme.reduce_motion {
        return;
    }
    ui.ctx.request_repaint();
    let phase = (ui.ctx.time / motion::SHIMMER).fract() as f32;
    let mid = area.center().x + (2. * phase - 1.) * area.width();
    let half = area.width() * 0.5;
    let mut painter = ui.painter();
    let mask = painter.add_mask(area, corner, false, Default::default());
    painter.with_mask(mask, |p| {
        let clear = TINTED.base.fade(0.);
        for (x, from, to) in [(mid - half, clear, TINTED.base), (mid, TINTED.base, clear)] {
            p.gradient(rect(x, area.min.y, half, area.height()), 0., from, to, vec2(1., 0.));
        }
    });
}

pub(super) fn waiting(ui: &mut Ui, v: &mut View, query: &Query) {
    let area = ui.available().intersect(ui.clip);
    if !area.is_positive() {
        return;
    }
    let gap = space::content(area.width());
    let inner = area.shrink(gap);
    match query {
        Query::Home(_) | Query::HomeSection(..) => {
            let section = matches!(query, Query::HomeSection(..));
            let mut y = inner.min.y;
            let cols = columns(inner.width() + 24.);
            let step = (inner.width() + 24.) / cols as f32;
            let cover = (step - 24.).max(1.);
            if !section {
                v.mark(ui, "home-page-skeleton", area);
                let n = if area.width() < 800. { 2 } else { 4 };
                let pitch = (inner.width() + 8.) / n as f32;
                for i in 0..n * 2 {
                    skeleton(
                        ui,
                        rect(inner.min.x + (i % n) as f32 * pitch, y + (i / n) as f32 * 56., pitch - 8., 48.),
                        *radius::BASE,
                    );
                }
                y += 136.;
            }
            for row in 0..if section { 10_usize.div_ceil(cols) } else { 6 } {
                if y > area.max.y {
                    break;
                }
                if !section || row == 0 {
                    skeleton(ui, rect(inner.min.x, y, inner.width().min(220.), 24.), 4.);
                    y += 44.;
                }
                for i in 0..if section { cols.min(10 - row * cols) } else { cols.min(6) } {
                    let x = inner.min.x + i as f32 * step;
                    skeleton(ui, rect(x, y, cover, cover), *radius::CARD);
                    skeleton(ui, rect(x, y + cover + 8., cover * 0.84, 16.), 4.);
                    skeleton(ui, rect(x, y + cover + 32., cover * 0.6, 12.), 4.);
                }
                y += cover + if section { 104. } else { 86. };
            }
        }
        Query::Album(..) | Query::Playlist(..) | Query::LikedSongs(_) | Query::Artist(_) => {
            let count = if matches!(query, Query::Artist(_)) { 5 } else { (inner.height() / 56.).ceil() as usize };
            for i in 0..count {
                let y = inner.min.y + i as f32 * 56.;
                skeleton(ui, rect(inner.min.x, y + 8., 40., 40.), 4.);
                skeleton(ui, rect(inner.min.x + 56., y + 20., (inner.width() * 0.4).min(160.), 16.), 4.);
                skeleton(ui, rect(inner.max.x - 32., y + 20., 32., 16.), 4.);
                if inner.width() > 400. {
                    skeleton(ui, rect(inner.min.x + inner.width() * 0.64, y + 20., 64., 16.), 4.);
                }
            }
        }
        _ => return loading(ui, v),
    }
    v.mark(ui, "loading", area);
    slow(ui, v, area);
}

/// Says that the server takes its time, at the bottom of a place that has been waiting for a while.
pub(crate) fn slow(ui: &mut Ui, v: &mut View, area: Rect) {
    if area.width() < 200. || area.height() < 160. {
        return;
    }
    let id = ui.make_id(("slow", &v.app.page().route));
    let (since, seen) = ui.ctx.get::<(f64, u64)>(id);
    // Something else was here in between.
    let since = if seen + 1 < ui.ctx.frame { ui.ctx.time } else { since };
    let frame = ui.ctx.frame;
    ui.ctx.set(id, (since, frame));
    let left = since + motion::SLOW - ui.ctx.time;
    if left > 0. {
        ui.ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
        return;
    }
    let style = Text::Small.style(v.narrow).wrap(area.width() - 64.).align(TextAlign::Center);
    let words = ui.layout_text(t("Spotify is slow to answer. This fills in as soon as it does."), &style);
    let size = words.size + vec2(32., 16.);
    let center = vec2(area.center().x, area.max.y - 24. - size.y / 2.);
    let place = Rect::from_center_size(center, size);
    ui.painter().fill(place, *radius::CARD, ELEVATED.base);
    ui.painter().text_centered(place, &words, DARK.text, 1.);
    v.mark(ui, "slow", place);
}

pub fn loading(ui: &mut Ui, v: &mut View) {
    let area = ui.available().intersect(ui.clip);
    if !area.is_positive() {
        return;
    }
    // On a page the block is as high as the window without 96 px and begins 56 px above what comes before it. The eyes
    // stand in its middle, which is the middle of the window while nothing comes before.
    let mut center = area.center();
    if area.height() > 300. {
        center.y = (area.min.y - 56.).max(48.) + (ui.ctx.screen.height() - 96.) / 2.;
    }
    eyes(ui, center);
    v.mark(ui, "loading", area);
    v.mark(ui, "loadingIcon", Rect::from_center_size(center, vec2(56., 24.)));
    slow(ui, v, area);
}

/// What is wrong with a form, or what will happen to it. It stands between the title and the fields.
pub(crate) fn form_notice(ui: &mut Ui, v: &mut View, area: Rect, notice: &'static str, error: bool) {
    // White on red and blue in every theme.
    let _ground = crate::theme::enter(crate::theme::Region::Media);
    ui.painter().fill(area, *radius::BASE, if error { NOTICE_ERROR } else { COUNTER });
    ui.painter().icon(vec2(area.min.x + 16., area.center().y), 16., Icon::Info, DARK.text);
    let text = v.fit(ui, t(notice), Text::Marginal, area.width() - 40.);
    ui.painter().text(vec2(area.min.x + 32., area.center().y - text.size.y / 2.), &text, DARK.text);
    v.mark(ui, notice, area);
}

/// The two eyes of Grave, which close in turn. They start to blink at once, so that nobody takes them for the bars of
/// pause, and they are not shown for the first moment.
pub(crate) fn eyes(ui: &mut Ui, center: Vec2) {
    eyes_after(ui, "loading-eyes", center, motion::LOADING_WAIT)
}

/// Over a row, at once: somebody has clicked and sees nothing else of it.
pub(super) fn busy(ui: &mut Ui, v: &mut View, row: Rect) {
    let area = Rect::from_center_size(row.intersect(ui.clip).center(), vec2(72., 40.));
    ui.painter().fill(area, 20., ELEVATED.base);
    eyes_after(ui, "busy-eyes", area.center(), 0.);
    v.mark(ui, "selection-loading", area);
}

fn eyes_after(ui: &mut Ui, name: &str, center: Vec2, wait: f64) {
    use motion::LOADING_MS;
    let id = ui.make_id(name);
    let (now, frame) = (ui.ctx.time, ui.ctx.frame);
    // The time it began, unless it was gone in between.
    let kept = ui.ctx.try_get::<(f64, u64)>(id).filter(|(_, last)| last + 1 >= frame);
    let since = kept.map_or(now, |(since, _)| since);
    ui.ctx.set(id, (since, frame));
    let time = now - since - wait;
    if time < 0. {
        return ui.ctx.request_repaint_after(std::time::Duration::from_secs_f64(-time));
    }
    let moves = !ui.ctx.theme.reduce_motion && ui.ctx.input.focused;
    let (step, rest) = if moves { blink(time) } else { (0, Some(f64::INFINITY)) };
    let shown = if moves && wait > 0. { (time as f32 * 1000. / LOADING_MS).min(1.) } else { 1. };
    for (side, step) in [(-1., -step), (1., step)] {
        let at = center + vec2(EYES_APART / 2. * side, 0.5 * side);
        ui.painter().icon(at, EYE, Grave::Eye(step.max(0) as usize), DARK.text.fade(shown));
    }
    match rest {
        Some(rest) if shown < 1. && rest.is_finite() => ui.ctx.request_repaint(),
        Some(rest) if rest.is_finite() => ui.ctx.request_repaint_after(std::time::Duration::from_secs_f64(rest)),
        Some(_) => {}
        None => ui.ctx.request_repaint(),
    }
}

/// Grave as large as there is room for him: in a panel he is small, because a page may show him too.
pub(crate) fn grave(ui: &mut Ui, v: &mut View, center: Vec2, size: f32, mood: Mood) {
    let color = if mood == Mood::Lost { DARK.icon_subdued } else { *GREEN };
    ui.painter().icon(center, (size * WHOLE / 2.).round() * 2., Grave::Mood(mood), color);
    v.mark(ui, "grave", Rect::from_center_size(center, Vec2::splat(size)));
}

pub(crate) fn empty(
    ui: &mut Ui,
    v: &mut View,
    area: Rect,
    mood: Mood,
    title: &str,
    description: &str,
    action: Option<&str>,
) -> bool {
    let compact = area.height() < 480.;
    let style = if compact { Text::BodyBold } else { Text::TitleSmall };
    let body = if compact { Text::Small } else { Text::Body };
    let size = if compact { Size::Small } else { Size::Medium };
    let width = (area.width() - 32.).max(1.);
    let center = area.center();
    let text = |ui: &mut Ui, s: &str, style: Text| {
        ui.layout_text(s, &style.style(v.narrow).wrap(width).align(TextAlign::Center))
    };
    let title = text(ui, title, style);
    let detail = text(ui, description, body);
    let icon_size = match compact {
        true => MOOD_SMALL,
        false if area.width() < PANEL_WIDEST => MOOD_PANEL,
        false => MOOD_PAGE,
    };
    let height = icon_size
        + 16.
        + title.size.y
        + if description.is_empty() { 0. } else { 8. + detail.size.y }
        + if action.is_some() { 24. + size.height() } else { 0. };
    let top = center.y - height / 2.;
    grave(ui, v, vec2(center.x, top + icon_size / 2.), icon_size, mood);
    let mut y = top + icon_size + 16.;
    for (layout, c) in [(&title, DARK.text), (&detail, DARK.subdued)] {
        ui.painter().text_centered(rect(area.min.x, y, area.width(), layout.size.y), layout, c, 1.);
        y += layout.size.y + 8.;
    }
    let Some(label) = action else { return false };
    let (style, pad) = if compact { (Text::SmallBold, 16.) } else { (Text::BodyBold, 32.) };
    let x = center.x - v.text(ui, label, style).size.x / 2. - pad;
    let r = button(ui, v, "action", vec2(x, top + height - size.height()), label, Fill::White, size);
    v.mark(ui, label, r.rect);
    r.clicked
}

/// The line above a row of a list, two pixels high from the top of `row`. It is an inset border, whose upper half is
/// darker.
pub(crate) fn row_line(ui: &mut Ui, row: Rect) {
    for (n, alpha) in [0.063, 0.1].into_iter().enumerate() {
        let line = rect(row.min.x, row.min.y + n as f32, row.width(), 1.);
        ui.painter().fill(line, 0., crate::theme::HAIR.alpha(alpha));
    }
}

/// What a page says that has nothing to list yet, below its header. `alone` is for a page without anything else on it.
/// See "Pages with nothing on them" in docs/spec/dialogs-and-feedback.md.
pub(crate) fn nothing_yet(
    ui: &mut Ui,
    v: &mut View,
    alone: bool,
    mood: Option<Mood>,
    [title, message]: [&str; 2],
    action: Option<&str>,
) -> bool {
    let window = ui.ctx.screen.size();
    let large = window.x >= 1024.;
    let (title_style, words, icon_size, below) = match large {
        true => (Text::TitleMedium, Text::Body, MOOD_PAGE, 32.),
        false => (Text::TitleSmall, Text::Small, MOOD_SMALL, 20.),
    };
    let (room, up) = if alone { (window.y - 96., 64.) } else { (window.y * 0.4, 0.) };
    let area = ui.allocate(vec2(ui.available_width(), room - up));
    let area = rect(area.min.x, area.min.y - up, area.width(), room);
    v.mark(ui, "nothing-yet", area);
    let text = |ui: &mut Ui, s: &str, style: Text| {
        ui.layout_text(s, &style.style(v.narrow).wrap(area.width().max(1.)).align(TextAlign::Center))
    };
    let title = text(ui, title, title_style);
    let message = text(ui, message, words);
    let gap = 16.;
    let height = mood.map_or(0., |_| icon_size + gap)
        + 20.
        + title.size.y
        + 8.
        + gap
        + message.size.y
        + below
        + action.map_or(0., |_| gap + Size::Medium.height());
    let mut y = area.center().y - height / 2.;
    if let Some(mood) = mood {
        // Closer to the words than to what is above him. A small page has no room to spare there.
        grave(ui, v, vec2(area.center().x, y + icon_size / 2. + 8.), icon_size, mood);
        y += icon_size + gap;
    }
    y += 20.;
    for (layout, after) in [(&title, 8. + gap), (&message, below + gap)] {
        ui.painter().text_centered(rect(area.min.x, y, area.width(), layout.size.y), layout, DARK.text, 1.);
        y += layout.size.y + after;
    }
    let Some(label) = action else { return false };
    let x = area.center().x - v.text(ui, label, Text::BodyBold).size.x / 2. - 32.;
    let r = button(ui, v, "action", vec2(x, y), label, Fill::White, Size::Medium);
    v.mark(ui, label, r.rect);
    r.clicked
}

pub fn failed(ui: &mut Ui, v: &mut View, why: &Failure) {
    let area = ui.available().intersect(ui.clip);
    let mood = match why {
        Failure::NotFound => Mood::Aside,
        Failure::Offline => Mood::Lost,
        _ => Mood::Hurt,
    };
    let (title, body, retry) = match why {
        Failure::NotFound => {
            let title = match v.app.page().route {
                Route::Album(_) => "Couldn't find that album",
                Route::Playlist(_) => "Couldn't find that playlist",
                Route::Show(_) => "Couldn't find that podcast",
                Route::Concert(_) => "We couldn't find the concert you're looking for.",
                _ => "Couldn't find that page",
            };
            (title, "Search for something else?", None)
        }
        Failure::Offline => ("You're offline", "Go online to see this page.", Some(t("Try again"))),
        _ => ("Something went wrong.", "", Some(t("Reload"))),
    };
    if empty(ui, v, area, mood, t(title), t(body), retry) {
        v.act(Action::TryAgain);
    }
    v.mark(ui, "error-page", area);
}

/// For virtual lists that handle their own offsets and wheel input. Ordinary
/// scroll areas already provide this bar through rust-glass.
/// The bar Chromium draws where the page does not bring its own: always visible, with an arrow at each end.
pub const CLASSIC_BAR: f32 = 15.;

/// Returns how far a click on an arrow or beside the thumb wants to go.
pub fn classic_scrollbar(ui: &mut Ui, id: Id, area: Rect, content: f32, offset: &mut f32) -> Option<f32> {
    use crate::theme::{CLASSIC_HOVER, CLASSIC_REST};
    const ARROW: f32 = 18.;
    let rail = rect(area.max.x - CLASSIC_BAR, area.min.y, CLASSIC_BAR, area.height());
    let room = (rail.height() - 2. * ARROW).max(1.);
    let size = (room * area.height() / content.max(1.)).max(18.).min(room);
    let most = (content - area.height()).max(0.);
    let scale = (room - size) / most.max(1.);
    let thumb = rect(rail.min.x + 3., rail.min.y + ARROW + *offset * scale, 9., size);
    let track = ui.interact(id.with("track"), rail, Sense::Click);
    ui.arrow(&track);
    let r = ui.interact(id, rect(rail.min.x, thumb.min.y, CLASSIC_BAR, size), Sense::Drag);
    let old = *offset;
    let mut by = None;
    if r.held && scale > 0. {
        *offset += r.delta.y / scale;
    } else if let Some(p) = track.pointer.filter(|_| track.clicked) {
        by = Some(match () {
            _ if p.y < rail.min.y + ARROW => -40.,
            _ if p.y > rail.max.y - ARROW => 40.,
            _ if p.y < thumb.min.y => -area.height(),
            _ => area.height(),
        });
    }
    *offset = offset.clamp(0., most);
    if *offset != old {
        ui.ctx.request_repaint();
    }
    let color = if r.held || r.hovered { *CLASSIC_HOVER } else { *CLASSIC_REST };
    ui.painter().fill(thumb, Corner::Circular(4.5), color);
    let x = rail.center().x;
    for (y, icon) in [(rail.min.y + 8.5, crate::Icon::BarUp), (rail.max.y - 7.5, crate::Icon::BarDown)] {
        ui.painter().icon(vec2(x, y), 16., icon, *CLASSIC_REST);
    }
    by
}

/// The thumb, and how far a click beside it wants to go.
pub fn scrollbar(ui: &mut Ui, id: Id, area: Rect, content: f32, offset: &mut f32) -> (Response, Option<f32>) {
    use crate::theme::{SCROLL_HELD, SCROLL_HOVER, SCROLL_REST};
    use rust_glass::widgets::scroll::{SCROLLBAR_MIN_THUMB, SCROLLBAR_WIDTH};
    let h = area.height().max(0.);
    let size = (h * h / content.max(1.)).max(SCROLLBAR_MIN_THUMB).min(h);
    let scale = (h - size) / (content - h).max(1.);
    let rail = rect(area.max.x - SCROLLBAR_WIDTH, area.min.y, SCROLLBAR_WIDTH, h);
    let thumb = rect(rail.min.x, rail.min.y + *offset * scale, SCROLLBAR_WIDTH, size);
    let track = ui.interact(id.with("track"), rail, Sense::Click);
    ui.arrow(&track);
    let r = ui.interact(id, thumb, Sense::Drag);
    let old = ui.ctx.get::<f32>(id);
    if r.held && scale > 0. {
        *offset += r.delta.y / scale;
    }
    let by = track.pointer.filter(|_| track.clicked && !r.held).map(|p| if p.y < thumb.min.y { -h } else { h });
    *offset = offset.clamp(0., (content - h).max(0.));
    let moved = old != *offset;
    if moved {
        ui.ctx.request_repaint();
    }
    ui.ctx.set(id, *offset);
    let inside = ui.pointer_in(area) || r.held;
    let (was_inside, mut hide) = ui.ctx.get::<(bool, f64)>(id);
    if !inside && (was_inside || moved) {
        hide = ui.ctx.time + motion::SCROLL_IDLE;
    }
    ui.ctx.set(id, (inside, hide));
    if !inside && hide > ui.ctx.time {
        ui.ctx.request_repaint_after(std::time::Duration::from_secs_f64(hide - ui.ctx.time));
    }
    let show = inside || hide > ui.ctx.time;
    let fade = motion::fade(ui.ctx, id, show, motion::SCROLL_FADE_MS, motion::Curve::EASE);
    let color = if r.held {
        *SCROLL_HELD
    } else if r.hovered {
        *SCROLL_HOVER
    } else {
        *SCROLL_REST
    };
    ui.painter().fill(thumb, Corner::Circular(10.), color.fade(fade));
    (r, by)
}
