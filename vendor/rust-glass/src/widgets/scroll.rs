//! Scroll areas: vertical, horizontal, both, variable-height virtualized lists,
//! sticky headers, Chromium/CEF smooth wheel scrolling, Spotify overlay scroll
//! bars, metrics queries, and external autoscroll hooks.

use std::hash::Hash;
use std::ops::Range;

use crate::animation::{POINTS, Spring, Tuning};
use crate::color::Color;
use crate::context::{Context, Id, Order, Sense};
use crate::geometry::{Rect, Vec2, vec2};
use crate::input::Key;
use crate::material::Corner;
use crate::paint::Feather;
use crate::ui::Ui;
use crate::widgets::press::rubber_band;

/// How fast content pulled past an end returns, as the rate of its decay per second.
const RETURN: f32 = 47.0;
/// Overlay scrollbar thickness in logical pixels (`--os-size: 8px`, `docs/spec/global-shell.md`).
pub const SCROLLBAR_WIDTH: f32 = 8.0;
/// Minimum scrollbar thumb length in logical pixels (`--os-handle-min-size: 30px`).
pub const SCROLLBAR_MIN_THUMB: f32 = 30.0;
/// Delay in seconds before an idle overlay scrollbar begins fading out (`autoHideDelay: 800ms`).
const SCROLLBAR_HIDE_DELAY: f64 = 0.8;

/// How content follows a notch or a key, in every scroll area and in [`glide`]: half of the way takes 45 ms.
pub const FOLLOW: Tuning = Tuning::new(0.17, 1.0);

/// Wheel and programmatic smooth-scroll animation parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WheelFeel {
    /// Cubic-Bézier control points `(x1, y1, x2, y2)` for wheel smooth scrolling.
    pub wheel_curve: [f32; 4],
    /// Cubic-Bézier control points `(x1, y1, x2, y2)` for programmatic `scroll_to_smooth`.
    pub smooth_curve: [f32; 4],
    /// Whether discrete wheel scrolling rubber-bands past the scroll bounds.
    pub wheel_overscroll: bool,
    /// The wheel pulls the content on a spring instead of along `wheel_curve`: it moves at once and comes to rest softly.
    pub wheel_spring: bool,
}

impl WheelFeel {
    /// Chromium defaults from cc/animation/scroll_offset_animation_curve.cc
    /// and cc/base/features.cc. The client's CEF overrides are unconfirmed.
    pub const WINDOWS_CEF: Self = Self {
        wheel_curve: [0.42, 0.0, 0.58, 1.0],
        smooth_curve: [0.4, 0.0, 0.0, 1.0],
        wheel_overscroll: false,
        wheel_spring: false,
    };

    /// Half of the way of a notch takes 45 ms, against 100 ms with the curve of Chromium, which starts slowly.
    pub const SPRING: Self = Self { wheel_spring: true, ..Self::WINDOWS_CEF };

    /// Elastic spring feel matching macOS scroll areas.
    pub const ELASTIC: Self = Self { wheel_overscroll: true, ..Self::WINDOWS_CEF };

    /// Platform default feel.
    pub const fn platform_default() -> Self {
        if cfg!(target_os = "windows") { Self::SPRING } else { Self::ELASTIC }
    }
}

impl Default for WheelFeel {
    fn default() -> Self {
        Self::platform_default()
    }
}

// Native Windows message trace (docs/spec/images-and-motion.md). The
// fitted 197 ms curve starts 4–7 ms before DOM delivery. Preserve the
// Chromium inverse-distance ramp for longer retargeted segments.
fn wheel_duration(distance: f32) -> f32 {
    (0.197 - (distance - 120.0) / 3600.0).clamp(0.1, 0.197)
}

fn smooth_duration(distance: f32) -> f32 {
    (distance.sqrt() / 60.0).min(1.5)
}

/// Evaluates a CSS `cubic-bezier(x1, y1, x2, y2)` easing curve at normalized time `t` in `[0, 1]`.
pub fn cubic_bezier(curve: [f32; 4], t: f32) -> f32 {
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    let [x1, y1, x2, y2] = curve;
    let cx = 3.0 * x1;
    let bx = 3.0 * (x2 - x1) - cx;
    let ax = 1.0 - cx - bx;
    let cy = 3.0 * y1;
    let by = 3.0 * (y2 - y1) - cy;
    let ay = 1.0 - cy - by;

    let sample_x = |u: f32| ((ax * u + bx) * u + cx) * u;
    let sample_dx = |u: f32| (3.0 * ax * u + 2.0 * bx) * u + cx;
    let sample_y = |u: f32| ((ay * u + by) * u + cy) * u;

    // Newton-Raphson with bisection fallback.
    let mut u = t;
    for _ in 0..6 {
        let err = sample_x(u) - t;
        if err.abs() < 1e-6 {
            return sample_y(u);
        }
        let d = sample_dx(u);
        if d.abs() < 1e-6 {
            break;
        }
        u = (u - err / d).clamp(0.0, 1.0);
    }
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..12 {
        let mid = 0.5 * (lo + hi);
        if sample_x(mid) < t {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    sample_y(0.5 * (lo + hi))
}

/// Indexed row heights supporting O(log N) prefix sums, point updates, and visible-range
/// lookup for virtualized lists with arbitrary variable row heights (scales smoothly past
/// 100,000 rows).
#[derive(Clone, Debug)]
pub struct RowHeights {
    heights: Vec<f32>,
    /// 1-indexed Fenwick tree (Binary Indexed Tree) in `f64` to avoid float drift on long lists.
    bit: Vec<f64>,
    total: f64,
}

impl RowHeights {
    /// Builds an indexed height table from an iterator of row heights in logical points.
    pub fn new(heights: impl IntoIterator<Item = f32>) -> Self {
        let heights: Vec<f32> = heights.into_iter().map(|h| h.max(0.0)).collect();
        let n = heights.len();
        let mut bit = vec![0.0f64; n + 1];
        let mut total = 0.0f64;
        for (i, &h) in heights.iter().enumerate() {
            let v = f64::from(h);
            total += v;
            let idx = i + 1;
            bit[idx] += v;
            let parent = idx + (idx & idx.wrapping_neg());
            if parent <= n {
                bit[parent] += bit[idx];
            }
        }
        Self { heights, bit, total }
    }

    /// Builds a table of `count` rows, all initially `height` points tall.
    pub fn uniform(count: usize, height: f32) -> Self {
        Self::new(std::iter::repeat_n(height, count))
    }

    /// Number of rows.
    pub fn len(&self) -> usize {
        self.heights.len()
    }

    /// Whether there are zero rows.
    pub fn is_empty(&self) -> bool {
        self.heights.is_empty()
    }

    /// Height of row `index` in logical points.
    pub fn height(&self, index: usize) -> f32 {
        self.heights[index]
    }

    /// Updates the height of row `index` in O(log N) time.
    pub fn set(&mut self, index: usize, height: f32) {
        let height = height.max(0.0);
        let delta = f64::from(height) - f64::from(self.heights[index]);
        if delta == 0.0 {
            return;
        }
        self.heights[index] = height;
        self.total += delta;
        let n = self.heights.len();
        let mut idx = index + 1;
        while idx <= n {
            self.bit[idx] += delta;
            idx += idx & idx.wrapping_neg();
        }
    }

    /// Total height of all rows, excluding inter-row spacing.
    pub fn total(&self) -> f32 {
        self.total as f32
    }

    /// Total height including `gap` points between adjacent rows.
    pub fn total_with_gap(&self, gap: f32) -> f32 {
        if self.heights.is_empty() {
            return 0.0;
        }
        (self.total + (self.heights.len() - 1) as f64 * f64::from(gap.max(0.0))) as f32
    }

    fn prefix_f64(&self, count: usize) -> f64 {
        let mut idx = count.min(self.heights.len());
        let mut sum = 0.0f64;
        while idx > 0 {
            sum += self.bit[idx];
            idx &= idx - 1;
        }
        sum
    }

    /// Cumulative Y offset of the top edge of row `index` (excluding inter-row spacing).
    pub fn offset(&self, index: usize) -> f32 {
        self.prefix_f64(index) as f32
    }

    /// Cumulative Y offset of the top edge of row `index` with `gap` points between rows.
    pub fn offset_with_gap(&self, index: usize, gap: f32) -> f32 {
        let i = index.min(self.heights.len());
        (self.prefix_f64(i) + i as f64 * f64::from(gap.max(0.0))) as f32
    }

    /// Find the number of rows ending at or above y. At each Fenwick
    /// node include the gaps before its last row in the comparison.
    pub fn find_row(&self, y: f32, gap: f32) -> usize {
        let mut pos = 0;
        let mut sum = 0.;
        let mut step = self.len().next_power_of_two();
        while step > 0 {
            let next = pos + step;
            if next <= self.len() {
                let height = sum + self.bit[next];
                if height + (next - 1) as f64 * f64::from(gap.max(0.)) <= f64::from(y) {
                    pos = next;
                    sum = height;
                }
            }
            step >>= 1;
        }
        pos
    }

    /// Lay out a list within an existing scroll area, for example below a sticky header.
    /// Pass the visible bounds relative to the list origin. Cache this table between frames.
    pub fn show<R>(
        &self,
        ui: &mut Ui,
        top: f32,
        bottom: f32,
        f: impl FnOnce(&mut Ui, Range<usize>) -> R,
    ) -> R {
        let gap = ui.spacing;
        let range = self.visible_range(top, bottom, gap, 0);
        let height = self.total_with_gap(gap);
        let area = ui.allocate(vec2(ui.available_width(), height));
        let rows_id = ui.next_id();
        ui.in_rect(rows_id, area, |rows| {
            rows.space(self.offset_with_gap(range.start, gap));
            f(rows, range)
        })
    }

    /// Rows intersecting the half-open viewport, plus optional overscan.
    pub fn visible_range(&self, top: f32, bottom: f32, gap: f32, overscan: usize) -> Range<usize> {
        if bottom <= top || bottom <= 0. || top >= self.total_with_gap(gap) {
            return 0..0;
        }
        let first = self.find_row(top, gap);
        let mut end = self.find_row(bottom, gap);
        if end < self.len() && self.offset_with_gap(end, gap) < bottom {
            end += 1;
        }
        first.saturating_sub(overscan)..end.saturating_add(overscan).min(self.len())
    }
}

/// Snapshot of a scroll area's dimensions and current scroll state.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScrollMetrics {
    /// Current rendered scroll offset in logical points.
    pub position: Vec2,
    /// Target scroll offset (including any in-flight smooth animation).
    pub target: Vec2,
    /// Measured content size in logical points (including insets).
    pub content: Vec2,
    /// Visible viewport size in logical points.
    pub viewport: Vec2,
    /// Maximum scroll offset `(content - viewport).max(0)`.
    pub max: Vec2,
}

impl ScrollMetrics {
    /// Whether vertical scrolling is possible (content taller than viewport).
    pub fn can_scroll_y(&self) -> bool {
        self.max.y > 0.5
    }

    /// Whether horizontal scrolling is possible (content wider than viewport).
    pub fn can_scroll_x(&self) -> bool {
        self.max.x > 0.5
    }

    /// Whether the vertical scroll position is at the top (within 0.5 pt).
    pub fn at_start_y(&self) -> bool {
        self.position.y <= 0.5
    }

    /// Whether the vertical scroll position is at the bottom end (within 0.5 pt).
    pub fn at_end_y(&self) -> bool {
        self.position.y >= self.max.y - 0.5
    }

    /// Remaining scrollable distance to the bottom end in logical points.
    pub fn remaining_y(&self) -> f32 {
        (self.max.y - self.position.y).max(0.0)
    }
}

/// Context pushed onto `Context::scroll_stack` while a `ScrollArea`'s content runs,
/// enabling [`sticky`] and [`sticky_until`] children.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ActiveScroll {
    pub id: Id,
    pub view: Rect,
    pub clip: Rect,
    pub scroll_y: f32,
    pub inset_top: f32,
    pub order: Order,
    pub sticky_layer: Option<usize>,
    pub axes: [bool; 2],
}

