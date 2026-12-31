//! User profiles and public subpages. See docs/spec/profile.md.
use super::{people_header as header, top};
use crate::menus::Subject;
use crate::theme::{Text, DARK, OVER_MEDIA};
use crate::words::{count, known, put, t, titled};
use crate::{
    widgets::{self, Entry, Header, TopBar},
    Icon, View,
};
use gravify_model::{EntityCard, PlaylistSummary, Profile, ProfilePerson, TimeRange, UriKind};
use gravify_state::{Action, Dialog, Location, Query, Route, UserPage};
use rust_glass::context::Cursor;
use rust_glass::prelude::*;
use std::borrow::Cow;
use std::sync::Arc;

mod edit;
pub(crate) use edit::Editor;

fn title(page: UserPage) -> Cow<'static, str> {
    let text = match page {
        UserPage::Overview => "Profile",
        UserPage::Playlists => "Public Playlists",
        UserPage::Followers => "Followers",
        // The button that says the same in English says something else in other languages.
        UserPage::Following => {
            let text = put("{0} Following", "");
            return titled(text.trim_matches(|c: char| c.is_whitespace() || c == ':')).into();
        }
        UserPage::RecentlyPlayedArtists => "Recently played artists",
    };
    t(text).into()
}

fn person(p: &ProfilePerson) -> EntityCard {
    EntityCard {
        uri: p.uri.clone(),
        title: p.name.clone(),
        kind: p.uri.kind(),
        images: p.images.clone(),
        round: true,
        subtitle: t(if p.is_artist { "Artist" } else { "Profile" }).into(),
        ..Default::default()
    }
}

fn playlist(p: &PlaylistSummary) -> EntityCard {
    EntityCard {
        uri: p.uri.clone(),
        title: p.name.clone(),
        kind: UriKind::Playlist,
        images: p.images.clone(),
        subtitle: p.owner.display_name.as_ref().into(),
        description: p
            .followers
            .filter(|n| *n > 0)
            .map_or_else(Default::default, |n| count("{0} Follower", "{0} Followers", n).into()),
        ..Default::default()
    }
}

fn profile_view<T>(
    ui: &mut Ui,
    v: &mut View,
    q: Query,
    stored: gravify_state::View<T>,
    show: impl FnOnce(&mut Ui, &mut View, &T),
) {
    use crate::motion::{PROFILE_SPINNER_SECONDS, PROFILE_TIMEOUT_SECONDS};
    use gravify_state::{Failure, View as Data};
    let key = ui.make_id(("profile-loading", &q));
    let overview = matches!(q, Query::Profile(_)) && matches!(v.app.page().route, Route::User(_, UserPage::Overview));
    if v.app.online {
        v.act(Action::Want(q));
    }
    match stored {
        Data::Ready(data) => {
            ui.ctx.set(key, None::<f64>);
            show(ui, v, data);
        }
        _ if !v.app.online || matches!(stored, Data::Failed(Failure::Offline)) => {
            ui.ctx.set(key, None::<f64>);
            let area = ui.available();
            let message = v.wrapped(ui, t("Not available while you're offline."), Text::TitleMedium, area.width(), 2);
            ui.painter().text_centered(area, &message, DARK.text, 1.0);
            v.mark(ui, "profile-offline", area);
        }
        Data::Failed(_) if !overview => widgets::failed(ui, v, &Failure::NotFound),
        _ => {
            let start = ui.ctx.try_get::<Option<f64>>(key).flatten().unwrap_or(ui.ctx.time);
            ui.ctx.set(key, Some(start));
            let elapsed = ui.ctx.time - start;
            if elapsed >= PROFILE_TIMEOUT_SECONDS {
                widgets::failed(ui, v, &Failure::NotFound);
            } else if elapsed >= PROFILE_SPINNER_SECONDS {
                widgets::loading(ui, v);
            } else {
                ui.ctx.request_repaint_after(std::time::Duration::from_secs_f64(PROFILE_SPINNER_SECONDS - elapsed));
            }
        }
    }
}

