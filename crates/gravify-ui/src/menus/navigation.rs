//! State and keyboard routing for a single stack of context menus.
use super::destinations::Picker;
use crate::widgets::menu::{placement, row_top, size, surface, Entry, Layout, Open, Panel, Pick, PAD, ROW};
use crate::widgets::popup::{give_back, opener};
use crate::View;
use rust_glass::input::Key;
use rust_glass::prelude::*;

/// Navigation state belongs to the open menu. Each visible level remembers its
/// focus and scroll offset when a child is dismissed.
#[derive(Default)]
pub(crate) struct Navigation {
    picker: Picker,
    since: Option<f64>,
    restore: Option<Id>,
    path: Vec<usize>,
    panels: Vec<Panel>,
}

impl Navigation {
    fn close_child(&mut self, ctx: &mut Context) -> bool {
        if self.path.pop().is_none() {
            return true;
        }
        self.panels.pop();
        self.picker = Picker::default();
        ctx.set_focus(Some(Id::new("menu")));
        ctx.request_repaint();
        false
    }

    /// The rows of the menu itself were made again. What was chosen or open there is looked for by its text.
    fn follow(&mut self, before: &[Entry], now: &[Entry]) {
        let place = |i: usize| {
            let label = before.get(i)?.label()?;
            now.iter().position(|entry| entry.label() == Some(label))
        };
        if let Some(root) = self.panels.first_mut() {
            root.selected = root.selected.and_then(place);
        }
        if let Some(&open) = self.path.first() {
            match place(open).filter(|i| matches!(now[*i], Entry::Sub { .. })) {
                Some(i) => self.path[0] = i,
                None => {
                    self.path.clear();
                    self.panels.truncate(1);
                    self.picker = Picker::default();
                }
            }
        }
    }

    fn panels(&mut self, ctx: &mut Context, v: &mut View, open: &Open, screen: Rect) -> bool {
        let narrow = v.narrow;
        let app = v.app;
        let keys = app.settings.context_menu_shortcuts;
        let window = ctx.screen;
        let most = Picker::most(window);
        let lists = [false, true].map(|moving| self.picker.list_height(app, moving, window));
        let mut entries = open.entries.as_slice();
        let mut dimensions = size(ctx, narrow, keys, entries, true);
        let mut area = placement::root(open.at, dimensions, screen);
        let mut depth = 0;
        let mut inside = false;
        loop {
            inside |= ctx.input.pointer.is_some_and(|p| area.contains(p));
            let parent = self.path.get(depth).copied();
            let state = &mut self.panels[depth];
            let child = |i: usize, scroll: f32, ctx: &mut Context| {
                let Entry::Sub { entries: next, .. } = &entries[i] else { unreachable!() };
                let trigger = rect(
                    area.min.x + PAD,
                    area.min.y + PAD + row_top(entries, i) - scroll,
                    area.width() - 2. * PAD,
                    ROW,
                );
                let dimensions = match &next[..] {
                    [Entry::Destinations { moving, nested, .. }] => {
                        let out = if *nested { ROW } else { 0. };
                        vec2(250., (lists[usize::from(*moving)] + out).min(most) + 52.)
                    }
                    next => size(ctx, narrow, keys, next, false),
                };
                let bounds = placement::child(area, trigger, dimensions, window.shrink(12.));
                (next.as_slice(), trigger, dimensions, bounds)
            };
            let mut protected = false;
            if let Some(i) = parent {
                let (_, trigger, _, bounds) = child(i, state.scroll, ctx);
                protected =
                    state.protect(ctx, trigger, bounds) || ctx.input.pointer.is_some_and(|p| bounds.contains(p));
            }
            let id = Id::new(("context-menu", depth));
            let layer = ctx.layer(id, Order::Popup);
            let mut ui = Ui::new(ctx, layer, id, area);
            if let [Entry::Destinations { items, moving, nested }] = entries {
                surface(&mut ui, v, area, None);
                if self.picker.menu(&mut ui, v, area, items, (*moving, *nested)) {
                    return true;
                }
                break;
            }
            let layout = Layout { area, height: dimensions.y, active: parent.is_none(), root: depth == 0, protected };
            let before = state.scroll;
            let result = state.draw(&mut ui, v, entries, &layout);
            let selected = state.selected;
            let scroll = state.scroll;
            match result {
                Pick::Close => return true,
                Pick::Child(i, keyboard) if parent != Some(i) => {
                    self.path.truncate(depth);
                    self.panels.truncate(depth + 1);
                    self.path.push(i);
                    self.picker = Picker::default();
                    let mut level = Panel::default();
                    if keyboard {
                        let (children, ..) = child(i, scroll, ctx);
                        level.move_by(children, true);
                    }
                    self.panels.push(level);
                    ctx.request_repaint();
                }
                _ if parent.is_some() && (parent != selected || scroll != before) => {
                    self.path.truncate(depth);
                    self.panels.truncate(depth + 1);
                    self.picker = Picker::default();
                    ctx.request_repaint();
                }
                _ => {}
            }
            let Some(&i) = self.path.get(depth) else { break };
            let (next, _, size, bounds) = child(i, scroll, ctx);
            entries = next;
            dimensions = size;
            area = bounds;
            depth += 1;
        }
        ctx.time > open.since && !inside && (ctx.input.pressed || ctx.input.secondary_clicked)
    }

    pub fn draw(ctx: &mut Context, v: &mut View) {
        let Some(mut open) = v.local.menu.take() else { return };
        let id = Id::new("menu");
        let mut nav = std::mem::take(&mut v.local.menu_path);
        // Not under a held button: the row that is let go shall be the one that was pressed.
        if let Some(waits) = v.local.menu_waits.take_if(|_| !(ctx.input.down || ctx.input.released)) {
            let (waits, before) = waits.over(v, &mut open);
            if let Some(before) = before.filter(|_| nav.since == Some(open.since)) {
                nav.follow(&before, &open.entries);
            }
            v.local.menu_waits = waits;
        }
        if let Some(waits) = &v.local.menu_waits {
            v.actions.extend(waits.asks());
            ctx.request_repaint_after(std::time::Duration::from_secs(1));
        }
        let fresh = nav.since != Some(open.since);
        if fresh {
            nav = Navigation {
                since: Some(open.since),
                restore: opener(ctx),
                panels: vec![Panel::open(&open.entries, v)],
                ..Default::default()
            };
            ctx.set_focus(Some(id));
            // The key that opened the menu does not also choose the row that is checked.
            for key in [Key::Enter, Key::Space] {
                ctx.input.take_key(key);
            }
        }
        ctx.clear_focus_list();
        let tab = id.with("tab");
        let mut close = ctx.has_focus(tab);
        let mut by_key = close;
        if !fresh && (ctx.input.take_key(Key::Escape) || (!nav.picker.in_search(ctx) && ctx.input.take_key(Key::Left)))
        {
            close |= nav.close_child(ctx);
            by_key = close;
        }
        let screen = ctx.screen.shrink(10.);
        if !close && screen.is_positive() {
            close = nav.panels(ctx, v, &open, screen);
        }
        // The picker uses the focus list for arrows. Tab always leaves the whole stack.
        ctx.focusable(id);
        ctx.clear_focus_list();
        ctx.focusable(tab);
        if close {
            if ctx.has_focus(id) || ctx.has_focus(tab) {
                ctx.set_focus(None);
            }
            give_back(ctx, nav.restore, by_key);
            ctx.request_repaint();
        } else {
            v.local.menu = Some(open);
            v.local.menu_path = nav;
        }
    }
}
