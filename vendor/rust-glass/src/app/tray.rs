//! On Windows the native window and its accessibility adapter can outlive
//! the entire graphics stack. Keep the HWND so the tray callback stays valid.
use super::*;

type Prepared = (Gpu, Format, Renderer);

struct Dormant {
    format: Format,
    window: Arc<Window>,
    custom: Option<std::rc::Rc<crate::window_frame::native::Frame>>,
    access: accesskit_winit::Adapter,
    cursor: Cursor,
    ime: Option<Rect>,
}

#[derive(Default)]
pub(super) struct Tray {
    pub(super) menu: bool,
    preparing: Option<std::sync::mpsc::Receiver<Option<Prepared>>>,
    ready: Option<Prepared>,
    sleeping: Option<Dormant>,
    pending: Option<(bool, Instant)>,
    last_size: Option<PhysicalSize<u32>>,
}

impl Tray {
    pub(super) fn window(&self) -> Option<&Window> {
        self.sleeping.as_ref().map(|d| d.window.as_ref())
    }

    pub(super) fn draw_size(&self, size: PhysicalSize<u32>) -> PhysicalSize<u32> {
        // GetClientRect can return zero until an iconic window is restored.
        // Render at the last good size before asking Windows to reveal it.
        if self.presenting() && (size.width == 0 || size.height == 0) { self.last_size.unwrap_or(size) } else { size }
    }

    pub(super) fn cancel_show(&mut self) {
        self.pending = None;
    }

    pub(super) fn presenting(&self) -> bool {
        self.pending.is_some()
    }

    // Called after successful submission, never on surface loss or occlusion.
    pub(super) fn presented(&mut self, live: &Live) {
        let Some((activate, _)) = self.pending.take() else { return };
        if let Some(frame) = &live.custom {
            frame.request_show(activate);
        } else if activate {
            live.window.set_visible(true);
            live.window.set_minimized(false);
            live.window.focus_window();
        } else {
            crate::window_frame::native::show_no_activate(&live.window);
        }
    }
}

impl<A: App> Host<A> {
    pub(super) fn release_device(&mut self) -> bool {
        if self.in_mini || self.mini.is_some() || !self.app.release_device_on_hide() {
            return false;
        }
        let Some(Live { window, custom, access, cursor, ime, renderer, raster, screen, gpu, .. }) =
            self.live.take()
        else {
            return false;
        };
        self.tray.last_size = Some(PhysicalSize::new(screen.size().0.max(1), screen.size().1.max(1)));
        self.tray.sleeping = Some(Dormant {
            format: screen.format(),
            window,
            custom,
            access,
            cursor,
            ime,
        });
        // Release all handles, including texture bindings and the surface's
        // reference to the device. Poll only while out of sight.
        drop((renderer, raster));
        self.ctx.device = None;
        gpu.wait();
        drop(screen);
        drop(gpu);
        self.asleep = true;
        self.asked = None;
        self.events = abandoned_input();
        self.ctx.forget_drawing();
        self.app.sleep(&mut self.ctx);
        compact();
        true
    }

    pub(super) fn preparing(&self) -> bool {
        self.tray.preparing.is_some()
    }

    pub(super) fn prepare(&mut self) {
        self.away = None;
        if self.preparing() {
            return;
        }
        let Some(state) = self.tray.sleeping.as_ref() else {
            self.wake();
            return;
        };
        // Without the graphics card there is nothing to get ready, and the card must not come back this way.
        if !warms(&self.options) {
            return;
        }
        let format = state.format;
        let alpha = self.app.see_through();
        let low = self.options.low_power;
        let proxy = self.proxy.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        // Keep HWND, DirectComposition and all App calls on the event thread.
        // wgpu 30 enumerates adapters even when their previous ID is known.
        if std::thread::Builder::new()
            .name("glass-prepare".into())
            .spawn(move || {
                let made = std::panic::catch_unwind(|| {
                    let (gpu, _) = Gpu::open(None, false, low).ok()?;
                    if gpu.is_cpu() {
                        return None;
                    }
                    let renderer = Renderer::new(&gpu, format, alpha).ok()?;
                    Some((gpu, format, renderer))
                })
                .ok()
                .flatten();
                let _ = tx.send(made);
                let _ = proxy.send_event(HostEvent::Prepared);
            })
            .is_ok()
        {
            self.tray.preparing = Some(rx);
        }
    }

