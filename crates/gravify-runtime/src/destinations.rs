//! Where a song can go: the account's writable playlists and its folders, and which of them have the song already.
//! The official client asks its own library for this. Here one request brings the whole list, and only playlists that
//! changed since they were last looked at are read again.

use gravify_api::{ApiError, SpotifyClient};
use gravify_model::{
    LibraryFilter, LibraryItem, LibraryItemKind, LibraryQuery, LibrarySortOrder, PageCursor, RootlistItem, Uri, UriKind,
};
use gravify_state::store::{mark, Destination, DestinationOrder as Order, DestinationPage, Destinations};
use icu_normalizer::DecomposingNormalizerBorrowed;
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};
use tokio::task::JoinSet;

/// Typing in the search field asks again with every letter. The list itself is asked for only this often.
const FRESH: Duration = Duration::from_secs(15);
/// The covers and the pins change less often. A change of the account asks for them again in any case.
const SHELF_FRESH: Duration = Duration::from_secs(120);
/// Playlists read at the same time. Other requests to the same host still get through.
const PARALLEL: usize = 4;
/// Playlists read at the same time when nobody waits for them.
const PARALLEL_QUIET: usize = 2;
/// The library waits this long for names that it lacks.
const NAMES: Duration = Duration::from_secs(3);
/// The whole library in one answer.
const WHOLE: u64 = 50_000;

struct Known<T> {
    at: Instant,
    change: u64,
    list: T,
}

/// What the library says about the places, in one of its orders.
struct Shelf {
    order: LibrarySortOrder,
    items: Arc<HashMap<Uri, (usize, LibraryItem)>>,
    /// The library did not answer, and this is what it said before.
    old: bool,
}

/// What was read before. Belongs to one account.
#[derive(Default)]
pub struct DestinationCache {
    /// Held while the list is on its way, so that questions asked together share one request.
    list: tokio::sync::Mutex<Option<Known<Arc<[RootlistItem]>>>>,
    /// `None` in it is a failure, which is not repeated at once.
    shelf: tokio::sync::Mutex<Option<Known<Option<Arc<Shelf>>>>>,
    /// When the names for the library did not come the last time. Held while they are on their way.
    nameless: tokio::sync::Mutex<Option<Instant>>,
    /// Counts the changes of the account. A list from before the last one is not used again.
    changes: AtomicU64,
    /// The songs of each own playlist, as numbers, with the revision they belong to.
    songs: Mutex<Option<Songs>>,
    /// Held while all playlists are read.
    reading: tokio::sync::Mutex<()>,
    /// Where `songs` is kept between two starts.
    pub(crate) file: OnceLock<PathBuf>,
    /// Counts the sign-outs. Held while the file is written, so that nothing is written after one.
    sign_outs: Arc<Mutex<u64>>,
}

/// Playlists that did not change since the last start are not read again.
#[derive(Default, Serialize, Deserialize)]
struct Songs {
    /// The number of a song that is always the same. Another version of the program may number songs differently.
    numbers: u64,
    account: String,
    playlists: HashMap<String, (String, Vec<u64>)>,
    /// Something is not in the file yet.
    #[serde(skip)]
    changed: bool,
}

/// Tells whether numbers in a file were made the way they are made now.
fn numbering() -> u64 {
    mark(&Uri::track("0000000000000000000000"))
}

impl Songs {
    fn new(account: &str) -> Self {
        Self { numbers: numbering(), account: account.into(), ..Self::default() }
    }

    fn load(file: Option<&Path>, account: &str) -> Self {
        let read = file.and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice::<Self>(&b).ok());
        read.filter(|s| s.numbers == numbering() && s.account == account).unwrap_or_else(|| Self::new(account))
    }

    /// The songs of the playlist, if it did not change since it was read.
    fn of(&self, playlist: &RootlistItem) -> Option<&[u64]> {
        let (revision, songs) = self.playlists.get(playlist.uri.as_str())?;
        (Some(revision.as_str()) == playlist.revision.as_deref()).then_some(songs)
    }
}

