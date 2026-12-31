//! The small window of an update, in place of the program's own.

use super::{passed_on, Updates};
use crate::fonts;
use crate::platform::{self, Program};
use gravify_runtime::Settings;
use gravify_setup::folder::Ready;
use gravify_setup::updater::{Patience, Phase, Setup};
use gravify_setup::{Updater, Version};
use gravify_ui::rust_glass::app::{run, App, FrameInfo, Options, WindowIcon};
use gravify_ui::rust_glass::context::HostCommand;
use gravify_ui::rust_glass::winit::dpi::PhysicalPosition;
use gravify_ui::rust_glass::winit::window::Window;
use gravify_ui::rust_glass::{Context, Waker};
use gravify_ui::theme;
use gravify_ui::update_window::{self, Shown, Wish};
use gravify_ui::words::put;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Somebody looks at the window, so a server that does not answer is given up sooner than in the background.
const PATIENCE: Patience = Patience { connect: Duration::from_secs(4), silence: Duration::from_secs(6) };
/// After this time a download that would go on for longer than [`TOO_LONG`] goes on in the background instead.
const JUDGED: Duration = Duration::from_secs(5);
const TOO_LONG: Duration = Duration::from_secs(25);

type Exchange = Arc<Mutex<Option<JoinHandle<()>>>>;

struct UpdateWindow {
    updates: Updates,
    updater: Option<Updater>,
    program: Option<Program>,
    /// Puts the new version in place, starts it and waits for it.
    exchange: Exchange,
    wake: Arc<OnceLock<Waker>>,
    fonts: PathBuf,
    text: String,
    part: f32,
    since: Instant,
}

/// Returns when the newer version runs, or this one was started again.
pub fn open(updates: &Updates, settings: &Settings, mut setup: Setup, program: Program, ready: Option<Ready>) {
    gravify_ui::words::speak_elsewhere(settings.language());
    let version = ready.as_ref().map(|r| r.version.clone());
    let version = version.or_else(|| Some(updates.folder.state().seen?.release?.version));
    let updater = if ready.is_none() {
        // The next start does not wait for it again, however this one ends.
        let waited = version.clone();
        if updates.folder.change(|s| s.waited = waited).is_err() {
            drop(program);
            return updates.open(&passed_on());
        }
        setup.patience = PATIENCE;
        Updater::start(setup).ok()
    } else {
        None
    };
    if let Some(updater) = &updater {
        updater.hurry();
    }
    let exchange = Exchange::default();
    let size = (theme::update::SIZE.x, theme::update::SIZE.y);
    let options = Options {
        title: platform::PRODUCT.into(),
        app_id: "gravify".into(),
        size,
        min_size: size,
        software: !settings.hardware_acceleration,
        icon: icon(),
        ..Options::default()
    };
    let mut app = UpdateWindow {
        updates: updates.clone(),
        updater,
        program: Some(program),
        exchange: exchange.clone(),
        wake: Arc::default(),
        fonts: updates.folder.path().parent().map(PathBuf::from).unwrap_or_default(),
        text: version.map_or_else(String::new, |v| line("Downloading gravify {0}", &v)),
        part: 0.,
        since: Instant::now(),
    };
    // Not a moment later than without a window.
    if let Some(ready) = ready {
        app.exchange(ready);
    }
    if let Err(e) = run(options, app) {
        gravify_log::trouble!("app", "The window of the update could not open: {e}");
    }
    // The program is let go of by now.
    let exchange = exchange.lock().unwrap_or_else(|e| e.into_inner()).take();
    match exchange {
        Some(thread) => drop(thread.join()),
        None => updates.open(&passed_on()),
    }
}

fn icon() -> Option<WindowIcon> {
    let picture = image::load_from_memory(include_bytes!("../../../../assets/icon/gravify.ico")).ok()?.to_rgba8();
    Some(WindowIcon { width: picture.width(), height: picture.height(), rgba: picture.into_raw() })
}

/// The date says more about a nightly version than its number, and fits into the line.
fn line(text: &'static str, version: &Version) -> String {
    let whole = version.to_string();
    let short = match whole.split_once("-nightly.") {
        Some((_, stamp)) if stamp.len() >= 8 && stamp.is_ascii() => {
            format!("Nightly {}-{}-{}", &stamp[..4], &stamp[4..6], &stamp[6..8])
        }
        _ => whole,
    };
    put(text, &short)
}

