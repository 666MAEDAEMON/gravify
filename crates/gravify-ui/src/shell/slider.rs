//! Sliders in the player have different commit rules. A seek is a preview until release.
use super::{hit, ink};
use crate::Icon;
use crate::{
    motion::shell::VOLUME,
    theme::{Text, DARK},
    widgets::{eye::Line, Slider},
    words::{clock, t},
    View,
};
use gravify_state::Action;
use rust_glass::{input::Key, prelude::*};
use std::time::Duration;

pub(crate) fn volume(ui: &mut Ui, v: &mut View, area: Rect) -> Response {
    let vol = v.app.player.volume.get();
    let enabled = vol.is_some();
    let value = vol.unwrap_or(1.0);
    let icon = if value == 0.0 {
        Icon::VolumeOff
    } else if value < 1.0 / 3.0 {
        Icon::VolumeLow
    } else if value < 2.0 / 3.0 {
        Icon::VolumeMedium
    } else {
        Icon::VolumeHigh
    };
    let mute = rect(area.min.x, area.min.y, 32.0, 32.0);
    let b = hit(ui, v, "volume-bar-toggle-mute-button", mute, enabled, t(if value == 0.0 { "Unmute" } else { "Mute" }));
    ui.painter().icon(mute.center(), 16.0, icon, ink(&b, false, enabled));
    if b.clicked {
        v.act(Action::ToggleMute);
    }
    v.mark(ui, "volume-bar", area);
    let rail = rect(mute.max.x, area.center().y - 6.0, (area.width() - 32.0).max(1.0), 12.0);
    let id = ui.make_id("volume");
    let slide =
        Slider { label: t("Change volume"), value: value.into(), max: 1., step: 0.1, enabled, highlight: b.hovered }
            .draw(ui, v, id, rail);
    v.mark(ui, "volume-slider", rail);
    if enabled {
        if ui.pointer_in(area) && !ui.ctx.input.modifiers.ctrl {
            let d = ui.ctx.input.scroll;
            let delta = if d.y.abs() > d.x.abs() { d.y } else { d.x };
            if delta != 0.0 {
                // A line-wheel notch is 100 points in rust-glass.
                v.act(Action::WheelVolume(if ui.ctx.input.scroll_precise { delta } else { delta * 1.2 }));
                ui.ctx.input.scroll = Vec2::ZERO;
            }
        }
        if let Some(to) = slide.keyboard {
            v.act(Action::SetVolume(to as f32));
        }
        if let Some(to) = slide.preview {
            let r = slide.response;
            let shown = to as f32;
            let last = ui.ctx.get::<f64>(id.with("last"));
            let wait = last + VOLUME - ui.ctx.time;
            if shown != value && (r.pressed || r.released || wait <= 0.0) {
                ui.ctx.set(id.with("last"), ui.ctx.time);
                v.act(Action::SetVolume(shown));
            } else if shown != value && wait > 0. {
                ui.ctx.request_repaint_after(Duration::from_secs_f64(wait));
            }
        }
    }
    slide.response
}

fn chapter_count(width: f32) -> usize {
    if width < 280.0 {
        0
    } else if width <= 300.0 {
        15
    } else if width <= 350.0 {
        25
    } else if width <= 420.0 {
        35
    } else if width <= 500.0 {
        45
    } else {
        49
    }
}

