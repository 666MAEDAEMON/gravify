//! Which rows of a tracklist are selected, and what clicks, keys, right-clicks and drags do to that.
//! Behavior: `docs/spec/track-row.md`. Rows are addressed by their index in the list as shown.

use std::collections::BTreeSet;

/// Modifier keys that matter for a selection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub shift: bool,
    pub ctrl: bool,
}

/// What a list allows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Caps {
    /// More than one row can be selected.
    pub multiple: bool,
    /// The list can switch to select mode, where every row shows a checkbox.
    pub select_mode: bool,
}

/// The menu a right-click opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowMenu {
    Single(usize),
    /// For all selected rows.
    Selection,
}

/// State of the checkbox in the list header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderCheck {
    None,
    Some,
    All,
}

/// A row that later Shift clicks measure from, with the rows its last range selected.
#[derive(Clone, Debug)]
struct Anchor {
    index: usize,
    range: Vec<usize>,
}

#[derive(Clone, Debug)]
pub struct Selection {
    caps: Caps,
    len: usize,
    rows: BTreeSet<usize>,
    anchors: Vec<Anchor>,
    mode: bool,
    waits: Option<usize>,
}

impl Selection {
    pub fn new(len: usize, caps: Caps) -> Self {
        let anchors = vec![Anchor { index: 0, range: Vec::new() }];
        Self { caps, len, rows: BTreeSet::new(), anchors, mode: false, waits: None }
    }

    pub fn is_selected(&self, index: usize) -> bool {
        self.rows.contains(&index)
    }

