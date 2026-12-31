//! Search and folder navigation of Add to playlist and Move to folder.
use crate::hover;
use crate::theme::{radius, Text, DARK, ELEVATED, TINTED};
use crate::widgets::menu::{LINE, ROW};
use crate::words::t;
use crate::{Icon, View};
use gravify_model::{PlaylistPosition, Uri, UriKind};
use gravify_state::{store::Destinations, Action, Change, Query};
use rust_glass::input::Key;
use rust_glass::prelude::*;
use rust_glass::widgets::scroll::{glide, glide_target, glide_to};
use std::sync::Arc;

#[derive(Default)]
pub(crate) struct Picker {
    pub search: String,
    field: Option<Id>,
    path: Vec<(Uri, Arc<str>)>,
    top: f32,
}

impl Picker {
    pub fn in_search(&self, ctx: &Context) -> bool {
        self.field.is_some_and(|id| ctx.has_focus(id))
    }

    fn query(&self, moving: bool) -> Destinations {
        Destinations {
            folder: self.path.last().map(|(u, _)| u.clone()),
            search: self.search.as_str().into(),
            folders_only: moving,
            ..Destinations::default()
        }
    }

    pub fn most(screen: Rect) -> f32 {
        (screen.height() * 0.5).min(438.)
    }

    /// The list in a menu fits its rows and scrolls from [`Self::most`] on.
    pub fn list_height(&self, app: &gravify_state::App, moving: bool, screen: Rect) -> f32 {
        let most = Self::most(screen);
        let places = match app.store.destinations.view(&self.query(moving)) {
            gravify_state::View::Ready(list) => list.rows.len() as f32 * ROW,
            _ if moving => 0.,
            _ => most,
        };
        let back = if self.path.is_empty() { 0. } else { ROW };
        (back + ROW + LINE + places).min(most)
    }

    fn focus_field(&mut self, ui: &mut Ui, v: &mut View, area: Rect, hint: &'static str) {
        let r = crate::widgets::field(ui, v, "find", area, &mut self.search, t(hint), crate::widgets::Field::Filter);
        v.mark(ui, hint, area);
        if self.field.replace(r.id).is_none() {
            ui.ctx.set_focus(Some(r.id));
        }
    }

