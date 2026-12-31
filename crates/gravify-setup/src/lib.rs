//! Putting gravify on a PC, taking it off again, and replacing it with a newer version. There is one program file: started
//! under a name with "setup" in it, it installs itself, and with a file `portable` beside it, it stays where it is.
//!
//! Nothing here asks or draws. Every place is passed in, so the tests never touch the real ones. How an update goes:
//! `docs/updates.md`.

pub mod feed;
pub mod folder;
pub mod install;
pub mod package;
mod release_key;
#[cfg(windows)]
pub mod shortcut;
pub mod swap;
pub mod updater;
pub mod version;

pub use install::{Kind, Target};
pub use release_key::PUBLIC_KEY;
pub use updater::Updater;
pub use version::{Channel, Version, BUILD};
