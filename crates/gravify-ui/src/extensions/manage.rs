use super::*;
use crate::words::{put, t};
use crate::{
    theme::{Text, DARK, TEXT_NEGATIVE, TINTED},
    widgets::{Fill, Size},
};
use gravify_state::{Action, Route};

pub(super) fn line(ui: &mut Ui, v: &View, area: Rect, label: &str, style: Text, color: Color) {
    if !area.intersect(ui.clip).is_positive() {
        return;
    }
    let layout = v.fit(ui, label, style, area.width().max(1.));
    ui.painter().text(vec2(area.min.x, area.center().y - layout.size.y * 0.5), &layout, color);
}

pub(super) fn button(ui: &mut Ui, v: &mut View, at: Vec2, mark: &str, label: &str, fill: Fill) -> bool {
    if at.y + Size::Small.height() < ui.clip.min.y || at.y > ui.clip.max.y {
        return false;
    }
    let hit = widgets::button(ui, v, mark, at, label, fill, Size::Small);
    v.mark(ui, mark, hit.rect);
    hit.clicked
}

pub(crate) fn installed(ui: &mut Ui, v: &mut View) {
    let area = ui.available();
    v.mark(ui, "extensions", area);
    let catalog = v.local.extensions.catalog.clone();
    ui.spacing = 0.;
    ScrollArea::new().id("extensions").show(ui, |ui| {
        let w = (area.width() - 48.).clamp(1., 1040.);
        let x = area.center().x - w * 0.5;
        let top = ui.allocate(vec2(w, 124.)).min.y;
        v.write(ui, vec2(x, top + 24.), t("Extensions"), Text::TitleMedium, DARK.text);
        let own = v.local.extensions.own;
        let mut at = vec2(x, top + 72.);
        for (mark, label, to) in
            [("extensions-ready", "Come with gravify", false), ("extensions-own", "Written by others or you", true)]
        {
            let r = widgets::chip(ui, v, mark, at, t(label), own == to);
            v.mark(ui, mark, r.rect);
            at.x = r.rect.max.x + 8.;
            if r.clicked {
                v.local.extensions.own = to;
            }
        }
        if !own {
            super::built_in::cards(ui, v, x, w);
            return;
        }
        let top = ui.allocate(vec2(w, 92.)).min.y;
        let hint = t("Small programs in JavaScript. gravify asks before one may do anything.");
        line(ui, v, rect(x, top, w, 22.), hint, Text::Small, DARK.subdued);
        if button(ui, v, vec2(x, top + 36.), "extension-install", t("Install"), Fill::White) {
            v.act(Action::ShowDialog(Some(Dialog::InstallExtension)));
        }
        if button(ui, v, vec2(x + 96., top + 36.), "extension-new", t("New extension"), Fill::Outline) {
            v.local.extensions.post(Request::Template);
        }
        let error = if v.local.extensions.stopped {
            Some("The extension service stopped.")
        } else {
            v.local.extensions.error.or(catalog.error)
        };
        if let Some(err) = error {
            let y = ui.allocate(vec2(w, 52.)).min.y;
            line(ui, v, rect(x, y, w, 48.), t(err), Text::SmallBold, *TEXT_NEGATIVE);
            v.mark(ui, "extension-error", rect(x, y, w, 48.));
        }
        if catalog.installed.is_empty() {
            let y = ui.allocate(vec2(w, 80.)).min.y;
            line(ui, v, rect(x, y, w, 40.), t("No extensions installed"), Text::BodyBold, DARK.text);
            line(
                ui,
                v,
                rect(x, y + 36., w, 24.),
                t("Install an extension from a folder or create your own."),
                Text::Small,
                DARK.subdued,
            );
        }
        for (id, a) in &catalog.installed {
            let y = ui.allocate(vec2(w, 82.)).min.y;
            let header = rect(x, y, w, 82.);
            v.mark(ui, format!("extension:{id}"), header);
            ui.painter().fill(rect(x, y, w, 1.), 0., TINTED.base);
            line(ui, v, rect(x, y + 14., w - 64., 30.), &a.name, Text::BodyBold, DARK.text);
            let status = if a.running { t("On") } else { t("Off") };
            line(
                ui,
                v,
                rect(x, y + 44., w, 24.),
                &format!("{}  ·  {}  ·  {}", a.version, status, id),
                Text::Small,
                DARK.subdued,
            );
            v.mark(ui, format!("extension-toggle:{id}"), rect(x + w - 28., y + 30., 28., 16.));
            if widgets::toggle(ui, v, ("enable", id), vec2(x + w, y + 38.), a.running) {
                v.local.extensions.post(if a.running {
                    Request::Disable(id.clone())
                } else {
                    Request::Enable(id.clone())
                });
            }
            if let Some(err) = a.error {
                let y = ui.allocate(vec2(w, 32.)).min.y;
                line(ui, v, rect(x, y, w, 28.), t(err), Text::SmallBold, *TEXT_NEGATIVE);
                v.mark(ui, format!("extension-error:{id}"), rect(x, y, w, 28.));
            }
            if !a.description.is_empty() {
                let y = ui.allocate(vec2(w, 32.)).min.y;
                line(ui, v, rect(x, y, w, 28.), &a.description, Text::Small, DARK.subdued);
            }
            let grants = if a.granted.is_empty() { t("None").into() } else { a.granted.join(", ") };
            let layout = v.wrapped(ui, &put("Granted permissions · {0}", &grants), Text::Small, w, 1024);
            let y = ui.allocate(vec2(w, layout.size.y + 12.)).min.y;
            ui.painter().text(vec2(x, y), &layout, DARK.subdued);
            if a.running {
                let count = a.pages.len() + a.commands.len();
                let actions = ui.allocate(vec2(w, 40. * count as f32));
                let start = ((ui.clip.min.y - actions.min.y) / 40.) as usize;
                let end = (((ui.clip.max.y - actions.min.y) / 40.).ceil() as usize).min(count);
                for i in start..end {
                    let y = actions.min.y + 40. * i as f32;
                    if let Some(p) = a.pages.get(i) {
                        if button(ui, v, vec2(x, y), &format!("extension-page:{id}:{}", p.id), &p.title, Fill::Outline)
                        {
                            v.local.extensions.post(Request::Render(id.clone(), p.id.clone()));
                            v.act(Action::Go(Route::Extension(id.as_str().into(), p.id.as_str().into()).into()));
                        }
                    } else {
                        let cmd = &a.commands[i - a.pages.len()];
                        if button(
                            ui,
                            v,
                            vec2(x, y),
                            &format!("extension-command:{id}:{}", cmd.id),
                            &cmd.title,
                            Fill::Tinted,
                        ) {
                            v.local.extensions.post(Request::Command(id.clone(), cmd.id.clone()));
                        }
                    }
                }
            }
            let y = ui.allocate(vec2(w, 64.)).min.y + 6.;
            if button(ui, v, vec2(x, y), &format!("extension-folder:{id}"), t("Open folder"), Fill::Plain) {
                v.local.extensions.post(Request::Folder(id.clone()));
            }
            if button(ui, v, vec2(x + 116., y), &format!("extension-remove:{id}"), t("Remove"), Fill::Plain) {
                v.act(Action::ShowDialog(Some(Dialog::RemoveExtension(id.clone()))));
            }
        }
    });
}

