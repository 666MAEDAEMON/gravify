use super::*;
use gravify_model::AccountProfile;
use gravify_state::{Event, SavedPanels};

fn app() -> App {
    let mut app = App::new(1440, &SavedPanels::default());
    app.handle(Event::SignedIn, 0.0);
    app
}

fn labels(entries: &[Entry]) -> Vec<&str> {
    entries
        .iter()
        .map(|entry| match entry {
            Entry::Extension { label, .. } | Entry::Sub { label, .. } | Entry::Item { label, .. } => label.as_str(),
            Entry::Line => "|",
            Entry::Title(text) => text,
            Entry::Choice { label, .. } => label.as_str(),
            Entry::Link(_) => "link",
            Entry::External { label, .. } => label.as_str(),
            Entry::Destinations { .. } => "destinations",
        })
        .collect()
}

#[test]
fn song_menu_order_depends_on_context_permissions_and_timer() {
    let mut a = app();
    let mut s = Subject::one(&Uri::track("t"), "", Some(&Uri::playlist("p")));
    s.excluded = Some(false);
    s.can_remove = true;
    s.uids = ["1".into()].into();
    s.artists = [ArtistRef::default(), ArtistRef::default()].into();
    s.album = Some(Uri::album("a"));
    a.handle(Event::TimerOptions(Some(TimerOptions { duration: true, end: true, ..Default::default() })), 0.0);
    let rows = entries(&a, &s);
    assert_eq!(
        labels(&rows),
        [
            "Add to playlist",
            "Remove from this playlist",
            "Add to Liked Songs",
            "Add to queue",
            "Exclude from your taste profile",
            "Sleep timer",
            "|",
            "Go to song radio",
            "Go to artist",
            "Go to album",
            "View credits",
            "|",
            "Share"
        ]
    );
    assert!(matches!(&rows[8],Entry::Sub{entries,..} if entries.len()==2));
    s.autoplay = true;
    assert!(!labels(&entries(&a, &s)).contains(&"Remove from this playlist"));
    s.queue = true;
    s.autoplay = false;
    let rows = entries(&a, &s);
    assert!(labels(&rows).contains(&"Remove from queue"));
    assert!(!labels(&rows).contains(&"Remove from this playlist"));
}

#[test]
fn multi_selection_and_liked_songs_have_their_own_menus() {
    let a = app();
    let s = Subject { uris: [Uri::track("a"), Uri::track("b")].into(), ..Default::default() };
    assert_eq!(labels(&entries(&a, &s)), ["Add to queue", "Save to your Liked Songs", "Add to playlist"]);
    assert_eq!(labels(&entries(&a, &Subject::one(&Uri::liked_songs(), "", None))), ["Add to queue"]);
    assert!(entries(&a, &Subject::default()).is_empty());
}

#[test]
fn private_playlist_sharing_and_deletion_require_permission() {
    let a = app();
    let mut s = Subject::one(&Uri::playlist("p"), "", None);
    s.private = Some(true);
    s.library = true;
    assert_eq!(
        labels(&entries(&a, &s)),
        [
            "Remove from Your Library",
            "Add to queue",
            "Turn on mix",
            "Report",
            "Exclude from your taste profile",
            "Move to folder",
            "Add to other playlist"
        ]
    );
    s.owned = true;
    assert_eq!(
        labels(&entries(&a, &s)),
        [
            "Add to queue",
            "Edit details",
            "Delete",
            "|",
            "Make public",
            "Invite collaborators",
            "Exclude from your taste profile",
            "Move to folder",
            "Add to other playlist",
            "|",
            "Share"
        ]
    );
    s.owned = false;
    s.can_delete = true;
    assert!(!labels(&entries(&a, &s)).contains(&"Edit details"));
    s.unviewable = true;
    assert_eq!(labels(&entries(&a, &s)), ["Remove from Your Library"]);
}

