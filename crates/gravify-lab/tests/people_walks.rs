//! Additional E, U and M26 walks. Existing table walks live with the page tests.
use gravify_lab::{fake, Lab, Setup, Step::*, Target};
use gravify_model::{PlaylistItemContent, Uri, UriKind};
use gravify_state::{Action, Answer, Change, Command, Dialog, Effect, Event, Query, Route, StartAt, UserPage};

fn lab(path: &str) -> Lab {
    Lab::new(&Setup { page: path.into(), width: 1920, height: 1080, ..Default::default() }).unwrap()
}
fn show() -> Lab {
    lab("/show/demo")
}
fn episode() -> Lab {
    lab("/episode/demo")
}
fn book() -> Lab {
    lab("/show/book")
}
fn own() -> Lab {
    lab("/user/mira")
}
fn other() -> Lab {
    lab("/user/other")
}
fn mark(name: &str) -> Target {
    Target::Name(name.into())
}
fn click(l: &mut Lab, name: &str) {
    l.step(&Click(mark(name))).unwrap();
}
fn right(l: &mut Lab, name: &str) {
    l.step(&RightClick(mark(name))).unwrap();
    assert!(has(l, "context-menu"));
}
fn has(l: &Lab, name: &str) -> bool {
    l.find(&mark(name)).is_ok()
}
fn escape(l: &mut Lab) {
    l.step(&Key("Escape".into())).unwrap();
    l.wait(300);
}
fn player(l: &Lab) -> impl Iterator<Item = &Command> {
    l.effects().iter().filter_map(|e| if let Effect::Player(c) = e { Some(c) } else { None })
}
fn drag(l: &mut Lab, name: &str, kind: UriKind) {
    let p = l.find(&mark(name)).unwrap();
    l.step(&Drag(mark(name), Target::At(p.x + 24., p.y + 32.))).unwrap();
    assert_eq!(l.last_drag().map(Uri::kind), Some(kind));
}
fn title_menu(path: &str, name: &str, kind: UriKind) {
    let mut l = lab(path);
    right(&mut l, name);
    escape(&mut l);
    drag(&mut l, name, kind);
}
fn playing(l: &mut Lab, uri: Uri) {
    let Answer::Episode(e) = fake::answer(&Query::Episode(uri)) else { unreachable!() };
    let mut report = fake::playing();
    report.is_playing = true;
    report.duration_ms = e.duration_ms;
    std::sync::Arc::make_mut(report.playing.as_mut().unwrap()).item = PlaylistItemContent::Episode(e);
    l.event(Event::Player(Box::new(report)));
}
fn artwork(l: &mut Lab, name: &str) {
    click(l, name);
    assert!(matches!(l.app().dialog, Some(Dialog::Artwork(..))));
    escape(l);
}