/// Scrolling with native Chromium/CEF smooth wheel steps, optional elastic ends,
/// sticky headers, variable-height virtualized lists, and Spotify 8 px overlay scroll bars.
pub struct ScrollArea {
    height: Option<f32>,
    width: Option<f32>,
    x: bool,
    y: bool,
    content_width: Option<f32>,
    fade: Feather,
    inset_top: f32,
    inset_bottom: f32,
    bar_inset: f32,
    bars: bool,
    follow: Option<(f32, bool)>,
    speed: f32,
    feel: WheelFeel,
    overscroll_override: Option<bool>,
    id: &'static str,
}

#[derive(Clone, Copy, Default)]
struct CurveAnim {
    active: bool,
    start: f32,
    target: f32,
    since: f64,
    duration: f32,
    curve: [f32; 4],
}

impl CurveAnim {
    fn start(&mut self, now: f64, from: f32, to: f32, duration: f32, curve: [f32; 4]) {
        *self = Self { active: true, start: from, target: to, since: now, duration, curve };
    }

    // Continue a stream of wheel events without restarting at zero velocity
    // every frame. A reversal briefly coasts before moving back.
    fn wheel(&mut self, now: f64, from: f32, to: f32, duration: f32, mut curve: [f32; 4]) {
        let mut current = from;
        let since = if self.active { now } else { now - 0.0055 };
        let mut duration = duration;
        if self.active && self.duration > 0. {
            let t = ((now - self.since) as f32 / self.duration).clamp(0., 1.);
            let progress = cubic_bezier(self.curve, t);
            let distance = self.target - self.start;
            current = self.start + distance * progress;
            if (to - current).abs() > 0.01 {
                let slope = (progress - cubic_bezier(self.curve, t - 0.001)) * 1000.;
                let speed = slope * distance / self.duration;
                let travel = to - current;
                if speed * travel > 0. {
                    duration = duration.min(2.5 * travel / speed);
                }
                curve[1] = curve[0] * (speed * duration / travel).clamp(-1000., 1000.);
            }
        }
        self.start(since, current, to, duration, curve);
    }

    fn cancel(&mut self) {
        self.active = false;
    }

    fn step(&mut self, now: f64) -> Option<(f32, bool)> {
        if !self.active {
            return None;
        }
        let elapsed = (now - self.since) as f32;
        if elapsed >= self.duration || self.start == self.target {
            self.active = false;
            return Some((self.target, false));
        }
        let p = cubic_bezier(self.curve, elapsed / self.duration);
        Some((self.start + (self.target - self.start) * p, true))
    }
}

#[derive(Clone, Copy, Default)]
struct Axis {
    offset: Spring,
    target: f32,
    content: f32,
    view: f32,
    grab: f32,
    anim: CurveAnim,
}

#[derive(Clone, Copy, Default)]
struct State {
    axes: [Axis; 2],
    bar: f32,
    inside: bool,
    last_move: f64,

    view_height: f32,
    /// The offset was set for a layout that is yet to be measured.
    restored: bool,
    /// External delta queued via `add_scroll_offset` / `add_scroll_offset_by_id` (autoscroll).
    external_delta: [f32; 2],
    /// Programmatic smooth target queued via `scroll_to_smooth`.
    smooth_request: [Option<f32>; 2],
}

impl Default for ScrollArea {
    fn default() -> Self {
        Self::new()
    }
}

