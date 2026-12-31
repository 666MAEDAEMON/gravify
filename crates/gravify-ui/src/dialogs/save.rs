//! The sheet behind the check mark: every place a song can be in, changed together. Behavior:
//! docs/spec/add-to-playlist.md. It comes out of the sign that was clicked and goes back into it.

use crate::motion::{fade, transition, Curve, SHEET_CROSSING, SHEET_IN, SHEET_OUT, SHEET_REST, TOGGLE_MS};
use crate::theme::{radius, sheet::*, Text, COUNTER, DARK, ELEVATED, OVER_MEDIA, SHADOW, TINTED};
use crate::widgets::{self, Fill, Shape, Size};
use crate::words::{count, put, t};
use crate::{Icon, View};
use gravify_model::{Uri, UriKind};
use gravify_state::settings::Setting;
use gravify_state::store::{mark, Destination, DestinationOrder, Destinations, Listing};
use gravify_state::{Action, App, Change, Dialog, Query, View as State};
use rust_glass::accessibility::Role;
use rust_glass::input::Key;
use rust_glass::prelude::*;
use rust_glass::text::TextAlign;
use rust_glass::widgets::scroll::{restore_scroll_offset, scroll_metrics, RowHeights};
use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

type List = Listing<Option<Destination>, Destination>;

#[derive(Default)]
pub(crate) struct Sheet {
    item: Option<Uri>,
    /// The place of the sign at the opening. The sheet does not follow it.
    sign: Rect,
    restore: Option<Id>,
    search: String,
    field: Option<Id>,
    /// The sheet itself and the folders that are open beside it.
    levels: Vec<Level>,
    edits: Vec<(Destination, bool)>,
    /// Liked Songs or Your Episodes was switched.
    own: bool,
    /// The changes are on their way. The footer stays as it was while the sheet closes.
    sent: bool,
    /// How many playlists had the song when the sheet was opened.
    held: Option<usize>,
}

#[derive(Default)]
struct Level {
    folder: Option<(Uri, Arc<str>)>,
    /// The row of the folder.
    from: Rect,
    opener: Option<Id>,
    /// What the list shows until the answer to a new question is there.
    shown: Destinations,
    lines: Lines,
    heights: Option<RowHeights>,
    /// The folder under the pointer, or none, and since when.
    rest: Option<(Option<Uri>, f64)>,
    /// Opened with a key while the pointer was here. Until it moves it does not count.
    pointer: Option<Vec2>,
    area: Rect,
}

/// What stands where in the list. It stays as it is while the sheet is open, whatever is chosen.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Lines {
    /// Places at the beginning that have the song.
    held: usize,
    rest: usize,
    /// Liked Songs or Your Episodes is shown, and has the song.
    own: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Line {
    SavedIn,
    Own,
    Place(usize),
    Order,
    End,
}

impl Lines {
    fn saved(&self) -> usize {
        self.held + usize::from(self.own == Some(true))
    }

    fn len(&self) -> usize {
        let places = self.held + self.rest + usize::from(self.own.is_some());
        if places == 0 {
            return 0;
        }
        places + usize::from(self.saved() > 0) + 2
    }

    fn at(&self, i: usize) -> Line {
        let saved = self.saved();
        let mut i = i;
        if saved > 0 {
            if i == 0 {
                return Line::SavedIn;
            }
            i -= 1;
            if i < saved {
                let own = usize::from(self.own == Some(true));
                return if i < own { Line::Own } else { Line::Place(i - own) };
            }
            i -= saved;
        }
        if i == 0 {
            return Line::Order;
        }
        i -= 1;
        if self.own == Some(false) {
            if i == 0 {
                return Line::Own;
            }
            i -= 1;
        }
        if i < self.rest {
            Line::Place(self.held + i)
        } else {
            Line::End
        }
    }

    fn heights(&self) -> RowHeights {
        RowHeights::new((0..self.len()).map(|i| match self.at(i) {
            Line::SavedIn | Line::Order => LABEL,
            Line::Own | Line::Place(_) => ROW,
            Line::End => GAP,
        }))
    }
}

/// What a level asks of the sheet.
enum Did {
    Toggle(Destination),
    ToggleOwn,
    Open(Destination, Rect, Id, bool),
    CloseDeeper,
    Back,
    NewPlaylist,
    Order,
    Cancel,
    Done,
}

impl Sheet {
    fn is_dirty(&self) -> bool {
        self.own || !self.edits.is_empty()
    }

    fn toggle(&mut self, place: Destination) {
        if let Some(i) = self.edits.iter().position(|(p, _)| p.uri == place.uri) {
            self.edits.remove(i);
        } else {
            let to = !place.holds;
            self.edits.push((place, to));
        }
    }

    /// All changes as one.
    fn change(&mut self, app: &App) -> Option<Change> {
        let item = self.item.clone().filter(|_| self.is_dirty())?;
        let saved = std::mem::take(&mut self.own).then(|| app.store.saved.get(&item) != Some(true));
        let of = |to: bool| self.edits.iter().filter(|(_, on)| *on == to).map(|(p, _)| p.clone()).collect();
        let (add, remove): (Arc<[Destination]>, Arc<[Destination]>) = (of(true), of(false));
        self.edits.clear();
        self.sent = true;
        let was = app.store.is_placed(&item);
        let is = self.held.map_or(was || !add.is_empty(), |held| held + add.len() > remove.len());
        Some(Change::Curate { item, saved, add, remove, placed: [was, is] })
    }

