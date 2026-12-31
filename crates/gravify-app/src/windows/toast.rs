//! The notification about a new song. Behavior: `docs/spec/window-and-native.md` section 5.3.

use super::now::{Now, Press, Way};
use super::{registry, Ask, Asker};
use ::windows::core::{IInspectable, Interface, Ref, Result, HSTRING};
use ::windows::Data::Xml::Dom::XmlDocument;
use ::windows::Foundation::TypedEventHandler;
use ::windows::UI::Notifications::{
    NotificationSetting, ToastActivatedEventArgs, ToastNotification, ToastNotificationManager,
};
use gravify_model::Uri;
use gravify_ui::words::t;
use std::path::Path;

const SKIP: &str = "skip";
/// A toast with the same tag takes the place of the one before.
const TAG: &str = "song";

/// What a toast was shown for.
type Shown = Option<(Uri, std::sync::Arc<str>)>;

fn identity(now: &Now) -> Shown {
    now.playing.as_ref().map(|p| (p.item.uri().clone(), p.uid.clone()))
}

/// The official client also compares an unknown number with 100 here, which is left out (`unconfirmed`).
fn wanted(now: &Now, switched_on: bool, focused: bool, last: &Shown) -> bool {
    switched_on
        && !focused
        && now.playing.is_some()
        && !now.is_ad()
        && now.is_playing
        && now.here
        && !now.title().is_empty()
        && identity(now) != *last
}

fn below(artist: &str, album: &str) -> String {
    match (artist, album) {
        ("", one) | (one, "") => one.into(),
        _ => format!("{artist} \u{2014} {album}"),
    }
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            // Not allowed in XML in any form.
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

fn xml(now: &Now, picture: Option<&Path>) -> String {
    let picture = picture.map_or(String::new(), |p| {
        format!(r#"<image placement="appLogoOverride" src="{}"/>"#, escape(&p.display().to_string()))
    });
    let skip = if now.can.next {
        let text = escape(t("Skip"));
        format!(r#"<actions><action content="{text}" arguments="{SKIP}" activationType="foreground"/></actions>"#)
    } else {
        String::new()
    };
    format!(
        concat!(
            r#"<toast duration="short" launch="{}"><visual><binding template="ToastGeneric">"#,
            r#"<text>{}</text><text>{}</text>{}</binding></visual>{}<audio silent="true"/></toast>"#
        ),
        escape(now.uri().map_or("", |u| u.as_str())),
        escape(now.title()),
        escape(&below(&now.artist(), now.album())),
        picture,
        skip
    )
}

/// What a click on the toast or its button stands for.
fn chosen(arguments: &str) -> Ask {
    match arguments {
        SKIP => Ask::Press(Press::Next, Way::Controls),
        uri => Ask::Open(Uri::parse(uri).ok()),
    }
}

pub struct Toasts {
    app: String,
    /// Only into the notification center, not onto the screen.
    quiet: bool,
    last: Shown,
    /// Has to stay, or a click on it reaches nobody.
    shown: Option<ToastNotification>,
}

fn key(app: &str) -> String {
    format!(r"Software\Classes\AppUserModelId\{app}")
}

/// Whether the user, or whoever looks after the PC, has switched off the notifications of this sender or all of them.
pub fn blocked(app: &str) -> bool {
    let own = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(app)).and_then(|n| n.Setting());
    let all = registry::read_number(r"Software\Microsoft\Windows\CurrentVersion\PushNotifications", "ToastEnabled");
    is_blocked(own.ok(), all)
}

/// Windows says nothing about a sender that it does not know yet, and then only the switch for everybody counts.
fn is_blocked(own: Option<NotificationSetting>, all: Option<u32>) -> bool {
    own.map_or(all == Some(0), |s| s != NotificationSetting::Enabled)
}

/// Takes the sender's name and icon back.
pub fn forget(app: &str) {
    registry::remove_key(&key(app));
}

impl Toasts {
    pub fn new(app: &str, quiet: bool) -> Self {
        Self { app: app.into(), quiet, last: None, shown: None }
    }

    /// Windows takes the name and the icon of the sender from here. Without them it shows no toast.
    pub fn introduce(&self, icon: &Path) {
        let _ = registry::write(&key(&self.app), "DisplayName", "gravify");
        let _ = registry::write(&key(&self.app), "IconUri", &icon.display().to_string());
    }

    pub fn wants(&self, now: &Now, switched_on: bool, focused: bool) -> bool {
        wanted(now, switched_on, focused, &self.last)
    }

    pub fn show(&mut self, now: &Now, picture: Option<&Path>, ask: &Asker) -> Result<()> {
        self.last = identity(now);
        let content = XmlDocument::new()?;
        content.LoadXml(&HSTRING::from(xml(now, picture)))?;
        let toast = ToastNotification::CreateToastNotification(&content)?;
        toast.SetTag(&HSTRING::from(TAG))?;
        toast.SetExpiresOnReboot(true)?;
        toast.SetSuppressPopup(self.quiet)?;
        let ask = ask.clone();
        toast.Activated(&TypedEventHandler::new(move |_, e: Ref<'_, IInspectable>| {
            ask.ask(chosen(&e.ok()?.cast::<ToastActivatedEventArgs>()?.Arguments()?.to_string()));
            Ok(())
        }))?;
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(&self.app))?.Show(&toast)?;
        self.shown = Some(toast);
        Ok(())
    }

    /// Nobody answers a click once the program has ended.
    pub fn clear(&mut self) {
        if self.shown.take().is_some() {
            let _ = ToastNotificationManager::History().and_then(|h| h.ClearWithId(&HSTRING::from(&self.app)));
        }
    }

    /// Takes the sender's name and icon back.
    pub fn leave(&mut self) {
        self.clear();
        forget(&self.app);
    }
}