#[test]
fn timer_respects_per_option_restrictions() {
    let options = TimerOptions { active: true, duration: true, clear: false, end: false };
    let rows = sleep_timer(options, UriKind::Episode);
    assert_eq!(
        labels(&rows),
        [
            "5 minutes",
            "10 minutes",
            "15 minutes",
            "30 minutes",
            "45 minutes",
            "1 hour",
            "End of episode",
            "Turn off timer"
        ]
    );
    assert!(matches!(rows[6], Entry::Item { enabled: false, .. }));
    assert!(matches!(rows[7], Entry::Item { enabled: false, .. }));
}

#[test]
fn share_switches_between_link_and_uri_without_changing_the_subject() {
    let u = Uri::track("a");
    for (alt, expected) in [(false, "https://open.spotify.com/track/a"), (true, "spotify:track:a")] {
        let Entry::Item { action: Action::Copy { text, is_link }, .. } = copy(&u, alt) else { panic!() };
        assert_eq!(text, expected);
        assert_ne!(is_link, alt);
    }
}

#[test]
fn smart_shuffle_menu_removes_only_the_suggestion() {
    let mut s = Subject::one(&Uri::track("t"), "", None);
    s.queue = true;
    s.suggestion = true;
    s.uids = ["row".into()].into();
    let entries = entries(&app(), &s);
    let names = labels(&entries);
    assert!(names.contains(&"Add to playlist"));
    assert!(names.contains(&"Remove suggestion"));
    assert!(!names.contains(&"Remove from queue"));
    assert!(!names.contains(&"Remove from this playlist"));
}

fn at<'a>(rows: &'a [Entry], name: &str) -> &'a Entry {
    rows.iter().find(|e| labels(std::slice::from_ref(e)) == [name]).unwrap_or_else(|| panic!("{name}"))
}

/// The menu of a list whose page nobody has opened took every list for a foreign one: "Report" on an own one, and no
/// "Edit details" and "Delete".
#[test]
fn an_own_list_is_known_from_the_library_before_its_page_was_open() {
    let mut a = app();
    let rows = |a: &App, id: &str| entries(a, &Subject::one(&Uri::playlist(id), "", None));
    let on = |rows: &[Entry], name: &str| {
        let row = rows.iter().find(|e| e.label() == Some(name))?;
        Some(!matches!(row, Entry::Item { enabled: false, .. } | Entry::External { url: None, .. }))
    };
    let looks = |a: &App, id: &str| ["Edit details", "Delete", "Report"].map(|name| on(&rows(a, id), name));
    let list = |id: &str, owner: &str, name: &str| LibraryItem {
        uri: Uri::playlist(id),
        name: id.into(),
        owner: owner.into(),
        subtitle: name.into(),
        ..Default::default()
    };
    let items = vec![
        list("mine", "me", "Mira"),
        list("namesake", "somebody", "Mira"),
        list("by-name", "", "Mira"),
        list("other", "", "Somebody"),
    ];
    let query = Query::Library(Default::default(), 0);
    a.act(Action::Want(query.clone()), 0.0);
    let page = gravify_model::LibraryPage { total_count: items.len() as u64, items, ..Default::default() };
    a.handle(Event::Answer(query, Ok(gravify_state::Answer::Library(page))), 0.0);
    let foreign = [None, None, Some(false)];
    assert_eq!(looks(&a, "mine"), foreign, "nobody knows yet who listens");
    let me = AccountProfile { username: "me".into(), display_name: "Mira".into(), ..Default::default() };
    a.act(Action::Want(Query::Account), 0.0);
    a.handle(Event::Answer(Query::Account, Ok(gravify_state::Answer::Account(me))), 0.0);
    assert_eq!(looks(&a, "mine"), [Some(true), Some(true), None]);
    assert_eq!(looks(&a, "by-name"), [Some(false), Some(false), None], "somebody else can have that name");
    for id in ["namesake", "other", "never-seen"] {
        assert_eq!(looks(&a, id), foreign, "{id}");
    }
    // The page has the last word.
    for (id, owner, wanted) in [
        ("by-name", "me", [Some(true), Some(true), None]),
        ("never-seen", "me", [Some(true), Some(true), None]),
        ("mine", "somebody", foreign),
    ] {
        let query = Query::Playlist(Uri::playlist(id), 0);
        a.act(Action::Want(query.clone()), 0.0);
        let owner = gravify_model::PlaylistMember { username: owner.into(), ..Default::default() };
        let page = gravify_model::Playlist { uri: Uri::playlist(id), owner, ..Default::default() };
        a.handle(Event::Answer(query, Ok(gravify_state::Answer::Playlist(Box::new(page)))), 0.0);
        assert_eq!(looks(&a, id), wanted, "{id}");
    }
}

