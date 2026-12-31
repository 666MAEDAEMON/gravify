//! Episode deep links, description, read-along transcript and podcast chapters.
use super::{people_header as header, show};
use crate::theme::{radius, Text, DARK, GREEN, SCROLL_REST, TINTED};
use crate::words::{clock, t};
use crate::{
    widgets::{self, Header, TopBar},
    View,
};
use gravify_model::{Episode, Uri, UriKind};
use gravify_state::{
    store::{EpisodeSections, Passage},
    Action, Query, Route,
};
use rust_glass::prelude::*;

pub fn draw(ui: &mut Ui, v: &mut View, uri: &Uri) {
    widgets::view(ui, v, Query::Episode(uri.clone()), v.app.store.episodes.view(uri), |ui, v, e| {
        if e.is_chapter {
            if let Some(Route::Show(id)) = e.show_uri.as_ref().and_then(Route::of) {
                v.act(Action::Replace(Route::Show(id).into()));
            } else {
                widgets::failed(ui, v, &gravify_state::Failure::NotFound);
            }
            return;
        }
        let location = v.app.page();
        if let Some(ms) =
            location.param("t").and_then(|s| start_ms(s, e.duration_ms)).filter(|_| e.playable && !show::active(v, e))
        {
            let mut next = location.clone();
            next.params.retain(|(key, _)| &**key != "t");
            v.act(Action::Replace(next));
            show::seek(v, e, ms);
        }
        v.act(Action::Want(Query::EpisodeSections(uri.clone())));
        let sections = v.app.store.episode_sections.view(uri).ready();
        let playing = show::active(v, e) && v.app.player.is_playing.get();
        let play = if !show::active(v, e) && !e.finished && e.played_ms > 0 {
            Action::PlayEpisode { episode: e.uri.clone(), position_ms: e.played_ms }
        } else {
            show::play(v, e, None)
        };
        let shades = widgets::shades(v, &e.images);
        let bar = TopBar {
            title: &e.name,
            color: e.color,
            shades,
            from: header::height(ui),
            play: e.playable.then(|| (playing, play.clone())),
            about: None,
        };
        let viewport = ui.available();
        widgets::scroll_page(ui, v, bar, |ui, v| {
            let h = header::header(
                ui,
                v,
                Header {
                    title: &e.name,
                    images: &e.images,
                    color: e.color,
                    shades,
                    kind: UriKind::Episode,
                    over: t("Podcast Episode"),
                    description: None,
                },
                false,
                1,
                Some(&e.wide_images),
            );
            show::artwork(ui, v, &h, &e.images, uri, &e.name);
            v.mark(ui, "episodeTitle", h.title);
            if let Some(parent) = &e.show_uri {
                let size = widgets::link(
                    ui,
                    v,
                    "parent",
                    h.by.min,
                    &e.show_name,
                    if h.by.height() < 29. { Text::BodyBold } else { Text::TitleSmall },
                    DARK.text,
                    h.by.width(),
                    parent,
                );
                let link = Rect::from_min_size(h.by.min, size);
                if ui.pointer_in(link) && ui.ctx.input.secondary_clicked {
                    show::menu(ui, v, e);
                }
                v.mark(ui, "showTitle", link);
            }
            let progress = widgets::listened(ui, v, uri, Some(e), show::active(v, e)).progress(e.duration_ms);
            let row = header::actions(ui, v, true, false, progress);
            let width = ui.available_width();
            show::metadata(
                ui,
                v,
                e,
                row.min - vec2(0.0, header::inset(width) + if progress { 13.0 } else { 12.0 }),
                row.width(),
            );
            let center = vec2(row.min.x + row.height() / 2.0, row.center().y);
            let r = ui.add_enabled(e.playable, |ui| widgets::play_button(ui, v, "play", center, row.height(), playing));
            if r.clicked {
                v.act(play);
            }
            let (px, step) = header::button_step(width);
            let at = center + vec2(row.height() / 2.0 + step - px / 2.0, 0.0);
            v.act(Action::Want(Query::Saved([uri.clone()].into())));
            let saved = v.app.store.is_curated(uri);
            let add = widgets::save_button(
                ui,
                v,
                "add",
                at,
                px,
                (uri, saved),
                true,
                t(if saved { "Add to playlist" } else { "Save to Your Episodes" }),
            );
            v.mark(ui, "add-button", add.rect);
            if add.clicked {
                crate::dialogs::curate(ui, v, uri);
            }
            if header::more_sized(ui, v, at + vec2(step, 0.0), &e.name, px) {
                show::menu(ui, v, e);
            }
            let side = header::inset(width);
            let body = rect(ui.next_pos().x + side, ui.next_pos().y, width - 2.0 * side, ui.available_height());
            let height = ui.in_rect("episode-body", body, |ui| {
                body_content(ui, v, e, sections, viewport);
                ui.next_pos().y - body.min.y
            });
            // Switching from a long transcript must not bounce a shorter description
            // back under the pointer while it is being clicked.
            ui.space((height + 64.0).max(viewport.height() - 64.0));
        });
        show::sticky_title(ui, v, uri, &e.name, e.playable);
    });
}

