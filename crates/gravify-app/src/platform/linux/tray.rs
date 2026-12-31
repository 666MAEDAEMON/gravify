//! Linux system tray via `org.kde.StatusNotifierItem` and `com.canonical.dbusmenu`.

use super::{Ask, Asker};
use crate::platform::common::{self, Icon};
use image::imageops::FilterType;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use zbus::names::InterfaceName;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{ObjectPath, OwnedValue, Value};
use zbus::{Connection, Proxy};

const ITEM_PATH: &str = "/StatusNotifierItem";
const MENU_PATH: &str = "/MenuBar";
const ITEM_IFACE: &str = "org.kde.StatusNotifierItem";
const MENU_IFACE: &str = "com.canonical.dbusmenu";

const ID_SHOW_HIDE: i32 = 1;
const ID_SEP_1: i32 = 2;
const ID_RELOAD: i32 = 3;
const ID_RESET: i32 = 4;
const ID_SEP_2: i32 = 5;
const ID_QUIT: i32 = 6;

type Pixmap = (i32, i32, Vec<u8>);
type MenuItem = (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>);

struct State {
    visible: AtomicBool,
    revision: AtomicU32,
    pixmap: Mutex<Vec<Pixmap>>,
    ask: Asker,
}

impl State {
    fn load_pixmap(icon: &Icon) -> Vec<Pixmap> {
        let rgba = icon.load_rgba().or_else(|_| Icon::Gravify.load_rgba()).ok();
        let Some(rgba) = rgba else { return Vec::new() };
        [24u32, 48u32]
            .into_iter()
            .map(|size| {
                let resized = image::imageops::resize(&rgba, size, size, FilterType::Lanczos3);
                (size as i32, size as i32, common::rgba_to_argb_be(resized.as_raw()))
            })
            .collect()
    }
}

struct StatusItem {
    state: Arc<State>,
}

#[zbus::interface(name = "org.kde.StatusNotifierItem")]
impl StatusItem {
    fn activate(&self, _x: i32, _y: i32) {
        self.state.ask.ask(Ask::Show);
    }

    fn secondary_activate(&self, _x: i32, _y: i32) {
        self.state.ask.ask(Ask::Show);
    }

    fn context_menu(&self, _x: i32, _y: i32) {}

    fn scroll(&self, _delta: i32, _orientation: &str) {}

    #[zbus(property)]
    fn category(&self) -> &'static str {
        "ApplicationStatus"
    }

    #[zbus(property)]
    fn id(&self) -> &'static str {
        "gravify"
    }

    #[zbus(property)]
    fn title(&self) -> &'static str {
        common::PRODUCT
    }

    #[zbus(property)]
    fn status(&self) -> &'static str {
        "Active"
    }

    #[zbus(property)]
    fn window_id(&self) -> i32 {
        0
    }

    #[zbus(property)]
    fn icon_name(&self) -> &'static str {
        ""
    }

    #[zbus(property)]
    fn icon_pixmap(&self) -> Vec<Pixmap> {
        self.state.pixmap.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn menu(&self) -> ObjectPath<'static> {
        ObjectPath::from_static_str_unchecked(MENU_PATH)
    }

    #[zbus(property)]
    fn tool_tip(&self) -> (String, Vec<Pixmap>, String, String) {
        (String::new(), Vec::new(), common::PRODUCT.into(), String::new())
    }
}

struct MenuBar {
    state: Arc<State>,
}

/// The words of the menu on Windows.
fn word(text: &'static str) -> String {
    common::without_key(gravify_ui::words::t(text))
}

fn toggle(visible: bool) -> String {
    word(if visible { "&Minimize to Tray" } else { "&Show gravify" })
}