impl ScrollArea {
    /// Vertical scrolling.
    pub fn new() -> Self {
        Self {
            height: None,
            width: None,
            x: false,
            y: true,
            content_width: None,
            fade: Feather::default(),
            inset_top: 0.0,
            inset_bottom: 0.0,
            bar_inset: 0.0,
            bars: true,
            follow: None,
            speed: 1.0,
            feel: WheelFeel::platform_default(),
            overscroll_override: None,
            id: "scroll",
        }
    }
    /// Horizontal scrolling. Children are placed side by side and centered on the height.
    pub fn horizontal() -> Self {
        Self { x: true, y: false, ..Self::new() }
    }
    /// Scrolling on both axes, for content larger than the view both ways.
    pub fn both() -> Self {
        Self { x: true, ..Self::new() }
    }
    /// Names the area. Needed when one `Ui` holds more than one scroll area.
    pub fn id(mut self, id: &'static str) -> Self {
        self.id = id;
        self
    }
    /// Sets the height. The default is the height left in the layout.
    pub fn height(mut self, height: f32) -> Self {
        self.height = Some(height);
        self
    }
    /// Follow the bottom of a premeasured vertical log while the reader is already there.
    pub fn follow_bottom(mut self, content_height: f32, jump: bool) -> Self {
        self.follow = Some((content_height, jump));
        self
    }
    /// Sets the width. The default is the width left in the layout.
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }
    /// Width of the column the content is laid out in.
    pub fn content_width(mut self, w: f32) -> Self {
        self.content_width = Some(w);
        self
    }
    /// Distance of the scroll bars from the edges of the area, in points.
    pub fn bar_inset(mut self, inset: f32) -> Self {
        self.bar_inset = inset;
        self
    }
    /// How many times as fast as usual it goes to where it was scrolled.
    pub fn speed(mut self, speed: f32) -> Self {
        self.speed = speed;
        self
    }
    /// Sets the wheel and programmatic smooth-scroll feel (defaults to [`WheelFeel::WINDOWS_CEF`] on Windows).
    pub fn feel(mut self, feel: WheelFeel) -> Self {
        self.feel = feel;
        self
    }
    /// Enables or disables elastic rubber-band overscroll past the ends for wheel input.
    pub fn overscroll(mut self, on: bool) -> Self {
        self.overscroll_override = Some(on);
        self
    }
    /// Whether the area has scroll bars at all.
    pub fn bars(mut self, on: bool) -> Self {
        self.bars = on;
        self
    }
    /// Dissolve content over this distance at the top and bottom.
    pub fn fade(mut self, top: f32, bottom: f32) -> Self {
        self.fade.top = top;
        self.fade.bottom = bottom;
        self
    }
    /// Dissolve content over this distance at the left and right.
    pub fn fade_sides(mut self, left: f32, right: f32) -> Self {
        self.fade.left = left;
        self.fade.right = right;
        self
    }
    /// Space kept free for floating bars. Content scrolls below them.
    pub fn insets(mut self, top: f32, bottom: f32) -> Self {
        self.inset_top = top;
        self.inset_bottom = bottom;
        self
    }

    /// Shows the area with the content drawn by `f`.
    pub fn show<R>(self, ui: &mut Ui, f: impl FnOnce(&mut Ui) -> R) -> R {
        self.show_inner(ui, |ui, _| f(ui))
    }

    /// A vertical list of `count` rows, each `row_height` tall, of which only
    /// the visible ones are laid out.
    pub fn show_rows<R>(
        self,
        ui: &mut Ui,
        row_height: f32,
        count: usize,
        f: impl FnOnce(&mut Ui, Range<usize>) -> R,
    ) -> R {
        let inset = self.inset_top;
        self.show_inner(ui, |ui, visible| {
            let stride = row_height + ui.spacing;
            let top = (visible.min.y - inset).max(0.0);
            // One more on each side, so that Tab finds the row it scrolls to.
            let first = ((top / stride).floor() as usize).saturating_sub(1).min(count);
            let n = (visible.height() / stride).ceil() as usize + 3;
            let last = (first + n).min(count);
            ui.space(first as f32 * stride);
            let out = f(ui, first..last);
            let total = (count as f32 * stride - ui.spacing).max(0.0);
            ui.reserve(vec2(0.0, total));
            out
        })
    }

    /// A vertical list of rows with arbitrary per-row heights stored in `heights`.
    /// Only the rows visible in the viewport
    /// are laid out; finding the visible range takes O(log N) time even for 100,000+ rows.
    pub fn show_variable_rows<R>(
        self,
        ui: &mut Ui,
        heights: &RowHeights,
        f: impl FnOnce(&mut Ui, Range<usize>) -> R,
    ) -> R {
        let inset = self.inset_top;
        self.show_inner(ui, |ui, visible| {
            let top = visible.min.y - inset;
            heights.show(ui, top, top + visible.height(), f)
        })
    }

    /// `f` gets the visible part of the content, relative to its top left.
    fn show_inner<R>(self, ui: &mut Ui, f: impl FnOnce(&mut Ui, Rect) -> R) -> R {
        let id = ui.make_id(self.id);
        let h = self.height.unwrap_or_else(|| ui.available_height());
        let w = self.width.unwrap_or_else(|| ui.available_width());
        let view = ui.allocate(vec2(w, h));
        let mut s: State = ui.ctx.get(id);
        let dt = ui.ctx.dt;
        let on = [self.x, self.y];
        let size = [w, h];
        for a in 0..2 {
            s.axes[a].view = size[a];
        }
        if let Some((height, jump)) = self.follow {
            let axis = &mut s.axes[1];
            let old_end = (axis.content - s.view_height).max(0.0);
            let end = (height - h).max(0.0);
            if jump || s.view_height == 0.0 || (end != old_end && axis.target >= old_end - 1.0) {
                axis.offset.set(end);
                axis.target = end;
                axis.anim.cancel();
            }
            axis.content = height;
            s.view_height = h;
        }
        let restored = std::mem::take(&mut s.restored);
        let ext = std::mem::take(&mut s.external_delta);
        let smooth_req = std::mem::take(&mut s.smooth_request);
        let max = [0, 1].map(|a| {
            let max = (s.axes[a].content - size[a]).max(0.0);
            if restored { max.max(s.axes[a].target) } else { max }
        });
        let registration = ui.ctx.hit_count();
        // The built-in area applies pan deltas directly, bypassing the wheel spring.
        let wheel = if ui.enabled {
            ui.ctx.register_scroll(id, view.intersect(ui.clip), ui.layer, self.x, self.y)
        } else {
            Vec2::ZERO
        };
        let wheel = [wheel.x, wheel.y];
        let precise = ui.ctx.input.scroll_precise;
        let allow_wheel_overscroll = self.overscroll_override.unwrap_or(self.feel.wheel_overscroll);
        let reduce_motion = ui.ctx.theme.reduce_motion;
        let limit = if reduce_motion { 0.5 } else { 46.0 };
        let mut shown = [0.0; 2];

        for a in 0..2 {
            let ax = &mut s.axes[a];
            if !on[a] {
                *ax = Axis::default();
                continue;
            }

            // A press holds what it is about to hit.
            if ui.ctx.input.pressed && ui.ctx.scroll_target[a] == Some(id) && ax.target != ax.offset.value {
                ax.anim.cancel();
                ax.target = ax.offset.value.clamp(0.0, max[a]);
                ax.offset.set(ax.target);
            }

            if ax.anim.active && (ax.target > max[a] || reduce_motion) {
                ax.anim.cancel();
                ax.target = ax.target.min(max[a]);
                ax.offset.set(ax.target);
            }

            // External autoscroll delta applies 1:1 immediately without animation lag.
            if ext[a] != 0.0 {
                ax.anim.cancel();
                let next = (ax.offset.value + ext[a]).clamp(0.0, max[a]);
                ax.target = next;
                ax.offset.set(next);
                s.last_move = ui.ctx.time;
            }

            // Programmatic smooth scroll (`scroll_to_smooth`).
            if let Some(req_target) = smooth_req[a].filter(|v| v.clamp(0.0, max[a]) != ax.target) {
                let clamped = req_target.clamp(0.0, max[a]);
                ax.target = clamped;
                if reduce_motion {
                    ax.anim.cancel();
                    ax.offset.set(clamped);
                } else {
                    let dist = (clamped - ax.offset.value).abs();
                    let dur = smooth_duration(dist) / self.speed.max(0.05);
                    ax.anim.start(ui.ctx.time, ax.offset.value, clamped, dur, self.feel.smooth_curve);
                    ui.ctx.request_repaint();
                }
                s.last_move = ui.ctx.time;
            }

            if let Some((target, delta)) = ui.ctx.pan[a]
                && target == id && delta.is_finite() && ui.enabled && !ui.ctx.is_hidden()
            {
                // Direct panning owns the offset, including after a wheel notch.
                ax.anim.cancel();
                let before = ax.offset.value;
                ax.target = (before + delta).clamp(0.0, max[a]);
                ax.offset.set(ax.target);
                if before != ax.target {
                    s.last_move = ui.ctx.time;
                    if ax.target > 0.0 && ax.target < max[a] {
                        ui.ctx.request_repaint();
                    }
                }
            }
            if wheel[a] != 0.0 {
                if precise {
                    ax.anim.cancel();
                    let cur = ax.offset.value;
                    let step = -wheel[a];
                    let next = cur + step;
                    let edge = next.clamp(0.0, max[a]);
                    if next == edge {
                        ax.target = next;
                    } else {
                        let prev_over = cur - cur.clamp(0.0, max[a]);
                        if prev_over != 0.0 && prev_over.signum() != step.signum() {
                            ax.target = next;
                        } else {
                            let past = if prev_over != 0.0 { step } else { next - edge };
                            let resist = (1.0 - (prev_over.abs() / limit).min(1.0)).powi(2);
                            let over = (prev_over + past * resist * 0.5).clamp(-limit, limit);
                            ax.target = edge + over;
                        }
                    }
                } else if allow_wheel_overscroll {
                    ax.anim.cancel();
                    ax.target -= wheel[a];
                } else {
                    // Chromium / CEF Windows wheel: clamp target to [0, max], retarget impulse curve.
                    let next = (ax.target - wheel[a]).clamp(0.0, max[a]);
                    ax.target = next;
                    if reduce_motion {
                        ax.anim.cancel();
                        ax.offset.set(next);
                    } else if self.feel.wheel_spring {
                        ax.anim.cancel();
                    } else {
                        let dist = (next - ax.offset.value).abs();
                        let dur = wheel_duration(dist) / self.speed.max(0.05);
                        ax.anim.wheel(ui.ctx.time, ax.offset.value, next, dur, self.feel.wheel_curve);
                    }
                }
                s.last_move = ui.ctx.time;
                ui.ctx.add_scroll_energy(wheel[a] * 0.004);
            }

            // Elastic rebound when content was pulled past an end.
            let end = ax.target.clamp(0.0, max[a]);
            let over = ax.target - end;
            if over != 0.0 {
                let over = if wheel[a] != 0.0 {
                    if precise { over } else { rubber_band(over, limit) }
                } else {
                    over * (-dt * RETURN * self.speed).exp()
                };
                ax.target = end + if over.abs() < 0.4 { 0.0 } else { over };
                ui.ctx.request_repaint();
            }

            if precise && wheel[a] != 0.0 {
                ax.offset.set(ax.target);
            } else if let Some((val, moving)) = ax.anim.step(ui.ctx.time) {
                ax.offset.set(val.clamp(0., max[a]));
                s.last_move = ui.ctx.time;
                if moving {
                    ui.ctx.request_repaint();
                }
            } else if ax.offset.step_within(ax.target, FOLLOW.paced(self.speed), dt, POINTS) {
                s.last_move = ui.ctx.time;
                ui.ctx.request_repaint();
            }
            shown[a] = (ax.offset.value * ui.ctx.pixels_per_point).round() / ui.ctx.pixels_per_point;
        }
        let off = [s.axes[0].offset.value, s.axes[1].offset.value];

        let (old_clip, old_mask) = (ui.clip, ui.mask);
        // Room for shadows and for glass that swells under a press, on the sides that do not scroll.
        let room = vec2(if self.x { 0.0 } else { 30.0 }, if self.y { 0.0 } else { 30.0 });
        let sides = view.expand2(room);
        ui.clip = ui.clip.intersect(sides);
        let edge = |o: f32, m: f32| (o / 24.0).clamp(0.0, 1.0) * (m > 0.5) as u32 as f32;
        let feather = Feather {
            left: self.fade.left * edge(off[0], max[0]),
            right: self.fade.right * edge(max[0] - off[0], max[0]),
            top: self.fade.top * edge(off[1], max[1]),
            bottom: self.fade.bottom * edge(max[1] - off[1], max[1]),
        };
        if self.fade.left + self.fade.right + self.fade.top + self.fade.bottom > 0.0 {
            ui.mask = ui.painter().add_mask(sides, 0.0, false, feather);
        }

        let column = match self.content_width {
            Some(cw) if !self.x => cw.min(view.width()),
            _ => view.width(),
        };
        let ppp = ui.ctx.pixels_per_point;
        let indent = (((view.width() - column) * 0.5).max(0.0) * ppp + 0.01).round() / ppp;
        let min = vec2(view.min.x - shown[0] + indent, view.min.y - shown[1] + self.inset_top);
        let visible = Rect::from_min_size(vec2(shown[0], shown[1]), view.size());
        let revealing = ui.ctx.reveal.is_some() && ui.ctx.reveal_rect.is_none();

        let order = ui.ctx.layer_order(ui.layer);
        ui.ctx.scroll_stack.push(ActiveScroll {
            id,
            view,
            clip: old_clip.intersect(view),
            scroll_y: shown[1],
            inset_top: self.inset_top,
            order,
            sticky_layer: None,
            axes: on,
        });

        let (out, used) = if self.x && !self.y {
            let body = Rect { min, max: vec2(min.x + 1.0e5, view.max.y - self.inset_bottom) };
            ui.row_sized(id, body, |ui| f(ui, visible))
        } else {
            let width = if self.x { self.content_width.unwrap_or(1.0e5) } else { column };
            let body = Rect { min, max: vec2(min.x + width, min.y + 1.0e5) };
            ui.in_rect_sized(id, body, |ui| f(ui, visible))
        };

        let active_scroll = ui.ctx.scroll_stack.pop();
        let sticky_layer = active_scroll.and_then(|a| a.sticky_layer);
        let has_sticky = sticky_layer.is_some();

        ui.clip = old_clip;
        ui.mask = old_mask;

        // Scroll a newly focused widget into view.
        if revealing && let Some(target) = ui.ctx.reveal_rect {
            const MARGIN: f32 = 12.0;
            let shown_box = [
                (view.min.x + MARGIN, view.max.x - MARGIN),
                (view.min.y + self.inset_top + MARGIN, view.max.y - self.inset_bottom - MARGIN),
            ];
            let wanted = [(target.min.x, target.max.x), (target.min.y, target.max.y)];
            for a in 0..2 {
                let ((start, end), (low, high)) = (shown_box[a], wanted[a]);
                let shift = if low < start {
                    low - start
                } else if high > end {
                    (high - end).min(low - start)
                } else {
                    0.0
                };
                if on[a] && shift != 0.0 {
                    s.axes[a].anim.cancel();
                    s.axes[a].target = (s.axes[a].target + shift).clamp(0.0, max[a]);
                    s.last_move = ui.ctx.time;
                    ui.ctx.request_repaint();
                }
            }
        }
        // Page keys that nothing inside wanted.
        let height = h - self.inset_top - self.inset_bottom;
        if on[1] && max[1] > 0.0 && ui.enabled && page_keys(ui.ctx, id, height, &mut s.axes[1].target, max[1]) {
            s.axes[1].anim.cancel();
            if reduce_motion {
                s.axes[1].offset.set(s.axes[1].target);
            }
            s.last_move = ui.ctx.time;
        }
        let content = [used.x, used.y + self.inset_top + self.inset_bottom];
        for a in 0..2 {
            if on[a] && (content[a] - s.axes[a].content).abs() > 0.5 {
                s.axes[a].content = content[a];
                ui.ctx.request_repaint();
            }
        }

        ui.ctx.measured_scroll(registration, id, content[0] > w, content[1] > h);

        // Overlay scroll bars (8 px Spotify look from docs/spec/global-shell.md & tokens.md).
        let bars_shown = ui.ctx.theme.scroll_bars && (self.y || self.x) && self.bars;
        let inside = bars_shown
            && !ui.ctx.theme.quiet_scroll_bars
            && ui.ctx.pointer_reaches(sticky_layer.unwrap_or(ui.layer))
            && ui.ctx.input.pointer.is_some_and(|p| view.contains(p) && ui.clip.contains(p));
        if s.inside && !inside {
            s.last_move = ui.ctx.time;
        }
        s.inside = inside;
        let recent = s.last_move > 0. && ui.ctx.time - s.last_move < SCROLLBAR_HIDE_DELAY;
        let mut engaged = false;
        let mut bars = Vec::new();
        let bar_layer = if has_sticky { ui.ctx.layer(id.with("bars"), order) } else { ui.layer };

        for a in 0..2 {
            if !bars_shown || !on[a] || max[a] <= 1.0 {
                continue;
            }
            let (t0, t1) = if a == 1 {
                (view.min.y + self.inset_top.max(4.0), view.max.y - self.inset_bottom.max(4.0))
            } else {
                (view.min.x + 4.0, view.max.x - if on[1] && max[1] > 1.0 { 14.0 } else { 4.0 })
            };
            let ax = &mut s.axes[a];
            let track = t1 - t0;
            if track < 8.0 {
                continue;
            }
            let len = (size[a] / ax.content * track).clamp(SCROLLBAR_MIN_THUMB.min(track), track);
            let over = (off[a] - off[a].clamp(0.0, max[a])).abs();
            let len = (len - over * 0.6).max(12.0).min(track);
            let start = t0 + (track - len) * (off[a] / max[a]).clamp(0.0, 1.0);
            let reach = SCROLLBAR_WIDTH + self.bar_inset;
            let edge = view.max - Vec2::splat(self.bar_inset);
            let hit = if a == 1 {
                Rect { min: vec2(view.max.x - reach, start), max: vec2(edge.x, start + len) }
            } else {
                Rect { min: vec2(start, view.max.y - reach), max: vec2(start + len, edge.y) }
            };
            let track_hit = if a == 1 {
                Rect { min: vec2(view.max.x - reach, t0), max: vec2(edge.x, t1) }
            } else {
                Rect { min: vec2(t0, view.max.y - reach), max: vec2(t1, edge.y) }
            };

            // Later hits win, so register the thumb after the track.
            if ui.enabled && has_sticky {
                ui.ctx.scroll_area_axes(id, track_hit.intersect(old_clip), bar_layer, self.x, self.y);
            }
            let sense = |kind| if ui.enabled { kind } else { Sense::Hover };
            let track_r =
                ui.ctx.interact(id.with(("track", a)), track_hit, old_clip, bar_layer, sense(Sense::Press));
            let r = ui.ctx.interact(id.with(("bar", a)), hit, old_clip, bar_layer, sense(Sense::Drag));
            let p0 = if a == 1 { ui.ctx.input.press_origin.y } else { ui.ctx.input.press_origin.x };
            if r.pressed {
                ax.anim.cancel();
                ax.target = ax.offset.value;
                ax.grab = p0 - start;
            }
            if ui.enabled
                && r.held
                && !r.pressed
                && r.delta != Vec2::ZERO
                && let Some(p) = r.pointer
            {
                let p = if a == 1 { p.y } else { p.x };
                ax.anim.cancel();
                ax.target = ((p - ax.grab - t0) / (track - len).max(1.0)).clamp(0.0, 1.0) * max[a];
                ax.offset.set(ax.target);
                ui.ctx.request_repaint();
                s.last_move = ui.ctx.time;
            }

            // Click on track outside the thumb (`clickScroll: true`).

            if ui.enabled
                && track_r.pressed
                && !r.pressed
                && let Some(p) = track_r.pointer
            {
                let p = if a == 1 { p.y } else { p.x };
                let page = if p < start { -size[a] } else { size[a] };
                let target = (off[a] + page).clamp(0.0, max[a]);
                ax.target = target;
                if reduce_motion {
                    ax.anim.cancel();
                    ax.offset.set(target);
                } else {
                    let dist = (target - ax.offset.value).abs();
                    let dur = smooth_duration(dist);
                    ax.anim.start(ui.ctx.time, ax.offset.value, target, dur, self.feel.smooth_curve);
                }
                s.last_move = ui.ctx.time;
                ui.ctx.request_repaint();
            }

            engaged |= r.hovered || r.held || track_r.hovered;
            bars.push((a, r.id, r.hovered, r.held, start, len));
        }

        // Stay visible under a stationary mouse. Sleep through the hide delay.
        let visible = !bars.is_empty() && (inside || recent || engaged);
        let goal = if visible { 1.0 } else { 0.0 };
        if reduce_motion || bars.is_empty() {
            s.bar = goal;
        } else {
            s.bar += (goal - s.bar).clamp(-dt / 0.2, dt / 0.2);
        }
        if s.bar != goal {
            ui.ctx.request_repaint();
        } else if visible && recent && !inside && !engaged {
            let left = SCROLLBAR_HIDE_DELAY - (ui.ctx.time - s.last_move);
            ui.ctx.request_repaint_after(std::time::Duration::from_secs_f64(left.max(0.001)));
        }

        let dark = ui.surface.darkness();
        // Spotify dark tokens: rest #ffffff4d, hover #ffffff80, active/drag #ffffffb3.
        let rest_dark = Color::rgba(1.0, 1.0, 1.0, 0x4d as f32 / 255.0);
        let hover_dark = Color::rgba(1.0, 1.0, 1.0, 0x80 as f32 / 255.0);
        let active_dark = Color::rgba(1.0, 1.0, 1.0, 0xb3 as f32 / 255.0);
        let rest_c = Color::black(0.30).lerp(rest_dark, dark);
        let hover_c = Color::black(0.50).lerp(hover_dark, dark);
        let active_c = Color::black(0.70).lerp(active_dark, dark);
        let alpha = s.bar * ui.opacity;

        for (a, bar_id, hovered, held, start, len) in bars {
            let glow = ui.ctx.animate_bool(bar_id.with("glow"), hovered || held, Tuning::SNAP);
            let color = if held { active_c } else { rest_c.lerp(hover_c, glow) }.fade(alpha);
            let i = self.bar_inset;
            let r = if a == 1 {
                Rect {
                    min: vec2(view.max.x - i - SCROLLBAR_WIDTH, start),
                    max: vec2(view.max.x - i, start + len),
                }
            } else {
                Rect {
                    min: vec2(start, view.max.y - i - SCROLLBAR_WIDTH),
                    max: vec2(start + len, view.max.y - i),
                }
            };
            let mut p = ui.ctx.painter(bar_layer, old_clip);
            p.mask = old_mask;
            p.fill(r, Corner::Capsule, color);
        }
        ui.ctx.set(id, s);
        out
    }
}

