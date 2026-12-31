use super::profile::{grid, heading};
use crate::selection::Caps;
use crate::{
    widgets::{self, Column, Song, TopBar, TrackList},
    View,
};
use gravify_model::{Page, TimeRange, Track, Uri};
use gravify_state::{Action, Query, Route, UserPage};

use rust_glass::Ui;
pub(super) const ARTISTS: &str = "Top artists this month";
const TRACKS: &str = "Top tracks this month";

pub fn draw(ui: &mut Ui, v: &mut View, songs: bool) {
    if songs && !v.app.user_top_tracks {
        v.act(Action::Want(Query::Account));
        if let Some(a) = v.app.store.account.view(&()).ready() {
            v.act(Action::Replace(Route::User(a.username.clone(), UserPage::Overview).into()));
        }
        return;
    }
    let range = TimeRange::ShortTerm;
    widgets::view(ui, v, Query::TopContent(range), v.app.store.top_content.view(&range), |ui, v, top| {
        widgets::scroll_page(ui, v, TopBar::default(), |ui, v| {
            ui.space(64.0);
            if songs {
                tracks(ui, v, &top.tracks, true);
            } else if !top.artists.items.is_empty() {
                heading(ui, v, ARTISTS, true, None);
                grid(ui, v, top.artists.items.len().min(100), None, 0., |i| top.artists.items.get(i).cloned());
            }
        });
    });
}

pub(super) fn tracks(ui: &mut Ui, v: &mut View, page: &Page<Track>, full: bool) {
    let items: Vec<_> =
        page.items.iter().take(100).filter(|t| t.album.is_some()).take(if full { 100 } else { 4 }).collect();
    if items.is_empty() {
        return;
    }
    let all = !full && page.total.unwrap_or(page.items.len() as u64) > 4;
    heading(ui, v, TRACKS, true, all.then_some(Route::TopTracks));
    let context = Uri::from_api("spotify:top:tracks").unwrap_or_default();
    let list = TrackList {
        context: &context,
        count: items.len(),
        columns: &[Column::Index, Column::Title, Column::Album, Column::Duration],
        covers: true,
        compact: false,
        header: full,
        query: None,
        caps: Caps { multiple: true, select_mode: true },
        offer: None,
    };
    widgets::track_list(ui, v, &list, |i| items.get(i).map(|t| Song::from(*t)));
    ui.space(40.0);
}