pub fn draw(ui: &mut Ui, v: &mut View, id: &Arc<str>, page: UserPage) {
    let store = &v.app.store;
    v.act(Action::Want(Query::Account));
    profile_view(ui, v, Query::Profile(id.clone()), store.profiles.view(id), |ui, v, p| {
        let me = store.account.view(&()).ready();
        let own = me.map_or(p.is_current_user, |a| a.uri == p.uri);
        let social = own || p.show_follows;
        if matches!(page, UserPage::Followers | UserPage::Following) && !social {
            widgets::failed(ui, v, &gravify_state::Failure::NotFound);
            return;
        }
        let sub = |ui: &mut Ui, v: &mut View, query: Query, rows: usize, of: &dyn Fn(usize) -> Option<EntityCard>| {
            widgets::scroll_page(ui, v, TopBar::default(), |ui, v| {
                subheading(ui, v, &title(page));
                grid(ui, v, rows, Some(query), 24., of);
            });
        };
        match page {
            UserPage::Overview => overview(ui, v, p, own),
            UserPage::RecentlyPlayedArtists => {
                let q = Query::RecentArtists(id.clone());
                profile_view(ui, v, q.clone(), store.recent_artists.view(id), |ui, v, items| {
                    sub(ui, v, q, items.len(), &|i| items.get(i).map(person));
                });
            }
            UserPage::Playlists => {
                let q = Query::PublicPlaylists(id.clone(), 0);
                profile_view(ui, v, q.clone(), store.public_playlists.view(id), |ui, v, list| {
                    sub(ui, v, q, list.rows.len(), &|i| list.rows.get(i).map(playlist));
                });
            }
            UserPage::Followers => {
                let q = Query::Followers(id.clone(), 0);
                profile_view(ui, v, q.clone(), store.followers.view(id), |ui, v, list| {
                    sub(ui, v, q, list.rows.len(), &|i| list.rows.get(i).map(person));
                });
            }
            UserPage::Following => {
                let q = Query::Following(id.clone(), 0);
                profile_view(ui, v, q.clone(), store.following.view(id), |ui, v, list| {
                    widgets::scroll_page(ui, v, TopBar::default(), |ui, v| {
                        subheading(ui, v, &title(page));
                        let index = &list.info;
                        let mut filter = 0;
                        if !index.artists.is_empty() && !index.profiles.is_empty() {
                            let key = ui.make_id("following-filter");
                            filter = ui.ctx.try_get(key).unwrap_or(0);
                            let area = ui.allocate(vec2(ui.available_width(), 52.0));
                            let mut at = area.min + vec2(header::inset(area.width()), 0.0);
                            for (i, label) in [t("All"), t("Artists"), t("Profiles")].into_iter().enumerate() {
                                let r = widgets::chip(ui, v, label, at, label, i == filter);
                                if r.clicked {
                                    filter = i;
                                    ui.ctx.set(key, i);
                                    ui.ctx.request_repaint();
                                }
                                v.mark(ui, label, r.rect);
                                v.mark(ui, format!("following-{label}"), r.rect);
                                at.x = r.rect.max.x + 8.0;
                            }
                        }
                        if filter == 0 {
                            grid(ui, v, list.rows.len(), Some(q), 0., |i| list.rows.get(i).map(person));
                        } else {
                            let indices = if filter == 1 { &index.artists } else { &index.profiles };
                            if let Some(i) = index.next {
                                v.act(Action::WantRows(q, i..i + 1));
                            }
                            grid(ui, v, indices.len(), None, 0., |i| list.rows.get(indices[i]).map(person));
                        }
                    });
                });
            }
        }
    });
}

