//! The highlight of the row under the pointer. A list has one, and it follows the pointer from row to row: the new row is
//! covered at once and the old one is let go a moment later. See `docs/spec/motion.md`.

use crate::motion::{HOVER_IN, HOVER_OUT, HOVER_TRAIL};
use crate::view::View;
use rust_glass::animation::Spring;
use rust_glass::prelude::*;

#[derive(Clone, Copy, Default)]
struct Pill {
    /// The row under the pointer.
    row: Rect,
    /// Upper and lower edge, on their way to those of the row.
    edges: [Spring; 2],
    alpha: f32,
    /// Whether a row was under the pointer in the frame of `time`.
    hit: bool,
    time: f64,
}

/// How many rows the highlight stretches over at most. Farther away it appears anew.
const REACH: f32 = 3.;

impl Pill {
    fn step(&mut self, ctx: &mut Context) {
        if self.time == ctx.time {
            return;
        }
        let dt = ctx.dt;
        self.time = ctx.time;
        let hit = std::mem::take(&mut self.hit);
        if self.alpha == 0. && !hit {
            return;
        }
        if ctx.theme.reduce_motion {
            self.alpha = if hit { 1. } else { 0. };
            self.edges = [Spring::new(self.row.min.y), Spring::new(self.row.max.y)];
            return;
        }
        let step = if hit { dt / HOVER_IN } else { -dt / HOVER_OUT };
        self.alpha = (self.alpha + step).clamp(0., 1.);
        let mut moving = self.alpha != if hit { 1. } else { 0. };
        for (edge, to) in self.edges.iter_mut().zip([self.row.min.y, self.row.max.y]) {
            moving |= edge.step_within(to, HOVER_TRAIL, dt, 0.25);
        }
        if moving {
            ctx.request_repaint();
        }
    }

    /// The pointer is on `row`.
    fn hit(&mut self, ctx: &mut Context, row: Rect) {
        self.hit = true;
        if row == self.row && self.alpha > 0. {
            return;
        }
        let far = (row.center().y - self.row.center().y).abs() > REACH * row.height() || row.min.x != self.row.min.x;
        self.row = row;
        if self.alpha == 0. || far || ctx.theme.reduce_motion {
            self.edges = [Spring::new(row.min.y), Spring::new(row.max.y)];
            // Something is seen in the very first frame.
            self.alpha = if ctx.theme.reduce_motion { 1. } else { (ctx.dt / HOVER_IN).clamp(0.4, 1.) };
        }
        ctx.request_repaint();
    }

    /// What it covers: the row and all the way to where it came from.
    fn area(&self) -> Rect {
        let [top, end] = self.edges.map(|e| e.value);
        let r = self.row;
        rect(r.min.x, top.min(r.min.y), r.width(), end.max(r.max.y) - top.min(r.min.y))
    }
}

/// Draws the part of the highlight of `list` that lies in `row`, and returns how strongly the row is lit, from 0 to 1.
/// Call it for every row before its content. It costs nothing while the pointer rests.
pub(crate) fn row(ui: &mut Ui, list: Id, row: Rect, over: bool, corner: f32, color: Color) -> f32 {
    let id = list.with("hover");
    let mut pill = ui.ctx.get::<Pill>(id);
    let before = (pill.time, pill.hit);
    pill.step(ui.ctx);
    if over {
        pill.hit(ui.ctx, row);
    }
    if over || before != (pill.time, pill.hit) {
        ui.ctx.set(id, pill);
    }
    if pill.alpha == 0. {
        return 0.;
    }
    let area = pill.area();
    let part = area.intersect(row);
    if !part.is_positive() || part.min.x != row.min.x {
        return 0.;
    }
    let clip = ui.clip;
    ui.clip = clip.intersect(row);
    ui.painter().fill(area, Corner::Circular(corner), color.fade(pill.alpha));
    ui.clip = clip;
    let lit = part.height() / row.height() * pill.alpha;
    if over {
        lit.max(pill.alpha)
    } else {
        lit
    }
}

