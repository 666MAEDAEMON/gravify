//! Back and forward, and the scroll position of every page. Behavior: `docs/spec/global-shell.md` sections 6 and 7.

use crate::route::Location;
use std::collections::HashMap;

/// How long a page that is still loading may take before its old scroll position is given up.
const RESTORE_WITHIN: f64 = 3.0;
const MAX_ENTRIES: usize = 256;
const MAX_SCROLL: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Restore {
    top: f32,
    until: f64,
}

#[derive(Clone, Debug)]
pub struct History {
    entries: Vec<Location>,
    at: usize,
    scroll: HashMap<String, (f32, u64)>,
    scroll_seq: u64,
    restore: Option<Restore>,
}

impl History {
    pub fn new(start: Location) -> Self {
        Self { entries: vec![start], at: 0, scroll: HashMap::new(), scroll_seq: 0, restore: None }
    }

    pub fn current(&self) -> &Location {
        &self.entries[self.at]
    }

    /// Whether the page was opened, now or before.
    pub fn has(&self, route: &crate::Route) -> bool {
        self.entries.iter().any(|e| e.route == *route)
    }

    /// Smaller than before after going back.
    pub fn position(&self) -> usize {
        self.at
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        false
    }

    pub fn can_go(&self, by: isize) -> bool {
        self.at.checked_add_signed(by).is_some_and(|to| to < self.entries.len())
    }

    /// Goes to a new page. Going to the address that is already open does nothing. `scroll_top` is where the page that is
    /// left stands.
    pub fn push(&mut self, to: Location, scroll_top: f32) -> bool {
        if *self.current() == to {
            return false;
        }
        self.leave(scroll_top);
        self.entries.truncate(self.at + 1);
        self.entries.push(to);
        self.at += 1;
        if self.entries.len() > MAX_ENTRIES {
            let drop = self.entries.len() - MAX_ENTRIES;
            self.entries.drain(..drop);
            self.at -= drop;
        }
        self.restore = None;
        true
    }

    pub fn replace(&mut self, to: Location, scroll_top: f32) {
        self.leave(scroll_top);
        self.entries[self.at] = to;
        self.restore = None;
    }

    /// Back is -1, forward is 1.
    pub fn go(&mut self, by: isize, scroll_top: f32, now: f64) -> bool {
        if by == 0 || !self.can_go(by) {
            return false;
        }
        self.leave(scroll_top);
        self.at = self.at.saturating_add_signed(by);
        let top = self.scroll.get(&self.current().route.scroll_key()).map_or(0.0, |(t, _)| *t);
        self.restore =
            (top > 0.0 && top.is_finite() && now.is_finite()).then_some(Restore { top, until: now + RESTORE_WITHIN });
        true
    }

    fn leave(&mut self, scroll_top: f32) {
        // A page that is left before it got its position back keeps the old one.
        let top = self.restore.map_or(scroll_top, |r| r.top);
        let top = if top.is_finite() { top.max(0.0) } else { 0.0 };
        self.scroll_seq = self.scroll_seq.wrapping_add(1);
        let key = self.current().route.scroll_key();
        if !self.scroll.contains_key(&key) && self.scroll.len() >= MAX_SCROLL {
            if let Some(oldest) = self.scroll.iter().min_by_key(|(_, (_, seq))| *seq).map(|(k, _)| k.clone()) {
                self.scroll.remove(&oldest);
            }
        }
        self.scroll.insert(key, (top, self.scroll_seq));
    }

    pub fn is_restoring(&self) -> bool {
        self.restore.is_some()
    }

    /// Called with the laid out height of the page. Returns the position to jump to, once the page is tall enough.
    pub fn restore_scroll(&mut self, content_height: f32, view_height: f32, now: f64) -> Option<f32> {
        let r = self.restore?;
        if !now.is_finite() {
            self.restore = None;
            return None;
        }
        if content_height.is_finite() && view_height.is_finite() && content_height >= r.top + view_height {
            self.restore = None;
            return Some(r.top);
        }
        if now >= r.until {
            self.restore = None;
        }
        None
    }