#[test]
fn e1_show_artwork_opens_without_dragging() {
    let mut l = show();
    artwork(&mut l, "show-artwork");
    l.step(&Drag(mark("show-artwork"), mark("show-title"))).unwrap();
    assert!(l.last_drag().is_none());
}
#[test]
fn e2_show_title() {
    title_menu("/show/demo", "show-title", UriKind::Show);
}
#[test]
fn e3_offline_follow_and_more() {
    let mut l = show();
    l.event(Event::Online(false));
    click(&mut l, "follow-button");
    assert!(!l.effects().iter().any(|e| matches!(e, Effect::Change(_))));
    l.event(Event::Online(true));
    click(&mut l, "follow-button");
    assert!(l.effects().iter().any(|e| matches!(e, Effect::Change(Change::Save { .. }))));
    click(&mut l, "more-button");
    assert!(has(&l, "context-menu"));
}
#[test]
fn e5_description_rating_and_topic() {
    let mut l = show();
    click(&mut l, "Show more");
    assert!(l.outcome().elements.iter().any(|m| m.name == "Show less"));
    l.step(&Hover(mark("description"))).unwrap();
    l.step(&Wheel(4.)).unwrap();
    l.wait(450);
    click(&mut l, "rating");
    assert!(matches!(l.app().dialog, Some(Dialog::RateShow(_))));
    escape(&mut l);
    click(&mut l, "topic");
    assert!(matches!(l.app().page().route, Route::Genre(_)));
}
#[test]
fn e6_trailer() {
    let mut l = show();
    click(&mut l, "trailer-play-button");
    assert!(player(&l).any(|c| matches!(c,Command::PlayContext{uri,..} if uri.id()=="preview")));
}
#[test]
fn e8_episode_row_opens() {
    let mut l = show();
    click(&mut l, "episode-0");
    assert!(matches!(l.app().page().route, Route::Episode(_)));
}
#[test]
fn e9_episode_play_pause() {
    let mut l = show();
    click(&mut l, "episode-row-play");
    let uri = player(&l)
        .find_map(|c| match c {
            Command::PlayContext { start: Some(StartAt::Item(u)), .. } => Some(u.clone()),
            _ => None,
        })
        .unwrap();
    playing(&mut l, uri);
    click(&mut l, "episode-row-play");
    assert!(player(&l).any(|c| matches!(c, Command::Pause)));
}
#[test]
fn e10_episode_row_menu_and_drag() {
    title_menu("/show/demo", "episode-0", UriKind::Episode);
}
#[test]
fn e11_episode_cover() {
    artwork(&mut episode(), "page-artwork");
}
#[test]
fn e12_episode_title() {
    title_menu("/episode/demo", "episodeTitle", UriKind::Episode);
}
#[test]
fn e13_show_link() {
    let mut l = episode();
    click(&mut l, "showTitle");
    assert!(matches!(l.app().page().route, Route::Show(_)));
}
#[test]
fn e14_resume_after_report() {
    let mut l = lab("/episode/resume");
    click(&mut l, "play-button");
    playing(&mut l, Uri::episode("resume"));
    assert!(player(&l).any(|c| matches!(c, Command::SeekTo(234000))));
}
#[test]
fn e15_save_and_menu() {
    let mut l = episode();
    click(&mut l, "more-button");
    assert!(has(&l, "context-menu"));
    escape(&mut l);
    click(&mut l, "add-button");
    assert!(l.app().dialog.is_some() || l.effects().iter().any(|e| matches!(e, Effect::Change(Change::Save { .. }))));
}
#[test]
fn e16_switch_tabs_after_scroll() {
    let mut l = episode();
    click(&mut l, "transcript-tab");
    l.step(&Hover(mark("transcript-section"))).unwrap();
    l.step(&Wheel(6.)).unwrap();
    l.wait(450);
    click(&mut l, "chapters-tab");
    l.wait(300);
    assert!(has(&l, "chapter-0"));
}
#[test]
fn e17_description_timestamp() {
    let mut l = episode();
    click(&mut l, "description-timestamp#1");
    playing(&mut l, Uri::episode("demo"));
    assert!(player(&l).any(|c| matches!(c, Command::SeekTo(90000))));
}
#[test]
fn e18_transcript_and_chapter_times() {
    let mut l = episode();
    click(&mut l, "transcript-tab");
    click(&mut l, "transcript-timestamp#1");
    playing(&mut l, Uri::episode("demo"));
    assert!(player(&l).any(|c| matches!(c, Command::SeekTo(3000))));
    click(&mut l, "chapters-tab");
    l.wait(150);
    click(&mut l, "chapter-1");
    assert!(player(&l).any(|c| matches!(c, Command::SeekTo(15000))));
}
#[test]
fn e19_see_all_episodes() {
    let mut l = episode();
    click(&mut l, "See all episodes");
    assert!(matches!(l.app().page().route, Route::Show(_)));
}
#[test]
fn e21_book_cover_and_title() {
    let mut l = book();
    artwork(&mut l, "page-artwork");
    right(&mut l, "entityTitle");
    escape(&mut l);
    drag(&mut l, "entityTitle", UriKind::Audiobook);
}
#[test]
fn e22_book_actions() {
    let mut l = book();
    click(&mut l, "play-button");
    click(&mut l, "add-button");
    assert!(l.effects().iter().any(|e| matches!(e, Effect::Change(Change::Save { .. }))));
    click(&mut l, "more-button");
    assert!(has(&l, "context-menu"));
}
#[test]
fn e24_chapter_play_and_double_click() {
    let mut l = book();
    click(&mut l, "chapter-play");
    l.step(&DoubleClick(mark("chapter-0"))).unwrap();
    assert_eq!(
        player(&l).filter(|c| matches!(c, Command::PlayContext { start: Some(StartAt::Item(_)), .. })).count(),
        2
    );
}
#[test]
fn e25_chapter_menu() {
    let mut l = book();
    right(&mut l, "chapter-0");
    assert!(has(&l, "menu-item: Add to queue"));
    assert!(!has(&l, "menu-item: Mark as played"));
}

