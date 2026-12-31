//! Document PiP surface. The host owns the always-on-top window and video texture.
use crate::motion::{self, Curve};
use crate::pages::lyrics::{self, Format};
use crate::panel::{song, VideoSource};
use crate::singing;
use crate::theme::{self, Text, DARK, ELEVATED, GREEN, OVER_MEDIA};
use crate::widgets::{self, Shape, Song};
use crate::words::{put, t};
use crate::{Icon, View, WindowRequest};
use gravify_model::{PlaylistItemContent, UriKind};
use gravify_state::miniplayer::{Layout, Miniplayer as State};
use gravify_state::{Action, Command, PlayingKind, Query};
use rust_glass::{input::Key, prelude::*, still::Place};

mod controls;
use controls::{button, progress, transport};

/// Size in logical pixels. The video flag includes mixed-media episodes.
pub fn initial_size(episode: bool, video: bool) -> Vec2 {
    vec2(if episode && video { 425.0 } else { 300.0 }, 300.0)
}

/// Opens or closes the settings. With the keyboard the focus goes in with them and back to their button.
fn turn_settings(ctx: &mut Context, state: &mut State, keys: bool) {
    state.settings ^= true;
    ctx.set_focus(None);
    ctx.set(focus_wanted(), keys);
    ctx.request_repaint();
}

fn focus_wanted() -> Id {
    Id::new("miniplayer focus")
}

