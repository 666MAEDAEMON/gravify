//! Middle-click scrolling. The gesture rules in docs/spec/autoscroll.md are
//! independent of the viewport and cursor handling in frame.
mod frame;
pub(crate) use frame::{begin, finish};

use std::time::Duration;

const DEAD_ZONE: f32 = 15.;
// Steady travel first appeared at 19 px in the Windows measurements.
const FIRST_MOTION: f32 = 19.;
const EXPONENT: f32 = 2.2;
/// Pixels per second at a distance of one pixel.
const SPEED: f32 = 0.04;
/// After a stall the page goes on from where it was instead of jumping.
const LONGEST_STEP: Duration = Duration::from_millis(100);

/// An area under the pointer, and how far it can still go each way.
#[derive(Clone, Copy, Debug)]
pub struct Area<Id> {
    pub id: Id,
    pub scrolls_x: bool,
    pub scrolls_y: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cursor {
    OriginBoth,
    OriginVertical,
    OriginHorizontal,
    /// Signs of the direction: x to the right, y down.
    Toward {
        x: i8,
        y: i8,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// Pressed, and the pointer has not left the dead zone.
    Pressed,
    Held,
    Locked,
}

#[derive(Clone, Copy, Debug)]
struct Run<Id> {
    origin: [f32; 2],
    pointer: [f32; 2],
    targets: [Option<Id>; 2],
    mode: Mode,
    last_step: Option<f64>,
}

/// Distance to scroll this frame, in logical pixels, positive to the right and down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step<Id> {
    pub x: Option<(Id, f32)>,
    pub y: Option<(Id, f32)>,
}

#[derive(Debug)]
pub struct Autoscroll<Id>(Option<Run<Id>>);

impl<Id> Default for Autoscroll<Id> {
    fn default() -> Self {
        Self(None)
    }
}

fn speed(distance: f32) -> f32 {
    if !distance.is_finite() || distance.abs() < FIRST_MOTION {
        0.
    } else {
        let v = SPEED * distance.abs().powf(EXPONENT) * distance.signum();
        if v.is_finite() {
            v
        } else {
            0.
        }
    }
}

impl<Id: Copy + PartialEq> Autoscroll<Id> {
    pub fn is_active(&self) -> bool {
        self.0.is_some()
    }

    /// Any mouse press. `under` lists the areas under the pointer from the innermost outward.
    /// Returns whether the press was used up here.
    pub fn press(&mut self, middle: bool, at: [f32; 2], on_control: bool, under: &[Area<Id>]) -> bool {
        if self.0.take().is_some() {
            return true;
        }
        if !middle || on_control || !at[0].is_finite() || !at[1].is_finite() {
            return false;
        }
        let targets =
            [under.iter().find(|a| a.scrolls_x).map(|a| a.id), under.iter().find(|a| a.scrolls_y).map(|a| a.id)];
        self.start(at, targets)
    }

    fn start(&mut self, at: [f32; 2], targets: [Option<Id>; 2]) -> bool {
        if targets == [None, None] {
            return false;
        }
        self.0 = Some(Run { origin: at, pointer: at, targets, mode: Mode::Pressed, last_step: None });
        true
    }

    pub fn moved(&mut self, to: [f32; 2]) {
        let Some(run) = &mut self.0 else { return };
        run.pointer = to;
        let outside = (0..2).any(|i| (run.pointer[i] - run.origin[i]).abs() > DEAD_ZONE);
        if run.mode == Mode::Pressed && outside {
            run.mode = Mode::Held;
        }
    }

    /// The middle button was let go.
    pub fn released(&mut self) {
        match self.0.as_mut().map(|run| &mut run.mode) {
            Some(mode @ Mode::Pressed) => *mode = Mode::Locked,
            Some(Mode::Held) => self.0 = None,
            _ => {}
        }
    }

    /// Escape, lost focus, another page. Wheel input leaves a locked run alone.
    pub fn stop(&mut self) -> bool {
        self.0.take().is_some()
    }

    /// Ends it when what it scrolled is gone.
    pub fn keep_only(&mut self, exists: impl Fn(Id) -> bool) {
        self.keep_axes(|id, _| exists(id));
    }

    fn keep_axes(&mut self, exists: impl Fn(Id, bool) -> bool) {
        let Some(run) = &mut self.0 else { return };
        for (axis, target) in run.targets.iter_mut().enumerate() {
            *target = target.filter(|id| exists(*id, axis == 0));
        }
        if run.targets == [None, None] {
            self.0 = None;
        }
    }

