//! Second Windows surface. The event loop serializes both views, so all
//! drawing resources can stay in one renderer without locking or copying.
use super::*;
use crate::window_frame::native::Frame;
use std::mem::swap;

/// Settings read when the player opens. Return None for one event-loop turn
/// to close it. The revision can change while open to request a new frame.
#[derive(Clone, Debug)]
pub struct MiniWindow {
    /// Window title used by Windows and screen readers.
    pub title: String,
    /// Initial client width and height in logical pixels.
    pub size: (f32, f32),
    /// Minimum tracking size in logical pixels.
    pub min_size: (f32, f32),
    /// Maximum tracking size in logical pixels.
    pub max_size: (f32, f32),
    /// With activate=false the player neither activates on show nor on click.
    pub frame: crate::WindowsFrame,
    /// Increment when shared application state changes the player contents.
    pub revision: u64,
}

impl Default for MiniWindow {
    fn default() -> Self {
        Self {
            title: "Mini player".into(),
            size: (360., 360.),
            min_size: (200., 160.),
            max_size: (800., 800.),
            frame: crate::WindowsFrame { activate: false, ..Default::default() },
            revision: 0,
        }
    }
}

pub(super) struct Mini {
    window: Arc<Window>,
    custom: Option<std::rc::Rc<Frame>>,
    screen: Screen,
    access: accesskit_winit::Adapter,
    cursor: Cursor,
    ime: Option<Rect>,
    corner: f32,
    cache: Option<crate::gpu::WindowCache>,
    ctx: Context,
    options: Options,
    events: Vec<Event>,
    info: FrameInfo,
    last: Instant,
    look_at: Instant,
    peaks: Peaks,
    asked: Option<Instant>,
    wake_at: Option<Instant>,
    was_animating: bool,
    paced: Paced,
    exposed: bool,
    unseen: bool,
    pub(super) redraw: bool,
    revision: u64,
}

pub(super) struct MiniApp<'a, A>(pub &'a mut A);

impl<A: App> App for MiniApp<'_, A> {
    fn update(&mut self, ctx: &mut Context, info: &FrameInfo) {
        self.0.update_mini(ctx, info);
    }
}

impl<A: App> Host<A> {
    fn open_mini(&mut self, el: &ActiveEventLoop, mut spec: MiniWindow) -> Result<Mini, String> {
        self.wake();
        let live = self.live.as_mut().ok_or("missing main window")?;
        // When opening from the tray, awake() puts restored images in the
        // main context but the player may be the only view about to draw.
        if let Some(renderer) = &mut live.renderer {
            send_images(renderer, &mut self.ctx);
        } else if let Some(raster) = &mut live.raster {
            raster.upload(&mut self.ctx);
        }
        let clamp = |v: f32, min: f32, max: f32| {
            if v.is_finite() && min.is_finite() && max.is_finite() && min >= 1. && max >= min {
                Ok(v.clamp(min, max))
            } else {
                Err("invalid mini player size")
            }
        };
        spec.size = (
            clamp(spec.size.0, spec.min_size.0, spec.max_size.0)?,
            clamp(spec.size.1, spec.min_size.1, spec.max_size.1)?,
        );
        crate::window_frame::placement::place_player(&live.window, &mut spec).ok_or("no player work area")?;
        let size = spec.size;
        let options = Options {
            windows_frame: Some(spec.frame),
            title: spec.title,
            size,
            min_size: spec.min_size,
            ..Options::default()
        };
        let attrs = Window::default_attributes()
            .with_title(&options.title)
            .with_inner_size(LogicalSize::new(size.0, size.1))
            .with_min_inner_size(LogicalSize::new(spec.min_size.0, spec.min_size.1))
            .with_max_inner_size(LogicalSize::new(spec.max_size.0, spec.max_size.1))
            .with_window_level(winit::window::WindowLevel::AlwaysOnTop)
            .with_theme(Some(WinitTheme::Dark))
            .with_decorations(false)
            .with_active(false)
            .with_visible(false);
        let window = Arc::new(el.create_window(attrs).map_err(|e| e.to_string())?);
        let access = accesskit_winit::Adapter::with_event_loop_proxy(el, &window, self.proxy.clone());
        let frame = Frame::install(&window, spec.frame, &options, self.proxy.clone())?;
        frame.mini_player(spec.max_size, spec.frame.activate);
        let mut screen = live.gpu.screen(&window)?;
        if screen.format() != live.screen.format() {
            return Err("mini surface incompatible with main device".into());
        }
        screen.set_vsync(self.options.vsync);
        let size = window.inner_size();
        if live.renderer.is_some() {
            screen.resize(&live.gpu, size.width.max(1), size.height.max(1));
        }
        let mut ctx = Context::with_text(crate::text::TextEngine::placeholder());
        ctx.theme = self.ctx.theme.clone();
        ctx.graphics = self.ctx.graphics.clone();
        ctx.device = self.ctx.device.clone();
        ctx.paint.software = self.ctx.paint.software;
        if let Some(w) = self.ctx.waker() {
            ctx.set_waker(w);
        }
        self.app.mini_created(&window);
        let now = Instant::now();
        Ok(Mini {
            window,
            custom: Some(frame),
            screen,
            access,
            cursor: Cursor::Default,
            ime: None,
            corner: 0.,
            cache: live.renderer.as_ref().map(Renderer::window_cache),
            ctx,
            options,
            events: Vec::new(),
            info: FrameInfo::default(),
            last: now,
            look_at: now,
            peaks: Peaks::default(),
            asked: None,
            wake_at: None,
            was_animating: false,
            paced: Paced::No,
            exposed: true,
            unseen: false,
            redraw: false,
            revision: spec.revision,
        })
    }

