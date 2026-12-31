//! Music pages keep the server's row numbers intact. Only the presentation order changes.
use crate::Rows;
use gravify_model::{
    AlbumSummary, Episode, KeyNotation, Playlist, PlaylistItem, PlaylistItemContent, Track, Uri, UriKind,
};
use std::collections::HashMap;
use std::sync::Arc;

pub use gravify_model::music::{AlbumPage, ArtistDetails, Concert};

/// Album positions in the discography. Keep track counts in the prefix sums,
/// so the interface can change the row height without another sort.
pub struct Releases {
    pub key: (u64, bool, bool),
    pub indices: Vec<usize>,
    tracks: Vec<usize>,
}

impl Releases {
    pub fn build(rows: &Rows<AlbumSummary>, name: bool, ascending: bool) -> Self {
        let mut releases: Vec<_> = rows.loaded().collect();
        if name {
            releases.sort_by_cached_key(|(_, a)| a.name.to_lowercase());
        } else {
            releases.sort_by_key(|(_, a)| {
                let date = &a.release_date;
                (date.year, date.month, date.day)
            });
        }
        if !ascending {
            releases.reverse()
        }
        let mut indices = Vec::with_capacity(releases.len());
        let mut tracks = vec![0usize];
        for (i, a) in releases {
            indices.push(i);
            let total = tracks.last().unwrap().saturating_add(a.track_count.unwrap_or(0) as usize);
            tracks.push(total)
        }
        Self { key: (rows.revision(), name, ascending), indices, tracks }
    }

    pub fn offset(&self, i: usize, header: f32, row: f32) -> f32 {
        i as f32 * header + self.tracks[i] as f32 * row
    }
    pub fn at(&self, y: f32, header: f32, row: f32) -> usize {
        let mut left = 0;
        let mut right = self.indices.len();
        while left < right {
            let mid = (left + right) / 2;
            if self.offset(mid + 1, header, row) <= y {
                left = mid + 1
            } else {
                right = mid
            }
        }
        left
    }
}

#[derive(Default)]
pub struct Discs {
    checked: usize,
    revision: u64,
    starts: Vec<usize>,
}

impl Discs {
    /// One bounded batch per frame. Never renumber the data rows.
    pub fn update(&mut self, rows: &Rows<Track>) -> bool {
        if self.revision != rows.revision() {
            self.revision = rows.revision();
            self.checked = 0;
            self.starts.clear()
        }
        while self.checked < rows.len() && self.starts.len() <= 10 {
            let i = self.checked;
            let Some(track) = rows.get(i) else { return false };
            if i == 0
                || track.track_number == 1
                || rows
                    .get(i - 1)
                    .is_some_and(|prev| track.track_number < prev.track_number || track.disc_number > prev.disc_number)
            {
                self.starts.push(i)
            }
            self.checked += 1;
            if self.checked.is_multiple_of(100) {
                return self.checked < rows.len();
            }
        }
        false
    }
    pub fn starts(&self) -> &[usize] {
        if (2..=10).contains(&self.starts.len()) {
            &self.starts
        } else {
            &[]
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Sort {
    #[default]
    Custom,
    Title,
    Artist,
    Album,
    Added,
    Duration,
    /// The last three come with the extension [`crate::BuiltIn::MoreOrders`].
    Plays,
    Tempo,
    Key,
}

impl Sort {
    /// It goes by what the server is asked for apart from the rows.
    pub fn by_sound(self) -> bool {
        matches!(self, Self::Tempo | Self::Key)
    }
}

/// The orders of the saved episodes. docs/spec/show-and-episode.md, section 6.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum EpisodeOrder {
    Title,
    #[default]
    Added,
    Released,
    Show,
}

/// How the saved episodes are ordered. Dates begin with the newest and names with A, unless it is `turned`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct EpisodeSort {
    pub by: EpisodeOrder,
    pub turned: bool,
}

impl EpisodeSort {
    pub fn descending(self) -> bool {
        matches!(self.by, EpisodeOrder::Added | EpisodeOrder::Released) != self.turned
    }

