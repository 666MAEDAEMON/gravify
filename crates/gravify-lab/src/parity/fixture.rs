//! Private, projection-only inputs for data delivered by the desktop bridge.
use super::{facts::Facts, project::text};
use gravify_model::*;
use gravify_state::{
    library,
    music::Sort,
    player::{Allowed, Playing},
    *,
};
use serde::Deserialize;
use std::sync::Arc;

#[derive(Deserialize)]
pub struct Fixture {
    pub snapshot: String,
    #[serde(skip)]
    pub case: String,
    #[serde(skip)]
    pub height: u32,
    #[serde(skip)]
    pub destinations: Vec<store::Destination>,
    #[serde(skip)]
    pub page: serde_json::Value,
    #[serde(skip)]
    pub facts: Arc<Facts>,
    /// When the window was captured.
    #[serde(skip)]
    pub taken: String,
    /// Played part of the episode on the page.
    #[serde(skip)]
    pub played: f64,
    /// Right edge of the page. The panel beside it stays in the capture while it is hidden.
    #[serde(skip)]
    pub edge: Option<f64>,
    /// Color of the header. The recorded answers name it for few covers.
    #[serde(skip)]
    pub color: Option<RgbColor>,
    /// The two ends of the header, where it runs between two colors of a palette.
    #[serde(skip)]
    pub shades: Option<HeaderColors>,
    #[serde(skip)]
    pub list: ListState,
    pub route: String,
    pub left: i32,
    pub right: i32,
    pub panel: String,
    #[serde(default)]
    pub jam_banner: bool,
    pub current: Option<Item>,
    position: u64,
    volume: f32,
    shuffle: bool,
    repeat: u8,
    queue: Vec<Item>,
    library: Vec<Item>,
    pub playlist: Option<List>,
    #[serde(default)]
    pub masks: Vec<[u32; 4]>,
}

/// How the captured list of songs was set up.
#[derive(Default)]
pub struct ListState {
    pub compact: bool,
    pub sort: Sort,
    /// Top edges of the video badges.
    pub videos: Vec<f64>,
    /// The row under the pointer.
    pub hovered: Option<usize>,
    pub selected: Vec<usize>,
}

#[derive(Deserialize)]
pub struct List {
    pub name: String,
    pub cover: String,
    pub owner: String,
    pub total: u64,
    pub public: Option<bool>,
    pub tracks: Vec<Item>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Item {
    name: String,
    uri: String,
    artists: Vec<Item>,
    cover: String,
    album: String,
    subtitle: String,
    pinned: bool,
    duration: u64,
    explicit: bool,
    pub cells: Vec<String>,
    selected: bool,
}

impl Item {
    pub fn uri(&self) -> Uri {
        Uri::from_api(&self.uri).unwrap_or_default()
    }

    pub fn content(&self, facts: &Facts, i: usize) -> PlaylistItemContent {
        PlaylistItemContent::Track(Box::new(Track {
            uri: self.uri(),
            name: self.name.as_str().into(),
            images: facts.images(&self.uri, &self.cover),
            artists: self.artists.iter().map(|a| ArtistRef { uri: a.uri(), name: a.name.as_str().into() }).collect(),
            album: (!self.album.is_empty())
                .then(|| AlbumRef { name: self.album.as_str().into(), ..Default::default() }),
            duration_ms: self.duration,
            explicit: self.explicit,
            track_number: i as u32 + 1,
            ..Default::default()
        }))
    }

    /// Whom the second line of a library row names. The capture has the whole line, with the kind before it.
    fn creator(&self) -> &str {
        let last = self.subtitle.rsplit("• ").next().unwrap_or_default();
        if ["Playlist", "Album"].contains(&last) {
            return "";
        }
        last
    }