/// Lays out a sticky block of `height` points inside the enclosing [`ScrollArea`].
///
/// The block occupies `height` in normal flow and pins to `pin_top` points below the
/// top edge of the scroll viewport once scrolled past, painting above scrolled content.
/// The closure receives `stuck: bool` so it can switch background or border styling when pinned.
pub fn sticky<R>(
    ui: &mut Ui,
    id: impl Hash,
    height: f32,
    pin_top: f32,
    f: impl FnOnce(&mut Ui, bool) -> R,
) -> R {
    sticky_inner(ui, id, height, pin_top, None, f)
}

/// Like [`sticky`], but stops sticking once the scrolled content reaches `max_content_y`
/// (measured from the top of the scroll content), pushing the sticky header out cleanly
/// when its section ends.
pub fn sticky_until<R>(
    ui: &mut Ui,
    id: impl Hash,
    height: f32,
    pin_top: f32,
    max_content_y: f32,
    f: impl FnOnce(&mut Ui, bool) -> R,
) -> R {
    sticky_inner(ui, id, height, pin_top, Some(max_content_y), f)
}

fn sticky_inner<R>(
    ui: &mut Ui,
    id: impl Hash,
    height: f32,
    pin_top: f32,
    max_content_y: Option<f32>,
    f: impl FnOnce(&mut Ui, bool) -> R,
) -> R {
    let flow = ui.allocate(vec2(ui.available_width(), height));
    let Some(&active) = ui.ctx.scroll_stack.last() else {
        return ui.in_rect(id, flow, |ui| f(ui, false));
    };

    let pin_y = active.view.min.y + pin_top;
    let mut y = flow.min.y.max(pin_y);
    if let Some(limit_y) = max_content_y {
        let max_screen_y = active.view.min.y + active.inset_top - active.scroll_y + limit_y - height;
        y = y.min(max_screen_y);
    }
    let stuck = y > flow.min.y + 0.5;
    let sticky_rect = Rect::from_min_size(vec2(flow.min.x, y), vec2(flow.width(), height));
    let sticky_layer = ui.ctx.layer(active.id.with("sticky"), active.order);
    ui.ctx.scroll_stack.last_mut().unwrap().sticky_layer = Some(sticky_layer);
    let sticky_id = ui.make_id(id);
    ui.in_rect(sticky_id, sticky_rect, |sub| {
        sub.layer = sticky_layer;
        sub.clip = sub.clip.intersect(active.clip).intersect(sticky_rect);
        // Block clicks on covered rows, but let the parent scroll here.
        sub.interact(sticky_id, sticky_rect, Sense::Hover);
        sub.scroll_wheel(active.id, sticky_rect, active.axes[0], active.axes[1]);
        f(sub, stuck)
    })
}