/// A standalone root. Call with the second window's context and the current player view.
pub fn draw(ctx: &mut Context, v: &mut View) {
    let key = Id::new("miniplayer");
    let mut state = std::mem::take(&mut v.local.miniplayer);
    if ctx.input.take_key(Key::Char('?')) || (ctx.input.modifiers.shift && ctx.input.take_key(Key::Char('/'))) {
        turn_settings(ctx, &mut state, true);
    }
    if state.settings && ctx.input.take_key(Key::Escape) {
        let keys = ctx.key_focus().is_some();
        turn_settings(ctx, &mut state, keys);
    }
    // It stands on a color of the cover, where the colors of a theme could be hard to read.
    let _cover = (!theme::is_original()).then(|| theme::enter(theme::Region::Media));
    region(ctx, "miniplayer", ctx.screen, |ui| {
        let a = ui.available();
        v.mark(ui, "document-pip-hover-element", a);
        let p = &v.app.player;
        let now = p.playing.as_deref();
        let color = now.and_then(|n| match &n.item {
            PlaylistItemContent::Track(t) => t.color,
            PlaylistItemContent::Episode(e) => e.color,
        });
        let bg = theme::pip_background(if state.plain { None } else { color });
        ui.painter().fill(a, 0.0, bg);
        if state.plain || color.is_none() {
            let span = a.height() * if a.height() > 170.0 { 0.2135 } else { 0.7006 };
            ui.painter().gradient(rect(a.min.x, a.min.y, a.width(), span), 0.0, *theme::PIP_HEADER, bg, vec2(0.0, 1.0));
        }
        let video = now.is_some_and(|n| n.kind == PlayingKind::Video);
        if state.settings {
            settings(ui, v, &mut state, a);
            caption(ui, v, &mut state, a);
            return;
        }
        let mut content = a;
        if let Some(device) = p.devices.iter().find(|d| !d.local && (d.active || d.connecting)) {
            content.max.y -= 16.0;
            let bar = rect(a.min.x, content.max.y, a.width(), 16.0);
            ui.painter().fill(bar, 0.0, *GREEN);
            let label = put(if device.connecting { "Connecting to {0}" } else { "Playing on {0}" }, &device.name);
            let text = v.fit(ui, &label, Text::MarginalBold, bar.width() - 30.0);
            ui.painter().icon(
                bar.center() - vec2(text.size.x * 0.5 + 6.0, 0.0),
                12.0,
                Icon::Devices,
                theme::ACCENT.text,
            );
            ui.painter().text(bar.center() - text.size * 0.5 + vec2(8.0, 0.0), &text, theme::ACCENT.text);
            v.mark(ui, "desktop-connect-bar", bar);
        }
        let hover = ui.pointer_in(a) || ui.ctx.input.down || ui.ctx.input.key(Key::Tab) || ui.ctx.key_focus().is_some()
            // The button that gets the focus back has to be there for that.
            || ui.ctx.get::<bool>(focus_wanted());
        let (duration, curve) =
            if hover { (motion::PIP_ENTER_MS, Curve::ENTER) } else { (motion::PIP_EXIT_MS, Curve::EASE) };
        let alpha = motion::fade(ui.ctx, key.with("controls"), hover, duration, curve);
        if let Some(now) = now {
            let item = song(&now.item);
            let ad = now.kind == PlayingKind::Ad;
            let talk = item.uri.kind() == UriKind::Episode;
            let layout = state.layout(a.height(), ad);
            let strip = layout == Layout::Strip;
            let compact = strip || layout == Layout::Compact;
            let queue = layout == Layout::Queue;
            let (cover, info, controls) = if strip {
                strip_layout(ui, v, &mut state, content)
            } else if compact {
                let inner = content.shrink(8.0);
                let side = (inner.height() - 60.0).max(32.0);
                let x = inner.min.x + side + 12.0;
                (
                    rect(inner.min.x, inner.min.y, side, side),
                    rect(x, inner.min.y, (inner.max.x - x).max(1.0), side),
                    rect(inner.min.x, inner.max.y - 52.0, inner.width(), 52.0),
                )
            } else {
                let h = if queue { (content.width() - 6.0).min(260.0) } else { content.height() - 64.0 };
                let area = rect(content.min.x, content.min.y, content.width(), h);
                let info = rect(content.min.x + 12.0, area.max.y, content.width() - 24.0, 64.0);
                if queue {
                    upcoming(ui, v, rect(content.min.x, info.max.y, content.width(), content.max.y - info.max.y));
                }
                (area, info, rect(area.min.x + 6.0, area.max.y - 52.0, area.width() - 12.0, 52.0))
            };
            let lines = state.lyrics && !compact && !ad && !talk && !video;
            let song = Id::new(item.uri.as_str());
            // The window has just opened: the cover grows a little and the song follows.
            let small = crate::touch::about(cover.center(), motion::PIP_ARRIVE_FROM);
            let below = Place { scale: 1., offset: vec2(0., 8.) };
            crate::touch::swap(ui, key.with("song"), song, vec2(12., 0.), |ui| {
                crate::touch::arrive(ui, key.with("cover arrives"), small, 0., |ui| {
                    if lines {
                        let mut lines_ui =
                            Ui::new(ui.ctx, ui.layer, key.with("lyrics"), cover.shrink2(vec2(16.0, 0.0)));
                        lines_ui.clip = cover;
                        if v.app.settings.classic_lyrics {
                            lyrics::page(&mut lines_ui, v, Format::Card);
                        } else {
                            let _cover = theme::enter(theme::Region::Media);
                            let track = now.item.as_track();
                            let (bg, ink, _) =
                                track.map_or((DARK.base, DARK.text, DARK.subdued), |t| theme::lyric_colors(v.app, t));
                            lines_ui.painter().fill(cover, *theme::radius::PANEL, bg);
                            v.mark(&lines_ui, "lyrics-page", cover);
                            singing::page(&mut lines_ui, v, singing::Host::Mini, [bg, ink]);
                        }
                    } else {
                        media(ui, v, cover, item, video && !compact);
                    }
                });
                let mut info_item = item;
                if let PlaylistItemContent::Episode(e) = &now.item {
                    if e.is_chapter {
                        info_item.uri = e.show_uri.as_ref().unwrap_or(item.uri);
                    }
                }
                crate::touch::arrive(ui, key.with("song arrives"), below, motion::PIP_ARRIVE_LATER, |ui| {
                    metadata(ui, v, info, info_item, ad);
                });
            });
            let opacity = if compact { 1.0 } else { alpha };
            if opacity > 0.0 {
                ui.opacity = opacity;
                if !compact {
                    ui.painter().gradient(
                        controls,
                        *theme::radius::PANEL,
                        theme::PIP_OVERLAY[0],
                        theme::PIP_OVERLAY[1],
                        vec2(0.0, 1.0),
                    );
                }
                transport(ui, v, controls, ad, talk);
                if !strip {
                    progress(
                        ui,
                        v,
                        rect(controls.min.x + 8.0, controls.max.y - 16.0, controls.width() - 16.0, 12.0),
                        false,
                        ad,
                        state.rtl,
                    );
                }
                ui.opacity = 1.0;
            }
            if strip || opacity == 0.0 {
                progress(ui, v, rect(content.min.x, content.max.y - 10.0, content.width(), 10.0), true, ad, state.rtl);
            }
        } else {
            ui.painter().icon(content.center() - vec2(0.0, 12.0), 32.0, Icon::Music, DARK.subdued);
            let label = v.fit(ui, t("Nothing playing"), Text::SmallBold, content.width() - 16.0);
            ui.painter().text(content.center() + vec2(-label.size.x * 0.5, 12.0), &label, DARK.subdued);
            v.mark(ui, "document-pip-cover-art-placeholder", content);
        }
        if alpha > 0.0 {
            ui.opacity = alpha;
            caption(ui, v, &mut state, a);
        }
    });
    v.local.miniplayer = state;
}

