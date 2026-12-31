//! Books use the same /show address as podcasts.
use super::{music, people_header as header, show};
use crate::menus::Subject;
use crate::theme::{radius, Text, DARK, GREEN, TINTED};
use crate::words::{put, t};
use crate::{
    widgets::{self, Header, TopBar},
    View,
};
use gravify_model::{Audiobook, ComingBook, Episode, HeaderColors, Uri, UriKind};
use gravify_state::{store::BookDetails, Action, Change, Command, Query, Rows, StartAt};
use rust_glass::prelude::*;

pub fn draw(ui: &mut Ui, v: &mut View, uri: &Uri) {
    let query = Query::Audiobook(uri.clone(), 0);
    v.act(Action::Want(Query::BookDetails(uri.clone())));
    let data = v.app.store.book_details.view(uri).ready();
    widgets::view(ui, v, query.clone(), v.app.store.audiobooks.view(uri), |ui, v, list| {
        let book = &list.info;
        if let Some(coming) = &book.coming {
            to_come(ui, v, uri, book, coming);
            return;
        }
        let unlocked = book.playable && data.is_some_and(|s| !s.capped);
        let in_book = v.app.player.context.as_ref().is_some_and(|c| c.uri == book.uri)
            && !data.and_then(|s| s.sample.as_ref()).is_some_and(|e| show::active(v, e));
        let playing = in_book && v.app.player.is_playing.get();
        let play = if in_book {
            Action::TogglePlay
        } else {
            let start = data.and_then(|s| s.resume.clone()).map(StartAt::Item);
            Action::Player(Command::PlayContext { uri: uri.clone(), start, shuffle: None })
        };
        let shades = widgets::shades(v, &book.images);
        let bar = TopBar {
            title: &book.name,
            color: book.color,
            shades,
            from: header::height(ui),
            play: unlocked.then(|| (playing, play.clone())),
            about: None,
        };
        widgets::scroll_page(ui, v, bar, |ui, v| {
            head(ui, v, book, shades, data.map_or(&[], |d| &d.author_uris));
            let row = header::actions(ui, v, true, true, false);
            if let Some(info) = data {
                let finished = v.app.store.played.get(uri).unwrap_or(info.finished);
                let top = row.min - vec2(0.0, header::inset(ui.available_width()) + 12.0);
                let meta = Episode {
                    release_date: info.release_date.clone(),
                    duration_ms: info.duration_ms,
                    played_ms: info.position_ms,
                    finished,
                    ..Default::default()
                };
                show::metadata(ui, v, &meta, top, row.width());
                v.mark(ui, "book-action-bar-metadata", Rect::from_min_size(top, vec2(row.width(), 20.0)));
            }
            let center = vec2(row.min.x + row.height() / 2.0, row.center().y);
            if unlocked {
                if widgets::play_button(ui, v, "play", center, row.height(), playing).clicked {
                    v.act(play);
                }
            } else {
                widgets::locked_button(ui, v, "locked", center, row.height(), true);
            }
            let (px, step) = header::button_step(ui.available_width());
            let mut pos = center + vec2(row.height() / 2.0 + step - px / 2.0, 0.0);
            v.act(Action::Want(Query::Saved([uri.clone()].into())));
            let saved = v.app.store.saved.get(uri).unwrap_or(false);
            let add = widgets::save_button(
                ui,
                v,
                "save",
                pos,
                px,
                (uri, saved),
                v.app.online,
                t(if saved { "Remove from Your Library" } else { "Add to Your Library" }),
            );
            if add.clicked {
                v.act(Action::Do(Change::Save { uris: [uri.clone()].into(), to: !saved }));
            }
            v.mark(ui, "add-button", add.rect);
            pos.x += step;
            if header::more_sized(ui, v, pos, &book.name, px) {
                v.open_menu(ui, Subject::one(uri, &book.name, None));
            }
            let split = ui.available_width() >= show::TWO_COLUMNS;
            show::columns(
                ui,
                v,
                |ui, v| {
                    if split {
                        sample(ui, v, book, data);
                    }
                },
                |ui, v| {
                    if let Some(text) = data.and_then(|s| s.signifier.as_ref()) {
                        v.write(ui, ui.next_pos(), text, Text::SmallBold, DARK.text);
                        ui.space(32.0);
                    }
                    if !book.narrators.is_empty() {
                        let label = put("Narrated By {0}", &book.narrators.join(", "));
                        let text = v.wrapped(ui, &label, Text::Body, ui.available_width(), 2);
                        let at = ui.next_pos();
                        ui.painter().text(at, &text, DARK.subdued);
                        ui.space(text.size.y + 16.0);
                    }
                    show::description(ui, v, (&book.description, &[]), f32::MAX, 7, None);
                    if !split {
                        sample(ui, v, book, data);
                    }
                    let finished = v.app.store.played.get(uri).unwrap_or_else(|| data.is_some_and(|d| d.finished));
                    chapters(ui, v, uri, &list.rows, unlocked, finished);
                },
            );
        });
        show::sticky_title(ui, v, uri, &book.name, unlocked);
    });
}