    fn library_item(&self, facts: &Facts) -> LibraryItem {
        use LibraryItemKind::*;
        let kind = match self.uri.split(':').nth(1) {
            Some("playlist") => Playlist,
            Some("album") => Album,
            Some("artist") => Artist,
            Some("folder") => Folder,
            Some("show") => Show,
            Some("collection") if self.uri.contains("episode") => YourEpisodes,
            Some("collection") => LikedSongs,
            _ => Other,
        };
        LibraryItem {
            uri: self.uri(),
            kind,
            name: self.name.as_str().into(),
            subtitle: self.creator().into(),
            pinned: self.pinned,
            images: facts.images(&self.uri, &self.cover),
            ..Default::default()
        }
    }
}

const FILTERS: [&str; 7] = ["Playlists", "Podcasts", "Albums", "Artists", "Audiobooks", "Events", "Downloaded"];

impl Fixture {
    pub fn app(&self, width: u32) -> Result<(App, Vec<Effect>), &'static str> {
        let page = Location::parse(&self.route).ok_or("invalid route")?;
        let mut library = library::SavedLibrary::default();
        library.layout = match self.case.as_str() {
            "library/compact" => library::Layout::Compact,
            "library/grid-small" => library::Layout::SmallGrid,
            "library/grid-large" | "library/expanded-full" => library::Layout::LargeGrid,
            _ => library::Layout::List,
        };
        if self.shows_playlists_only() {
            library.choose(library::Choice::Filter(None, vec![LibraryFilter::Playlists]));
        }
        let saved = SavedPanels {
            library: Arc::new(library),
            left: match self.left {
                72 => LeftState::Collapsed,
                584.. => LeftState::Expanded,
                _ => LeftState::Default,
            },
            left_default: Some(self.left),
            left_expanded: Some(self.left),
            right: match self.panel.as_str() {
                "queue" => Some(RightPanel::Queue),
                "playing" => Some(RightPanel::NowPlaying),
                "peek" => None,
                _ => return Err("unknown panel"),
            },
            right_width: Some(self.right),
            ..Default::default()
        };
        let mut app = App::new(width as i32, &saved);
        app.open_now_playing = false;
        app.settings.classic_lyrics = true;
        if self.case.starts_with("menus/song") && self.content().any(|e| e["text"] == "Sleep timer") {
            app.timer =
                Some(gravify_state::dialogs::TimerOptions { duration: true, end: true, active: false, clear: false });
        }
        // The name of the context is only written on the button.
        let named = self
            .content()
            .map(|e| text(e, "title"))
            .find_map(|s| s.strip_prefix("Enable Shuffle for ").or(s.strip_prefix("Disable Shuffle for ")));
        let context = named.map(|name| player::Context { uri: Uri::playlist("context"), name: name.into() });
        let report = Report {
            context,
            playing: self.current.as_ref().map(|t| {
                Arc::new(Playing { item: t.content(&self.facts, 0), uid: "current".into(), kind: PlayingKind::Audio })
            }),
            duration_ms: self.current.as_ref().map_or(0, |t| t.duration),
            position_ms: self.position,
            speed: 1.,
            volume: Some(self.volume),
            shuffle: if self.shuffle { Shuffle::On } else { Shuffle::Off },
            repeat: match self.repeat {
                1 => Repeat::Context,
                2 => Repeat::Track,
                _ => Repeat::Off,
            },
            allowed: Allowed {
                resume: true,
                previous: true,
                next: true,
                seek: true,
                shuffle: true,
                smart_shuffle: true,
                repeat_context: true,
                repeat_track: true,
                queue: true,
                ..Default::default()
            },
            ..Default::default()
        };
        let queue = Queue {
            upcoming: self
                .queue
                .iter()
                .enumerate()
                .map(|(i, t)| QueueRow {
                    queued_by: None,
                    uid: i.to_string().into(),
                    item: t.content(&self.facts, i),
                    source: QueueSource::Context,
                })
                .collect(),
            ..Default::default()
        };
        let mut effects = app.handle(Event::SignedIn, 0.);
        effects.extend(app.handle(Event::Player(Box::new(report)), 0.));
        effects.extend(app.handle(Event::Queue(queue), 0.));
        effects.extend(app.act(Action::Replace(page), 0.));
        (app.music.compact, app.music.compact_album) = (self.list.compact, self.list.compact);
        app.music.by = self.list.sort;
        if self.case == "library/expanded-full" {
            app.panels.library_fullscreen = true;
        }
        // Use the same history restoration path the UI uses when returning to a scrolled page.
        let top = self.scrolled();
        if top > 0. && app.history.push(Location::parse("/").unwrap(), top) {
            app.history.go(-1, 0., 0.);
        }
        Ok((app, effects))
    }

    /// How far down the page is. Its pane comes after the list of the library.
    fn scrolled(&self) -> f32 {
        let panes = self.page["scroll"].as_array().map(Vec::as_slice).unwrap_or_default();
        let page = panes.iter().skip_while(|p| p[0] != "grid").nth(1);
        page.and_then(|p| p[2].as_f64()).unwrap_or_default() as f32
    }

    fn sidebar(&self) -> Vec<LibraryItem> {
        if self.case == "library/grid-small" && self.library.is_empty() {
            // This layout exposes artwork but no text or links.
            return self
                .content()
                .filter(|e| e["name"] == "card-image" && e["x"].as_f64().is_some_and(|x| x < self.left as f64))
                .enumerate()
                .map(|(i, e)| LibraryItem {
                    uri: Uri::playlist(&format!("cell{i}")),
                    images: self.facts.images("", text(e, "image")),
                    ..Default::default()
                })
                .collect();
        }
        self.library.iter().map(|i| i.library_item(&self.facts)).collect()
    }

    /// The chips above the library of the capture. An account without audiobooks has none for them.
    fn chips(&self) -> impl Iterator<Item = &str> {
        let chips = self.content().filter(|e| {
            let at = |k: &str| e[k].as_f64().unwrap_or(f64::MAX);
            at("x") < self.left as f64 && (124. ..140.).contains(&at("y"))
        });
        chips.map(|e| text(e, "text"))
    }

    fn filters(&self) -> Vec<Arc<str>> {
        let mut shown: Vec<_> = self.chips().filter(|s| FILTERS.contains(s)).collect();
        if shown.is_empty() {
            // The older captures have no texts. Every other one of the account shows these.
            shown = vec!["Playlists", "Podcasts", "Albums", "Artists", "Events"];
        }
        shown.into_iter().map(Arc::from).collect()
    }

    /// The narrower filters show only beside the one of the playlists.
    fn shows_playlists_only(&self) -> bool {
        self.case.starts_with("library/") && self.chips().any(|s| s == "By you")
    }

