//! Finds the beat of a song in sound that is decoded but not yet heard, and nods to it.

mod fft;
mod head;
mod hits;
pub mod song;
mod stage;
mod tracker;

pub use head::{Bow, Head, Heard};
pub use stage::{Clock, Ear, Stage};
pub use tracker::{Nod, Plan, Tracker};
