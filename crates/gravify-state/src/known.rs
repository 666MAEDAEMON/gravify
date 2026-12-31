//! What is known about a page before it has been loaded. Whatever leads to a page shows its name and cover, so the page
//! can begin with them instead of with nothing.

use crate::feeds::Recent;
use crate::store::{Store, Text};
use gravify_model::{EntityCard, ImageSet, RgbColor, SearchTopResult, Track, Uri};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Known {
    pub name: Text,
    pub images: ImageSet,
    pub color: Option<RgbColor>,
    /// Who a playlist belongs to, from everything that says so: the user name, which is often empty, and the shown name.
    pub owners: Vec<(Text, Text)>,
}

/// Collects from everything that mentions `uri`: one place has the color, another the cover.
struct Search<'a> {
    uri: &'a Uri,
    found: Known,
}

impl Search<'_> {
    fn add(&mut self, uri: &Uri, name: &Text, images: &ImageSet, color: Option<RgbColor>) {
        if uri != self.uri {
            return;
        }
        if self.found.name.is_empty() {
            self.found.name = name.clone();
        }
        if self.found.images.is_empty() {
            self.found.images = images.clone();
        }
        self.found.color = self.found.color.or(color);
    }

    fn owner(&mut self, uri: &Uri, username: &Text, name: &Text) {
        if uri == self.uri && !(username.is_empty() && name.is_empty()) {
            self.found.owners.push((username.clone(), name.clone()));
        }
    }

    fn card(&mut self, c: &EntityCard) {
        self.add(&c.uri, &c.title, &c.images, c.color);
        self.owner(&c.uri, &c.owner, &c.subtitle);
        if let Some(t) = &c.track {
            self.track(t);
        }
    }

    fn track(&mut self, t: &Track) {
        if let Some(a) = &t.album {
            self.add(&a.uri, &a.name, &t.images, t.color);
        }
        for a in t.artists.iter() {
            self.add(&a.uri, &a.name, &ImageSet::default(), None);
        }
    }
}

impl Store {
    /// Goes through everything that is loaded, so ask once for a page and not in every frame.
    pub fn known(&self, uri: &Uri) -> Option<Known> {
        let mut s = Search { uri, found: Known::default() };
        for (_, l) in self.library.values().flat_map(|l| l.rows.loaded()) {
            s.add(&l.uri, &l.name, &l.images, l.color);
            s.owner(&l.uri, &l.owner, &l.subtitle);
        }
        let home = self.home.values().flat_map(|h| &h.sections).flat_map(|h| &h.items);
        let sections = self.home_sections.values().flat_map(|l| l.rows.loaded()).map(|(_, c)| c);
        let browse = self.browse_pages.values().flat_map(|b| &b.sections).flat_map(|b| &b.items);
        let typed = self.suggestions.values().flat_map(|t| &t.entities);
        let artist = self.artists.values().flat_map(|a| {
            [&a.discovered, &a.playlists, &a.related_artists, &a.appears_on].into_iter().flat_map(|l| l.iter())
        });
        let shelves = self.shelves.values().flatten();
        let recents = self.recents.values().flat_map(|h| &h.entries).filter_map(|r| match r {
            Recent::Item(entry) => Some(&entry.item),
            Recent::Date(_) => None,
        });
        let releases = self.releases.values().flatten().map(|r| &r.card);
        for card in home.chain(sections).chain(browse).chain(typed).chain(artist).chain(shelves).chain(recents) {
            s.card(card);
        }
        releases.for_each(|card| s.card(card));
        for r in self.search_all.values() {
            let lists = [&r.albums, &r.artists, &r.playlists, &r.podcasts, &r.audiobooks];
            r.top_results.iter().chain(lists.into_iter().flat_map(|l| &l.items)).for_each(|card| s.card(card));
            r.tracks.items.iter().for_each(|t| s.track(t));
            match &r.top_result {
                Some(SearchTopResult::Entity(card)) => s.card(card),
                Some(SearchTopResult::Track(t)) => s.track(t),
                None => {}
            }
        }
        for (_, r) in self.search.values().flat_map(|l| l.rows.loaded()) {
            match r {
                SearchTopResult::Entity(card) => s.card(card),
                SearchTopResult::Track(t) => s.track(t),
            }
        }
        for r in self.recent_searches.values().flatten() {
            s.add(&r.uri, &r.title, &r.images, r.color);
        }
        for (_, a) in self.discographies.values().flat_map(|l| l.rows.loaded()) {
            s.add(&a.uri, &a.name, &a.images, a.color);
        }
        for (_, p) in self.public_playlists.values().flat_map(|l| l.rows.loaded()) {
            s.add(&p.uri, &p.name, &p.images, p.color);
            s.owner(&p.uri, &p.owner.username, &p.owner.display_name);
        }
        for (_, row) in self.playlists.values().flat_map(|l| l.rows.loaded()) {
            if let gravify_model::PlaylistItemContent::Track(t) = &row.content {
                s.track(t);
            }
        }
        self.liked.values().flat_map(|l| l.rows.loaded()).for_each(|(_, t)| s.track(t));
        self.albums.values().flat_map(|l| l.rows.loaded()).for_each(|(_, t)| s.track(t));
        self.tracks.values().for_each(|t| s.track(t));
        self.concerts.mentions(|uri, name, images, color| s.add(uri, name, images, color));
        for a in self.artists.values() {
            // An event without a name goes by the artist.
            for c in &a.concerts {
                s.add(&c.uri, if c.title.is_empty() { &a.name } else { &c.title }, &ImageSet::default(), None);
            }
        }
        for c in self.now_playing.values().filter_map(|n| n.tour.as_ref()).flat_map(|t| &t.concerts) {
            s.add(&c.uri, &c.title, &ImageSet::default(), None);
        }
        (!s.found.name.is_empty()).then_some(s.found)
    }
}