    pub fn origin(&self) -> Option<[f32; 2]> {
        self.0.as_ref().map(|run| run.origin)
    }

    pub fn cursor(&self) -> Option<Cursor> {
        let run = self.0.as_ref()?;
        let [x, y] = run.speeds().map(|v| if v == 0. { 0 } else { v.signum() as i8 });
        Some(match (x, y, run.targets) {
            (0, 0, [Some(_), Some(_)]) => Cursor::OriginBoth,
            (0, 0, [None, _]) => Cursor::OriginVertical,
            (0, 0, _) => Cursor::OriginHorizontal,
            _ => Cursor::Toward { x, y },
        })
    }

    /// `None` while nothing moves, so that no frame has to be drawn.
    pub fn step(&self, since_last: Duration) -> Option<Step<Id>> {
        let run = self.0.as_ref()?;
        let seconds = since_last.min(LONGEST_STEP).as_secs_f32();
        let [x, y] = run.speeds();
        let part = |target: Option<Id>, v: f32| target.filter(|_| v != 0.).map(|id| (id, v * seconds));
        let step = Step { x: part(run.targets[0], x), y: part(run.targets[1], y) };
        (step.x.is_some() || step.y.is_some()).then_some(step)
    }
}

impl<Id: Copy + PartialEq> Run<Id> {
    fn speeds(&self) -> [f32; 2] {
        let [x, y] = [0, 1].map(|i| self.pointer[i] - self.origin[i]);
        // An inner horizontal shelf takes precedence over its vertical parent.
        // One viewport that scrolls both ways can still move diagonally.
        let shelf = self.targets[0].is_some() && self.targets[0] != self.targets[1] && x.abs() > DEAD_ZONE;
        [
            if self.targets[0].is_some() { speed(x) } else { 0.0 },
            if self.targets[1].is_some() && !shelf { speed(y) } else { 0.0 },
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: Area<u8> = Area { id: 1, scrolls_x: false, scrolls_y: true };
    const SHELF: Area<u8> = Area { id: 2, scrolls_x: true, scrolls_y: false };
    const SECOND: Duration = Duration::from_secs(1);

    fn started(under: &[Area<u8>]) -> Autoscroll<u8> {
        let mut a = Autoscroll::default();
        assert!(a.press(true, [100., 100.], false, under));
        a
    }

    fn per_second(a: &Autoscroll<u8>) -> Step<u8> {
        let part = a.step(LONGEST_STEP).unwrap();
        let up = |p: Option<(u8, f32)>| p.map(|(id, d)| (id, d * 10.));
        Step { x: up(part.x), y: up(part.y) }
    }

    #[test]
    fn click_and_release_locks_until_the_next_press_which_is_swallowed() {
        let mut a = started(&[LIST]);
        a.moved([104., 110.]);
        a.released();
        assert!(a.is_active());
        a.moved([100., 200.]);
        assert!(a.step(SECOND).is_some());
        assert!(a.press(false, [100., 200.], true, &[LIST]));
        assert!(!a.is_active());
        assert!(!a.press(false, [100., 200.], true, &[LIST]));
    }

    #[test]
    fn hold_and_drag_ends_with_the_release() {
        let mut a = started(&[LIST]);
        a.moved([100., 160.]);
        a.released();
        assert!(!a.is_active());
    }

    #[test]
    fn dragging_back_into_the_dead_zone_still_counts_as_held() {
        let mut a = started(&[LIST]);
        a.moved([100., 160.]);
        a.moved([100., 100.]);
        assert_eq!(a.step(SECOND), None);
        a.released();
        assert!(!a.is_active());
    }

    #[test]
    fn speed_matches_the_spec() {
        let mut a = started(&[LIST]);
        a.moved([100., 115.]);
        assert_eq!(a.step(SECOND), None);
        a.moved([100., 200.]);
        let (id, down) = per_second(&a).y.unwrap();
        assert_eq!(id, 1);
        assert!((down - 1004.8).abs() < 1., "{down}");
        a.moved([100., 0.]);
        assert!((per_second(&a).y.unwrap().1 + 1004.8).abs() < 1.);
    }

    #[test]
    fn a_long_frame_does_not_jump() {
        let mut a = started(&[LIST]);
        a.moved([100., 200.]);
        assert_eq!(a.step(Duration::from_secs(9)), a.step(LONGEST_STEP));
    }

    #[test]
    fn each_axis_finds_its_own_area() {
        let mut a = started(&[SHELF, LIST]);
        assert_eq!(a.cursor(), Some(Cursor::OriginBoth));
        a.moved([40., 180.]);
        let step = a.step(SECOND).unwrap();
        assert_eq!(step.x.unwrap().0, 2);
        assert_eq!(step.y, None);
        assert_eq!(a.cursor(), Some(Cursor::Toward { x: -1, y: 0 }));
        a.moved([114., 160.]);
        let step = per_second(&a);
        assert_eq!(step.x, None);
        assert_eq!(step.y.unwrap().0, 1);
        assert!((step.y.unwrap().1 - 326.6).abs() < 0.1);
    }

    #[test]
    fn one_two_axis_viewport_allows_diagonal_travel() {
        let mut a = started(&[Area { id: 1, scrolls_x: true, scrolls_y: true }]);
        a.moved([40., 180.]);
        let step = per_second(&a);
        assert!(step.x.unwrap().1 < 0. && step.y.unwrap().1 > 0.);
        assert_eq!(a.cursor(), Some(Cursor::Toward { x: -1, y: 1 }));
    }

    #[test]
    fn release_and_visible_motion_have_different_thresholds() {
        for distance in [15., 16., 17., 18., 19.] {
            let mut a = started(&[LIST]);
            a.moved([100., 100. + distance]);
            assert_eq!(a.step(SECOND).is_some(), distance >= 19.);
            a.released();
            assert_eq!(a.is_active(), distance <= 15.);
        }
        for (distance, observed) in
            [(-60., -326.6), (-19., -25.8), (19., 25.7), (30., 71.), (45., 173.5), (60., 326.6), (90., 796.8)]
        {
            assert!((speed(distance) - observed).abs() < 1.0);
        }
    }

    #[test]
    fn an_axis_without_an_area_does_not_scroll_but_still_counts_as_leaving_dead_zone() {
        let mut a = started(&[LIST]);
        assert_eq!(a.cursor(), Some(Cursor::OriginVertical));
        a.moved([300., 100.]);
        assert_eq!(a.cursor(), Some(Cursor::OriginVertical));
        assert_eq!(a.step(SECOND), None);
        a.released();
        assert!(!a.is_active(), "leaving the dead zone on either axis ends on release");
    }

    #[test]
    fn non_finite_or_overflowing_distance_produces_no_step() {
        let mut a = Autoscroll::default();
        assert!(!a.press(true, [f32::NAN, 0.], false, &[LIST]));
        assert!(!a.press(true, [0., f32::INFINITY], false, &[LIST]));
        assert!(!a.is_active());

        let mut a = started(&[LIST]);
        a.moved([100., f32::NAN]);
        assert_eq!(a.step(SECOND), None);
        assert_eq!(a.cursor(), Some(Cursor::OriginVertical));
        a.moved([100., f32::INFINITY]);
        assert_eq!(a.step(SECOND), None);
        a.moved([100., 1e20]);
        assert_eq!(a.step(Duration::ZERO), None);
        assert_eq!(a.step(SECOND), None);
    }

    #[test]
    fn scrolling_distance_is_frame_rate_independent() {
        let mut a = started(&[LIST]);
        a.moved([100., 200.]);
        let sum = |fps: u32| -> f32 {
            let dt = Duration::from_secs_f64(1.0 / fps as f64);
            (0..fps).map(|_| a.step(dt).unwrap().y.unwrap().1).sum()
        };
        let d60 = sum(60);
        let d120 = sum(120);
        let d240 = sum(240);
        assert!((d60 - d120).abs() < 1e-2, "{d60} vs {d120}");
        assert!((d60 - d240).abs() < 1e-2, "{d60} vs {d240}");
    }

    #[test]
    fn controls_other_buttons_and_still_pages_do_not_start_it() {
        let mut a = Autoscroll::default();
        assert!(!a.press(true, [0., 0.], true, &[LIST]));
        assert!(!a.press(false, [0., 0.], false, &[LIST]));
        assert!(!a.press(true, [0., 0.], false, &[Area { id: 1, scrolls_x: false, scrolls_y: false }]));
        assert!(!a.is_active());
    }

    #[test]
    fn it_ends_when_its_areas_are_gone() {
        let mut a = started(&[SHELF, LIST]);
        a.moved([40., 180.]);
        a.keep_only(|id| id == 1);
        assert!(a.is_active());
        assert_eq!(a.cursor(), Some(Cursor::Toward { x: 0, y: 1 }));
        assert_eq!(a.step(SECOND).unwrap().x, None);
        a.keep_only(|_| false);
        assert!(!a.is_active());

        let mut b = started(&[LIST]);
        assert!(b.stop());
        assert!(!b.is_active());
        assert!(!b.stop());
    }
}