fn head(ui: &mut Ui, v: &mut View, book: &Audiobook, shades: Option<HeaderColors>, pages: &[Uri]) {
    let h = header::header(
        ui,
        v,
        Header {
            title: &book.name,
            images: &book.images,
            color: book.color,
            shades,
            kind: UriKind::Audiobook,
            over: t("Audiobook"),
            description: None,
        },
        false,
        1,
        None,
    );
    show::artwork(ui, v, &h, &book.images, &book.uri, &book.name);
    let mut at = h.by.min;
    let style = if h.by.height() < 29. { Text::BodyBold } else { Text::TitleSmall };
    for (i, name) in book.authors.iter().enumerate() {
        if at.x >= h.by.max.x - 8.0 {
            break;
        }
        if i > 0 {
            at.x += v.write(ui, at, ", ", style, DARK.text).x;
        }
        let room = (h.by.max.x - at.x).max(1.0);
        if let Some(author) = pages.get(i) {
            let size = widgets::link(ui, v, ("author", i), at, name, style, DARK.text, room, author);
            v.mark(ui, "author-link", Rect::from_min_size(at, size));
            at.x += size.x;
        } else {
            let text = v.fit(ui, name, style, room);
            ui.painter().text(at, &text, DARK.text);
            at.x += text.size.x;
        }
    }
    v.mark(ui, "entityAuthor", h.by);
}

/// A book that is not out yet: a countdown, and neither chapters nor a rating.
fn to_come(ui: &mut Ui, v: &mut View, uri: &Uri, book: &Audiobook, coming: &ComingBook) {
    let left = coming.release_unix - v.local.unix_time();
    let shades = widgets::shades(v, &book.images);
    let from = header::height(ui);
    let bar = TopBar { title: &book.name, color: book.color, shades, from, ..Default::default() };
    widgets::scroll_page(ui, v, bar, |ui, v| {
        head(ui, v, book, shades, &coming.author_uris);
        if left > 0 {
            music::countdown(ui, v, left as u64);
        }
        let row = header::actions(ui, v, true, true, false);
        let top = row.min - vec2(0.0, header::inset(ui.available_width()) + 12.0);
        let about = Episode {
            release_date: Some(put("Releases on {0}", &show::release_date(&coming.release)).into()),
            duration_ms: coming.duration_ms,
            explicit: coming.explicit,
            ..Default::default()
        };
        show::metadata(ui, v, &about, top, row.width());
        v.mark(ui, "book-action-bar-metadata", Rect::from_min_size(top, vec2(row.width(), 20.0)));
        let (px, step) = header::button_step(ui.available_width());
        let mut at = vec2(row.min.x + px / 2.0, row.center().y);
        if left <= 0 {
            let place = vec2(row.min.x, at.y - 24.0);
            let go = widgets::button(
                ui,
                v,
                "to-book",
                place,
                t("Go to audiobook"),
                widgets::Fill::Green,
                widgets::Size::Medium,
            );
            v.mark(ui, "go-to-audiobook", go.rect);
            if go.clicked {
                v.act(Action::Reload);
            }
            at.x = go.rect.max.x + step - px / 2.0;
        }
        if header::more_sized(ui, v, at, &book.name, px) {
            v.open_menu(ui, Subject { prerelease: true, ..Subject::one(uri, &book.name, None) });
        }
        show::columns(
            ui,
            v,
            |ui, v| show::topics(ui, v, &coming.topics),
            |ui, v| show::description(ui, v, (&book.description, &[]), f32::MAX, usize::MAX, None),
        );
    });
    show::sticky_title(ui, v, uri, &book.name, false);
}