    pub(super) fn finish_prepare(&mut self) {
        let Some(rx) = self.tray.preparing.take() else { return };
        self.tray.ready = rx.try_recv().ok().flatten();
        self.away = None;
        if self.tray.ready.is_some() || self.tray.presenting() {
            self.rebuild_device();
        }
    }

    pub(super) fn rebuild_device(&mut self) -> bool {
        if self.preparing() {
            return false;
        }
        let Some(dormant) = self.tray.sleeping.take() else { return false };
        let prepared = self.tray.ready.take().and_then(|(gpu, format, renderer)| {
            let screen = gpu.screen(&dormant.window).ok()?;
            let made = self.finish_graphics(&dormant.window, gpu, screen, Some((format, renderer))).ok()?;
            made.screen.works().then_some(made)
        });
        let graphics = match prepared.map(Ok).unwrap_or_else(|| self.graphics(&dormant.window)) {
            Ok(g) => g,
            Err(error) => {
                log::error!("could not restore graphics: {error}");
                self.tray.sleeping = Some(dormant);
                return false;
            }
        };
        let Dormant { window, custom, access, cursor, ime, .. } = dormant;
        let Graphics { gpu, screen, renderer, raster, corner } = graphics;
        self.live = Some(Live { window, custom, access, cursor, ime, gpu, screen, renderer, raster, corner });
        self.asleep = false;
        self.app.awake(&mut self.ctx);
        self.redraw = true;
        self.exposed = true;
        true
    }

    pub(super) fn show_when_ready(&mut self, activate: bool) {
        if self.preparing() {
            self.tray.pending = Some((activate, Instant::now()));
            return;
        }
        self.wake();
        if self.live.is_none() {
            return;
        }
        self.tray.pending = Some((activate, Instant::now()));
        self.try_show();
    }

    // A hidden HWND does not reliably receive redraws. Retry on a deadline,
    // leaving the loop free to dispatch wakes, close requests and other windows.
    pub(super) fn try_show(&mut self) -> Option<Instant> {
        if self.live.is_none() {
            return None;
        }
        let (activate, next) = self.tray.pending?;
        let now = Instant::now();
        if now >= next {
            self.tray.pending = Some((activate, now + Duration::from_millis(16)));
            self.redraw = true;
            self.exposed = true;
            self.frame();
        }
        self.tray.pending.map(|(_, next)| next)
    }
}

fn warms(options: &Options) -> bool {
    !options.software
}

#[test]
fn a_window_drawn_by_the_processor_does_not_come_back_on_the_graphics_card() {
    assert!(warms(&Options::default()));
    assert!(!warms(&Options { software: true, ..Options::default() }));
}

#[test]
fn iconic_window_uses_saved_size_only_during_restore() {
    let saved = PhysicalSize::new(1296, 839);
    let zero = PhysicalSize::new(0, 0);
    let mut tray = Tray { last_size: Some(saved), ..Default::default() };
    assert_eq!(tray.draw_size(zero), zero);
    tray.pending = Some((false, Instant::now()));
    assert_eq!(tray.draw_size(zero), saved);
    let actual = PhysicalSize::new(1920, 1080);
    assert_eq!(tray.draw_size(actual), actual);
    tray.cancel_show();
    assert_eq!(tray.draw_size(zero), zero);
}

/// Ask Windows to return free pages after the renderer and text caches
/// have been destroyed. No working-set trimming or forced DLL unloads.
pub(super) fn compact() -> bool {
    use windows_sys::Win32::System::Memory::*;
    // HEAP_OPTIMIZE_RESOURCES_INFORMATION, version 1 and no flags.
    let info = [1_u32, 0];
    unsafe {
        HeapSetInformation(GetProcessHeap(), HeapOptimizeResources, info.as_ptr().cast(), std::mem::size_of_val(&info))
            != 0
    }
}