    /// The search and the list of a submenu. The first rows scroll with the others.
    pub fn menu(&mut self, ui: &mut Ui, v: &mut View, area: Rect, items: &Arc<[Uri]>, how: (bool, bool)) -> bool {
        let (moving, nested) = how;
        // Reserve list navigation before the single-line editor sees Home/End equivalents.
        let down = ui.ctx.input.take_key(Key::Down);
        let up = ui.ctx.input.take_key(Key::Up);
        let field = rect(area.min.x + 10., area.min.y + 10., area.width() - 20., ROW);
        let before = self.search.len();
        self.focus_field(ui, v, field, if moving { "Find a folder" } else { "Find a playlist" });
        if self.search.len() != before {
            self.top = 0.;
        }
        let list = rect(area.min.x + 8., field.max.y + 2., area.width() - 16., area.max.y - field.max.y - 10.);
        v.mark(ui, "context-menu", list);
        let query = self.query(moving);
        let request = Query::Destinations(query.clone(), 0);
        v.act(Action::Want(request.clone()));
        if !moving {
            v.act(Action::Want(Query::Library(super::owned_playlists(), 0)));
        }
        let state = v.app.store.destinations.view(&query);
        let places = match &state {
            gravify_state::View::Ready(list) => Some(list),
            _ => None,
        };
        let count = places.map_or(0, |l| l.rows.len());
        let back = usize::from(!self.path.is_empty());
        let nested = nested && back == 0;
        let head = (back + 1 + usize::from(nested)) as f32 * ROW + LINE;
        let content = head + if places.is_some() { count as f32 * ROW } else { ROW };
        let max = (content - list.height()).max(0.);
        let id = ui.make_id("results");
        let wheel = glide(ui, id, list, [false, true], &mut self.top, max);
        let rest = glide_target(ui.ctx, id);
        let gutter = if max > 0. { crate::widgets::CLASSIC_BAR } else { 0. };
        let row = |y: f32| rect(list.min.x, list.min.y + y - self.top, list.width() - gutter, ROW);
        let clip = std::mem::replace(&mut ui.clip, list);
        let mut focused = None;
        let mut pick = |ui: &mut Ui, v: &mut View, y: f32, look: Row, mark: &str| {
            let (clicked, focus) = choice(ui, v, row(y), &look, (mark, y as u32));
            if focus {
                focused = Some(y);
            }
            clicked
        };
        let mut done = false;
        let mut to = None;
        if let Some((_, name)) = self.path.last() {
            if pick(ui, v, 0., Row { icon: Some(Icon::ChevronLeft), ..Row::new(name) }, "folder-back") {
                to = Some(None);
            }
        }
        let (label, icon) = if moving { ("Create folder", Icon::Folder) } else { ("New playlist", Icon::NewPlaylist) };
        if pick(ui, v, back as f32 * ROW, Row { icon: Some(icon), ..Row::new(t(label)) }, label) {
            let folder = query.folder.clone();
            v.act(if moving {
                let name = t("New Folder").into();
                Action::Do(Change::CreateFolder { name, folder, items: items.clone() })
            } else {
                super::new_playlist(v.app, folder, items.clone())
            });
            done = true;
        }
        if nested && pick(ui, v, ROW, Row::new(t("Remove from folders")), "Remove from folders") {
            v.act(Action::Do(Change::MoveToFolder { items: items.clone(), folder: None }));
            done = true;
        }
        if count > 0 || moving {
            let line = row(head - LINE);
            ui.painter().fill(rect(line.min.x + 8., line.min.y + 8., line.width() - 16., 1.), 0., TINTED.base);
        }
        match state {
            gravify_state::View::Waiting => {
                let at = row(head);
                v.write(ui, vec2(at.min.x + 12., at.min.y + 8.), t("Loading..."), Text::Small, DARK.subdued);
            }
            gravify_state::View::Failed(_) => {
                if pick(ui, v, head, Row::new(t("Try again")), "Try again") {
                    v.act(Action::TryAgain);
                }
            }
            gravify_state::View::Ready(places) => {
                // One more on each side, so that the arrows can walk out of what is visible.
                let (from, until) = (self.top.min(rest), self.top.max(rest) + list.height());
                let first = (((from - head) / ROW).floor().max(1.) as usize - 1).min(count);
                let last = (((until - head) / ROW).ceil().max(0.) as usize + 1).min(count);
                v.act(Action::WantRows(request, first..last.max(first)));
                for i in first..last {
                    let Some(dest) = places.rows.get(i) else { continue };
                    if moving && items.contains(&dest.uri) {
                        continue;
                    }
                    let folder = dest.uri.kind() == UriKind::Folder;
                    let look = Row {
                        enters: folder && (!moving || dest.nested),
                        shared: dest.collaborative,
                        ..Row::new(&dest.name)
                    };
                    let enters = look.enters;
                    if pick(ui, v, head + i as f32 * ROW, look, "playlist-destination") {
                        if enters {
                            to = Some(Some((dest.uri.clone(), dest.name.clone())));
                        } else {
                            v.act(Action::Do(if moving {
                                Change::MoveToFolder { items: items.clone(), folder: Some(dest.uri.clone()) }
                            } else {
                                Change::AddToPlaylist {
                                    playlist: dest.uri.clone(),
                                    name: dest.name.clone(),
                                    items: items.clone(),
                                    at: PlaylistPosition::Bottom,
                                }
                            }));
                            done = true;
                        }
                    }
                }
            }
        }
        ui.clip = clip;
        if let Some(y) = focused.filter(|_| !wheel) {
            let top = rest.min(y).max(y + ROW - list.height()).clamp(0., max);
            if top != rest {
                glide_to(ui.ctx, id, top);
            }
        }
        if max > 0. {
            if let Some(by) = crate::widgets::classic_scrollbar(ui, ui.make_id("bar"), list, content, &mut self.top) {
                glide_to(ui.ctx, id, self.top + by);
            }
        }
        if let Some(to) = to {
            match to {
                Some(folder) => self.path.push(folder),
                None => {
                    self.path.pop();
                }
            }
            self.search.clear();
            self.top = 0.;
            ui.ctx.request_repaint();
        }
        if down || up {
            ui.ctx.step_focus(if down { 1 } else { -1 });
        }
        done
    }
}

struct Row<'a> {
    label: &'a str,
    icon: Option<Icon>,
    /// Opens a folder.
    enters: bool,
    /// Somebody else's playlist that takes songs.
    shared: bool,
}

impl<'a> Row<'a> {
    fn new(label: &'a str) -> Self {
        Self { label, icon: None, enters: false, shared: false }
    }
}

/// A row of the submenu. Says whether it was chosen and whether the keyboard is on it.
fn choice(ui: &mut Ui, v: &mut View, r: Rect, look: &Row, (mark, place): (&str, u32)) -> (bool, bool) {
    // The place in the list, not on the screen: the keyboard stays on the row while the list scrolls.
    let id = ui.make_id((mark, place));
    ui.focusable(id);
    let response = ui.interact(id, r, Sense::Click);
    let focus = ui.ctx.shows_focus(id);
    let ground = if response.held { ELEVATED.press } else { ELEVATED.highlight };
    let rows = ui.make_id("choices");
    hover::row(ui, rows, r, response.hovered || focus, *radius::CARD, ground);
    if focus {
        ui.painter().stroke(r.shrink(1.), Corner::Circular(*radius::CARD), 2., DARK.text);
    }
    let x = if let Some(icon) = look.icon {
        ui.painter().icon(vec2(r.min.x + 20., r.center().y), 16., icon, DARK.subdued);
        40.
    } else {
        12.
    };
    let mut end = 12.;
    let sign = if look.enters { Some(Icon::Submenu) } else { look.shared.then_some(Icon::User) };
    if let Some(sign) = sign {
        ui.painter().icon(vec2(r.max.x - 20., r.center().y), 16., sign, DARK.subdued);
        end += 24.;
    }
    let layout = v.fit(ui, look.label, Text::Small, r.width() - x - end);
    ui.painter().text(vec2(r.min.x + x, r.center().y - layout.size.y / 2.), &layout, DARK.text);
    v.mark(ui, mark, r);
    (response.clicked, focus)
}