    /// Selected rows from top to bottom.
    pub fn rows(&self) -> impl ExactSizeIterator<Item = usize> + '_ {
        self.rows.iter().copied()
    }

    pub fn count(&self) -> usize {
        self.rows.len()
    }

    /// The row whose menu waits until all selected rows are there. It moves along with the rows.
    pub fn waits(&self) -> Option<usize> {
        self.waits
    }

    pub fn wait_at(&mut self, row: Option<usize>) {
        self.waits = row;
    }

    /// Selected rows from `index` on.
    pub fn rows_from(&self, index: usize) -> impl Iterator<Item = usize> + '_ {
        self.rows.range(index..).copied()
    }

    pub fn any_in(&self, rows: std::ops::Range<usize>) -> bool {
        !rows.is_empty() && self.rows.range(rows).next().is_some()
    }

    pub fn in_select_mode(&self) -> bool {
        self.mode
    }

    pub fn header(&self) -> HeaderCheck {
        match self.rows.len() {
            0 => HeaderCheck::None,
            n if n == self.len => HeaderCheck::All,
            _ => HeaderCheck::Some,
        }
    }

    pub fn clear(&mut self) {
        self.rows.clear();
        self.anchors = vec![Anchor { index: 0, range: Vec::new() }];
    }

    /// Switches select mode. Entering or leaving it drops the selection.
    pub fn set_select_mode(&mut self, on: bool) {
        let next = on && self.caps.select_mode;
        if next != self.mode {
            self.mode = next;
            self.clear();
        }
    }

    /// The list was replaced, sorted or filtered. `moved` gives the new index of a row, or `None` when it is gone.
    pub fn remap(&mut self, len: usize, moved: impl Fn(usize) -> Option<usize>) {
        let new = |i: usize| moved(i).filter(|i| *i < len);
        let top = self.anchors.last().map(|a| a.index);
        self.len = len;
        self.waits = self.waits.and_then(new);
        self.rows = self.rows.iter().filter_map(|i| new(*i)).collect();
        let anchor = top.and_then(new).filter(|i| self.rows.contains(i)).unwrap_or(0);
        self.anchors = vec![Anchor { index: anchor, range: Vec::new() }];
    }

    /// Like [`Self::remap`], when only the rows of `moved` have another place or none.
    pub fn shift(&mut self, len: usize, moved: &[(usize, Option<usize>)]) {
        if self.len == len && moved.is_empty() {
            return;
        }
        self.len = len;
        let new = |i: usize| match moved.binary_search_by_key(&i, |m| m.0) {
            Ok(at) => moved[at].1,
            Err(_) => Some(i),
        };
        let new = |i: usize| new(i).filter(|i| *i < len);
        self.waits = self.waits.and_then(new);
        for (from, _) in moved {
            self.rows.remove(from);
        }
        self.rows.extend(moved.iter().filter_map(|m| m.1));
        drop(self.rows.split_off(&len));
        let top = self.anchors.last().map(|a| a.index);
        let anchor = top.and_then(new).filter(|i| self.rows.contains(i)).unwrap_or(0);
        self.anchors = vec![Anchor { index: anchor, range: Vec::new() }];
    }

    /// A primary click on the row, outside its links and buttons. A click on its checkbox does the same.
    pub fn click(&mut self, index: usize, mods: Mods) {
        self.click_inner(index, mods, true);
    }

    fn click_inner(&mut self, index: usize, mods: Mods, allow_enter_mode: bool) {
        if index >= self.len {
            return;
        }
        if mods.shift && self.caps.multiple {
            if allow_enter_mode {
                self.enter_mode();
            }
            if self.mode && self.rows.is_empty() {
                self.toggle(index);
            } else {
                self.extend_to(index);
            }
        } else if (mods.ctrl && self.caps.multiple) || self.mode {
            if allow_enter_mode && mods.ctrl {
                self.enter_mode();
            }
            self.toggle(index);
        } else {
            self.only(index);
        }
    }

    /// A right-click. Returns the menu to open.
    pub fn context_menu(&mut self, index: usize, mods: Mods) -> RowMenu {
        if !self.is_selected(index) {
            if self.mode {
                return RowMenu::Single(index);
            }
            self.click_inner(index, mods, false);
        }
        if self.is_selected(index) && self.rows.len() >= 2 {
            RowMenu::Selection
        } else {
            RowMenu::Single(index)
        }
    }

    /// Arrow up or down from the focused row. Returns the row that gets the focus.
    pub fn arrow(&mut self, focused: usize, down: bool, shift: bool) -> usize {
        if focused >= self.len {
            return focused;
        }
        let Some(next) = (if down { focused.checked_add(1) } else { focused.checked_sub(1) }) else {
            return focused;
        };
        if next >= self.len {
            return focused;
        }
        if self.mode {
            return next;
        }
        if !(shift && self.caps.multiple) {
            self.only(next);
        } else if self.is_selected(next) {
            self.toggle(focused);
        } else if self.is_selected(focused) {
            self.toggle(next);
        } else {
            self.toggle(next);
            self.toggle(focused);
        }
        next
    }

    /// Selects every row. A list that is still loading has to be complete first.
    pub fn select_all(&mut self) {
        if !self.caps.multiple {
            return;
        }
        if self.len == 0 {
            self.clear();
            return;
        }
        self.enter_mode();
        self.rows = (0..self.len).collect();
        self.anchors = vec![Anchor { index: 0, range: (0..self.len).collect() }];
    }

    /// The rows a drag that starts on `index` carries. Dragging an unselected row keeps the current selection.
    pub fn dragged(&mut self, index: usize) -> Vec<usize> {
        if index >= self.len {
            return Vec::new();
        }
        if !self.is_selected(index) {
            return vec![index];
        }
        self.rows().collect()
    }

    fn enter_mode(&mut self) {
        self.mode |= self.caps.select_mode;
    }

    fn only(&mut self, index: usize) {
        self.clear();
        self.rows.insert(index);
        self.anchors.push(Anchor { index, range: Vec::new() });
    }

    fn toggle(&mut self, index: usize) {
        if self.rows.insert(index) {
            self.anchors.push(Anchor { index, range: Vec::new() });
        } else {
            self.rows.remove(&index);
            if !self.mode && self.anchors.len() > 1 {
                self.anchors.pop();
            }
        }
    }

    fn extend_to(&mut self, index: usize) {
        let Some(anchor) = self.anchors.last_mut() else { return };
        for i in anchor.range.drain(..) {
            self.rows.remove(&i);
        }
        let (from, to) = (anchor.index.min(index), anchor.index.max(index));
        for i in from..=to {
            self.rows.insert(i);
            anchor.range.push(i);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAIN: Mods = Mods { shift: false, ctrl: false };
    const CTRL: Mods = Mods { shift: false, ctrl: true };
    const SHIFT: Mods = Mods { shift: true, ctrl: false };

    /// A list that allows several rows but has no select mode.
    fn list() -> Selection {
        Selection::new(20, Caps { multiple: true, select_mode: false })
    }

    fn with_mode() -> Selection {
        Selection::new(20, Caps { multiple: true, select_mode: true })
    }

    fn rows(s: &Selection) -> Vec<usize> {
        s.rows().collect()
    }

    #[test]
    fn a_shift_of_a_few_rows_is_the_same_as_finding_all_of_them_again() {
        for (len, moved) in [
            (20, vec![]),
            (19, vec![(7, None), (8, Some(7)), (9, Some(8)), (19, None)]),
            (20, vec![(5, Some(9)), (6, Some(5)), (7, Some(6)), (8, Some(7)), (9, Some(8))]),
        ] {
            for waits in [None, Some(6), Some(7), Some(12)] {
                let mut one = list();
                one.click(4, PLAIN);
                one.click(19, SHIFT);
                one.wait_at(waits);
                let mut other = one.clone();
                one.remap(len, |i| moved.iter().find(|m| m.0 == i).map_or(Some(i), |m| m.1));
                other.shift(len, &moved);
                assert_eq!((rows(&one), one.waits(), one.header()), (rows(&other), other.waits(), other.header()));
                one.click(15, SHIFT);
                other.click(15, SHIFT);
                assert!(
                    !moved.is_empty() && rows(&one) == rows(&other) || rows(&other) == (4..=15).collect::<Vec<_>>()
                );
            }
        }
    }

    #[test]
    fn a_click_selects_only_that_row() {
        let mut s = list();
        s.click(3, PLAIN);
        s.click(5, PLAIN);
        assert_eq!(rows(&s), [5]);
        s.click(99, PLAIN);
        assert_eq!(rows(&s), [5]);
    }

    #[test]
    fn ctrl_toggles_without_touching_the_rest() {
        let mut s = list();
        s.click(3, PLAIN);
        s.click(7, CTRL);
        s.click(9, CTRL);
        s.click(7, CTRL);
        assert_eq!(rows(&s), [3, 9]);
    }

    #[test]
    fn a_new_range_replaces_the_last_one_from_the_same_row() {
        let mut s = list();
        s.click(5, PLAIN);
        s.click(8, SHIFT);
        assert_eq!(rows(&s), [5, 6, 7, 8]);
        s.click(3, SHIFT);
        assert_eq!(rows(&s), [3, 4, 5]);
    }

    #[test]
    fn a_range_leaves_rows_outside_it_alone_and_replaces_rows_inside_it() {
        let mut s = list();
        s.click(12, PLAIN);
        s.click(5, CTRL);
        s.click(8, SHIFT);
        assert_eq!(rows(&s), [5, 6, 7, 8, 12]);
        s.click(6, SHIFT);
        assert_eq!(rows(&s), [5, 6, 12]);
        s.click(14, SHIFT);
        assert_eq!(rows(&s), (5..=14).collect::<Vec<_>>());
        s.click(6, SHIFT);
        assert_eq!(rows(&s), [5, 6]);
    }

    #[test]
    fn ctrl_deselect_keeps_the_bottom_anchor_range() {
        let mut s = list();
        s.click(5, SHIFT);
        s.click(3, CTRL);
        s.click(2, SHIFT);
        assert_eq!(rows(&s), [0, 1, 2]);
    }

    #[test]
    fn a_range_without_a_start_begins_at_the_top() {
        let mut s = list();
        s.click(2, SHIFT);
        assert_eq!(rows(&s), [0, 1, 2]);
    }

    #[test]
    fn a_first_shift_click_that_starts_select_mode_takes_one_row() {
        let mut s = with_mode();
        s.click(4, SHIFT);
        assert!(s.in_select_mode());
        assert_eq!(rows(&s), [4]);
        s.click(6, SHIFT);
        assert_eq!(rows(&s), [4, 5, 6]);
    }

    #[test]
    fn modifiers_turn_select_mode_on_where_it_exists() {
        let mut s = with_mode();
        s.click(2, PLAIN);
        assert!(!s.in_select_mode());
        s.click(4, CTRL);
        assert!(s.in_select_mode());
        assert_eq!(rows(&s), [2, 4]);
        // From here plain clicks toggle.
        s.click(6, PLAIN);
        s.click(2, PLAIN);
        assert_eq!(rows(&s), [4, 6]);
        s.set_select_mode(false);
        assert_eq!(s.count(), 0);

        let mut s = list();
        s.click(4, CTRL);
        assert!(!s.in_select_mode());
    }

    #[test]
    fn right_click_picks_the_row_or_keeps_the_selection() {
        let mut s = list();
        s.click(2, PLAIN);
        assert_eq!(s.context_menu(4, PLAIN), RowMenu::Single(4));
        assert_eq!(rows(&s), [4]);
        s.click(6, SHIFT);
        assert_eq!(s.context_menu(5, PLAIN), RowMenu::Selection);
        assert_eq!(rows(&s), [4, 5, 6]);
    }

    #[test]
    fn right_click_in_select_mode_does_not_change_the_selection() {
        let mut s = with_mode();
        s.click(2, CTRL);
        s.click(3, CTRL);
        assert_eq!(s.context_menu(8, PLAIN), RowMenu::Single(8));
        assert_eq!(rows(&s), [2, 3]);
        assert_eq!(s.context_menu(3, PLAIN), RowMenu::Selection);
    }

    #[test]
    fn arrows_move_the_selection_and_stop_at_the_ends() {
        let mut s = list();
        s.click(1, PLAIN);
        assert_eq!(s.arrow(1, false, false), 0);
        assert_eq!(s.arrow(0, false, false), 0);
        assert_eq!(rows(&s), [0]);
        assert_eq!(s.arrow(19, true, false), 19);
    }

    #[test]
    fn shift_arrows_grow_and_give_back() {
        let mut s = list();
        s.click(5, PLAIN);
        let f = s.arrow(5, true, true);
        let f = s.arrow(f, true, true);
        assert_eq!(rows(&s), [5, 6, 7]);
        let f = s.arrow(f, false, true);
        assert_eq!((f, rows(&s)), (6, vec![5, 6]));
    }

    #[test]
    fn arrows_only_move_the_focus_in_select_mode() {
        let mut s = with_mode();
        s.click(5, CTRL);
        assert_eq!(s.arrow(5, true, true), 6);
        assert_eq!(rows(&s), [5]);
    }

    #[test]
    fn select_all_and_the_header_checkbox() {
        let mut s = with_mode();
        assert_eq!(s.header(), HeaderCheck::None);
        s.click(1, CTRL);
        assert_eq!(s.header(), HeaderCheck::Some);
        s.select_all();
        assert_eq!((s.header(), s.count()), (HeaderCheck::All, 20));
        assert_eq!(Selection::new(0, Caps { multiple: true, select_mode: true }).header(), HeaderCheck::None);
    }

    #[test]
    fn a_drag_takes_the_selection_only_from_a_selected_row() {
        let mut s = list();
        s.click(8, PLAIN);
        s.click(2, CTRL);
        assert_eq!(s.dragged(8), [2, 8]);
        assert_eq!(s.dragged(5), [5]);
        assert_eq!(rows(&s), [2, 8]);

        let mut s = with_mode();
        s.click(8, CTRL);
        s.click(2, PLAIN);
        assert_eq!(s.dragged(8), [2, 8]);
        assert_eq!(s.dragged(5), [5]);
        assert_eq!(rows(&s), [2, 8]);
    }

    #[test]
    fn the_selection_follows_rows_that_move_or_vanish() {
        let mut s = list();
        s.click(4, PLAIN);
        s.click(6, SHIFT);
        // Row 5 is removed, everything below it moves up.
        s.remap(19, |i| match i {
            5 => None,
            i if i > 5 => Some(i - 1),
            i => Some(i),
        });
        assert_eq!(rows(&s), [4, 5]);
        s.click(2, SHIFT);
        assert_eq!(rows(&s), [2, 3, 4, 5]);
    }

    #[test]
    fn remap_resets_to_top_when_the_latest_anchor_vanishes() {
        let mut s = list();
        s.click(10, PLAIN);
        s.click(4, CTRL);
        s.remap(19, |i| match i {
            4 => None,
            i if i > 4 => Some(i - 1),
            i => Some(i),
        });
        assert_eq!(rows(&s), [9]);
        s.click(2, SHIFT);
        assert_eq!(rows(&s), [0, 1, 2, 9]);
    }

    #[test]
    fn shift_click_after_select_all_replaces_the_full_range() {
        let mut s = list();
        s.select_all();
        s.click(3, SHIFT);
        assert_eq!(rows(&s), [0, 1, 2, 3]);

        let mut s = list();
        s.select_all();
        s.click(3, CTRL);
        s.click(2, SHIFT);
        assert_eq!(rows(&s), [0, 1, 2]);
    }

    #[test]
    fn select_all_on_empty_list_does_not_enter_select_mode() {
        let mut s = Selection::new(0, Caps { multiple: true, select_mode: true });
        s.select_all();
        assert!(!s.in_select_mode());
        assert_eq!(s.count(), 0);
    }

    #[test]
    fn shift_click_in_empty_select_mode_takes_one_row() {
        let mut s = with_mode();
        s.set_select_mode(true);
        s.click(4, SHIFT);
        assert_eq!(rows(&s), [4]);
        s.click(6, SHIFT);
        assert_eq!(rows(&s), [4, 5, 6]);

        let mut s = with_mode();
        s.click(8, CTRL);
        s.click(8, PLAIN);
        assert_eq!(rows(&s), [] as [usize; 0]);
        s.click(4, SHIFT);
        assert_eq!(rows(&s), [4]);
    }

    #[test]
    fn right_click_with_modifiers_does_not_enter_select_mode() {
        let mut s = with_mode();
        assert_eq!(s.context_menu(5, SHIFT), RowMenu::Selection);
        assert!(!s.in_select_mode());
        assert_eq!(rows(&s), [0, 1, 2, 3, 4, 5]);

        let mut s = with_mode();
        s.click(2, PLAIN);
        assert_eq!(s.context_menu(4, CTRL), RowMenu::Selection);
        assert!(!s.in_select_mode());
        assert_eq!(rows(&s), [2, 4]);
    }

    #[test]
    fn shift_arrows_update_anchors_and_toggle_unselected_focus() {
        let mut s = list();
        assert_eq!(s.arrow(5, true, true), 6);
        assert_eq!(rows(&s), [5, 6]);
        s.click(8, SHIFT);
        assert_eq!(rows(&s), [5, 6, 7, 8]);

        let mut s = list();
        s.click(6, PLAIN);
        assert_eq!(s.arrow(5, true, true), 6);
        assert_eq!(rows(&s), [5, 6]);
    }

    #[test]
    fn arrow_guards_overflow_and_out_of_range_focus() {
        let mut s = list();
        assert_eq!(s.arrow(usize::MAX, true, false), usize::MAX);
        assert_eq!(rows(&s), [] as [usize; 0]);

        let mut s = Selection::new(5, Caps { multiple: true, select_mode: false });
        assert_eq!(s.arrow(5, false, true), 5);
        assert_eq!(rows(&s), [] as [usize; 0]);

        let mut s = Selection::new(0, Caps { multiple: true, select_mode: false });
        assert_eq!(s.arrow(0, false, true), 0);
        assert_eq!(rows(&s), [] as [usize; 0]);
    }

    #[test]
    fn dragged_out_of_range_is_empty() {
        let mut s = Selection::new(0, Caps { multiple: true, select_mode: false });
        assert_eq!(s.dragged(0), [] as [usize; 0]);
        assert_eq!(list().dragged(20), [] as [usize; 0]);
    }

    #[test]
    fn set_select_mode_clears_only_on_actual_transition() {
        let mut s = list();
        s.click(3, PLAIN);
        s.set_select_mode(true);
        assert!(!s.in_select_mode());
        assert_eq!(rows(&s), [3]);
        s.set_select_mode(false);
        assert_eq!(rows(&s), [3]);

        let mut s = with_mode();
        s.click(3, PLAIN);
        s.set_select_mode(true);
        assert!(s.in_select_mode());
        assert_eq!(rows(&s), [] as [usize; 0]);
        s.click(4, PLAIN);
        s.set_select_mode(true);
        assert_eq!(rows(&s), [4]);
    }

    #[test]
    fn lists_for_one_row_ignore_modifiers() {
        let mut s = Selection::new(5, Caps { multiple: false, select_mode: false });
        s.click(1, PLAIN);
        s.click(3, SHIFT);
        assert_eq!(rows(&s), [3]);
        s.click(4, CTRL);
        assert_eq!(rows(&s), [4]);
        s.select_all();
        assert_eq!(rows(&s), [4]);
    }

    #[test]
    fn a_waiting_menu_moves_along_with_its_row_and_goes_with_it() {
        let mut s = Selection::new(10, Caps { multiple: true, select_mode: true });
        s.wait_at(Some(6));
        s.remap(12, |i| Some(if i < 3 { i } else { i + 2 }));
        assert_eq!(s.waits(), Some(8));
        s.remap(11, |i| (i != 8).then_some(i));
        assert_eq!(s.waits(), None);
    }
}