fn chapters(ui: &mut Ui, v: &mut View, area: Rect, can_seek: bool) {
    let p = &v.app.player;
    let Some(uri) = p.playing.as_ref().map(|i| i.item.uri()).filter(|u| u.kind() == gravify_model::UriKind::Episode)
    else {
        return;
    };
    v.act(Action::Want(gravify_state::Query::NowPlaying(uri.clone())));
    let Some(extra) = v.app.store.now_playing.view(uri).ready() else { return };
    let chapters = &extra.chapters;
    if chapters.is_empty() || chapters.len() > chapter_count(area.width()) {
        return;
    }
    let group = ui.make_id("chapters");
    // A chapter shorter than 2 % has no mark, and the arrows pass over it.
    let drawn = |i: usize| {
        let end = chapters.get(i + 1).map_or(p.duration_ms, |c| c.start_ms);
        chapters[i].start_ms < p.duration_ms && end.saturating_sub(chapters[i].start_ms) >= p.duration_ms / 50
    };
    let selected = Some(ui.ctx.get::<usize>(group)).filter(|&i| i < chapters.len() && drawn(i));
    let Some(mut selected) = selected.or_else(|| (0..chapters.len()).find(|&i| drawn(i))) else { return };
    for (i, chapter) in chapters.iter().enumerate().filter(|(i, _)| drawn(*i)) {
        let x = area.min.x + area.width() * chapter.start_ms as f32 / p.duration_ms as f32;
        let mark = rect(x - 1.5, area.center().y - 4.0, 3.0, 8.0);
        let id = group.with(i);
        if can_seek && i == selected {
            ui.focusable(id);
        }
        let r = ui.interact(id, mark.expand(1.0), if can_seek { Sense::Click } else { Sense::Hover });
        if r.hovered || ui.ctx.shows_focus(id) {
            let end = chapters.get(i + 1).map_or(p.duration_ms, |c| c.start_ms.min(p.duration_ms));
            let right = area.min.x + area.width() * end as f32 / p.duration_ms as f32;
            let pos = area.min.x + area.width() * p.position_ms(ui.ctx.time) as f32 / p.duration_ms as f32;
            let bar = rect(area.min.x, area.center().y - 2., area.width(), 4.);
            let preview = rect(x, bar.min.y, right - x, bar.height());
            let old = ui.clip;
            ui.clip = old.intersect(bar);
            ui.painter().fill(bar, 2., *crate::theme::shell::UNPLAYED);
            ui.painter().fill(preview, 2., DARK.subdued);
            ui.painter().fill(rect(bar.min.x, bar.min.y, pos - bar.min.x, bar.height()), 2., *crate::theme::GREEN);
            ui.clip = old;
            v.mark(ui, "chapter-preview", preview);
        }
        ui.painter().fill(mark, 1.0, if r.hovered || r.focused { DARK.subdued } else { DARK.press });
        v.mark(ui, "chapter-marker", mark);
        v.tip(ui, &r, &format!("{} • {}", clock(chapter.start_ms), chapter.title));
        if can_seek && r.clicked {
            v.act(Action::Seek(chapter.start_ms));
            if !p.is_playing.get() {
                v.act(Action::TogglePlay);
            }
        }
        if can_seek && r.focused {
            let keys = &mut ui.ctx.input;
            if keys.take_key(Key::Up) || keys.take_key(Key::Left) {
                selected = (0..i).rev().find(|&i| drawn(i)).unwrap_or(i);
            }
            if keys.take_key(Key::Down) || keys.take_key(Key::Right) {
                selected = (i + 1..chapters.len()).find(|&i| drawn(i)).unwrap_or(i);
            }
            if selected != i {
                ui.ctx.set(group, selected);
                ui.ctx.focus_with_keys(group.with(selected));
            }
        }
    }
}