/// Target scroll position of the area `id` inside `ui`, for saving and restoring.
pub fn scroll_offset(ui: &mut Ui, id: &'static str) -> Vec2 {
    let id: Id = ui.make_id(id);
    let s: State = ui.ctx.get(id);
    vec2(s.axes[0].target, s.axes[1].target)
}

/// Current on-screen scroll offset of the area `id` inside `ui`.
pub fn scroll_position(ui: &mut Ui, id: &'static str) -> Vec2 {
    let id: Id = ui.make_id(id);
    let s: State = ui.ctx.get(id);
    vec2(s.axes[0].offset.value, s.axes[1].offset.value)
}

/// Full scroll metrics (position, target, content size, viewport, and scroll end) of `id` inside `ui`.
pub fn scroll_metrics(ui: &mut Ui, id: &'static str) -> ScrollMetrics {
    let id = ui.make_id(id);
    scroll_metrics_by_id(ui.ctx, id)
}

/// Full scroll metrics for a scroll area identified by its full [`Id`].
pub fn scroll_metrics_by_id(ctx: &mut Context, id: Id) -> ScrollMetrics {
    let s: State = ctx.get(id);
    let content = vec2(s.axes[0].content, s.axes[1].content);
    let viewport = vec2(s.axes[0].view, s.axes[1].view);
    let max = vec2((content.x - viewport.x).max(0.0), (content.y - viewport.y).max(0.0));
    ScrollMetrics {
        position: vec2(s.axes[0].offset.value, s.axes[1].offset.value),
        target: vec2(s.axes[0].target, s.axes[1].target),
        content,
        viewport,
        max,
    }
}

/// Measured content size `(width, height)` of the scroll area `id` inside `ui`.
pub fn scroll_content_size(ui: &mut Ui, id: &'static str) -> Vec2 {
    scroll_metrics(ui, id).content
}

/// Maximum scroll offset `(max_x, max_y)` (the scroll end) of the scroll area `id` inside `ui`.
pub fn scroll_end(ui: &mut Ui, id: &'static str) -> Vec2 {
    scroll_metrics(ui, id).max
}

/// Jump the area `id` inside `ui` to `offset`. Call before the area is shown.
pub fn set_scroll_offset(ui: &mut Ui, id: &'static str, offset: Vec2) {
    let id: Id = ui.make_id(id);
    let mut s: State = ui.ctx.get(id);
    s.smooth_request = [None; 2];
    s.external_delta = [0.; 2];
    for (a, v) in [offset.x, offset.y].into_iter().enumerate() {
        s.axes[a].anim.cancel();
        s.axes[a].target = v.max(0.0);
        s.axes[a].offset.set(v.max(0.0));
    }
    ui.ctx.set(id, s);
}

/// Jump the area `id` inside `ui` to `offset`, which may lie past the end of
/// the content as it was last laid out.
pub fn restore_scroll_offset(ui: &mut Ui, id: &'static str, offset: Vec2) {
    set_scroll_offset(ui, id, offset);
    let id = ui.make_id(id);
    let mut s: State = ui.ctx.get(id);
    s.restored = true;
    ui.ctx.set(id, s);
}

/// Move to an offset using the smooth scroll animation (Chromium curve & duration,
/// or instant when `reduce_motion` is enabled).
pub fn scroll_to(ui: &mut Ui, id: &'static str, offset: Vec2) {
    scroll_to_smooth(ui, id, offset);
}

/// Programmatic smooth scroll using Chromium's ease curve and delta-based duration
/// (instant when `reduce_motion` is enabled).
pub fn scroll_to_smooth(ui: &mut Ui, id: &'static str, offset: Vec2) {
    if ui.ctx.theme.reduce_motion {
        return set_scroll_offset(ui, id, offset);
    }
    let id = ui.make_id(id);
    let mut s: State = ui.ctx.get(id);
    s.smooth_request = [Some(offset.x.max(0.0)), Some(offset.y.max(0.0))];
    ui.ctx.set(id, s);
    ui.ctx.request_repaint();
}

/// Lets the area `id` inside `ui` follow to `offset` on the spring of the wheel. For keys, which may repeat before the
/// content has arrived.
pub fn pull_to(ui: &mut Ui, id: &'static str, offset: Vec2) {
    let id = ui.make_id(id);
    let mut s: State = ui.ctx.get(id);
    for (axis, to) in s.axes.iter_mut().zip([offset.x, offset.y]) {
        axis.anim.cancel();
        axis.target = to.clamp(0.0, (axis.content - axis.view).max(0.0));
        if ui.ctx.theme.reduce_motion {
            axis.offset.set(axis.target);
        }
    }
    s.smooth_request = [None; 2];
    ui.ctx.set(id, s);
    ui.ctx.request_repaint();
}

#[derive(Clone, Copy, Default)]
struct Glide {
    offset: Spring,
    target: f32,
    /// What the list was given last. Another value means that somebody else moved it.
    given: f32,
}