fn permission(name: &str) -> String {
    match name {
        "playback.read" => t("Read your playback and queue"),
        "playback.control" => t("Control playback, volume and queue"),
        "ui.menus" => t("Add menu items and read items you select"),
        "ui.toasts" => t("Show notifications"),
        "ui.commands" => t("Add commands, buttons and shortcuts"),
        "ui.pages" => t("Display pages and receive your input"),
        "theme.write" => t("Change interface colors"),
        "storage.local" => t("Store data on this computer"),
        _ => {
            let host = name.strip_prefix("net.fetch:").unwrap_or(name);
            return put("Send and receive data over HTTPS with {0}", host);
        }
    }
    .into()
}

pub(crate) fn dialog(ui: &mut Ui, v: &mut View, r: Rect, d: &Dialog, mut cancel: bool, fresh: bool) -> bool {
    let catalog = v.local.extensions.catalog.clone();
    let x = r.min.x + 24.;
    let top = r.min.y + 74.;
    let w = r.width() - 48.;
    let y = r.max.y - 56.;
    let (title, confirm) = match d {
        Dialog::ExtensionPermissions(id, ticket) => {
            let Some(a) = catalog.installed.get(id) else { return true };
            if a.pending != Some(*ticket) {
                return true;
            }
            let body = rect(x, top, w, y - top - 12.);
            v.mark(ui, "extension-permissions", body);
            ui.in_rect(("permissions", id, ticket), body, |ui| {
                ScrollArea::new().id("permissions").show(ui, |ui| {
                    let mut paragraph = |s: &str, style: Text, color: Color| {
                        let layout = v.wrapped(ui, s, style, w - 12., 256);
                        let at = ui.allocate(vec2(w - 12., layout.size.y + 4.)).min;
                        ui.painter().text(at, &layout, color);
                    };
                    paragraph(&format!("{} · {}", a.name, a.version), Text::BodyBold, DARK.text);
                    paragraph(id, Text::Small, DARK.subdued);
                    if a.permissions.is_empty() {
                        paragraph(t("No permissions requested."), Text::Body, DARK.text);
                    }
                    for p in &a.permissions {
                        let prefix = if a.granted.contains(p) { t("Allowed") } else { t("Requested") };
                        paragraph(&format!("{prefix} · {}", permission(p)), Text::Small, DARK.text);
                    }
                    paragraph(t("Only allow extensions you trust."), Text::SmallBold, DARK.subdued);
                });
            });
            (t("Allow this extension?"), t("Allow"))
        }
        Dialog::InstallExtension => {
            if fresh {
                v.local.extensions.path.clear();
            }
            line(ui, v, rect(x, top, w, 24.), t("Folder, manifest.json or main script"), Text::SmallBold, DARK.text);
            let field = rect(x, top + 30., w, 40.);
            let mut path = std::mem::take(&mut v.local.extensions.path);
            let hint = t("Paste a local path");
            let response = widgets::field(ui, v, "extension-path", field, &mut path, hint, widgets::Field::Text);
            v.local.extensions.path = path;
            if fresh {
                ui.ctx.set_focus(Some(response.id));
            }
            v.mark(ui, "extension-path", field);
            let words = t("gravify runs the files in this folder and reloads changes.");
            let words = v.wrapped(ui, words, Text::Small, w, 2);
            ui.painter().text(vec2(x, top + 79.), &words, DARK.subdued);
            (t("Install an extension"), t("Install"))
        }
        Dialog::RemoveExtension(id) => {
            let Some(a) = catalog.installed.get(id) else { return true };
            line(ui, v, rect(x, top, w, 32.), &a.name, Text::BodyBold, DARK.text);
            line(
                ui,
                v,
                rect(x, top + 36., w, 32.),
                t("This stops the extension and keeps its source files."),
                Text::Small,
                DARK.subdued,
            );
            (t("Remove extension?"), t("Remove"))
        }
        _ => return true,
    };
    v.write(ui, r.min + vec2(24., 24.), title, Text::TitleSmall, DARK.text);
    let right = r.max.x - 24. - widgets::button_size(ui, v, confirm, Fill::Green, Size::Small).x;
    let left = right - 32. - widgets::button_size(ui, v, t("Cancel"), Fill::Plain, Size::Small).x;
    cancel |= button(ui, v, vec2(left, y), "extension-cancel", t("Cancel"), Fill::Plain);
    let accept = button(ui, v, vec2(right, y), "extension-confirm", confirm, Fill::Green) && !cancel;
    if !ui.enabled || !(cancel || accept) {
        return false;
    }
    match d {
        Dialog::ExtensionPermissions(id, ticket) => {
            if v.local.extensions.post(Request::Consent { id: id.clone(), ticket: *ticket, allow: accept }) {
                v.local.extensions.answered = Some(*ticket);
                true
            } else {
                false
            }
        }
        Dialog::InstallExtension if accept => {
            let path = v.local.extensions.path.trim().trim_matches('"').to_owned();
            !path.is_empty() && v.local.extensions.post(Request::Install(path.into()))
        }
        Dialog::RemoveExtension(id) if accept => v.local.extensions.post(Request::Remove(id.clone())),
        _ => true,
    }
}
