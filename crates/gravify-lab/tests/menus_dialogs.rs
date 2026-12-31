use gravify_lab::{as_wide_as_words, Lab, Setup, Step, Target};
use gravify_model::Uri;
use gravify_state::{Action, Change, Command, Dialog, Effect, Event, Message, Route, Setting};

fn name(text: &str) -> Target {
    Target::Name(text.into())
}

fn walk(lab: &mut Lab, steps: &[Step]) {
    for step in steps {
        lab.step(step).unwrap_or_else(|e| panic!("{step:?}: {e}"));
    }
}

fn show(lab: &mut Lab, d: Dialog) {
    lab.act(Action::ShowDialog(Some(d)));
    lab.wait(350);
    assert!(lab.find(&name("dialog")).is_ok());
}

fn lab() -> Lab {
    Lab::new(&Setup { page: "/playlist/x".into(), ..Default::default() }).unwrap()
}

#[test]
fn submenu_keyboard_search_escape_and_share() {
    use Step::*;
    let mut lab = lab();
    walk(
        &mut lab,
        &[
            RightClick(name("tracklist-row-title")),
            Key("Down".into()),
            Key("Right".into()),
            Type("ab".into()),
            Key("Left".into()),
        ],
    );
    assert!(lab.find(&name("Find a playlist")).is_ok());
    walk(&mut lab, &[Key("Escape".into())]);
    assert!(lab.find(&name("Find a playlist")).is_err());
    walk(&mut lab, &[Hover(name("menu-item: Share")), Click(name("menu-item: Copy link to Song"))]);
    assert!(lab
        .effects()
        .iter()
        .any(|e| matches!(e,Effect::Copy(link) if link.starts_with("https://open.spotify.com/track/"))));
    assert!(lab.find(&name("context-menu")).is_err());
}

fn rect(lab: &Lab, name: &str, index: usize) -> [f32; 4] {
    let outcome = lab.outcome();
    let found = outcome.elements.iter().filter(|m| m.name == name).nth(index);
    let seen =
        || outcome.elements.iter().map(|m| (&m.name, m.rect)).filter(|m| m.0.contains("menu")).collect::<Vec<_>>();
    found.unwrap_or_else(|| panic!("{name}#{index} is not among {:?}", seen())).rect
}

#[test]
fn the_playlist_list_has_the_measured_layout_and_scrolls_under_the_arrows() {
    use Step::*;
    let mut lab = lab();
    walk(&mut lab, &[RightClick(name("tracklist-row-title")), Hover(name("menu-item: Add to playlist")), Wait(50)]);
    let list = rect(&lab, "context-menu", 1);
    assert_eq!((list[2], list[3]), (234., 438.));
    let field = rect(&lab, "Find a playlist", 0);
    assert_eq!([field[0] - list[0], field[1] - list[1], field[2], field[3]], [2., -34., 230., 32.]);
    let first = rect(&lab, "New playlist", 0);
    assert_eq!(first, [list[0], list[1], 219., 32.]);
    assert_eq!(rect(&lab, "playlist-destination", 0)[1], list[1] + 49.);
    // The arrows walk past what is visible and bring it into view.
    walk(&mut lab, &vec![Key("Down".into()); 18]);
    assert!(lab.find(&name("New playlist")).is_err() || rect(&lab, "New playlist", 0)[1] < list[1]);
    walk(&mut lab, &[Key("Enter".into())]);
    assert!(lab.effects().iter().any(|e| matches!(e, Effect::Change(Change::AddToPlaylist { .. }))));
    assert!(lab.find(&name("context-menu")).is_err());
}

#[test]
fn a_folder_takes_the_playlist_at_once() {
    use Step::*;
    let mut lab = lab();
    let subject = gravify_ui::menus::Subject {
        library: true,
        owned: true,
        in_folder: true,
        ..gravify_ui::menus::Subject::one(&Uri::playlist("x"), "", None)
    };
    lab.open_menu(subject);
    walk(&mut lab, &[Click(name("menu-item: Move to folder")), Wait(50)]);
    // Create folder, Remove from folders, the line and one folder.
    assert_eq!(rect(&lab, "context-menu", 1)[3], 113.);
    assert!(lab.find(&name("Remove from folders")).is_ok());
    walk(&mut lab, &[Click(name("playlist-destination"))]);
    assert!(lab.effects().iter().any(|e| matches!(e, Effect::Change(Change::MoveToFolder { folder: Some(_), .. }))));
}