#[test]
fn captured_menus_keep_their_order() {
    let mut a = app();
    a.jam.tier = gravify_model::jam::Tier::Premium;
    let own = Subject { owned: true, private: Some(false), ..Subject::one(&Uri::playlist("p"), "", None) };
    assert_eq!(
        labels(&entries(&a, &own)),
        [
            "Add to queue",
            "Start a Jam",
            "|",
            "Remove from profile",
            "|",
            "Edit details",
            "Delete",
            "|",
            "Make private",
            "Invite collaborators",
            "Exclude from your taste profile",
            "Move to folder",
            "Add to other playlist",
            "|",
            "Share"
        ]
    );
    let foreign = Subject::one(&Uri::playlist("p"), "", None);
    assert_eq!(
        labels(&entries(&a, &foreign)),
        [
            "Add to Your Library",
            "Add to queue",
            "Start a Jam",
            "Turn on mix",
            "Report",
            "Exclude from your taste profile",
            "Add to folder",
            "Add to other playlist",
            "|",
            "Share"
        ]
    );
    let album = Subject {
        artists: [ArtistRef { uri: Uri::artist("a"), ..Default::default() }].into(),
        ..Subject::one(&Uri::album("a"), "", None)
    };
    let rows = entries(&a, &album);
    assert_eq!(
        labels(&rows),
        ["Add to Your Library", "Add to queue", "Go to artist radio", "|", "Add to playlist", "|", "Share"]
    );
    assert!(
        matches!(at(&rows, "Go to artist radio"), Entry::Item { action: Action::Radio(u), .. } if *u == Uri::artist("a"))
    );
    let mut artist = Subject::one(&Uri::artist("a"), "", None);
    artist.hidden = Some(false);
    assert_eq!(
        labels(&entries(&a, &artist)),
        ["Follow", "Don't play this artist", "Go to artist radio", "Report", "Share"]
    );
    let book = Subject::one(&Uri::audiobook("b"), "", None);
    assert_eq!(
        labels(&entries(&a, &book)),
        ["Add to playlist", "Add to Your Library", "Mark as finished", "|", "Rate this audiobook", "Share", "Report"]
    );
    let mut episode = Subject::one(&Uri::episode("e"), "", None);
    episode.played = Some(false);
    let rows = entries(&a, &episode);
    assert_eq!(
        labels(&rows),
        [
            "Add to playlist",
            "Add to Your Episodes",
            "Add to queue",
            "See Episode Description",
            "Mark as finished",
            "|",
            "Share"
        ]
    );
    a.act(Action::Open(Uri::episode("e")), 0.);
    assert!(!labels(&entries(&a, &episode)).contains(&"See Episode Description"));
}

