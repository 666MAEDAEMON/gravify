//! Author overview and the list of all books. The list is a single column, even on large screens.
//! See docs/spec/show-and-episode.md.
use super::{discover, music, people_header as header, show};
use crate::{
    menus::{self, drag, Subject},
    theme::{radius, Text, DARK, TINTED},
    widgets::{self, Entry, Header, Shape, TopBar},
    words::{put, shortened, t},
    Icon, View,
};
use gravify_model::{Uri, UriKind};
use gravify_state::{
    feeds::{Author, Book},
    Action, Query, Route,
};
use rust_glass::prelude::*;

/// So many books are on the page itself.
const PREVIEW: usize = 5;
/// The rows of books are never wider.
const WIDTH: f32 = 816.;
const PAD: f32 = 12.;

pub fn draw(ui: &mut Ui, v: &mut View, id: &str, all: bool) {
    let Ok(uri) = Uri::parse(&format!("spotify:author:{id}")) else { return };
    widgets::view(ui, v, Query::Author(uri.clone()), v.app.store.authors.view(&uri), |ui, v, author| {
        if all {
            return bibliography(ui, v, author);
        }
        let person = &author.person;
        let shades = widgets::shades(v, &person.images);
        let bar = TopBar {
            title: &person.title,
            color: person.color,
            shades,
            from: header::height(ui),
            ..Default::default()
        };
        widgets::scroll_page(ui, v, bar, |ui, v| {
            let start = ui.next_pos();
            let h = header::header(
                ui,
                v,
                Header {
                    title: &person.title,
                    over: t("Author"),
                    kind: UriKind::Author,
                    images: &person.images,
                    color: person.color,
                    shades,
                    description: None,
                },
                false,
                0,
                None,
            );
            show::artwork(ui, v, &h, &person.images, &uri, &person.title);
            let row = header::actions(ui, v, false, false, false);
            v.act(Action::Want(Query::Saved([uri.clone()].into())));
            let end = header::follow(ui, v, &uri, vec2(row.min.x, row.center().y), author.following);
            if header::page_more(ui, v, vec2(end, row.center().y), &person.title) {
                v.open_menu(ui, Subject::one(&uri, &person.title, None));
            }
            let x = row.min.x;
            let width = row.width().min(800.);
            if !author.books.is_empty() {
                ui.space(-11.);
                discover::heading(
                    ui,
                    v,
                    t("Audiobooks"),
                    row.min.x - start.x,
                    Some(Route::Bibliography(id.into()).into()),
                );
                books(ui, v, x, &author.books[..author.books.len().min(PREVIEW)]);
            }
            if !author.about.is_empty() {
                let at = vec2(x, ui.next_pos().y + 24.);
                v.write(ui, at, t("About"), Text::TitleSmall, DARK.text);
                let text = v.wrapped(ui, &author.about, Text::Body, width, 30);
                ui.painter().text(at + vec2(0., 45.), &text, DARK.subdued);
                v.mark(ui, "author-about", Rect::from_min_size(at, vec2(width, text.size.y + 45.)));
                ui.space(text.size.y + 93.);
            }
            v.mark(
                ui,
                "author-page",
                Rect::from_min_size(start, vec2(ui.available_width(), ui.next_pos().y - start.y)),
            );
        });
        show::sticky_title(ui, v, &uri, &person.title, false);
    });
}

fn bibliography(ui: &mut Ui, v: &mut View, author: &Author) {
    let person = &author.person;
    widgets::scroll_page(ui, v, TopBar::default(), |ui, v| {
        let side = header::inset(ui.available_width());
        let at = ui.next_pos() + vec2(side, 80.);
        let room = ui.available_width() - 2. * side;
        widgets::link(ui, v, "author", at, &person.title, Text::TitleSmall, DARK.text, room, &person.uri);
        ui.space(125.);
        books(ui, v, at.x, &author.books);
        ui.space(32.);
    });
}

/// A narrow row has a small cover with the title beside it and everything else below.
fn is_narrow(width: f32) -> bool {
    width < 576.
}

