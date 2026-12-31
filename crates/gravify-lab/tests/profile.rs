use gravify_lab::{Lab, Setup, Step::*, Target};
use gravify_model::Uri;
use gravify_state::{Action, Change, Dialog, Effect, Event, Location, Route, UserPage};

fn mark(s: &str) -> Target {
    Target::Name(s.into())
}
fn lab(path: &str) -> Lab {
    Lab::new(&Setup { page: path.into(), ..Default::default() }).unwrap()
}

#[test]
fn private_content_and_edit_are_own_only() {
    let mut l = lab("/user/mira");
    assert!(l.find(&mark("Top artists this month")).is_ok());
    assert!(l.find(&mark("Top tracks this month")).is_err());
    l.event(Event::UserTopTracks(true));
    l.step(&Click(mark("more-button"))).unwrap();
    l.step(&Click(mark("menu-item: Edit profile"))).unwrap();
    l.wait(300);
    assert!(matches!(l.app().dialog, Some(Dialog::EditProfile(_))));
    retype(&mut l, "  ");
    l.step(&Key("Enter".into())).unwrap();
    l.wait(100);
    l.find(&mark("Display name is required.")).unwrap();
    retype(&mut l, "Nova");
    l.step(&Click(mark("Save"))).unwrap();
    let change = l
        .effects()
        .iter()
        .find_map(|e| match e {
            Effect::Change(c @ Change::EditProfile { name: Some(n), .. }) if &**n == "Nova" => Some(c.clone()),
            _ => None,
        })
        .unwrap();
    l.event(Event::Changed(change, Ok(None)));
    assert_eq!(&*l.app().store.account.view(&()).ready().unwrap().display_name, "Nova");
    assert!(l.app().dialog.is_none());
    l.act(Action::Go(Route::TopTracks.into()));
    l.wait(300);
    l.find(&mark("tracklist-header")).unwrap();
    l.step(&DoubleClick(mark("tracklist-row"))).unwrap();
    assert!(l.effects().iter().any(|e| matches!(e, Effect::Player(_))));
}

#[test]
fn foreign_profile_follows_and_navigates_both_kinds() {
    let mut l = lab("/user/other");
    assert!(l.find(&mark("Top artists this month")).is_err());
    l.step(&Click(mark("follow-button"))).unwrap();
    assert_eq!(l.app().store.saved.get(&Uri::user("other")), Some(true));
    l.step(&RightClick(mark("entityTitle"))).unwrap();
    l.find(&mark("menu-item: Unfollow")).unwrap();
    assert!(l.find(&mark("menu-item: Edit profile")).is_err());
    l.step(&Key("Escape".into())).unwrap();
    l.step(&Click(mark("profile-following"))).unwrap();
    l.wait(100);
    assert!(matches!(l.app().page().route, Route::User(_, UserPage::Following)));
    l.step(&Click(mark("following-Profiles"))).unwrap();
    l.step(&Click(mark("card"))).unwrap();
    assert!(matches!(l.app().page().route, Route::User(_, UserPage::Overview)));
    l.act(Action::Travel(-1));
    l.wait(100);
    l.step(&Click(mark("following-Artists"))).unwrap();
    l.step(&Click(mark("card"))).unwrap();
    assert!(matches!(l.app().page().route, Route::Artist(..)));
}

#[test]
fn grids_lay_out_only_visible_rows() {
    let mut l = lab("/user/mira/followers");
    for path in ["/user/mira/followers", "/user/other/playlists", "/user/other/recently-played-artists", "/top/artists"]
    {
        l.act(Action::Go(Location::parse(path).unwrap()));
        l.wait(100);
        l.find(&mark("card")).unwrap();
        assert!(l.outcome().elements.iter().filter(|e| e.name == "card").count() < 30);
    }
}

#[test]
fn empty_private_profile_and_offline_navigation() {
    let mut l = lab("/user/empty");
    l.find(&mark("No recent activity.")).unwrap();
    assert!(l.app().store.following.view(&"empty".into()).ready().is_none());
    l.act(Action::Go(Location::parse("/user/empty/following").unwrap()));
    l.find(&mark("error-page")).unwrap();
    l.event(Event::Online(false));
    l.act(Action::Go(Location::parse("/user/unknown").unwrap()));
    l.find(&mark("profile-offline")).unwrap();
    l.event(Event::Online(true));
    l.find(&mark("follow-button")).unwrap();
}