fn strip_layout(ui: &mut Ui, v: &mut View, state: &mut State, a: Rect) -> (Rect, Rect, Rect) {
    let inner = a.shrink(8.0);
    let side = inner.height().min(inner.width() * 0.24).max(32.0);
    let cover = Rect::from_center_size(vec2(inner.min.x + side * 0.5, inner.center().y), Vec2::splat(side));
    let left = cover.max.x + 12.0;
    let max = (inner.max.x - left - 45.0).max(80.0);
    let mut width = state.split.unwrap_or((inner.width() * 0.48).min(292.0)).clamp(80.0, max);
    let mut x = inner.max.x - width;
    let divider = rect(x - 5.0, inner.min.y, 5.0, inner.height());
    let hit = ui.interact(ui.make_id("split"), divider, Sense::Drag);
    if hit.hovered || hit.held {
        ui.ctx.cursor = rust_glass::context::Cursor::ResizeHorizontal;
    }
    if hit.held {
        if let Some(at) = ui.ctx.input.pointer {
            width = (inner.max.x - at.x).clamp(80.0, max);
            state.split = Some(width);
            x = inner.max.x - width;
        }
    }
    let handle = rect(x - 5.0, inner.min.y, 5.0, inner.height());
    if hit.hovered || hit.held {
        ui.ctx.cursor = rust_glass::context::Cursor::ResizeHorizontal;
        ui.painter().fill(handle, 2.0, DARK.subdued);
    }
    v.mark(ui, "miniplayer-divider", handle);
    (
        cover,
        rect(left, inner.min.y, (x - left - 5.0).max(1.0), inner.height()),
        rect(x, inner.center().y - 16.0, width, 32.0),
    )
}

fn media(ui: &mut Ui, v: &mut View, area: Rect, item: Song, video: bool) {
    let mut playing = None;
    if video && v.app.online {
        let width = area.width().min(area.height() * 16.0 / 9.0);
        let frame = Rect::from_center_size(area.center(), vec2(width, width * 9.0 / 16.0));
        v.mark(ui, "video-player-document-pip", frame);
        let source = VideoSource::Item(item.uri.clone());
        if v.local.video.covers(ui.ctx, &source) {
            v.local.video.draw(ui, frame, source);
            return;
        }
        playing = Some((frame, source));
    }
    let side = area.width().min(area.height()).min(640.0);
    let cover = Rect::from_center_size(area.center(), Vec2::splat(side));
    widgets::picture(ui, v, cover, item.images, item.uri.kind(), Shape::Square(*theme::radius::PANEL));
    v.mark(ui, "document-pip-cover-art", cover);
    if let Some((frame, source)) = playing {
        v.local.video.draw(ui, frame, source);
    }
}

