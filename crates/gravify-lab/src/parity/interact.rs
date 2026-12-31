//! Replay gestures through the real controls. Only menu origin and state come from the capture.
use super::{compare::Layout, fixture::Fixture};
use gravify_state::Dialog;
use gravify_ui::{
    menus::entries,
    rust_glass::{
        input::{Event, Key, Modifiers},
        vec2,
    },
    widgets::Open,
    Interface,
};

fn target(case: &str) -> Option<&'static str> {
    Some(match case {
        "library/row-hover-selected" => "library-item",
        "shell/whats-new-hover" => "whats-new-feed-button",
        _ => match case.strip_prefix("shell/player-hover-")? {
            "connect" => "connect-device-button",
            "fullscreen" => "fullscreen-mode-button",
            "lyrics" => "lyrics-button",
            "next" => "control-button-skip-forward",
            "pip" => "pip-toggle-button",
            "play" => "control-button-playpause",
            "prev" => "control-button-skip-back",
            "queue" => "control-button-queue",
            "repeat" => "control-button-repeat",
            "shuffle" => "control-button-shuffle",
            "volume" => "volume-bar-toggle-mute-button",
            _ => return None,
        },
    })
}
/// Leaves the keyboard where the capture has it in the library, with the pointer on the empty part of the top bar.
fn library(step: i32, focus: &str, ui: &Interface) -> Vec<Event> {
    use Event::{Modifiers as Hold, PointerDown, PointerMoved, PointerUp};
    let button = match focus {
        // The search was opened and closed again with the keyboard.
        "expand-button" => {
            return match step {
                4 => {
                    let held = Modifiers { ctrl: true, command: true, alt: true, ..Default::default() };
                    vec![Hold(held), Event::Key(Key::Char('f'))]
                }
                5 => vec![Hold(Modifiers::default())],
                6 => vec![Event::Key(Key::Escape)],
                _ => vec![],
            }
        }
        "searchbox" => "Search in Your Library",
        "menu" => "Create",
        "combobox" | "menuitemradio" => "sort-and-view-picker",
        _ => return vec![],
    };
    match step {
        4 => ui
            .marks
            .iter()
            .flatten()
            .find(|m| m.name == button)
            .map(|m| vec![PointerMoved(m.visible.center())])
            .unwrap_or_default(),
        5 => vec![PointerDown],
        6 => vec![PointerUp],
        // Escape closes the menu and gives the focus back to its button.
        7 if focus == "combobox" => vec![Event::Key(Key::Escape)],
        8 => vec![PointerMoved(vec2(300., 32.))],
        _ => vec![],
    }
}

/// Brings a list into the captured state: search field open, rows selected or pointed at, menu of the columns.
fn list(step: i32, f: &Fixture, layout: &Layout, ui: &mut Interface) -> Vec<Event> {
    use Event::{Modifiers as Hold, PointerDown, PointerMoved, PointerUp, SecondaryDown};
    let hover = f.page["hover"].as_array().map(Vec::as_slice).unwrap_or_default();
    let over = |name: &str| hover.iter().any(|h| h == name);
    let mark = |name: &str, n: usize| {
        ui.marks.iter().flatten().filter(|m| m.name == name && m.visible.is_positive()).nth(n).map(|m| m.visible)
    };
    let to = |name: &str, n: usize| mark(name, n).map(|r| vec![PointerMoved(r.center())]).unwrap_or_default();
    // Beside the number, away from links and buttons.
    let row = |n: usize| {
        mark("tracklist-row", n).map(|r| vec![PointerMoved(vec2(r.min.x + 4., r.center().y))]).unwrap_or_default()
    };
    let ctrl = Modifiers { ctrl: true, command: true, ..Default::default() };
    let menu = layout.elements.iter().find(|e| e.role.as_deref() == Some("menu"));
    match (f.case.as_str(), step) {
        ("playlist/public-filter-open", 5) => to("search-button", 0),
        ("playlist/public-filter-open", 6) => vec![PointerDown],
        ("playlist/public-filter-open", 7) => vec![PointerUp],
        ("playlist/public-filter-open", 9) => to("columnheader", 1),
        ("playlist/public-column-menu", 5) => {
            // The menu opens 8 px below the pointer, or above it when there is no room.
            let header = mark("columnheader", 0).map_or(0., |r| r.center().y);
            let y = |m: &super::compare::Node| {
                if m.rect.y < header {
                    m.rect.y + m.rect.h + 8.
                } else {
                    m.rect.y - 8.
                }
            };
            menu.map(|m| vec![PointerMoved(vec2(m.rect.x, y(m)))]).unwrap_or_default()
        }
        ("playlist/public-column-menu", 6) => vec![SecondaryDown],
        // A press on a title leaves the focus there. The order went back to the one of the list before the capture.
        ("playlist/public-row-hover", 5) => to("columnheader", 1),
        ("playlist/public-row-hover", 6) => vec![PointerDown],
        ("playlist/public-row-hover", 7) => vec![PointerUp],
        ("playlist/public-row-hover", 8) => {
            ui.app.music.by = f.list.sort;
            vec![]
        }
        ("playlist/public-row-hover", 10) => row(f.list.hovered.unwrap_or(0)),
        ("playlist/public-rows-selected", 5 | 9) => {
            f.list.selected.get(usize::from(step == 9)).map(|&n| row(n)).unwrap_or_default()
        }
        ("playlist/public-rows-selected", 6) => vec![PointerDown],
        ("playlist/public-rows-selected", 7) => vec![PointerUp],
        ("playlist/public-rows-selected", 10) => vec![Hold(ctrl), PointerDown],
        ("playlist/public-rows-selected", 11) => vec![PointerUp],
        ("playlist/public-rows-selected", 12) => vec![Hold(Modifiers::default())],
        // The pointer can have moved on since the last press.
        ("playlist/public-rows-selected", 13) => f.list.hovered.map(row).unwrap_or_default(),
        // The menu of the list was open and closed again. The pointer is still on its button, without a tooltip.
        ("playlist/public-default", 5) => to("more-button", 0),
        ("playlist/public-default", 6) => vec![PointerDown],
        ("playlist/public-default", 7) => vec![PointerUp],
        ("playlist/public-default", 9) => vec![Event::Key(Key::Escape)],
        (_, 5) if over("more-button") => to("more-button", 0),
        _ => vec![],
    }
}

