//! What the middle panel shows. One file per page.

mod album;
pub(crate) use album::date as release_day;
pub(crate) mod artist;
pub(crate) use artist::announce as announce_artist;
mod audiobook;
mod author;
mod browse;
pub(crate) mod concert;
pub(crate) use concert::{announce as announce_concert, map};
mod concerts;
pub(crate) use concerts::{genres_of, place_name};
mod discover;
mod episode;
mod genre;
pub(crate) mod home;
mod liked;
mod local_files;
pub(crate) mod lyrics;
pub(crate) mod music;
pub(crate) mod notifications;
mod people_header;
mod playlist;
pub(crate) mod playlist_mix;
pub(crate) mod profile;
mod recents;
pub(crate) mod search;
mod section;
pub(crate) mod settings;
pub(crate) mod show;
pub(crate) mod sign_in;
pub(crate) mod themes;
mod top;
mod track;
pub(crate) mod translation;
mod whats_new;
pub(crate) mod your_episodes;

use crate::theme::LIKED;
use crate::view::View;
use crate::words::t;
use gravify_model::Uri;
use gravify_state::{App, Known, Route};
use rust_glass::Ui;

/// One page takes the place of another.
#[derive(Default)]
pub(crate) struct Turn {
    /// Name and cover of the page that may still have to be loaded.
    pub known: Option<Known>,
    /// The title as it was drawn while the page was loading, and how far below the top of the header.
    pub title: Option<(f32, std::rc::Rc<rust_glass::text::TextLayout>)>,
}

impl Turn {
    pub fn begin(&mut self, app: &App) {
        let to = &app.page().route;
        self.known = match to {
            Route::LikedSongs => {
                Some(Known { name: t("Liked Songs").into(), color: Some(LIKED), ..Default::default() })
            }
            _ => subject(to).and_then(|uri| app.store.known(&uri)),
        };
        self.title = None;
    }
}

/// Typing in the search field and choosing a filter change the address, not the page.
pub(crate) fn same_place(a: &Route, b: &Route) -> bool {
    use Route::*;
    match (a, b) {
        (Search { .. } | RecentSearches, Search { .. } | RecentSearches) => true,
        (Concerts | Events { .. }, Concerts | Events { .. }) => true,
        (Artist(a, x), Artist(b, y)) => a == b && std::mem::discriminant(x) == std::mem::discriminant(y),
        _ => a == b,
    }
}

fn subject(route: &Route) -> Option<Uri> {
    Some(match route {
        Route::Artist(id, _) => Uri::artist(id),
        Route::Album(id) => Uri::album(id),
        Route::Playlist(id) => Uri::playlist(id),
        Route::Show(id) => Uri::show(id),
        Route::Concert(id) => return concert::uri(id),
        _ => return None,
    })
}

pub fn draw(ui: &mut Ui, v: &mut View) {
    crate::watch_feed::over(ui, v, page)
}

fn page(ui: &mut Ui, v: &mut View) {
    let app = v.app;
    match &app.page().route {
        Route::Extensions => crate::extensions::installed(ui, v),
        Route::Numbers => crate::extensions::numbers::page(ui, v),
        Route::Extension(id, key) => crate::extensions::page(ui, v, id, key),
        Route::Artist(id, page) => artist::draw(ui, v, &Uri::artist(id), *page),
        Route::Album(id) => album::draw(ui, v, &Uri::album(id), false),
        Route::Prerelease(id) => album::draw(ui, v, &Uri::prerelease(id), true),
        Route::LikedSongs => liked::draw(ui, v),
        Route::Lyrics => lyrics::draw(ui, v),
        Route::Home => home::draw(ui, v),
        Route::Browse => browse::draw(ui, v),
        Route::Genre(id) => genre::draw(ui, v, id),
        Route::Section(id) => section::draw(ui, v, id),
        Route::Search { query, category } => search::draw(ui, v, query, *category),
        Route::RecentSearches => search::recent(ui, v),
        Route::Track(id) => track::draw(ui, v, &Uri::track(id)),
        Route::Playlist(id) => playlist::draw(ui, v, &Uri::playlist(id)),
        Route::User(id, page) => profile::draw(ui, v, id, *page),
        Route::TopArtists => top::draw(ui, v, false),
        Route::TopTracks => top::draw(ui, v, true),
        Route::Show(id) => show::draw(ui, v, &Uri::show(id)),
        Route::Episode(id) => episode::draw(ui, v, &Uri::episode(id)),
        Route::WhatsNew => whats_new::draw(ui, v),
        Route::Recents => recents::draw(ui, v),
        Route::YourEpisodes => your_episodes::draw(ui, v),
        Route::LocalFiles => local_files::draw(ui, v),
        Route::Author(id) => author::draw(ui, v, id, false),
        Route::Bibliography(id) => author::draw(ui, v, id, true),
        Route::Concert(id) => concert::draw(ui, v, id),
        Route::Settings => settings::draw(ui, v),
        Route::Themes => themes::draw(ui, v),
        Route::Unknown(_) => crate::widgets::failed(ui, v, &gravify_state::Failure::NotFound),
        Route::Concerts | Route::Events { .. } => concerts::draw(ui, v),
    }
}
