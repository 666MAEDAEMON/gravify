//! The buttons under the taskbar's preview and the list on its button. Behavior: `docs/spec/window-and-native.md`
//! section 3.2.

use super::glyphs::Glyph;
use super::icon::{text_property, Handle};
use super::now::{Now, Press};
use ::windows::core::{Interface, Result, HSTRING};
use ::windows::Win32::Foundation::HWND;
use ::windows::Win32::Storage::EnhancedStorage::PKEY_Title;
use ::windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use ::windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use ::windows::Win32::UI::Shell::Common::{IObjectArray, IObjectCollection};
use ::windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use ::windows::Win32::UI::Shell::{
    DestinationList, EnumerableObjectCollection, ICustomDestinationList, IShellLinkW, ITaskbarList3, ShellLink,
    TaskbarList, THBF_DISABLED, THBF_ENABLED, THBF_HIDDEN, THB_FLAGS, THB_ICON, THB_TOOLTIP, THUMBBUTTON,
};
use ::windows::Win32::UI::WindowsAndMessaging::SM_CXSMICON;
use gravify_model::Uri;
use gravify_ui::words::t;
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Button {
    pub press: Press,
    pub glyph: Glyph,
    pub tip: &'static str,
    pub enabled: bool,
    pub hidden: bool,
}

pub fn buttons(now: &Now) -> [Button; 4] {
    let button = |press, glyph, tip, enabled| Button { press, glyph, tip, enabled, hidden: false };
    let (like, tip) = match now.liked {
        Some(true) => (Glyph::Added, "Remove from Liked Songs"),
        _ => (Glyph::Add, "Add to Liked Songs"),
    };
    let something = now.playing.is_some();
    [
        Button { hidden: now.liked.is_none(), ..button(Press::Like, like, tip, true) },
        button(Press::Previous, Glyph::Previous, "Previous", now.can.previous),
        if now.is_playing {
            button(Press::PlayPause, Glyph::Pause, "Pause", something && now.can.pause)
        } else {
            button(Press::PlayPause, Glyph::Play, "Play", something && now.can.play)
        },
        button(Press::Next, Glyph::Next, "Next", something && now.can.next),
    ]
}

/// The first button has this number.
const FIRST: u32 = 1;

/// Which button the taskbar says was clicked.
pub fn clicked(id: u32) -> Option<Press> {
    let all = [Press::Like, Press::Previous, Press::PlayPause, Press::Next];
    all.get(id.checked_sub(FIRST)? as usize).copied()
}

/// Does nothing until the taskbar has a button for the window.
pub struct Toolbar {
    list: Option<ITaskbarList3>,
    shown: Option<([Button; 4], u32)>,
    icons: Vec<Handle>,
    there: bool,
}

impl Toolbar {
    pub fn new() -> Self {
        Self { list: None, shown: None, icons: Vec::new(), there: false }
    }