fn props_map(pairs: &[(&str, Value<'_>)]) -> HashMap<String, OwnedValue> {
    pairs.iter().filter_map(|(k, v)| Some(((*k).to_string(), OwnedValue::try_from(v.clone()).ok()?))).collect()
}

fn make_entry(id: i32, label: Option<&str>) -> OwnedValue {
    let props = match label {
        Some(text) => {
            props_map(&[("label", Value::from(text)), ("enabled", Value::from(true)), ("visible", Value::from(true))])
        }
        None => props_map(&[("type", Value::from("separator")), ("visible", Value::from(true))]),
    };
    let item: MenuItem = (id, props, Vec::new());
    OwnedValue::try_from(Value::from(item)).expect("dbusmenu entry")
}

#[zbus::interface(name = "com.canonical.dbusmenu")]
impl MenuBar {
    fn get_layout(&self, parent_id: i32, _recursion_depth: i32, _property_names: Vec<String>) -> (u32, MenuItem) {
        let rev = self.state.revision.load(Ordering::Relaxed);
        if parent_id != 0 {
            return (rev, (parent_id, HashMap::new(), Vec::new()));
        }
        let visible = self.state.visible.load(Ordering::Relaxed);
        let toggle = toggle(visible);
        let children = vec![
            make_entry(ID_SHOW_HIDE, Some(&toggle)),
            make_entry(ID_SEP_1, None),
            make_entry(ID_RELOAD, Some(&word("&Reload"))),
            make_entry(ID_RESET, Some(&word("Reset &App Data and Restart"))),
            make_entry(ID_SEP_2, None),
            make_entry(ID_QUIT, Some(&word("E&xit"))),
        ];
        let root_props = props_map(&[("children-display", Value::from("submenu"))]);
        (rev, (0, root_props, children))
    }

    fn get_group_properties(
        &self,
        ids: Vec<i32>,
        _property_names: Vec<String>,
    ) -> Vec<(i32, HashMap<String, OwnedValue>)> {
        let visible = self.state.visible.load(Ordering::Relaxed);
        ids.into_iter()
            .map(|id| {
                let props = match id {
                    ID_SHOW_HIDE => props_map(&[("label", Value::from(toggle(visible)))]),
                    ID_RELOAD => props_map(&[("label", Value::from(word("&Reload")))]),
                    ID_RESET => props_map(&[("label", Value::from(word("Reset &App Data and Restart")))]),
                    ID_QUIT => props_map(&[("label", Value::from(word("E&xit")))]),
                    ID_SEP_1 | ID_SEP_2 => props_map(&[("type", Value::from("separator"))]),
                    _ => HashMap::new(),
                };
                (id, props)
            })
            .collect()
    }

    fn get_property(&self, _id: i32, _name: &str) -> OwnedValue {
        OwnedValue::try_from(Value::from("")).expect("empty string value")
    }

    fn event(&self, id: i32, event_id: &str, _data: OwnedValue, _timestamp: u32) {
        if event_id != "clicked" {
            return;
        }
        match id {
            ID_SHOW_HIDE => {
                let visible = self.state.visible.load(Ordering::Relaxed);
                self.state.ask.ask(if visible { Ask::Hide } else { Ask::Show });
            }
            ID_RELOAD => self.state.ask.ask(Ask::Reload),
            ID_RESET => self.state.ask.ask(Ask::ConfirmReset),
            ID_QUIT => self.state.ask.ask(Ask::Quit),
            _ => {}
        }
    }

    fn about_to_show(&self, _id: i32) -> bool {
        false
    }

    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }

    #[zbus(property)]
    fn text_direction(&self) -> &'static str {
        "ltr"
    }

    #[zbus(property)]
    fn status(&self) -> &'static str {
        "normal"
    }
}

pub struct Tray {
    conn: Connection,
    state: Arc<State>,
    registered: bool,
}

impl Tray {
    pub async fn start(ask: Asker, icon: &Icon) -> zbus::Result<Self> {
        let state = Arc::new(State {
            visible: AtomicBool::new(true),
            revision: AtomicU32::new(1),
            pixmap: Mutex::new(State::load_pixmap(icon)),
            ask,
        });
        let conn = zbus::connection::Builder::session()?
            .serve_at(ITEM_PATH, StatusItem { state: state.clone() })?
            .serve_at(MENU_PATH, MenuBar { state: state.clone() })?
            .build()
            .await?;

        let service = format!("org.kde.StatusNotifierItem-{}-1", std::process::id());
        let _ = conn.request_name(service.as_str()).await;

        let registered = match Proxy::new(
            &conn,
            "org.kde.StatusNotifierWatcher",
            "/StatusNotifierWatcher",
            "org.kde.StatusNotifierWatcher",
        )
        .await
        {
            Ok(watcher) => watcher.call::<_, _, ()>("RegisterStatusNotifierItem", &(service.as_str(),)).await.is_ok(),
            Err(_) => false,
        };

        Ok(Self { conn, state, registered })
    }

    pub fn available(&self) -> bool {
        self.registered
    }

    pub async fn set_visible(&self, visible: bool) {
        if self.state.visible.swap(visible, Ordering::Relaxed) == visible {
            return;
        }
        self.say_again().await;
    }

    /// The menu has other words now.
    pub async fn say_again(&self) {
        let rev = self.state.revision.fetch_add(1, Ordering::Relaxed) + 1;
        if let Ok(emitter) = SignalEmitter::new(&self.conn, MENU_PATH) {
            let iface = InterfaceName::from_static_str_unchecked(MENU_IFACE);
            let _ = emitter.emit(iface, "LayoutUpdated", &(rev, 0i32)).await;
        }
    }

    pub async fn set_icon(&self, icon: &Icon) {
        let pixmap = State::load_pixmap(icon);
        *self.state.pixmap.lock().unwrap_or_else(|e| e.into_inner()) = pixmap;
        if let Ok(emitter) = SignalEmitter::new(&self.conn, ITEM_PATH) {
            let iface = InterfaceName::from_static_str_unchecked(ITEM_IFACE);
            let _ = emitter.emit(iface, "NewIcon", &()).await;
        }
    }
}
