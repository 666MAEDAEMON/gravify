//! What a frame costs must not grow with the length of a list.

use gravify_lab::{Lab, Setup, Step, Target};
use gravify_model::Uri;
use gravify_state::{Action, Query, RightPanel};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct Counting;

#[global_allocator]
static HEAP: Counting = Counting;

thread_local! {
    static CALLS: Cell<usize> = const { Cell::new(0) };
    static BYTES: Cell<usize> = const { Cell::new(0) };
}

// SAFETY: everything goes to the system's allocator unchanged, and counting allocates nothing.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = CALLS.try_with(|n| n.set(n.get() + 1));
        let _ = BYTES.try_with(|n| n.set(n.get() + layout.size()));
        // SAFETY: what the caller promises to us is what the system asks for.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        // SAFETY: as above. The memory comes from there.
        unsafe { System.dealloc(at, layout) }
    }
}

/// Allocations and bytes of the cheapest of some frames in which nothing happens.
fn still(lab: &mut Lab) -> (usize, usize) {
    lab.wait(2000);
    let frame = |lab: &mut Lab| {
        let before = (CALLS.get(), BYTES.get());
        lab.frame(&[]);
        (CALLS.get() - before.0, BYTES.get() - before.1)
    };
    (0..10).map(|_| frame(lab)).min().unwrap()
}

#[test]
fn the_panel_of_a_transition_costs_the_same_in_a_long_list() {
    let mut lab =
        Lab::new(&Setup { page: "/playlist/mixed-long".into(), width: 1280, height: 900, ..Setup::default() }).unwrap();
    lab.wait(500);
    lab.step(&Step::Click(Target::Name("transition-chip:Rise".into()))).unwrap();
    assert_eq!(lab.app().panels.right_panel.open(), Some(RightPanel::EditTransition));
    let list = Uri::playlist("mixed-long");
    let missing = |lab: &Lab| lab.app().store.playlists.view(&list).ready().unwrap().rows.missing();
    assert!(!missing(&lab).is_empty());
    let few = still(&mut lab);
    for _ in 0..100 {
        let rows = missing(&lab);
        lab.act(Action::WantRows(Query::Playlist(list.clone(), 0), rows));
        lab.wait(50);
    }
    assert!(missing(&lab).is_empty(), "all rows are there");
    let all = still(&mut lab);
    assert!(all.0 <= few.0 + 20 && all.1 <= few.1 + 2000, "{few:?} with the first rows, {all:?} with all of them");
}