fn overview(ui: &mut Ui, v: &mut View, p: &Profile, own: bool) {
    let store = &v.app.store;
    let account = store.account.view(&()).ready().filter(|_| own);
    let name = account.map_or(&p.display_name, |a| &a.display_name);
    let images = account.map_or(&p.images, |a| &a.images);
    let id = &p.username;
    let social = own || p.show_follows;
    if social {
        v.act(Action::Want(Query::Followers(id.clone(), 0)));
        v.act(Action::Want(Query::Following(id.clone(), 0)));
    }
    if own {
        v.act(Action::Want(Query::TopContent(TimeRange::ShortTerm)));
    } else {
        v.act(Action::Want(Query::ProfileActions(id.clone())));
    }
    let following = store.following.view(id).ready().filter(|_| social);
    let followers = store.followers.view(id).ready().filter(|_| social);
    let follows =
        following.is_some_and(|f| store.account.view(&()).ready().is_some_and(|a| f.info.people.contains(&a.uri)));
    let public = p.public_playlists.total.unwrap_or(p.public_playlists.items.len() as u64);
    let mut meta = Vec::new();
    if public > 0 {
        meta.push((count("{0} Public Playlist", "{0} Public Playlists", public), None));
    }
    if p.followers_count > 0 {
        meta.push((count("{0} Follower", "{0} Followers", p.followers_count), Some(UserPage::Followers)));
    }
    if p.following_count > 0 {
        meta.push((count("{0} Following", "{0} Following", p.following_count), Some(UserPage::Following)));
    }
    if follows {
        meta.push((t("(Follows you)").into(), None));
    }
    let height = header::height(ui);
    let top = ui.available();
    let color = widgets::tint(v, &p.images);
    let bar = TopBar { title: name, color, from: height, ..Default::default() };
    widgets::scroll_page(ui, v, bar, |ui, v| {
        let width = ui.available_width();
        let room = width - 3.0 * header::inset(width) - widgets::header_size(width, ui.ctx.screen.height()).0;
        let mut x = 0.0;
        let mut lines = 1;
        let mut labels = Vec::new();
        let bullet = v.text(ui, "•", Text::Small);
        let last = meta.len().saturating_sub(1);
        for (i, (label, page)) in meta.into_iter().enumerate() {
            // A bullet stays with the words before it when the line breaks.
            let behind = if i < last { 4.0 + bullet.size.x } else { 0.0 };
            let text = v.fit(ui, &label, Text::Small, (room - behind).max(1.0));
            if x > 0.0 && x + text.size.x + behind > room {
                lines += 1;
                x = 0.0;
            }
            labels.push((text.clone(), page, x, lines, i < last));
            x += text.size.x + behind + 4.0;
        }
        let h = header::header(
            ui,
            v,
            Header {
                images,
                kind: UriKind::User,
                color,
                shades: None,
                over: t("Profile"),
                title: name,
                description: None,
            },
            p.is_verified,
            lines,
            None,
        );
        let quiet = DARK.text.alpha(0.7);
        for (text, page, x, line, more) in labels {
            let at = h.by.min + vec2(x, (line - 1) as f32 * header::PROFILE_LINE);
            ui.painter().text(at, &text, if page.is_some() { DARK.text } else { quiet });
            if more {
                ui.painter().text(at + vec2(text.size.x + 4.0, 0.0), &bullet, quiet);
            }
            if let Some(page) = page.filter(|_| social) {
                let r = hit(ui, &title(page), Rect::from_min_size(at, text.size));
                v.mark(ui, format!("profile-{}", title(page).to_lowercase()), r.rect);
                if r.hovered {
                    widgets::underline(ui, r.rect, DARK.text);
                }
                if r.clicked {
                    v.act(Action::Go(Route::User(id.clone(), page).into()));
                }
            }
        }
        let avatar = hit(ui, "avatar", h.cover);
        let title_hit = hit(ui, "name", h.title);
        if !own {
            ui.arrow(&avatar);
            ui.arrow(&title_hit);
        }
        if own {
            v.tip(ui, &title_hit, t("Edit details"));
            if avatar.hovered || avatar.focused {
                photo_overlay(ui, v, h.cover);
            }
            if avatar.clicked || title_hit.clicked {
                v.act(Action::ShowDialog(Some(Dialog::EditProfile(p.uri.clone()))));
                if avatar.clicked {
                    v.act(Action::ChooseCover);
                }
            }
        }
        if avatar.secondary_clicked || title_hit.secondary_clicked {
            menu(ui, v, p, false);
        }
        let row = header::actions(ui, v, false, false, false);
        let at = vec2(row.min.x, row.center().y);
        let end = if own {
            let r = widgets::icon_button(
                ui,
                v,
                "settings",
                at + vec2(12.0, 0.0),
                Icon::Settings,
                24.0,
                false,
                true,
                t("Go to settings"),
            );
            v.mark(ui, "Go to settings", r.rect);
            if r.clicked {
                v.act(Action::Go(Location::from(Route::Settings).with("highlight", "publish_new_playlists")));
            }
            at.x + 24.0
        } else if p.allow_follows {
            header::follow(ui, v, &p.uri, at, p.is_following)
        } else {
            at.x - 16.0
        };
        if header::page_more(ui, v, vec2(end, at.y), name) {
            menu(ui, v, p, own);
        }
        let start = ui.next_pos().y;
        if own {
            let top = store.top_content.view(&TimeRange::ShortTerm).ready();
            let artists = top.map_or(&p.top_artists, |t| &t.artists);
            shelf(
                ui,
                v,
                top::ARTISTS,
                Route::TopArtists,
                artists.total.unwrap_or(artists.items.len() as u64) as usize,
                |i| artists.items.get(i).cloned(),
            );
            if v.app.user_top_tracks {
                top::tracks(ui, v, top.map_or(&p.top_tracks, |t| &t.tracks), false);
            }
        }
        let route = |page| Route::User(id.clone(), page);
        shelf(ui, v, &title(UserPage::Playlists), route(UserPage::Playlists), public as usize, |i| {
            p.public_playlists.items.get(i).map(playlist)
        });
        shelf(
            ui,
            v,
            &title(UserPage::RecentlyPlayedArtists),
            route(UserPage::RecentlyPlayedArtists),
            p.recent_artists.len(),
            |i| p.recent_artists.get(i).map(person),
        );
        if let Some(list) = followers {
            shelf(ui, v, &title(UserPage::Followers), route(UserPage::Followers), list.rows.len(), |i| {
                list.rows.get(i).map(person)
            });
        }
        if let Some(list) = following {
            shelf(ui, v, &title(UserPage::Following), route(UserPage::Following), list.rows.len(), |i| {
                list.rows.get(i).map(person)
            });
        }
        if start == ui.next_pos().y
            && (!social || following.is_some() && followers.is_some())
            && (!own || store.top_content.view(&TimeRange::ShortTerm).ready().is_some())
        {
            let area = ui.allocate(vec2(width, 120.0));
            let text = v.text(ui, t("No recent activity."), Text::TitleMedium);
            ui.painter().text_centered(area, &text, DARK.text, 1.0);
            v.mark(ui, "No recent activity.", area);
        }
    });
    if v.scroll.top >= height
        && hit(ui, "sticky-profile", rect(top.min.x, top.min.y, top.width(), 64.0)).secondary_clicked
    {
        menu(ui, v, p, false);
    }
}

