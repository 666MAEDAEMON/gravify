//! Draws the window of an update without one: a strip of pictures from the first moment to the new version.

use crate::{fonts_dir, load_fonts};
use gravify_ui::theme::{self, update::SIZE};
use gravify_ui::update_window::{draw, Shown, Wish};
use rust_glass::app::{App, FrameInfo};
use rust_glass::headless::Headless;
use rust_glass::input::Event;
use rust_glass::Context;

const FRAME: f64 = 1. / 60.;

/// An update window whose download is told what to do.
pub struct UpdateWindow {
    host: Headless,
    screen: Screen,
    size: (u32, u32),
}

struct Screen {
    text: String,
    part: f32,
    opening: bool,
    wishes: Vec<Wish>,
}

impl App for Screen {
    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        let shown = Shown { text: &self.text, part: self.part, opening: self.opening };
        self.wishes.extend(draw(ctx, &shown));
    }
}

impl UpdateWindow {
    pub fn new(scale: f32) -> Result<Self, String> {
        let size = ((SIZE.x * scale) as u32, (SIZE.y * scale) as u32);
        let mut host = Headless::new(size.0, size.1, scale)?;
        host.set_full_redraw(true);
        theme::use_fonts(&mut host.ctx, fonts_dir().map(|dir| load_fonts(&dir)).unwrap_or_default());
        let screen = Screen { text: String::new(), part: 0., opening: false, wishes: Vec::new() };
        Ok(Self { host, screen, size })
    }

    pub fn context(&mut self) -> &mut Context {
        &mut self.host.ctx
    }

    pub fn show(&mut self, text: &str, part: f32, opening: bool) {
        (self.screen.text, self.screen.part, self.screen.opening) = (text.into(), part, opening);
    }

    /// Sends the events in one frame and lets time pass. Returns what was asked for.
    pub fn step(&mut self, events: &[Event], ms: u32) -> Vec<Wish> {
        self.host.step(&mut self.screen, FRAME, events);
        for _ in 0..(f64::from(ms) / 1000. / FRAME) as usize {
            self.host.step(&mut self.screen, FRAME, &[]);
        }
        std::mem::take(&mut self.screen.wishes)
    }

    pub fn pixels(&mut self) -> Vec<u8> {
        self.host.pixels()
    }
}

/// A download, and below it a start that has the new version already. As a PNG.
pub fn strip(scale: f32) -> Result<Vec<u8>, String> {
    const LOADING: &str = "Downloading gravify 0.2.0";
    const OPENING: &str = "Opening gravify 0.2.0";
    let loads: [(f32, bool, u32); 7] = [
        (0., false, 100),
        (0.2, false, 500),
        (0.55, false, 500),
        (0.9, false, 500),
        (1., true, 430),
        (1., true, 200),
        (1., true, 700),
    ];
    let ready: [(f32, bool, u32); 7] = std::array::from_fn(|i| (1., true, [0, 120, 320, 70, 80, 100, 600][i]));
    let mut rows = Vec::new();
    let mut size = (0, 0);
    for row in [loads, ready] {
        let mut window = UpdateWindow::new(scale)?;
        size = window.size;
        let mut pictures = Vec::new();
        for (part, opening, ms) in row {
            window.show(if opening { OPENING } else { LOADING }, part, opening);
            window.step(&[], ms);
            pictures.push(window.pixels());
        }
        rows.push(pictures);
    }
    let (w, h) = (size.0 as usize, size.1 as usize);
    let mut all = Vec::with_capacity(w * h * 4 * 14);
    for row in &rows {
        for y in 0..h {
            for picture in row {
                all.extend_from_slice(&picture[y * w * 4..(y + 1) * w * 4]);
            }
        }
    }
    crate::encode(&all, size.0 * 7, size.1 * 2)
}
