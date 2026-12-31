//! Capture input before the widgets see it. Verify the targets after layout,
//! when a popup or a list may have gone away or stopped overflowing.
use super::{Cursor, LONGEST_STEP};
use crate::{
    theme::{DARK, FRAME},
    Local, View,
};
use rust_glass::{context::Cursor as Pointer, input::Key, prelude::*};
use std::time::Duration;

pub(crate) fn begin(ctx: &mut Context, local: &mut Local) {
    let scroll = &mut local.autoscroll;
    let pointer = ctx.input.pointer.filter(|p| p.x.is_finite() && p.y.is_finite());
    if ctx.input.captured_press
        || !ctx.input.focused
        || ctx.input.canceled
        || (scroll.is_active() && ctx.input.take_key(Key::Escape))
    {
        scroll.stop();
    } else if let Some(p) = pointer {
        let at = [p.x, p.y];
        if ctx.input.middle_clicked
            && !ctx.input.down
            && !ctx.any_active()
            && ctx.dragged_id().is_none()
            && scroll.start(at, ctx.pan_targets())
        {
            ctx.input.middle_clicked = false;
        }
        scroll.moved(at);
    }
    if ctx.input.middle_released {
        scroll.released();
    }
    let Some(run) = scroll.0.as_ref() else { return };
    let dt = run.last_step.map_or(f64::from(ctx.dt), |last| ctx.time - last);
    let dt = Duration::try_from_secs_f64(dt).unwrap_or(LONGEST_STEP);
    let step = scroll.step(dt);
    let Some(run) = scroll.0.as_mut() else { return };
    run.last_step = step.map(|_| ctx.time);
    let mut movement = run.targets.map(|target| target.map(|id| (id, 0.0)));
    if let Some(step) = step {
        movement = [step.x.or(movement[0]), step.y.or(movement[1])];
        if dt.is_zero() {
            ctx.request_repaint();
        }
    }
    // A wheel tween writes absolute positions over the next pan steps. Apply
    // a notch on the captured viewport immediately, keeping its full distance.
    if ctx.input.scroll != Vec2::ZERO && !ctx.input.scroll_precise {
        let under = ctx.pan_targets();
        let wheel = [ctx.input.scroll.x, ctx.input.scroll.y];
        if (0..2).any(|i| wheel[i] != 0. && under[i].is_some() && under[i] == run.targets[i]) {
            ctx.input.scroll_precise = true;
        }
    }
    ctx.pan_scroll(movement);
}

pub(crate) fn finish(ctx: &mut Context, v: &mut View) {
    let scroll = &mut v.local.autoscroll;
    scroll.keep_axes(|id, horizontal| ctx.can_pan(id, horizontal));
    let Some(run) = scroll.0 else { return };
    let axes = run.targets.map(|t| t.is_some());
    let origin = vec2(run.origin[0], run.origin[1]);
    let cursor = scroll.cursor().unwrap();
    ctx.input.capture_next_press();

    let id = Id::new("autoscroll");
    let layer = ctx.layer(id, Order::Tooltip);
    let screen = ctx.screen;
    let ui = &mut Ui::new(ctx, layer, id, screen);
    ui.clip = screen;
    let marker = disc(ui, origin, axes);
    v.mark(ui, "autoscroll-origin", marker);
    let Some(p) = ui.ctx.input.pointer.filter(|p| screen.contains(*p)) else { return };
    ui.ctx.cursor = Pointer::Hidden;
    if let Cursor::Toward { x, y } = cursor {
        let d = vec2(f32::from(x), f32::from(y)).normalized();
        let tip = p + d * 9.0;
        let tail = p - d * 8.0;
        let side = vec2(-d.y, d.x) * 6.0;
        for (width, ink) in [(5.0, *FRAME), (2.5, DARK.text)] {
            let mut painter = ui.painter();
            painter.line(tail, tip, width, ink);
            for wing in [side, -side] {
                painter.line(tip - d * 7.0 + wing, tip, width, ink);
            }
        }
        let name = match (x, y) {
            (0, -1) => "autoscroll-up",
            (0, 1) => "autoscroll-down",
            (-1, 0) => "autoscroll-left",
            (1, 0) => "autoscroll-right",
            (-1, -1) => "autoscroll-up-left",
            (1, -1) => "autoscroll-up-right",
            (-1, 1) => "autoscroll-down-left",
            _ => "autoscroll-down-right",
        };
        v.mark(ui, name, Rect::from_center_size(p, Vec2::splat(24.0)));
    } else {
        let name = match cursor {
            Cursor::OriginBoth => "autoscroll-both",
            Cursor::OriginVertical => "autoscroll-vertical",
            _ => "autoscroll-horizontal",
        };
        v.mark(ui, name, marker);
    }
}