#[test]
fn only_the_actions_of_the_desktop_menu_have_icons_and_hints() {
    use crate::shortcuts::menu_hint;
    let a = app();
    let mut song = Subject::one(&Uri::track("t"), "", None);
    song.album = Some(Uri::album("a"));
    song.artists = [ArtistRef { uri: Uri::artist("a"), ..Default::default() }].into();
    let rows = entries(&a, &song);
    for (name, icon, hint) in [
        ("Add to playlist", Some(Icon::Plus), Some("P")),
        ("Add to Liked Songs", Some(Icon::LikedTile), Some("L")),
        ("Add to queue", Some(Icon::AddToQueue), Some("Q")),
        ("Exclude from your taste profile", None, None),
        ("Go to song radio", None, Some("R")),
        ("Go to artist", None, Some("Alt+A")),
        ("Go to album", None, Some("A")),
        ("View credits", None, None),
        ("Share", Some(Icon::Share), Some("S")),
    ] {
        let row = at(&rows, name);
        let (Entry::Item { icon: got, .. } | Entry::Sub { icon: got, .. }) = row else { panic!("{name}") };
        assert_eq!((*got, menu_hint(row)), (icon, hint), "{name}");
    }
    let library = entries(&a, &Subject::one(&Uri::album("a"), "", None));
    assert_eq!(menu_hint(at(&library, "Add to Your Library")), Some("L"));
    let person = entries(&a, &Subject::one(&Uri::user("somebody"), "Somebody", None));
    assert_eq!(menu_hint(at(&person, "Follow")), None);
    let Entry::Sub { entries: share, .. } = at(&rows, "Share") else { panic!() };
    assert!(share.iter().all(|e| menu_hint(e).is_none()));
    // Several artists: the row that opens the list has no key, the first artist has it, whatever the names are.
    song.artists = ["Share", "Delete"].map(|name| ArtistRef { uri: Uri::artist(name), name: name.into() }).into();
    let rows = entries(&a, &song);
    let row = at(&rows, "Go to artist");
    assert_eq!(menu_hint(row), None);
    let Entry::Sub { entries: artists, .. } = row else { panic!() };
    let keys: Vec<_> = (0..artists.len()).map(|i| crate::widgets::menu::hint_of(artists, i)).collect();
    assert_eq!(keys, [Some("Alt+A"), None]);
}

#[test]
fn a_playlist_can_leave_the_taste_profile_and_come_back() {
    let mut a = app();
    let s = Subject::one(&Uri::playlist("p"), "", None);
    let offered = |a: &App| labels(&entries(a, &s)).iter().find(|l| l.contains("taste")).map(|l| l.to_string());
    let row =
        |a: &App| matches!(at(&entries(a, &s), "Exclude from your taste profile"), Entry::Item { enabled: false, .. });
    assert!(row(&a), "not known yet");
    for (listed, text) in [(false, "Exclude from your taste profile"), (true, "Include in your taste profile")] {
        let all = listed.then(|| Uri::playlist("p")).into_iter().collect();
        let query = gravify_state::Query::Taste;
        a.store.no_taste.outdate_all();
        a.act(Action::Want(query.clone()), 0.0);
        a.handle(Event::Answer(query, Ok(gravify_state::Answer::Taste(all))), 0.0);
        assert_eq!(offered(&a).as_deref(), Some(text));
    }
}

#[test]
fn an_event_is_pinned_from_the_library_and_waved_away_on_its_page() {
    let a = app();
    let concert = Uri::parse("spotify:concert:evening").unwrap();
    let page = Subject::one(&concert, "", None);
    assert_eq!(labels(&entries(&a, &page)), ["Share"], "nothing more once it is over");
    let library = Subject { pinned: Some(false), ..page.clone() };
    assert_eq!(labels(&entries(&a, &library)), ["Pin event", "Share"]);
    let coming = Subject { event: Some(None), ..page };
    let rows = entries(&a, &coming);
    assert_eq!(labels(&rows), ["Share", "Not interested in this event"]);
    assert!(matches!(&rows[0], Entry::Sub { entries, .. } if labels(entries) == ["link"]));
}

#[test]
fn audiobook_mark_as_finished_toggles_and_respects_offline() {
    let mut a = app();
    let book = Uri::audiobook("b1");
    let rows = entries(&a, &Subject::one(&book, "Book", None));
    assert!(matches!(
        at(&rows, "Mark as finished"),
        Entry::Item { enabled: true, action: Action::Do(Change::Played { episode, to: true }), .. } if *episode == book
    ));
    a.act(Action::Do(Change::Played { episode: book.clone(), to: true }), 0.1);
    let rows = entries(&a, &Subject::one(&book, "Book", None));
    assert!(matches!(
        at(&rows, "Mark as not started"),
        Entry::Item { enabled: true, action: Action::Do(Change::Played { episode, to: false }), .. } if *episode == book
    ));
    a.handle(Event::Online(false), 0.2);
    let rows = entries(&a, &Subject::one(&book, "Book", None));
    assert!(matches!(at(&rows, "Mark as not started"), Entry::Item { enabled: false, .. }));
}