    /// What had the keyboard in a capture of the library whose pointer rested in the top bar.
    pub fn library_focus(&self) -> Option<&str> {
        let above = self.page["hover"].as_array()?.iter().any(|e| e == "global-nav-bar");
        self.page["focus"].as_str().filter(|_| above && self.case.starts_with("library/"))
    }

    /// The title of the library makes room for a button while the pointer is anywhere over the library.
    pub fn over_library(&self) -> bool {
        self.case.starts_with("library/")
            && self.content().any(|e| text(e, "text") == "Your Library" && e["x"].as_f64().is_some_and(|x| x > 40.))
    }

    pub fn content(&self) -> impl DoubleEndedIterator<Item = &serde_json::Value> {
        self.page["content"].as_array().into_iter().flatten()
    }

    pub fn main_content(&self) -> Vec<&serde_json::Value> {
        let end = self.height as f64 - 88.;
        self.whole_content().into_iter().filter(|e| e["y"].as_f64().unwrap_or_default() < end).collect()
    }

    /// Also what is cut off at the end of the page. The controls of the player come first in it.
    fn whole_content(&self) -> Vec<&serde_json::Value> {
        self.content()
            .filter(|e| {
                e["x"].as_f64().unwrap_or_default() > self.left as f64
                    && self.edge.is_none_or(|edge| e["x"].as_f64().unwrap_or_default() < edge)
                    && e["y"].as_f64().unwrap_or_default() > 64.
            })
            .collect()
    }

    pub fn project_destinations(&mut self, layout: &super::compare::Layout) {
        let folders = self.case.ends_with("-sub-folder");
        if !folders && !self.case.ends_with("-sub-add-to-playlist") {
            return;
        }
        let Some(area) = layout.elements.iter().filter(|e| e.role.as_deref() == Some("menu")).nth(1).map(|e| &e.rect)
        else {
            return;
        };
        if folders {
            // The capture has no rows for this list. Its height tells how many folders follow the first row and the line.
            let rows = ((area.h - 49.) / 32.).round().max(0.) as usize;
            self.destinations = (0..rows)
                .map(|i| store::Destination {
                    uri: Uri::folder("lab", &format!("place{i}")),
                    name: "Folder".into(),
                    ..Default::default()
                })
                .collect();
            return;
        }
        // Recorded selectable rows after the Create action. Their identities are not available.
        self.destinations = layout
            .elements
            .iter()
            .filter(|e| {
                let r = &e.rect;
                e.role.as_deref() == Some("menuitem")
                    && r.x >= area.x
                    && r.x < area.x + area.w
                    && r.y >= area.y
                    && r.y < area.y + area.h
            })
            .skip(1)
            .enumerate()
            .filter_map(|(i, e)| {
                let label = self.content().rev().find(|t| {
                    let x = t["x"].as_f64().unwrap_or_default() as f32;
                    let y = t["y"].as_f64().unwrap_or_default() as f32;
                    x >= e.rect.x
                        && x < e.rect.x + e.rect.w
                        && y >= e.rect.y
                        && y < e.rect.y + e.rect.h
                        && t["text"].as_str().is_some_and(|s| !s.is_empty())
                })?["text"]
                    .as_str()?;
                Some(store::Destination {
                    uri: Uri::playlist(&format!("place{i}")),
                    name: label.into(),
                    ..Default::default()
                })
            })
            .collect();
    }

    /// Fill in what other captures of the same window size know.
    pub fn complete(&mut self, root: &std::path::Path, key: &str, layout: &super::compare::Layout) {
        self.taken = layout.captured_at.clone();
        let main = layout.elements.iter().find(|e| e.id.as_deref() == Some("main-view")).map(|e| &e.rect);
        self.edge = main.map(|r| (r.x + r.w) as f64);
        let part = |name: &str| layout.elements.iter().find(|e| e.test_id.as_deref() == Some(name)).map(|e| &e.rect);
        // Older captures call every open right panel the queue.
        if part("lyrics-npv-section")
            .or(part("cover-art-slot"))
            .is_some_and(|r| r.x > self.edge.unwrap_or_default() as f32)
            && self.panel == "queue"
        {
            self.panel = "playing".into();
        }
        let bar = layout
            .elements
            .iter()
            .find(|e| e.role.as_deref() == Some("progressbar") && e.rect.y < self.height as f32 - 88. && e.rect.w > 0.);
        if let Some((fill, bar)) = part("progressBarFg").zip(bar.map(|b| &b.rect)) {
            self.played = ((fill.x + fill.w - bar.x) / bar.w).clamp(0., 1.) as f64;
        }
        // An episode with its own picture still takes the color of its show.
        let shown = if self.case == "episode/default" { key.replace("episode/", "show/") } else { key.into() };
        (self.color, self.shades) =
            self.header_colors(&root.join("reference").join(shown).with_extension("png"), layout).unwrap_or_default();
        self.list = self.list_state(layout);
        if self.case == "library/grid-small" && self.library.is_empty() {
            // The small grid shows covers alone. The expanded library lists the same items in the same order.
            let sibling = root.join("reference").join(key.replace("grid-small", "expanded-full"));
            let full: Option<Self> = super::read(&sibling.with_extension("player.json"));
            self.library = full.map(|f| f.library).unwrap_or_default();
        }
        // A cell of a grid holds two links to its item. Both were recorded.
        let mut known = std::collections::HashSet::new();
        self.library.retain(|item| known.insert(item.uri.clone()));
        // This capture was named after the queue, but its picture and its elements are those of Now Playing.
        if self.panel == "queue"
            && part("lyrics-npv-section").is_some_and(|r| r.w > 0. && r.x > self.edge.unwrap_or(0.) as f32)
            && part("cover-art-slot").is_some()
            && part("PanelHeader_CloseButton").is_none()
        {
            self.panel = "playing".into();
        }
    }