#[test]
fn u1_avatar_uses_the_shared_picker_and_a_clean_save_does_not_submit() {
    let mut l = lab("/user/mira");
    l.step(&Click(mark("user-image"))).unwrap();
    let request = l
        .effects()
        .iter()
        .find_map(|e| match e {
            Effect::ChooseCover { request } => Some(*request),
            _ => None,
        })
        .unwrap();
    l.event(Event::CoverChosen { request, result: Ok(None) });
    l.wait(350);
    l.step(&Click(mark("Save"))).unwrap();
    assert!(l.app().dialog.is_none());
    assert!(!l.effects().iter().any(|e| matches!(e, Effect::Change(Change::EditProfile { .. }))));
}

/// Three clicks in the field select all of it.
fn retype(l: &mut Lab, name: &str) {
    l.step(&Click(mark("user-edit-name-input"))).unwrap();
    l.step(&Key("Ctrl+A".into())).unwrap();
    l.step(&Type(name.into())).unwrap();
}

#[test]
fn profile_details_have_the_official_measures() {
    let open = |width, height| {
        let mut l = Lab::new(&Setup { page: "/user/mira".into(), width, height, ..Default::default() }).unwrap();
        l.wait(300);
        l.step(&Click(mark("entityTitle"))).unwrap();
        l.wait(500);
        l
    };
    let area = |l: &Lab, name: &str| l.outcome().elements.into_iter().find(|e| e.name == name).unwrap().rect;
    let mut l = open(1440, 900);
    let (dialog, picture, field, save) =
        (area(&l, "dialog"), area(&l, "profile-picture"), area(&l, "user-edit-name-input"), area(&l, "Save"));
    assert_eq!((dialog[2], picture[0] - dialog[0], picture[2], picture[3]), (524., 24., 180., 180.));
    assert_eq!((field[0], field[1], field[3]), (picture[0] + 196., picture[1] + 38., 40.));
    assert_eq!(field[0] + field[2], dialog[0] + 500.);
    assert_eq!((save[1], save[3], save[0] + save[2]), (picture[1] + 110., 32., dialog[0] + 500.));
    assert_eq!(area(&l, "legal-disclaimer")[1], picture[1] + 196.);
    // Nothing is being edited yet. The name of the field appears with the focus.
    assert!(l.find(&mark("field-label")).is_err() && l.find(&mark("Remove photo")).is_err());
    l.step(&Click(mark("user-edit-name-input"))).unwrap();
    l.wait(300);
    assert!(l.find(&mark("field-label")).is_ok());
    l.step(&Hover(mark("profile-picture"))).unwrap();
    let (choose, remove) = (area(&l, "Choose photo"), area(&l, "Remove photo"));
    let middle = picture[1] + 90.;
    assert_eq!((middle - choose[1] - choose[3], remove[1] - middle), (30.5, 30.5));
    // It takes 32 characters and says nothing about the rest.
    retype(&mut l, &"a".repeat(40));
    l.step(&Click(mark("Save"))).unwrap();
    let name = |e: &Effect| match e {
        Effect::Change(Change::EditProfile { name: Some(n), .. }) => Some(n.len()),
        _ => None,
    };
    assert_eq!(l.effects().iter().find_map(name), Some(32));

    let l = open(540, 700);
    let (dialog, picture, field, save) =
        (area(&l, "dialog"), area(&l, "profile-picture"), area(&l, "user-edit-name-input"), area(&l, "Save"));
    assert_eq!((dialog[2], picture[2]), (508., 144.));
    assert_eq!(picture[0] + 72., dialog[0] + 254.);
    assert_eq!((field[0], field[1], field[2]), (dialog[0] + 20., picture[1] + 160., 468.));
    assert_eq!((save[0], save[1]), (field[0], field[1] + 72.));
}

#[test]
fn the_page_of_the_followed_is_called_as_its_link_in_turkish() {
    let mut l = Lab::new(&Setup { page: "/user/mira/following".into(), ..Default::default() }).unwrap();
    l.act(gravify_state::Action::Set(gravify_state::Setting::Language("tr".into())));
    l.wait(400);
    let says = |words: &str| {
        l.painted().iter().any(|m| matches!(&m.what, rust_glass::paint::Painted::Text(t) if t.trim() == words))
    };
    assert!(says("Takip Edilen") && !says("Takip ediliyor"));
}
