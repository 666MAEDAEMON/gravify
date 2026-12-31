//! The active Jam shares the queue, including its scroll position and focus scope.
use crate::{
    theme::{self, Text, DARK, ELEVATED, FRAME, GREEN},
    widgets::{self, Fill, Shape, Size},
    words::{put, t},
    Icon, View,
};
use gravify_model::{
    jam::{Member, Session, Tier, Token},
    Image, ImageSet, Uri, UriKind,
};
use gravify_state::{
    jam::{Intent, Prompt},
    Action, Command,
};
use qrcodegen::{QrCode, QrCodeEcc};
use rust_glass::prelude::*;

fn button(ui: &mut Ui, v: &mut View, at: Vec2, label: &'static str, mark: &'static str, fill: Fill) -> bool {
    let r = widgets::button(ui, v, mark, at, t(label), fill, Size::Small);
    v.mark(ui, mark, r.rect);
    r.clicked
}
fn name(m: &Member) -> &str {
    if m.anonymous || m.name.is_empty() {
        t("Guest")
    } else {
        &m.name
    }
}
fn face(ui: &mut Ui, v: &mut View, m: &Member, center: Vec2, d: f32) {
    let a = Rect::from_center_size(center, Vec2::splat(d));
    ui.painter().fill(a.expand(1.0), d, DARK.base);
    let images = m
        .image
        .as_ref()
        .filter(|_| !m.anonymous)
        .map(|url| ImageSet::from_vec(vec![Image::new(url.clone(), None, None)]))
        .unwrap_or_default();
    widgets::picture(ui, v, a, &images, UriKind::User, Shape::Round);
}
fn faces(ui: &mut Ui, v: &mut View, s: &Session, a: Rect, d: f32) {
    let mut x = a.min.x + d / 2.;
    for m in s.members.iter().take(3) {
        face(ui, v, m, vec2(x, a.center().y), d);
        x += d * 0.74;
    }
    if s.members.len() > 3 {
        let badge = Rect::from_center_size(vec2(x, a.center().y), Vec2::splat(d));
        ui.painter().fill(badge, d, ELEVATED.highlight);
        let label = v.fit(ui, &format!("+{}", s.members.len() - 3), Text::MarginalBold, d);
        ui.painter().text_centered(badge, &label, DARK.text, 1.);
    }
}
fn hit(ui: &mut Ui, v: &mut View, a: Rect, mark: &'static str, label: &str) -> bool {
    let id = ui.make_id(mark);
    ui.focusable(id);
    let r = ui.interact(id, a, Sense::Click);
    if r.hovered {
        ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
    }
    if let Some(n) = ui.access(id, rust_glass::accessibility::Role::Button, a) {
        n.label = label.into();
    }
    ui.focus_ring(id, a, 4.);
    v.mark(ui, mark, a);
    r.clicked
}

pub(crate) fn inline(ui: &mut Ui, v: &mut View, a: Rect, bar: bool) {
    let Some(s) = &v.app.jam.session else { return };
    let title = put("{0}’s Jam", s.owner().map_or(t("Guest"), name));
    let d = if bar { 18. } else { 24. };
    let w = d * (1.0 + 0.74 * (s.members.len().min(4).saturating_sub(1) as f32)) + 8.;
    let label = v.fit(ui, &title, Text::SmallBold, a.width() - w);
    let mut a = a;
    if bar {
        a.min.x = (a.max.x - w - label.size.x).max(a.min.x);
    }
    faces(ui, v, s, a, d);
    ui.painter().text(
        vec2(a.min.x + w, a.center().y - label.size.y / 2.),
        &label,
        if bar { theme::ACCENT.text } else { DARK.text },
    );
    if hit(ui, v, a, if bar { "connect-bar-jam" } else { "device-picker-jam" }, &title) {
        v.act(Action::Jam(Intent::Members(false)));
    }
}