/// How visible the number of a row is and the sign to play that takes its place. They never lie on each other.
pub(crate) fn swapped(lit: f32) -> [f32; 2] {
    [(1. - 2. * lit).max(0.), (2. * lit - 1.).max(0.)]
}

/// Draws what appears with a lit row. While it goes away it is only a picture: nothing finds it any more.
pub(crate) fn controls<R>(
    ui: &mut Ui,
    v: &mut View,
    lit: f32,
    over: bool,
    f: impl FnOnce(&mut Ui, &mut View) -> R,
) -> R {
    let opacity = ui.opacity;
    let marks = if over { None } else { v.marks.take() };
    ui.opacity *= lit;
    let r = f(ui, v);
    ui.opacity = opacity;
    if !over {
        v.marks = marks;
    }
    r
}

/// How visible something is that belongs to the thing under the pointer: there at once, gone a little later.
pub(crate) fn fade(ctx: &mut Context, id: Id, over: bool) -> f32 {
    let id = id.with("hover fade");
    let before = ctx.try_get::<f32>(id);
    if !over && before.is_none_or(|b| b == 0.) {
        return 0.;
    }
    let step = if over { ctx.dt / HOVER_IN } else { -ctx.dt / HOVER_OUT };
    let now = match before {
        _ if ctx.theme.reduce_motion => {
            if over {
                1.
            } else {
                0.
            }
        }
        Some(b) if b > 0. => (b + step).clamp(0., 1.),
        _ => step.clamp(0.4, 1.),
    };
    if now != if over { 1. } else { 0. } {
        ctx.request_repaint();
    }
    ctx.set(id, now);
    now
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROW: f32 = 50.;

    /// Draws ten rows with the pointer on one of them and returns how each is lit, and whether another frame follows.
    fn frame(ctx: &mut Context, at: f64, over: Option<usize>) -> (Vec<f32>, bool) {
        let screen = rect(0., 0., 300., 10. * ROW);
        ctx.begin_frame(screen.size(), 1., at, &[]);
        let layer = ctx.layer(Id::new("list"), Order::Content);
        let lit = {
            let mut ui = Ui::new(ctx, layer, Id::new("list"), screen);
            let line = |i: usize| rect(0., i as f32 * ROW, 300., ROW);
            (0..10).map(|i| row(&mut ui, Id::new("rows"), line(i), over == Some(i), 4., Color::WHITE)).collect()
        };
        let more = ctx.wants_repaint();
        ctx.end_frame();
        (lit, more)
    }

    #[test]
    fn the_highlight_is_there_at_once_follows_and_rests() {
        let mut ctx = Context::new();
        let mut time = 0.;
        let mut next = |over| {
            time += 1. / 60.;
            frame(&mut ctx, time, over)
        };
        assert_eq!(next(None), (vec![0.; 10], false));
        assert!(next(Some(2)).0[2] >= 0.4);
        for _ in 0..20 {
            next(Some(2));
        }
        assert_eq!(next(Some(2)), ((0..10).map(|i| if i == 2 { 1. } else { 0. }).collect(), false));
        // The next row is lit in the same frame, and the last one is let go bit by bit.
        assert_eq!(next(Some(3)).0[3], 1.);
        let trail: Vec<f32> = (0..20).map(|_| next(Some(3)).0[2]).collect();
        assert!(trail[0] > 0.3 && trail[0] < 1., "{trail:?}");
        assert!(trail.windows(2).all(|w| w[1] <= w[0]) && trail[19] == 0., "{trail:?}");
        // Far away it does not sweep over everything between.
        assert_eq!(next(Some(9)).0[5], 0.);
        let mut left = 0;
        while next(None).1 {
            left += 1;
        }
        assert!((5..20).contains(&left), "{left} frames");
        assert_eq!(next(None).0, vec![0.; 10]);
    }
}