/// Title and author. The title breaks into a second line before it is cut.
fn book_title(ui: &mut Ui, v: &View, book: &Book, width: f32) -> std::rc::Rc<rust_glass::text::TextLayout> {
    let beside = if is_narrow(width) { 64. + 12. } else { 112. + 16. };
    v.wrapped(ui, &book.title, Text::Body, (width - 2. * PAD - beside).max(1.), if is_narrow(width) { 2 } else { 1 })
}

fn book_height(title: f32, width: f32) -> f32 {
    if is_narrow(width) {
        140. + (title + 22.).max(64.)
    } else {
        184.
    }
}

fn books(ui: &mut Ui, v: &mut View, x: f32, books: &[Book]) {
    let width = (ui.available_width() - 2. * header::inset(ui.available_width())).min(WIDTH);
    for (i, book) in books.iter().enumerate() {
        let top = ui.next_pos().y;
        let title = book_title(ui, v, book, width);
        let area = rect(x, top, width, book_height(title.size.y, width));
        if area.intersects(&ui.clip) {
            ui.in_rect(("book", i), area, |ui| row(ui, v, book, area, &title, i > 0));
            v.mark(ui, format!("author-book-{i}"), area);
        }
        ui.space(area.height());
    }
}

fn row(
    ui: &mut Ui,
    v: &mut View,
    book: &Book,
    area: Rect,
    title: &std::rc::Rc<rust_glass::text::TextLayout>,
    line: bool,
) {
    let id = ui.make_id("book");
    ui.focusable(id);
    let touch = ui.interact(id, area, Sense::Drag);
    ui.hand(&touch);
    drag(ui, &touch, || Subject::one(&book.uri, &book.title, None));
    ui.focus_ring(id, area, *radius::BASE);
    let over = ui.pointer_in(area) || ui.ctx.shows_focus(id);
    if over {
        ui.painter().fill(area, *radius::BASE, TINTED.base);
    }
    if line {
        ui.painter().fill(rect(area.min.x, area.min.y, area.width(), 1.), 0., DARK.line);
    }
    let narrow = is_narrow(area.width());
    let origin = area.min + Vec2::splat(PAD);
    let end = area.max.x - PAD;
    let side = if narrow { 64. } else { 112. };
    let art = Rect::from_min_size(origin, Vec2::splat(side));
    widgets::picture(ui, v, art, &book.images, UriKind::Audiobook, Shape::Square(*radius::BASE));
    v.mark(ui, "entity-image", art);

    let words = title.size.y + 22.;
    let beside = side + if narrow { 12. } else { 16. };
    let head = origin + vec2(beside, if narrow { ((side - words) / 2.).max(0.) } else { 0. });
    ui.painter().text(head, title, DARK.text);
    let by = head + vec2(0., title.size.y + 2.);
    let mut x = by.x + v.write(ui, by, t("Audiobook"), Text::Small, DARK.subdued).x;
    for (i, (name, uri)) in book.authors.iter().enumerate() {
        x += v.write(ui, vec2(x, by.y), if i == 0 { " • " } else { ", " }, Text::Small, DARK.subdued).x;
        let room = (end - x).max(0.);
        x += named(ui, v, ("author", i), vec2(x, by.y), name, uri.as_ref(), (Text::Small, DARK.subdued), room);
    }

    let left = if narrow { origin.x } else { origin.x + beside };
    let top = if narrow { origin.y + words.max(side) + 8. } else { origin.y + 52. };
    let text = v.wrapped(ui, &widgets::one_line(&book.description), Text::Small, (end - left).max(1.), 2);
    ui.painter().text(vec2(left, top), &text, DARK.subdued);
    numbers(ui, v, book, vec2(left, top + 48.), end);

    let y = area.max.y - 28.;
    let px = if narrow { 16. } else { 24. };
    let mut at = vec2(left + px / 2., y);
    let saved = music::saved(v, &book.uri, None);
    let tip = if saved { "Remove from Your Library" } else { "Save to Your Library" };
    let add = widgets::save_button(ui, v, "save", at, px, (&book.uri, saved), v.app.online, t(tip));
    v.mark(ui, "add-button", add.rect);
    if add.clicked {
        v.act(music::save(&book.uri, !saved));
    }
    if over {
        at.x += px + 32.;
        if let Entry::Item { label, action, .. } = menus::copy(&book.uri, false) {
            let r = widgets::icon_button(ui, v, "share", at, Icon::Share, px, false, true, &label);
            v.mark(ui, "share-button", r.rect);
            if r.clicked {
                v.act(action);
            }
        }
        at.x += px + 32.;
        let label = put("More options for {0}", &book.title);
        let r = widgets::icon_button(ui, v, "more", at, Icon::More, px, false, true, &label);
        v.mark(ui, "book-more", r.rect);
        if r.clicked {
            v.open_menu(ui, Subject::one(&book.uri, &book.title, None));
        }
    }
    let center = vec2(end - 16., y);
    let open = if book.locked {
        widgets::locked_button(ui, v, "locked", center, 32., false).clicked
    } else {
        let (playing, play) = music::play(v, &book.uri);
        if widgets::white_play(ui, v, "play", center, 32., playing).clicked {
            v.act(play);
        }
        false
    };
    if touch.secondary_clicked {
        v.open_menu(ui, Subject::one(&book.uri, &book.title, None));
    }
    if open || (touch.clicked || touch.middle_clicked) && ui.ctx.dragged_id() != Some(id) {
        v.act(Action::Open(book.uri.clone()));
    }
}

