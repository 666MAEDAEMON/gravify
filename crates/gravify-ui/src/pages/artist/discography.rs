use super::*;
use crate::job::{Job, Progress};
use crate::motion::{self, Curve};
use crate::widgets::Entry;
use gravify_model::{AlbumSummary, DiscographyKind as Kind};
use gravify_state::music::Releases;
use gravify_state::{Failure, Rows};
use std::sync::Arc;

fn buckets(a: &ArtistDetails) -> [(Filter, &'static str, &[AlbumSummary]); 4] {
    [
        (Filter::All, t("Popular releases"), &a.popular_releases),
        (Filter::Albums, t("Albums"), &a.albums),
        (Filter::Singles, t("Singles and EPs"), &a.singles),
        (Filter::Compilations, t("Compilations"), &a.compilations),
    ]
}

pub(in crate::pages) fn card(a: &AlbumSummary) -> EntityCard {
    let kind = t(a.release_kind.label());
    let subtitle = a.release_date.year.map_or_else(|| kind.to_owned(), |y| format!("{y} • {kind}"));
    EntityCard {
        kind: UriKind::Album,
        uri: a.uri.clone(),
        title: a.name.clone(),
        subtitle: subtitle.into(),
        images: a.images.clone(),
        color: a.color,
        ..Default::default()
    }
}

pub(super) fn shelf(ui: &mut Ui, v: &mut View, a: &ArtistDetails) {
    let buckets = buckets(a);
    let Some(first) =
        buckets.iter().find(|(f, _, items)| !items.is_empty() || (*f == Filter::All && a.latest_release.is_some()))
    else {
        return;
    };
    let selected =
        buckets.iter().find(|(f, _, items)| *f == v.local.music.bucket && !items.is_empty()).unwrap_or(first);
    let side = music::side(ui.available_width());
    let head = ui.allocate(vec2(ui.available_width(), 56.)).shrink2(vec2(side, 0.));
    let title = v.text(ui, t("Discography"), Text::TitleSmall);
    ui.painter().text(head.min + vec2(0., 19.), &title, DARK.text);
    v.mark(ui, "h2", Rect::from_min_size(head.min + vec2(0., 19.), title.size));
    let all = rect(head.min.x, head.min.y + 21., head.width(), 32.);
    music::more_link(ui, v, all, t("Show all"), location(a, Page::Discography(selected.0)));
    let row = ui.allocate(vec2(ui.available_width(), 56.));
    let mut at = row.min + vec2(side, 8.);
    for (f, label, items) in buckets {
        if items.is_empty() && !(f == Filter::All && a.latest_release.is_some()) {
            continue;
        }
        let r = widgets::chip(ui, v, f, at, label, f == selected.0);
        v.mark(ui, label, r.rect);
        if r.clicked {
            v.local.music.bucket = f;
            ui.ctx.request_repaint()
        }
        at.x = r.rect.max.x + 8.;
    }
    let latest = a.latest_release.as_ref().filter(|_| selected.0 == Filter::All);
    let n = widgets::columns(ui.available_width() - 2. * side + 24.);
    let cards: Vec<_> = latest
        .into_iter()
        .chain(selected.2.iter().take(n + 1).filter(|r| latest.is_none_or(|l| l.uri != r.uri)))
        .take(n)
        .map(|r| {
            let mut c = card(r);
            if latest.is_some_and(|l| l.uri == r.uri) {
                c.subtitle = t("Latest Release").into()
            }
            c
        })
        .collect();
    grid(ui, v, cards.len(), |i| cards[i].clone());
    ui.space(38.);
}

pub(super) fn grid(ui: &mut Ui, v: &mut View, count: usize, item: impl Fn(usize) -> EntityCard) {
    // The cards bring 12 px of their own, so that their pictures start where the texts do.
    let side = music::side(ui.available_width()) - 12.;
    widgets::grid_with(ui, v, count, side, 0., |i| Some(item(i)));
}

pub(super) fn draw(ui: &mut Ui, v: &mut View, a: &ArtistDetails, filter: Filter) {
    let kind = match filter {
        Filter::All => Kind::All,
        Filter::Albums => Kind::Albums,
        Filter::Singles => Kind::Singles,
        Filter::Compilations => Kind::Compilations,
    };
    let query = Query::Discography(a.uri.clone(), kind, 0);
    let stored = v.app.store.discographies.view(&(a.uri.clone(), kind));
    widgets::view(ui, v, query.clone(), stored, |ui, v, it| {
        let rows = &it.rows;
        if rows.is_empty() {
            widgets::failed(ui, v, &Failure::NotFound);
            return;
        }
        let Some(order) = releases(ui, v, rows, &query) else { return };
        let area = ui.available();
        let mut pinned = None;
        widgets::scroll_page(ui, v, TopBar::default(), |ui, v| {
            ui.space(168.);
            if v.app.music.grid {
                grid(ui, v, order.indices.len(), |i| card(rows.get(order.indices[i]).unwrap()));
            } else {
                pinned = list(ui, v, rows, &order);
            }
            if !rows.is_complete() && ui.next_pos().y < ui.clip.max.y + 1000. {
                v.act(Action::WantRows(query, rows.missing()))
            }
        });
        sticky(ui, v, a, filter, area, pinned);
    });
}

fn releases(ui: &mut Ui, v: &mut View, rows: &Rows<AlbumSummary>, query: &Query) -> Option<Arc<Releases>> {
    let (name, asc) = (v.app.music.by_name, v.app.music.ascending);
    let key = (rows.revision(), name, asc);
    if rows.keeps_failing(rows.missing().start) {
        v.act(Action::WantRows(query.clone(), rows.missing()));
        widgets::failed(ui, v, &Failure::Other);
        return None;
    }
    if !rows.is_complete() && (name || asc) {
        v.act(Action::WantRows(query.clone(), rows.missing()));
        widgets::loading(ui, v);
        return None;
    }
    let local = &mut v.local.music;
    if let Some(order) = local.releases.as_ref().filter(|o| o.key == key) {
        return Some(order.clone());
    }
    if let Some(job) = &mut local.loading_releases {
        match job.poll() {
            Progress::Done(result) if result.key == key => {
                local.loading_releases = None;
                local.releases = Some(Arc::new(result));
                return local.releases.clone();
            }
            Progress::Busy => {
                widgets::loading(ui, v);
                return None;
            }
            _ => local.loading_releases = None,
        }
    }
    let rows = rows.clone();
    local.loading_releases = Some(Job::start(move || Some(Releases::build(&rows, name, asc))));
    widgets::loading(ui, v);
    None
}

fn list<'a>(ui: &mut Ui, v: &mut View, rows: &'a Rows<AlbumSummary>, order: &Releases) -> Option<&'a AlbumSummary> {
    let compact = v.app.music.compact_album;
    let row = if compact { 32. } else { 56. };
    let head = release_height(ui.available_width()) + widgets::rows_start(ui.available_width()) + 1. + 32.;
    let n = order.indices.len();
    let all = ui.allocate(vec2(ui.available_width(), order.offset(n, head, row)));
    let first = order.at(ui.clip.min.y - all.min.y, head, row);
    let last = (order.at(ui.clip.max.y - all.min.y, head, row) + 1).min(n);
    let mut pinned = None;
    for i in first..last {
        let a = rows.get(order.indices[i]).unwrap();
        let y = all.min.y + order.offset(i, head, row);
        let h = order.offset(i + 1, head, row) - order.offset(i, head, row);
        if y < ui.clip.min.y + 168. && y + h > ui.clip.min.y + 168. {
            pinned = Some(a)
        }
        let area = rect(all.min.x, y, all.width(), h);
        ui.in_rect(("release", i), area, |ui| {
            ui.spacing = 0.;
            ui.clip = ui.clip.intersect(area);
            release(ui, v, a);
            v.act(Action::Want(Query::Album(a.uri.clone(), 0)));
            if let Some(it) = v.app.store.albums.view(&a.uri).ready() {
                super::super::album::tracks(ui, v, it, compact, false, &[])
            }
        })
    }
    pinned
}