#[test]
fn album_link_has_its_own_menu() {
    let mut lab = lab();
    walk(&mut lab, &[Step::RightClick(name("tracklist-row-album"))]);
    assert!(lab.find(&name("context-menu")).is_ok());
    assert!(lab.find(&name("menu-item: View credits")).is_err());
    walk(&mut lab, &[Step::Hover(name("menu-item: Share"))]);
    assert!(lab.find(&name("menu-item: Copy link to Album")).is_ok());
}

#[test]
fn song_menu_opens_credits_and_escape_restores_the_page() {
    use Step::*;
    let mut lab = lab();
    walk(&mut lab, &[RightClick(name("tracklist-row-title")), Click(name("menu-item: View credits")), Wait(350)]);
    assert!(matches!(lab.app().dialog, Some(Dialog::Credits(_))));
    walk(&mut lab, &[Key("Escape".into()), Wait(350)]);
    assert!(lab.app().dialog.is_none());
    assert!(lab.find(&name("dialog")).is_err());
}

#[test]
fn the_title_opens_the_editor_with_its_name_selected_and_a_change_is_not_lost_at_once() {
    use Step::*;
    let mut lab = lab();
    walk(&mut lab, &[Click(name("edit-title")), Wait(350), Type("Trip".into()), Key("Escape".into())]);
    assert!(lab.find(&name("Press save to keep changes you've made.")).is_ok());
    walk(&mut lab, &[Key("Escape".into()), Wait(350)]);
    assert!(lab.app().dialog.is_none());
    assert!(!lab.effects().iter().any(|e| matches!(e, Effect::Change(_))));
    walk(&mut lab, &[Click(name("edit-title")), Wait(350), Type("Trip".into()), Key("Enter".into())]);
    assert!(lab
        .effects()
        .iter()
        .any(|e| matches!(e,Effect::Change(Change::EditPlaylist{update,..}) if update.name.as_deref()==Some("Trip"))));
}

#[test]
fn the_picture_in_the_editor_has_a_shadow_below_the_fields() {
    let mut lab = lab();
    show(&mut lab, Dialog::EditPlaylist(Uri::playlist("x")));
    lab.step(&Step::Hover(Target::At(4., 4.))).unwrap();
    lab.wait(400);
    let [x, y, ..] = rect(&lab, "playlist-edit-details-modal", 0);
    let png = lab.png().unwrap();
    let mut reader = png::Decoder::new(std::io::Cursor::new(png)).read_info().unwrap();
    let mut data = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut data).unwrap();
    let step = data.len() / (info.width * info.height) as usize;
    let grey = |at: (f32, f32)| data[((y + at.1) as usize * info.width as usize + (x + at.0) as usize) * step];
    // Measured in the capture, from the upper left of the dialog. The last two are out of its reach.
    for (at, want) in [
        ((12., 170.), 33),
        ((212., 170.), 32),
        ((114., 264.), 31),
        ((225., 140.), 57),
        ((225., 240.), 58),
        ((300., 300.), 40),
        ((490., 240.), 62),
    ] {
        assert!(grey(at).abs_diff(want) <= 2, "{at:?} is {}, not {want}", grey(at));
    }
}

#[test]
fn the_menu_opens_the_editor_without_a_selected_name() {
    use Step::*;
    let mut lab = lab();
    show(&mut lab, Dialog::EditPlaylist(Uri::playlist("x")));
    walk(&mut lab, &[Type("Trip".into()), Key("Escape".into()), Wait(350)]);
    assert!(lab.app().dialog.is_none(), "nothing was typed, so nothing is asked");
    // The photo is changed from its own menu, which appears with the pointer.
    show(&mut lab, Dialog::EditPlaylist(Uri::playlist("x")));
    walk(&mut lab, &[Hover(Target::At(4., 4.)), Wait(50)]);
    assert!(lab.find(&name("edit-photo")).is_err());
    walk(&mut lab, &[Hover(name("playlist-picture")), Click(name("edit-photo")), Click(name("Remove photo"))]);
    walk(&mut lab, &[Key("Escape".into())]);
    assert!(lab.find(&name("Press save to keep changes you've made.")).is_ok());
}

