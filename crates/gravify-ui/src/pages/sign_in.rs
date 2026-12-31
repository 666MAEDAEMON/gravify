//! The same window hosts session discovery and browser approval. No account
//! controls or login prompt are offered until the runtime knows the session.
use crate::motion;
use crate::theme::{self, Text, DARK, TEXT_NEGATIVE};
use crate::widgets::rising;
use crate::widgets::{button, Fill, Size};
use crate::words::t;
use crate::{Icon, View};
use gravify_state::{app::Phase, Action, SignIn, SignInProblem};
use rust_glass::{accessibility::Role, context::Cursor, input::Key, prelude::*, text::TextAlign};

pub fn draw(ui: &mut Ui, v: &mut View, area: Rect) {
    ui.painter().gradient(area, 0., *theme::LOGIN_TOP, *theme::FRAME, vec2(0., 1.));
    if v.app.phase == Phase::Starting {
        rising(ui, v, area.center(), theme::feedback::START, false);
        unlocking(ui, v, area);
        v.mark(ui, "startup", area);
        return;
    }
    v.mark(ui, "login-page", area);
    let state = &v.app.sign_in;
    let small = area.height() < 540.;
    let code = matches!(state, SignIn::Code { .. });
    let gap = if small { 16. } else { 24. };
    let side = if small { theme::feedback::START_SMALL } else { theme::feedback::START };
    let heading = if code { t("Check your code") } else { t("Log in to gravify") };
    let title = ui.layout_text(heading, &theme::entity_title(if small { Text::TitleMedium } else { Text::TitleLarge }));
    let (description, ink) = match state {
        SignIn::Idle => (t("Use your Spotify account to continue."), DARK.subdued),
        SignIn::Starting => (t("Opening your browser…"), DARK.subdued),
        SignIn::Code { .. } => {
            (t("Make sure this code matches the one in your browser before you approve."), DARK.subdued)
        }
        SignIn::Failed(SignInProblem::Ended) => (problem(SignInProblem::Ended), DARK.subdued),
        SignIn::Failed(why) => (problem(*why), *TEXT_NEGATIVE),
    };
    let width = (area.width() - 48.).clamp(1., 400.);
    let body = ui.layout_text(description, &Text::Body.style(v.narrow).wrap(width).align(TextAlign::Center));
    let digits = if let SignIn::Code { code, .. } = state {
        let mut style = Text::TitleMedium.style(false).letter_spacing(theme::CODE_TRACKING);
        let mut text = ui.layout_text(code, &style);
        if text.size.x > width {
            style.size *= width / text.size.x;
            text = ui.layout_text(code, &style);
        }
        Some(text)
    } else {
        None
    };
    let controls = match state {
        SignIn::Code { .. } => digits.as_ref().unwrap().size.y + 8. + 32. + gap + 48. + 8. + 32.,
        // As high as the button it takes the place of, so that he stays where he is.
        SignIn::Starting => 48.,
        _ => 48.,
    };
    let height = side + gap + title.size.y + 12. + body.size.y + gap + controls;
    let center = area.center().x.round();
    let y = (area.center().y - height * 0.5).round().max(64.);
    let block = |y, h| rect(area.min.x, y, area.width(), h);
    let face = Rect::from_center_size(vec2(center, y + side * 0.5), Vec2::splat(side));
    let waits = matches!(state, SignIn::Starting);
    rising(ui, v, face.center(), side, waits);
    let y = y + side + gap;
    ui.painter().text_centered(block(y, title.size.y), &title, DARK.text, 1.);
    let y = y + title.size.y + 12.;
    ui.painter().text_centered(block(y, body.size.y), &body, ink, 1.);
    if matches!(state, SignIn::Failed(SignInProblem::Ended)) {
        v.mark(ui, "login-ended", block(y, body.size.y));
    }
    let y = y + body.size.y + gap;
    match state {
        SignIn::Idle | SignIn::Failed(_) => {
            let retry = matches!(state, SignIn::Failed(why) if *why != SignInProblem::Ended);
            let label = if retry { t("Try again") } else { t("Continue to Spotify") };
            if action(ui, v, center, y, label, true) {
                v.act(Action::SignIn);
            }
        }
        SignIn::Starting => {
            v.mark(ui, "loading", face);
            cancel(ui, v, center, y + 8.);
        }
        SignIn::Code { page, link, .. } => {
            let text = digits.unwrap();
            ui.painter().text_centered(block(y, text.size.y), &text, DARK.text, 1.);
            v.mark(ui, "login-code", block(y, text.size.y));
            let y = y + text.size.y + 8.;
            let r = page_link(ui, v, center, y, page, width);
            let y = y + 32. + gap;
            if action(ui, v, center, y, t("Open browser again"), true) {
                v.act(Action::OpenUrl(link.to_string()));
            } else if r.clicked {
                v.act(Action::OpenUrl(page.to_string()));
            }
            cancel(ui, v, center, y + 56.);
        }
    }
}