fn takes_too_long(part: f32, passed: Duration) -> bool {
    passed > JUDGED && passed.mul_f32((1. - part) / part.max(0.001)) > TOO_LONG
}

impl UpdateWindow {
    /// Puts the new version in place while the window stays. Nothing else of this program runs any more.
    fn exchange(&mut self, ready: Ready) {
        self.text = line("Opening gravify {0}", &ready.version);
        self.part = 1.;
        self.updater = None;
        self.program = None;
        let (updates, wake) = (self.updates.clone(), self.wake.clone());
        let thread = std::thread::spawn(move || {
            updates.exchange(&ready, &passed_on());
            if let Some(waker) = wake.get() {
                waker.wake();
            }
        });
        *self.exchange.lock().unwrap_or_else(|e| e.into_inner()) = Some(thread);
    }

    /// Whether the exchange has begun, and whether it is over.
    fn exchanging(&self) -> Option<bool> {
        self.exchange.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(JoinHandle::is_finished)
    }

    /// Says when there is nothing left to wait for.
    fn go_on(&mut self) -> bool {
        if let Some(over) = self.exchanging() {
            return over;
        }
        let Some(updater) = &self.updater else { return true };
        match updater.status().phase {
            Phase::Looking => takes_too_long(0., self.since.elapsed()),
            Phase::Loading { version, percent } => {
                self.text = line("Downloading gravify {0}", &version);
                self.part = f32::from(percent) / 100.;
                takes_too_long(self.part, self.since.elapsed())
            }
            Phase::Ready(version) => {
                let Some(ready) = self.updates.waiting(&version) else { return true };
                self.exchange(ready);
                false
            }
            Phase::Current | Phase::Page { .. } | Phase::Trouble(_) => true,
        }
    }
}

impl App for UpdateWindow {
    fn decorations(&self) -> bool {
        false
    }

    fn corner_radius(&self) -> f32 {
        theme::update::CORNER
    }

    fn setup(&mut self, ctx: &mut Context) {
        theme::use_font_files(ctx, &fonts::load(&self.fonts));
        let Some(waker) = ctx.waker() else { return };
        let _ = self.wake.set(waker.clone());
        if let Some(updater) = &self.updater {
            updater.on_change(move || waker.wake());
        }
    }

    fn host_window(&mut self, window: Arc<Window>) {
        window.set_resizable(false);
        let Some(screen) = window.current_monitor() else { return };
        let size = window.outer_size();
        let middle = |at: i32, room: u32, size: u32| at + (room as i32 - size as i32) / 2;
        window.set_outer_position(PhysicalPosition::new(
            middle(screen.position().x, screen.size().width, size.width),
            middle(screen.position().y, screen.size().height, size.height),
        ));
    }

    fn woken(&mut self, ctx: &mut Context) {
        ctx.request_repaint();
    }

    fn close_requested(&mut self, _: &mut Context) -> bool {
        // Once the exchange has begun, the new version decides when this window goes.
        self.exchanging() != Some(false)
    }

    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        if self.go_on() {
            return ctx.window_command(HostCommand::Close);
        }
        // A silent server says nothing that would wake this window.
        ctx.request_repaint_after(Duration::from_millis(500));
        let opening = self.exchanging().is_some();
        let shown = Shown { text: &self.text, part: self.part, opening };
        match update_window::draw(ctx, &shown) {
            Some(Wish::Skip) => ctx.window_command(HostCommand::Close),
            Some(Wish::Drag) => ctx.window_command(HostCommand::StartDrag),
            None => {}
        }
    }

    fn closed(&mut self) {
        // Before the next start: what was loaded so far is kept for it.
        self.updater = None;
        self.program = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_download_is_not_waited_for() {
        let s = Duration::from_secs;
        assert!(!takes_too_long(0.01, s(3)), "too early to say");
        assert!(!takes_too_long(0.3, s(6)));
        assert!(takes_too_long(0.1, s(6)));
        assert!(takes_too_long(0., s(6)), "nothing has come at all");
        assert!(!takes_too_long(0.9, s(60)), "nearly there");
    }

    #[test]
    fn a_nightly_version_is_called_by_its_day() {
        let version = |v| Version::parse(v).unwrap();
        assert_eq!(line("Opening {0}", &version("0.1.0-nightly.202612300105")), "Opening Nightly 2026-12-30");
        assert_eq!(line("Opening {0}", &version("0.2.0")), "Opening 0.2.0");
    }
}