fn release_height(width: f32) -> f32 {
    let text = width - 2. * (music::side(width) + 32.) - 160.;
    // A second title line in the compact card must also count in the release offsets.
    if text < 180. {
        186.
    } else {
        168.
    }
}

fn release(ui: &mut Ui, v: &mut View, a: &AlbumSummary) {
    let row = ui.allocate(vec2(ui.available_width(), release_height(ui.available_width())));
    let left = row.min.x + music::side(row.width()) + 32.;
    let cover = rect(left, row.min.y, 136., 136.);
    widgets::picture(ui, v, cover, &a.images, UriKind::Album, Shape::Square(*radius::BASE));
    if music::entity(ui, v, cover, "release-image", &a.uri, &a.name, true).clicked {
        v.act(Action::Open(a.uri.clone()))
    }
    let at = cover.min + vec2(160., 0.);
    let width = (row.max.x - at.x - 32.).max(0.);
    let title = v.wrapped(ui, &a.name, Text::TitleSmall, width, 2);
    ui.painter().text(at, &title, DARK.text);
    if music::entity(ui, v, Rect::from_min_size(at, title.size), "release-name", &a.uri, &a.name, true).clicked {
        v.act(Action::Open(a.uri.clone()))
    }
    let mut meta = t(a.release_kind.label()).to_string();
    if let Some(year) = a.release_date.year {
        meta += &format!(" • {year}")
    }
    if let Some(n) = a.track_count {
        meta += &count(" • {0} song", " • {0} songs", n)
    }
    let info = v.fit(ui, &meta, Text::Small, width);
    ui.painter().text(at + vec2(0., title.size.y + 8.), &info, DARK.subdued);
    let center = at + vec2(16., row.height() - 56.);
    let play = music::play(v, &a.uri);
    let place = Rect::from_center_size(center, Vec2::splat(32.));
    let id = ui.make_id("album play");
    ui.focusable(id);
    let r = ui.interact(id, place, Sense::Click);
    let sign = widgets::play_sign_at_once(ui.ctx, r.id, play.0, r.hovered);
    widgets::paint_play(&mut ui.painter(), place, 0.5, sign, DARK.text, DARK.base);
    if crate::theme::grave().plays {
        widgets::focus_play(ui, &r, place);
    }
    v.mark(ui, "play-button", place);
    v.tip(ui, &r, if play.0 { t("Pause") } else { t("Play") });
    if r.clicked && a.track_count != Some(0) {
        v.act(play.1)
    }
    let saved = music::saved(v, &a.uri, None);
    let add = center + vec2(44., 0.);
    if widgets::save_button(ui, v, "add-button", add, 24., (&a.uri, saved), true, t("Add to Your Library")).clicked {
        v.act(music::save(&a.uri, !saved));
    }
    v.mark(ui, "add-button", Rect::from_center_size(add, vec2(24., 48.)));
    let r = widgets::icon_button(
        ui,
        v,
        "more-button",
        center + vec2(84., 0.),
        Icon::More,
        24.,
        false,
        true,
        t("More options"),
    );
    v.mark(ui, "more-button", Rect::from_center_size(r.rect.center(), vec2(24., 48.)));
    if r.clicked {
        v.open_menu(ui, crate::menus::Subject::one(&a.uri, &a.name, None))
    }
}

