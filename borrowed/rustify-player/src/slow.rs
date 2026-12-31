//! Smaller files while the connection is too slow for the chosen quality, and larger ones again once it was calm for
//! a while. What plays already stays as it is: to fetch it again would only take longer.

use rustify_core::spclient::{ask_for_less, audio_quality};
use std::time::{Duration, Instant};

/// Who waits this long for a song to begin has a slow connection.
pub(crate) const LONG_WAIT: Duration = Duration::from_secs(4);
/// After so much time without trouble one step more is asked for.
const CALM: Duration = Duration::from_secs(5 * 60);

pub(crate) struct Slow {
    on: bool,
    /// How far below the choice.
    steps: u8,
    since: Option<Instant>,
    /// One song counts once, however often it stops.
    song: String,
    long_wait: Duration,
    calm: Duration,
}

impl Default for Slow {
    fn default() -> Self {
        Self {
            on: false,
            steps: 0,
            since: None,
            song: String::new(),
            long_wait: LONG_WAIT,
            calm: CALM,
        }
    }
}

impl Slow {
    pub(crate) fn long_wait(&self) -> Duration {
        self.long_wait
    }

    #[cfg(feature = "lab")]
    pub(crate) fn set_timings(&mut self, long_wait: Duration, calm: Duration) {
        self.long_wait = long_wait;
        self.calm = calm;
    }

    pub(crate) fn set(&mut self, on: bool) {
        let (long_wait, calm) = (self.long_wait, self.calm);
        *self = Self { on, long_wait, calm, ..Self::default() };
        ask_for_less(0);
    }

    /// This song came too slowly.
    pub(crate) fn note(&mut self, uri: &str) {
        if !self.on || self.song == uri {
            return;
        }
        (self.song, self.since) = (uri.into(), Some(Instant::now()));
        let now = audio_quality();
        if now.lower() != now {
            self.steps += 1;
            ask_for_less(self.steps);
        }
    }

    /// Before a song is asked for.
    pub(crate) fn relax(&mut self) {
        if self.steps > 0 && self.since.is_none_or(|t| t.elapsed() >= self.calm) {
            self.steps -= 1;
            self.since = Some(Instant::now());
            ask_for_less(self.steps);
        }
    }

    #[cfg(test)]
    pub(crate) fn calm(&mut self) {
        self.since = None;
    }
}