fn start_ms(value: &str, duration: u64) -> Option<u64> {
    let ms = value.parse::<f64>().ok()? * 1000.0;
    (ms.is_finite() && ms >= 0.0 && ms <= duration as f64).then_some(ms as u64)
}

fn body_content(ui: &mut Ui, v: &mut View, e: &Episode, sections: Option<&EpisodeSections>, viewport: Rect) {
    let transcript = e.playable && sections.map_or(e.transcript_url.is_some(), |s| !s.transcript.is_empty());
    let chapters = sections.is_some_and(|s| !s.chapters.is_empty());
    let tabs = transcript || chapters;
    let id = ui.make_id("tab");
    let mut selected = ui.ctx.try_get(id).unwrap_or(0usize);
    if (selected == 1 && !transcript) || (selected == 2 && !chapters) {
        selected = 0;
    }
    let mut bar = ui.allocate(vec2(ui.available_width(), 48.0));
    let sticky = (viewport.min.y + 65.0 - bar.min.y).max(0.0);
    if !tabs {
        v.write(ui, bar.min, t("Episode Description"), Text::TitleSmall, DARK.text);
    }
    ui.space(32.0);
    let clip = ui.clip;
    if tabs {
        ui.clip.min.y = ui.clip.min.y.max(viewport.min.y + 65.0 + 48.0);
    }
    match (selected, sections) {
        (1, Some(s)) => {
            let text = t(if s.creator_provided {
                "Transcript provided by the creator."
            } else {
                "This transcript was generated automatically. Its accuracy may vary."
            });
            let w = (ui.available_width() * 0.75).min(465.0);
            let message = v.wrapped(ui, text, Text::Small, w - 32.0, 4);
            let r = ui.allocate(vec2(w, message.size.y + 32.0));
            ui.painter().stroke(r, *radius::PANEL, 1.0, *SCROLL_REST);
            ui.painter().text(r.min + Vec2::splat(16.0), &message, DARK.subdued);
            ui.space(24.0);
            passages(ui, v, e, &s.transcript, false);
        }
        (2, Some(s)) => passages(ui, v, e, &s.chapters, true),
        _ => {
            show::description(ui, v, (&e.description, &e.links), 672.0, 4, Some(e));
            if let Some(parent) = &e.show_uri {
                ui.space(20.0);
                let r = widgets::button(
                    ui,
                    v,
                    "all-episodes",
                    ui.next_pos(),
                    t("See all episodes"),
                    widgets::Fill::Outline,
                    widgets::Size::Small,
                );
                v.mark(ui, "See all episodes", r.rect);
                if r.clicked {
                    v.act(Action::Open(parent.clone()));
                }
                ui.space(32.0);
            }
        }
    }
    ui.clip = clip;
    if !tabs {
        return;
    }
    bar = bar.translate(vec2(0.0, sticky));
    if sticky > 0.0 {
        v.ground(ui, bar, 0., 1.);
    }
    let mut x = bar.min.x - 12.0;
    for (i, (label, mark, visible)) in [
        ("Description", "description-tab", true),
        ("Transcript", "transcript-tab", transcript),
        ("Chapters", "chapters-tab", chapters),
    ]
    .into_iter()
    .enumerate()
    {
        if !visible {
            continue;
        }
        let text = v.text(ui, t(label), Text::BodyBold);
        let area = rect(x, bar.min.y, text.size.x + 24.0, 48.0);
        let key = id.with(i);
        ui.focusable(key);
        let enabled = i != 1 || sections.is_some();
        let r = ui.add_enabled(enabled, |ui| ui.interact(key, area, Sense::Click));
        ui.painter().text_centered(area, &text, if selected == i || r.hovered { DARK.text } else { DARK.subdued }, 1.0);
        if selected == i {
            ui.painter().fill(rect(x + 12.0, area.max.y - 2.0, text.size.x, 2.0), 0.0, *GREEN);
        }
        v.mark(ui, mark, area);
        if r.clicked && i != selected {
            ui.ctx.set(id, i);
            if sticky > 0.0 {
                v.local.scroll_to = Some((v.app.scroll_top - sticky + 1.0).max(0.0));
            }
            ui.ctx.request_repaint();
        }
        x = area.max.x;
    }
}

