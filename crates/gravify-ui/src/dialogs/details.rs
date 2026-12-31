use super::*;
use crate::menus;
use crate::words::{parts, pieces, put, Part};

pub(super) fn draw(ui: &mut Ui, v: &mut View, area: Rect, d: &Dialog, state: &mut Overlay) {
    let at = area.min + vec2(24.0, 84.0);
    match d {
        Dialog::Credits(track) => credits(ui, v, area, track),
        Dialog::Shortcuts => shortcuts(ui, v, area),
        Dialog::About => about(ui, v, area, state),
        Dialog::Share(uri) => {
            title(ui, v, area, "Share");
            let url = menus::link(uri);
            let text = v.fit(ui, &url, Text::Body, area.width() - 48.0);
            ui.painter().text(at, &text, DARK.text);
            let alt = ui.ctx.input.modifiers.alt;
            if let widgets::Entry::Item { label, action, .. } = menus::copy(uri, alt) {
                let r = widgets::button(
                    ui,
                    v,
                    "copy",
                    at + vec2(0.0, 60.0),
                    &label,
                    widgets::Fill::White,
                    widgets::Size::Small,
                );
                v.mark(ui, "copy", r.rect);
                if r.clicked {
                    v.act(action);
                    v.act(Action::ShowDialog(None));
                }
            }
        }
        Dialog::Embed(uri) => embed::draw(ui, v, area, uri, &mut state.embed),
        _ => {}
    }
}

fn credits(ui: &mut Ui, v: &mut View, area: Rect, uri: &Uri) {
    title(ui, v, area, "Credits");
    v.act(Action::Want(Query::Credits(uri.clone())));
    v.act(Action::Want(Query::Track(uri.clone())));
    let mut artists = Default::default();
    if let Some(track) = v.app.store.tracks.view(uri).ready() {
        artists = std::sync::Arc::clone(&track.artists);
        let name = v.fit(ui, &track.name, Text::BodyBold, area.width() - 80.0);
        ui.painter().text(area.min + vec2(24.0, 57.0), &name, DARK.text);
    }
    let body = rect(area.min.x, area.min.y + 103.0, area.width(), area.height() - 103.0);
    ui.painter().fill(rect(body.min.x, body.min.y, body.width(), 1.0), 0.0, DARK.line);
    let credits = match v.app.store.credits.view(uri) {
        gravify_state::View::Ready(c) => c,
        gravify_state::View::Waiting => {
            v.write(ui, body.min + Vec2::splat(24.0), t("Loading..."), Text::Small, DARK.subdued);
            return;
        }
        gravify_state::View::Failed(_) => {
            if button(ui, v, body.min + Vec2::splat(24.0), "Try again", widgets::Fill::White) {
                v.act(Action::TryAgain);
            }
            return;
        }
    };
    ui.in_rect(("credits", uri), body, |ui| {
        ui.spacing = 0.0;
        ScrollArea::new().id("contributors").show(ui, |ui| {
            ui.space(25.0);
            for (n, group) in credits.groups.iter().enumerate() {
                let header = ui.allocate(vec2(body.width(), 40.0));
                if header.intersects(&ui.clip) {
                    v.write(ui, header.min + vec2(24.0, 0.0), &group.name, Text::TitleExtraSmall, DARK.text);
                }
                let people = crate::credits::merged(group.contributors.iter(), (n == 0).then_some(&*artists));
                let rows = ui.allocate(vec2(body.width(), 60.0 * people.len() as f32));
                for (i, person) in people.iter().enumerate() {
                    let row = rect(rows.min.x + 24., rows.min.y + i as f32 * 60., rows.width() - 48., 60.);
                    if row.intersects(&ui.clip) && crate::credits::row(ui, v, (n, i), row, person, "credit") {
                        v.act(Action::ShowDialog(None));
                    }
                }
                ui.space(24.0);
            }
            if !credits.sources.is_empty() {
                let source = ui.allocate(vec2(body.width(), 88.0));
                v.write(ui, source.min + vec2(24.0, 0.0), t("Sources"), Text::TitleExtraSmall, DARK.text);
                let names = credits.sources.iter().map(AsRef::as_ref).collect::<Vec<&str>>().join(", ");
                let layout = v.wrapped(ui, &names, Text::Small, body.width() - 48.0, 2);
                ui.painter().text(source.min + vec2(24.0, 36.0), &layout, DARK.subdued);
            }
            let footer = ui.allocate(vec2(body.width(), 56.0));
            if button(ui, v, footer.min + vec2(24.0, 0.0), "Report error", widgets::Fill::Outline) {
                v.act(Action::OpenUrl("https://support.spotify.com/artists/article/song-credits/".into()));
            }
        });
    });
}