    pub fn draw(&mut self, ctx: &mut Context, v: &mut View) {
        let wanted = match &v.app.dialog {
            Some(Dialog::Curate(uri)) => Some(uri.clone()),
            _ => None,
        };
        let id = Id::new("save sheet");
        if let Some(uri) = wanted.as_ref().filter(|u| self.item.as_ref() != Some(u)) {
            let asked = v.local.overlay.anchor.take();
            let pointer = ctx.input.pointer.unwrap_or(ctx.screen.center());
            let sign = v.local.signs.place(uri).or(asked).unwrap_or(Rect::from_center_size(pointer, Vec2::ZERO));
            let restore = if self.item.is_some() { self.restore } else { ctx.key_focus() };
            *self = Self { item: Some(uri.clone()), sign, restore, levels: vec![Level::default()], ..Self::default() };
            fade(ctx, id, false, 0., Curve::LINEAR);
            ctx.set_focus(None);
        }
        let Some(item) = self.item.clone() else { return };
        let open = wanted.is_some();
        let (ms, curve) = if open { SHEET_IN } else { SHEET_OUT };
        let shown = fade(ctx, id, open, ms, curve);
        if !open && shown <= 0. {
            ctx.set_focus(self.restore);
            *self = Self::default();
            return;
        }
        let escape = open && ctx.input.take_key(Key::Escape);
        if open {
            ctx.clear_focus_list();
        }
        let screen = ctx.screen;
        let layer = ctx.layer(id, Order::Modal);
        let mut ui = Ui::new(ctx, layer, id, screen);
        ui.enabled = open;
        if open {
            ui.interact(id.with("backdrop"), screen, Sense::Click);
        }
        let outside = ui.ctx.pressable_at_pointer() != Some(Order::Toast)
            && ui.ctx.input.pressed
            && ui.ctx.input.pointer.is_some_and(|p| !self.levels.iter().any(|l| l.area.contains(p)));
        let mut close = outside && !self.is_dirty();
        if escape {
            if !self.search.is_empty() {
                self.search.clear();
            } else if self.levels.len() > 1 {
                self.back(ui.ctx);
            } else {
                close = true;
            }
        }
        // Arrows go through the list, also from the field.
        let step = i32::from(ui.ctx.input.take_key(Key::Down)) - i32::from(ui.ctx.input.take_key(Key::Up));
        let mut depth = 0;
        while depth < self.levels.len() {
            let mut level = std::mem::take(&mut self.levels[depth]);
            let did = if depth == 0 {
                self.level(&mut ui, v, &item, &mut level, depth, shown)
            } else {
                // The keyboard stays in the folder that is open.
                if open && depth + 1 == self.levels.len() && level.pointer.is_some() {
                    ui.ctx.clear_focus_list();
                }
                let key = id.with((depth, level.folder.as_ref().map(|(u, _)| u)));
                let layer = ui.ctx.layer(key, Order::Modal);
                let mut ui = Ui::new(ui.ctx, layer, key, screen);
                ui.enabled = open;
                if level.area == Rect::default() {
                    fade(ui.ctx, key, false, 0., Curve::LINEAR);
                }
                let shown = fade(ui.ctx, key, true, SHEET_IN.0, SHEET_IN.1).min(shown);
                self.level(&mut ui, v, &item, &mut level, depth, shown)
            };
            self.levels[depth] = level;
            for did in did.into_iter().filter(|_| open) {
                ui.ctx.request_repaint();
                match did {
                    Did::Toggle(place) => self.toggle(place),
                    Did::ToggleOwn => self.own ^= true,
                    Did::Open(place, from, opener, by_key) => {
                        self.levels.truncate(depth + 1);
                        let pointer = ui.ctx.input.pointer;
                        self.levels[depth].pointer = pointer.filter(|_| by_key);
                        let folder = Some((place.uri, place.name));
                        // Off the window when there is no pointer: the level has the keyboard either way.
                        let pointer = by_key.then(|| pointer.unwrap_or(Vec2::splat(-1.)));
                        self.levels.push(Level { folder, from, opener: Some(opener), pointer, ..Level::default() });
                    }
                    Did::CloseDeeper => self.levels.truncate(depth + 1),
                    Did::Back => self.back(ui.ctx),
                    Did::NewPlaylist => {
                        if let Some(change) = self.change(v.app) {
                            v.act(Action::Do(change));
                        }
                        let folder = self.levels.get(depth).and_then(|l| l.folder.as_ref()).map(|(uri, _)| uri.clone());
                        v.act(crate::menus::new_playlist(v.app, folder, [item.clone()].into()));
                        close = true;
                    }
                    Did::Order => v.act(Action::Set(Setting::SaveOrder(v.app.settings.save_order.next()))),
                    Did::Cancel => close = true,
                    Did::Done => {
                        if let Some(change) = self.change(v.app) {
                            v.act(Action::Do(change));
                        }
                        close = true;
                    }
                }
            }
            depth += 1;
        }
        if step != 0 && open {
            ui.ctx.step_focus(step);
        }
        if close && open {
            v.act(Action::ShowDialog(None));
        }
    }