pub fn input(step: i32, f: &Fixture, layout: &Layout, ui: &mut Interface, now: f64) -> Vec<Event> {
    let case = f.case.as_str();
    if let Some(filter) = match case {
        "whats-new/music" => Some("Music"),
        "whats-new/podcasts" => Some("Podcast & Shows"),
        _ => None,
    } {
        let chip = ui.marks.iter().flatten().find(|m| m.name == filter).map(|m| m.visible.center());
        return match (step, chip) {
            (5, Some(at)) => vec![Event::PointerMoved(at)],
            (6, _) => vec![Event::PointerDown],
            (7, _) => vec![Event::PointerUp],
            // The capture has the pointer in the top bar.
            (8, _) => vec![Event::PointerMoved(vec2(300., 32.))],
            _ => vec![],
        };
    }
    if step == 3 && case.starts_with("dialogs/") {
        let s = f.subject();
        if let Some(u) = s.uris.first() {
            ui.app.dialog = match case {
                "dialogs/shortcuts-help" => Some(Dialog::Shortcuts),
                "dialogs/edit-details" => Some(Dialog::EditPlaylist(u.clone())),
                "dialogs/share-embed" => Some(Dialog::Embed(u.clone())),
                "dialogs/credits" => Some(Dialog::Credits(u.clone())),
                _ => None,
            };
        }
    }
    if step == 3 && case.starts_with("menus/") {
        if let Some(el) = layout.elements.iter().find(|e| e.role.as_deref() == Some("menu")) {
            let at = vec2(el.rect.x, el.rect.y);
            if f.offers("Start a Jam") {
                ui.app.jam.tier = gravify_model::jam::Tier::Premium;
            }
            for (query, answer) in f.menu_answers() {
                ui.app.act(gravify_state::Action::Want(query.clone()), now);
                ui.app.handle(gravify_state::Event::Answer(query, Ok(answer)), now);
            }
            ui.local.menu = Some(Open { at, entries: entries(&ui.app, &f.subject()), since: now });
        }
    }
    if case.ends_with("/paired") && f.height == 1080 {
        // The pointer rested on a row of the library. The capture names no element for it, only the picture shows it.
        return if step == 5 { vec![Event::PointerMoved(vec2(240., 886.))] } else { vec![] };
    }
    if case.starts_with("album/") && layout.elements.iter().any(|e| e.role.as_deref() == Some("menuitemradio")) {
        let place = ui.marks.iter().flatten().find(|m| m.name == "combobox").map(|m| m.visible.center());
        return match (step, place) {
            (5, Some(at)) => vec![Event::PointerMoved(at)],
            (6, _) => vec![Event::PointerDown],
            (7, _) => vec![Event::PointerUp],
            _ => vec![],
        };
    }
    if case.starts_with("playlist/") {
        return list(step, f, layout, ui);
    }
    if case == "home/idle" && step == 5 {
        // The pointer was on the edge of the closed panel, away from its button.
        let edge = ui.marks.iter().flatten().find(|m| m.name == "npv-peek");
        return edge.map(|m| vec![Event::PointerMoved(vec2(m.rect.max.x - 10., 150.))]).unwrap_or_default();
    }
    if step == 5 && case.ends_with("-hover") {
        // The last of the elements under the pointer lies on top.
        if let Some(e) = layout.elements.iter().rev().find(|e| e.hover) {
            return vec![Event::PointerMoved(vec2(e.rect.x + e.rect.w / 2., e.rect.y + e.rect.h / 2.))];
        }
    }
    if let Some(focus) = f.library_focus() {
        return library(step, focus, ui);
    }
    if step == 5 && f.over_library() && target(case).is_none() {
        // Between the chips and the search button, where nothing lights up.
        return vec![Event::PointerMoved(vec2(200., 169.))];
    }
    let aim = if step == 5 {
        if let Some((_, sub)) = case.split_once("-sub-") {
            Some(match sub {
                "add-to-playlist" if case.starts_with("menus/playlist-") => "menu-item: Add to other playlist",
                "add-to-playlist" => "menu-item: Add to playlist",
                "folder" if case.starts_with("menus/playlist-foreign") => "menu-item: Add to folder",
                "folder" => "menu-item: Move to folder",
                "go-to" => "menu-item: Go to artist",
                "sleep-timer" => "menu-item: Sleep timer",
                _ => "menu-item: Share",
            })
        } else {
            target(case)
        }
    } else {
        None
    };
    if let Some(name) = aim {
        let index = if name == "library-item" { f.selected_row() } else { 0 };
        if let Some(m) = ui.marks.iter().flatten().filter(|m| m.name == name && m.visible.is_positive()).nth(index) {
            let center = m.visible.center();
            // Menu hover tests pointer delta. A first sample alone has zero delta.
            return vec![Event::PointerMoved(center - vec2(1., 0.)), Event::PointerMoved(center)];
        }
    }
    vec![]
}