    /// The user scrolled. Their position counts from now on.
    pub fn cancel_restore(&mut self) {
        self.restore = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::route::Route;

    fn album(id: &str) -> Location {
        Route::Album(id.into()).into()
    }

    #[test]
    fn back_and_forward_restore_the_scroll_position() {
        let mut h = History::new(Route::Home.into());
        assert!(!h.can_go(-1) && !h.can_go(1));
        h.push(album("a"), 250.0);
        h.push(album("b"), 900.0);
        assert!(h.go(-1, 40.0, 10.0));
        assert_eq!(h.current(), &album("a"));
        assert_eq!(h.restore_scroll(600.0, 700.0, 10.1), None);
        assert_eq!(h.restore_scroll(5000.0, 700.0, 10.2), Some(900.0));
        assert_eq!(h.restore_scroll(5000.0, 700.0, 10.3), None);
        assert!(h.go(1, 900.0, 11.0));
        assert_eq!(h.restore_scroll(5000.0, 700.0, 11.0), Some(40.0));
        assert!(!h.go(1, 0.0, 11.0));
    }

    #[test]
    fn a_new_page_starts_at_the_top_and_cuts_off_forward() {
        let mut h = History::new(Route::Home.into());
        h.push(album("a"), 10.0);
        h.go(-1, 20.0, 0.0);
        assert!(h.push(album("b"), 10.0));
        assert!(!h.is_restoring() && !h.can_go(1));
        assert_eq!(h.len(), 2);
        assert!(!h.push(album("b"), 5.0));
        assert_eq!(h.len(), 2);
    }

    #[test]
    fn restoring_gives_up_and_an_unfinished_restore_keeps_the_position() {
        let mut h = History::new(Route::Home.into());
        h.push(album("a"), 800.0);
        h.go(-1, 0.0, 0.0);
        // Left again while the page was still loading.
        h.go(1, 0.0, 1.0);
        h.go(-1, 0.0, 2.0);
        assert_eq!(h.restore_scroll(100.0, 700.0, 4.9), None);
        assert!(h.is_restoring());
        assert_eq!(h.restore_scroll(2000.0, 700.0, 4.95), Some(800.0));
        h.go(1, 0.0, 5.0);
        h.go(-1, 0.0, 5.0);
        assert_eq!(h.restore_scroll(100.0, 700.0, 8.0), None);
        assert!(!h.is_restoring());
    }

    #[test]
    fn search_results_share_one_position() {
        let search = |q: &str| Location::from(Route::Search { query: q.into(), category: None });
        let mut h = History::new(search("a"));
        h.replace(search("ab"), 0.0);
        h.push(album("x"), 333.0);
        h.go(-1, 0.0, 0.0);
        assert_eq!(h.restore_scroll(9999.0, 500.0, 0.0), Some(333.0));
    }

    #[test]
    fn history_bounds_entries_and_scroll_memory() {
        let mut h = History::new(Route::Home.into());
        for i in 0..600 {
            h.push(album(&i.to_string()), i as f32 + 10.0);
        }
        assert!(h.len() <= 256, "len {}", h.len());
        assert!(h.scroll.len() <= 256, "scroll {}", h.scroll.len());
        assert_eq!(h.current(), &album("599"));
        assert!(h.go(-1, 5.0, 1.0));
        assert_eq!(h.current(), &album("598"));
        assert_eq!(h.restore_scroll(5000.0, 500.0, 1.0), Some(609.0));
    }

    #[test]
    fn non_finite_time_or_scroll_cannot_wedge_restore() {
        let mut h = History::new(Route::Home.into());
        h.push(album("a"), 500.0);
        h.go(-1, f32::NAN, f64::NAN);
        assert!(!h.is_restoring());
        h.go(1, f32::INFINITY, 1.0);
        assert!(!h.is_restoring());
    }
}