/// The motion of a [`ScrollArea`] for a list that draws itself and keeps its own `offset`. Notches pull it on the spring
/// of all areas, touchpads and panning move it directly, and an offset set from outside, as by a dragged thumb, is taken
/// as it is. `x` and `y` say which directions of the wheel count. Returns whether the wheel or a pan moved it.
pub fn glide(ui: &mut Ui, id: Id, view: Rect, [x, y]: [bool; 2], offset: &mut f32, max: f32) -> bool {
    let pan = ui.ctx.pan;
    let all = ui.scroll_wheel(id, view, x && max > 0.0, y && max > 0.0);
    let delta = -(all.x + all.y);
    let mut g: Glide = ui.ctx.get(id.with("glide"));
    if *offset != g.given {
        g.target = offset.clamp(0.0, max);
        g.offset.set(g.target);
    }
    let panned = pan.iter().flatten().any(|p| p.0 == id);
    let under = [x, y] == [true, false] && ui.ctx.scroll_target[0] == Some(id)
        || y && ui.ctx.scroll_target[1] == Some(id);
    // A press holds what it is about to hit.
    if ui.ctx.input.pressed && under {
        g.target = g.offset.value;
        g.offset.set(g.target);
    }
    if y && max > 0.0 && ui.enabled {
        page_keys(ui.ctx, id, view.height(), &mut g.target, max);
    }
    if delta != 0.0 {
        let direct = panned || ui.ctx.input.scroll_precise;
        g.target = (if direct { g.offset.value } else { g.target } + delta).clamp(0.0, max);
        if direct {
            g.offset.set(g.target);
        }
    }
    g.target = g.target.clamp(0.0, max);
    if ui.ctx.theme.reduce_motion {
        g.offset.set(g.target);
    } else if g.offset.step_within(g.target, FOLLOW, ui.ctx.dt, POINTS) {
        ui.ctx.request_repaint();
    }
    let ppp = ui.ctx.pixels_per_point;
    g.given = (g.offset.value.clamp(0.0, max) * ppp).round() / ppp;
    *offset = g.given;
    ui.ctx.set(id.with("glide"), g);
    delta != 0.0
}

/// Page keys move the area under the pointer, unless somebody types.
fn page_keys(ctx: &mut Context, id: Id, height: f32, target: &mut f32, max: f32) -> bool {
    if ctx.scroll_target[1] != Some(id) || ctx.typing || ctx.input.modifiers != Default::default() {
        return false;
    }
    let page = height * 0.875;
    let mut moved = false;
    for (key, to) in
        [(Key::PageUp, *target - page), (Key::PageDown, *target + page), (Key::Home, 0.0), (Key::End, max)]
    {
        if ctx.input.take_key(key) {
            *target = to.clamp(0.0, max);
            moved = true;
            ctx.request_repaint();
        }
    }
    moved
}

/// Lets the list moved by [`glide`] follow to `offset`. Call before it in the same frame.
pub fn glide_to(ctx: &mut Context, id: Id, offset: f32) {
    let mut g: Glide = ctx.get(id.with("glide"));
    g.target = offset.max(0.0);
    ctx.set(id.with("glide"), g);
    ctx.request_repaint();
}

/// The offset of a [`ScrollArea`] or of a list moved by [`glide`], and where it comes to rest. Nothing for an area that
/// moves in another way, which no area should.
pub fn motion_of(ctx: &mut Context, id: Id) -> Option<(Vec2, Vec2)> {
    if let Some(g) = ctx.try_get::<Glide>(id.with("glide")) {
        return Some((Vec2::splat(g.given), Vec2::splat(g.target)));
    }
    ctx.try_get::<State>(id)?;
    let m = scroll_metrics_by_id(ctx, id);
    Some((m.position, m.target))
}

/// Where the list moved by [`glide`] comes to rest.
pub fn glide_target(ctx: &mut Context, id: Id) -> f32 {
    ctx.get::<Glide>(id.with("glide")).target
}

/// Adds an external pixel delta `(dx, dy)` (positive right/down) to the scroll area `id`
/// inside `ui`, applying 1:1 on the next layout without wheel smoothing. Designed for
/// middle-click autoscroll (`docs/spec/autoscroll.md`).
pub fn add_scroll_offset(ui: &mut Ui, id: &'static str, delta: Vec2) {
    let id = ui.make_id(id);
    add_scroll_offset_by_id(ui.ctx, id, delta);
}

/// Adds an external pixel delta `(dx, dy)` (positive right/down) to the scroll area with
/// full [`Id`] `id`, for external autoscroll controllers.
pub fn add_scroll_offset_by_id(ctx: &mut Context, id: Id, delta: Vec2) {
    if delta == Vec2::ZERO {
        return;
    }
    let mut s: State = ctx.get(id);
    s.external_delta[0] += delta.x;
    s.external_delta[1] += delta.y;
    ctx.set(id, s);
    ctx.request_repaint();
}

