//! Custom Windows title bars. Start with [`Options::desktop`] and report
//! [`Context::maximize_rect`] on every frame that paints caption buttons.
//! The app owns persistence. No placement is written to the registry here.

use crate::{Context, HostCommand, Options, Rect, vec2};

#[cfg(windows)]
pub(crate) mod native;
#[cfg(windows)]
pub(crate) mod placement;

/// Normal bounds in desktop DIPs. The normal rectangle survives maximizing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowPlacement {
    /// Horizontal position, possibly negative on a secondary display.
    pub left: i32,
    /// Vertical position.
    pub top: i32,
    /// Restored width.
    pub width: u32,
    /// Restored height.
    pub height: u32,
    /// Start maximized on the monitor containing these bounds.
    pub maximized: bool,
}

/// Opt into an app-drawn frame with the native Windows resize and Snap contract.
#[derive(Clone, Copy, Debug)]
pub struct WindowsFrame {
    /// Saved placement. Without it, center on the primary work area.
    pub placement: Option<WindowPlacement>,
    /// Activate on initial show. Set to false for background launches.
    pub activate: bool,
    /// Recover missing monitors. Disable only for deliberate off-screen placement.
    pub recover_offscreen: bool,
}

impl Default for WindowsFrame {
    fn default() -> Self {
        Self { placement: None, activate: true, recover_offscreen: true }
    }
}

impl Options {
    /// A 1600 × 900 DIP desktop window with an 800 × 600 minimum.
    pub fn desktop() -> Self {
        Self {
            windows_frame: Some(WindowsFrame::default()),
            size: (1600., 900.),
            min_size: (800., 600.),
            title_bar_follows_theme: false,
            ..Self::default()
        }
    }
}

/// Read the normal position and show state on the window thread. Returns
/// `None` in fullscreen, where the last saved placement should be retained.
#[cfg(windows)]
pub fn placement(window: &winit::window::Window) -> Option<WindowPlacement> {
    native::placement(window)
}

#[derive(Default)]
pub(crate) struct Areas {
    buttons: Option<[Rect; 3]>,
    caption: Vec<Rect>,
    client: Vec<Rect>,
}

impl Areas {
    pub(crate) fn clear(&mut self) {
        self.buttons = None;
        self.caption.clear();
        self.client.clear();
    }
}

impl Context {
    /// Report the three buttons in UI points for this frame. Omit when hidden.
    pub fn caption_buttons(&mut self, minimize: Rect, maximize: Rect, close: Rect) {
        self.frame_areas.buttons = Some([minimize, maximize, close]);
    }

    /// Map the shell's MaximizeRect to three adjacent, equal-width buttons.
    pub fn maximize_rect(&mut self, area: Rect) {
        let shift = vec2(area.width(), 0.);
        self.caption_buttons(area.translate(shift * -1.), area, area.translate(shift));
    }

    /// The OS handles drag, double-click and right-click in this area.
    /// Leave this unset if the UI issues StartDrag and SystemMenu itself.
    pub fn caption_area(&mut self, area: Rect) {
        self.frame_areas.caption.push(area);
    }

    /// Exclude an interactive control or open overlay from native hit testing.
    pub fn client_area(&mut self, area: Rect) {
        self.frame_areas.client.push(area);
    }

    /// Execute a window request after the UI has finished the frame.
    pub fn window_command(&mut self, command: HostCommand) {
        self.host_commands.push(command);
    }

    /// Restore a hidden window without taking focus on Windows.
    pub fn show_window_no_activate(&mut self) {
        self.window_command(HostCommand::ShowNoActivate);
    }
}