    /// Places in the list of the server, which begins with what was saved last.
    pub fn places<'a>(self, episodes: impl Iterator<Item = (usize, &'a Episode)>) -> Vec<usize> {
        let mut found: Vec<_> = episodes
            .map(|(place, e)| {
                let key = match self.by {
                    EpisodeOrder::Added => String::new(),
                    EpisodeOrder::Title => e.name.to_lowercase(),
                    EpisodeOrder::Released => e.release_date.as_deref().unwrap_or_default().to_owned(),
                    EpisodeOrder::Show => e.show_name.to_lowercase(),
                };
                (key, place)
            })
            .collect();
        match self.by {
            EpisodeOrder::Added if self.turned => found.reverse(),
            EpisodeOrder::Added => {}
            _ if self.descending() => found.sort_by(|a, b| b.0.cmp(&a.0)),
            _ => found.sort_by(|a, b| a.0.cmp(&b.0)),
        }
        found.into_iter().map(|(_, place)| place).collect()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Tag {
    pub name: Arc<str>,
    pub tracks: std::collections::HashSet<Uri>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Filter {
    pub tag: Option<Arc<Tag>>,
    pub text: String,
    pub by: Sort,
    pub descending: bool,
    /// What was known about tempo and key: see [`crate::store::Audio::revision`]. Only for the orders by them.
    pub sound: u64,
}

impl Filter {
    pub fn active(&self) -> bool {
        self.tag.is_some() || self.by != Sort::Custom || !self.text.trim().is_empty()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MixColumn {
    Bpm,
    Key,
    Waveform,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Setting {
    /// An entry of the sort menu.
    Sort(Sort),
    /// An entry of the sort menu of the saved episodes.
    Episodes(EpisodeOrder),
    /// The title of a column, with the orders behind it one after the other. `own` when the list has an order of its own.
    Heading {
        orders: &'static [Sort],
        own: bool,
    },
    Column(Sort),
    MixColumn {
        column: MixColumn,
        mixed_playlist: bool,
    },
    KeyNotation {
        camelot: bool,
    },
    Compact(bool),
    CompactAlbum(bool),
    DiscographyGrid(bool),
    DiscographyByName(bool),
}

#[derive(Default)]
pub struct Settings {
    pub by: Sort,
    pub descending: bool,
    pub episodes: EpisodeSort,
    pub compact: bool,
    pub compact_album: bool,
    pub hidden_columns: Vec<Sort>,
    /// Mix-specific columns explicitly enabled on standard playlists (all three hidden by default).
    pub shown_standard_mix_columns: Vec<MixColumn>,
    /// Mix-specific columns explicitly hidden on mixed playlists (BPM & Key visible by default).
    pub hidden_mixed_columns: Vec<MixColumn>,
    /// Whether the Waveform column is shown on mixed playlists (hidden by default per `51234`).
    pub show_mixed_waveform: bool,
    pub key_notation: KeyNotation,
    /// Hide belongs to a context, so the track remains available on other pages.
    pub hidden: std::collections::HashSet<(Uri, Uri)>,
    pub grid: bool,
    pub by_name: bool,
    pub ascending: bool,
}

impl Settings {
    /// Whether a mix column (BPM, Key, Waveform) is currently visible for a playlist.
    pub fn mix_column_visible(&self, column: MixColumn, mixed_playlist: bool) -> bool {
        if mixed_playlist {
            match column {
                MixColumn::Waveform => self.show_mixed_waveform,
                MixColumn::Bpm | MixColumn::Key => !self.hidden_mixed_columns.contains(&column),
            }
        } else {
            self.shown_standard_mix_columns.contains(&column)
        }
    }

    pub(crate) fn leave_page(&mut self) {
        self.by = Sort::Custom;
        self.descending = false;
        self.episodes = EpisodeSort::default();
    }

    pub(crate) fn apply(&mut self, change: Setting) {
        match change {
            Setting::Column(column) => {
                if let Some(pos) = self.hidden_columns.iter().position(|c| *c == column) {
                    self.hidden_columns.remove(pos);
                } else {
                    self.hidden_columns.push(column);
                }
            }
            Setting::MixColumn { column, mixed_playlist } => {
                if mixed_playlist {
                    match column {
                        MixColumn::Waveform => self.show_mixed_waveform = !self.show_mixed_waveform,
                        MixColumn::Bpm | MixColumn::Key => {
                            if let Some(pos) = self.hidden_mixed_columns.iter().position(|c| *c == column) {
                                self.hidden_mixed_columns.remove(pos);
                            } else {
                                self.hidden_mixed_columns.push(column);
                            }
                        }
                    }
                } else if let Some(pos) = self.shown_standard_mix_columns.iter().position(|c| *c == column) {
                    self.shown_standard_mix_columns.remove(pos);
                } else {
                    self.shown_standard_mix_columns.push(column);
                }
            }
            Setting::KeyNotation { camelot } => self.key_notation.toggle(camelot),
            Setting::Sort(by) => {
                self.descending = if self.by == by {
                    by != Sort::Custom && !self.descending
                } else {
                    matches!(by, Sort::Added | Sort::Plays)
                };
                self.by = by;
            }
            Setting::Episodes(by) => {
                let turned = self.episodes.by == by && !self.episodes.turned;
                self.episodes = EpisodeSort { by, turned };
            }
            Setting::Heading { orders, own } => {
                // Each order runs up, then down. Behind the last one comes the own order of the list, or the first again.
                let next =
                    orders.iter().position(|o| *o == self.by).map_or(0, |at| 2 * at + usize::from(self.descending) + 1);
                (self.by, self.descending) = match orders.get(next / 2) {
                    Some(by) => (*by, next % 2 == 1),
                    None if own => (Sort::Custom, false),
                    None => (orders.first().copied().unwrap_or_default(), false),
                };
            }
            Setting::Compact(on) => self.compact = on,
            Setting::CompactAlbum(on) => self.compact_album = on,
            Setting::DiscographyGrid(on) => self.grid = on,
            Setting::DiscographyByName(on) => {
                self.ascending = self.by_name == on && !self.ascending;
                self.by_name = on;
            }
        }
    }
}

pub fn owns(p: &Playlist, username: &str) -> bool {
    !username.is_empty() && username == p.owner.username.as_ref()
}
pub fn editable(p: &Playlist, username: &str) -> bool {
    owns(p, username)
        || (p.collaborative && !username.is_empty() && p.collaborators.iter().any(|c| c.username.as_ref() == username))
}

pub fn pasted(text: &str) -> Arc<[Uri]> {
    text.lines()
        .filter_map(|line| Uri::parse(line).ok())
        .filter(|u| matches!(u.kind(), UriKind::Track | UriKind::Episode | UriKind::Local) && !u.id().is_empty())
        .collect()
}

pub trait Item {
    /// The address, the name, the album or show and the length. Asked for every row of a list, so it builds nothing.
    fn content(&self) -> (&Uri, &str, &str, u64);
    /// The names of all artists in one text, which is built anew each time.
    fn artists(&self) -> String;
    fn added(&self) -> &str;
    /// How often a song was played by everybody, where the server says it with the row.
    fn plays(&self) -> Option<u64> {
        None
    }

    /// Spotify says that something is here and nothing about it, for example an episode that is blocked by law in this
    /// country. The official client has no row for it either.
    fn withheld(&self) -> bool {
        let (uri, name, _, duration) = self.content();
        name.is_empty() && duration == 0 && uri.kind() != UriKind::Local
    }

    /// Tells the row from all others of its list.
    fn id(&self) -> &str {
        self.content().0.as_str()
    }
}
impl Item for Track {
    fn id(&self) -> &str {
        self.uri.as_str()
    }
    fn content(&self) -> (&Uri, &str, &str, u64) {
        (&self.uri, &self.name, self.album.as_ref().map_or("", |a| &a.name), self.duration_ms)
    }
    fn artists(&self) -> String {
        self.artist_names()
    }
    fn added(&self) -> &str {
        self.added_at.as_deref().unwrap_or_default()
    }
    fn plays(&self) -> Option<u64> {
        self.playcount
    }
}
impl Item for PlaylistItem {
    fn id(&self) -> &str {
        if self.uid.is_empty() {
            return self.content.uri().as_str();
        }
        &self.uid
    }
    fn content(&self) -> (&Uri, &str, &str, u64) {
        match &self.content {
            PlaylistItemContent::Track(t) => t.content(),
            PlaylistItemContent::Episode(e) => (&e.uri, &e.name, &e.show_name, e.duration_ms),
        }
    }
    fn artists(&self) -> String {
        match &self.content {
            PlaylistItemContent::Track(t) => t.artist_names(),
            PlaylistItemContent::Episode(e) => e.publisher.to_string(),
        }
    }
    fn added(&self) -> &str {
        self.added_at.as_deref().unwrap_or_default()
    }
    fn plays(&self) -> Option<u64> {
        self.content.as_track()?.playcount
    }
}

/// The places of withheld rows. Lists are shown without them, but the server counts them.
#[derive(Clone, Debug, Default)]
pub struct Gaps {
    pub revision: u64,
    at: Vec<usize>,
}

impl Gaps {
    pub fn of<T: Item>(rows: &Rows<T>) -> Self {
        Self { revision: rows.revision(), at: rows.loaded().filter(|(_, r)| r.withheld()).map(|(i, _)| i).collect() }
    }

    pub fn len(&self) -> usize {
        self.at.len()
    }

    pub fn is_empty(&self) -> bool {
        self.at.is_empty()
    }

    pub fn same_places(&self, other: &Self) -> bool {
        self.at == other.at
    }

    /// The place in the server's list of the row that is shown at `i`.
    pub fn source(&self, i: usize) -> usize {
        self.at.iter().fold(i, |i, gap| if *gap <= i { i + 1 } else { i })
    }

    /// Where a row of the server's list is shown.
    pub fn shown(&self, source: usize) -> Option<usize> {
        self.at.binary_search(&source).err().map(|before| source - before)
    }

    /// How many rows are shown before a place in the server's list.
    pub fn shown_before(&self, source: usize) -> usize {
        source - self.at.partition_point(|gap| *gap < source)
    }
}

/// Where the rows at `places` of a list are in a newer version of it. A row that is gone, or not loaded there, is left out,
/// and so is one that nobody has seen, unless both are the same version.
pub fn moved<T: Item>(old: &Rows<T>, new: &Rows<T>, places: impl Iterator<Item = usize>) -> HashMap<usize, usize> {
    let (mut found, mut lost) = (HashMap::new(), HashMap::new());
    for at in places {
        match old.get(at) {
            Some(row) if new.get(at).is_none_or(|new| new.id() != row.id()) => drop(lost.insert(row.id(), at)),
            None if old.version() != new.version() => {}
            _ => drop(found.insert(at, at)),
        }
    }
    if !lost.is_empty() {
        found.extend(new.loaded().filter_map(|(to, row)| Some((lost.remove(row.id())?, to))));
    }
    found
}

#[derive(Debug)]
pub struct Order {
    pub revision: u64,
    pub filter: Filter,
    pub indices: Vec<usize>,
    positions: Vec<Option<usize>>,
    pub items: Arc<[Uri]>,
    /// Songs the order knows no tempo or key of. They stand at the end.
    pub unknown: Vec<Uri>,
}

impl Order {
    /// Run on a worker with a shared snapshot of the completed pages.
    pub fn build<T: Item>(rows: &Rows<T>, filter: Filter) -> Option<Self> {
        Self::build_by(rows, filter, |_| None)
    }

    /// `sound` says what an order by tempo or key goes by.
    pub fn build_by<T: Item>(rows: &Rows<T>, filter: Filter, sound: impl Fn(&Uri) -> Option<u64>) -> Option<Self> {
        if !rows.is_complete() {
            return None;
        }
        let text = filter.text.to_lowercase();
        let words: Vec<_> = text.split_whitespace().collect();
        let mut matches = Vec::new();
        for (index, item) in rows.loaded() {
            let (uri, name, album, duration) = item.content();
            if item.withheld() {
                continue;
            }
            if filter.tag.as_ref().is_some_and(|tag| !tag.tracks.contains(uri)) {
                continue;
            }
            let title = name.to_lowercase();
            let artist = item.artists().to_lowercase();
            let album = album.to_lowercase();
            if !words.iter().all(|w| title.contains(w) || artist.contains(w) || album.contains(w)) {
                continue;
            }
            let key = match filter.by {
                Sort::Custom => (0, String::new()),
                Sort::Title => (0, title),
                Sort::Artist => (0, artist),
                Sort::Album => (0, album),
                Sort::Duration => (duration, String::new()),
                Sort::Added => (0, item.added().to_owned()),
                // One more, because nothing known is 0 and comes last whatever the direction.
                Sort::Plays => (item.plays().map_or(0, |n| n.saturating_add(1)), String::new()),
                Sort::Tempo | Sort::Key => (sound(uri).map_or(0, |n| n.saturating_add(1)), String::new()),
            };
            matches.push((index, uri.clone(), key));
        }
        let numbers = matches!(filter.by, Sort::Plays | Sort::Tempo | Sort::Key);
        if filter.by != Sort::Custom {
            matches.sort_by(|a, b| {
                let last = if numbers { (a.2 .0 == 0).cmp(&(b.2 .0 == 0)) } else { std::cmp::Ordering::Equal };
                last.then_with(|| if filter.descending { b.2.cmp(&a.2) } else { a.2.cmp(&b.2) })
            });
        }
        let unknown = match filter.by.by_sound() {
            true => matches.iter().filter(|(_, _, key)| key.0 == 0).map(|(_, uri, _)| uri.clone()).collect(),
            false => Vec::new(),
        };
        let mut positions = vec![None; rows.len()];
        let mut indices = Vec::with_capacity(matches.len());
        let mut items = Vec::with_capacity(matches.len());
        for (i, uri, _) in matches {
            positions[i] = Some(indices.len());
            indices.push(i);
            items.push(uri);
        }
        Some(Self { revision: rows.revision(), filter, indices, positions, items: items.into(), unknown })
    }

    /// A prerelease lists every track but queues only the available singles.
    pub fn preview(rows: &Rows<Track>) -> Self {
        let mut indices = Vec::new();
        let mut positions = vec![None; rows.len()];
        let mut items = Vec::new();
        for (i, track) in rows.loaded().filter(|(_, t)| t.playable) {
            positions[i] = Some(indices.len());
            indices.push(i);
            items.push(track.uri.clone());
        }
        let (revision, filter) = (rows.revision(), Filter::default());
        Self { revision, filter, indices, positions, items: items.into(), unknown: Vec::new() }
    }

    pub fn position(&self, source: usize) -> Option<usize> {
        self.positions.get(source).copied().flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn songs_without_a_number_stand_at_the_end_in_both_directions() {
        let mut rows = Rows::new(4, 4);
        let song = |id: &str, playcount| Track {
            uri: Uri::track(id),
            name: id.into(),
            duration_ms: 1,
            playcount,
            ..Track::default()
        };
        rows.arrived(0, 4, vec![song("a", Some(5)), song("b", None), song("c", Some(0)), song("d", Some(9))]);
        let order = |by, descending| {
            let sound = |uri: &Uri| [("a", 120), ("d", 90)].iter().find(|(id, _)| *id == uri.id()).map(|(_, n)| *n);
            Order::build_by(&rows, Filter { by, descending, ..Filter::default() }, sound).unwrap()
        };
        assert_eq!(order(Sort::Plays, true).indices, [3, 0, 2, 1]);
        assert_eq!(order(Sort::Plays, false).indices, [2, 0, 3, 1]);
        assert_eq!(order(Sort::Tempo, false).indices, [3, 0, 1, 2]);
        assert_eq!(order(Sort::Tempo, true).indices, [0, 3, 1, 2]);
        assert_eq!(order(Sort::Tempo, true).unknown, [Uri::track("b"), Uri::track("c")]);
    }

    #[test]
    fn saved_episodes_have_four_orders_and_each_can_be_turned() {
        let episode = |name: &str, show: &str, day: u8| Episode {
            name: name.into(),
            show_name: show.into(),
            release_date: Some(format!("2026-01-{day:02}T00:00:00Z").into()),
            ..Episode::default()
        };
        let all = [episode("b", "Z", 2), episode("C", "a", 3), episode("a", "z", 1)];
        let mut settings = Settings::default();
        let places = |s: &Settings| s.episodes.places(all.iter().enumerate());
        assert_eq!(places(&settings), [0, 1, 2], "the last one saved comes first");
        for (by, once, twice) in [
            (EpisodeOrder::Title, [2, 0, 1], [1, 0, 2]),
            (EpisodeOrder::Released, [1, 0, 2], [2, 0, 1]),
            (EpisodeOrder::Show, [1, 0, 2], [0, 2, 1]),
            (EpisodeOrder::Added, [0, 1, 2], [2, 1, 0]),
        ] {
            settings.apply(Setting::Episodes(by));
            assert_eq!(places(&settings), once, "{by:?}");
            settings.apply(Setting::Episodes(by));
            assert_eq!(places(&settings), twice, "{by:?} the other way round");
        }
        settings.leave_page();
        assert_eq!(settings.episodes, EpisodeSort::default());
    }

    #[test]
    fn rows_are_found_again_in_a_newer_version() {
        let list = |ids: &[&str]| {
            let mut rows = Rows::new(ids.len(), ids.len());
            let song = |id: &&str| Track { uri: Uri::track(id), ..Track::default() };
            rows.arrived(0, ids.len(), ids.iter().map(song).collect());
            rows
        };
        let (old, new) = (list(&["a", "b", "c", "d"]), list(&["a", "d", "new", "b"]));
        let found = moved(&old, &new, 0..4);
        assert_eq!((found.get(&0), found.get(&1), found.get(&2), found.get(&3)), (Some(&0), Some(&3), None, Some(&1)));
    }

    #[test]
    fn withheld_rows_are_left_out_and_keep_their_place_on_the_server() {
        let song = |n: usize| match n {
            0 | 1 | 4 => Track { playable: false, ..Track::default() },
            _ => Track { name: format!("{n}").into(), duration_ms: 1, ..Track::default() },
        };
        let mut rows = Rows::new(7, 7);
        rows.arrived(0, 7, (0..7).map(song).collect());
        let gaps = Gaps::of(&rows);
        assert_eq!((0..rows.len() - gaps.len()).map(|i| gaps.source(i)).collect::<Vec<_>>(), [2, 3, 5, 6]);
        assert_eq!(
            (0..7).map(|i| gaps.shown(i)).collect::<Vec<_>>(),
            [None, None, Some(0), Some(1), None, Some(2), Some(3)]
        );
        let filter = Filter { by: Sort::Title, ..Filter::default() };
        assert_eq!(Order::build(&rows, filter).unwrap().indices, [2, 3, 5, 6]);
    }

    #[test]
    fn all_pages_before_sorting_and_filtering() {
        let mut rows = Rows::new(10_000, 100);
        let page = |offset| {
            (offset..offset + 100)
                .map(|n| Track {
                    name: if n >= 9998 { "Finale".into() } else { "Other".into() },
                    uri: Uri::track("duplicate"),
                    duration_ms: n as u64,
                    ..Track::default()
                })
                .collect()
        };
        let filter = Filter { tag: None, text: "fINaLE".into(), by: Sort::Duration, descending: true, sound: 0 };
        rows.arrived(0, 10000, page(0));
        assert!(Order::build(&rows, filter.clone()).is_none());
        while !rows.is_complete() {
            let next = rows.missing();
            assert!(next.len() <= 600);
            for offset in rows.ask(next) {
                rows.arrived(offset, 10000, page(offset));
            }
        }
        let old = rows.clone();
        let order = Order::build(&old, filter).unwrap();
        assert_eq!(order.indices, [9999, 9998]);
        assert_eq!(order.position(9998), Some(1));
        assert_eq!(order.position(0), None);
        rows.outdate();
        assert_ne!(rows.revision(), order.revision);
        assert_eq!(rows.missing(), 0..600);
        assert!(old.is_complete());
    }
    #[test]
    fn paste_ignores_non_media_and_preserves_order() {
        let items = pasted(
            "spotify:track:a
https://open.spotify.com/episode/b?x=1
spotify:album:c
bad
spotify:track:a",
        );
        assert_eq!(&*items, &[Uri::track("a"), Uri::episode("b"), Uri::track("a")]);
    }
    #[test]
    fn previews_skip_unavailable_tracks_without_shifting_clicks() {
        let mut rows = Rows::new(4, 50);
        rows.arrived(
            0,
            4,
            (0..4)
                .map(|i| Track { uri: Uri::track(&i.to_string()), playable: i % 2 == 1, ..Default::default() })
                .collect(),
        );
        let order = Order::preview(&rows);
        assert_eq!(order.position(3), Some(1));
        assert_eq!(order.position(2), None);
        assert_eq!(order.items[1], Uri::track("3"));
    }

    #[test]
    fn disc_boundaries_stop_after_ten() {
        let mut discs = Discs::default();
        for n in [1, 2, 10, 11] {
            let mut rows = Rows::new(n * 2, 50);
            rows.arrived(
                0,
                n * 2,
                (0..n * 2).map(|i| Track { track_number: (i % 2 + 1) as u32, ..Default::default() }).collect(),
            );
            discs.update(&rows);
            assert_eq!(discs.starts().len(), if (2..=10).contains(&n) { n } else { 0 });
        }
    }
    #[test]
    fn release_heights_follow_sorted_order() {
        let mut rows = Rows::new(3, 20);
        rows.arrived(
            0,
            3,
            [("b", 3), ("a", 8), ("c", 5)]
                .map(|(name, n)| AlbumSummary { name: name.into(), track_count: Some(n), ..Default::default() })
                .to_vec(),
        );
        let order = Releases::build(&rows, true, false);
        assert_eq!(order.indices, [2, 0, 1]);
        assert_eq!(order.offset(2, 100., 10.), 280.);
        assert_eq!(order.at(279., 100., 10.), 1);
        assert_eq!(order.at(280., 100., 10.), 2);
    }

    #[test]
    fn sorting_defaults_and_toggles() {
        let mut settings = Settings::default();
        settings.apply(Setting::Column(Sort::Album));
        assert_eq!(settings.hidden_columns, [Sort::Album]);
        settings.apply(Setting::Column(Sort::Album));
        assert!(settings.hidden_columns.is_empty());
        settings.apply(Setting::Sort(Sort::Added));
        assert!(settings.descending);
        settings.apply(Setting::Sort(Sort::Added));
        assert!(!settings.descending);
        let mut clicks = |orders, own, n: usize| {
            settings.by = Sort::Custom;
            settings.descending = false;
            let mut seen = Vec::new();
            for _ in 0..n {
                settings.apply(Setting::Heading { orders, own });
                seen.push((settings.by, settings.descending))
            }
            seen
        };
        use Sort::*;
        let title = [(Title, false), (Title, true), (Artist, false), (Artist, true)];
        assert_eq!(clicks(&[Title, Artist], true, 5), [&title[..], &[(Custom, false)]].concat());
        assert_eq!(clicks(&[Title, Artist], false, 5), [&title[..], &title[..1]].concat());
        assert_eq!(clicks(&[Added], true, 3), [(Added, false), (Added, true), (Custom, false)]);
        settings.apply(Setting::DiscographyByName(true));
        assert!(!settings.ascending);
        settings.apply(Setting::DiscographyByName(true));
        assert!(settings.ascending);
    }
}
