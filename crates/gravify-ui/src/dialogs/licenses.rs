//! `THIRD_PARTY.md`: what of others is in the program and under which licenses. It is part of the program, so it is
//! there without a connection. It has thousands of lines: they are broken once, on another thread, and a frame touches
//! only those in view.
use super::*;
use crate::job::{Job, Progress};

pub(super) const SIZE: Vec2 = Vec2 { x: 720., y: 640. };
const NAME: &str = "licenses";
const ROW: f32 = 20.;
/// Letters next to each other can be a little wider than each by itself.
const SPARE: f32 = 8.;

/// The file as it also lies beside the program.
pub fn third_party() -> String {
    let packed: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/third_party.br"));
    std::io::read_to_string(brotli_decompressor::Decompressor::new(packed, 1 << 16)).unwrap_or_default()
}

/// Of the printable ASCII, normal and bold. Everything else counts as wide.
struct Widths([[f32; 95]; 2]);

impl Widths {
    fn of(ui: &mut Ui, v: &View) -> Self {
        Self([Text::Small, Text::SmallBold].map(|style| {
            let mut wide = |text: &str| v.text(ui, text, style).size.x;
            // How close it stands depends on its neighbor, and a space alone has no size.
            let pairs = ["nn", "HH"].map(|pair| (pair, wide(pair)));
            std::array::from_fn(|i| {
                let c = char::from(b' ' + i as u8);
                let between = pairs.map(|(pair, bare)| wide(&format!("{}{c}{}", &pair[..1], &pair[1..])) - bare);
                between[0].max(between[1])
            })
        }))
    }