#[cfg(test)]
mod tests {
    use super::super::now::tests::{app, report};
    use super::*;
    use gravify_state::player::Playing;
    use gravify_state::PlayingKind;
    use std::sync::Arc;

    fn now(id: &str) -> Now {
        Now::of(&app(report(id)), 0.0)
    }

    #[test]
    fn permission_comes_from_the_sender_or_the_switch_for_all() {
        use NotificationSetting as S;
        assert!(!is_blocked(Some(S::Enabled), None));
        assert!(is_blocked(Some(S::DisabledForApplication), Some(1)));
        assert!(is_blocked(Some(S::DisabledForUser), Some(0)));
        // Before the first toast nobody knows us.
        assert!(is_blocked(None, Some(0)));
        assert!(!is_blocked(None, None));
    }

    #[test]
    fn a_toast_needs_every_condition() {
        let song = now("a");
        assert!(wanted(&song, true, false, &None));
        assert!(!wanted(&song, false, false, &None), "switched off");
        assert!(!wanted(&song, true, true, &None), "the window has the focus");
        assert!(!wanted(&song, true, false, &identity(&song)), "it was shown already");
        assert!(wanted(&song, true, false, &identity(&now("b"))));
        let changed = |change: fn(&mut Now)| {
            let mut other = song.clone();
            change(&mut other);
            wanted(&other, true, false, &None)
        };
        assert!(!changed(|n| n.is_playing = false), "paused");
        assert!(!changed(|n| n.here = false), "on another device");
        assert!(!changed(|n| {
            let ad = Playing { kind: PlayingKind::Ad, ..(**n.playing.as_ref().unwrap()).clone() };
            n.playing = Some(Arc::new(ad));
        }));
        assert!(!wanted(&Now::nothing(), true, false, &None));
    }

    #[test]
    fn it_is_silent_and_has_skip_only_when_that_is_allowed() {
        let mut song = now("a");
        let text = xml(&song, Some(Path::new(r"C:\a & b\c.jpg")));
        assert!(text.contains(r#"<audio silent="true"/>"#));
        assert!(text.contains(r#"src="C:\a &amp; b\c.jpg""#));
        assert!(text.contains(r#"content="Skip""#) && text.contains(r#"launch="spotify:track:a""#));
        assert!(XmlDocument::new().unwrap().LoadXml(&HSTRING::from(text)).is_ok());
        song.can.next = false;
        assert!(!xml(&song, None).contains("actions"));
    }

    #[test]
    fn a_click_on_it_shows_the_window_and_skip_skips() {
        let text = xml(&now("a"), None);
        // What Windows gives back is what stands in the text.
        let given = |name: &str| text.split_once(&format!(r#" {name}=""#)).unwrap().1.split_once('"').unwrap().0;
        assert_eq!(chosen(given("launch")), Ask::Open(Some(Uri::track("a"))));
        assert_eq!(chosen(given("arguments")), Ask::Press(Press::Next, Way::Controls));
        assert_eq!(chosen(""), Ask::Open(None), "only the window");
    }

    #[test]
    fn names_cannot_break_the_text() {
        assert_eq!(escape("a<b>&\"\u{7}"), "a&lt;b&gt;&amp;&quot; ");
        assert_eq!(below("Artist", "Album"), "Artist — Album");
        assert_eq!(
            (below("", "Album"), below("Artist", ""), below("", "")),
            ("Album".into(), "Artist".into(), "".into())
        );
    }
}