/// An own playlist with something in it.
fn is_filled(place: &RootlistItem) -> bool {
    place.writable && place.uri.kind() == UriKind::Playlist && place.length != Some(0)
}

fn write(file: &Path, content: &[u8]) -> std::io::Result<()> {
    let part = file.with_extension("part");
    std::fs::write(&part, content)?;
    std::fs::rename(&part, file)
}

impl DestinationCache {
    /// The account changed a playlist or its folders. Rows stay: they are only used for the same revision.
    pub fn outdate(&self) {
        self.changes.fetch_add(1, Ordering::AcqRel);
    }

    /// Another session begins. The file stays: it names its account.
    pub fn clear(&self) {
        self.outdate();
    }

    /// The account signed out.
    pub async fn forget(&self) {
        self.clear();
        let _reading = self.reading.lock().await;
        *self.songs() = None;
        *self.shelf.lock().await = None;
        let mut sign_outs = self.sign_outs.lock().unwrap_or_else(PoisonError::into_inner);
        *sign_outs += 1;
        if let Some(file) = self.file.get() {
            let _ = std::fs::remove_file(file);
        }
    }

    fn songs(&self) -> MutexGuard<'_, Option<Songs>> {
        self.songs.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Reads the file of the account when that has not happened yet.
    async fn load(&self, username: &str) {
        if self.songs().as_ref().is_some_and(|k| k.account == username) {
            return;
        }
        let (file, account) = (self.file.get().cloned(), username.to_owned());
        let read = tokio::task::spawn_blocking(move || Songs::load(file.as_deref(), &account)).await;
        let mut known = self.songs();
        if known.as_ref().is_none_or(|k| k.account != username) {
            *known = Some(read.unwrap_or_else(|_| Songs::new(username)));
        }
    }

    /// Every song in the playlists of the account. Reads only what changed, a little at a time.
    pub(crate) async fn placed(&self, client: &SpotifyClient, username: &str) -> Result<HashSet<u64>, ApiError> {
        let _reading = self.reading.lock().await;
        let sign_outs = *self.sign_outs.lock().unwrap_or_else(PoisonError::into_inner);
        // This is asked after a change, which may have come from another device: the last list can be too old.
        self.outdate();
        let list = self.list(client, username).await?;
        self.load(username).await;
        let own: HashSet<&str> = list.iter().filter(|p| is_filled(p)).map(|p| p.uri.as_str()).collect();
        // In the order of the library, so that what is used most comes first.
        let unread = {
            let mut known = self.songs();
            let known = known.get_or_insert_with(|| Songs::new(username));
            let before = known.playlists.len();
            known.playlists.retain(|uri, _| own.contains(uri.as_str()));
            known.changed |= known.playlists.len() != before;
            list.iter().filter(|p| is_filled(p) && known.of(p).is_none()).cloned().collect()
        };
        let result = self.read(client, unread, PARALLEL_QUIET).await;
        // What was read before a failure is not read again.
        let content = {
            let mut known = self.songs();
            let known = known.as_mut().filter(|k| k.changed);
            known.and_then(|known| {
                known.changed = false;
                serde_json::to_vec(known).ok()
            })
        };
        if let (Some(file), Some(content)) = (self.file.get().cloned(), content) {
            let now = self.sign_outs.clone();
            let save = move || {
                let now = now.lock().unwrap_or_else(PoisonError::into_inner);
                if *now == sign_outs {
                    let _ = write(&file, &content);
                }
            };
            let _ = tokio::task::spawn_blocking(save).await;
        }
        result?;
        let known = self.songs();
        Ok(known.iter().flat_map(|k| k.playlists.values()).flat_map(|(_, songs)| songs).copied().collect())
    }