#[test]
fn u2_foreign_avatar() {
    let mut l = other();
    click(&mut l, "user-image");
    assert!(l.app().dialog.is_none());
}
#[test]
fn u3_edit_details_tooltip_and_dialog() {
    let mut l = own();
    l.step(&Hover(mark("entityTitle"))).unwrap();
    l.wait(900);
    assert!(has(&l, "hover-or-focus-tooltip"));
    click(&mut l, "entityTitle");
    assert!(matches!(l.app().dialog, Some(Dialog::EditProfile(_))));
}
#[test]
fn u4_foreign_name() {
    let mut l = other();
    click(&mut l, "entityTitle");
    assert!(l.app().dialog.is_none());
}
#[test]
fn u5_context_menu_excludes_edit() {
    let mut l = own();
    for name in ["user-image", "entityTitle", "topbar"] {
        if name == "topbar" {
            l.step(&Hover(mark("entityTitle"))).unwrap();
            l.step(&Wheel(6.)).unwrap();
            l.wait(450);
        }
        right(&mut l, name);
        assert!(!has(&l, "menu-item: Edit profile"));
        escape(&mut l);
    }
}
#[test]
fn u6_follower_and_following_links() {
    let mut l = other();
    for (name, page) in [("profile-followers", UserPage::Followers), ("profile-following", UserPage::Following)] {
        click(&mut l, name);
        assert_eq!(l.app().page().route, Route::User("other".into(), page));
        l.act(Action::Travel(-1));
    }
}
#[test]
fn u7_settings_link() {
    let mut l = own();
    click(&mut l, "Go to settings");
    assert_eq!(l.app().page().to_string(), "/preferences?highlight=publish_new_playlists");
}
#[test]
fn u8_follow_disabled_offline() {
    let mut l = other();
    l.event(Event::Online(false));
    click(&mut l, "follow-button");
    assert!(!l.effects().iter().any(|e| matches!(e, Effect::Change(_))));
    l.event(Event::Online(true));
    click(&mut l, "follow-button");
    assert_eq!(l.app().store.saved.get(&Uri::user("other")), Some(true));
}
#[test]
fn u9_own_and_foreign_actions() {
    let mut l = own();
    click(&mut l, "more-button");
    assert!(has(&l, "menu-item: Edit profile"));
    assert!(has(&l, "menu-item: Copy link to profile"));
    escape(&mut l);
    l.act(Action::Open(Uri::user("other")));
    click(&mut l, "more-button");
    assert!(!has(&l, "menu-item: Edit profile"));
    assert!(has(&l, "menu-item: Block"));
    assert!(has(&l, "menu-item: Report"));
}
#[test]
fn u10_profile_enter_escape_and_outside() {
    let mut l = own();
    click(&mut l, "entityTitle");
    escape(&mut l);
    assert!(l.app().dialog.is_none());
    click(&mut l, "entityTitle");
    l.wait(300);
    l.step(&Click(Target::At(20., 20.))).unwrap();
    l.wait(300);
    assert!(l.app().dialog.is_none());
    click(&mut l, "entityTitle");
    l.wait(300);
    // The field has no focus of its own when the dialog opens.
    click(&mut l, "user-edit-name-input");
    l.step(&Key("ctrl+a".into())).unwrap();
    l.step(&Type("Sky".into())).unwrap();
    l.step(&Key("Enter".into())).unwrap();
    assert!(l
        .effects()
        .iter()
        .any(|e| matches!(e,Effect::Change(Change::EditProfile{name:Some(n),..}) if &**n=="Sky")));
}
#[test]
fn u11_show_all_and_card() {
    let mut l = own();
    click(&mut l, "see-all-link");
    assert_eq!(l.app().page().route, Route::TopArtists);
    click(&mut l, "card");
    assert!(matches!(l.app().page().route, Route::Artist(..)));
}
#[test]
fn show_all_answers_the_pointer() {
    let mut l = own();
    let look = |l: &mut Lab| image::load_from_memory(&l.png().unwrap()).unwrap().into_rgb8();
    let [x, y, w, h] = l.outcome().elements.into_iter().find(|e| e.name == "see-all-link").unwrap().rect;
    let before = look(&mut l);
    l.step(&Hover(mark("see-all-link"))).unwrap();
    l.wait(400);
    let after = look(&mut l);
    let brightest = |i: &image::RgbImage| {
        let box_ = (y as u32..(y + h) as u32).flat_map(|y| (x as u32..(x + w) as u32).map(move |x| (x, y)));
        box_.map(|(x, y)| i.get_pixel(x, y)[0]).max().unwrap()
    };
    assert!(brightest(&after) > brightest(&before) + 40, "{} {}", brightest(&before), brightest(&after));
}
#[test]
fn m26_user_menu_and_activity_toggle() {
    let mut l = other();
    right(&mut l, "entityTitle");
    for name in ["Follow", "Hide their activity", "Block", "Report", "Copy link to profile"] {
        assert!(has(&l, &format!("menu-item: {name}")), "{name}");
    }
    click(&mut l, "menu-item: Hide their activity");
    let change = Change::HideActivity { user: Uri::user("other"), to: true };
    assert!(l.effects().contains(&Effect::Change(change.clone())));
    l.event(Event::Changed(change, Ok(None)));
    right(&mut l, "user-image");
    assert!(has(&l, "menu-item: Show their activity"));
    click(&mut l, "menu-item: Report");
    assert!(l.effects().contains(&Effect::OpenUrl("https://example.invalid/report".into())));
}