    /// The taskbar has made a button. It makes a new one when the window was hidden and when Explorer has restarted.
    pub fn added(&mut self, window: HWND, now: &Now) {
        (self.there, self.shown) = (false, None);
        if self.list.is_none() {
            let list: Result<ITaskbarList3> = unsafe { CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER) };
            self.list = list.ok().filter(|l| unsafe { l.HrInit() }.is_ok());
        }
        self.show(window, now, true);
    }

    #[cfg(test)]
    pub fn is_there(&self) -> bool {
        self.there
    }

    pub fn update(&mut self, window: HWND, now: &Now) {
        if self.there {
            self.show(window, now, false);
        }
    }

    /// The words under the pointer are in another language now.
    pub fn say_again(&mut self, window: HWND, now: &Now) {
        self.shown = None;
        self.update(window, now);
    }

    fn show(&mut self, window: HWND, now: &Now, add: bool) {
        let Some(list) = &self.list else { return };
        let dpi = unsafe { GetDpiForWindow(window) }.max(96);
        let size = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, dpi) }.max(16) as u32;
        let new = (buttons(now), size);
        if self.shown == Some(new) {
            return;
        }
        let mut icons = Vec::new();
        let native: Vec<THUMBBUTTON> = (FIRST..)
            .zip(&new.0)
            .map(|(id, b)| {
                let mut n = THUMBBUTTON { dwMask: THB_ICON | THB_TOOLTIP | THB_FLAGS, iId: id, ..Default::default() };
                n.dwFlags = if b.enabled { THBF_ENABLED } else { THBF_DISABLED };
                if b.hidden {
                    n.dwFlags |= THBF_HIDDEN;
                }
                if let Some(icon) = b.glyph.icon(size, b.enabled) {
                    n.hIcon = icon.raw();
                    icons.push(icon);
                }
                for (to, c) in n.szTip.iter_mut().zip(t(b.tip).encode_utf16().take(259)) {
                    *to = c;
                }
                n
            })
            .collect();
        // Adding fails when they are there already.
        let done = unsafe {
            (add && list.ThumbBarAddButtons(window, &native).is_ok())
                || list.ThumbBarUpdateButtons(window, &native).is_ok()
        };
        if done {
            (self.shown, self.icons, self.there) = (Some(new), icons, true);
        }
    }
}

/// Something that was played: an album, a playlist, an artist or a show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recent {
    pub uri: Uri,
    pub name: Arc<str>,
}

/// How many the list has. Windows shows ten unless the user changes that. The official number is `unconfirmed`.
const RECENTS: usize = 10;

/// Puts it on top. Returns whether anything changed.
pub fn remember(list: &mut Vec<Recent>, new: Recent) -> bool {
    if list.first() == Some(&new) || new.name.is_empty() {
        return false;
    }
    list.retain(|r| r.uri != new.uri);
    list.insert(0, new);
    list.truncate(RECENTS);
    true
}

pub fn save(list: &[Recent]) -> Value {
    list.iter().map(|r| json!({ "uri": r.uri.as_str(), "name": &*r.name })).collect()
}

pub fn load(saved: Option<&Value>) -> Vec<Recent> {
    let one = |v: &Value| Some(Recent { uri: Uri::parse(v["uri"].as_str()?).ok()?, name: v["name"].as_str()?.into() });
    saved.and_then(Value::as_array).into_iter().flatten().filter_map(one).take(RECENTS).collect()
}

fn argument(recent: &Recent) -> String {
    format!("--uri={}", recent.uri.as_str())
}

/// Each of them starts the program with its page.
pub fn entries(exe: &str, icon: &Path, recents: &[&Recent]) -> Result<IObjectCollection> {
    unsafe {
        let items: IObjectCollection = CoCreateInstance(&EnumerableObjectCollection, None, CLSCTX_INPROC_SERVER)?;
        for recent in recents {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            link.SetPath(&HSTRING::from(exe))?;
            link.SetArguments(&HSTRING::from(argument(recent)))?;
            link.SetIconLocation(&HSTRING::from(icon), 0)?;
            let store: IPropertyStore = link.cast()?;
            store.SetValue(&PKEY_Title, &text_property(&recent.name)?)?;
            store.Commit()?;
            items.AddObject(&link)?;
        }
        Ok(items)
    }
}