fn hit(ui: &mut Ui, key: &str, area: Rect) -> Response {
    let id = ui.make_id(key);
    ui.focusable(id);
    ui.interact(id, area, Sense::Click)
}

fn menu(ui: &Ui, v: &mut View, p: &Profile, edit: bool) {
    v.open_menu(ui, Subject::one(&p.uri, &p.display_name, None));
    if let Some(menu) = v.local.menu.as_mut().filter(|_| edit) {
        let action = Action::ShowDialog(Some(Dialog::EditProfile(p.uri.clone())));
        let label = t("Edit profile").into();
        menu.entries.insert(0, Entry::Item { label, icon: None, enabled: v.app.online, action });
    }
}

fn photo_overlay(ui: &mut Ui, v: &View, r: Rect) {
    ui.painter().fill(r, Corner::Circular(r.width() / 2.0), OVER_MEDIA.press);
    ui.painter().icon(r.center() - vec2(0.0, 12.0), 32.0, Icon::Pencil, OVER_MEDIA.text);
    let text = v.text(ui, t("Choose photo"), Text::SmallBold);
    ui.painter().text_centered(r.translate(vec2(0.0, 20.0)), &text, OVER_MEDIA.text, 1.0);
}

fn subheading(ui: &mut Ui, v: &mut View, label: &str) {
    ui.space(64.);
    let width = ui.available_width();
    let area = ui.allocate(vec2(width, 48.)).shrink2(vec2(header::inset(width), 0.));
    let text = v.fit(ui, label, Text::TitleMedium, area.width());
    ui.painter().text(vec2(area.min.x, area.max.y - text.size.y), &text, DARK.text);
    v.mark(ui, label, area);
    v.mark(ui, "rich-title-row-shelf-header", area);
    ui.space(32.);
}