fn passages(ui: &mut Ui, v: &mut View, e: &Episode, items: &[Passage], chapters: bool) {
    let estimate = if chapters { 72.0 } else { 96.0 };
    let width = if chapters { ui.available_width().min(672.0) } else { (ui.available_width() * 0.75).min(600.0) };
    let key = ui.make_id(("section-heights", chapters, items.len(), width.to_bits()));
    let mut heights: widgets::Heights = ui.ctx.take(key);
    let origin = ui.next_pos();
    let first = heights.first(ui.clip.min.y - origin.y, items.len(), estimate);
    let mut y = origin.y + heights.top(first, estimate);
    for (i, item) in items.iter().enumerate().skip(first) {
        if y >= ui.clip.max.y {
            break;
        }
        let layout = (!chapters).then(|| ui.layout_text(&item.text, &Text::Body.style(v.narrow).wrap(width)));
        let h = layout.as_ref().map_or(estimate, |l| l.size.y + 52.0);
        heights.measure(i, items.len(), estimate, h);
        let r = rect(origin.x, y, width, h);
        y += h;
        let id = ui.make_id((chapters, i));
        let active = show::active(v, e)
            && item.start_ms.is_some_and(|ms| ms <= v.app.player.position_ms(ui.ctx.time))
            && items.get(i + 1).and_then(|s| s.start_ms).is_none_or(|ms| ms > v.app.player.position_ms(ui.ctx.time));
        if chapters {
            ui.focusable(id);
            let hit = ui.interact(id, r, Sense::Click);
            if hit.hovered {
                ui.painter().fill(r, *radius::BASE, TINTED.base);
            }
            let title = v.fit(ui, &item.text, Text::BodyBold, width - 48.0);
            ui.painter().text(r.min + vec2(12.0, 12.0), &title, if active { *GREEN } else { DARK.text });
            if let Some(ms) = item.start_ms {
                v.write(ui, r.min + vec2(12.0, 38.0), &clock(ms), Text::Small, DARK.subdued);
                if hit.clicked {
                    show::seek(v, e, ms);
                }
            }
            v.mark(ui, format!("chapter-{i}"), r);
        } else {
            if let Some(ms) = item.start_ms {
                let button = widgets::button(ui, v, id, r.min, &clock(ms), widgets::Fill::Plain, widgets::Size::Small);
                if button.clicked {
                    show::seek(v, e, ms);
                }
                v.mark(ui, "transcript-timestamp", button.rect);
            }
            let at = r.min + vec2(0.0, 32.0);
            let Some(layout) = layout else {
                continue;
            };
            let bounds = Rect::from_min_size(at, layout.size);
            let key = id.with("selection");
            let hit = ui.interact(key, bounds, Sense::Drag);
            if hit.hovered {
                ui.ctx.cursor = rust_glass::context::Cursor::Text;
            }
            let (mut start, mut end) = ui.ctx.try_get(key).unwrap_or((0usize, 0usize));
            if let Some(p) = hit.pointer.filter(|_| hit.held || hit.pressed) {
                end = layout.hit(p - at);
                if hit.pressed {
                    start = end;
                }
                ui.ctx.set(key, (start, end));
            } else if ui.ctx.input.pressed {
                ui.ctx.set(key, (0usize, 0usize));
            }
            let (lo, hi) = (start.min(end), start.max(end));
            if lo < hi {
                let mut from = lo;
                while from < hi {
                    let (_, y, line) = layout.caret(from);
                    let Some((x, right)) = layout.span(from, hi) else {
                        break;
                    };
                    ui.painter().fill(rect(at.x + x, at.y + y, right - x, line), 0.0, TINTED.press);
                    let next = layout.hit(vec2(0.0, y + line + 1.0));
                    if next <= from {
                        break;
                    }
                    from = next;
                }
            }
            ui.painter().text(at, &layout, if active { DARK.text } else { DARK.subdued });
            v.mark(ui, "transcript-section", bounds);
        }
    }
    ui.space(heights.top(items.len(), estimate));
    ui.ctx.set(key, heights);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn timestamp_must_be_finite_and_inside_the_episode() {
        assert_eq!(start_ms("90.5", 90500), Some(90500));
        for s in ["-1", "NaN", "inf", "1:20", "90.51"] {
            assert_eq!(start_ms(s, 90500), None);
        }
    }
}