#[test]
fn report_entries_match_official_client_surfaces_and_offline_state() {
    let mut a = app();
    // Enabled online on Artist, Author, Audiobook (normalized to spotify:show:).
    let artist_rows = entries(&a, &Subject::one(&Uri::artist("ar1"), "Artist", None));
    assert!(matches!(
        at(&artist_rows, "Report"),
        Entry::External { url: Some(u), .. } if u.contains("uri=spotify%3Aartist%3Aar1")
    ));
    let author_uri = Uri::parse("spotify:author:au1").unwrap();
    let author_rows = entries(&a, &Subject::one(&author_uri, "Author", None));
    assert!(matches!(
        at(&author_rows, "Report"),
        Entry::External { url: Some(u), .. } if u.contains("uri=spotify%3Aauthor%3Aau1")
    ));
    let book_rows = entries(&a, &Subject::one(&Uri::audiobook("bk1"), "Book", None));
    assert!(matches!(
        at(&book_rows, "Report"),
        Entry::External { url: Some(u), .. } if u.contains("uri=spotify%3Ashow%3Abk1")
    ));
    // Foreign playlist Report depends on can_report capability from fetchPlaylist.
    let pl = Uri::playlist("foreign");
    let rows_before = entries(&a, &Subject::one(&pl, "List", None));
    assert!(matches!(at(&rows_before, "Report"), Entry::External { url: None, .. }));
    let q = gravify_state::Query::Playlist(pl.clone(), 0);
    a.act(Action::Want(q.clone()), 0.1);
    a.handle(
        Event::Answer(
            q,
            Ok(gravify_state::Answer::Playlist(Box::new(gravify_model::Playlist {
                uri: pl.clone(),
                can_report: Some(true),
                ..Default::default()
            }))),
        ),
        0.1,
    );
    let rows_after = entries(&a, &Subject::one(&pl, "List", None));
    assert!(matches!(
        at(&rows_after, "Report"),
        Entry::External { url: Some(u), .. } if u.contains("uri=spotify%3Aplaylist%3Aforeign")
    ));
    // Absent on Track, Album, Show, Episode under live flags.
    for uri in [Uri::track("t1"), Uri::album("al1"), Uri::show("sh1"), Uri::episode("ep1")] {
        assert!(!labels(&entries(&a, &Subject::one(&uri, "X", None))).contains(&"Report"), "{uri}");
    }
    // Disabled when offline.
    a.handle(Event::Online(false), 0.2);
    assert!(matches!(
        at(&entries(&a, &Subject::one(&Uri::artist("ar1"), "Artist", None)), "Report"),
        Entry::External { url: None, .. }
    ));
}

#[test]
fn leaving_a_playlist_is_offered_only_once_its_request_is_known() {
    let mut a = app();
    let uri = Uri::playlist("shared");
    let query = gravify_state::Query::Playlist(uri.clone(), 0);
    a.act(Action::Want(query.clone()), 0.0);
    let list = gravify_model::Playlist { uri: uri.clone(), can_leave: Some(true), ..Default::default() };
    a.handle(Event::Answer(query, Ok(gravify_state::Answer::Playlist(Box::new(list)))), 0.0);
    let s = Subject::one(&uri, "", None);
    assert!(!a.knows_leaving, "nothing sends it yet");
    let without = entries(&a, &s);
    let rows = labels(&without);
    assert!(!rows.contains(&"Leave playlist"), "{rows:?}");
    assert!(rows.windows(2).all(|two| two != ["|", "|"]), "one line between two groups: {rows:?}");
    a.knows_leaving = true;
    assert!(matches!(at(&entries(&a, &s), "Leave playlist"), Entry::Item { enabled: true, .. }));
}