    /// Looks into playlists. A failure ends it, what was read before stays known.
    async fn read(&self, client: &SpotifyClient, unread: Vec<RootlistItem>, parallel: usize) -> Result<(), ApiError> {
        let mut unread = unread.into_iter();
        let mut reading = JoinSet::new();
        let mut result = Ok(());
        loop {
            while result.is_ok() && reading.len() < parallel {
                let Some(playlist) = unread.next() else { break };
                let client = client.clone();
                reading.spawn(async move { (client.playlist_all(&playlist.uri).await, playlist) });
            }
            let Some(read) = reading.join_next().await else { return result };
            let (content, playlist) = read.map_err(|_| ApiError::Decode("reading a playlist stopped".into()))?;
            let songs = match content {
                Ok(content) => content.items.iter().map(|r| mark(r.content.uri())).collect(),
                // Deleted a moment ago.
                Err(ApiError::HttpStatus { status: 404, .. }) => Vec::new(),
                Err(e) => {
                    result = Err(e);
                    continue;
                }
            };
            if let Some(known) = self.songs().as_mut() {
                let revision = playlist.revision.as_deref().unwrap_or_default().to_owned();
                known.playlists.insert(playlist.uri.as_str().to_owned(), (revision, songs));
                known.changed = true;
            }
        }
    }

    async fn list(&self, client: &SpotifyClient, username: &str) -> Result<Arc<[RootlistItem]>, ApiError> {
        let mut known = self.list.lock().await;
        let change = self.changes.load(Ordering::Acquire);
        if let Some(known) = known.as_ref().filter(|k| k.change == change && k.at.elapsed() < FRESH) {
            return Ok(known.list.clone());
        }
        let list: Arc<[RootlistItem]> = client.rootlist(username).await?.into();
        *known = Some(Known { at: Instant::now(), change, list: list.clone() });
        Ok(list)
    }

    /// Gives the playlists of the library that came without a name the one from the account's own list.
    pub(crate) async fn name(&self, client: &SpotifyClient, username: &str, items: &mut [LibraryItem]) {
        let mut failed = self.nameless.lock().await;
        if failed.is_some_and(|at| at.elapsed() < FRESH) {
            return;
        }
        let list = tokio::time::timeout(NAMES, self.list(client, username)).await;
        let Ok(Ok(list)) = list else { return *failed = Some(Instant::now()) };
        drop(failed);
        let list: HashMap<_, _> = list.iter().map(|row| (&row.uri, row)).collect();
        for item in items.iter_mut().filter(|i| i.incomplete && i.name.is_empty()) {
            if let Some(row) = list.get(&item.uri) {
                (item.name, item.owner) = (row.name.clone(), row.owner.clone());
            }
        }
    }

    /// Covers, pins and the order of the library. Without them the sheet still works, so a failure is none.
    async fn shelf(&self, client: &SpotifyClient, order: Order) -> Option<Arc<Shelf>> {
        let wanted = match order {
            Order::Added => Some(LibrarySortOrder::RecentlyAdded),
            Order::Recents => Some(LibrarySortOrder::Recents),
            // These two are made here.
            Order::Updated | Order::Alphabetical => None,
        };
        let mut known = self.shelf.lock().await;
        let change = self.changes.load(Ordering::Acquire);
        let fits = |k: &&Known<Option<Arc<Shelf>>>| {
            let order = k.list.as_ref().is_none_or(|s| wanted.is_none_or(|w| w == s.order));
            let fresh = if k.list.as_ref().is_some_and(|s| !s.old) { SHELF_FRESH } else { FRESH };
            order && k.change == change && k.at.elapsed() < fresh
        };
        if let Some(known) = known.as_ref().filter(fits) {
            return known.list.clone();
        }
        let order = wanted.unwrap_or(LibrarySortOrder::Recents);
        let query = LibraryQuery {
            filters: vec![LibraryFilter::Playlists],
            order: Some(order),
            flatten: true,
            cursor: PageCursor::first(WHOLE),
            ..Default::default()
        };
        let before = known.as_ref().and_then(|k| k.list.clone());
        let list = match client.library(&query).await {
            Ok(page) => {
                // What it could not describe looks like it did before.
                let looks = |item: LibraryItem| match before.as_ref().and_then(|b| b.items.get(&item.uri)) {
                    Some((_, old)) if item.incomplete => LibraryItem { pinned: item.pinned, ..old.clone() },
                    _ => item,
                };
                let rows = page.items.into_iter().map(looks).enumerate();
                let items = Arc::new(rows.map(|(i, item)| (item.uri.clone(), (i, item))).collect());
                Some(Arc::new(Shelf { order, items, old: false }))
            }
            Err(_) => before.map(|b| Arc::new(Shelf { order, items: b.items.clone(), old: true })),
        };
        *known = Some(Known { at: Instant::now(), change, list: list.clone() });
        list
    }