    fn get(&self, c: char, bold: bool) -> f32 {
        let own = &self.0[usize::from(bold)];
        (c as usize).checked_sub(32).and_then(|i| own.get(i)).copied().unwrap_or(ROW)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Line {
    from: u32,
    to: u32,
    indent: f32,
    heading: bool,
}

struct Page {
    text: String,
    lines: Vec<Line>,
}

impl Page {
    fn new(text: String, width: f32, widths: &Widths) -> Self {
        let mut lines = Vec::new();
        let mut start = 0;
        let mut quoted = false;
        for line in text.split('\n') {
            // The texts of others stand between two of these.
            if line == "~~~~~~" {
                quoted = !quoted;
                start += line.len() + 1;
                continue;
            }
            let heading = !quoted && line.starts_with("## ");
            let words = if heading { &line[3..] } else { line.trim_start() };
            let from = start + line.len() - words.len();
            let spaces = if heading { 0 } else { line.len() - words.len() };
            let indent = (spaces as f32 * widths.get(' ', false)).min(width / 2.);
            let mut add = |a: usize, b: usize| {
                lines.push(Line { from: (from + a) as u32, to: (from + b) as u32, indent, heading });
            };
            let (mut begin, mut space, mut x) = (0, None, 0.);
            for (i, c) in words.char_indices() {
                let wide = widths.get(c, heading);
                if x + wide > width - indent && c != ' ' && i > begin {
                    // A word that is longer than a line breaks anywhere.
                    let (end, next) = space.map_or((i, i), |at| (at, at + 1));
                    add(begin, end);
                    (begin, space) = (next, None);
                    x = words[begin..i].chars().map(|c| widths.get(c, heading)).sum();
                }
                if c == ' ' {
                    space = Some(i);
                }
                x += wide;
            }
            add(begin, words.len());
            start += line.len() + 1;
        }
        Self { text, lines }
    }

    fn words(&self, line: &Line) -> &str {
        &self.text[line.from as usize..line.to as usize]
    }
}

/// It goes with the window, so the text takes no memory afterwards.
#[derive(Default)]
pub(super) struct Window {
    width: f32,
    job: Option<Job<Page>>,
    page: Option<Page>,
}

impl Window {
    pub fn finish(&mut self) {
        if let Some(job) = &mut self.job {
            job.finish();
        }
    }

    pub fn draw(&mut self, ui: &mut Ui, v: &mut View, area: Rect) {
        title(ui, v, area, "Third-party licenses");
        let body = Rect { min: area.min + vec2(24., 72.), max: area.max - vec2(8., 16.) };
        v.mark(ui, NAME, body);
        let width = body.width() - 16. - SPARE;
        if self.width != width {
            self.width = width;
            let widths = Widths::of(ui, v);
            self.job = Some(Job::start(move || {
                let text = third_party();
                // The window has a title of its own.
                let text = text.split_once("\n\n").map(|(_, text)| text.to_owned())?;
                Some(Page::new(text, width, &widths))
            }));
        }
        match self.job.as_mut().map(Job::poll) {
            Some(Progress::Done(page)) => (self.page, self.job) = (Some(page), None),
            Some(Progress::Busy) => ui.ctx.request_repaint(),
            _ => {}
        }
        let Some(page) = &self.page else {
            v.write(ui, body.min, t("Loading..."), Text::Small, DARK.subdued);
            return;
        };
        ui.in_rect(NAME, body, |ui| {
            ui.spacing = 0.;
            scroll_keys(ui, NAME, body.height() - ROW);
            ScrollArea::new().id(NAME).show_rows(ui, ROW, page.lines.len(), |ui, rows| {
                for line in &page.lines[rows] {
                    let at = ui.allocate(vec2(width, ROW)).min + vec2(line.indent, 0.);
                    let (style, ink) =
                        if line.heading { (Text::SmallBold, DARK.text) } else { (Text::Small, DARK.subdued) };
                    v.write(ui, at, page.words(line), style, ink);
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_part_of_others_is_named_with_the_words_of_its_license() {
        let all = third_party().split_whitespace().collect::<Vec<_>>().join(" ");
        for words in [
            "GNU General Public License, version 3 or later",
            "Additional permission under GNU GPL version 3 section 7",
            "Rustify (https://github.com/Davidonchik/rustify)",
            "CC BY-NC-SA 4.0",
            "Permission is hereby granted, free of charge",
            " - symphonia 0.5.5: MPL-2.0 ",
            "Mozilla Public License Version 2.0",
            "SIL OPEN FONT LICENSE Version 1.1",
            "Copyright (c) 2017-2026 Fabrice Bellard",
            "GNU LESSER GENERAL PUBLIC LICENSE",
            "How to Apply These Terms to Your New Programs",
        ] {
            assert!(all.contains(words), "{words}");
        }
    }

    /// The lines are broken with the widths of single letters.
    #[test]
    fn every_line_fits_in_the_window() {
        let mut ui = crate::Interface::new(gravify_state::App::new(1440, &Default::default()));
        ui.app.phase = gravify_state::app::Phase::Ready;
        ui.app.dialog = Some(Dialog::Licenses);
        let mut ctx = Context::new();
        crate::theme::use_fonts(&mut ctx, Vec::new());
        for n in 0..3 {
            ctx.begin_frame(vec2(1440., 900.), 1., f64::from(n), &[]);
            ui.frame(&mut ctx);
            ctx.end_frame();
            ui.finish_jobs();
        }
        let window = &ui.local.overlay.licenses;
        let page = window.page.as_ref().unwrap();
        assert!(page.lines.len() > 10_000);
        for line in &page.lines {
            let style = if line.heading { Text::SmallBold } else { Text::Small }.style(false);
            let end = line.indent + ctx.text.layout(page.words(line), &style).size.x;
            assert!(end <= window.width, "{} is {end} wide, not {}", page.words(line), window.width);
        }
    }

    #[test]
    fn lines_break_at_words_keep_their_indent_and_lose_nothing() {
        let widths = Widths([[10.; 95]; 2]);
        let text = "## A heading of it\n\n  two words here\n~~~~~~\n## abcdefghijklm é\n~~~~~~\n";
        let page = Page::new(text.into(), 100., &widths);
        let lines: Vec<_> = page.lines.iter().map(|l| (page.words(l), l.indent, l.heading)).collect();
        assert_eq!(
            lines,
            [
                ("A heading", 0., true),
                ("of it", 0., true),
                ("", 0., false),
                ("two", 20., false),
                ("words", 20., false),
                ("here", 20., false),
                ("##", 0., false),
                ("abcdefghij", 0., false),
                ("klm é", 0., false),
                ("", 0., false),
            ]
        );
        let all = third_party();
        let page = Page::new(all.clone(), 100., &widths);
        let bare = |text: &str| text.split_whitespace().collect::<String>().replace("##", "").replace("~~~~~~", "");
        let shown: String = page.lines.iter().map(|l| page.words(l)).collect();
        assert_eq!(bare(&shown), bare(&all));
    }
}
