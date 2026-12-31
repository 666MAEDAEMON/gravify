//! Rows that Spotify says nothing about are looked for among all rows whenever a page of them arrives.

use gravify_model::{ArtistRef, Episode, PlaylistItem, PlaylistItemContent, PlaylistItemMix, Track, Uri, UriKind};
use gravify_state::music::{Filter, Gaps, Item, Order, Sort};
use gravify_state::Rows;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct Counting;

#[global_allocator]
static HEAP: Counting = Counting;

thread_local! {
    static CALLS: Cell<usize> = const { Cell::new(0) };
}

// SAFETY: everything goes to the system's allocator unchanged, and counting allocates nothing.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = CALLS.try_with(|n| n.set(n.get() + 1));
        // SAFETY: what the caller promises to us is what the system asks for.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        // SAFETY: as above. The memory comes from there.
        unsafe { System.dealloc(at, layout) }
    }
}

fn allocations<R>(run: impl FnOnce() -> R) -> (usize, R) {
    let before = CALLS.get();
    let result = run();
    (CALLS.get() - before, result)
}

struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as usize % n
    }
}

fn row(random: &mut Random, i: usize) -> PlaylistItem {
    let name = ["", "", "Harbour", " "][random.below(4)];
    let duration_ms = [0, 0, 1, 200_000][random.below(4)];
    let id = format!("{i:022}");
    let content = if random.below(4) == 0 {
        let publisher = ["", "A house of talk"][random.below(2)];
        PlaylistItemContent::Episode(Box::new(Episode {
            uri: Uri::episode(&id),
            name: name.into(),
            publisher: publisher.into(),
            duration_ms,
            ..Episode::default()
        }))
    } else {
        let local = || Uri::parse(&format!("spotify:local:::Song%20{i}:0")).unwrap();
        let artist = |n: usize| ArtistRef { uri: Uri::artist(&format!("{n:022}")), name: format!("Artist {n}").into() };
        PlaylistItemContent::Track(Box::new(Track {
            uri: match random.below(5) {
                0 => local(),
                1 => Uri::default(),
                _ => Uri::track(&id),
            },
            name: name.into(),
            artists: (0..random.below(4)).map(artist).collect(),
            duration_ms,
            ..Track::default()
        }))
    };
    PlaylistItem { uid: id.into(), added_at: None, added_by: None, content, mix: PlaylistItemMix::default() }
}

fn list<T: Clone>(all: &[T]) -> Rows<T> {
    let mut rows = Rows::new(all.len(), 100);
    for (page, some) in all.chunks(100).enumerate() {
        rows.arrived(page * 100, all.len(), some.to_vec());
    }
    rows
}

/// The rule once more, on its own.
fn says_nothing(name: &str, duration_ms: u64, uri: &Uri) -> bool {
    name.is_empty() && duration_ms == 0 && uri.kind() != UriKind::Local
}

#[test]
fn looking_for_withheld_rows_builds_nothing_for_a_row() {
    let artist = |name: &str| ArtistRef { uri: Uri::artist("one"), name: name.into() };
    let song = Track {
        uri: Uri::track("song"),
        name: "Harbour".into(),
        artists: [artist("One"), artist("Another")].into(),
        duration_ms: 1,
        ..Track::default()
    };
    let episode = Episode {
        uri: Uri::episode("talk"),
        name: "Talk".into(),
        publisher: "A house of talk".into(),
        duration_ms: 1,
        ..Episode::default()
    };
    let item = |i: usize| PlaylistItem {
        uid: format!("{i}").into(),
        added_at: None,
        added_by: None,
        content: match i % 2 {
            0 => PlaylistItemContent::Track(Box::new(song.clone())),
            _ => PlaylistItemContent::Episode(Box::new(episode.clone())),
        },
        mix: PlaylistItemMix::default(),
    };
    let (songs, items) = (list(&vec![song.clone(); 1000]), list(&(0..1000).map(item).collect::<Vec<_>>()));
    assert_eq!(allocations(|| Gaps::of(&songs).len()), (0, 0), "Liked Songs");
    assert_eq!(allocations(|| Gaps::of(&items).len()), (0, 0), "a playlist");
}

#[test]
fn the_same_rows_are_shown_in_the_same_places() {
    let mut random = Random(11);
    let all: Vec<_> = (0..20_000).map(|i| row(&mut random, i)).collect();
    let rows = list(&all);
    let gone = |item: &PlaylistItem| match &item.content {
        PlaylistItemContent::Track(t) => says_nothing(&t.name, t.duration_ms, &t.uri),
        PlaylistItemContent::Episode(e) => says_nothing(&e.name, e.duration_ms, &e.uri),
    };
    let shown: Vec<_> = (0..all.len()).filter(|i| !gone(&all[*i])).collect();
    assert!((1000..19_000).contains(&shown.len()));
    let nameless = |i: &&usize| {
        let content = &all[**i].content;
        content.uri().kind() == UriKind::Local && says_nothing("", content.duration_ms(), &Uri::default())
    };
    assert!(shown.iter().filter(nameless).count() > 100, "files of this PC stay, also without a name");

    assert!(all.iter().all(|item| item.withheld() == gone(item)));
    let gaps = Gaps::of(&rows);
    assert_eq!((0..all.len() - gaps.len()).map(|i| gaps.source(i)).step_by(97).collect::<Vec<_>>(), {
        shown.iter().copied().step_by(97).collect::<Vec<_>>()
    });
    assert_eq!((0..all.len()).filter(|i| gaps.shown(*i).is_some()).collect::<Vec<_>>(), shown);
    assert_eq!(Order::build(&rows, Filter::default()).unwrap().indices, shown);

    let songs: Vec<Track> = all.iter().filter_map(|item| item.content.as_track().cloned()).collect();
    let shown = |t: &Track| !says_nothing(&t.name, t.duration_ms, &t.uri);
    let places: Vec<_> = (0..songs.len()).filter(|i| shown(&songs[*i])).collect();
    let gaps = Gaps::of(&list(&songs));
    assert_eq!((0..songs.len()).filter(|i| gaps.shown(*i).is_some()).collect::<Vec<_>>(), places);
}

#[test]
fn songs_are_still_found_and_sorted_by_all_their_artists() {
    let song = |artists: &[&str]| Track {
        uri: Uri::track("song"),
        name: "Harbour".into(),
        artists: artists.iter().map(|n| ArtistRef { uri: Uri::artist("one"), name: (*n).into() }).collect(),
        duration_ms: 1,
        ..Track::default()
    };
    let rows = list(&[song(&["Pale", "Mira"]), song(&["Mira"]), song(&["Mira", "Pale"]), song(&[])]);
    let order = |text: &str, by| {
        let filter = Filter { text: text.into(), by, ..Filter::default() };
        Order::build(&rows, filter).unwrap().indices
    };
    assert_eq!(order("", Sort::Artist), [3, 1, 2, 0]);
    assert_eq!(order("mira, pale", Sort::Custom), [2]);
    assert_eq!(order("pale", Sort::Custom), [0, 2]);
}