    /// One page of the places `view` asks for, and how many there are.
    pub(crate) async fn page(
        &self,
        client: &SpotifyClient,
        username: &str,
        view: &Destinations,
        offset: usize,
        limit: usize,
    ) -> Result<DestinationPage, ApiError> {
        let shelf = async {
            match view.item {
                Some(_) => self.shelf(client, view.order).await,
                None => None,
            }
        };
        let (list, shelf) = tokio::join!(self.list(client, username), shelf);
        let list = list?;
        let mut holds = HashSet::new();
        if view.item.is_some() {
            self.load(username).await;
            holds = self.holding(&list, view);
        }
        let places = choose(&list, view, &holds, shelf.as_deref());
        let total = places.len();
        let page: Vec<RootlistItem> = places.into_iter().skip(offset).take(limit).cloned().collect();
        if view.item.is_some() {
            let unread: Vec<RootlistItem> = {
                let known = self.songs();
                let is_known = |p: &RootlistItem| known.as_ref().is_some_and(|k| k.of(p).is_some());
                page.iter().filter(|p| is_filled(p) && !is_known(p)).cloned().collect()
            };
            if !unread.is_empty() {
                self.read(client, unread, PARALLEL).await?;
                holds = self.holding(&list, view);
            }
        }
        let on_shelf = |uri: &Uri| shelf.as_ref().and_then(|s| s.items.get(uri)).map(|(_, item)| item);
        let mut rows: Vec<Destination> = page
            .into_iter()
            .map(|place| {
                let folder = above(&list, &place).next().filter(|f| Some(&f.uri) != view.folder.as_ref());
                let from = folder.map(|f| f.name.clone());
                let known = on_shelf(&place.uri);
                Destination {
                    collaborative: place.writable && &*place.owner != username,
                    nested: has_folder(&list, &place.uri),
                    holds: holds.contains(&place.uri),
                    images: known.map(|k| k.images.clone()).unwrap_or_default(),
                    pinned: known.is_some_and(|k| k.pinned),
                    songs: place.length,
                    inside: inside(&list, &place.uri),
                    from,
                    uri: place.uri,
                    name: place.name,
                }
            })
            .collect();
        if offset == 0 {
            // What was read just now.
            rows.sort_by_key(|place| !place.holds);
        }
        let own = view.item.as_ref().map(|item| {
            let episode = item.kind() == UriKind::Episode;
            let kind = if episode { LibraryItemKind::YourEpisodes } else { LibraryItemKind::LikedSongs };
            let known = shelf.iter().flat_map(|s| s.items.values()).map(|(_, i)| i).find(|i| i.kind == kind);
            Destination {
                uri: if episode { Uri::your_episodes() } else { Uri::liked_songs() },
                pinned: known.is_some_and(|k| k.pinned),
                songs: known.and_then(|k| k.count),
                ..Default::default()
            }
        });
        Ok(DestinationPage { total, rows, own })
    }