    fn list_state(&self, layout: &super::compare::Layout) -> ListState {
        let rows = || layout.elements.iter().filter(|e| e.test_id.as_deref() == Some("tracklist-row"));
        // The label of the view button names the order. Its box also holds the icon.
        let combo = |e: &&super::compare::Node| e.role.as_deref() == Some("combobox") && e.rect.x > self.left as f32;
        let picker = layout.elements.iter().rfind(combo);
        let order = picker.and_then(|b| {
            let inside = |e: &&&serde_json::Value| {
                let [x, y] = ["x", "y"].map(|k| e[k].as_f64().unwrap_or_default() as f32);
                (b.rect.x..b.rect.x + b.rect.w).contains(&x) && (b.rect.y..b.rect.y + b.rect.h).contains(&y)
            };
            self.main_content().iter().filter(inside).map(|e| text(e, "text")).find(|s| !s.is_empty())
        });
        let tracks = self.page["tracks"].as_array().into_iter().flatten();
        ListState {
            compact: rows().next().is_some_and(|e| e.rect.h == 32.),
            sort: match order {
                Some("Title") => Sort::Title,
                Some("Artist") => Sort::Artist,
                Some("Album") => Sort::Album,
                Some("Date added") => Sort::Added,
                Some("Duration") => Sort::Duration,
                _ => Sort::Custom,
            },
            // The badge has no name. Nothing else in a row is a box of this size with this font.
            videos: layout
                .elements
                .iter()
                .filter(|e| {
                    let r = &e.rect;
                    e.tag.as_deref() == Some("span") && (r.w, r.h) == (16., 16.) && e.style.font_size == "13.6px"
                })
                .map(|e| e.rect.y as f64)
                .collect(),
            hovered: rows().position(|e| e.style.bg == "rgba(255, 255, 255, 0.1)"),
            selected: tracks.enumerate().filter(|(_, t)| t["selected"] == true).map(|(i, _)| i).collect(),
        }
    }

    /// The header shows its own colors: one at the top and one above the buttons. Without a palette the second is the
    /// first at half the light. The element behind a header picture names the second one.
    fn header_colors(
        &self,
        picture: &std::path::Path,
        layout: &super::compare::Layout,
    ) -> Option<(Option<RgbColor>, Option<HeaderColors>)> {
        let part = |name: &str| layout.elements.iter().find(|e| e.test_id.as_deref() == Some(name));
        let css = |text: &str| {
            let mut n = text.split_once('(')?.1.trim_end_matches(')').split(',').map(|v| v.trim().parse::<u8>());
            Some(RgbColor::new(n.next()?.ok()?, n.next()?.ok()?, n.next()?.ok()?))
        };
        // The line beside the name of the owner has the quiet color of the palette, or a plain translucent white.
        let quiet = part("creator-link").and_then(|by| {
            let beside = |e: &&super::compare::Node| {
                (e.rect.y - by.rect.y).abs() < 2.
                    && e.rect.x > by.rect.x + by.rect.w
                    && e.tag.as_deref() == Some("span")
            };
            layout
                .elements
                .iter()
                .find(beside)
                .filter(|e| e.style.color.starts_with("rgb("))
                .and_then(|e| css(&e.style.color))
        });
        if let Some(bottom) = part("overscroll-background").and_then(|e| css(&e.style.bg)) {
            return Some((Some(bottom), Some(HeaderColors { top: bottom, bottom, quiet })));
        }
        let main = &layout.elements.iter().find(|e| e.id.as_deref() == Some("main-view"))?.rect;
        let image = image::open(picture).ok()?.into_rgb8();
        let at = |y: f32| {
            let mut x = main.x + main.w - 20.;
            for menu in layout.elements.iter().filter(|e| e.role.as_deref() == Some("menu")).map(|e| &e.rect) {
                if (menu.x..menu.x + menu.w).contains(&x) && (menu.y..menu.y + menu.h).contains(&y) {
                    x = menu.x - 10.;
                }
            }
            // A dialog lets 30 % of the page through.
            let seen =
                |v: u8| if self.case.starts_with("dialogs/") { (v as f32 / 0.3).round().min(255.) as u8 } else { v };
            let [r, g, b] = image.get_pixel_checked(x as u32, y as u32)?.0.map(seen);
            Some(RgbColor::new(r, g, b))
        };
        // Beside the scroll bar, which shows in some captures.
        let top = at(main.y + 1.)?;
        if self.scrolled() > 0. {
            return Some((None, Some(HeaderColors { top, bottom: top, quiet })));
        }
        let bottom = part("action-bar").and_then(|bar| at(bar.rect.y - 1.));
        let half = |a: u8, b: u8| (a / 2).abs_diff(b) <= 3;
        let shades = bottom.filter(|b| !(half(top.r, b.r) && half(top.g, b.g) && half(top.b, b.b)));
        Some((Some(top), shades.map(|bottom| HeaderColors { top, bottom, quiet })))
    }