fn disc(ui: &mut Ui, center: Vec2, axes: [bool; 2]) -> Rect {
    let area = Rect::from_center_size(center, Vec2::splat(26.0));
    let mut p = ui.painter();
    p.fill(area, Corner::Circular(13.0), DARK.text);
    p.stroke(area.shrink(1.0), Corner::Circular(12.0), 1.0, *FRAME);
    p.fill(Rect::from_center_size(center, Vec2::splat(4.0)), Corner::Circular(2.0), *FRAME);
    for (enabled, axis) in axes.into_iter().zip([vec2(1.0, 0.0), vec2(0.0, 1.0)]) {
        if !enabled {
            continue;
        }
        let side = vec2(-axis.y, axis.x);
        for direction in [axis, -axis] {
            for i in 0..4 {
                let c = center + direction * (6 + i) as f32;
                let wing = side * (3 - i) as f32;
                p.line(c - wing, c + wing, 1.5, *FRAME);
            }
        }
    }
    area
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_glass::{input::Event, widgets::scroll::scroll_position};

    // A horizontal shelf inside a page, with the same clipping and hit registration as a real view.
    #[derive(Default)]
    struct Scene {
        ctx: Context,
        local: Local,
        offset: Vec2,
    }

    impl Scene {
        fn frame(&mut self, events: &[Event], shelf: bool, page: bool) {
            let ctx = &mut self.ctx;
            ctx.begin_frame(vec2(400.0, 300.0), 1.0, ctx.time + 1.0 / 60.0, events);
            begin(ctx, &mut self.local);
            let screen = ctx.screen;
            region(ctx, "page", screen, |ui| {
                ScrollArea::new().id("page").bars(false).show(ui, |ui| {
                    if shelf {
                        ScrollArea::horizontal().id("shelf").height(100.0).show(ui, |ui| {
                            ui.allocate(vec2(1400.0, 80.0));
                        });
                        self.offset.x = scroll_position(ui, "shelf").x;
                    }
                    if page {
                        ui.space(3000.0);
                    }
                });
                self.offset.y = scroll_position(ui, "page").y;
            });
            self.local.autoscroll.keep_axes(|id, x| ctx.can_pan(id, x));
            ctx.end_frame();
        }
    }

    #[test]
    fn shelf_wins_diagonals_and_target_removal_releases_each_axis() {
        let mut scene = Scene::default();
        scene.frame(&[Event::PointerMoved(vec2(60., 50.))], true, true);
        scene.frame(&[Event::MiddleDown], true, true);
        assert_eq!(scene.local.autoscroll.cursor(), Some(Cursor::OriginBoth));
        scene.frame(&[Event::MiddleUp], true, true);
        scene.frame(&[Event::PointerMoved(vec2(90., 110.))], true, true);
        for _ in 0..59 {
            scene.frame(&[], true, true);
        }
        assert!((scene.offset.x - 71.1).abs() < 0.1);
        assert_eq!(scene.offset.y, 0.0);
        scene.frame(&[Event::PointerMoved(vec2(74., 110.))], true, true);
        for _ in 0..59 {
            scene.frame(&[], true, true);
        }
        assert!((scene.offset.y - 326.6).abs() < 0.1);
        assert!((scene.offset.x - 71.1).abs() < 0.1);
        scene.frame(&[], false, true);
        assert_eq!(scene.local.autoscroll.cursor(), Some(Cursor::Toward { x: 0, y: 1 }));
        scene.frame(&[], false, false);
        assert!(!scene.local.autoscroll.is_active());
    }

    #[test]
    fn a_short_page_cannot_start_scrolling() {
        let mut scene = Scene::default();
        scene.frame(&[Event::PointerMoved(vec2(60., 50.))], false, false);
        scene.frame(&[Event::MiddleDown], false, false);
        assert!(!scene.local.autoscroll.is_active());
    }

    #[test]
    fn no_repaint_loop_in_dead_zone_or_against_an_end() {
        let mut scene = Scene::default();
        scene.frame(&[Event::PointerMoved(vec2(60., 50.))], false, true);
        scene.frame(&[Event::MiddleDown], false, true);
        scene.frame(&[Event::MiddleUp], false, true);
        scene.frame(&[], false, true);
        assert!(!scene.ctx.wants_repaint());
        scene.frame(&[Event::PointerMoved(vec2(60., 10.))], false, true);
        assert!(!scene.ctx.wants_repaint());
        scene.frame(&[Event::PointerMoved(vec2(60., 90.))], false, true);
        assert!(scene.ctx.wants_repaint());
    }

    #[test]
    fn custom_shelf_receives_pan_in_wheel_coordinates_until_cancel() {
        let mut ctx = Context::new();
        let mut local = Local::default();
        let mut x = 0.0;
        for event in [
            Event::PointerMoved(vec2(60., 50.)),
            Event::MiddleDown,
            Event::PointerMoved(vec2(120., 50.)),
            Event::PointerCanceled,
        ] {
            ctx.begin_frame(vec2(400., 300.), 1., ctx.time + 1.0 / 60.0, &[event]);
            begin(&mut ctx, &mut local);
            let screen = ctx.screen;
            region(&mut ctx, "shelf", screen, |ui| {
                let id = ui.make_id("cards");
                x -= ui.scroll_wheel(id, screen, true, false).x;
            });
            local.autoscroll.keep_axes(|id, x| ctx.can_pan(id, x));
            ctx.end_frame();
        }
        assert!((x * 60.0 - 326.6).abs() < 0.1);
        assert!(!local.autoscroll.is_active());
    }

    #[test]
    fn higher_popup_and_clipped_out_shelves_do_not_pass_input_through() {
        let mut ctx = Context::new();
        for popup in [false, true] {
            ctx.begin_frame(vec2(400., 300.), 1., ctx.time + 0.1, &[Event::PointerMoved(vec2(150., 50.))]);
            let screen = ctx.screen;
            region(&mut ctx, "page", screen, |ui| {
                ScrollArea::new().show(ui, |ui| {
                    let before = ui.clip;
                    ui.clip = rect(0., 0., 120., 300.);
                    ScrollArea::horizontal().height(100.).show(ui, |ui| {
                        ui.allocate(vec2(1200., 100.));
                    });
                    ui.clip = before;
                    ui.space(1200.);
                });
            });
            if popup {
                let id = Id::new("popup");
                let layer = ctx.layer(id, Order::Popup);
                ctx.interact(id, screen, screen, layer, Sense::Hover);
            }
            ctx.end_frame();
            ctx.begin_frame(screen.size(), 1., ctx.time + 0.1, &[Event::MiddleDown]);
            let [x, y] = ctx.pan_targets();
            assert!(x.is_none());
            assert_eq!(y.is_some(), !popup);
            ctx.end_frame();
        }
    }
}