/// Writes the list on the taskbar's button. Returns what the user has removed from it, which must not come back at once.
pub fn write_jump_list(app: &str, exe: &str, icon: &Path, recents: &[Recent]) -> Result<Vec<Uri>> {
    unsafe {
        let list: ICustomDestinationList = CoCreateInstance(&DestinationList, None, CLSCTX_INPROC_SERVER)?;
        list.SetAppID(&HSTRING::from(app))?;
        let mut slots = 0;
        let removed: IObjectArray = list.BeginList(&mut slots)?;
        let removed: Vec<String> = (0..removed.GetCount()?)
            .filter_map(|i| {
                let mut args = [0u16; 1024];
                removed.GetAt::<IShellLinkW>(i).ok()?.GetArguments(&mut args).ok()?;
                Some(String::from_utf16_lossy(&args[..args.iter().position(|c| *c == 0)?]))
            })
            .collect();
        let (gone, stay): (Vec<_>, Vec<&Recent>) = recents.iter().partition(|r| removed.contains(&argument(r)));
        if !stay.is_empty() {
            let items = entries(exe, icon, &stay)?;
            // Fails when the user has switched such lists off.
            let _ = list.AppendCategory(&HSTRING::from(t("Recently Played")), &items);
        }
        list.CommitList()?;
        Ok(gone.into_iter().map(|r| r.uri.clone()).collect())
    }
}

pub fn delete_jump_list(app: &str) {
    unsafe {
        if let Ok(list) = CoCreateInstance::<_, ICustomDestinationList>(&DestinationList, None, CLSCTX_INPROC_SERVER) {
            let _ = list.DeleteList(&HSTRING::from(app));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::now::tests::{app, report};
    use super::*;
    use gravify_state::player::Allowed;
    use gravify_state::Report;

    #[test]
    fn an_entry_of_the_list_starts_the_program_with_its_page() {
        use super::super::args::Start;
        for uri in [Uri::album("a"), Uri::playlist("p"), Uri::artist("b")] {
            let entry = Recent { uri: uri.clone(), name: "A name".into() };
            assert_eq!(Start::parse([argument(&entry)]), Start { uri: Some(uri), ..Start::default() });
        }
    }

    #[test]
    fn four_buttons_follow_the_player() {
        let mut now = Now::of(&app(report("a")), 0.0);
        now.liked = Some(false);
        let look = |now: &Now| buttons(now).map(|b| (b.glyph, b.enabled, b.hidden));
        assert_eq!(
            look(&now),
            [
                (Glyph::Add, true, false),
                (Glyph::Previous, true, false),
                (Glyph::Pause, true, false),
                (Glyph::Next, true, false),
            ]
        );
        now.liked = Some(true);
        assert_eq!((buttons(&now)[0].glyph, buttons(&now)[0].tip), (Glyph::Added, "Remove from Liked Songs"));

        let refused = Now::of(&app(Report { allowed: Allowed::default(), is_playing: false, ..report("a") }), 0.0);
        assert_eq!(look(&refused)[1..].iter().map(|b| b.1).collect::<Vec<_>>(), [false; 3]);
        assert_eq!(buttons(&refused)[2].tip, "Play");
        let nothing = look(&Now::nothing());
        assert!(nothing[0].2 && nothing[1..].iter().all(|b| !b.1 && !b.2));
    }

    #[test]
    fn a_click_is_the_button_with_that_number() {
        for (id, button) in (FIRST..).zip(buttons(&Now::nothing())) {
            assert_eq!(clicked(id), Some(button.press));
        }
        assert_eq!((clicked(0), clicked(5)), (None, None));
    }

    #[test]
    fn recents_are_unique_newest_first_and_ten() {
        let recent = |id: &str| Recent { uri: Uri::album(id), name: format!("Album {id}").into() };
        let mut list = Vec::new();
        for i in 0..12 {
            assert!(remember(&mut list, recent(&i.to_string())));
        }
        assert!(!remember(&mut list, recent("11")));
        assert!(remember(&mut list, recent("5")));
        assert!(!remember(&mut list, Recent { name: "".into(), ..recent("77") }));
        let ids: Vec<_> = list.iter().map(|r| &*r.name).collect();
        assert_eq!(ids[..3], ["Album 5", "Album 11", "Album 10"]);
        assert_eq!(list.len(), 10);
        assert_eq!(load(Some(&save(&list))), list);
        assert_eq!(load(Some(&json!([{ "uri": 5 }, "x"]))), []);
        assert_eq!(load(None), []);
    }
}