/// The window waits only while the session is read, and for longer only when the system keeps it locked.
fn unlocking(ui: &mut Ui, v: &mut View, area: Rect) {
    let id = ui.make_id("unlocking");
    let since = *ui.ctx.get::<Option<f64>>(id).get_or_insert(ui.ctx.time);
    ui.ctx.set(id, Some(since));
    let left = since + motion::LOCKED - ui.ctx.time;
    if left > 0. {
        return ui.ctx.request_repaint_after(std::time::Duration::from_secs_f64(left));
    }
    let width = (area.width() - 48.).clamp(1., 400.);
    let words = t("Waiting for the password store of your system. Unlock it if it asks you to.");
    let text = ui.layout_text(words, &Text::Body.style(v.narrow).wrap(width).align(TextAlign::Center));
    let top = area.center().y + theme::feedback::START / 2. + 24.;
    ui.painter().text_centered(rect(area.min.x, top, area.width(), text.size.y), &text, DARK.subdued, 1.);
    v.mark(ui, "unlocking", rect(area.min.x, top, area.width(), text.size.y));
}

fn page_link(ui: &mut Ui, v: &mut View, x: f32, y: f32, page: &str, width: f32) -> Response {
    let text = v.fit(ui, page, Text::SmallBold, width - 24.);
    let area = Rect::from_center_size(vec2(x, y + 16.), vec2(text.size.x + 24., 32.));
    let id = ui.make_id("verification-page");
    ui.focusable(id);
    let r = ui.interact(id, area, Sense::Click);
    if let Some(node) = ui.access(id, Role::Link, area) {
        node.label(page);
    }
    let ink = if r.hovered { DARK.text } else { DARK.subdued };
    let pos = vec2(area.min.x, area.center().y - text.size.y / 2.);
    ui.painter().text(pos, &text, ink);
    ui.painter().icon(vec2(area.max.x - 8., area.center().y), 16., Icon::ExternalLink, ink);
    if r.hovered {
        ui.ctx.cursor = Cursor::Pointer;
        let start = pos + vec2(0., text.size.y - 2.);
        ui.painter().line(start, start + vec2(text.size.x, 0.), 1., ink);
    }
    ui.focus_ring(id, area, 4.);
    v.mark(ui, "login-page-link", area);
    r
}

fn cancel(ui: &mut Ui, v: &mut View, x: f32, y: f32) {
    if action(ui, v, x, y, t("Cancel"), false) || ui.ctx.input.take_key(Key::Escape) {
        v.act(Action::CancelSignIn);
    }
}

fn action(ui: &mut Ui, v: &mut View, x: f32, y: f32, label: &str, primary: bool) -> bool {
    let (style, fill, size) =
        if primary { (Text::BodyBold, Fill::Green, Size::Medium) } else { (Text::SmallBold, Fill::Plain, Size::Small) };
    let width = v.text(ui, label, style).size.x + if primary { 64. } else { 0. };
    let at = vec2(x - width / 2., y);
    let r = button(ui, v, label, at, label, fill, size);
    v.mark(ui, if primary { "login-button" } else { "login-cancel" }, r.rect);
    r.clicked
}

fn problem(why: SignInProblem) -> &'static str {
    t(match why {
        SignInProblem::Ended => "Your session has ended. Log in again to go on.",
        SignInProblem::Expired => "This code expired. Try again to get a new one.",
        SignInProblem::Denied => "You declined the login in your browser.",
        SignInProblem::Offline => "Check your internet connection and try again.",
        SignInProblem::NoSecureStorage => {
            if cfg!(target_os = "macos") {
                "Keychain is unavailable, so gravify couldn’t save your session securely. Unlock your Keychain and try again."
            } else {
                "No system keyring (Secret Service) is available, so gravify couldn’t save your session securely. Start or unlock a keyring service and try again."
            }
        }
        SignInProblem::Other => "We couldn’t log you in. Please try again.",
    })
}