    /// The playlists that are known to have the item.
    fn holding(&self, list: &[RootlistItem], view: &Destinations) -> HashSet<Uri> {
        let (Some(item), known) = (&view.item, self.songs()) else { return HashSet::new() };
        let wanted = mark(item);
        let has = |p: &&RootlistItem| known.as_ref().and_then(|k| k.of(p)).is_some_and(|s| s.contains(&wanted));
        list.iter().filter(|p| is_filled(p)).filter(has).map(|p| p.uri.clone()).collect()
    }
}

/// The places to show, in the order of the official client.
fn choose<'a>(
    list: &'a [RootlistItem],
    view: &Destinations,
    holds: &HashSet<Uri>,
    shelf: Option<&Shelf>,
) -> Vec<&'a RootlistItem> {
    let is_folder = |i: &RootlistItem| i.uri.kind() == UriKind::Folder;
    let offered = |i: &RootlistItem| if view.folders_only { is_folder(i) } else { is_folder(i) || i.writable };
    let below = |i: &&RootlistItem| view.folder.as_ref().is_none_or(|folder| is_in(list, i, folder));
    let words = words(&view.search);
    let mut places: Vec<&RootlistItem>;
    if words.is_empty() {
        let here = |i: &&RootlistItem| i.parent == view.folder && offered(i) || holds.contains(&i.uri) && below(i);
        places = list.iter().filter(here).collect();
        if view.item.is_some() {
            sort(list, &mut places, view.order, shelf);
        }
    } else {
        // A search looks into every folder and shows what it finds without them. The name of a folder finds its content.
        let names: HashMap<&Uri, bool> = list.iter().map(|i| (&i.uri, matches(&i.name, &words))).collect();
        let hits = |place: &RootlistItem| -> usize {
            let above = above(list, place).filter(|folder| Some(&folder.uri) != view.folder.as_ref());
            usize::from(names[&place.uri]) + above.filter(|folder| names[&folder.uri]).count()
        };
        places = list
            .iter()
            .filter(|i| offered(i) && is_folder(i) == view.folders_only)
            .filter(below)
            .filter(|i| hits(i) > 0)
            .collect();
        if view.item.is_some() {
            sort(list, &mut places, view.order, shelf);
        }
        places.sort_by_cached_key(|place| Reverse(hits(place)));
    }
    places.sort_by_key(|place| !holds.contains(&place.uri));
    places
}

/// The orders of the sheet. Pinned places come first in each.
fn sort(list: &[RootlistItem], places: &mut [&RootlistItem], order: Order, shelf: Option<&Shelf>) {
    let on_shelf = |uri: &Uri| shelf.and_then(|s| s.items.get(uri));
    match order {
        Order::Updated => {
            // A folder is as new as the newest playlist in it.
            let mut newest: HashMap<&Uri, u64> = HashMap::new();
            for item in list {
                let time = item.updated_at_ms.unwrap_or(0);
                for uri in std::iter::once(&item.uri).chain(above(list, item).map(|folder| &folder.uri)) {
                    let known = newest.entry(uri).or_default();
                    *known = time.max(*known);
                }
            }
            places.sort_by_key(|place| Reverse(newest[&place.uri]));
        }
        Order::Alphabetical => places.sort_by_cached_key(|place| plain(&place.name)),
        Order::Added | Order::Recents => {
            places.sort_by_key(|place| on_shelf(&place.uri).map_or(usize::MAX, |(at, _)| *at));
        }
    }
    places.sort_by_key(|place| !on_shelf(&place.uri).is_some_and(|(_, item)| item.pinned));
}

/// How many folders and playlists are directly in a folder.
fn inside(list: &[RootlistItem], folder: &Uri) -> (usize, usize) {
    let children = || list.iter().filter(|i| i.parent.as_ref() == Some(folder));
    let folders = children().filter(|i| i.uri.kind() == UriKind::Folder).count();
    (folders, children().count() - folders)
}