    pub(super) fn is_mini(&self, id: WindowId) -> bool {
        self.mini.as_ref().is_some_and(|m| m.window.id() == id)
    }

    // Swap only per-window state. Keep the renderer, GPU, image ID allocator,
    // text engine and upload queue in the active slot across both callbacks.
    fn switch_view(&mut self, m: &mut Mini) {
        let l = self.live.as_mut().expect("mini requires main device");
        swap(&mut m.window, &mut l.window);
        swap(&mut m.custom, &mut l.custom);
        swap(&mut m.screen, &mut l.screen);
        swap(&mut m.access, &mut l.access);
        swap(&mut m.cursor, &mut l.cursor);
        swap(&mut m.ime, &mut l.ime);
        swap(&mut m.corner, &mut l.corner);
        if let (Some(renderer), Some(cache)) = (&mut l.renderer, &mut m.cache) {
            renderer.switch_window(cache);
        }
        swap(&mut m.ctx, &mut self.ctx);
        self.ctx.swap_shared(&mut m.ctx);
        swap(&mut m.options, &mut self.options);
        swap(&mut m.events, &mut self.events);
        swap(&mut m.info, &mut self.info);
        swap(&mut m.last, &mut self.last);
        swap(&mut m.look_at, &mut self.look_at);
        swap(&mut m.peaks, &mut self.peaks);
        swap(&mut m.asked, &mut self.asked);
        swap(&mut m.wake_at, &mut self.wake_at);
        swap(&mut m.was_animating, &mut self.was_animating);
        swap(&mut m.paced, &mut self.paced);
        swap(&mut m.exposed, &mut self.exposed);
        swap(&mut m.unseen, &mut self.unseen);
        swap(&mut m.redraw, &mut self.redraw);
        self.in_mini = !self.in_mini;
    }

    pub(super) fn with_mini(&mut self, f: impl FnOnce(&mut Self)) {
        let Some(mut m) = self.mini.take() else { return };
        self.switch_view(&mut m);
        f(self);
        self.switch_view(&mut m);
        if self.mini_closed {
            self.report_player(&m);
            self.app.mini_closed();
            self.redraw = true;
        } else {
            self.mini = Some(m);
        }
    }

    fn report_player(&mut self, player: &Mini) {
        if let Some(p) = crate::window_frame::placement(&player.window) {
            self.app.mini_placement(p);
        }
    }

    pub(super) fn drop_player(&mut self) {
        if let Some(player) = self.mini.take() {
            self.report_player(&player);
        }
    }

    pub(super) fn sync_mini(&mut self, el: &ActiveEventLoop) {
        let Some(spec) = self.app.mini_window() else {
            self.drop_player();
            self.mini_closed = false;
            return;
        };
        if self.preparing() || self.mini_closed || (self.live.is_none() && self.tray.window().is_none()) {
            return;
        }
        if let Some(m) = &mut self.mini {
            m.redraw |= m.revision != spec.revision;
            m.revision = spec.revision;
        } else {
            match self.open_mini(el, spec) {
                Ok(m) => {
                    self.mini = Some(m);
                    self.with_mini(|host| {
                        host.frame();
                        host.run_commands(el);
                    });
                }
                Err(error) => {
                    log::warn!("cannot open mini player: {error}");
                    self.mini_closed = true;
                    self.app.mini_closed();
                    self.redraw = true;
                }
            }
        }
    }
}