pub(super) fn heading(ui: &mut Ui, v: &mut View, label: &str, private: bool, all: Option<Route>) {
    let width = ui.available_width();
    let side = header::inset(width);
    let area = ui.allocate(vec2(width, if private { 59.0 } else { 56.0 })).shrink2(vec2(side, 0.0));
    let at = area.min + vec2(0.0, if private { 0.0 } else { 19.0 });
    let more = all.map(|route| (route, v.text(ui, t("Show all"), Text::SmallBold)));
    let taken = more.as_ref().map_or(0.0, |(_, text)| text.size.x + 24.0);
    let layout = v.fit(ui, known(label), Text::TitleSmall, area.width() - taken);
    ui.painter().text(at, &layout, DARK.text);
    if private {
        v.write(ui, at + vec2(0.0, 31.0), t("Only visible to you"), Text::Small, DARK.subdued);
    }
    v.mark(ui, label, area);
    v.mark(ui, "rich-title-row-shelf-header", rect(area.min.x, area.min.y, area.width(), area.height() - 8.));
    if let Some((route, text)) = more {
        let place = Rect::from_min_size(vec2(area.max.x - text.size.x, area.max.y - 29.0), text.size);
        let id = ui.make_id(label);
        let all = widgets::show_all(ui, v, id, place, t("Show all"), &text);
        // The title leads to the same page and shows it.
        let name = Rect::from_min_size(at, layout.size);
        let title = hit(ui, &format!("title-{label}"), name);
        if title.hovered {
            ui.ctx.cursor = Cursor::Pointer;
            widgets::underline(ui, name, DARK.text);
        }
        if all || title.clicked {
            v.act(Action::Go(route.into()));
        }
    }
}

fn shelf(ui: &mut Ui, v: &mut View, label: &str, route: Route, count: usize, of: impl Fn(usize) -> Option<EntityCard>) {
    if count == 0 || of(0).is_none() {
        return;
    }
    let start = ui.next_pos();
    let n = columns(ui.available_width());
    heading(ui, v, label, route == Route::TopArtists, (count > n).then_some(route));
    grid(ui, v, count.min(n), None, 0., of);
    let height = (ui.next_pos().y - start.y).max(260.0);
    let width = ui.available_width();
    v.mark(
        ui,
        "component-shelf",
        Rect::from_min_size(start, vec2(width, height)).shrink2(vec2(header::inset(width), 0.)),
    );
    ui.space(40.0 + height - (ui.next_pos().y - start.y));
}

fn columns(width: f32) -> usize {
    widgets::columns(width - 2.0 * (header::inset(width) - 12.0))
}

pub(super) fn grid(
    ui: &mut Ui,
    v: &mut View,
    count: usize,
    q: Option<Query>,
    gap: f32,
    of: impl Fn(usize) -> Option<EntityCard>,
) {
    let side = header::inset(ui.available_width()) - 12.0;
    let visible = widgets::grid_with(ui, v, count, side, gap, of);
    if let Some(q) = q.filter(|_| !visible.is_empty()) {
        v.act(Action::WantRows(q, visible));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_playlist_shows_its_followers_or_else_its_owner() {
        let mut p = PlaylistSummary { followers: Some(1204), ..Default::default() };
        p.owner.display_name = "Mira Holt".into();
        assert_eq!(&*playlist(&p).description, "1,204 Followers");
        p.followers = Some(0);
        assert_eq!(&*playlist(&p).description, "");
        assert_eq!(&*playlist(&p).subtitle, "Mira Holt");
    }
}
