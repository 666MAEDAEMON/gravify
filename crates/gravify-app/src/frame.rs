//! The buttons and menus of the window that is drawn by the interface.

use crate::host::Host;
use gravify_state::settings::Switch;
use gravify_state::{Action, Change, Setting};
use gravify_ui::rust_glass::app::FrameInfo;
use gravify_ui::rust_glass::context::HostCommand;
use gravify_ui::rust_glass::Context;
use gravify_ui::shell::{DesktopCommand as Desktop, Progress};
use gravify_ui::words::t;
use gravify_ui::WindowRequest;

/// The steps of the official client in percent, each 1.2 to the power of a half apart.
const ZOOMS: [u16; 13] = [69, 76, 83, 91, 100, 110, 120, 131, 144, 158, 173, 189, 207];

pub fn zoomed(from: u16, by: isize) -> u16 {
    let at = ZOOMS.partition_point(|z| *z < from);
    // Between two steps, going up leads to the one that `at` already names.
    let at = if by > 0 && ZOOMS.get(at) != Some(&from) { at as isize } else { at as isize + by };
    ZOOMS[at.clamp(0, ZOOMS.len() as isize - 1) as usize]
}

fn page(command: Desktop) -> Option<&'static str> {
    Some(match command {
        Desktop::Help => "https://support.spotify.com/",
        Desktop::Community => "https://community.spotify.com/",
        Desktop::Account => "https://www.spotify.com/account/overview/",
        Desktop::ReportIssue => "https://github.com/LoreanXavier/gravify/issues/new",
        _ => return None,
    })
}

impl Host {
    /// Tells the interface what the window looks like.
    pub(crate) fn window_state(&mut self, info: &FrameInfo) {
        if let Some(screen) = self.screen_size() {
            self.ui.local.screen = screen;
        }
        let private = self.settings().private_session;
        let (release, mini) = (self.release(), self.mini);
        let w = &mut self.ui.local.shell.window;
        w.maximized = info.maximized;
        w.high_contrast = info.high_contrast;
        w.native_frame = crate::platform::uses_native_frame();
        w.lead = info.system_buttons;
        w.open_menu |= info.open_menu;
        w.private_session = private;
        w.miniplayer = mini;
        w.update_available = matches!(release.progress, Progress::Ready | Progress::Page);
        w.release = release;
    }

    pub(crate) fn window_requests(&mut self, requests: Vec<WindowRequest>, ctx: &mut Context) {
        for request in requests {
            let command = match request {
                WindowRequest::Minimize => HostCommand::Minimize,
                WindowRequest::Maximize => HostCommand::Maximize,
                WindowRequest::Restore => HostCommand::Restore,
                WindowRequest::Close => HostCommand::Close,
                WindowRequest::StartDrag => HostCommand::StartDrag,
                WindowRequest::SystemMenu(at) => HostCommand::SystemMenu(at),
                WindowRequest::MaximizeRect(area) => {
                    ctx.maximize_rect(area);
                    continue;
                }
                WindowRequest::Desktop(command) => {
                    self.desktop(command, ctx);
                    continue;
                }
                WindowRequest::Miniplayer(on) => {
                    self.mini = on;
                    if !on {
                        self.ui.miniplayer_closed();
                    }
                    ctx.request_repaint();
                    continue;
                }
            };
            ctx.window_command(command);
        }
    }

    fn desktop(&mut self, command: Desktop, ctx: &mut Context) {
        if let Some(url) = page(command) {
            crate::host::open(url);
            return;
        }
        match command {
            Desktop::NewPlaylist => {
                let action = gravify_ui::menus::new_playlist(&self.ui.app, None, [].into());
                self.act(action, ctx);
            }
            Desktop::NewFolder => {
                let change = Change::CreateFolder { name: t("New Folder").into(), folder: None, items: [].into() };
                self.act(Action::Do(change), ctx);
            }
            Desktop::LogOut => self.act(Action::LogOut, ctx),
            Desktop::Exit => self.act(Action::Exit, ctx),
            Desktop::PrivateSession => {
                let on = !self.ui.app.settings.private_session;
                self.act(Action::Set(Setting::Switch(Switch::Private, on)), ctx);
            }
            Desktop::ZoomIn => self.change_settings(|s| s.zoom_percent = zoomed(s.zoom_percent, 1)),
            Desktop::ZoomOut => self.change_settings(|s| s.zoom_percent = zoomed(s.zoom_percent, -1)),
            Desktop::ResetZoom => self.change_settings(|s| s.zoom_percent = 100),
            Desktop::HardwareAcceleration => self.native.toggle_hardware(),
            Desktop::Reload => self.native.reload(),
            Desktop::ResetApp => self.native.reset(),
            Desktop::Update => self.update(),
            _ => {}
        }
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_goes_step_by_step_and_stops_at_the_ends() {
        assert_eq!((zoomed(100, 1), zoomed(100, -1)), (110, 91));
        assert_eq!((zoomed(105, 1), zoomed(105, -1)), (110, 100));
        assert_eq!((zoomed(207, 1), zoomed(69, -1)), (207, 69));
        assert_eq!((zoomed(300, -1), zoomed(10, 1)), (207, 69));
    }
}