    pub fn jam_offered(&self) -> bool {
        self.jam_banner || self.panel != "queue"
    }

    /// The preferences of the recorded client, read by hand into the private folder.
    pub fn settings(&self, app: &mut App) {
        let mut all = serde_json::to_value(&app.settings).unwrap_or_default();
        if let (Some(all), Some(known)) = (all.as_object_mut(), self.facts.settings.as_object()) {
            all.extend(known.iter().filter(|(k, _)| *k != "usage").map(|(k, v)| (k.clone(), v.clone())));
        }
        if let Ok(settings) = serde_json::from_value(all) {
            app.settings = settings;
        }
        let size = |k: &str| self.facts.settings["usage"][k].as_u64().unwrap_or_default();
        let folder = self.content().map(|e| text(e, "text")).find(|s| s.get(1..3) == Some(":\\")).unwrap_or_default();
        app.settings_info.usage = Some(Ok(settings::Usage { cache_mib: size("cache_mib"), directory: folder.into() }));
        app.settings_info.notification_permission_needed =
            self.facts.settings["usage"]["notification_hint"].as_bool().unwrap_or_default();
    }

    fn book(&self) -> bool {
        self.case.contains("audiobook")
    }

    /// The button is only greyed out with a message when a song has none.
    fn has_lyrics(&self, uri: &Uri) -> bool {
        match self.content().find(|e| e["name"] == "lyrics-button") {
            Some(e) => text(e, "title") == "Lyrics",
            None => self.facts.lyrics.contains(uri.as_str()),
        }
    }

    /// Height of the promotion at the top of Home. It is excluded from the comparison but moves everything below it.
    pub fn home_slot(&self) -> f32 {
        let main = |m: &&[u32; 4]| m[1] == 64 && m[2] > 200 && m[0] + 40 > self.left as u32;
        if self.route == "/" {
            self.masks.iter().find(main).map_or(0., |m| m[3] as f32)
        } else {
            0.
        }
    }

    fn taste(&self) -> Option<bool> {
        let on = self.offers("Include in your taste profile");
        (on || self.offers("Exclude from your taste profile")).then_some(on)
    }

    /// Whether an open menu of the capture offers `label`.
    pub fn offers(&self, label: &str) -> bool {
        self.content().any(|e| text(e, "text") == label)
    }

    pub fn mixed_creation(&self) -> bool {
        self.case == "library/create-menu-open"
            && self.content().any(|e| e["name"] == "global-create-mixed-playlist" || e["text"] == "Mixed Playlist")
    }

    pub fn selected_row(&self) -> usize {
        self.library.iter().position(|item| self.route == format!("/playlist/{}", item.uri().id())).unwrap_or(0)
    }

    /// Answers that the captured menu shows, but that no page asks for.
    pub fn menu_answers(&self) -> Vec<(Query, Answer)> {
        let subject = self.subject();
        let saved = subject.uris.iter().any(|u| {
            let label = match (u.kind(), subject.uris.len()) {
                (UriKind::Track, 1) => "Remove from Liked Songs",
                (UriKind::Track, _) => "Remove from your Liked Songs",
                (UriKind::Episode, _) => "Remove from Your Episodes",
                (UriKind::Artist | UriKind::Author | UriKind::Show | UriKind::User, _) => "Unfollow",
                _ => "Remove from Your Library",
            };
            self.offers(label)
        });
        let known = subject.uris.iter().map(|u| (u.clone(), saved)).collect();
        let mut out = vec![(Query::Saved(subject.uris.clone()), Answer::Saved(known))];
        if let Some(user) = subject.uris.first().filter(|u| u.kind() == UriKind::User) {
            let hidden = self.offers("Show their activity");
            let actions = store::ProfileActions {
                blocked: Some(self.offers("Unblock")),
                activity_hidden: (hidden || self.offers("Hide their activity")).then_some(hidden),
                report_url: self.offers("Report").then(|| "https://example.invalid/report".into()),
            };
            out.push((Query::ProfileActions(user.id().into()), Answer::ProfileActions(actions)));
        }
        out
    }