#[test]
fn the_embed_dialog_keeps_its_choices_and_shows_the_code_below() {
    use Step::*;
    // In the official client the smallest window cuts 28 px off the top, heading included. Ours stays on screen.
    for (width, height, top) in [(800, 600, 8.), (1440, 900, 45.), (1920, 1080, 135.)] {
        let mut lab = Lab::new(&Setup { width, height, ..Default::default() }).unwrap();
        show(&mut lab, Dialog::Embed(Uri::track("a")));
        let area = lab.find(&name("dialog")).unwrap();
        let half = (287. + 352_f32.min(height as f32 - 402.)) / 2.;
        // The code below takes part in the centering, and its height depends on the font of the machine.
        let y = area.y - half;
        assert!((y - top).abs() < 14., "{height}: {area:?}");
        assert!(lab.find(&name("iframe-code")).is_err());
        walk(&mut lab, &[Click(name("show-code")), Wait(750)]);
        let code = lab.find(&name("iframe-code")).unwrap();
        assert!(code.y > area.y);
        let code = lab.outcome().elements.into_iter().find(|e| e.name == "iframe-code").unwrap();
        assert!(code.rect[1] + code.rect[3] <= height as f32, "{height}: the end of the code is cut, {code:?}");
        if height > 600 {
            // A press on the code belongs to the dialog.
            walk(&mut lab, &[Click(name("iframe-code")), Click(name("embed-dark")), Click(name("Copy")), Wait(100)]);
            assert_eq!(lab.app().dialog, Some(Dialog::Embed(Uri::track("a"))));
        }
        // Escape closes the list of sizes first.
        walk(&mut lab, &[Click(name("select")), Wait(50), Key("Escape".into()), Wait(50)]);
        assert!(lab.app().dialog.is_some());
        walk(&mut lab, &[Click(name("show-code")), Wait(550)]);
        assert!(lab.find(&name("iframe-code")).is_err());
        walk(&mut lab, &[Key("Escape".into()), Wait(350)]);
        assert!(lab.app().dialog.is_none());
    }
}

#[test]
fn credits_link_only_the_artists_of_the_song() {
    use Step::*;
    let mut lab = lab();
    walk(&mut lab, &[RightClick(name("tracklist-row-title")), Click(name("menu-item: View credits")), Wait(350)]);
    walk(&mut lab, &[Click(name("credit"))]);
    assert!(lab.app().dialog.is_none());
    assert!(matches!(lab.app().page().route, Route::Artist(..)));
}

#[test]
fn change_opens_checked_sheet_and_dirty_edits_survive_an_outside_press() {
    use Step::*;
    let mut lab = lab();
    let uri = Uri::track("curate");
    let change = Change::Save { uris: [uri.clone()].into(), to: true };
    lab.act(Action::Curate(uri.clone()));
    lab.event(Event::Changed(change, Ok(None)));
    assert_eq!(lab.app().toasts.shown()[0].text, Message::AddedToLiked);
    walk(&mut lab, &[Click(name("Change")), Wait(350), Type("road".into()), Key("Escape".into())]);
    assert_eq!(lab.app().dialog, Some(Dialog::Curate(uri)));
    assert!(lab.find(&name("Done")).is_err());
    walk(&mut lab, &[Click(name("Liked Songs")), Click(Target::At(4.0, 4.0)), Click(name("Done"))]);
    assert!(lab.app().dialog.is_none());
    assert!(lab.effects().iter().any(|e| matches!(e, Effect::Change(Change::Curate { saved: Some(false), .. }))));
}

#[test]
fn player_title_and_checkmark_use_the_playing_song() {
    use Step::*;
    let mut lab = lab();
    let uri = lab.app().player.playing.as_ref().unwrap().item.uri().clone();
    walk(&mut lab, &[RightClick(name("context-item-link"))]);
    assert!(lab.find(&name("menu-item: View credits")).is_ok());
    walk(&mut lab, &[Key("Escape".into())]);
    if lab.app().store.saved.get(&uri) != Some(true) {
        walk(&mut lab, &[Click(name("add-button"))]);
        assert_eq!(lab.app().store.saved.get(&uri), Some(true));
    }
    walk(&mut lab, &[Click(name("add-button"))]);
    assert_eq!(lab.app().dialog, Some(Dialog::Curate(uri)));
    walk(&mut lab, &[Key("Escape".into())]);
    assert!(lab.app().dialog.is_none());
}