    /// Closes the deepest folder.
    fn back(&mut self, ctx: &mut Context) {
        if self.levels.len() > 1 {
            if let Some(id) = self.levels.pop().and_then(|l| l.opener) {
                ctx.focus_with_keys(id);
            }
            if let Some(parent) = self.levels.last_mut() {
                (parent.rest, parent.pointer) = (None, ctx.input.pointer);
            }
        }
    }

    /// The question of a level, and what is known of the answer.
    fn list<'a>(&mut self, ctx: &Context, v: &mut View<'a>, item: &Uri, level: &mut Level) -> Option<State<'a, List>> {
        let app = v.app;
        let query = Destinations {
            item: Some(item.clone()),
            folder: level.folder.as_ref().map(|(uri, _)| uri.clone()),
            search: if level.folder.is_none() { self.search.trim().into() } else { "".into() },
            order: app.settings.save_order,
            ..Destinations::default()
        };
        let fresh = level.shown.item.is_none();
        let mut state = app.store.destinations.view(&query);
        // Asked once. An answer that comes later must not move rows under the pointer.
        if fresh || !matches!(state, State::Ready(_)) {
            v.act(Action::Want(Query::Destinations(query.clone(), 0)));
        }
        if query != level.shown {
            if fresh || matches!(state, State::Ready(_)) {
                if !fresh {
                    level.heights = None;
                }
                level.shown = query;
            } else if matches!(state, State::Waiting) {
                state = app.store.destinations.view(&level.shown);
            }
        }
        if let State::Ready(list) = &state {
            let total = list.rows.len();
            let known = level.lines.held + level.lines.rest;
            if level.heights.is_none() || known != total {
                let held = list.rows.loaded().take_while(|(i, p)| p.holds && *i < MOST_HELD).count();
                if level.folder.is_none() && self.search.is_empty() && self.held.is_none() {
                    self.held = Some(list.rows.loaded().filter(|(_, p)| p.holds).count());
                }
                let name = own_name(item).to_lowercase();
                let own = level.folder.is_none() && name.contains(&self.search.trim().to_lowercase());
                // What was chosen and not saved yet does not move the row.
                let own = own.then(|| app.store.saved.get(item) == Some(true));
                level.lines = Lines { held, rest: total - held, own };
                level.heights = Some(level.lines.heights());
            }
        }
        let _ = ctx;
        Some(state)
    }

    fn level(
        &mut self,
        ui: &mut Ui,
        v: &mut View,
        item: &Uri,
        level: &mut Level,
        depth: usize,
        shown: f32,
    ) -> Vec<Did> {
        let mut did = Vec::new();
        let screen = ui.ctx.screen;
        let root = depth == 0;
        let small = screen.height() < SMALL_WINDOW;
        let words: Vec<String> = self.search.split_whitespace().map(str::to_lowercase).collect();
        let search_before = self.search.clone();
        let state = self.list(ui.ctx, v, item, level);
        let ready = matches!(state, Some(State::Ready(_)));
        let empty = ready && level.lines.len() == 0;

        // The box.
        let room = room(screen);
        let over = !root && lies_over(self.levels[depth - 1].area, room);
        let head = if small && root { SIDE } else { TITLE };
        let find = if root { FIND + 4. } else { 0. };
        let new = if small { 4. } else { NEW + LINE };
        let foot = if root || over { FOOT } else { 0. };
        let fixed = head + find + new + foot;
        let content = level.heights.as_ref().filter(|_| ready).map_or(LOADING as f32 * ROW, RowHeights::total);
        let wanted = if empty && root { NOTHING } else { (fixed + content).min(TALLEST) };
        let id = ui.id;
        let wanted = transition(
            ui.ctx,
            id.with("height"),
            wanted,
            if level.area == Rect::default() { 0. } else { 120. },
            Curve::EASE_OUT,
        );
        let size = vec2(WIDTH.min(room.width()), wanted);
        let (area, corner) = if root {
            beside(self.sign, size, room)
        } else {
            next_to(self.levels[depth - 1].area, level.from, size, room)
        };
        level.area = area;
        let seen = grow(area, corner, shown);
        // While it closes it takes no input, and what takes none is drawn with less than half the opacity.
        ui.opacity = (shown * 2.).min(1.) / if ui.enabled { 1. } else { Ui::DISABLED };
        let round = Corner::Circular(*radius::PANEL);
        ui.painter().shadow(seen.translate(vec2(0., 16.)), round, 24., *SHADOW);
        ui.painter().shadow(seen.translate(vec2(0., 6.)), round, 8., OVER_MEDIA.base.fade(0.4));
        ui.painter().fill(seen, round, ELEVATED.base);
        ui.interact(id.with("surface"), area, Sense::Hover);
        v.mark(ui, if root { "curation-popover" } else { "curation-folder" }, area);
        let (clip, mask) = (ui.clip, ui.mask);
        ui.clip = clip.intersect(seen);
        if shown < 1. {
            ui.mask = ui.painter().add_mask(seen, round, false, Default::default());
        }

        // Title, field and the row for a new playlist.
        let mut y = area.min.y + head;
        if !(small && root) {
            let name = level.folder.as_ref().map_or(t("Add to playlist"), |(_, name)| name);
            let mut x = area.min.x + 20.;
            if over {
                let at = vec2(x + 4., y - head / 2.);
                if widgets::icon_button(ui, v, "back", at, Icon::ChevronLeft, 16., false, true, t("Back")).clicked {
                    did.push(Did::Back);
                }
                x += 24.;
            }
            let plus = if small { 36. } else { 0. };
            let text = v.fit(ui, name, Text::MarginalBold, area.max.x - 20. - plus - x);
            ui.painter().text(vec2(x, y - (head + text.size.y) / 2.), &text, DARK.text);
        }
        if root {
            let mut place = rect(area.min.x + SIDE, y, area.width() - 2. * SIDE, FIND);
            if small {
                place.max.x -= 36.;
            }
            let hint = t("Find a playlist");
            let r = widgets::field(ui, v, "find", place, &mut self.search, hint, widgets::Field::FilterWithClear);
            v.mark(ui, "Find a playlist", place);
            if let Some((end, _)) = self.search.char_indices().nth(MOST_LETTERS) {
                self.search.truncate(end);
            }
            if self.field.replace(r.id).is_none() {
                ui.ctx.set_focus(Some(r.id));
            }
            y += find;
        }
        if self.search != search_before && root {
            did.push(Did::CloseDeeper);
            ui.in_rect("list", area, |ui| restore_scroll_offset(ui, "places", Vec2::ZERO));
        }
        if small {
            let at = vec2(area.max.x - SIDE - 14., area.min.y + head + if root { FIND / 2. } else { -head / 2. });
            let r = widgets::icon_button(ui, v, "new", at, Icon::Plus, 16., false, true, t("New playlist"));
            v.mark(ui, "New playlist", r.rect);
            if r.clicked {
                did.push(Did::NewPlaylist);
            }
            y += new;
        } else {
            let row = rect(area.min.x + SIDE, y, area.width() - 2. * SIDE, NEW);
            let r = pressable(ui, (id, id.with("new playlist")), row, t("New playlist"), Role::Button);
            ui.painter().icon(vec2(row.min.x + GAP + 8., row.center().y), 16., Icon::Plus, DARK.text);
            let text = v.text(ui, t("New playlist"), Text::Body);
            ui.painter().text(vec2(row.min.x + GAP + 28., row.center().y - text.size.y / 2.), &text, DARK.text);
            v.mark(ui, "New playlist", row);
            if r.clicked {
                did.push(Did::NewPlaylist);
            }
            y += NEW;
            if !empty {
                ui.painter().fill(rect(row.min.x + GAP, y + GAP, row.width() - 2. * GAP, 1.), 0., TINTED.base);
            }
            y += LINE;
        }

        // The list.
        let view = rect(area.min.x, y, area.width(), (area.max.y - foot - y).max(0.));
        match state {
            Some(State::Ready(list)) if !empty => {
                self.places(ui, v, item, level, list, (view, depth), &words, &mut did);
            }
            Some(State::Ready(_)) => nothing(ui, v, view, self.search.trim()),
            Some(State::Failed(_)) => {
                let text = v.text(ui, t("Something went wrong. Please try again."), Text::Small);
                let at = view.center() - vec2(text.size.x / 2., 28.);
                ui.painter().text(at, &text, DARK.subdued);
                let wide = v.text(ui, t("Try again"), Text::SmallBold).size.x + 32.;
                let at = vec2(view.center().x - wide / 2., view.center().y + 4.);
                let r = widgets::button(ui, v, "again", at, t("Try again"), Fill::White, Size::Small);
                v.mark(ui, "Try again", r.rect);
                if r.clicked {
                    v.act(Action::TryAgain);
                }
            }
            _ => {
                let before = ui.clip;
                ui.clip = before.intersect(view);
                for i in 0..LOADING {
                    let row = rect(
                        view.min.x + SIDE + GAP,
                        view.min.y + i as f32 * ROW + GAP,
                        view.width() - 2. * (SIDE + GAP),
                        COVER,
                    );
                    let x = row.min.x + COVER + SIDE;
                    widgets::skeleton(ui, Rect::from_min_size(row.min, Vec2::splat(COVER)), *radius::BASE);
                    widgets::skeleton(ui, rect(x, row.min.y + 4., 120., 14.), *radius::BASE);
                    widgets::skeleton(ui, rect(x, row.min.y + 24., 64., 11.), *radius::BASE);
                }
                ui.clip = before;
                v.mark(ui, "loading", view);
            }
        }
        if root || over {
            self.footer(ui, v, area, &mut did);
        }
        (ui.clip, ui.mask) = (clip, mask);
        did
    }

    fn footer(&self, ui: &mut Ui, v: &mut View, area: Rect, did: &mut Vec<Did>) {
        let y = area.max.y - FOOT / 2. - Size::Small.height() / 2.;
        let mut x = area.max.x - 24.;
        let mut button = |ui: &mut Ui, v: &mut View, label: &'static str, fill, side: f32| {
            x -= v.text(ui, t(label), Text::SmallBold).size.x + 2. * side;
            let r = widgets::button(ui, v, label, vec2(x, y), t(label), fill, Size::Small);
            v.mark(ui, label, r.rect);
            x -= 16.;
            r.clicked
        };
        let dirty = self.is_dirty() || self.sent;
        // The buttons keep their look on the way out, and catch the second click of a double click.
        let (enabled, opacity) = (ui.enabled, ui.opacity);
        if !enabled {
            (ui.enabled, ui.opacity) = (true, opacity * Ui::DISABLED);
        }
        // Done appears where Cancel was.
        if dirty && button(ui, v, "Done", Fill::White, 16.) {
            did.push(Did::Done);
        }
        if button(ui, v, "Cancel", Fill::Plain, 0.) {
            did.push(Did::Cancel);
        }
        (ui.enabled, ui.opacity) = (enabled, opacity);
    }

    #[allow(clippy::too_many_arguments)]
    fn places(
        &self,
        ui: &mut Ui,
        v: &mut View,
        item: &Uri,
        level: &mut Level,
        list: &List,
        (view, depth): (Rect, usize),
        words: &[String],
        did: &mut Vec<Did>,
    ) {
        let Some(heights) = &level.heights else { return };
        let lines = level.lines;
        let deeper = self.levels.get(depth + 1).and_then(|l| l.folder.as_ref()).map(|(uri, _)| uri);
        let moved = level.pointer.is_none_or(|p| ui.ctx.input.pointer != Some(p));
        let mut over = None;
        let metrics = ui.in_rect("list", view, |ui| {
            ui.spacing = 0.;
            ScrollArea::new().id("places").show_variable_rows(ui, heights, |ui, visible| {
                let mut places = visible.clone().filter_map(|i| match lines.at(i) {
                    Line::Place(i) => Some(i),
                    _ => None,
                });
                if let (Some(first), Some(last)) = (places.clone().next(), places.next_back()) {
                    v.act(Action::WantRows(Query::Destinations(level.shown.clone(), 0), first..last + 1));
                }
                for i in visible {
                    let line = lines.at(i);
                    let r = ui.allocate(vec2(view.width(), heights.height(i)));
                    let row = rect(r.min.x + SIDE, r.min.y, r.width() - 2. * SIDE, r.height());
                    match line {
                        Line::End => {}
                        Line::SavedIn => {
                            let text = v.text(ui, t("Saved in"), Text::SmallBold);
                            ui.painter().text(row.min + vec2(GAP, 12.), &text, DARK.subdued);
                            v.mark(ui, "Saved in", row);
                        }
                        Line::Order => {
                            if order(ui, v, row, level.shown.order) {
                                did.push(Did::Order);
                            }
                        }
                        Line::Own => {
                            let saved = v.app.store.saved.get(item) == Some(true);
                            let mut place = list.info.clone().unwrap_or_default();
                            place.name = own_name(item).into();
                            if list.info.is_none() {
                                let episode = item.kind() == UriKind::Episode;
                                place.uri = if episode { Uri::your_episodes() } else { Uri::liked_songs() };
                            }
                            if entry(ui, v, row, &place, Some(saved ^ self.own), words).clicked {
                                did.push(Did::ToggleOwn);
                            }
                        }
                        Line::Place(i) => {
                            let Some(place) = list.rows.get(i) else {
                                let at = rect(row.min.x + GAP, row.min.y + GAP, COVER, COVER);
                                widgets::skeleton(ui, at, *radius::BASE);
                                continue;
                            };
                            let folder = place.uri.kind() == UriKind::Folder;
                            let changed = self.edits.iter().any(|(p, _)| p.uri == place.uri);
                            let on = (!folder).then_some(place.holds ^ changed);
                            let r = entry(ui, v, row, place, on, words);
                            let focused = ui.ctx.has_focus(r.id);
                            if r.hovered && moved {
                                over = Some((folder.then_some(place), row, r.id));
                            }
                            if deeper == Some(&place.uri) && !r.hovered {
                                ui.painter().fill(row, *radius::PANEL, TINTED.base.fade(0.6));
                            }
                            if !folder {
                                if r.clicked {
                                    did.push(Did::Toggle(place.clone()));
                                }
                            } else if focused && ui.ctx.input.take_key(Key::Right) {
                                did.push(Did::Open(place.clone(), row, r.id, true));
                            } else if r.clicked && deeper != Some(&place.uri) {
                                did.push(Did::Open(place.clone(), row, r.id, ui.ctx.shows_focus(r.id)));
                            }
                            if depth > 0 && focused && ui.ctx.input.take_key(Key::Left) {
                                did.push(Did::Back);
                            }
                        }
                    }
                }
            });
            scroll_metrics(ui, "places")
        });
        // What is scrolled away disappears in a shade at both ends.
        let more = metrics.content.y - metrics.viewport.y - metrics.position.y;
        for (hidden, y, dark) in [(metrics.position.y, view.min.y, [1., 0.]), (more, view.max.y - SHADE, [0., 1.])] {
            let part = (hidden / SHADE).clamp(0., 1.);
            if part > 0. && metrics.viewport.y > 0. {
                let [from, to] = dark.map(|d| OVER_MEDIA.base.fade(0.3 * part * d));
                ui.painter().gradient(rect(view.min.x, y, view.width(), SHADE), 0., from, to, vec2(0., 1.));
            }
        }
        // A folder opens when the pointer rests on it. On the way to an open one the pointer may cross other rows.
        let Some((folder, row, id)) = over else {
            level.rest = None;
            return;
        };
        level.pointer = None;
        let now = ui.ctx.time;
        let target = folder.map(|f| f.uri.clone());
        if level.rest.as_ref().is_none_or(|(last, _)| *last != target) {
            level.rest = Some((target.clone(), now));
        }
        if target.as_ref() == deeper || !ui.enabled {
            return;
        }
        let since = level.rest.as_ref().map_or(now, |(_, since)| *since);
        let left = since + if deeper.is_some() { SHEET_CROSSING } else { SHEET_REST } - now;
        if left > 0. {
            ui.ctx.request_repaint_after(Duration::from_secs_f64(left));
        } else if let Some(folder) = folder {
            // Where the folder would lie over the list it takes a click.
            if !lies_over(level.area, room(ui.ctx.screen)) {
                did.push(Did::Open(folder.clone(), row, id, false));
            }
        } else {
            did.push(Did::CloseDeeper);
        }
    }
}