/// Text that leads to a page when the page is known.
#[allow(clippy::too_many_arguments)]
fn named(
    ui: &mut Ui,
    v: &mut View,
    id: impl std::hash::Hash,
    at: Vec2,
    text: &str,
    to: Option<&Uri>,
    (style, ink): (Text, Color),
    room: f32,
) -> f32 {
    match to {
        Some(to) => widgets::link(ui, v, id, at, text, style, ink, room, to).x,
        None => {
            let layout = v.fit(ui, text, style, room.max(1.));
            ui.painter().text(at, &layout, ink);
            layout.size.x
        }
    }
}

/// Rating, topic, date and length in one line.
fn numbers(ui: &mut Ui, v: &mut View, book: &Book, at: Vec2, end: f32) {
    let mut x = at.x;
    let mut first = true;
    let mut next = |ui: &mut Ui, v: &mut View, x: &mut f32| {
        if !std::mem::take(&mut first) {
            let dot = v.text(ui, "•", Text::Small);
            ui.painter().text(vec2(*x + 6.5 - dot.size.x / 2., at.y), &dot, DARK.text);
            *x += 13.;
        }
    };
    if book.explicit {
        widgets::explicit_badge(ui, v, vec2(x, at.y + 2.));
        x += 20.;
    }
    if let Some(rating) = book.rating {
        next(ui, v, &mut x);
        ui.painter().icon(vec2(x + 6., at.y + 9.), 12., Icon::StarFilled, DARK.text);
        x += 16.;
        let rounded = (rating * 10.).round() / 10.;
        x += v.write(ui, vec2(x, at.y), &shortened(rounded.to_string()), Text::Small, DARK.text).x;
    }
    if let Some((topic, uri)) = &book.topic {
        next(ui, v, &mut x);
        let style = (Text::Small, DARK.text);
        x += named(ui, v, "topic", vec2(x, at.y), topic, uri.as_ref(), style, (end - x).max(1.));
    }
    let length = Some(book.duration_ms).filter(|ms| *ms > 0).map(crate::words::spoken);
    for text in [book.release_date.as_deref().map(show::long_date), length].into_iter().flatten() {
        next(ui, v, &mut x);
        let text = v.fit(ui, &text, Text::Small, (end - x).max(1.));
        ui.painter().text(vec2(x, at.y), &text, DARK.text);
        x += text.size.x;
    }
}