/// Returns all scroll areas under `point`, ordered innermost-first, as `(id, can_scroll_x, can_scroll_y)`.
/// Feeds directly into middle-click autoscroll hit testing.
pub fn scroll_areas_at(ctx: &mut Context, point: Vec2) -> Vec<(Id, bool, bool)> {
    let areas = ctx.scroll_areas_under(point);
    areas
        .into_iter()
        .map(|(id, mask)| {
            let m = scroll_metrics_by_id(ctx, id);
            (id, (mask & 1) != 0 && m.can_scroll_x(), (mask & 2) != 0 && m.can_scroll_y())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::Context;
    use crate::geometry::rect;
    use crate::input::Event;
    use crate::widgets::panel::region;

    // GravifyLab/reference/motion/wheel-scroll-samples.json: deltaMode 0,
    // 120 px, one change on the page, in the library and on the horizontal shelf.
    // This input does not establish the duration of a discrete WM_MOUSEWHEEL notch.
    #[test]
    fn recorded_pixel_scroll_moves_once_on_either_axis() {
        for delta in [vec2(120., 0.), vec2(0., 120.)] {
            let mut ctx = Context::new();
            for i in 0..8 {
                let events = match i {
                    0 => vec![Event::PointerMoved(vec2(100., 100.))],
                    1 => vec![Event::ScrollPrecise(delta * -1.)],
                    _ => Vec::new(),
                };
                ctx.begin_frame(vec2(400., 300.), 1., i as f64 / 120., &events);
                region(&mut ctx, "region", rect(0., 0., 400., 300.), |ui| {
                    ScrollArea::both().show(ui, |ui| ui.reserve(vec2(2000., 2000.)));
                    assert_eq!(scroll_position(ui, "scroll"), if i == 0 { Vec2::ZERO } else { delta });
                });
                ctx.end_frame();
            }
        }
    }

    // Native Windows messages, three lines per notch. Recorded first/last
    // changes after one notch: 10.1/185.4 ms. In the reversal trace the
    // opposite notch arrived at 45.4 ms and the page coasted to 31 px.
    #[test]
    fn native_notch_and_reversal_follow_recorded_motion() {
        let curve = WheelFeel::WINDOWS_CEF.wheel_curve;
        let mut anim = CurveAnim::default();
        anim.wheel(0., 0., 100., wheel_duration(100.), curve);
        let mut one = anim;
        for (ms, measured) in [(48.1, 13.), (98.2, 51.), (151.3, 90.), (185.4, 100.)] {
            let value = one.step(ms / 1000.).unwrap().0;
            assert!((value - measured).abs() < 4., "{ms} ms: {value}");
        }
        anim.wheel(0.0454, 0., 0., wheel_duration(100.), curve);
        let coast = anim.step(0.1058).unwrap().0;
        assert!((coast - 31.).abs() < 5., "{coast}");
        assert_eq!(anim.step(0.25), Some((0., false)));
    }

    #[test]
    fn native_wheel_bursts_retarget_the_pending_destination() {
        for (step, n, expected) in [
            (100., 3, [11., 40., 87., 152., 223., 278., 299., 300., 300.]),
            (25., 4, [3., 9., 21., 35., 51., 69., 84., 95., 100.]),
        ] {
            let mut anim = CurveAnim::default();
            let mut position = 0.;
            let mut target = 0.;
            for ms in 0..=360 {
                let now = ms as f64 / 1000.;
                if ms % 60 == 0 && ms < n * 60 {
                    target += step;
                    anim.wheel(
                        now,
                        position,
                        target,
                        wheel_duration(target - position),
                        WheelFeel::WINDOWS_CEF.wheel_curve,
                    );
                }
                if let Some((value, _)) = anim.step(now) {
                    position = value;
                }
                if ms > 0 && ms % 40 == 0 {
                    let trace = expected[ms / 40 - 1];
                    assert!((position - trace).abs() < 2., "{step} px at {ms} ms: {position}");
                }
                if ms == 285 && n == 3 {
                    assert_eq!(position.round(), 300.);
                }
            }
        }
    }

    #[test]
    fn wheel_stream_moves_even_when_a_notch_arrives_every_frame() {
        let mut anim = CurveAnim::default();
        let mut pos = 0.;
        for i in 1..=30 {
            let now = i as f64 / 240.;
            anim.wheel(now, pos, i as f32 * 5., 0.2, WheelFeel::WINDOWS_CEF.wheel_curve);
            let next = anim.step(now).unwrap().0;
            assert!(next >= pos);
            pos = next;
        }
        assert!(pos > 10., "{pos}");
        assert_eq!(anim.step(0.4), Some((150., false)));
        assert_eq!(anim.step(0.5), None);
    }

    #[test]
    fn gaps_and_exact_edges_do_not_lay_out_neighbors() {
        let h = RowHeights::new([20., 35., 40.]);
        assert_eq!(h.visible_range(20., 25., 5., 0), 1..1);
        assert_eq!(h.visible_range(25., 60., 5., 0), 1..2);
        assert_eq!(h.visible_range(60., 95., 0., 0), 2..3);
        assert!(h.visible_range(105., 120., 5., 0).is_empty());
        assert!(RowHeights::uniform(0, 0.).visible_range(0., 20., 0., 0).is_empty());
    }

    #[test]
    fn dragging_thumb_beats_track_and_wheel_over_sticky_scrolls_parent() {
        let mut ctx = Context::new();
        let mut draw = |time, events: &[Event]| {
            ctx.begin_frame(vec2(400., 300.), 1., time, events);
            ctx.theme.reduce_motion = true;
            let mut y = 0.;
            region(&mut ctx, "page", rect(0., 0., 400., 300.), |ui| {
                ui.spacing = 0.;
                ScrollArea::new().feel(WheelFeel::WINDOWS_CEF).show(ui, |ui| {
                    sticky(ui, "header", 40., 0., |_, _| ());
                    ui.space(1460.);
                });
                y = scroll_position(ui, "scroll").y;
            });
            ctx.end_frame();
            y
        };
        draw(0., &[Event::PointerMoved(vec2(396., 15.))]);
        draw(0.01, &[]);
        assert_eq!(draw(0.02, &[Event::PointerDown]), 0.);
        let y = draw(0.03, &[Event::PointerMoved(vec2(396., 115.))]);
        assert!(y > 480. && y < 540., "{y}");
        draw(0.04, &[Event::PointerUp]);
        draw(0.05, &[Event::PointerMoved(vec2(100., 10.))]);
        assert_eq!(draw(0.06, &[Event::ScrollPage(1.)]), y - 300.);
    }

    #[test]
    fn an_area_shorter_than_its_bar_does_not_panic() {
        let mut ctx = Context::new();
        for t in 0..3 {
            ctx.begin_frame(vec2(400.0, 300.0), 1.0, t as f64 / 60.0, &[]);
            region(&mut ctx, "page", rect(0.0, 0.0, 400.0, 300.0), |ui| {
                ScrollArea::new().height(20.0).show(ui, |ui| {
                    for _ in 0..20 {
                        ui.label("Row");
                    }
                });
            });
            ctx.end_frame();
        }
    }

    #[test]
    fn content_pulled_past_its_end_returns_as_fast_at_any_frame_rate() {
        let gives = [60.0, 540.0].map(|rate: f64| {
            let mut ctx = Context::new();
            let mut most: f32 = 0.0;
            let mut at = [0.0; 2];
            for t in 0..(rate as usize / 2) {
                let pull = [Event::PointerMoved(vec2(50.0, 50.0)), Event::Scroll(vec2(0.0, 80.0))];
                ctx.begin_frame(vec2(400.0, 300.0), 1.0, t as f64 / rate, if t == 2 { &pull } else { &[] });
                region(&mut ctx, "page", rect(0.0, 0.0, 400.0, 300.0), |ui| {
                    ScrollArea::new().overscroll(true).show(ui, |ui| ui.space(2000.0));
                    at[0] = scroll_position(ui, "scroll").y;
                });
                ctx.end_frame();
                most = most.max(-at[0]);
            }
            assert_eq!(at[0], 0.0, "it is back");
            most
        });
        assert!(gives[0] > 2.0 && (gives[0] - gives[1]).abs() < gives[0] * 0.35, "{gives:?}");
    }

    #[test]
    fn only_an_enabled_area_takes_the_wheel() {
        for enabled in [true, false] {
            let mut ctx = Context::new();
            let mut offset = 0.0;
            for t in 0..30 {
                let ev = [Event::PointerMoved(vec2(50.0, 50.0)), Event::Scroll(vec2(0.0, -20.0))];
                ctx.begin_frame(vec2(400.0, 300.0), 1.0, t as f64 / 60.0, &ev);
                region(&mut ctx, "page", rect(0.0, 0.0, 400.0, 300.0), |ui| {
                    ui.enabled = enabled;
                    ScrollArea::new().show(ui, |ui| ui.space(2000.0));
                    offset = scroll_offset(ui, "scroll").y;
                });
                ctx.end_frame();
            }
            assert_eq!(offset > 0.0, enabled, "{offset}");
        }
    }

    #[test]
    fn a_restored_offset_is_kept_for_content_of_a_new_length() {
        let mut ctx = Context::new();
        let (mut top, mut offset) = (0.0, 0.0);
        for t in 0..8 {
            let (wanted, length) = if t < 4 { (500.0, 1000.0) } else { (1500.0, 2000.0) };
            ctx.begin_frame(vec2(400.0, 300.0), 1.0, t as f64 / 60.0, &[]);
            region(&mut ctx, "page", rect(0.0, 0.0, 400.0, 300.0), |ui| {
                if t % 4 == 0 {
                    restore_scroll_offset(ui, "scroll", vec2(0.0, wanted));
                }
                ScrollArea::new().show(ui, |ui| {
                    top = ui.next_pos().y;
                    ui.space(length);
                });
                offset = scroll_offset(ui, "scroll").y;
            });
            ctx.end_frame();
            assert_eq!((top, offset), (-wanted, wanted), "frame {t}");
        }
    }

    #[test]
    fn a_narrow_column_is_centered_with_the_bar_at_the_edge() {
        let mut ctx = Context::new();
        let mut at = Rect::default();
        for t in 0..3 {
            ctx.begin_frame(vec2(1000.0, 300.0), 1.0, t as f64 / 60.0, &[]);
            region(&mut ctx, "page", rect(0.0, 0.0, 1000.0, 300.0), |ui| {
                ScrollArea::new().content_width(400.0).show(ui, |ui| {
                    at = ui.label("Row").rect;
                });
            });
            ctx.end_frame();
        }
        assert_eq!(at.min.x, 300.0);
    }

    #[test]
    fn precise_scroll_tracks_without_spring_lag_and_rebounds_at_ends() {
        let mut ctx = Context::new();
        let step = |ctx: &mut Context, t: f64, ev: &[Event]| -> f32 {
            let mut y = 0.0;
            ctx.begin_frame(vec2(400.0, 300.0), 1.0, t, ev);
            region(ctx, "page", rect(0.0, 0.0, 400.0, 300.0), |ui| {
                ScrollArea::new().show(ui, |ui| ui.space(2000.0));
                y = scroll_position(ui, "scroll").y;
            });
            ctx.end_frame();
            y
        };
        step(&mut ctx, 0.0, &[Event::PointerMoved(vec2(50.0, 50.0))]);
        step(&mut ctx, 0.016, &[Event::PointerMoved(vec2(50.0, 50.0))]);
        let mut pos = step(&mut ctx, 0.032, &[Event::ScrollPrecise(vec2(0.0, -42.0))]);
        assert!((pos - 42.0).abs() < 0.01, "expected immediate 42.0, got {pos}");
        pos = step(&mut ctx, 0.048, &[Event::ScrollPrecise(vec2(0.0, -18.0))]);
        assert!((pos - 60.0).abs() < 0.01, "expected immediate 60.0, got {pos}");
        pos = step(&mut ctx, 0.064, &[Event::ScrollPrecise(vec2(0.0, 90.0))]);
        assert!(pos < 0.0, "pulled past top: {pos}");
        let further = step(&mut ctx, 0.080, &[Event::ScrollPrecise(vec2(0.0, 10.0))]);
        assert!(further < pos, "pulling further must not jump backward: {pos} -> {further}");
        for i in 1..40 {
            pos = step(&mut ctx, 0.080 + i as f64 / 60.0, &[]);
        }
        assert_eq!(pos, 0.0, "rebounded cleanly to top");
    }

    #[test]
    fn masks_inside_a_fading_area_keep_its_fade() {
        let mut ctx = Context::new();
        let mut selected = 0;
        ctx.begin_frame(vec2(400.0, 300.0), 1.0, 0.0, &[]);
        region(&mut ctx, "page", rect(0.0, 0.0, 400.0, 300.0), |ui| {
            ScrollArea::new().fade(20.0, 20.0).height(100.0).show(ui, |ui| {
                for _ in 0..10 {
                    ui.segmented(&mut selected, &["One", "Two"]);
                }
            });
        });
        ctx.end_frame();
        let masks = &ctx.paint.data.masks;
        assert!(masks.len() > 1);
        assert_eq!(masks[0].parent, 0);
        assert!(masks[1..].iter().all(|m| m.parent == 1));
    }

    #[test]
    fn variable_height_100k_rows_lay_out_only_visible_rows() {
        let mut heights = RowHeights::new((0..100_000).map(|i| match i % 5 {
            0 => 32.0,
            1 => 56.0,
            2 => 72.0,
            3 => 44.0,
            _ => 96.0,
        }));
        assert_eq!(heights.len(), 100_000);
        // Updating a single row updates subsequent offsets accurately.
        let before_1000 = heights.offset(1000);
        heights.set(500, 132.0); // was 32.0, +100.0
        assert!((heights.offset(1000) - (before_1000 + 100.0)).abs() < 0.01);

        let mut ctx = Context::new();
        let mut laid_out = 0usize;
        let target_y = heights.offset(50_000);

        for frame in 0..10 {
            laid_out = 0;
            ctx.begin_frame(vec2(800.0, 600.0), 1.0, frame as f64 / 240.0, &[]);
            region(&mut ctx, "page", rect(0.0, 0.0, 800.0, 600.0), |ui| {
                ui.spacing = 0.0;
                restore_scroll_offset(ui, "var", vec2(0.0, target_y + frame as f32 * 20.0));
                ScrollArea::new().id("var").height(600.0).show_variable_rows(ui, &heights, |ui, range| {
                    laid_out = range.len();
                    for i in range {
                        ui.allocate(vec2(ui.available_width(), heights.height(i)));
                    }
                });
            });
            ctx.end_frame();
        }

        assert!(laid_out > 6 && laid_out < 25, "expected ~12 visible rows, got {laid_out}");
    }

    #[test]
    fn sticky_header_pins_at_top_and_pushes_off_at_section_end() {
        let mut ctx = Context::new();
        let mut stuck_states = Vec::new();
        let mut sticky_ys = Vec::new();
        for scroll_y in [0.0f32, 120.0, 260.0, 310.0] {
            ctx.begin_frame(vec2(400.0, 300.0), 1.0, scroll_y as f64 * 0.01, &[]);
            region(&mut ctx, "page", rect(0.0, 0.0, 400.0, 300.0), |ui| {
                ui.spacing = 0.0;
                restore_scroll_offset(ui, "scroll", vec2(0.0, scroll_y));
                ScrollArea::new().height(300.0).show(ui, |ui| {
                    ui.space(80.0);
                    sticky_until(ui, "hdr", 40.0, 0.0, 320.0, |ui, stuck| {
                        stuck_states.push(stuck);
                        sticky_ys.push(ui.max_rect.min.y);
                    });
                    ui.space(800.0);
                });
            });
            ctx.end_frame();
        }
        // At scroll=0: natural y=80, not stuck.
        assert!(!stuck_states[0] && (sticky_ys[0] - 80.0).abs() < 0.5);
        // At scroll=120: pinned at y=0, stuck.
        assert!(stuck_states[1] && sticky_ys[1].abs() < 0.5);
        // At scroll=260: still pinned at y=0 (section ends at 320 - 260 = 60 >= 40).
        assert!(stuck_states[2] && sticky_ys[2].abs() < 0.5);
        // At scroll=310: pushed off to y = (320 - 310) - 40 = -30.
        assert!((sticky_ys[3] - (-30.0)).abs() < 0.5, "got {}", sticky_ys[3]);
    }

    #[test]
    fn windows_cef_wheel_and_programmatic_smooth_scroll_settle_cleanly() {
        let mut ctx = Context::new();
        let step = |ctx: &mut Context, t: f64, ev: &[Event], smooth: Option<f32>| -> ScrollMetrics {
            let mut m = ScrollMetrics::default();
            ctx.begin_frame(vec2(400.0, 300.0), 1.0, t, ev);
            region(ctx, "page", rect(0.0, 0.0, 400.0, 300.0), |ui| {
                if let Some(y) = smooth {
                    scroll_to_smooth(ui, "scroll", vec2(0.0, y));
                }
                ScrollArea::new().feel(WheelFeel::WINDOWS_CEF).show(ui, |ui| ui.space(2000.0));
                m = scroll_metrics(ui, "scroll");
            });
            ctx.end_frame();
            m
        };
        step(&mut ctx, 0.0, &[Event::PointerMoved(vec2(50.0, 50.0))], None);
        step(&mut ctx, 0.016, &[Event::PointerMoved(vec2(50.0, 50.0))], None);
        // One 100 px Windows CEF wheel notch down (negative dy scrolls down).
        let after_notch = step(&mut ctx, 0.032, &[Event::Scroll(vec2(0.0, -100.0))], None);
        assert!((after_notch.target.y - 100.0).abs() < 0.01);
        assert_eq!(after_notch.position.y.round(), 0.0);
        for (ms, expected) in [(40, 11.), (80, 38.), (120, 72.), (160, 95.), (200, 100.)] {
            let m = step(&mut ctx, 0.032 + ms as f64 / 1000., &[], None);
            assert!((m.position.y - expected).abs() < 1., "{ms} ms: {m:?}");
            println!("{ms} ms: {:.3} px", m.position.y);
        }
        let m = step(&mut ctx, 0.7, &[], None);
        assert!((m.position.y - 100.0).abs() < 0.01, "settled at 100.0, got {}", m.position.y);
        assert_eq!(m.content.y, 2000.0);
        assert_eq!(m.max.y, 1700.0);
        assert!(!m.at_end_y());

        // Programmatic smooth scroll to bottom end.
        let mut m2 = step(&mut ctx, 1.0, &[], Some(1700.0));
        assert!(m2.position.y < 1700.0);
        for i in 1..60 {
            m2 = step(&mut ctx, 1.0 + i as f64 / 60.0, &[], None);
        }
        assert!(m2.at_end_y(), "reached end: {:?}", m2);
    }

    #[test]
    fn autoscroll_hook_applies_external_delta_and_reports_scrollable_areas() {
        let mut ctx = Context::new();
        let mut area_id = Id::new("unset");
        for frame in 0..3 {
            ctx.begin_frame(vec2(400.0, 300.0), 1.0, frame as f64 / 60.0, &[]);
            region(&mut ctx, "page", rect(0.0, 0.0, 400.0, 300.0), |ui| {
                area_id = ui.make_id("scroll");
                ScrollArea::new().show(ui, |ui| ui.space(1500.0));
            });
            ctx.end_frame();
        }
        let under = scroll_areas_at(&mut ctx, vec2(100.0, 100.0));
        assert_eq!(under, vec![(area_id, false, true)]);

        add_scroll_offset_by_id(&mut ctx, area_id, vec2(0.0, 37.5));
        ctx.begin_frame(vec2(400.0, 300.0), 1.0, 0.1, &[]);
        region(&mut ctx, "page", rect(0.0, 0.0, 400.0, 300.0), |ui| {
            ScrollArea::new().show(ui, |ui| ui.space(1500.0));
        });
        ctx.end_frame();
        assert!((scroll_metrics_by_id(&mut ctx, area_id).position.y - 37.5).abs() < 0.01);
    }

    #[test]
    #[ignore = "requires a graphics adapter"]
    fn headless_visual_check_variable_scroll_sticky_and_8px_bar() {
        use crate::prelude::*;
        struct Demo {
            heights: RowHeights,
        }
        impl App for Demo {
            fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
                ctx.theme.dark = true;
                ctx.clear_color = Color::hex(0x000000);
                let panel = rect(16.0, 16.0, 608.0, 448.0);
                region(ctx, "page", panel, |ui| {
                    ui.painter().fill(panel, Corner::Circular(8.0), Color::hex(0x121212));
                    ui.spacing = 0.0;
                    restore_scroll_offset(ui, "tracks", vec2(0.0, 180.0));
                    ScrollArea::new().id("tracks").height(panel.height()).show(ui, |ui| {
                        // Top hero before sticky column header.
                        let hero = ui.allocate(vec2(ui.available_width(), 120.0));
                        ui.painter().gradient(
                            hero,
                            0.0,
                            Color::hex(0x5038a0),
                            Color::hex(0x121212),
                            vec2(0.0, 1.0),
                        );
                        // Sticky column header.
                        sticky(ui, "col_hdr", 36.0, 0.0, |ui, stuck| {
                            let r = ui.max_rect;
                            ui.painter().fill(
                                r,
                                0.0,
                                if stuck { Color::hex(0x181818) } else { Color::hex(0x121212) },
                            );
                            ui.painter().fill(
                                rect(r.min.x, r.max.y - 1.0, r.width(), 1.0),
                                0.0,
                                Color::hex(0x292929),
                            );
                            let l = ui.layout_text(
                                "#   TITLE                                  DURATION",
                                &TextStyle::new(12.0).weight(Weight::Bold),
                            );
                            ui.painter().text(
                                vec2(r.min.x + 16.0, r.center().y - l.size.y * 0.5),
                                &l,
                                Color::hex(0xb3b3b3),
                            );
                        });
                        let top = ui.clip.min.y - ui.next_pos().y;
                        self.heights.show(ui, top, top + ui.clip.height(), |ui, rows| {
                            for i in rows {
                                let h = self.heights.height(i);
                                let row = ui.allocate(vec2(ui.available_width(), h));
                                let bg = if i % 2 == 0 { Color::hex(0x161616) } else { Color::hex(0x121212) };
                                ui.painter().fill(
                                    rect(row.min.x + 8.0, row.min.y + 2.0, row.width() - 24.0, h - 4.0),
                                    Corner::Circular(4.0),
                                    bg,
                                );
                                let l = ui.layout_text(
                                    &format!("Row {:02} (height {:.0} px)", i + 1, h),
                                    &TextStyle::new(14.0),
                                );
                                ui.painter().text(
                                    vec2(row.min.x + 20.0, row.center().y - l.size.y * 0.5),
                                    &l,
                                    Color::WHITE,
                                );
                            }
                        });
                    });
                });
            }
        }
        let heights = RowHeights::new((0..40).map(|i| if i % 3 == 0 { 68.0 } else { 44.0 }));
        let mut demo = Demo { heights };
        let mut host = crate::headless::Headless::new(640, 480, 1.0).unwrap();
        // Move pointer over scroll area so the 8px overlay scrollbar is visible.
        host.step(&mut demo, 1.0 / 60.0, &[Event::PointerMoved(vec2(200.0, 200.0))]);
        host.step(&mut demo, 1.0 / 60.0, &[Event::Scroll(vec2(0.0, -10.0))]);
        for _ in 0..10 {
            host.step(&mut demo, 1.0 / 60.0, &[]);
        }
        let pixels = host.pixels();
        assert_eq!(pixels.len(), 640 * 480 * 4);
        if let Some(dir) = std::env::var_os("RUST_GLASS_SNAPSHOT_DIR") {
            std::fs::write(std::path::PathBuf::from(dir).join("scroll.rgba"), pixels).unwrap();
        }
    }
}