    pub fn subject(&self) -> gravify_ui::menus::Subject {
        use gravify_ui::menus::Subject;
        let kind = self.case.split('/').nth(1).unwrap_or_default().split("-sub-").next().unwrap();
        let id = self.route.split('/').nth(2).unwrap_or_default();
        let uri = match kind {
            "album" => Uri::album(id),
            "artist" => Uri::artist(id),
            "episode" => Uri::episode(id),
            "audiobook" => Uri::audiobook(id),
            "author" => Uri::from_api(&format!("spotify:author:{id}")).unwrap_or_default(),
            "profile" => Uri::user(id),
            "show" => Uri::show(id),
            "playlist-own" | "playlist-foreign" | "edit-details" => Uri::playlist(id),
            _ => {
                let tracks = self.playlist.as_ref().map(|p| p.tracks.as_slice()).unwrap_or_default();
                let t = tracks.first().or(self.current.as_ref());
                let mut s = Subject::one(
                    &t.map(Item::uri).unwrap_or_default(),
                    t.map_or("", |t| &t.name),
                    Some(&Uri::playlist(id)),
                );
                if let Some(t) = t {
                    s.artists =
                        t.artists.iter().map(|a| ArtistRef { uri: a.uri(), name: a.name.as_str().into() }).collect();
                }
                if kind == "song" && self.content().any(|e| e["text"] == "Hide in this playlist") {
                    s.hidden = Some(false);
                }
                s.excluded = self.taste();
                let row = self
                    .main_content()
                    .into_iter()
                    .find_map(|e| Uri::from_api(text(e, "link")).filter(|u| u.kind() == UriKind::Album));
                s.album = row.or(Some(Uri::album("lab"))).filter(|_| self.offers("Go to album"));
                if kind == "multi-song" {
                    s.uris = tracks.iter().take(2).map(Item::uri).collect();
                }
                return s;
            }
        };
        let may = self.facts.playlists.get(uri.as_str()).map(|p| p.may.as_slice()).unwrap_or_default();
        let private = self.offers("Make public").then_some(true).or(self.offers("Make private").then_some(false));
        Subject {
            owned: kind == "playlist-own",
            can_delete: may.iter().any(|m| m == "canDelete") || self.offers("Delete"),
            private: private.or(self.playlist.as_ref().and_then(|p| p.public).map(|v| !v)),
            excluded: self.taste(),
            blocked: self.offers("Block").then_some(false),
            played: (kind == "episode").then(|| self.offers("Mark as not started")),
            hidden: (kind == "artist").then(|| self.offers("Allow to play this artist")),
            artists: if kind == "album" && self.offers("Go to artist radio") {
                [ArtistRef { uri: Uri::artist("radio"), ..Default::default() }].into()
            } else {
                Default::default()
            },
            ..Subject::one(&uri, "", None)
        }
    }

    /// The song a dialog is about, from its row in the list behind it.
    fn dialog_track(&self, uri: &Uri) -> Option<Track> {
        let rows = self.playlist.as_ref().map(|p| p.tracks.as_slice()).unwrap_or_default();
        let (i, item) = rows.iter().enumerate().find(|(_, t)| t.uri() == *uri)?;
        Some(self.track(item, i))
    }

    /// The text of the credits dialog. A name has its roles 24 px below it, a heading has a name 48 px below.
    fn credits(&self) -> TrackCredits {
        let all: Vec<_> = self.content().collect();
        let first = all.iter().rposition(|e| e["text"] == "Artist" && e["name"] == "span").unwrap_or(all.len());
        let lines = &all[first..];
        let y = |e: &serde_json::Value| e["y"].as_f64().unwrap_or_default();
        let left = lines.first().map(|e| e["x"].clone());
        let mut groups: Vec<CreditGroup> = vec![];
        let artists = self.subject().artists;
        for line in lines.iter().filter(|e| Some(&e["x"]) == left.as_ref()) {
            let near = |by: f64| lines.iter().filter(move |e| (y(e) - y(line) - by).abs() < 1. && e["name"] == "span");
            let name = text(line, "text").into();
            let roles: Vec<_> = near(24.).map(|e| text(e, "text")).collect();
            if !roles.is_empty() {
                let follow = lines.iter().any(|e| e["text"] == "Follow" && (y(e) - y(line) - 6.).abs() < 1.);
                let uri = artists.iter().find(|a| follow && *a.name == *text(line, "text")).map(|a| a.uri.clone());
                if let Some(group) = groups.last_mut() {
                    group.contributors.push(CreditContributor { name, role: roles.join(" • ").into(), uri });
                }
            } else if near(48.).next().is_some() {
                groups.push(CreditGroup { name, contributors: vec![] });
            }
        }
        TrackCredits { groups, sources: vec![] }
    }

