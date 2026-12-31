//! How often every row of a list is looked at to find the ones Spotify says nothing about, and what that costs. With
//! made-up lists, without a window, an account or a network.
//!
//!   light_rows [passes,load,refresh,panel,menu,look] [100,1000,10000,100000]
//!
//! `passes` is one look at all rows, `load` a list of which all pages arrive one after the other, `refresh` 100 seconds in
//! which somebody only looks at a list, `panel` a frame while the panel to edit a transition is open, and `menu` the menu
//! of the orders. `look` prints a sum of the pixels of a list in which every seventh row is withheld, with the panel at
//! several places, to compare two versions of the program. Allocations are those of the drawing thread. A look follows each new revision of the rows on screen.
use gravify_lab::fake;
use gravify_model::{Playlist, PlaylistItem, PlaylistItemContent, PlaylistItemMix, PlaylistLens, PlaylistMix, Uri};
use gravify_state::music::Gaps;
use gravify_state::{
    Action, Answer, App, Effect, Event, Location, PictureRequest, Query, RightPanel, Rows, SavedPanels,
};
use gravify_ui::rust_glass::app::{App as Host, FrameInfo};
use gravify_ui::rust_glass::headless::{Card, Headless};
use gravify_ui::rust_glass::input;
use gravify_ui::rust_glass::{Context, Vec2};
use gravify_ui::Interface;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::collections::VecDeque;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::hint::black_box;
use std::time::Instant;

struct Counting;

#[global_allocator]
static HEAP: Counting = Counting;

thread_local! {
    static CALLS: Cell<u64> = const { Cell::new(0) };
    static BYTES: Cell<u64> = const { Cell::new(0) };
}

fn note(size: usize) {
    let _ = CALLS.try_with(|n| n.set(n.get() + 1));
    let _ = BYTES.try_with(|n| n.set(n.get() + size as u64));
}

// SAFETY: everything goes to the system's allocator unchanged, and counting allocates nothing.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note(layout.size());
        // SAFETY: what the caller promises to us is what the system asks for.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        // SAFETY: as above. The memory comes from there.
        unsafe { System.dealloc(at, layout) }
    }

    unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        note(size);
        // SAFETY: as above.
        unsafe { System.realloc(at, layout, size) }
    }
}

#[derive(Clone, Copy, Default)]
struct Cost {
    ms: f64,
    calls: u64,
    bytes: u64,
}

fn cost<R>(run: impl FnOnce() -> R) -> (Cost, R) {
    let before = (CALLS.get(), BYTES.get());
    let start = Instant::now();
    let result = run();
    let ms = start.elapsed().as_secs_f64() * 1e3;
    (Cost { ms, calls: CALLS.get() - before.0, bytes: BYTES.get() - before.1 }, result)
}

fn say(songs: usize, what: &str, all: &[Cost], more: &str) {
    let mut ms: Vec<_> = all.iter().map(|c| c.ms).collect();
    ms.sort_by(f64::total_cmp);
    let mut most: Vec<_> = all.iter().map(|c| (c.calls, c.bytes)).collect();
    most.sort_unstable();
    let ((calls, bytes), last) = (most[most.len() / 2], ms.len() - 1);
    let (middle, low, high) = (ms[ms.len() / 2], ms[0], ms[last]);
    let sum: f64 = ms.iter().sum();
    println!("{songs}\t{what}\t{}\t{middle:.3}\t{low:.3}\t{high:.3}\t{sum:.1}\t{calls}\t{bytes}\t{more}", all.len());
}

fn list() -> Uri {
    Uri::playlist("long")
}

struct Screen {
    ui: Interface,
    songs: usize,
    version: u32,
    /// Every seventh row says nothing.
    withheld: bool,
    asked: VecDeque<Effect>,
    pictures: Vec<PictureRequest>,
    answers: Vec<Event>,
    cost: Cost,
}