fn cap_width(ui: &mut Ui, v: &View, label: &str) -> f32 {
    (v.text(ui, label, Text::Body).size.x.ceil() + 12.).max(24.)
}

fn cap(ui: &mut Ui, v: &View, edge: f32, y: f32, label: &str, rev: bool) -> f32 {
    let text = v.text(ui, label, Text::Body);
    let width = cap_width(ui, v, label);
    let key = rect(if rev { edge - width } else { edge }, y - 14., width, 28.);
    ui.painter().stroke(key, *radius::BASE, 1., DARK.icon_subdued);
    ui.painter().text_centered(key, &text, DARK.text, 1.);
    width + 4.
}

fn shortcuts(ui: &mut Ui, v: &mut View, area: Rect) {
    v.write(ui, area.min + Vec2::splat(24.0), t("Keyboard Shortcuts"), Text::TitleMedium, DARK.text);
    let mut y = area.min.y + 91.;
    let mut x = area.min.x + 24.;
    // The keys stand where the language wants them. A line that is too long goes on below, between two words.
    for part in parts("Press {0} {1} or {2} to toggle this modal.") {
        let mut rest = match part {
            Part::Gap(key) => {
                let label = [t("Ctrl"), "/", "?"][key.min(2)];
                if x + cap_width(ui, v, label) > area.max.x - 24. {
                    (x, y) = (area.min.x + 24., y + 32.);
                }
                x += cap(ui, v, x, y, label, false);
                continue;
            }
            Part::Words(words) => words.trim(),
        };
        while !rest.is_empty() {
            let mut end = rest.len();
            while x + v.text(ui, rest[..end].trim_end(), Text::Body).size.x > area.max.x - 20. {
                let Some(last) = pieces(&rest[..end]).last().filter(|last| last.len() < end) else { break };
                end -= last.len();
            }
            let size = v.text(ui, rest[..end].trim_end(), Text::Body).size.x;
            // A dot alone stays with what it ends.
            if x > area.min.x + 24. && x + size > area.max.x - 20. && rest.contains(char::is_alphanumeric) {
                (x, y) = (area.min.x + 24., y + 32.);
                continue;
            }
            x += v.write(ui, vec2(x, y - 11.), rest[..end].trim_end(), Text::Body, DARK.text).x + 5.;
            rest = &rest[end..];
            if !rest.is_empty() {
                (x, y) = (area.min.x + 24., y + 32.);
            }
        }
    }
    let top = y + 32. - area.min.y;
    let body = rect(area.min.x, area.min.y + top, area.width(), area.height() - top);
    ui.painter().fill(rect(body.min.x, body.min.y, body.width(), 1.0), 0.0, TINTED.base);
    v.mark(ui, "shortcut-list", body);
    ui.in_rect("shortcut-list", body, |ui| {
        use rust_glass::widgets::scroll::{pull_to, restore_scroll_offset, scroll_end, scroll_position};
        let bar = ui.make_id("bar");
        ui.spacing = 0.0;
        scroll_keys(ui, "shortcuts", body.height());
        ScrollArea::new().id("shortcuts").bars(false).show(ui, |ui| {
            ui.space(9.);
            for &(group, items) in crate::shortcuts::SECTIONS {
                let r = ui.allocate(vec2(body.width(), 53.0));
                if r.intersects(&ui.clip) {
                    v.write(ui, r.min + vec2(24.0, 16.0), t(group), Text::TitleSmall, DARK.text);
                    v.mark(ui, group, r);
                }
                for &(label, mods, key, _) in items {
                    let r = ui.allocate(vec2(body.width(), 48.0));
                    if !r.intersects(&ui.clip) {
                        continue;
                    }
                    let mut right = r.max.x - 39.0;
                    for key in crate::shortcuts::caps(mods, key).rev() {
                        right -= cap(ui, v, right, r.center().y, crate::words::known(&key), true);
                    }
                    let text = v.fit(ui, t(label), Text::Body, right - r.min.x - 32.0);
                    ui.painter().text(r.min + vec2(24.0, 13.0), &text, DARK.text);
                    if v.marks.is_some() {
                        v.mark(ui, format!("shortcut: {label}"), r);
                    }
                }
            }
        });
        let mut top = scroll_position(ui, "shortcuts").y;
        let content = scroll_end(ui, "shortcuts").y + body.height();
        let old = top;
        let by =
            (content > body.height()).then(|| widgets::classic_scrollbar(ui, bar, body, content, &mut top)).flatten();
        if let Some(by) = by {
            pull_to(ui, "shortcuts", vec2(0., top + by));
        } else if top != old {
            restore_scroll_offset(ui, "shortcuts", vec2(0., top));
        }
    });
}