    pub fn bridge(&self, q: &Query) -> Option<Answer> {
        if self.case.starts_with("dialogs/") {
            match q {
                Query::Track(uri) => return self.dialog_track(uri).map(|t| Answer::Track(Box::new(t))),
                Query::Credits(_) if self.case == "dialogs/credits" => return Some(Answer::Credits(self.credits())),
                _ => {}
            }
        }
        if self.case.starts_with("menus/") {
            let shown = self.menu_answers();
            if let Query::Saved(uris) = q {
                if let Some((Query::Saved(subject), Answer::Saved(known))) = shown.first() {
                    let on = |u: &Uri| subject.contains(u) && known[0].1;
                    return Some(Answer::Saved(uris.iter().map(|u| (u.clone(), on(u))).collect()));
                }
            }
            if let Some((_, answer)) = shown.into_iter().find(|(query, _)| query == q) {
                return Some(answer);
            }
        }
        match q {
            Query::Destinations(_, 0) if self.case.starts_with("menus/") => {
                Some(Answer::Destinations(store::DestinationPage {
                    total: self.destinations.len(),
                    rows: self.destinations.clone(),
                    own: None,
                }))
            }
            Query::Library(view, 0)
                if (view.filters.is_empty() || self.shows_playlists_only())
                    && view.text.is_empty()
                    && view.folder.is_none() =>
            {
                let items = self.sidebar();
                Some(Answer::Library(LibraryPage {
                    total_count: items.len() as u64,
                    items,
                    available_filters: self.filters(),
                    ..Default::default()
                }))
            }
            Query::Account => {
                let mut top = self.content().filter(|e| e["y"].as_f64().is_some_and(|y| y < 64.));
                let portrait = top.find(|e| !text(e, "image").is_empty()).map_or("", |e| text(e, "image"));
                self.facts.account(portrait).map(Answer::Account)
            }
            Query::Shades(_) => Some(Answer::Shades(self.shades)),
            Query::Tint(url) => Some(Answer::Tint(self.color.or_else(|| self.facts.color(url)))),
            Query::Saved(uris) => Some(self.saved(uris)),
            Query::Lyrics(uri) if self.current.as_ref().is_some_and(|t| t.uri() == *uri) => {
                Some(Answer::Lyrics(Lyrics {
                    lines: if self.has_lyrics(uri) { vec![LyricLine::default()] } else { vec![] },
                    ..Default::default()
                }))
            }
            Query::HomeSection(uri, 0) if self.case == "home/section" => {
                let main = self.main_content();
                // In a narrow window the last filter of the library reaches below the page.
                let title = main.iter().map(|e| text(e, "text")).find(|s| !s.is_empty() && !FILTERS.contains(s))?;
                Some(Answer::HomeSection(HomeSection {
                    uri: Some(uri.clone()),
                    title: title.into(),
                    items: self.cards(&main),
                    ..Default::default()
                }))
            }
            Query::BrowsePage(uri) if self.case == "browse/genre-charts" => {
                let main = self.whole_content();
                let title = main.iter().find(|e| e["name"] == "h1")?["text"].as_str()?;
                let mut starts: Vec<_> =
                    main.iter().enumerate().filter_map(|(i, e)| (e["name"] == "see-all-link").then_some(i)).collect();
                starts.push(main.len());
                let sections = starts
                    .windows(2)
                    .map(|w| {
                        let part = &main[w[0]..w[1]];
                        BrowseSection {
                            title: text(part[0], "text").into(),
                            items: self.cards(part),
                            ..Default::default()
                        }
                    })
                    .collect();
                Some(Answer::BrowsePage(BrowsePage {
                    uri: uri.clone(),
                    title: title.into(),
                    color: self.color,
                    sections,
                    ..Default::default()
                }))
            }
            Query::Show(uri, 0) if self.route.ends_with(uri.id()) => Some(Answer::Show(Box::new(if self.book() {
                Show { uri: Uri::audiobook(uri.id()), ..Default::default() }
            } else {
                self.show(uri)
            }))),
            Query::Releases(_) if self.route == "/content-feed" => Some(Answer::Releases(self.releases())),
            Query::Recents(_) if self.route == "/recents" => Some(Answer::Recents(self.history())),
            Query::Author(uri) if self.route.ends_with(uri.id()) => Some(Answer::Author(Box::new(self.author(uri)))),
            Query::Audiobook(uri, 0) if self.route.ends_with(uri.id()) => {
                Some(Answer::Audiobook(Box::new(self.book_model(uri))))
            }
            Query::BookDetails(uri) if self.route.ends_with(uri.id()) => {
                Some(Answer::BookDetails(Box::new(self.book_details())))
            }
            Query::Episode(uri) if self.route.ends_with(uri.id()) => Some(Answer::Episode(Box::new(self.episode(uri)))),
            Query::EpisodeSections(uri) if self.route.ends_with(uri.id()) => {
                Some(Answer::EpisodeSections(self.episode_sections()))
            }
            Query::Playlist(uri, 0) if self.route == format!("/playlist/{}", uri.id()) => {
                self.list(uri).map(|p| Answer::Playlist(Box::new(p)))
            }
            Query::LikedSongs(0) => self.liked(),
            Query::LikedGenres => Some(self.liked_genres()),
            _ => None,
        }
    }
}

// A virtualized desktop grid supplies a visible prefix, often shorter than one
// HTTP page. Use the captured prefix as a page, leaving the other rows unloaded.
pub fn project_playlist(store: &mut Store, mut playlist: Playlist, now: f64) -> bool {
    let key = playlist.uri.clone();
    let total = playlist.total_count as usize;
    let items = std::mem::take(&mut playlist.items);
    if items.is_empty() && total != 0 {
        return false;
    }
    let mut rows = Rows::new(total, items.len().max(1));
    rows.arrived(0, total, items);
    store.playlists.fill(&key, Ok(Listing { info: playlist, rows }), now);
    store.playlists.view(&key).ready().is_some()
}