impl Screen {
    fn answer(&self, query: &Query) -> Answer {
        match query {
            Query::Playlist(uri, at) => {
                let Answer::Playlist(some) = fake::answer(&Query::Playlist(Uri::playlist("small"), 0)) else {
                    unreachable!()
                };
                let by = some.items[0].added_by.clone();
                let row = |i: usize| {
                    // From version 1 on, a song in the middle is gone.
                    let i = i + usize::from(self.version > 0 && i >= self.songs / 2);
                    let mut track = fake::track(Uri::track(&format!("long{i:018}")), i);
                    if self.withheld && i % 7 == 2 {
                        (track.name, track.duration_ms) = ("".into(), 0);
                    }
                    PlaylistItem {
                        uid: format!("{i:016x}").into(),
                        added_at: track.added_at.clone(),
                        added_by: by.clone(),
                        content: PlaylistItemContent::Track(Box::new(track)),
                        mix: PlaylistItemMix::default(),
                    }
                };
                let total = self.songs - usize::from(self.version > 0);
                Answer::Playlist(Box::new(Playlist {
                    uri: uri.clone(),
                    revision: Some(format!("version-{}", self.version).into()),
                    total_count: total as u64,
                    items: (*at..total.min(at + query.page())).map(row).collect(),
                    ..*some
                }))
            }
            Query::Mix(_) => {
                let row = |i: usize| {
                    let address = Uri::track(&format!("long{i:018}"));
                    let mix = PlaylistItemMix { decorated: true, ..Default::default() };
                    (Some(format!("{i:016x}").into()), Some(address), mix)
                };
                let mix = PlaylistMix { mixed: true, ..Default::default() };
                Answer::Mix(Box::new(PlaylistLens { mix, items: (0..self.songs).map(row).collect() }))
            }
            _ => fake::answer(query),
        }
    }

    fn rows(&self) -> &Rows<PlaylistItem> {
        &self.ui.app.store.playlists.view(&list()).ready().expect("the list").rows
    }
}

impl Host for Screen {
    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        for event in std::mem::take(&mut self.answers) {
            self.asked.extend(self.ui.event(event, ctx.time));
        }
        for picture in std::mem::take(&mut self.pictures) {
            self.ui.picture(fake::picture(picture));
        }
        let (cost, todo) = cost(|| self.ui.frame(ctx));
        self.cost = cost;
        self.asked.extend(todo.effects);
        self.pictures.extend(todo.pictures);
        self.pictures.extend(todo.pictures_ahead);
    }
}

struct Lab {
    host: Headless,
    screen: Screen,
}

impl Lab {
    fn open(songs: usize, withheld: bool) -> Self {
        let mut host = Headless::on(Card::Direct3d11, 1920, 1080, 1., false).expect("a card");
        host.set_full_redraw(false);
        let fonts = gravify_lab::fonts_dir().map(|d| gravify_lab::load_fonts(&d)).unwrap_or_default();
        gravify_ui::theme::use_fonts(&mut host.ctx, fonts);
        let mut app =
            App::new(1920, &SavedPanels { left_default: Some(280), right_width: Some(300), ..Default::default() });
        app.open_now_playing = false;
        app.settings_info.capabilities = gravify_state::settings::Capabilities::WINDOWS;
        let mut asked: VecDeque<_> = app.handle(Event::SignedIn, 0.).into();
        asked.extend(app.act(Action::Replace(Location::parse("/playlist/long").expect("a page")), 0.));
        let (pictures, answers) = (Vec::new(), Vec::new());
        let ui = Interface::new(app);
        let screen = Screen { ui, songs, version: 0, withheld, asked, pictures, answers, cost: Cost::default() };
        let mut lab = Self { host, screen };
        lab.wait(60);
        lab
    }

    /// One frame, before which at most `answers` questions about pages are answered.
    fn frame(&mut self, seconds: f64, answers: usize, input: &[input::Event]) -> Cost {
        let (mut left, mut later) = (answers, VecDeque::new());
        while let Some(effect) = self.screen.asked.pop_front() {
            match effect {
                Effect::Fetch(query) if left > 0 => {
                    left -= usize::from(matches!(query, Query::Playlist(..)));
                    let answer = self.screen.answer(&query);
                    self.screen.answers.push(Event::Answer(query, Ok(answer)));
                }
                Effect::Fetch(_) => later.push_back(effect),
                _ => {}
            }
        }
        self.screen.asked = later;
        self.host.step(&mut self.screen, seconds, input);
        self.screen.cost
    }

    fn wait(&mut self, frames: usize) {
        for _ in 0..frames {
            self.frame(1. / 60., usize::MAX, &[]);
            self.screen.ui.finish_jobs();
        }
    }

    fn act(&mut self, action: Action) {
        let more = self.screen.ui.app.act(action, self.host.ctx.time);
        self.screen.asked.extend(more);
    }

    /// All pages one after the other, each in a frame of its own. Returns the frames and how many of them had new rows.
    fn load(&mut self) -> (Vec<Cost>, usize) {
        let (mut frames, mut looks) = (Vec::new(), 0);
        while !self.screen.rows().is_complete() {
            let (missing, before) = (self.screen.rows().missing(), self.screen.rows().revision());
            self.act(Action::WantRows(Query::Playlist(list(), 0), missing));
            frames.push(self.frame(1. / 60., 1, &[]));
            looks += usize::from(self.screen.rows().revision() != before);
        }
        self.wait(30);
        (frames, looks)
    }

