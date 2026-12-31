//! macOS menu bar item (`NSStatusBar` / `NSStatusItem` + `NSMenu`).

use super::{Ask, Asker};
use crate::platform::common::{without_key, Icon};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, sel, AnyThread, DefinedClass, MainThreadMarker};
use objc2_app_kit::{NSImage, NSMenu, NSMenuItem, NSStatusBar, NSStatusItem, NSVariableStatusItemLength};
use objc2_foundation::{NSData, NSObject, NSObjectProtocol, NSSize, NSString};

struct MenuTargetIvars {
    ask: Asker,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "GravifyStatusMenuTarget"]
    #[ivars = MenuTargetIvars]
    struct MenuTarget;

    impl MenuTarget {
        #[unsafe(method(showApp:))]
        fn show_app(&self, _sender: Option<&AnyObject>) {
            self.ivars().ask.ask(Ask::Show);
        }

        #[unsafe(method(reloadApp:))]
        fn reload_app(&self, _sender: Option<&AnyObject>) {
            self.ivars().ask.ask(Ask::Reload);
        }

        #[unsafe(method(resetApp:))]
        fn reset_app(&self, _sender: Option<&AnyObject>) {
            self.ivars().ask.ask(Ask::ConfirmReset);
        }

        #[unsafe(method(quitApp:))]
        fn quit_app(&self, _sender: Option<&AnyObject>) {
            self.ivars().ask.ask(Ask::Quit);
        }
    }

    unsafe impl NSObjectProtocol for MenuTarget {}
);

impl MenuTarget {
    fn new(ask: Asker) -> Retained<Self> {
        let this = Self::alloc().set_ivars(MenuTargetIvars { ask });
        unsafe { msg_send![super(this), init] }
    }
}

pub struct StatusBarItem {
    item: Retained<NSStatusItem>,
    target: Retained<MenuTarget>,
}

impl StatusBarItem {
    pub fn new(mtm: MainThreadMarker, ask: Asker, icon: &Icon) -> Self {
        let bar = NSStatusBar::systemStatusBar();
        let item = bar.statusItemWithLength(NSVariableStatusItemLength);
        let status = Self { item, target: MenuTarget::new(ask) };
        status.say_again(mtm);
        status.set_icon(mtm, icon);
        status
    }

    /// Writes the menu in the language that is on, most of it with the words it has on Windows.
    pub fn say_again(&self, mtm: MainThreadMarker) {
        let menu = NSMenu::new(mtm);
        unsafe {
            let add_item = |title, action| {
                let title = without_key(gravify_ui::words::t(title));
                let mi = NSMenuItem::initWithTitle_action_keyEquivalent(
                    mtm.alloc(),
                    &NSString::from_str(&title),
                    Some(action),
                    &NSString::from_str(""),
                );
                mi.setTarget(Some(&self.target));
                menu.addItem(&mi);
            };
            add_item("&Show gravify", sel!(showApp:));
            menu.addItem(&NSMenuItem::separatorItem(mtm));
            add_item("&Reload", sel!(reloadApp:));
            add_item("Reset &App Data and Restart", sel!(resetApp:));
            menu.addItem(&NSMenuItem::separatorItem(mtm));
            add_item("Quit gravify", sel!(quitApp:));
        }
        self.item.setMenu(Some(&menu));
    }

    pub fn set_icon(&self, mtm: MainThreadMarker, icon: &Icon) {
        let Some(button) = self.item.button(mtm) else { return };
        if let Ok(png) = icon.png_bytes(36) {
            let data = NSData::with_bytes(&png);
            if let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) {
                image.setSize(NSSize::new(18.0, 18.0));
                button.setImage(Some(&image));
                return;
            }
        }
        button.setTitle(&NSString::from_str("G"));
    }
}

impl Drop for StatusBarItem {
    fn drop(&mut self) {
        let bar = NSStatusBar::systemStatusBar();
        bar.removeStatusItem(&self.item);
    }
}
