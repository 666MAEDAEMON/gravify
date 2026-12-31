//! Where the present look is kept. A widget writes `DARK.text` and gets the color of the theme that is on, for the
//! place it is drawing in, at the cost of one index.

use super::Look;
use std::cell::{Cell, UnsafeCell};
use std::ops::Deref;

/// What the things that are drawn now stand on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region {
    /// The page, the right panel, menus and dialogs.
    Page,
    /// The library.
    Side,
    /// The window itself: the navigation bar.
    Window,
    Player,
    /// Pictures and dark covers of color, where text stays white in every theme.
    Media,
    /// As measured in the official client, for questions that no theme may disguise.
    Original,
}

const REGIONS: usize = 6;
pub(super) type Looks = [Look; REGIONS];

struct Present {
    region: Cell<Region>,
    looks: UnsafeCell<Looks>,
}

thread_local! {
    // Each thread that draws has its own, so that windows of the lab do not disturb each other.
    static PRESENT: &'static Present = Box::leak(Box::new(Present {
        region: Cell::new(Region::Page),
        looks: UnsafeCell::new([Look::ORIGINAL; REGIONS]),
    }));
}

pub(super) fn look() -> &'static Look {
    PRESENT.with(|p| {
        // SAFETY: the looks are only written by `put`, on this thread, between two frames. A widget copies what it reads
        // out of a slot, or uses it within one expression, so no reference is alive then.
        unsafe { &(&*p.looks.get())[p.region.get() as usize] }
    })
}

/// Where the things that are drawn now stand.
pub(super) fn region() -> Region {
    PRESENT.with(|p| p.region.get())
}

/// Called once before anything of a frame is drawn.
pub(super) fn put(looks: &Looks) {
    PRESENT.with(|p| {
        p.region.set(Region::Page);
        // SAFETY: see `look`.
        unsafe { *p.looks.get() = *looks };
    });
}

/// Goes back to the region before when it is dropped.
#[must_use]
pub struct Within(Region);

impl Drop for Within {
    fn drop(&mut self) {
        PRESENT.with(|p| p.region.set(self.0));
    }
}

/// What is drawn while the result lives gets the colors for `region`.
pub fn enter(region: Region) -> Within {
    Within(PRESENT.with(|p| p.region.replace(region)))
}

/// A part of the present look.
pub struct Slot<T: 'static>(pub(super) fn(&'static Look) -> &'static T);

impl<T> Deref for Slot<T> {
    type Target = T;
    fn deref(&self) -> &T {
        (self.0)(look())
    }
}
