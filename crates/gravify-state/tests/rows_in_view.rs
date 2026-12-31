//! A long list is asked for piece by piece while somebody scrolls through it. Whatever happens on the way, the rows on the
//! screen have to come, and before those that were only passed.

use gravify_state::{Failure, Rows};
use std::collections::BTreeSet;
use std::ops::Range;

const PAGE: usize = 20;
const VIEW: usize = 45;
/// Requests to one server at a time, see `DEFAULT_MAX_PARALLEL_PER_HOST` of the runtime.
const SENT: usize = 6;

struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as usize % n
    }
}

/// The server, and what is on its way to it: first come, first served.
struct Server {
    total: usize,
    line: Vec<usize>,
}

impl Server {
    fn answer(&mut self, at: usize, rows: &mut Rows<usize>) {
        let offset = self.line.remove(at);
        rows.arrived(offset, self.total, (offset..self.total.min(offset + PAGE)).collect());
    }

    /// One frame after each answer, as in the window, until nobody waits for anything.
    fn settle(&mut self, rows: &mut Rows<usize>, now: f64, view: impl Fn(&Rows<usize>) -> Range<usize>) {
        for _ in 0..10_000 {
            self.line.extend(rows.ask_again(view(rows), now).0);
            if self.line.is_empty() {
                return;
            }
            self.answer(0, rows);
        }
        panic!("it never ends");
    }
}

fn there(rows: &Rows<usize>, mut view: Range<usize>) -> bool {
    view.all(|i| rows.get(i) == Some(&i))
}

#[test]
fn where_the_bar_stops_comes_before_what_was_passed() {
    let mut rows = Rows::new(10_000, PAGE);
    let mut server = Server { total: 10_000, line: Vec::new() };
    for top in (0..10_000 - VIEW).step_by(10) {
        server.line.extend(rows.ask(top..top + VIEW));
    }
    let view = 10_000 - VIEW..10_000;
    let mut answers = 0;
    while !there(&rows, view.clone()) {
        server.line.extend(rows.ask(view.clone()));
        server.answer(0, &mut rows);
        answers += 1;
    }
    assert!(answers <= SENT + view.len().div_ceil(PAGE), "{answers} pages came before those on the screen");
    // Those that were passed are still to be had.
    server.settle(&mut rows, 0., |_| 5_000..5_000 + VIEW);
    assert!(there(&rows, 5_000..5_000 + VIEW));
}

#[test]
fn a_refresh_during_a_pull_sends_no_more_than_before() {
    let mut rows = Rows::<usize>::new(10_000, PAGE);
    let mut sent = rows.ask(0..500).len();
    rows.outdate();
    sent += rows.ask(5_000..5_500).len();
    assert_eq!(sent, SENT);
}

/// Pulls, jumps, turns round, sorts, loses the connection, is told to wait and lets the list change, in any order.
#[test]
fn no_row_on_the_screen_stays_empty() {
    for seed in 0..3_000 {
        let mut random = Random(seed);
        let mut server = Server { total: 1 + random.below(3_000), line: Vec::new() };
        let mut rows = Rows::new(server.total, PAGE);
        // In every other run the list stays as it is.
        let calm = seed % 2 == 0;
        let mut top = 0;
        let mut now = 0.;
        for _ in 0..random.below(400) {
            now += random.below(1_000) as f64 / 1_000.;
            match random.below(24) {
                0 => top = random.below(server.total),
                1..=8 => top += random.below(60),
                9..=12 => top = top.saturating_sub(random.below(60)),
                13..=17 if !server.line.is_empty() => {
                    let at = random.below(server.line.len().min(SENT));
                    server.answer(at, &mut rows);
                }
                18 if !server.line.is_empty() => {
                    let at = random.below(server.line.len().min(SENT));
                    rows.failed(server.line.remove(at), Failure::Other, now);
                }
                19 => rows.retry(),
                23 if !server.line.is_empty() => {
                    let at = random.below(server.line.len().min(SENT));
                    rows.failed(server.line.remove(at), Failure::Busy(None), now);
                }
                20 if !calm && random.below(4) == 0 => rows.outdate(),
                21 if !calm && random.below(4) == 0 => server.total = 1 + random.below(3_000),
                22 => server.line.extend(rows.ask(rows.missing())),
                _ => {}
            }
            top = top.min(server.total - 1);
            let (asked, due) = rows.ask_again(top..top + VIEW, now);
            assert!(due > now, "seed {seed}: a frame for nothing");
            server.line.extend(asked);
            let different = server.line.iter().collect::<BTreeSet<_>>().len();
            assert!(!calm || different == server.line.len(), "seed {seed}: asked twice");
        }
        // The connection is back, and what had failed is asked for again, at once or when its pause is over.
        while !server.line.is_empty() {
            server.answer(0, &mut rows);
        }
        if seed % 3 == 0 {
            rows.retry();
        } else {
            now += 64.;
        }
        server.settle(&mut rows, now, |_| top..top + VIEW);
        // A list that changed without a word is noticed with the next answer.
        if rows.len() == server.total {
            let end = server.total.min(top + VIEW);
            assert!(there(&rows, top..end), "seed {seed}: {top}..{end} of {}", server.total);
        }
        rows.outdate();
        server.settle(&mut rows, now, |rows| rows.missing());
        assert!(rows.is_complete() && rows.len() == server.total && there(&rows, 0..server.total), "seed {seed}");
    }
}