fn about(ui: &mut Ui, v: &mut View, area: Rect, state: &mut Overlay) {
    use crate::shell::{DesktopCommand, WindowRequest};
    let at = area.min + Vec2::splat(24.);
    v.mark(ui, "about-dialog", area);
    widgets::logo(ui, v, at + Vec2::splat(24.), 48.);
    v.write(ui, at + vec2(64., -2.), t("About gravify"), Text::TitleSmall, DARK.text);
    let platform = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => "Windows (64-bit)",
        ("windows", "aarch64") => "Windows (ARM64)",
        ("windows", _) => "Windows (32-bit)",
        ("macos", "aarch64") => "macOS (Apple silicon)",
        ("macos", _) => "macOS (Intel)",
        ("linux", _) => "Linux",
        (other, _) => other,
    };
    let subtitle = put("{0} • GPL-3.0-or-later", t(platform));
    v.write(ui, at + vec2(64., 28.), &subtitle, Text::Small, DARK.subdued);
    let running = v.local.shell.window.release.running.clone();
    let version = if running.is_empty() { env!("CARGO_PKG_VERSION") } else { &running };
    let label = put("Version {0}", version);
    let pos = at + vec2(0., 72.);
    let size = v.write(ui, pos, &label, Text::BodyBold, DARK.text);
    v.mark(ui, "about-version", Rect::from_min_size(pos, size));
    let copied = state.copied_until > ui.ctx.time;
    let copy = widgets::icon_button(
        ui,
        v,
        "copy-version",
        pos + vec2(size.x + 20., 11.),
        if copied { Icon::Check } else { Icon::Copy },
        16.,
        copied,
        true,
        t(if copied { "Copied" } else { "Copy version" }),
    );
    v.mark(ui, "copy-version", copy.rect);
    if copy.clicked {
        ui.ctx.copy_text(version);
        state.copied_until = ui.ctx.time + motion::COPIED_SECONDS;
    }
    if copied {
        ui.ctx.request_repaint_after(std::time::Duration::from_secs_f64(state.copied_until - ui.ctx.time));
        v.mark(ui, "version-copied", copy.rect);
    }
    let words = [
        t("gravify is not affiliated with or endorsed by Spotify."),
        t("Its license has an exception for one module, see the third-party licenses."),
    ];
    let note = v.wrapped(ui, &words.join(" "), Text::Small, area.width() - 48., 3);
    ui.painter().text(at + vec2(0., 104.), &note, DARK.subdued);
    if v.local.shell.window.update_available {
        let y = at.y + 176.;
        let page = v.local.shell.window.release.progress == crate::shell::Progress::Page;
        let news = if page { "A newer version is available." } else { "An update is ready." };
        v.write(ui, vec2(at.x, y), t(news), Text::Small, DARK.text);
        let label = v.local.shell.window.release.label();
        if button(ui, v, vec2(at.x, y + 25.), label, widgets::Fill::Green) {
            v.window.push(WindowRequest::Desktop(DesktopCommand::Update));
        }
    }
    let y = area.max.y - 56.;
    ui.painter().fill(rect(at.x, y - 20., area.width() - 48., 1.), 0., TINTED.base);
    if button(ui, v, vec2(at.x, y), "Third-party licenses", widgets::Fill::Plain) {
        v.act(Action::ShowDialog(Some(Dialog::Licenses)));
    }
    let support = t("Support on Patreon");
    let width = v.text(ui, support, Text::SmallBold).size.x + 34.;
    if button(ui, v, vec2(area.max.x - 24. - width, y), "Support on Patreon", widgets::Fill::Outline) {
        v.act(Action::OpenUrl("https://www.patreon.com/loreanxavier".into()));
    }
}