pub fn project_liked(store: &mut Store, page: Page<Track>, now: f64) -> bool {
    let total = page.total.unwrap_or_default() as usize;
    if page.items.is_empty() && total != 0 {
        return false;
    }
    let mut rows = Rows::new(total, page.items.len().max(1));
    rows.arrived(0, total, page.items);
    let info = store.liked_genres.view(&()).ready().cloned().unwrap_or_default();
    store.liked.fill(&(), Ok(Listing { info, rows }), now);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restore_grid_and_sidebar_without_hidden_home_cards() {
        let mut f: Fixture = serde_json::from_value(serde_json::json!({
            "snapshot":"2000-01-01","route":"/","left":420,"right":280,"panel":"peek",
            "position":0,"volume":0,"shuffle":false,"repeat":0,"queue":[],"library":[]
        }))
        .unwrap();
        f.case = "library/grid-small".into();
        f.page = serde_json::json!({"content":[{"name":"card-image","x":46.5},{"name":"card-image","x":600}]});
        assert_eq!(f.sidebar().len(), 1);
        assert_eq!(f.app(1440).unwrap().0.panels.library.layout, library::Layout::SmallGrid);
        let chip = |text: &str, x: f64| serde_json::json!({"name":"span","text":text,"x":x,"y":132});
        f.page = serde_json::json!({
            "content":[chip("Playlists", 24.), chip("Events", 351.), chip("Albums", 600.), chip("Recents", 329.)],
            "focus":"expand-button", "hover":["div", "global-nav-bar"]
        });
        assert_eq!(f.filters(), ["Playlists".into(), "Events".into()]);
        assert_eq!(f.library_focus(), Some("expand-button"));
        assert!(!f.over_library());
        let episodes = Item { uri: "spotify:collection:your-episodes".into(), ..Default::default() };
        assert_eq!(episodes.library_item(&Facts::default()).kind, LibraryItemKind::YourEpisodes);
        for (line, creator) in [("Playlist • Mira", "Mira"), ("Mira", "Mira"), ("• Playlist", "")] {
            let list = Item { uri: "spotify:playlist:x".into(), subtitle: line.into(), ..Default::default() };
            assert_eq!(&*list.library_item(&Facts::default()).subtitle, creator);
        }
        assert_eq!(f.home_slot(), 0.);
        f.masks = vec![[600, 0, 300, 64], [436, 64, 956, 280]];
        assert_eq!(f.home_slot(), 280.);
        f.case = "library/expanded-full".into();
        assert!(f.app(1440).unwrap().0.panels.library_fullscreen);
        assert!(f.sidebar().is_empty());
        assert_eq!(f.app(1440).unwrap().0.panels.library.layout, library::Layout::LargeGrid);
        f.case = "library/create-menu-open".into();
        assert!(!f.mixed_creation());
        f.page = serde_json::json!({"content":[{"name":"span","text":"Mixed Playlist"}]});
        assert!(f.mixed_creation());
    }

    /// Doubled links of a grid, a panel under the name of another one, and colors behind a scroll bar, a menu or a
    /// dialog are inputs that would show up as differences of the page.
    #[test]
    fn captures_are_read_without_their_side_effects() {
        let item = serde_json::json!({"uri":"spotify:artist:a","name":"A"});
        let mut f: Fixture = serde_json::from_value(serde_json::json!({
            "snapshot":"2000-01-01","route":"/playlist/p","left":20,"right":280,"panel":"queue",
            "position":0,"volume":0,"shuffle":false,"repeat":0,"queue":[],"library":[item, item]
        }))
        .unwrap();
        f.case = "menus/playlist-own".into();
        let layout: super::super::compare::Layout = serde_json::from_value(serde_json::json!({
            "capturedAt":"","elements":[
                {"id":"main-view","rect":{"x":20,"y":0,"w":100,"h":100}},
                {"testId":"action-bar","rect":{"x":20,"y":50,"w":100,"h":20}},
                {"role":"menu","rect":{"x":90,"y":40,"w":60,"h":50}},
                {"testId":"cover-art-slot","rect":{"x":130,"y":10,"w":20,"h":20}},
                {"testId":"lyrics-npv-section","rect":{"x":130,"y":40,"w":20,"h":20}}
            ]
        }))
        .unwrap();
        let picture = std::env::temp_dir().join(format!("gravify-shades-{}.png", std::process::id()));
        image::RgbImage::from_fn(160, 100, |x, y| {
            image::Rgb(match (x, y) {
                (90.., 40..) => [40, 40, 40],
                (110.., _) => [255, 255, 255],
                (_, 0..10) => [60, 30, 0],
                _ => [9, 6, 0],
            })
        })
        .save(&picture)
        .unwrap();
        f.complete(std::path::Path::new(""), "menus/playlist-own-160x100", &layout);
        assert_eq!((f.library.len(), f.panel.as_str()), (1, "playing"));
        let colors = |f: &Fixture| f.header_colors(&picture, &layout).unwrap().1.unwrap();
        assert_eq!((colors(&f).top, colors(&f).bottom), (RgbColor::new(60, 30, 0), RgbColor::new(9, 6, 0)));
        f.case = "dialogs/edit-details".into();
        assert_eq!((colors(&f).top, colors(&f).bottom), (RgbColor::new(200, 100, 0), RgbColor::new(30, 20, 0)));
        std::fs::remove_file(picture).unwrap();
    }

    #[test]
    fn visible_prefix_retains_total_and_unloaded_rows() {
        let mut store = Store::default();
        let uri = Uri::playlist("example");
        store.want(&Query::Playlist(uri.clone(), 0), 0.);
        let item = PlaylistItem {
            uid: "row".into(),
            added_at: None,
            added_by: None,
            content: Item::default().content(&Facts::default(), 0),
            mix: Default::default(),
        };
        let list = Playlist { uri: uri.clone(), items: vec![item], total_count: 50, ..Default::default() };
        assert!(project_playlist(&mut store, list, 0.));
        let rows = &store.playlists.view(&uri).ready().unwrap().rows;
        assert_eq!(rows.len(), 50);
        assert!(rows.get(0).is_some() && rows.get(1).is_none());
    }
}