fn has_folder(list: &[RootlistItem], folder: &Uri) -> bool {
    list.iter().any(|i| i.uri.kind() == UriKind::Folder && i.parent.as_ref() == Some(folder))
}

/// The folders around `place`, the nearest first.
fn above<'a>(list: &'a [RootlistItem], place: &'a RootlistItem) -> impl Iterator<Item = &'a RootlistItem> {
    let outer = |i: &'a RootlistItem| i.parent.as_ref().and_then(|p| list.iter().find(|f| f.uri == *p));
    std::iter::successors(outer(place), move |i| outer(i))
}

fn is_in(list: &[RootlistItem], place: &RootlistItem, folder: &Uri) -> bool {
    above(list, place).any(|f| f.uri == *folder)
}

/// Every word that is searched for begins a word of the name. Case, accents and punctuation do not count.
fn matches(name: &str, wanted: &[String]) -> bool {
    let (mut letters, mut starts, mut between) = (String::new(), Vec::new(), true);
    for c in plain(name).chars() {
        if is_gap(c) {
            between = true;
            continue;
        }
        if std::mem::take(&mut between) {
            starts.push(letters.len());
        }
        letters.push(c);
    }
    wanted.iter().all(|word| starts.iter().any(|&at| letters[at..].starts_with(word)))
}

fn words(search: &str) -> Vec<String> {
    let words = plain(search);
    words.split_whitespace().map(|w| w.replace(is_gap, "")).filter(|w| !w.is_empty()).collect()
}

fn is_gap(c: char) -> bool {
    c.is_whitespace() || c.is_ascii_punctuation() || matches!(c, '\u{2000}'..='\u{206f}' | '\u{3000}'..='\u{303f}')
}

