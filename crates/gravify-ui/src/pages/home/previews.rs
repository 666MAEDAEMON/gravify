//! The silent preview of a card under the pointer. It never starts or resumes the player, and it has no button: the one
//! of the official client is there for the sound, and gravify plays none here.
use super::*;
use crate::panel::VideoSource;
use gravify_model::Uri;

#[derive(Default)]
pub(super) struct Preview {
    active: Option<Uri>,
    since: f64,
    hovered: Option<Uri>,
}

pub(super) fn finish(v: &mut View) {
    if v.local.feed_preview.is_none() {
        v.local.home.preview.active = None;
    }
}

pub(super) fn control(ui: &mut Ui, v: &mut View, card: &EntityCard, art: Rect, inner: Rect, id: Id) {
    let entry = v.app.store.home_previews.view(&card.uri).ready().and_then(|items| items.first());
    let episode = card.episode.as_deref().filter(|e| e.playable && !e.is_chapter);
    if !v.app.online
        || !discover::playable(card)
        || (episode.is_none() && entry.is_none_or(|it| it.canvas_url.is_none()))
    {
        return;
    }
    let visible = inner.intersect(ui.clip).height() >= inner.height() * 0.5;
    let enabled = visible && ui.ctx.input.focused && !v.app.player.is_playing.get() && v.app.dialog.is_none();
    let mut state = std::mem::take(&mut v.local.home.preview);
    let over = ui.pointer_in(art);
    v.mark(ui, "feed-preview", art);
    let enter = over && state.hovered.as_ref() != Some(&card.uri);
    if over {
        state.hovered = Some(card.uri.clone());
    } else if state.hovered.as_ref() == Some(&card.uri) {
        state.hovered = None;
    }
    let active = state.active.as_ref() == Some(&card.uri);
    if active && (!enabled || !over) {
        state.active = None;
        ui.ctx.request_repaint();
    } else if !active && enabled && enter {
        state.active = Some(card.uri.clone());
        state.since = ui.ctx.time;
        ui.ctx.request_repaint();
    }
    let active = state.active.as_ref() == Some(&card.uri);
    let opacity = fade(ui.ctx, id.with("wave"), active, motion::FEED_FADE_MS, Curve::EASE_OUT);
    if active {
        let uri = entry.map_or(&card.uri, |e| &e.uri);
        v.local.feed_preview = Some(uri.clone());
        let position = ((ui.ctx.time - state.since) * 1000.) as u64;
        if v.app.plays_clips() && !ui.ctx.theme.reduce_motion {
            if let Some(url) = entry.and_then(|e| e.canvas_url.as_ref()) {
                v.local.video.animate_while_paused = true;
                v.local.video.draw_portrait(ui, art, VideoSource::Canvas(url.clone()));
            } else if episode.is_some_and(|e| e.is_video) {
                v.local.video.draw_on_cover(ui, art, VideoSource::Item(card.uri.clone()));
            }
        }
        if episode.is_some() {
            v.act(Action::Want(Query::EpisodeSections(card.uri.clone())));
            transcript(ui, v, card, art, position);
        }
        v.mark(ui, "feed-preview-active", art);
    }
    if opacity > 0. {
        let strip = rect(art.min.x, art.max.y - 28., art.width(), 24.);
        let phase = if ui.ctx.theme.reduce_motion { 0. } else { (ui.ctx.time - state.since) as f32 };
        for n in 0..32 {
            let h = 4. + 16. * ((n as f32 * 1.72 + phase * 9.).sin() * (n as f32 * 0.68 + phase * 3.).cos()).abs();
            let w = strip.width() / 32.;
            let bar = rect(strip.min.x + n as f32 * w, strip.center().y - h / 2., w * 0.62, h);
            ui.painter().fill(bar, 1., theme::OVER_MEDIA.text.alpha(opacity));
        }
        v.mark(ui, "preview-waveform", strip);
        if active && !ui.ctx.theme.reduce_motion {
            ui.ctx.request_repaint_after(std::time::Duration::from_secs_f64(motion::FEED_FRAME));
        }
    }
    v.local.home.preview = state;
}

fn transcript(ui: &mut Ui, v: &mut View, card: &EntityCard, art: Rect, ms: u64) {
    let Some(parts) = v.app.store.episode_sections.view(&card.uri).ready() else { return };
    let bucket = ms / motion::FEED_WORD_MS;
    let mut words = String::new();
    let first = parts.transcript.partition_point(|p| p.start_ms.unwrap_or_default() / motion::FEED_WORD_MS < bucket);
    for line in &parts.transcript[first..] {
        let Some(start) = line.start_ms else { continue };
        if start / motion::FEED_WORD_MS > bucket {
            break;
        }
        if start / motion::FEED_WORD_MS == bucket {
            if !words.is_empty() {
                words.push(' ');
            }
            words.push_str(&line.text);
        }
    }
    if !words.is_empty() {
        let text = v.wrapped(ui, &words, Text::SmallBold, art.width() - 16., 3);
        let box_area = Rect::from_center_size(art.center(), vec2(art.width(), text.size.y + 8.));
        ui.painter().fill(box_area, *radius::BASE, theme::OVER_MEDIA.base);
        ui.painter().text_centered(box_area, &text, theme::OVER_MEDIA.text, 1.);
        v.mark(ui, "preview-transcript", box_area);
    }
    ui.ctx.request_repaint_after(std::time::Duration::from_millis(motion::FEED_WORD_MS - ms % motion::FEED_WORD_MS));
}