    fn still(&mut self) -> Vec<Cost> {
        (0..60).map(|_| self.frame(1. / 60., usize::MAX, &[])).collect()
    }

    fn look(&mut self, songs: usize, what: &str) {
        let mut sum = DefaultHasher::new();
        self.host.pixels().hash(&mut sum);
        println!("{songs}\t{what}\t{:016x}", sum.finish());
    }

    fn click(&mut self, name: &str) -> Vec<Cost> {
        self.screen.ui.marks = Some(Vec::new());
        self.frame(1. / 60., usize::MAX, &[]);
        let marks = self.screen.ui.marks.take().unwrap_or_default();
        let at: Option<Vec2> =
            marks.iter().find(|m| m.name == name && m.visible.is_positive()).map(|m| m.visible.center());
        let at = at.unwrap_or_else(|| panic!("no {name}"));
        let press = [input::Event::PointerMoved(at), input::Event::PointerDown, input::Event::PointerUp];
        press.into_iter().map(|e| self.frame(1. / 60., usize::MAX, &[e])).collect()
    }
}

fn run(what: &str, songs: usize) {
    let mut lab = Lab::open(songs, what == "look");
    if what == "load" {
        let (frames, looks) = lab.load();
        if !frames.is_empty() {
            say(songs, "load", &frames, &format!("{looks} looks"));
            say(songs, "load, last ten", &frames[frames.len().saturating_sub(10)..], "");
        }
        return;
    }
    lab.load();
    match what {
        "passes" => {
            // Reads 128 MiB before every look, so that the rows are not in the cache of the processor any more.
            let other = vec![1u64; 16 << 20];
            for (name, cold) in [("one look", true), ("one look, rows in the cache", false)] {
                let rows = lab.screen.rows();
                let all: Vec<_> = (0..15)
                    .map(|_| {
                        if cold {
                            black_box(other.iter().step_by(8).fold(0u64, |a, b| a.wrapping_add(*b)));
                        }
                        cost(|| black_box(Gaps::of(rows))).0
                    })
                    .collect();
                say(songs, name, &all, "");
            }
        }
        "refresh" => {
            for name in ["looked at, nothing new", "looked at, a song goes elsewhere"] {
                let (mut frames, mut looks, mut worst) = (Vec::new(), 0, Vec::new());
                for _ in 0..1000 {
                    let before = lab.screen.rows().revision();
                    let cost = lab.frame(0.1, 1, &[]);
                    lab.screen.ui.finish_jobs();
                    if lab.screen.rows().revision() != before {
                        looks += 1;
                        worst.push(cost);
                    }
                    frames.push(cost);
                }
                say(songs, name, &frames, &format!("{looks} looks in 100 s"));
                if !worst.is_empty() {
                    say(songs, "  frames with a look", &worst, "");
                }
                lab.screen.version += 1;
            }
        }
        "panel" => {
            say(songs, "panel closed", &lab.still(), "");
            lab.act(Action::RightButton { panel: RightPanel::EditTransition, same_subject: false });
            let first = lab.frame(1. / 60., usize::MAX, &[]);
            say(songs, "panel opens", &[first], "");
            lab.wait(60);
            assert_eq!(lab.screen.ui.app.panels.right_panel.open(), Some(RightPanel::EditTransition));
            say(songs, "panel open", &lab.still(), "");
        }
        "menu" => {
            let frames = lab.click("combobox");
            say(songs, "orders open", &frames[2..], "");
            lab.wait(30);
            say(songs, "orders stay open", &lab.still(), "");
        }
        "look" => {
            lab.look(songs, "the list");
            lab.act(Action::RightButton { panel: RightPanel::EditTransition, same_subject: false });
            lab.wait(60);
            lab.look(songs, "the panel");
            for name in ["transition-next", "transition-next", "transition-next", "transition-prev"] {
                lab.click(name);
                lab.wait(60);
                lab.look(songs, name);
            }
        }
        _ => panic!("no case {what}"),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let part = |i: usize, all: &'static str| args.get(i).map_or(all, String::as_str).to_owned();
    println!("songs\twhat\tframes\tms\tlowest\thighest\tsum ms\tallocations\tbytes");
    for what in part(0, "passes,load,refresh,panel,menu").split(',') {
        for songs in part(1, "100,1000,10000,100000").split(',').map(|n| n.parse().expect("a number of songs")) {
            run(what, songs);
        }
    }
}