fn plain(text: &str) -> String {
    let apart = DecomposingNormalizerBorrowed::new_nfd().normalize(text).to_lowercase();
    apart.chars().filter(|c| !('\u{300}'..='\u{36f}').contains(c)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_songs_outlive_an_update_unless_songs_are_numbered_differently() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("songs.json");
        let mut songs = Songs::new("alice");
        songs.playlists.insert("spotify:playlist:a".into(), ("1".into(), vec![7]));
        let whole = serde_json::to_string(&songs).unwrap();
        assert!(!whole.contains(env!("CARGO_PKG_VERSION")));
        write(&file, whole.as_bytes()).unwrap();
        assert_eq!(Songs::load(Some(&file), "alice").playlists.len(), 1);
        assert!(Songs::load(Some(&file), "bob").playlists.is_empty());
        let other = whole.replace(&numbering().to_string(), "1");
        assert_ne!(other, whole);
        write(&file, other.as_bytes()).unwrap();
        assert!(Songs::load(Some(&file), "alice").playlists.is_empty());
    }

    fn folder(id: &str, name: &str, parent: Option<&str>) -> RootlistItem {
        let parent = parent.map(|p| Uri::folder("me", p));
        RootlistItem { uri: Uri::folder("me", id), name: name.into(), parent, ..Default::default() }
    }

    fn playlist(id: &str, name: &str, parent: Option<&str>, updated: u64) -> RootlistItem {
        RootlistItem {
            uri: Uri::playlist(id),
            writable: updated > 0,
            updated_at_ms: Some(updated),
            ..folder("", name, parent)
        }
    }

    #[test]
    fn a_new_session_keeps_the_songs_on_the_disk_and_a_sign_out_does_not() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("playlist-songs.json");
        let cache = DestinationCache::default();
        cache.file.set(file.clone()).unwrap();
        write(&file, &serde_json::to_vec(&Songs::new("me")).unwrap()).unwrap();
        cache.clear();
        assert!(file.exists());
        tokio::runtime::Builder::new_current_thread().build().unwrap().block_on(cache.forget());
        assert!(!file.exists());
    }

    fn sample() -> Vec<RootlistItem> {
        vec![
            playlist("old", "Çalma listesi", None, 1),
            folder("work", "Work", None),
            playlist("deep", "Deep-focus music", Some("work"), 9),
            folder("late", "Late nights", Some("work")),
            playlist("jazz", "Jazz", Some("late"), 3),
            playlist("followed", "Not mine", None, 0),
            playlist("new", "Working out", None, 5),
        ]
    }

    fn shown(view: Destinations) -> Vec<String> {
        choose(&sample(), &view, &HashSet::new(), None).into_iter().map(|i| i.uri.id().to_owned()).collect()
    }

    fn search(text: &str) -> Destinations {
        Destinations { search: text.into(), ..Default::default() }
    }

    #[test]
    fn a_folder_shows_what_is_directly_in_it_and_never_a_playlist_of_others() {
        assert_eq!(shown(Destinations::default()), ["old", "work", "new"]);
        let work = Some(Uri::folder("me", "work"));
        assert_eq!(shown(Destinations { folder: work.clone(), ..Default::default() }), ["deep", "late"]);
        assert_eq!(shown(Destinations { folder: work, folders_only: true, ..Default::default() }), ["late"]);
        assert_eq!(shown(Destinations { folders_only: true, ..Default::default() }), ["work"]);
    }

    #[test]
    fn only_a_folder_with_folders_leads_further_when_moving() {
        let has = |id| has_folder(&sample(), &Uri::folder("me", id));
        assert_eq!((has("work"), has("late")), (true, false));
    }

    #[test]
    fn the_curation_sheet_starts_with_what_changed_last() {
        let view = Destinations { item: Some(Uri::track("t")), ..Default::default() };
        assert_eq!(shown(view), ["work", "new", "old"]);
    }

    #[test]
    fn the_sheet_starts_with_pins_and_sorts_like_the_library() {
        let on_shelf = |id: &str, at, pinned| (Uri::playlist(id), (at, LibraryItem { pinned, ..Default::default() }));
        let items = [on_shelf("new", 2, false), on_shelf("old", 7, true)].into();
        let shelf = Shelf { order: LibrarySortOrder::Recents, items: Arc::new(items), old: false };
        let shown = |order, holds: &[&str]| -> Vec<String> {
            let view = Destinations { item: Some(Uri::track("t")), order, ..Default::default() };
            let holds = holds.iter().map(|id| Uri::playlist(id)).collect();
            choose(&sample(), &view, &holds, Some(&shelf)).into_iter().map(|i| i.uri.id().to_owned()).collect()
        };
        assert_eq!(shown(Order::Updated, &[]), ["old", "work", "new"]);
        // Not on the shelf is last.
        assert_eq!(shown(Order::Recents, &[]), ["old", "new", "work"]);
        assert_eq!(shown(Order::Alphabetical, &[]), ["old", "work", "new"]);
        // What has the song comes first, also from inside a folder.
        assert_eq!(shown(Order::Recents, &["jazz", "new"]), ["new", "jazz", "old", "work"]);
        assert_eq!(inside(&sample(), &Uri::folder("me", "work")), (1, 1));
    }

    #[test]
    fn a_search_finds_the_beginnings_of_words_in_every_folder() {
        assert_eq!(shown(search("calma")), ["old"]);
        assert_eq!(shown(search("focus")), ["deep"]);
        assert_eq!(shown(search("ocus")), Vec::<String>::new());
        assert_eq!(shown(search("music deep")), ["deep"]);
        assert_eq!(shown(search("DEEPFOC!")), ["deep"]);
        assert_eq!(shown(search("not mine")), Vec::<String>::new());
        assert_eq!(shown(search("work")), ["deep", "jazz", "new"]);
        assert_eq!(shown(Destinations { folders_only: true, ..search("late") }), ["late"]);
        let inside = Destinations { folder: Some(Uri::folder("me", "work")), ..search("work") };
        assert_eq!(shown(inside), Vec::<String>::new());
    }
}