fn text_pair(ui: &mut Ui, v: &mut View, area: Rect, item: Song, ad: bool) {
    let title = v.fit(ui, item.title, Text::SmallBold, area.width());
    let by = if ad {
        t("Advertisement").into()
    } else if item.artists.is_empty() {
        item.by.to_owned()
    } else {
        item.artists.iter().map(|a| a.name.as_ref()).collect::<Vec<&str>>().join(", ")
    };
    let artist = v.fit(ui, &by, Text::Marginal, area.width());
    let at = vec2(area.min.x, area.center().y - (title.size.y + artist.size.y + 2.0) * 0.5);
    ui.painter().text(at, &title, DARK.text);
    ui.painter().text(at + vec2(0.0, title.size.y + 2.0), &artist, DARK.subdued);
}

fn metadata(ui: &mut Ui, v: &mut View, mut area: Rect, item: Song, ad: bool) {
    if !ad && area.width() >= 80.0 {
        v.act(Action::Want(Query::Saved([item.uri.clone()].into())));
        let saved = v.app.store.is_curated(item.uri);
        let label = if saved {
            "Add to playlist"
        } else if item.uri.kind() == UriKind::Episode {
            "Save to Your Episodes"
        } else {
            "Save to your Liked Songs"
        };
        let center = vec2(area.max.x - 16.0, area.center().y);
        if controls::save(ui, v, center, (item.uri, saved), t(label)) {
            v.act(Action::Curate(item.uri.clone()));
        }
        area.max.x -= 36.0;
    }
    text_pair(ui, v, area, item, ad);
    v.mark(ui, if ad { "miniplayer-ad" } else { "miniplayer-context" }, area);
}

fn upcoming(ui: &mut Ui, v: &mut View, a: Rect) {
    ui.painter().fill(a, 0.0, DARK.base);
    v.mark(ui, "miniplayer-queue", a);
    v.write(ui, a.min + vec2(12.0, 8.0), t("Queue"), Text::SmallBold, DARK.text);
    let list = rect(a.min.x, a.min.y + 32.0, a.width(), a.height() - 32.0);
    let mut rows = Ui::new(ui.ctx, ui.layer, Id::new("pip-queue"), list);
    rows.clip = list;
    rows.spacing = 0.0;
    let queue = &v.app.player.queue.upcoming;
    ScrollArea::new().id("upcoming").show_rows(&mut rows, 52.0, queue.len(), |ui, range| {
        ui.spacing = 0.0;
        for i in range {
            let row = &queue[i];
            let area = ui.allocate(vec2(ui.available_width(), 52.0)).shrink2(vec2(8.0, 0.0));
            let id = ui.make_id(&row.uid);
            if v.app.player.allowed.queue {
                ui.focusable(id);
            }
            let hit = ui.interact(id, area, if v.app.player.allowed.queue { Sense::Click } else { Sense::Hover });
            ui.ctx.pass_middle(id);
            let over = hit.hovered && v.app.player.allowed.queue;
            if over {
                ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
            }
            crate::hover::row(ui, Id::new("pip-queue"), area, over, *theme::radius::BASE, DARK.highlight);
            if hit.clicked && v.app.player.allowed.queue {
                v.act(Action::Player(Command::PlayQueued(row.uid.clone())));
            }
            let item = song(&row.item);
            widgets::picture(
                ui,
                v,
                rect(area.min.x + 4.0, area.min.y + 8.0, 36.0, 36.0),
                item.images,
                item.uri.kind(),
                Shape::Square(*theme::radius::BASE),
            );
            text_pair(ui, v, rect(area.min.x + 48.0, area.min.y, area.width() - 52.0, 52.0), item, false);
            ui.focus_ring(id, area, *theme::radius::BASE);
            if let Some(node) = ui.access(id, rust_glass::accessibility::Role::Button, area) {
                node.label = item.title.into();
                node.disabled = !v.app.player.allowed.queue;
            }
            v.mark(ui, "miniplayer-queue-item", area);
        }
    });
}