fn own_name(item: &Uri) -> &'static str {
    t(if item.kind() == UriKind::Episode { "Your Episodes" } else { "Liked Songs" })
}

/// Below the sign and in line with its left edge, or above it when there is more room. Also the corner next to the sign.
fn beside(sign: Rect, size: Vec2, room: Rect) -> (Rect, Vec2) {
    let (below, above) = (room.max.y - sign.max.y - GAP, sign.min.y - GAP - room.min.y);
    let up = below < size.y && above > below;
    // In a low window the list gets shorter, down to a few rows. After that the sheet moves beside the sign.
    let height = size.y.min(below.max(above).max(LOWEST)).min(room.height());
    let y = if up { sign.min.y - GAP - height } else { sign.max.y + GAP };
    let mut area = rect(sign.min.x, y, size.x, height).clamp_inside(room);
    if area.intersects(&sign) {
        let places = [sign.max.x + GAP, sign.min.x - GAP - size.x];
        if let Some(x) = places.into_iter().find(|x| *x >= room.min.x && x + size.x <= room.max.x) {
            area = area.translate(vec2(x - area.min.x, 0.));
        }
    }
    let x = ((sign.center().x - area.min.x) / area.width()).clamp(0., 1.);
    (area, vec2(x, if up { 1. } else { 0. }))
}

