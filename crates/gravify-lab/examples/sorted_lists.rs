//! A sorted list needs every row. How long is it gone from the screen while somebody only looks at it, how many questions
//! does it cost, and does it stay where it was scrolled to? With a made-up list, network and time, without a window.
//!
//!   sorted_lists            the cases of an ordinary and a slow network
//!   sorted_lists far        10,000 and 50,000 songs, far away, with refusals and a connection that drops
//!   sorted_lists frames     the longest frame when newer rows take over. The only times of this PC, one after the other.
//!                           With a number behind it only for that many songs
//!   sorted_lists memory     what the program holds before, while and after newer rows take over
#[path = "../tests/slow/mod.rs"]
mod slow;

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};

use gravify_state::music::Sort;
use gravify_state::{Action, Change, Event, Failure};
use gravify_ui::rust_glass::input::Key;
use slow::{address, Gone, Slow, STEP};

/// Counts what is held, to see whether the older rows are given back.
struct Counting;

static HELD: AtomicIsize = AtomicIsize::new(0);
static MOST: AtomicIsize = AtomicIsize::new(0);

// SAFETY: everything goes to the system's allocator unchanged.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let now = HELD.fetch_add(layout.size() as isize, Relaxed) + layout.size() as isize;
        MOST.fetch_max(now, Relaxed);
        // SAFETY: what the caller promises to us is what the system asks for.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        HELD.fetch_sub(layout.size() as isize, Relaxed);
        // SAFETY: as above. The memory comes from there.
        unsafe { System.dealloc(at, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn memory() {
    println!("songs\torder\twhat\theld MB\tmost MB");
    for songs in [10_000, 50_000] {
        let load = (songs as f64 / 400. + 2.) * (0.05 + STEP) + 1.;
        for sorted in [true, false] {
            let mut list = Slow::sorted(true, songs, 0.05);
            if !sorted {
                list.sort(Sort::Custom);
            }
            list.key(Key::Char('a'), true);
            let say = |list: &mut Slow, what: &str, seconds: f64| {
                MOST.store(HELD.load(Relaxed), Relaxed);
                list.watch(seconds);
                let mb = |n: &AtomicIsize| n.load(Relaxed) as f64 / 1048576.;
                let order = if sorted { "title" } else { "own" };
                println!("{songs}\t{order}\t{what}\t{:.1}\t{:.1}", mb(&HELD), mb(&MOST));
            };
            say(&mut list, "at rest", 31.);
            for _ in 0..3 {
                list.server().songs.remove(songs / 2);
                list.sort(if sorted { Sort::Title } else { Sort::Custom });
                say(&mut list, "a song goes elsewhere", load + 31.);
            }
            for _ in 0..3 {
                list.act(Action::Do(Change::Save { uris: [address(7)].into(), to: true }));
                say(&mut list, "likes one song", load);
            }
            list.act(Action::Go(gravify_state::Route::Home.into()));
            say(&mut list, "another page", 5.);
        }
    }
}

/// One line of the table for each thing that is done to an open list.
fn case(liked: bool, songs: usize, trip: f64, sorted: bool, far: bool) -> String {
    let kind = if liked { "Liked Songs" } else { "playlist" };
    let order = if sorted { "title" } else { "own" };
    let mut out = String::new();
    let mut say = |list: &mut Slow, what: &str, gone: Gone| {
        let (asked, top) = (std::mem::take(&mut list.server().asked).len(), list.top());
        let Gone { longest, all, times } = gone;
        let ms = trip * 1e3;
        out +=
            &format!("{kind}\t{songs}\t{ms:.0}\t{order}\t{what}\t{longest:.2}\t{all:.2}\t{times}\t{asked}\t{top:.0}\n");
    };
    let load = (songs as f64 / 400. + 2.) * (trip + STEP) + 1.;
    let mut list = Slow::open(liked, songs, trip);
    list.server().asked.clear();
    if sorted {
        list.sort(Sort::Title);
        let gone = list.watch(load);
        say(&mut list, "first load", gone);
    }
    list.scroll(6000.);
    list.server().asked.clear();
    let gone = list.watch(120.);
    say(&mut list, "looks at it for 120 s", gone);
    if liked {
        list.act(Action::Do(Change::Save { uris: [address(7)].into(), to: true }));
        let gone = list.watch(load + 1.);
        say(&mut list, "likes one song", gone);
    }
    // Somewhere else a song in the middle is removed.
    list.server().songs.remove(songs / 2);
    list.server().version += 1;
    let gone = list.watch(load + 31.);
    say(&mut list, "a song goes elsewhere", gone);
    if far {
        let mut n = 0;
        list.server().refuses = Box::new(move |at| {
            n += usize::from(at > 0);
            (at > 0 && n % 7 == 3).then_some(Failure::Busy(Some(5)))
        });
        list.server().songs.remove(songs / 3);
        list.server().version += 1;
        let gone = list.watch(load + 61.);
        say(&mut list, "the same, some pages refused", gone);
        list.server().refuses = Box::new(|_| None);
        list.watch(load + 61.);
        list.server().asked.clear();
        list.server().songs.remove(songs / 4);
        list.server().version += 1;
        let mut gone = list.watch(31. + load / 3.);
        list.server().away = true;
        list.tell(Event::Online(false));
        for online in [false, true] {
            if online {
                list.server().away = false;
                list.tell(Event::Online(true));
            }
            let more = list.watch(if online { load } else { 20. });
            gone = Gone {
                longest: gone.longest.max(more.longest),
                all: gone.all + more.all,
                times: gone.times + more.times,
            };
        }
        say(&mut list, "the same, connection drops", gone);
    }
    out
}

/// With everything selected, so that every row has to be found again.
fn frames() {
    println!("songs\twhat\tslowest frame ms");
    let only = std::env::args().filter_map(|a| a.parse().ok()).next();
    for songs in only.map_or(vec![1000, 10_000, 50_000], |n: usize| vec![n]) {
        let load = (songs as f64 / 400. + 2.) * (0.05 + STEP) + 1.;
        for selected in [false, true] {
            let mut list = Slow::sorted(true, songs, 0.05);
            if selected {
                list.key(Key::Char('a'), true);
            }
            let say = |list: &mut Slow, what: &str, seconds: f64| {
                list.slowest = Default::default();
                list.watch(seconds);
                let ms = list.slowest.as_secs_f64() * 1e3;
                println!("{songs}\t{what}{}\t{ms:.2}", if selected { ", all selected" } else { "" });
            };
            say(&mut list, "nothing happens", 5.);
            say(&mut list, "looks at it for 40 s", 40.);
            list.act(Action::Do(Change::Save { uris: [address(7)].into(), to: true }));
            say(&mut list, "likes one song", load);
            list.server().songs.remove(songs / 2);
            say(&mut list, "a song goes elsewhere", load + 31.);
        }
        let mut list = Slow::open(true, songs, 0.05);
        list.key(Key::Char('a'), true);
        list.watch(load);
        for (what, gone) in [("own order, all selected, 40 s", false), ("the same, a song goes elsewhere", true)] {
            if gone {
                list.server().songs.remove(songs / 2);
            }
            list.slowest = Default::default();
            list.watch(40.);
            println!("{songs}\t{what}\t{:.2}", list.slowest.as_secs_f64() * 1e3);
        }
    }
}

fn main() {
    if std::env::args().any(|a| a == "memory") {
        return memory();
    }
    if std::env::args().any(|a| a == "frames") {
        return frames();
    }
    let far = std::env::args().any(|a| a == "far");
    let mut cases = Vec::new();
    if far {
        for (songs, trip) in [(10_000, 0.6), (50_000, 0.1), (50_000, 0.6)] {
            cases.push((true, songs, trip, true));
        }
        cases.push((false, 10_000, 0.6, true));
    } else {
        for (songs, trip) in [(1000, 0.1), (10_000, 0.05), (10_000, 0.1), (10_000, 0.3)] {
            cases.push((true, songs, trip, true));
        }
        cases.extend([(true, 10_000, 0.1, false), (false, 10_000, 0.1, true), (false, 10_000, 0.1, false)]);
    }
    println!("list\tsongs\tround trip ms\torder\twhat\tlongest without rows s\tall s\ttimes\tquestions\tscrolled to");
    // Counts of made-up time: they are the same whatever runs beside them.
    std::thread::scope(|s| {
        let all: Vec<_> = cases.iter().map(|&(l, n, t, sorted)| s.spawn(move || case(l, n, t, sorted, far))).collect();
        for one in all {
            print!("{}", one.join().unwrap());
        }
    });
}