pub(super) fn progress(ui: &mut Ui, v: &mut View, row: Rect, talk: bool) {
    let line = Line::song(ui, v);
    let p = &v.app.player;
    let d = p.duration_ms;
    let valid = p.has_context() && d > 0;
    let can_seek = valid && p.allowed.seek;
    let side = 50.0_f32.min(row.width() * 0.22);
    // In a high row the line is as high as it leaves room for.
    let tall = (row.height() - 8.).max(12.);
    let width = (row.width() - side * 2. - 16.).max(1.);
    let area = rect(row.min.x + side + 8., row.center().y - tall / 2., width, tall);
    let id = ui.make_id("seek");
    let now = ui.ctx.time;
    let mut ms = p.position_ms(now);
    let slide = Slider {
        label: t("Change progress"),
        value: ms as f64,
        max: d as f64,
        step: if talk { 15000. } else { 5000. },
        enabled: can_seek,
        highlight: false,
    }
    .draw_line(ui, v, id, area, line);
    v.mark(ui, "playback-progressbar", area);
    if let Some(to) = slide.keyboard.filter(|_| can_seek) {
        v.act(Action::Seek(to as u64));
    }
    if let Some(to) = slide.preview {
        ms = to.round() as u64;
        if slide.response.released && can_seek {
            v.act(Action::Seek(ms));
        }
    } else if valid && ui.ctx.input.focused && p.next_second(now).is_some() {
        // Without the focus the handle goes on when the time does, once a second.
        // First whole millisecond that lands on the next physical pixel.
        let pixels = f64::from(area.width() * ui.ctx.pixels_per_point);
        let pixel = (ms as f64 * pixels / d as f64).floor() + 1.0;
        let next = (pixel * d as f64 / pixels).ceil() as u64;
        let mut wait = next.min(d).saturating_sub(ms).max(1);
        if v.app.panels.remaining {
            wait = wait.min((d - ms) % 1000 + 1);
        }
        ui.ctx.request_repaint_after(Duration::from_secs_f64(wait as f64 / 1000.0 / f64::from(p.speed.get())));
    }
    if valid && (slide.response.hovered || slide.response.held) && area.width() >= 280. {
        video_preview(ui, v, area);
    }
    if valid
        && talk
        && p.playing.as_ref().is_some_and(|s| {
            s.kind != gravify_state::PlayingKind::Ad
                && matches!(&s.item,gravify_model::PlaylistItemContent::Episode(e) if !e.is_chapter)
        })
    {
        chapters(ui, v, area, can_seek);
    }
    crate::extensions::song::on_line(ui, v, area, &slide.response);
    let elapsed = if valid { clock(ms) } else { t("-:--").into() };
    let duration = if !valid {
        t("-:--").into()
    } else if v.app.panels.remaining {
        format!("-{}", clock(d.saturating_sub(ms)))
    } else {
        clock(d)
    };
    let a = rect(row.min.x, row.min.y, side, row.height());
    let b = rect(row.max.x - side, row.min.y, side, row.height());
    if let Some(node) = ui.ctx.access_edit(id) {
        node.value = Some(format!("{elapsed} / {}", clock(d)));
    }
    let e = v.figures(ui, &elapsed, Text::Marginal);
    let total = v.figures(ui, &duration, Text::Marginal);
    ui.painter().text(vec2(a.max.x - e.size.x, a.center().y - e.size.y / 2.0), &e, DARK.subdued);
    ui.painter().text(vec2(b.min.x, b.center().y - total.size.y / 2.0), &total, DARK.subdued);
    v.mark(ui, "playback-position", a);
    v.mark_label("playback-position", &elapsed, Text::Marginal, DARK.subdued);
    if hit(ui, v, "playback-duration", b, valid, "").clicked {
        v.act(Action::ToggleRemaining);
    }
    v.mark_label("playback-duration", &duration, Text::Marginal, DARK.subdued);
}

fn video_preview(ui: &mut Ui, v: &mut View, area: Rect) {
    let p = &v.app.player;
    let Some(item) = p.playing.as_ref().filter(|i| i.kind == gravify_state::PlayingKind::Video) else { return };
    let Some(pointer) = ui.ctx.input.pointer else { return };
    let x = pointer.x.clamp(area.min.x, area.max.x);
    let time = (p.duration_ms as f64 * f64::from((x - area.min.x) / area.width())).round() as u64;
    let uri = item.item.uri();
    let id = ui.make_id(("thumbnail-preview", uri));
    let mut last = ui.ctx.get::<Option<(f64, u64)>>(id);
    if let Some((at, ms)) = last {
        let left = at + crate::motion::shell::VIDEO_PREVIEW - ui.ctx.time;
        if left <= 0. {
            last = None;
        } else if ms != time {
            ui.ctx.request_repaint_after(Duration::from_secs_f64(left));
        }
    }
    let request = last.unwrap_or((ui.ctx.time, time));
    ui.ctx.set(id, Some(request));
    v.local.video.preview_wanted = Some((uri.clone(), request.1));
    let screen = ui.ctx.screen;
    let layer = ui.ctx.layer(id, Order::Tooltip);
    let _page = crate::theme::enter(crate::theme::Region::Page);
    let ui = &mut Ui::new(ui.ctx, layer, id, screen);
    let frame = rect(x - 85., area.min.y - 108., 170., 96.).clamp_inside(screen.shrink(8.));
    ui.painter().fill(frame, 4., DARK.base);
    if let Some((_, _, image)) = v.local.video.preview.as_ref().filter(|(u, t, _)| u == uri && *t == request.1) {
        ui.painter().image(frame, 4., *image, rect(0., 0., 1., 1.), Color::WHITE);
    }
    let text = v.figures(ui, &clock(request.1), Text::Marginal);
    let caption = rect(frame.min.x, frame.max.y - 20., frame.width(), 20.);
    ui.painter().fill(caption, 0., crate::theme::OVER_MEDIA.base);
    ui.painter().text_centered(caption, &text, crate::theme::OVER_MEDIA.text, 1.);
    v.mark(ui, "thumbnail-preview", frame);
}