/// Where the boxes may be.
fn room(screen: Rect) -> Rect {
    screen.shrink(if screen.height() < SMALL_WINDOW { 4. } else { EDGE })
}

/// Neither side of the box has room for the box of a folder.
fn lies_over(parent: Rect, room: Rect) -> bool {
    parent.max.x + 4. + WIDTH > room.max.x && parent.min.x - 4. - WIDTH < room.min.x
}

/// The box of a folder: at the right of its row, else at the left, else over the box it came from.
fn next_to(parent: Rect, row: Rect, size: Vec2, room: Rect) -> (Rect, Vec2) {
    let y = row.min.y - TITLE / 2.;
    let height = size.y.min(room.height());
    for (x, corner) in [(parent.max.x + 4., 0.), (parent.min.x - 4. - size.x, 1.)] {
        if x >= room.min.x && x + size.x <= room.max.x {
            let area = rect(x, y, size.x, height).clamp_inside(room);
            let from = ((row.center().y - area.min.y) / area.height()).clamp(0., 1.);
            return (area, vec2(corner, from));
        }
    }
    (parent, vec2(1., 0.5))
}

/// The part of the box that is there on the way.
fn grow(area: Rect, corner: Vec2, part: f32) -> Rect {
    if part >= 1. {
        return area;
    }
    let size = vec2(area.width() * (0.84 + 0.16 * part), area.height() * (0.4 + 0.6 * part));
    let rest = area.size() - size;
    Rect::from_min_size(area.min + vec2(rest.x * corner.x, rest.y * corner.y), size)
}