fn sticky(ui: &mut Ui, v: &mut View, a: &ArtistDetails, filter: Filter, area: Rect, pinned: Option<&AlbumSummary>) {
    let pad = music::side(area.width());
    let top = rect(area.min.x, area.min.y, area.width(), 104.);
    v.ground(ui, top, 0., 1.);
    ui.interact(ui.make_id("discography cover"), top, Sense::Hover);
    let row = rect(area.min.x + pad, area.min.y + 64., area.width() - 2. * pad, 40.);
    v.mark(ui, "discography-bar", row);
    if let Some(album) = pinned {
        let alpha = motion::fade(ui.ctx, ui.make_id(("pinned", &album.uri)), true, motion::PIN_ALBUM, Curve::EASE);
        let play = music::play(v, &album.uri);
        if widgets::play_button(ui, v, "pinned", top.min + vec2(pad + 24., 32.), 48., play.0).clicked {
            v.act(play.1)
        }
        let at = top.min + vec2(pad + 64., 16.);
        widgets::link(
            ui,
            v,
            "pinned title",
            at,
            &album.name,
            Text::TitleSmall,
            DARK.text.alpha(alpha),
            row.width() - 64.,
            &album.uri,
        );
        v.mark(ui, "pinned-album", rect(at.x, at.y, row.width() - 64., 32.));
    }
    let s = &v.app.music;
    let label = if s.by_name { t("Name") } else { t("Release date") };
    let picker = music::picker(ui, v, row, label, if s.grid { Icon::Grid } else { Icon::List });
    if picker.clicked {
        let arrow = if s.ascending { Icon::Ascending } else { Icon::Descending };
        let view = |label: &str, icon, on| Entry::Choice {
            label: label.into(),
            icon: Some(icon),
            mark: (s.grid == on).then_some(Icon::Check),
            choose: Action::Music(Setting::DiscographyGrid(on)),
        };
        let entries = vec![
            Entry::Title("Sort by"),
            music::choice(t("Release date"), (!s.by_name).then_some(arrow), Setting::DiscographyByName(false)),
            music::choice(t("Name"), s.by_name.then_some(arrow), Setting::DiscographyByName(true)),
            Entry::Line,
            Entry::Title("View as"),
            view(t("List"), Icon::List, false),
            view(t("Grid"), Icon::Grid, true),
        ];
        music::menu_at_end(ui, v, picker.rect, entries);
    }
    let buckets = buckets(a);
    let label = |f| if f == Filter::All { t("All") } else { buckets.iter().find(|(b, _, _)| *b == f).unwrap().1 };
    let width = v.text(ui, label(filter), Text::Small).size.x + 40.;
    let at = vec2(picker.rect.min.x - width, row.min.y + 4.);
    let id = ui.make_id("filter");
    ui.focusable(id);
    let r = ui.interact(id, Rect::from_min_size(at, vec2(width, 32.)), Sense::Click);
    v.write(ui, at + vec2(8., 6.), label(filter), Text::Small, if r.hovered { DARK.text } else { DARK.subdued });
    v.mark(ui, "combobox", r.rect);
    ui.painter().icon(vec2(picker.rect.min.x - 16., row.center().y), 16., Icon::ChevronDown, DARK.subdued);
    v.mark(ui, "discography-filter", r.rect);
    if r.clicked {
        let entries = buckets
            .into_iter()
            .filter(|(f, _, items)| *f == Filter::All || !items.is_empty())
            .map(|(f, _, _)| Entry::Item {
                label: label(f).into(),
                icon: (filter == f).then_some(Icon::Check),
                enabled: true,
                action: Action::Replace(location(a, Page::Discography(f))),
            })
            .collect();
        music::menu(ui, v, r.rect, entries)
    }
    widgets::link(
        ui,
        v,
        "artist",
        row.min + vec2(0., 8.),
        &a.name,
        Text::BodyBold,
        DARK.text,
        (at.x - row.min.x - 8.).max(0.),
        &a.uri,
    );
}