fn sample(ui: &mut Ui, v: &mut View, book: &Audiobook, data: Option<&BookDetails>) {
    if let Some(e) = data.and_then(|s| s.sample.as_ref()).filter(|e| e.playable) {
        show::trailer_card(ui, v, e, true);
    }
    if let Some(rating) = &book.rating {
        show::rate(ui, v, &book.uri, rating);
        ui.space(32.0);
    }
}

fn chapters(ui: &mut Ui, v: &mut View, uri: &Uri, rows: &Rows<Episode>, unlocked: bool, finished: bool) {
    let width = ui.available_width() - if ui.ctx.screen.width() >= 1280.0 { 16.0 } else { 0.0 };
    let height = 108.0;
    // What is not given out in this country has no name and gets no row, as on the page of a show.
    let hidden: Vec<usize> = rows.loaded().filter(|(_, e)| show::withheld(e)).map(|(i, _)| i).collect();
    let count = rows.len() - hidden.len();
    let place = |row: usize| hidden.iter().fold(row, |at, h| at + usize::from(*h <= at));
    let area = ui.allocate(vec2(width, height * count as f32));
    v.mark(ui, "infinite-scroll-list", area);
    if !area.intersects(&ui.clip) {
        return;
    }
    let index = |y: f32| (((y - area.min.y) / height) as usize).min(count);
    let visible = index(ui.clip.min.y)..(index(ui.clip.max.y) + 1).min(count);
    if !visible.is_empty() {
        v.act(Action::WantRows(Query::Audiobook(uri.clone(), 0), place(visible.start)..place(visible.end - 1) + 1));
    }
    for i in visible {
        let r = rect(area.min.x, area.min.y + i as f32 * height, width, height);
        let i = place(i);
        let Some(e) = rows.get(i) else {
            continue;
        };
        ui.in_rect(i, r, |ui| {
            let row = ui.interact(ui.make_id("chapter"), r, Sense::Click);
            if ui.pointer_in(r) {
                ui.painter().fill(r, *radius::BASE, TINTED.base);
            }
            widgets::row_line(ui, r);
            let inner = rect(r.min.x + 12.0, r.min.y + 10.0, r.width() - 24.0, 22.0);
            let buttons = rect(inner.min.x, r.min.y + 68.0, inner.width(), 32.0);
            v.mark(ui, format!("chapter-{i}"), buttons);
            let current = show::active(v, e);
            let text = v.fit(ui, &e.name, Text::Body, inner.width());
            ui.painter().text(inner.min, &text, if current { *GREEN } else { DARK.text });
            let mut told = widgets::listened(ui, v, &e.uri, Some(e), current);
            told.done |= finished;
            let ink = if told.done || told.progress(e.duration_ms) { DARK.subdued } else { DARK.text };
            widgets::length_line(ui, v, inner.min + vec2(0.0, 30.0), inner.max.x, e.duration_ms, &told, ink);
            let center = vec2(buttons.max.x - 16.0, buttons.center().y);
            if !unlocked {
                widgets::locked_button(ui, v, "chapter-locked", center, 32.0, false);
                return;
            }
            let playing = current && v.app.player.is_playing.get();
            let button =
                ui.add_enabled(e.playable, |ui| widgets::white_play(ui, v, "chapter-play", center, 32.0, playing));
            v.mark(ui, "chapter-play", button.rect);
            if e.playable && (row.double_clicked || button.clicked) {
                v.act(show::play(v, e, Some(uri)));
            }
            if row.secondary_clicked || header::more(ui, v, center - vec2(42.0, 0.0), &e.name) {
                v.open_menu(ui, Subject::one(&e.uri, &e.name, Some(uri)));
            }
        });
    }
}