/// A row of `list`, which has one highlight for all of them.
fn pressable(ui: &mut Ui, (list, id): (Id, Id), area: Rect, label: &str, role: Role) -> Response {
    ui.focusable(id);
    let r = ui.interact(id, area, Sense::Click);
    if let Some(node) = ui.access(id, role, area) {
        node.label(label);
    }
    let ground = if r.held { TINTED.press } else { TINTED.base };
    crate::hover::row(ui, list, area, r.hovered || r.held, *radius::PANEL, ground);
    if r.hovered {
        ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
    }
    if ui.ctx.shows_focus(id) {
        ui.painter().stroke(area.shrink(1.), *radius::PANEL, 2., DARK.text);
    }
    r
}

/// The name of the order. A click goes on to the next one.
fn order(ui: &mut Ui, v: &mut View, row: Rect, now: DestinationOrder) -> bool {
    let label = t(match now {
        DestinationOrder::Updated => "Recently updated",
        DestinationOrder::Added => "Recently added",
        DestinationOrder::Alphabetical => "Alphabetical",
        DestinationOrder::Recents => "Recents",
    });
    let text = v.text(ui, label, Text::SmallBold);
    let id = ui.make_id("order");
    ui.focusable(id);
    let area = rect(row.min.x, row.min.y + 6., text.size.x + 40., row.height() - 8.);
    let r = ui.interact(id, area, Sense::Click);
    if let Some(node) = ui.access(id, Role::Button, area) {
        node.label(label);
    }
    let color = if r.hovered { DARK.text } else { DARK.subdued };
    let at = row.min + vec2(GAP, 12.);
    ui.painter().text(at, &text, color);
    ui.painter().icon(vec2(at.x + text.size.x + 14., at.y + text.size.y / 2.), 16., Icon::Sort, color);
    if ui.ctx.shows_focus(id) {
        ui.painter().stroke(area, *radius::BASE, 2., DARK.text);
    }
    if r.hovered {
        ui.ctx.cursor = rust_glass::context::Cursor::Pointer;
    }
    v.mark(ui, "sort-order", area);
    r.clicked
}