#[test]
fn the_first_of_several_artists_has_the_key_while_the_list_is_open() {
    use gravify_model::{ArtistRef, PlaylistItemContent};
    use Step::*;
    let mut lab = lab();
    let mut report = gravify_lab::fake::playing();
    let mut playing = report.playing.as_deref().unwrap().clone();
    let PlaylistItemContent::Track(track) = &mut playing.item else { panic!("a song plays") };
    // Two names of the same width.
    track.artists =
        ["first", "other"].map(|id| ArtistRef { uri: Uri::artist(id), name: "Somebody with a name".into() }).into();
    report.playing = Some(std::sync::Arc::new(playing));
    lab.event(Event::Player(Box::new(report)));
    lab.wait(100);
    let page = lab.app().page().route.clone();
    walk(&mut lab, &[RightClick(name("context-item-link")), Key("Alt+a".into())]);
    assert_eq!(lab.app().page().route, page, "the list is closed");
    assert!(lab.find(&name("context-menu")).is_ok());
    walk(&mut lab, &[Hover(name("menu-item: Go to artist")), Wait(300)]);
    let (list, row) = (rect(&lab, "context-menu", 1), rect(&lab, "menu-item: Somebody with a name", 0));
    // The name is 150 px wide. 12 px at both sides, 28 px before the keys, two keys of 16 px with 4 px between them.
    assert!(as_wide_as_words(list[2] - (12. + 28. + 36. + 12.), 150.), "{}", list[2]);
    assert_eq!(row[2], list[2]);
    walk(&mut lab, &[Click(name("menu-item: Go to artist")), Key("Alt+a".into())]);
    let route = &lab.app().page().route;
    assert!(matches!(route, Route::Artist(id, _) if &**id == "first"), "{route:?}");
}

#[test]
fn queue_confirmation_traps_tab_and_explicit_content_opens_settings() {
    use Step::*;
    let mut lab = lab();
    show(&mut lab, Dialog::ConfirmClearQueue);
    walk(&mut lab, &[Key("Tab".into()), Key("Enter".into()), Wait(350)]);
    assert!(lab.app().dialog.is_none());
    assert!(!lab.effects().contains(&Effect::Player(Command::ClearQueue)));
    show(&mut lab, Dialog::ConfirmClearQueue);
    walk(&mut lab, &[Key("Enter".into()), Wait(350)]);
    assert!(lab.effects().contains(&Effect::Player(Command::ClearQueue)));
    show(&mut lab, Dialog::Explicit);
    walk(&mut lab, &[Click(name("Go to Settings"))]);
    assert_eq!(lab.app().page().route, Route::Settings);
}

#[test]
fn shortcuts_and_credits_geometry_at_desktop_sizes_and_scales() {
    for (width, height, scale) in
        [(800, 600, 1.0), (1440, 900, 1.0), (1920, 1080, 1.0), (1440, 900, 1.25), (1440, 900, 1.5)]
    {
        let mut lab = Lab::new(&Setup { width, height, scale, ..Default::default() }).unwrap();
        for (d, w, h) in [
            (Dialog::Shortcuts, 500.0, 0.8 * height as f32 / scale),
            (Dialog::Credits(Uri::track("a")), 440.0, 542.0),
            (Dialog::EditPlaylist(Uri::playlist("x")), 524.0, 384.0),
        ] {
            show(&mut lab, d.clone());
            let outcome = lab.outcome();
            let r = outcome.elements.iter().find(|m| m.name == "dialog").unwrap().rect;
            if matches!(d, Dialog::EditPlaylist(_)) {
                let name = outcome.elements.iter().find(|m| m.name == "Add a name").unwrap().rect;
                assert_eq!([name[0] - r[0], name[1] - r[1], name[2], name[3]], [220.0, 77.0, 280.0, 40.0]);
            }
            assert!((r[2] - w).abs() < 1.0 && (r[3] - h).abs() < 1.0);
            assert!((r[0] - (width as f32 / scale - w) / 2.0).abs() < 1.0);
            assert!((r[1] - (height as f32 / scale - h) / 2.0).abs() < 1.0);
            walk(&mut lab, &[Step::Click(Target::At(4.0, 4.0)), Step::Wait(350)]);
        }
    }
}

#[test]
fn the_buttons_of_a_window_end_with_its_fields() {
    for language in ["en", "tr"] {
        let mut lab = Lab::new(&Setup { page: "/playlist/own".into(), ..Setup::default() }).unwrap();
        lab.act(Action::Set(Setting::Language(language.into())));
        for (dialog, field, button) in [
            (Dialog::EditPlaylist(Uri::playlist("own")), "Add a name", "Save"),
            (Dialog::InstallExtension, "extension-path", "extension-confirm"),
        ] {
            lab.act(Action::ShowDialog(Some(dialog)));
            lab.wait(600);
            let all = lab.outcome().elements;
            let end = |name: &str| {
                let names = || all.iter().map(|e| e.name.as_str()).collect::<Vec<_>>();
                let rect = all.iter().rfind(|e| e.name == name).unwrap_or_else(|| panic!("{name}: {:?}", names())).rect;
                rect[0] + rect[2]
            };
            assert!((end(field) - end(button)).abs() < 1., "{language}: {} {}", end(field), end(button));
            lab.act(Action::ShowDialog(None));
            lab.wait(400);
        }
    }
}