fn caption(ui: &mut Ui, v: &mut View, state: &mut State, a: Rect) {
    let bar = rect(a.min.x, a.min.y, a.width(), 26.0);
    ui.painter().fill(bar, 0.0, OVER_MEDIA.base);
    let drag = rect(bar.min.x, bar.min.y, (bar.width() - 84.0).max(1.0), bar.height());
    let hit = ui.interact(ui.make_id("pip-drag"), drag, Sense::Drag);
    if hit.pressed {
        v.window.push(WindowRequest::StartDrag);
    }
    v.mark(ui, "miniplayer-drag", drag);
    let center = vec2(bar.max.x - 13.0, bar.center().y);
    let audio = v
        .app
        .player
        .playing
        .as_ref()
        .is_some_and(|n| n.kind == PlayingKind::Audio && n.item.uri().kind() == UriKind::Track);
    if audio
        && !state.settings
        && a.height() > 170.0
        && button(ui, v, center - vec2(60.0, 0.0), "miniplayer-lyrics", Icon::Lyrics, t("Lyrics"), true, state.lyrics)
    {
        state.lyrics ^= true;
    }
    if button(
        ui,
        v,
        center - vec2(30.0, 0.0),
        "miniplayer-settings-button",
        Icon::Adjust,
        t("Miniplayer settings"),
        true,
        state.settings,
    ) {
        let keys = ui.ctx.key_focus().is_some();
        turn_settings(ui.ctx, state, keys);
    }
    if !state.settings && ui.ctx.take::<bool>(focus_wanted()) {
        ui.ctx.focus_with_keys(ui.make_id("miniplayer-settings-button"));
    }
    if button(ui, v, center, "miniplayer-close", Icon::Close, t("Close Miniplayer"), true, false) {
        v.window.push(WindowRequest::Miniplayer(false));
    }
}

fn settings(ui: &mut Ui, v: &mut View, state: &mut State, a: Rect) {
    let width = a.width().min(350.0);
    let panel = rect(a.center().x - width * 0.5, a.min.y + 26.0, width, (a.height() - 26.0).max(1.0));
    ui.painter().fill(panel, *theme::radius::PANEL, ELEVATED.base);
    v.mark(ui, "miniplayer-settings", panel);
    let mut body = Ui::new(ui.ctx, ui.layer, Id::new("pip-settings"), panel);
    body.clip = panel;
    ScrollArea::new().id("settings").show(&mut body, |ui| {
        ui.spacing = 0.0;
        let row = |ui: &mut Ui, h| ui.allocate(vec2(ui.available_width(), h)).shrink2(vec2(16.0, 0.0));
        let head = row(ui, 48.0);
        v.write(ui, head.min + vec2(0.0, 16.0), t("Miniplayer settings"), Text::BodyBold, DARK.text);
        for (id, label, on) in [
            ("miniplayer-background", t("Background color"), !state.plain),
            ("miniplayer-show-queue", t("Queue"), state.queue),
        ] {
            let r = row(ui, 44.0);
            let text = v.fit(ui, label, Text::Small, r.width() - 36.0);
            ui.painter().text(vec2(r.min.x, r.center().y - text.size.y * 0.5), &text, DARK.text);
            let right = vec2(r.max.x, r.center().y);
            if widgets::toggle(ui, v, id, right, on) {
                if id == "miniplayer-background" {
                    state.plain ^= true;
                } else {
                    state.queue ^= true;
                }
                ui.ctx.request_repaint();
            }
            ui.ctx.access_label(ui.make_id(id), label);
            if ui.ctx.take::<bool>(focus_wanted()) {
                ui.ctx.focus_with_keys(ui.make_id(id));
            }
            v.mark(ui, id, rect(right.x - 28.0, right.y - 8.0, 28.0, 16.0));
        }
        let r = row(ui, 60.0);
        let done = widgets::button(
            ui,
            v,
            "done",
            vec2(r.max.x - 68.0, r.min.y + 12.0),
            t("Done"),
            widgets::Fill::White,
            widgets::Size::Small,
        );
        v.mark(ui, "miniplayer-done", done.rect);
        if done.clicked {
            let keys = ui.ctx.key_focus().is_some();
            turn_settings(ui.ctx, state, keys);
        }
    });
}
