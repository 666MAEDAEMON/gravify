//! Lets the threads of scripts and of the file watcher wake the one that looks after them.

use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

/// What was said since the last [`Signal::take`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Said {
    /// There is something to fetch, and it is complete.
    pub now: bool,
    /// There is something to fetch, but more may follow in a moment: a script is still in its callback, or a file is
    /// still being written.
    pub soon: bool,
}

impl Said {
    /// For [`Signal::wait`]: nothing that is said ends it.
    pub const ALL: Self = Self { now: true, soon: true };

    fn adds_to(self, known: Said) -> bool {
        (self.now && !known.now) || (self.soon && !known.soon)
    }
}

#[derive(Default)]
struct State {
    said: Said,
    rung: bool,
    /// What the owner knew when it went to sleep.
    known: Said,
}

/// Flags to sleep on. They stay up until they are taken: what is said while the owner works is not lost.
///
/// Whoever speaks puts the message where it belongs first. The owner takes the flags first and fetches afterwards.
#[derive(Default)]
pub struct Signal {
    state: Mutex<State>,
    changed: Condvar,
}

impl Signal {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn raise(&self, flag: impl FnOnce(&mut State) -> &mut bool) {
        let mut state = self.lock();
        // Told once is enough, and what changes nothing for the owner lets it sleep.
        let wakes = !std::mem::replace(flag(&mut state), true) && (state.rung || state.said.adds_to(state.known));
        drop(state);
        if wakes {
            self.changed.notify_one();
        }
    }

    pub fn now(&self) {
        self.raise(|s| &mut s.said.now);
    }

    pub fn soon(&self) {
        self.raise(|s| &mut s.said.soon);
    }

    /// Only ends a [`Signal::wait`], for messages that go another way.
    pub fn ring(&self) {
        self.raise(|s| &mut s.rung);
    }

    /// Lowers the flags. What is said from here on wakes the owner again.
    pub fn take(&self) -> Said {
        std::mem::take(&mut self.lock().said)
    }

    /// Sleeps until more is said than `known`, somebody rings, or the time has come. The flags stay up.
    pub fn wait(&self, known: Said, until: Option<Instant>) -> Said {
        let mut state = self.lock();
        state.known = known;
        while !state.rung && !state.said.adds_to(known) {
            state = match until.map(|t| t.saturating_duration_since(Instant::now())) {
                None => self.changed.wait(state).unwrap_or_else(PoisonError::into_inner),
                Some(left) if left.is_zero() => break,
                Some(left) => self.changed.wait_timeout(state, left).unwrap_or_else(PoisonError::into_inner).0,
            };
        }
        state.rung = false;
        state.said
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::time::Duration;

    #[test]
    fn flags_stay_up_until_they_are_taken() {
        let (s, none) = (Signal::default(), Said::default());
        s.soon();
        let soon = s.wait(none, None);
        assert_eq!(soon, Said { now: false, soon: true });
        // The same word again wakes nobody. A stronger one does.
        s.soon();
        let start = Instant::now();
        assert_eq!(s.wait(soon, Some(start + Duration::from_millis(30))), soon);
        assert!(start.elapsed() >= Duration::from_millis(30));
        s.now();
        assert_eq!(s.wait(soon, None), Said { now: true, soon: true });
        let start = Instant::now();
        s.take();
        s.soon();
        s.now();
        s.wait(Said::ALL, Some(start + Duration::from_millis(30)));
        assert!(start.elapsed() >= Duration::from_millis(30));
        s.take();
        s.ring();
        assert_eq!(s.wait(none, None), none);
        s.soon();
        assert_eq!(s.wait(none, None), soon);
    }

    #[test]
    fn no_word_is_lost_between_threads() {
        let s = Arc::new(Signal::default());
        let (tx, rx) = std::sync::mpsc::channel();
        let threads: Vec<_> = (0..4)
            .map(|_| {
                let (s, tx) = (s.clone(), tx.clone());
                std::thread::spawn(move || {
                    for i in 0..20_000 {
                        tx.send(()).unwrap();
                        if i % 2 == 0 {
                            s.now();
                        } else {
                            s.soon();
                        }
                    }
                })
            })
            .collect();
        let mut seen = 0;
        while seen < 80_000 {
            let late = Instant::now() + Duration::from_secs(20);
            assert_ne!(s.wait(Said::default(), Some(late)), Said::default(), "asleep with {seen} seen");
            s.take();
            seen += rx.try_iter().count();
        }
        for t in threads {
            t.join().unwrap();
        }
    }
}