fn entry(ui: &mut Ui, v: &mut View, row: Rect, place: &Destination, on: Option<bool>, words: &[String]) -> Response {
    // The place in the account, not on the screen: the focus stays on the row while the list scrolls.
    let id = ui.make_id(mark(&place.uri));
    let list = ui.make_id("rows");
    let r = pressable(ui, (list, id), row, &place.name, if on.is_some() { Role::CheckBox } else { Role::MenuItem });
    if let Some(node) = ui.ctx.access_edit(id) {
        node.selected = on;
    }
    let cover = Rect::from_min_size(row.min + Vec2::splat(GAP), Vec2::splat(COVER));
    let blank = widgets::Blank::of(&place.uri, place.uri.kind());
    widgets::picture(ui, v, cover, &place.images, blank, Shape::Square(*radius::BASE));
    let sign = vec2(row.max.x - GAP - 8., row.center().y);
    match on {
        Some(on) => {
            let at = fade(ui.ctx, id.with("on"), on, TOGGLE_MS * 1.6, Curve::LINEAR);
            widgets::check(&mut ui.painter(), sign, at);
        }
        None => ui.painter().icon(sign, 16., Icon::Submenu, DARK.subdued),
    }
    let x = cover.max.x + SIDE;
    let width = sign.x - 8. - SIDE - x;
    let name = v.fit(ui, &place.name, Text::Body, width);
    let under = below(v.app, place);
    let line = v.fit(ui, &under, Text::Marginal, width);
    let top = row.center().y - (name.size.y + line.size.y) / 2.;
    for part in found(&place.name, words) {
        let to = |ui: &mut Ui, end: usize| v.text(ui, &place.name[..end], Text::Body).size.x.min(name.size.x);
        let (from, end) = (to(ui, part.start), to(ui, part.end));
        ui.painter().fill(rect(x + from, top, end - from, name.size.y), *radius::BASE, COUNTER);
    }
    ui.painter().text(vec2(x, top), &name, DARK.text);
    let (mut x, y) = (x, top + name.size.y);
    let middle = y + line.size.y / 2.;
    if place.pinned {
        ui.painter().icon(vec2(x + 6., middle), 12., Icon::Pin, *crate::theme::GREEN);
        x += 16.;
    }
    if let Some(from) = &place.from {
        ui.painter().icon(vec2(x + 6., middle), 12., Icon::Folder, DARK.subdued);
        x += 16.;
        let text = v.fit(ui, &format!("{from} • {under}"), Text::Marginal, sign.x - 8. - SIDE - x);
        ui.painter().text(vec2(x, y), &text, DARK.subdued);
    } else {
        ui.painter().text(vec2(x, y), &line, DARK.subdued);
    }
    v.mark(ui, "playlist-destination", row);
    v.mark(ui, &*place.name, row);
    r
}

/// The second line of a row.
fn below(app: &App, place: &Destination) -> String {
    if place.uri.is_your_episodes() {
        return t("Saved episodes").into();
    }
    if place.uri.kind() != UriKind::Folder {
        let liked = place.uri.is_liked_songs().then(|| app.store.liked_songs()).flatten();
        return liked.or(place.songs).map(|n| count("{0} song", "{0} songs", n)).unwrap_or_default();
    }
    let (folders, playlists) = place.inside;
    let folders = (folders > 0).then(|| count("{0} folder", "{0} folders", folders as u64));
    let playlists =
        (playlists > 0 || folders.is_none()).then(|| count("{0} playlist", "{0} playlists", playlists as u64));
    folders.into_iter().chain(playlists).collect::<Vec<_>>().join(" • ")
}

/// Where the words of the search begin a word of `name`.
fn found(name: &str, words: &[String]) -> Vec<Range<usize>> {
    let mut parts: Vec<Range<usize>> = Vec::new();
    let mut inside = false;
    for (start, c) in name.char_indices() {
        let begins = c.is_alphanumeric() && !std::mem::replace(&mut inside, c.is_alphanumeric());
        inside = c.is_alphanumeric();
        if !begins || parts.last().is_some_and(|p| p.end > start) {
            continue;
        }
        let longest = words.iter().filter_map(|word| {
            let mut wanted = word.chars();
            let mut end = start;
            for (at, c) in name[start..].char_indices() {
                if wanted.as_str().is_empty() {
                    break;
                }
                if !c.to_lowercase().all(|c| wanted.next() == Some(c)) {
                    return None;
                }
                end = start + at + c.len_utf8();
            }
            wanted.as_str().is_empty().then_some(end)
        });
        if let Some(end) = longest.max().filter(|end| *end > start) {
            parts.push(start..end);
        }
    }
    parts
}