struct Code {
    token: Token,
    size: i32,
    runs: Vec<(i32, i32, i32)>,
}
fn qr(ui: &mut Ui, v: &mut View, token: &Token, center: Vec2) {
    let key = ui.make_id("jam-qr");
    let old = ui.ctx.take::<Option<Code>>(key);
    let code = if let Some(old) = old.filter(|c| c.token == *token) {
        old
    } else {
        let Ok(qr) = QrCode::encode_text(&token.link(), QrCodeEcc::Low) else { return };
        let size = qr.size();
        let mut runs = vec![];
        for y in 0..size {
            let mut start = None;
            for x in 0..=size {
                if x < size && qr.get_module(x, y) {
                    start.get_or_insert(x);
                } else if let Some(first) = start.take() {
                    runs.push((first, y, x));
                }
            }
        }
        Code { token: token.clone(), size, runs }
    };
    // Cameras expect dark on light.
    let _plain = theme::enter(theme::Region::Original);
    let frame = Rect::from_center_size(center, Vec2::splat(124.));
    ui.painter().fill(frame, *theme::radius::PANEL, DARK.text);
    let origin = frame.min + Vec2::splat(12.);
    let ppp = ui.ctx.pixels_per_point;
    let snap = |start: f32, n: i32| ((start + n as f32 * 100. / code.size as f32) * ppp).round() / ppp;
    let mut painter = ui.painter();
    for &(x, y, end) in &code.runs {
        let (left, top) = (snap(origin.x, x), snap(origin.y, y));
        painter.fill(rect(left, top, snap(origin.x, end) - left, snap(origin.y, y + 1) - top), 0., *FRAME);
    }
    v.mark(ui, "jam-qr-code", frame);
    ui.ctx.set(key, Some(code));
}
fn switch(ui: &mut Ui, v: &mut View, id: &'static str, label: &'static str, on: bool, action: Intent) {
    let a = ui.allocate(vec2(ui.available_width(), 52.)).shrink2(vec2(16., 0.));
    let label = t(label);
    let text = v.wrapped(ui, label, Text::Small, a.width() - 40., 2);
    ui.painter().text(vec2(a.min.x, a.center().y - text.size.y / 2.), &text, DARK.text);
    let right = vec2(a.max.x, a.center().y);
    if ui.add_enabled(!v.app.jam.busy() && v.app.online, |ui| widgets::toggle(ui, v, id, right, on)) {
        v.act(Action::Jam(action));
    }
    ui.ctx.access_label(ui.make_id(id), label);
    v.mark(ui, id, rect(right.x - 28., right.y - 8., 28., 16.));
}
pub(crate) fn devices(ui: &mut Ui, v: &mut View) {
    if v.app.jam.session.is_some() {
        let a = ui.allocate(vec2(ui.available_width(), 44.)).shrink2(vec2(16., 0.));
        inline(ui, v, a, false);
    }
    if let Some(on) = v.app.jam.broadcast.enabled {
        switch(ui, v, "jam.broadcasting", "Auto-invite people nearby to a Jam", on, Intent::Broadcast(!on));
    }
    for n in v.app.jam.broadcast.nearby.iter() {
        if !v.app.online || v.app.jam.session.as_ref().is_some_and(|s| s.device == n.device) {
            continue;
        }
        let a = ui.allocate(vec2(ui.available_width(), 56.)).shrink2(vec2(16., 0.));
        ui.painter().icon(vec2(a.min.x + 12., a.center().y), 20., Icon::Jam, *GREEN);
        let text = v.fit(ui, &n.name, Text::SmallBold, a.width() - 38.);
        ui.painter().text(a.min + vec2(34., 8.), &text, DARK.text);
        v.write(ui, a.min + vec2(34., 28.), t("Join Jam"), Text::Small, DARK.subdued);
        let clicked = ui.in_rect(&n.device, a, |ui| hit(ui, v, a, "jam-nearby", &n.name));
        if clicked {
            v.act(Action::Jam(Intent::Nearby(n.clone())));
        }
    }
}
pub(crate) fn header(ui: &mut Ui, v: &mut View) {
    let Some(s) = &v.app.jam.session else { return };
    let width = ui.available_width();
    let a = ui.allocate(vec2(width, 56.)).shrink2(vec2(16., 0.));
    let has_link = s.capabilities.invite && s.token.is_some();
    faces(ui, v, s, a, 32.);
    if hit(
        ui,
        v,
        rect(a.min.x, a.min.y, a.width() - if has_link { 90. } else { 0. }, a.height()),
        "jam-avatars",
        t("In this Jam"),
    ) {
        v.act(Action::Jam(Intent::Members(true)));
    }
    if has_link && button(ui, v, vec2(a.max.x - 74., a.min.y + 12.), "Invite", "jam-invite", Fill::Outline) {
        v.act(Action::Jam(Intent::Invite));
    }
    if let Some(token) = s.token.as_ref().filter(|_| has_link && v.app.jam.invite) {
        let card = ui.allocate(vec2(width, 192.)).shrink2(vec2(16., 0.));
        ui.painter().fill(card, *theme::radius::PANEL, ELEVATED.base);
        if card.intersects(&ui.clip) {
            qr(ui, v, token, vec2(card.center().x, card.min.y + 74.));
            if button(ui, v, vec2(card.center().x - 46., card.max.y - 44.), "Copy link", "jam-copy", Fill::White) {
                v.act(Action::Jam(Intent::Copy));
            }
        }
    }
    if s.capabilities.manage {
        switch(
            ui,
            v,
            "queueOnlyMode",
            "Let others change what's playing",
            !s.queue_only,
            Intent::QueueOnly(!s.queue_only),
        );
        if let Some(on) = s.volume {
            switch(ui, v, "participantVolumeControl", "Let others change the volume", on, Intent::Volume(!on));
        }
    }
    let foot = ui.allocate(vec2(width, 48.));
    let (label, prompt) = if s.host { ("End", Prompt::End) } else { ("Leave Jam", Prompt::Leave) };
    if button(ui, v, foot.min + vec2(16., 8.), label, "jam-end", Fill::Outline) {
        v.act(Action::Jam(Intent::Ask(prompt)));
    }
}
pub(crate) fn participants(ui: &mut Ui, v: &mut View) {
    let Some(s) = &v.app.jam.session else { return };
    let width = ui.available_width();
    let top = ui.allocate(vec2(width, 60.));
    let back = widgets::icon_button(
        ui,
        v,
        "queue-back",
        top.min + vec2(28., 30.),
        Icon::ChevronLeft,
        16.,
        false,
        true,
        t("Back"),
    );
    v.mark(ui, "jam-back", back.rect);
    if back.clicked {
        v.act(Action::Jam(Intent::Members(false)));
    }
    v.write(ui, top.min + vec2(52., 20.), t("In this Jam"), Text::BodyBold, DARK.text);
    ScrollArea::new().id("jam-participants").show(ui, |ui| {
        ui.spacing = 0.;
        let description =
            v.wrapped(ui, t("Listen and add songs together in real time, from anywhere."), Text::Small, width - 32., 3);
        let a = ui.allocate(vec2(width, description.size.y + 16.));
        ui.painter().text(a.min + vec2(16., 0.), &description, DARK.subdued);
        if s.capabilities.invite && s.token.is_some() {
            let a = ui.allocate(vec2(width, 48.));
            if button(ui, v, a.min + vec2(16., 0.), "Invite", "jam-copy", Fill::White) {
                v.act(Action::Jam(Intent::Copy));
            }
        }
        let area = ui.allocate(vec2(width, 56. * s.members.len() as f32));
        let first = ((ui.clip.min.y - area.min.y) / 56.) as usize;
        let end = (((ui.clip.max.y - area.min.y) / 56.).ceil() as usize).min(s.members.len());
        for i in first..end {
            let m = &s.members[i];
            let a = rect(area.min.x + 12., area.min.y + i as f32 * 56., width - 24., 56.);
            let id = ui.make_id(("member", &m.id));
            let clickable = !m.anonymous && !m.username.is_empty();
            if clickable {
                ui.focusable(id);
            }
            let r = ui.interact(
                id,
                rect(a.min.x, a.min.y, a.width() - 40., 56.),
                if clickable { Sense::Click } else { Sense::Hover },
            );
            v.mark(ui, "jam-member", r.rect);
            if r.hovered {
                ui.painter().fill(a, 4., DARK.highlight);
            }
            face(ui, v, m, vec2(a.min.x + 22., a.center().y), 40.);
            let text = v.fit(ui, name(m), Text::SmallBold, a.width() - 94.);
            let host = m.id == s.owner;
            ui.painter().text(a.min + vec2(54., if host { 9. } else { 18. }), &text, DARK.text);
            if host {
                v.write(ui, a.min + vec2(54., 28.), t("Host"), Text::Marginal, DARK.subdued);
            }
            if clickable {
                let uri = Uri::user(&m.username);
                v.menu_on(ui, &r, &uri, name(m), None);
                if r.clicked {
                    v.act(Action::Open(uri));
                }
            }
            if s.capabilities.remove && !host && !m.current {
                let remove = widgets::icon_button(
                    ui,
                    v,
                    ("remove", &m.id),
                    vec2(a.max.x - 18., a.center().y),
                    Icon::MinusCircle,
                    16.,
                    false,
                    !v.app.jam.busy(),
                    &put("Remove {0} from this Jam", name(m)),
                );
                v.mark(ui, "jam-remove", remove.rect);
                if remove.clicked {
                    v.act(Action::Jam(Intent::Ask(Prompt::Remove(m.id.clone()))));
                }
            }
        }
        if s.capabilities.remove && s.members.len() > 1 {
            let a = ui.allocate(vec2(width, 56.));
            if button(ui, v, a.min + vec2(16., 12.), "Remove all guests", "jam-remove-all", Fill::White) {
                v.act(Action::Jam(Intent::RemoveAll));
            }
        }
        let footer = ui.allocate(vec2(width, 72.));
        let text = v.wrapped(
            ui,
            t("People in the Jam can see your username and profile picture."),
            Text::Marginal,
            width - 32.,
            3,
        );
        ui.painter().text(footer.min + vec2(16., 8.), &text, DARK.subdued);
    });
}
pub(crate) fn prompt(ui: &mut Ui, v: &mut View, a: Rect, prompt: &Prompt) {
    let jam = &v.app.jam;
    let host = jam.preview.as_ref().and_then(|s| s.owner()).map_or(t("Guest"), name);
    let mut at = a.min + Vec2::splat(28.);
    let mut confirm = t("Got it");
    let mut cancel = false;
    let mut body = t("");
    let title = match prompt {
        Prompt::Join => {
            if let Some(s) = &jam.preview {
                faces(ui, v, s, rect(at.x, at.y, 160., 56.), 52.);
            }
            at.y += 72.;
            cancel = true;
            confirm = if jam.remote && jam.tier == Tier::Free { t("Explore Premium") } else { t("Join") };
            put("Join {0}’s Jam", host)
        }
        Prompt::Joined => {
            body = t("You can play specific tracks, add to the Queue, and reorder songs while in the Jam.");
            put("You're now sharing control of {0}'s Jam", host)
        }
        Prompt::End => {
            cancel = true;
            confirm = t("End Jam");
            body = t("You'll no longer be listening together.");
            t("Are you sure you want to end the Jam for everyone?").into()
        }
        Prompt::Leave => {
            cancel = true;
            confirm = t("Leave Jam");
            body = t("You'll no longer be listening together, and your Queue will be cleared.");
            t("Are you sure you want to leave the Jam?").into()
        }
        Prompt::Remove(id) => {
            cancel = true;
            confirm = t("Remove");
            let guest =
                jam.session.as_ref().and_then(|s| s.members.iter().find(|m| m.id == *id)).map_or(t("Guest"), name);
            put("Are you sure you want to remove {0} from the Jam?", guest)
        }
        Prompt::Ended => {
            body = t("You're no longer listening together, and the Queue has been cleared.");
            t("The host has ended the Jam").into()
        }
        Prompt::Full => {
            body = t("This Jam has the max amount of listeners right now. Try joining later, or start your own Jam.");
            t("This Jam is full").into()
        }
        Prompt::Error => {
            body = t("Wait a moment and try again.");
            t("Something went wrong").into()
        }
    };
    let title = v.wrapped(ui, &title, Text::TitleSmall, a.width() - 86., 2);
    ui.painter().text(at, &title, DARK.text);
    at.y += title.size.y + 12.;
    if *prompt == Prompt::Join {
        for remote in [true, false] {
            let option = rect(at.x, at.y, a.width() - 56., 72.);
            let mark = if remote { "jam-remote" } else { "jam-in-person" };
            let label =
                if remote { t("Continue on this computer").to_owned() } else { put("Play from {0}’s speaker", host) };
            if hit(ui, v, option, mark, &label) {
                v.act(Action::Jam(Intent::Mode(remote)));
            }
            let selected = jam.remote == remote;
            let dot = rect(at.x, at.y + 20., 18., 18.);
            ui.painter().stroke(dot, 9., 2., if selected { *GREEN } else { DARK.subdued });
            if selected {
                ui.painter().fill(dot.shrink(4.), 5., *GREEN);
            }
            let text = v.fit(ui, &label, Text::BodyBold, option.width() - 36.);
            ui.painter().text(at + vec2(32., 6.), &text, DARK.text);
            let sub =
                if remote { t("Choose if you're joining remotely") } else { t("Choose if you're joining in person") };
            v.write(ui, at + vec2(32., 30.), sub, Text::Small, DARK.subdued);
            if remote && jam.tier == Tier::Free {
                v.write(ui, at + vec2(option.width() - 68., 30.), t("Premium"), Text::MarginalBold, *GREEN);
            }
            at.y += 72.;
        }
        body=t("People in the Jam will see your username, profile picture, and suggested songs based on your taste profile.");
    }
    let text = v.wrapped(ui, body, Text::Small, a.width() - 56., 3);
    ui.painter().text(at, &text, DARK.subdued);
    let x = a.max.x - 60. - v.text(ui, confirm, Text::SmallBold).size.x;
    let y = a.max.y - 56.;
    let fill = match prompt {
        Prompt::End | Prompt::Leave | Prompt::Remove(_) => Fill::Negative,
        Prompt::Join => Fill::Green,
        _ => Fill::White,
    };
    let submit = ui.add_enabled(!jam.busy(), |ui| button(ui, v, vec2(x, y), confirm, "jam-modal-confirm-button", fill));
    if submit {
        v.act(if cancel { Action::Jam(Intent::Confirm) } else { Action::ShowDialog(None) });
    }
    if cancel {
        let speaker = jam.nearby.as_ref().filter(|n| n.speaker && *prompt == Prompt::Join);
        let label = if speaker.is_some() {
            t("Take over this speaker")
        } else if *prompt == Prompt::Join {
            t("Not now")
        } else {
            t("Cancel")
        };
        let dx = v.text(ui, label, Text::SmallBold).size.x + 24.;
        if button(ui, v, vec2(x - dx, y), label, "jam-modal-cancel", Fill::Plain) {
            if let Some(n) = speaker {
                v.act(Action::Player(Command::TransferTo { device: n.device.clone(), play: None }));
            }
            v.act(Action::ShowDialog(None));
        }
    }
}
