//! Windows bindings and the four sections of the help dialog (docs/spec/keyboard-shortcuts.md).
use crate::{
    shell::{boundary, DesktopCommand as Host},
    View, WindowRequest,
};
use gravify_model::UriKind;
use gravify_state::builtin::Order;
use gravify_state::{Action, Change, Command, Dialog, LeftState, Location, PlayingKind, RightPanel, Route};
use rust_glass::{
    input::{Key, Modifiers},
    prelude::*,
};
use Key::{Char as C, Down, Left, Right, Up};

const CTRL: u8 = 1;
const ALT: u8 = 2;
const SHIFT: u8 = 4;
const BOTH: u8 = ALT | SHIFT;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Task {
    Help,
    Quick,
    Native(Host),
    Logout,
    Exit,
    Close,
    Settings,
    Search,
    Scoped,
    Play,
    Like,
    Shuffle,
    Repeat,
    Next,
    Previous,
    Seek(i64),
    Volume(i8),
    Speed(i8),
    Subtitles,
    Travel(isize),
    Home,
    PlayingContext,
    Liked,
    Recents,
    Hub(&'static str),
    Panel(RightPanel),
    Toggle(bool),
    Resize(bool, bool),
}
use Task::*;
type Binding = (&'static str, u8, Key, Task);
pub(crate) type Section = (&'static str, &'static [Binding]);
pub(crate) const SECTIONS: &[Section] = &[
    (
        "Basic",
        &[
            ("Create new playlist", CTRL, C('n'), Native(Host::NewPlaylist)),
            ("Create new folder", CTRL | SHIFT, C('n'), Native(Host::NewFolder)),
            ("Open context menu", ALT, C('j'), Scoped),
            ("Open Quick Search", CTRL, C('k'), Quick),
            ("Select all", CTRL, C('a'), Scoped),
            ("Filter", CTRL, C('f'), Scoped),
            ("Search in Your Library", CTRL | ALT, C('f'), Scoped),
            ("Log out", BOTH, Key::F(6), Logout),
        ],
    ),
    (
        "Playback",
        &[
            ("Play / Pause", 0, Key::Space, Play),
            ("Like", BOTH, C('b'), Like),
            ("Shuffle", CTRL, C('s'), Shuffle),
            ("Repeat", CTRL, C('r'), Repeat),
            ("Skip to next", CTRL, Right, Next),
            ("Skip to previous", CTRL, Left, Previous),
            ("Seek backward", SHIFT, Left, Seek(-1)),
            ("Seek forward", SHIFT, Right, Seek(1)),
            ("Raise volume", CTRL, Up, Volume(1)),
            ("Lower volume", CTRL, Down, Volume(-1)),
            ("Decrease playback speed", SHIFT, C(','), Speed(-1)),
            ("Increase playback speed", SHIFT, C('.'), Speed(1)),
        ],
    ),
    (
        "Navigation",
        &[
            ("Back in history", ALT, Left, Travel(-1)),
            ("Forward in history", ALT, Right, Travel(1)),
            ("Home", BOTH, C('h'), Home),
            ("Search", CTRL, C('l'), Search),
            ("Preferences", CTRL, C(','), Settings),
            ("Currently playing", BOTH, C('j'), PlayingContext),
            ("Liked songs", BOTH, C('s'), Liked),
            ("Queue", BOTH, C('q'), Panel(RightPanel::Queue)),
            ("Listening activity", BOTH, C('u'), Panel(RightPanel::FriendActivity)),
            ("Connect to a device", BOTH, C('d'), Panel(RightPanel::Devices)),
            ("Recents", BOTH, C('y'), Recents),
            ("Made for you", BOTH, C('m'), Hub("0JQ5DAt0tbjZptfcdMSKl3")),
            ("New releases", BOTH, C('n'), Hub("0JQ5DAqbMKFz6FAsUtgAab")),
            ("Charts", BOTH, C('c'), Hub("0JQ5DAudkNjCgYMM0TZXDr")),
            ("Your Library", BOTH, C('0'), Scoped),
            ("Your playlists", BOTH, C('1'), Scoped),
            ("Your podcasts", BOTH, C('2'), Scoped),
            ("Your artists", BOTH, C('3'), Scoped),
            ("Your albums", BOTH, C('4'), Scoped),
            ("Your audiobooks", BOTH, C('5'), Scoped),
            ("Your authors", BOTH, C('6'), Scoped),
            ("Events", BOTH, C('7'), Scoped),
        ],
    ),
    (
        "Layout",
        &[
            ("Toggle left sidebar", BOTH, C('l'), Toggle(true)),
            ("Decrease left sidebar width", BOTH, Left, Resize(true, false)),
            ("Increase left sidebar width", BOTH, Right, Resize(true, true)),
            ("Toggle right sidebar", BOTH, C('r'), Toggle(false)),
            ("Decrease right sidebar width", BOTH, Down, Resize(false, false)),
            ("Increase right sidebar width", BOTH, Up, Resize(false, true)),
            ("Toggle subtitles", SHIFT, C('c'), Subtitles),
        ],
    ),
];

const OTHER: &[(u8, Key, Task)] = &[
    (CTRL, C('/'), Help),
    (SHIFT, C('/'), Help),
    (0, C('?'), Help),
    (CTRL | ALT, Left, Travel(-1)),
    (CTRL | ALT, Right, Travel(1)),
    (CTRL, C('p'), Settings),
    (CTRL | SHIFT, C('w'), Logout),
    (CTRL | SHIFT, C('q'), Exit),
    (ALT, Key::F(4), Close),
    (0, Key::F(1), Native(Host::Help)),
    (CTRL | SHIFT, C('r'), Native(Host::Reload)),
    (CTRL, C('='), Native(Host::ZoomIn)),
    (CTRL | SHIFT, C('='), Native(Host::ZoomIn)),
    (CTRL, C('+'), Native(Host::ZoomIn)),
    (CTRL, C('-'), Native(Host::ZoomOut)),
    (CTRL, C('0'), Native(Host::ResetZoom)),
];

pub(crate) fn caps(mods: u8, key: Key) -> impl DoubleEndedIterator<Item = String> {
    let key = match key {
        C(c) => c.to_ascii_uppercase().to_string(),
        Left => "←".into(),
        Right => "→".into(),
        Up => "↑".into(),
        Down => "↓".into(),
        Key::F(n) => format!("F{n}"),
        Key::Space => "Space".into(),
        _ => unreachable!(),
    };
    [(CTRL, "Ctrl"), (ALT, "Alt"), (SHIFT, "Shift")]
        .into_iter()
        .filter(move |(bit, _)| mods & bit != 0)
        .map(|(_, name)| name.to_string())
        .chain([key])
}

fn bits(m: Modifiers) -> u8 {
    (u8::from(m.command || m.ctrl) * CTRL) | (u8::from(m.alt) * ALT) | (u8::from(m.shift) * SHIFT)
}

/// A letter, a sign or a function key as the settings keep it. The others have a use everywhere in the window.
pub(crate) fn written(m: Modifiers, k: Key) -> Option<String> {
    let fits = !m.system && matches!(k, C(c) if !c.is_whitespace() && !c.is_control()) || matches!(k, Key::F(_));
    fits.then(|| caps(bits(m), k).collect::<Vec<_>>().join("+"))
}

/// What [`written`] says, for people.
pub(crate) fn told(keys: &str) -> String {
    let (mods, key) = keys.rsplit_once('+').filter(|(_, key)| !key.is_empty()).unwrap_or(("", keys));
    let mods = mods.split('+').filter(|m| !m.is_empty()).map(crate::words::known);
    mods.chain([key]).collect::<Vec<_>>().join(" + ")
}

pub(crate) fn is_taken(m: Modifiers, k: Key) -> bool {
    // The lists copy, cut and paste songs with these.
    let list = bits(m) == CTRL && matches!(k, C('c' | 'x' | 'v'));
    list || binding(m, k).is_some()
}

/// What the user has keys of their own for.
pub(crate) fn own(ctx: &mut rust_glass::Context, v: &mut View, order: Order) {
    let task = match order {
        Order::Play => Play,
        Order::Next => Next,
        Order::Previous => Previous,
        Order::Back => Seek(-1),
        Order::Forward => Seek(1),
        Order::Louder => Volume(1),
        Order::Quieter => Volume(-1),
        Order::Mute => return v.act(Action::ToggleMute),
        Order::Like => Like,
        Order::Shuffle => Shuffle,
        Order::Repeat => Repeat,
        Order::Lyrics => return lyrics(v),
    };
    run(ctx, v, task)
}

/// Like the button in the player.
fn lyrics(v: &mut View) {
    let (shown, full) = (v.local.cinema.lyrics(), v.local.cinema.fullscreen());
    let known = v.app.player.playing.as_ref().is_some_and(|item| {
        v.app.store.lyrics_of(item.item.uri()).ready().is_some_and(|lyrics| !lyrics.lines.is_empty())
    });
    if v.app.page().route == Route::Lyrics {
        v.act(if v.app.history.can_go(-1) { Action::Travel(-1) } else { Action::Go(Route::Home.into()) });
    } else if shown && !full {
        v.local.cinema.leave();
    } else if shown || known {
        v.local.cinema.open(!shown, full);
    }
}

fn binding(m: Modifiers, k: Key) -> Option<Task> {
    if m.system {
        return None;
    }
    let bits = bits(m);
    let key = match k {
        C('?') if m.shift => C('/'),
        C('<') if m.shift => C(','),
        C('>') if m.shift => C('.'),
        C('+') if m.shift => C('='),
        _ => k,
    };
    SECTIONS
        .iter()
        .flat_map(|(_, group)| group.iter().map(|&(_, m, k, t)| (m, k, t)))
        .chain(OTHER.iter().copied())
        .find_map(|(m, k, t)| (m == bits && key == k).then_some(t))
}

#[derive(Default)]
pub(crate) struct State {
    seek: Option<f64>,
    volume: Option<f64>,
}

pub(crate) fn toggle_help(ctx: &rust_glass::Context) -> bool {
    !ctx.input.repeat && ctx.input.keys.iter().any(|&(k, m)| binding(m, k) == Some(Help))
}

pub(crate) fn dispatch(ctx: &mut rust_glass::Context, v: &mut View) {
    if !ctx.input.focused || v.local.shell.blocked() || v.local.menu.is_some() {
        return;
    }
    if v.app.dialog.is_some() {
        return;
    }
    if ctx.input.take_back() {
        run(ctx, v, Travel(-1))
    }
    if ctx.input.take_forward() {
        run(ctx, v, Travel(1))
    }
    if ctx.input.modifiers.ctrl && ctx.input.scroll.y != 0. {
        let up = ctx.input.scroll.y > 0.;
        ctx.input.scroll = Vec2::ZERO;
        run(ctx, v, Native(if up { Host::ZoomIn } else { Host::ZoomOut }));
    }
    let typing = v.local.shell.typing || v.local.shell.in_search();
    v.local.scroll_by = None;
    crate::extensions::keys::pressed(ctx, v, typing);
    if !typing {
        crate::extensions::built_in::vim(ctx, v);
    }
    for (k, m) in ctx.input.keys.clone() {
        let Some(task) = binding(m, k) else { continue };
        if typing && !(task == Quick && v.local.shell.in_search()) {
            if m.alt && m.shift && matches!(k, C('0'..='7' | 'l') | Left | Right)
                || (m.ctrl && k == C('f'))
                || (task == Search && !v.local.shell.in_search())
            {
                ctx.input.take_key(k);
            }
            continue;
        }
        if ctx.input.repeat && !matches!(task, Resize(..)) {
            ctx.input.take_key(k);
            continue;
        }
        if task == Scoped {
            continue;
        }
        if task == Play && ctx.key_focus().is_some_and(|id| id != Id::new("main")) {
            continue;
        }
        if !ctx.input.take_key(k) {
            continue;
        }
        run(ctx, v, task);
        if matches!(task, Quick | Help) {
            break;
        }
    }
}

fn run(ctx: &mut rust_glass::Context, v: &mut View, task: Task) {
    let p = &v.app.player;
    let rtl = v.local.shell.window.rtl;
    let state = &mut v.local.shell.shortcuts;
    let throttle = match task {
        Seek(_) => Some(&mut state.seek),
        Volume(_) => Some(&mut state.volume),
        _ => None,
    };
    if let Some(last) = throttle {
        if last.is_some_and(|at| ctx.time - at + f64::EPSILON < crate::motion::shell::TRANSPORT) {
            return;
        }
        *last = Some(ctx.time);
    }
    let go = |route: Route| Action::Go(route.into());
    let panel = |panel| Action::RightButton { panel, same_subject: true };
    let action = match task {
        Help => Action::ShowDialog(Some(Dialog::Shortcuts)),
        Quick => {
            v.local.shell.open_quick(ctx);
            return;
        }
        Native(c) => {
            v.window.push(WindowRequest::Desktop(c));
            return;
        }
        Logout => Action::LogOut,
        Exit => Action::Exit,
        Close => {
            v.window.push(WindowRequest::Close);
            return;
        }
        Play => Action::TogglePlay,
        Like => {
            let Some(item) = &p.playing else { return };
            let uri = item.item.uri();
            if !uri.kind().can_be_curated() || item.kind == PlayingKind::Ad {
                return;
            }
            Action::Do(Change::Save { uris: [uri.clone()].into(), to: !v.app.store.saved.get(uri).unwrap_or(false) })
        }
        Shuffle => Action::SetShuffle(if p.shuffle.get() == gravify_state::Shuffle::Off {
            gravify_state::Shuffle::On
        } else {
            gravify_state::Shuffle::Off
        }),
        Repeat => Action::CycleRepeat,
        Next if p.allowed.next => Action::Player(Command::Next),
        Previous if p.can_go_back() => Action::Player(Command::Previous),
        Seek(dir) => {
            let Some(item) = &p.playing else { return };
            if item.kind == PlayingKind::Ad {
                return;
            }
            let amount = match item.item.uri().kind() {
                UriKind::Track => 5000,
                UriKind::Episode | UriKind::Chapter => 15000,
                _ => return,
            };
            Action::SeekBy(dir * amount)
        }
        Volume(dir) => Action::WheelVolume(120. * f32::from(dir)),
        Speed(dir) if p.allowed.speed => {
            let speed = ((p.speed.get() * 20.).round() + f32::from(dir)).clamp(10., 70.) / 20.;
            if speed == p.speed.get() {
                return;
            }
            Action::Player(Command::SetSpeed(speed))
        }
        Travel(by) if v.app.history.can_go(by) => Action::Travel(by),
        Home => go(Route::Home),
        Settings => go(Route::Settings),
        Search => {
            v.local.shell.focus_search();
            v.local.shell.keep_focus = true;
            go(Route::Browse)
        }
        Liked => go(Route::LikedSongs),
        Recents => go(Route::Recents),
        Hub(id) => go(Route::Genre(id.into())),
        PlayingContext => {
            let Some(item) = &p.playing else { return };
            let target = p.context.as_ref().map_or(item.item.uri(), |c| &c.uri);
            let Some(route) = Route::of(target) else { return };
            let mut location = Location::from(route);
            if !item.uid.is_empty() && target.kind() != UriKind::Artist {
                location = location.with("uid", &item.uid).with("uri", item.item.uri().as_str());
            }
            Action::Go(location)
        }
        Toggle(left) if left != rtl => Action::SetLeft(if v.app.panels.left_state() == LeftState::Collapsed {
            LeftState::Default
        } else {
            LeftState::Collapsed
        }),
        Toggle(_) => panel(RightPanel::NowPlaying),
        Resize(left, up) => {
            if !ctx.input.down {
                boundary::step(v, left != rtl, up)
            }
            return;
        }
        Panel(RightPanel::FriendActivity) if !v.app.online => return,
        Panel(to) => panel(to),
        Subtitles => {
            v.local.video.toggle_subtitles();
            return;
        }
        _ => return,
    };
    if matches!(action, Action::Travel(_) | Action::Go(_) | Action::RightButton { .. }) {
        v.local.cinema.leave();
    }
    if let Action::RightButton { panel, .. } = action {
        if !v.app.panels.right_panel.is_locked() && v.app.panels.right_panel.open() != Some(panel) {
            ctx.set_focus(Some(Id::new("right")));
        }
    }
    v.act(action);
}

/// The keys of the first artist.
pub(crate) const ARTIST: &str = "Alt+A";

/// The active context menu owns these keys. Layout V2 binds only what it also shows, and a disabled or absent row has
/// no binding.
pub(crate) fn menu_hint(entry: &crate::widgets::Entry) -> Option<&'static str> {
    use crate::widgets::Entry;
    // The list of several artists. The name says nothing about the action, an artist can be called "Share".
    if matches!(entry, Entry::Item { action: Action::Open(to), .. } if to.kind() == UriKind::Artist) {
        return Some(ARTIST);
    }
    // Only an artist or a show is followed with a key, a person is not.
    if matches!(entry, Entry::Item { action: Action::Do(Change::Save { uris, .. }), .. } if uris.iter().all(|u| u.kind() == UriKind::User))
    {
        return None;
    }
    let (Entry::Item { label, .. } | Entry::Sub { label, .. }) = entry else { return None };
    const KEYS: &[(&str, &[&str])] = &[
        ("Q", &["Add to queue"]),
        ("P", &["Add to playlist", "Add to other playlist"]),
        (
            "L",
            &[
                "Add to Liked Songs",
                "Remove from Liked Songs",
                "Add to Your Episodes",
                "Remove from Your Episodes",
                "Add to Your Library",
                "Remove from Your Library",
            ],
        ),
        ("S", &["Share"]),
        ("F", &["Follow", "Unfollow"]),
        ("A", &["Go to album"]),
        ("R", &["Go to song radio", "Go to artist radio"]),
        ("N", &["Add contribution note"]),
        ("\u{232b}", &["Delete", "Remove from this playlist"]),
    ];
    KEYS.iter().find(|(_, labels)| labels.iter().any(|text| crate::words::t(text) == label)).map(|(key, _)| *key)
}

pub(crate) fn menu_index(ctx: &mut rust_glass::Context, entries: &[crate::widgets::Entry]) -> Option<usize> {
    use crate::widgets::Entry;
    if ctx.input.repeat {
        return None;
    }
    let (key, mods) = *ctx.input.keys.first()?;
    if mods.shift || mods.system || (mods.alt && mods.ctrl) {
        return None;
    }
    let i = entries.iter().position(|entry| {
        if matches!(entry, Entry::Item { enabled: false, .. }) {
            return false;
        }
        let Some(hint) = menu_hint(entry) else { return false };
        if mods.alt != hint.starts_with("Alt+") || mods.ctrl {
            return false;
        }
        match key {
            Key::Backspace => hint == "\u{232b}",
            C(c) => hint.ends_with(c.to_ascii_uppercase()),
            _ => false,
        }
    })?;
    ctx.input.take_key(key);
    Some(i)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_displayed_shortcut_has_one_binding() {
        let mut seen = Vec::new();
        for &(_, group) in SECTIONS {
            for &(label, mods, key, task) in group {
                assert!(!seen.contains(&(mods, key)), "{label}");
                seen.push((mods, key));
                let m = Modifiers {
                    ctrl: mods & CTRL != 0,
                    alt: mods & ALT != 0,
                    shift: mods & SHIFT != 0,
                    ..Default::default()
                };
                assert!(binding(m, key) == Some(task), "{label}");
                assert!(binding(Modifiers { system: true, ..m }, key).is_none());
            }
        }
    }
    #[test]
    fn captions_need_a_language_and_use_the_first_one() {
        let mut video = crate::panel::Video::default();
        video.toggle_subtitles();
        assert!(video.subtitle.is_none());
        video.languages = ["first".into(), "second".into()].into();
        video.toggle_subtitles();
        assert_eq!(video.subtitle.as_deref(), Some("first"));
        video.toggle_subtitles();
        assert!(video.subtitle.is_none());
    }
}
