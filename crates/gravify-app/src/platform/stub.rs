//! Minimal fallback platform backend for Unix targets other than Linux and macOS.

use super::common::{self, After, Now, Start};
use gravify_model::{ImageSet, Uri};
use gravify_runtime::{Runtime, Settings};
use gravify_state::app::Phase;
use gravify_state::{Action, App, Effect, PictureAnswer, PictureRequest, SettingsTask};
use gravify_ui::rust_glass::context::HostCommand;
use gravify_ui::rust_glass::winit::window::Window;
use gravify_ui::rust_glass::Context;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub use common::PRODUCT;

pub fn release_pages() {}
pub fn unregister(_exe: &Path) {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Folder,
    Icon,
    Picture,
    Theme,
}

#[derive(Clone, Copy, Debug)]
pub struct Picker;

impl Picker {
    pub fn open(self, _what: Pick) -> Option<PathBuf> {
        None
    }

    pub fn icon(self) -> Option<(String, ImageSet)> {
        None
    }
}

pub struct Program {
    start: Start,
    lab: Option<PathBuf>,
    after: Arc<Mutex<After>>,
}

impl Program {
    pub fn begin() -> Option<Self> {
        let start = Start::parse(std::env::args().skip(1));
        let lab = std::env::var_os("GRAVIFY_LAB").map(PathBuf::from);
        Some(Self { start, lab, after: Arc::default() })
    }

    pub fn apart(&self) -> Option<&str> {
        self.start.apart.as_deref()
    }

    pub fn shows_window(&self) -> bool {
        !self.start.minimized
    }

    pub fn takes_focus(&self) -> bool {
        self.lab.is_none()
    }

    pub fn end(self, files: &[PathBuf]) {
        let after = *self.after.lock().unwrap_or_else(|e| e.into_inner());
        if after == After::Reset {
            for path in files {
                let _ = if path.is_dir() { std::fs::remove_dir_all(path) } else { std::fs::remove_file(path) };
            }
        }
        if after != After::Nothing {
            let args = self.start.apart.map(|a| format!("--mu={a}"));
            let _ = std::env::current_exe().and_then(|exe| std::process::Command::new(exe).args(args).spawn());
        }
    }
}

pub struct Native {
    window: Option<Arc<Window>>,
    title: String,
    now: Now,
    pending: Option<Uri>,
    after: Arc<Mutex<After>>,
    reload: bool,
    quit: Option<After>,
}

impl Native {
    pub fn new(program: &Program, _runtime: &Runtime, _dir: PathBuf, _wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            window: None,
            title: PRODUCT.into(),
            now: Now::nothing(),
            pending: program.start.uri.clone(),
            after: program.after.clone(),
            reload: false,
            quit: None,
        }
    }

    pub fn picker(&self) -> Picker {
        Picker
    }

    pub fn task(&mut self, task: &SettingsTask, _runtime: &Runtime) -> bool {
        if matches!(task, SettingsTask::Restart) {
            self.quit = Some(After::Restart);
            return true;
        }
        false
    }

    pub fn follow(&mut self, _settings: &Settings) {}

    pub fn host_window(&mut self, window: &Arc<Window>) {
        window.set_title(&self.title);
        self.window = Some(window.clone());
    }

    pub fn run(&mut self, ctx: &mut Context, app: &mut App, _runtime: &Runtime) -> Vec<Effect> {
        let mut effects = Vec::new();
        if std::mem::take(&mut self.reload) {
            effects.extend(app.act(Action::Reload, ctx.time));
        }
        if let Some(after) = self.quit.take() {
            *self.after.lock().unwrap_or_else(|e| e.into_inner()) = after;
            ctx.window_command(HostCommand::Close);
        }
        if app.phase == Phase::Ready {
            let account = app.store.account.view(&()).ready().is_some();
            if let Some(action) = self.pending.as_ref().map(|uri| common::opens(uri, account)) {
                if !matches!(action, Action::Want(_)) {
                    self.pending = None;
                }
                effects.extend(app.act(action, ctx.time));
            }
        }
        let now = Now::of(app, ctx.time);
        if !now.follows(&self.now) {
            self.now = now;
            let title = self.now.window_title();
            if title != self.title {
                if let Some(window) = &self.window {
                    window.set_title(&title);
                }
                self.title = title;
            }
        }
        effects
    }

    pub fn wants_miniplayer(&mut self) -> bool {
        false
    }

    pub fn cover(&self) -> Option<&PictureRequest> {
        None
    }

    pub fn picture(&self, _answer: &PictureAnswer) {}

    pub fn reload(&mut self) {
        self.reload = true;
    }

    pub fn toggle_hardware(&mut self) {}

    pub fn reset(&mut self) {
        self.quit = Some(After::Reset);
    }

    pub fn exit(&mut self) {
        self.quit = Some(After::Nothing);
    }

    pub fn goes_to_tray(&mut self, _ctx: &mut Context, _runtime: &Runtime) -> bool {
        false
    }

    pub fn leave(&self) {}

    pub fn finish(&mut self) {}
}