fn nothing(ui: &mut Ui, v: &mut View, area: Rect, search: &str) {
    let width = area.width() - 48.;
    let style = |of: Text| of.style(v.narrow).wrap(width).align(TextAlign::Center);
    let (title, hint) = if search.is_empty() {
        (t("No playlists in this folder").to_string(), None)
    } else {
        let hint = t("Try searching again using a different spelling or keyword.");
        (put("No results found for “{0}”", search), Some(ui.layout_text(hint, &style(Text::Small))))
    };
    let title = ui.layout_text(&title, &style(Text::BodyBold));
    let height = title.size.y + hint.as_ref().map_or(0., |h| h.size.y + 12.);
    let mut at = vec2(area.min.x + 24., area.center().y - height / 2.);
    ui.painter().text(at, &title, DARK.text);
    at.y += title.size.y + 12.;
    if let Some(hint) = hint {
        ui.painter().text(at, &hint, DARK.text);
    }
    v.mark(ui, "no-results", area);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_own_place_is_first_in_its_part() {
        let all = |lines: Lines| (0..lines.len()).map(|i| lines.at(i)).collect::<Vec<_>>();
        use Line::*;
        let lines = Lines { held: 2, rest: 1, own: Some(true) };
        assert_eq!(all(lines), [SavedIn, Own, Place(0), Place(1), Order, Place(2), End]);
        let lines = Lines { held: 1, rest: 1, own: Some(false) };
        assert_eq!(all(lines), [SavedIn, Place(0), Order, Own, Place(1), End]);
        assert_eq!(all(Lines { held: 0, rest: 1, own: None }), [Order, Place(0), End]);
        assert!(all(Lines::default()).is_empty());
    }

    #[test]
    fn the_sheet_opens_where_there_is_room_and_stays_in_the_window() {
        let room = rect(0., 0., 800., 600.).shrink(EDGE);
        let size = vec2(WIDTH, TALLEST);
        let (area, corner) = beside(rect(300., 560., 16., 32.), size, room);
        assert!(area.max.y == 552. && area.min.x == 300. && corner.y == 1., "{area:?}");
        let (area, corner) = beside(rect(760., 20., 16., 16.), size, room);
        assert!(area.min.y == 44. && area.max.x == 790. && corner.y == 0., "{area:?}");
        // In the middle neither side has room for some rows. It stands beside the sign, which stays free.
        let (area, _) = beside(rect(300., 290., 16., 16.), size, room);
        assert!(room.contains(area.min) && area.max.y <= room.max.y && area.height() >= LOWEST, "{area:?}");
        assert!(area.min.x == 324., "{area:?}");
        let (area, _) = beside(rect(760., 290., 16., 16.), size, room);
        assert!(area.max.x == 752. && area.height() >= LOWEST, "{area:?}");
        let small = rect(0., 0., 300., 300.).shrink(4.);
        let (area, _) = beside(rect(270., 200., 32., 32.), vec2(WIDTH, 292.), small);
        assert!(area.min.y >= 4. && area.max.y <= 296., "{area:?}");
    }

    #[test]
    fn a_folder_opens_beside_the_sheet_or_over_it() {
        let size = vec2(WIDTH, 300.);
        let parent = rect(100., 50., WIDTH, 400.);
        let row = rect(112., 300., 268., 56.);
        let room = rect(0., 0., 800., 600.).shrink(EDGE);
        assert!(next_to(parent, row, size, room).0.min.x > parent.max.x && !lies_over(parent, room));
        let right = parent.translate(vec2(380., 0.));
        assert!(next_to(right, row, size, room).0.max.x < 480. && !lies_over(right, room));
        let narrow = rect(90., 0., 320., 600.);
        assert!(next_to(parent, row, size, narrow).0 == parent && lies_over(parent, narrow));
    }

    #[test]
    fn the_box_grows_out_of_its_corner() {
        let area = rect(100., 100., 200., 300.);
        assert_eq!(grow(area, vec2(0., 1.), 1.), area);
        let start = grow(area, vec2(0., 1.), 0.);
        assert!(start.min.x == 100. && (start.max.y - 400.).abs() < 1e-3 && start.height() < 150.);
    }

    #[test]
    fn found_letters_are_at_the_beginning_of_words() {
        let of = |name: &str, search: &str| {
            let words: Vec<String> = search.split_whitespace().map(str::to_lowercase).collect();
            found(name, &words).into_iter().map(|r| name[r].to_string()).collect::<Vec<_>>()
        };
        assert_eq!(of("Long Way Home", "wa h"), ["Wa", "H"]);
        assert_eq!(of("Long Way Home", "ome"), Vec::<String>::new());
        assert_eq!(of("Über Übermorgen", "über"), ["Über", "Über"]);
        assert_eq!(of("Ab", "abc"), Vec::<String>::new());
    }
}
