//! What the profile, show, episode, audiobook and settings pages ask for: from the effect of the interface to the
//! requests and back. Everything here is invented.

use async_trait::async_trait;
use gravify_api::{ApiError, HttpMethod, Transport, TransportRequest, TransportResponse};
use gravify_model::{AccountSetting, ImageSet, PlaylistItemContent, RgbColor, Uri, UriKind};
use gravify_runtime::{Runtime, RuntimeConfig};
use gravify_state::dialogs::Cover;
use gravify_state::feeds::{Collection, Filter, Recent};
use gravify_state::store::{EpisodeFilter, EpisodeView, ProfileActions};
use gravify_state::{Answer, Change, Effect, Event, Failure, Query};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tempfile::TempDir;

#[derive(Default)]
struct Server {
    asked: Mutex<Vec<(HttpMethod, String, Vec<u8>)>>,
    broken: Mutex<Vec<(&'static str, u16)>>,
    /// The newest first: name, played, finished.
    episodes: Mutex<Vec<(String, u64, bool)>>,
    /// Marked as played by hand.
    marked: Mutex<Vec<&'static str>>,
    unread: Mutex<bool>,
    public: Mutex<bool>,
}

fn part(field: u8, data: &[u8]) -> Vec<u8> {
    [&[field << 3 | 2, data.len() as u8], data].concat()
}

fn about_marks(body: &[u8]) -> bool {
    body.windows(16).any(|w| w == b"markedasfinished")
}

/// Everything asked about is called like its address.
fn names(mut body: &[u8]) -> Vec<u8> {
    let mut rows = Vec::new();
    while let [_, length, rest @ ..] = body {
        let (entity, next) = rest.split_at(*length as usize);
        let uri = &entity[2..2 + entity[1] as usize];
        rows.extend(part(3, &[part(2, uri), part(3, &part(2, &part(2, uri)))].concat()));
        body = next;
    }
    // Group 178 holds the names.
    part(2, &[&[0x10, 0xb2, 1], &rows[..]].concat())
}

impl Server {
    fn answer(&self, request: &TransportRequest) -> Vec<u8> {
        let vars = request.variables.clone().unwrap_or_default();
        let episode = |i: usize, name: &str, played: u64, finished: bool, kind: &str| {
            json!({ "__typename": kind, "uri": format!("spotify:episode:e{i}"), "name": name,
                "duration": { "totalMilliseconds": 1000 },
                "playedState": { "playPositionMilliseconds": played,
                    "state": if finished { "COMPLETED" } else { "NOT_STARTED" } } })
        };
        let rows = |kind: &str| {
            let all = self.episodes.lock().unwrap();
            let (from, most) = (vars["offset"].as_u64().unwrap() as usize, vars["limit"].as_u64().unwrap() as usize);
            let rows: Vec<Value> = (from..all.len().min(from + most))
                .map(|i| json!({ "entity": { "data": episode(i, &all[i].0, all[i].1, all[i].2, kind) } }))
                .collect();
            json!({ "totalCount": all.len(), "items": rows })
        };
        let v = match request.operation.as_deref() {
            Some("profileAttributes") => json!({
                "data": { "me": { "profile": { "uri": "spotify:user:alice", "username": "alice", "name": "Alice" } } }
            }),
            Some("accountAttributes") => json!({ "data": { "me": { "account": { "product": "premium" } } } }),
            Some("queryPodcastEpisodes") => json!({ "data": { "podcastUnionV2": { "episodesV2": rows("Episode") } } }),
            Some("queryBookChapters") => json!({ "data": { "podcastUnionV2": { "chaptersV2": rows("Chapter") } } }),
            Some("queryShowMetadataV2") => json!({ "data": { "podcastUnionV2": { "uri": "spotify:show:s", "name": "S",
                "trailerV2": { "data": episode(0, "Sample", 0, false, "Chapter") } } } }),
            Some("getEpisodeOrChapter") => {
                let mut one = episode(1, "One", 0, false, "Episode");
                let url = "https://spclient.wg.spotify.com/transcript-read-along/v2/episode/e1";
                one["transcripts"] = json!({ "items": [{ "readAlongUrlV2": url }] });
                json!({ "data": { "episodeUnionV2": one } })
            }
            Some("queryWhatsNewFeed") => {
                let looks = |mut e: Value, formats: &[&str], wide: bool| {
                    e["mediaTypes"] = json!(formats);
                    e["coverArt"] = json!({ "sources": [{ "url": "https://i/square" }] });
                    let color = |n: u8| json!({ "backgroundBase": { "alpha": 255, "red": n, "green": n, "blue": n } });
                    e["visualIdentity"]["squareCoverImage"]["extractedColorSet"] =
                        json!({ "minContrast": color(90), "highContrast": color(60), "higherContrast": color(30) });
                    if wide {
                        let image = json!({ "data": { "__typename": "ImageV2",
                            "sources": [{ "url": "https://i/wide", "maxWidth": 640, "maxHeight": 360 }] } });
                        e["visualIdentity"]["sixteenByNineCoverImage"]["image"] = image;
                    }
                    e
                };
                let one = |n: usize| episode(n, "One", 0, false, "Episode");
                let row = |data: Value| json!({ "id": "1", "state": { "state": "NEW" }, "content": { "data": data } });
                json!({ "data": { "whatsNewFeedItems": { "items": [
                    row(one(1)),
                    row(looks(one(2), &["AUDIO", "VIDEO"], true)),
                    row(looks(one(3), &["AUDIO"], true)),
                    row(looks(one(4), &["VIDEO"], false)),
                ] } } })
            }
            Some("SetItemsStateInWhatsNewFeed") => json!({ "data": {} }),
            Some("fetchPlaylist" | "fetchPlaylistContents") => {
                assert_eq!(vars["uri"], "spotify:playlist:37i9dQZF1FgnTBfUlzkeKt");
                json!({ "data": { "playlistV2": { "__typename": "Playlist", "name": "Your Episodes",
                    "content": { "totalCount": 101, "items": [
                        { "uid": "u", "itemV2": { "data": episode(1, "One", 0, false, "Episode") } }
                    ] } } } })
            }
            Some(op @ ("addToLibrary" | "removeFromLibrary")) => {
                json!({ "data": { op: { "__typename": "EmptyResponse" } } })
            }
            Some("libraryV3") => json!({ "data": { "me": { "libraryV3": { "totalCount": 1, "items": [
                { "item": { "_uri": "spotify:album:x", "data": { "__typename": "Album", "name": "X" } } }
            ] } } } }),
            Some(other) => panic!("unexpected {other}"),
            None if request.url.contains("/content-filter/") => json!({ "contentFilters": [
                { "title": "Indie", "query": "tags contains indie" }, { "title": "Rare", "query": "tags contains rare" }
            ] }),
            None if request.body.as_deref().is_some_and(about_marks) => {
                let marked = self.marked.lock().unwrap();
                return marked.iter().flat_map(|uri| part(1, &part(1, uri.as_bytes()))).collect();
            }
            None if request.url.contains("/collection/v2/paging") => {
                return [&b"\x0a\x11\x0a\x0fspotify:track:a"[..], b"\x0a\x11\x0a\x0fspotify:track:b"].concat();
            }
            None if request.url.contains("extended-metadata")
                && request.body.as_ref().unwrap().ends_with(b"\x08\xb6\x01") =>
            {
                // The song "a" is described as "indie". Every song takes 100 seconds.
                let row = |uri: &[u8], data: &[u8]| part(3, &[part(2, uri), part(3, &part(2, data))].concat());
                let words = [&[0x10, 6][..], &row(b"spotify:track:a", &part(1, &part(1, b"indie")))].concat();
                let mut lengths = vec![0x10, 0xb6, 1];
                for uri in [&b"spotify:track:a"[..], b"spotify:track:b", b"spotify:track:c"] {
                    if request.body.as_ref().unwrap().windows(uri.len()).any(|w| w == uri) {
                        lengths.extend(row(uri, &part(1, &[8, 100])));
                    }
                }
                return [part(2, &words), part(2, &lengths)].concat();
            }
            None if request.url.contains("extended-metadata")
                && request.body.as_ref().unwrap().windows(3).any(|w| w == b"\x08\x8a\x01") =>
            {
                // The book "later" comes out in 2100, "old" came out in 1970.
                let row = |uri: &[u8], data: &[u8]| part(3, &[part(2, uri), part(3, &part(2, data))].concat());
                let announced =
                    |seconds: &[u8]| [part(2, &[&[8], seconds].concat()), part(3, &part(3, b"Later"))].concat();
                let (later, old) = (&b"spotify:show:later"[..], &b"spotify:show:old"[..]);
                let news = [row(later, &announced(b"\x80\xae\x99\xa4\x0f")), row(old, &announced(b"\x01"))].concat();
                let facts = [row(later, &[0x20, 7]), row(old, &[0x20, 7])].concat();
                return [
                    part(2, &[&[0x10, 0x8a, 1], &news[..]].concat()),
                    part(2, &[&[0x10, 52], &facts[..]].concat()),
                ]
                .concat();
            }
            None if request.url.contains("/list/recents/page") => json!({ "revision": "r", "contents": { "items": [
                { "uri": "spotify:track:a", "attributes": { "timestamp": "86400000", "formatAttributes": [
                    { "key": "content_type_music" }, { "key": "recent_type_played" }] } },
                { "uri": "spotify:episode:e", "attributes": { "timestamp": "1000", "formatAttributes": [
                    { "key": "content_type_podcasts" }, { "key": "recent_type_played" }] } },
            ] } }),
            None if request.url.contains("extended-metadata") => return names(request.body.as_ref().unwrap()),
            None if request.url.contains("/GetNotifications") => json!({ "notifications": [
                { "title": "News", "isNew": true, "action": { "uri": "spotify:playlist:p" } }
            ], "forwardCursor": "f", "latestCursor": "l" }),
            None if request.url.contains("/GetUserHasUnreadNotification") => {
                json!({ "userHasUnreadNotification": *self.unread.lock().unwrap() })
            }
            None if request.url.contains("/transcript-read-along/") => json!({
                "timeSyncedStatus": 3, "section": [{ "startMs": 5, "text": { "sentence": { "text": "Hi" } } }]
            }),
            None if request.url.contains("/hidden/state") => json!({ "state": "HIDDEN_CAN_UNHIDE" }),
            None if request.url.contains("/v4/user-profile") => json!({ "uploadToken": "tok" }),
            None if request.url.contains("/configuration/attributes") => {
                let row = |key: &[u8], value: &[u8]| part(1, &[part(1, key), part(2, &part(4, value))].concat());
                let public: &[u8] = if *self.public.lock().unwrap() { b"1" } else { b"0" };
                return [row(b"publish-playlist", public), row(b"autoplay", b"0")].concat();
            }
            None if request.url.ends_with("/playlist/v2/playlist") => json!({ "uri": "spotify:playlist:new" }),
            None if request.url.contains("read-settings") => return vec![0x18, 1, 0x28, 1],
            None if request.url.contains("/artists?") => {
                let artist = b"\x0a\x10spotify:artist:a";
                return [&[0x0a, artist.len() as u8], &artist[..]].concat();
            }
            None => return Vec::new(),
        };
        serde_json::to_vec(&v).unwrap()
    }
}

#[async_trait]
impl Transport for Server {
    async fn send(&self, request: TransportRequest) -> Result<TransportResponse, ApiError> {
        let name = match (&request.operation, &request.variables) {
            (Some(op), Some(v)) if v.get("offset").is_some() => format!("{op} {}+{}", v["offset"], v["limit"]),
            (Some(op), _) => op.clone(),
            _ => request.url.replace("https://spclient.wg.spotify.com", ""),
        };
        let broken = self.broken.lock().unwrap().clone();
        // What the body names can be broken alone, for the sets that share one path.
        let body = String::from_utf8_lossy(request.body.as_deref().unwrap_or_default());
        let hit = |what: &str| name.contains(what) || body.contains(what);
        let status = broken.iter().find(|(what, _)| hit(what)).map_or(200, |(_, status)| *status);
        self.asked.lock().unwrap().push((request.method, name, request.body.clone().unwrap_or_default()));
        let body = if status == 200 { self.answer(&request) } else { Vec::new() };
        Ok(TransportResponse { status, content_type: None, headers: Vec::new(), body })
    }
}

struct Lab {
    server: Arc<Server>,
    runtime: Runtime,
    _dir: TempDir,
}

impl Lab {
    fn new() -> Self {
        let dir = TempDir::new().unwrap();
        let server = Arc::new(Server::default());
        let mut config = RuntimeConfig::custom(server.clone(), true);
        config.settings_path = dir.path().join("settings.json");
        config.pictures.cache_dir = dir.path().join("pictures");
        config.time_zone = Some("UTC".into());
        config.covers = Some(Arc::new(|handle| (handle == 7).then(|| b"picture".to_vec())));
        let runtime = Runtime::start(config, || {}).unwrap();
        assert!(matches!(runtime.events.recv().unwrap(), Event::SignedIn));
        Self { server, runtime, _dir: dir }
    }

    fn change(&self, change: Change) -> Result<Option<Uri>, Failure> {
        self.runtime.send(Effect::Change(change.clone()));
        match self.runtime.events.recv_timeout(Duration::from_secs(5)).unwrap() {
            Event::Changed(c, result) if c == change => result,
            other => panic!("unexpected {other:?}"),
        }
    }

    fn ask(&self, query: Query) -> Result<Answer, Failure> {
        self.runtime.send(Effect::Fetch(query.clone()));
        loop {
            match self.runtime.events.recv_timeout(Duration::from_secs(5)).unwrap() {
                Event::Answer(q, answer) if q == query => return answer,
                // A look into the folders says what it found, whatever was asked.
                Event::LocalFiles(_) => {}
                other => panic!("unexpected {other:?}"),
            }
        }
    }

    fn liked_ms(&self) -> u64 {
        match self.ask(Query::LikedLength) {
            Ok(Answer::LikedLength(ms)) => ms,
            other => panic!("unexpected {other:?}"),
        }
    }

    /// Names of the episodes and how many there are.
    fn episodes(&self, view: &EpisodeView, offset: usize) -> (u64, Vec<String>) {
        match self.ask(Query::ShowEpisodes(Uri::show("s"), view.clone(), offset)) {
            Ok(Answer::ShowEpisodes(p)) => (p.total.unwrap(), p.items.iter().map(|e| e.name.to_string()).collect()),
            other => panic!("unexpected {other:?}"),
        }
    }

    /// What was asked for since the last look, without the questions for the own name and for the marked episodes.
    fn asked(&self) -> Vec<(HttpMethod, String, Vec<u8>)> {
        let all = std::mem::take(&mut *self.server.asked.lock().unwrap());
        all.into_iter()
            .filter(|(_, name, body)| {
                !name.ends_with("Attributes") && !(name.ends_with("/paging") && about_marks(body))
            })
            .collect()
    }

    fn names(&self) -> Vec<String> {
        self.asked().into_iter().map(|(_, name, _)| name).collect()
    }

    fn list(&self, rows: impl IntoIterator<Item = (u64, bool)>) {
        let rows = rows.into_iter().enumerate().map(|(i, (played, finished))| (format!("n{i}"), played, finished));
        *self.server.episodes.lock().unwrap() = rows.collect();
    }

    fn break_down(&self, what: &[(&'static str, u16)]) {
        *self.server.broken.lock().unwrap() = what.to_vec();
    }
}

#[test]
fn the_menu_of_a_profile_leaves_out_what_the_server_does_not_say() {
    let lab = Lab::new();
    let ask = |user: &str| match lab.ask(Query::ProfileActions(user.into())) {
        Ok(Answer::ProfileActions(actions)) => Ok(actions),
        Err(e) => Err(e),
        other => panic!("unexpected {other:?}"),
    };
    let all = ask("bob").unwrap();
    assert_eq!((all.blocked, all.activity_hidden), (Some(false), Some(true)));
    assert!(all.report_url.unwrap().contains("spotify%3Auser%3Abob"));
    assert_eq!(lab.names().len(), 3);
    lab.break_down(&[("hidden/state", 403), ("user-profile-view", 500)]);
    assert_eq!(ask("bob"), Ok(ProfileActions { blocked: Some(false), ..Default::default() }));
    lab.break_down(&[("/", 500)]);
    assert_eq!(ask("bob"), Err(Failure::Other));
    lab.names();
    // There is nothing to block, hide or report about oneself.
    assert_eq!(ask("alice"), Ok(ProfileActions::default()));
    assert!(lab.names().is_empty());
}

#[test]
fn a_book_that_is_not_out_yet_has_a_page_made_of_its_announcement() {
    let lab = Lab::new();
    lab.break_down(&[("queryShowMetadataV2", 404)]);
    let Ok(Answer::Show(show)) = lab.ask(Query::Show(Uri::show("later"), 0)) else { panic!() };
    assert_eq!((&show.uri, &*show.media_type), (&Uri::audiobook("later"), "audiobook"));
    let Ok(Answer::Audiobook(book)) = lab.ask(Query::Audiobook(show.uri, 0)) else { panic!() };
    let coming = book.coming.as_ref().unwrap();
    assert_eq!((&*book.name, coming.release_unix, coming.duration_ms), ("Later", 4_102_444_800, 7));
    assert!(book.chapters.is_empty());
    // Out by now, or never announced: the refusal stands.
    assert_eq!(lab.ask(Query::Show(Uri::show("old"), 0)).unwrap_err(), Failure::NotFound);
    assert_eq!(lab.ask(Query::Show(Uri::show("s"), 0)).unwrap_err(), Failure::NotFound);
    // A server in trouble says nothing about the book, so nothing else is asked.
    lab.names();
    lab.break_down(&[("queryShowMetadataV2", 500)]);
    assert!(lab.ask(Query::Show(Uri::show("later"), 0)).is_err());
    assert!(lab.names().iter().all(|name| !name.contains("extended-metadata")));
}

#[test]
fn leaving_a_playlist_asks_the_server_nothing() {
    let lab = Lab::new();
    lab.names();
    assert!(lab.change(Change::LeavePlaylist(Uri::playlist("shared"))).is_err());
    assert!(lab.names().is_empty());
}

#[test]
fn artists_and_privacy_are_answered() {
    let lab = Lab::new();
    let Ok(Answer::People(page)) = lab.ask(Query::RecentArtists("bob".into())) else { panic!() };
    assert_eq!((page.total, &page.items[0].uri), (Some(1), &Uri::artist("a")));
    let Ok(Answer::ProfilePrivacy(shown)) = lab.ask(Query::ProfilePrivacy) else { panic!() };
    assert_eq!((shown.show_follows, shown.show_published_playlists), (false, true));
}

#[test]
fn new_playlists_are_public_only_when_the_account_says_so() {
    let lab = Lab::new();
    let create = || Change::CreatePlaylist { name: "New".into(), items: [].into(), folder: None, private: false };
    let made = Ok(Some(Uri::playlist("new")));
    // Creating and entering it into the list. A third request makes it public.
    let requests = |lab: &Lab| {
        assert_eq!(lab.change(create()), made);
        lab.names().len()
    };
    assert_eq!(requests(&lab), 2, "not known yet");
    *lab.server.public.lock().unwrap() = true;
    let Ok(Answer::AccountSettings(found)) = lab.ask(Query::AccountSettings) else { panic!() };
    assert_eq!((found.new_playlists_public, found.autoplay), (Some(true), false));
    lab.names();
    assert_eq!(lab.change(create()), made);
    let asked = lab.asked();
    assert_eq!(asked.len(), 3);
    let last: Value = serde_json::from_slice(&asked[2].2).unwrap();
    let op = &last["deltas"][0]["ops"][0]["updateItemAttributes"];
    assert_eq!(
        (&op["item"]["uri"], &op["newAttributes"]["values"]["public"]),
        (&json!("spotify:playlist:new"), &json!(true))
    );
    let queue = Change::CreatePlaylist { name: "Queue".into(), items: [].into(), folder: None, private: true };
    assert_eq!(lab.change(queue), made);
    assert_eq!(lab.names().len(), 2, "what was heard is nobody else's business");
    // The playlist is there then, so it must not sound as if nothing had happened.
    lab.break_down(&[("addToPlaylist", 429)]);
    let items = (0..81).map(|n| Uri::track(&n.to_string())).collect();
    let queue = Change::CreatePlaylist { name: "Queue".into(), items, folder: None, private: true };
    assert_eq!(lab.change(queue), Err(Failure::Unfinished));
    assert_eq!(lab.names().len(), 3, "not tried again");
    lab.break_down(&[]);

    let account = |to| Change::Account(AccountSetting::NewPlaylists, to);
    lab.break_down(&[("clientsettings", 403)]);
    assert_eq!(lab.change(account(false)), Err(Failure::Other));
    lab.break_down(&[]);
    lab.names();
    assert_eq!(requests(&lab), 3, "a refused change changes nothing");
    assert_eq!(lab.change(account(false)), Ok(None));
    assert_eq!(lab.names(), ["/clientsettings/api/v1/"]);
    assert_eq!(requests(&lab), 2);
}

#[test]
fn a_profile_is_changed_step_by_step_and_a_lost_file_changes_nothing() {
    let lab = Lab::new();
    let cover = |handle| {
        Some(Some(Cover {
            preview: ImageSet::default(),
            handle,
            mime: "image/jpeg".into(),
            bytes: 7,
            width: 300,
            height: 300,
        }))
    };
    let edit = |photo| Change::EditProfile { user: Uri::user("alice"), name: Some("Ada ".into()), photo };
    assert_eq!(lab.change(edit(cover(7))), Ok(None));
    let asked = lab.asked();
    let urls: Vec<_> = asked.iter().map(|(_, url, _)| url.as_str()).collect();
    let picture = "/identity/v3/profile-image/alice";
    let upload = "https://image-upload.spotify.com/v4/user-profile";
    assert_eq!(urls, ["/identity/v3/user/username/alice", upload, &format!("{picture}/tok")]);
    assert!(asked[0].2.ends_with(b"\x03Ada") && asked[1].2 == b"picture");

    assert_eq!(lab.change(edit(Some(None))), Ok(None));
    assert_eq!(lab.asked()[1].0, HttpMethod::Delete);
    assert_eq!(lab.change(edit(cover(8))), Err(Failure::Other));
    let other = Change::EditProfile { user: Uri::user("bob"), name: Some("Ada".into()), photo: None };
    assert_eq!(lab.change(other), Err(Failure::Other));
    assert!(lab.asked().is_empty());
    lab.break_down(&[("/identity/v3/user", 500)]);
    assert_eq!(lab.change(edit(cover(7))), Err(Failure::Other));
    assert_eq!(lab.asked().len(), 1);
}

#[test]
fn small_changes_send_one_request_and_report_a_refusal() {
    let lab = Lab::new();
    for (change, place) in [
        (Change::HideActivity { user: Uri::user("bob"), to: true }, "/listening-activity/v1/hide"),
        (Change::RateShow { uri: Uri::show("s"), stars: 5 }, "/ratings/v1/rating/show/s?market=from_token"),
        (Change::ProfilePrivacy { follows: Some(true), playlists: None }, "/profile-privacy/v2/store-settings"),
    ] {
        lab.break_down(&[]);
        assert_eq!(lab.change(change.clone()), Ok(None));
        lab.break_down(&[(place, 403)]);
        assert_eq!(lab.change(change), Err(Failure::Other));
        assert_eq!(lab.names(), [place, place]);
    }
}

#[test]
fn the_oldest_episodes_come_from_the_end_of_the_list() {
    let lab = Lab::new();
    lab.list([(0, false); 70]);
    let oldest = EpisodeView { oldest: true, ..Default::default() };
    let (total, names) = lab.episodes(&oldest, 0);
    assert_eq!((total, names.len(), &*names[0], &*names[49]), (70, 50, "n69", "n20"));
    let (_, names) = lab.episodes(&oldest, 50);
    assert_eq!((names.len(), &*names[0], &*names[19]), (20, "n19", "n0"));
    let (first, rest) = ("queryPodcastEpisodes 0+1", ["queryPodcastEpisodes 20+50", "queryPodcastEpisodes 0+20"]);
    assert_eq!(lab.names(), [first, rest[0], first, rest[1]]);
    lab.list([]);
    assert_eq!(lab.episodes(&oldest, 0), (0, vec![]));
}

#[test]
fn filters_read_a_show_once_until_an_episode_is_marked() {
    let lab = Lab::new();
    lab.list((0..120).map(|i| (if i == 3 || i == 110 { 5 } else { 0 }, i % 2 == 0)));
    let view = |filter, oldest, text: &str| EpisodeView { filter, oldest, text: text.into() };
    let (total, names) = lab.episodes(&view(EpisodeFilter::Unplayed, false, ""), 50);
    assert_eq!((total, names.len(), &*names[0]), (60, 10, "n101"));
    assert_eq!(lab.names().len(), 3);
    // Finished ones are not in progress, also when a position is left over.
    assert_eq!(lab.episodes(&view(EpisodeFilter::InProgress, false, ""), 0), (1, vec!["n3".into()]));
    let (total, names) = lab.episodes(&view(EpisodeFilter::All, true, " N11"), 0);
    assert_eq!((total, &*names[0], &*names[10]), (11, "n119", "n11"));
    assert!(lab.names().is_empty());

    assert_eq!(lab.change(Change::Played { episode: Uri::episode("e3"), to: true }), Ok(None));
    lab.names();
    lab.list([(0, true); 3]);
    assert_eq!(lab.episodes(&view(EpisodeFilter::InProgress, false, ""), 0), (0, vec![]));
    assert_eq!(lab.names().len(), 1);
}

#[test]
fn episodes_marked_by_hand_count_as_played_everywhere() {
    let lab = Lab::new();
    lab.list([(0, false); 3]);
    *lab.server.marked.lock().unwrap() = vec!["spotify:episode:e1", "spotify:show:book"];
    let marks = || {
        let all = std::mem::take(&mut *lab.server.asked.lock().unwrap());
        all.iter().filter(|(_, name, body)| name.ends_with("/paging") && about_marks(body)).count()
    };
    let finished = |query| match lab.ask(query) {
        Ok(Answer::Episode(e)) => vec![e.finished],
        Ok(Answer::ShowEpisodes(p)) => p.items.iter().map(|e| e.finished).collect(),
        Ok(Answer::Collection(p)) => {
            let episode = |c: &_| matches!(c, PlaylistItemContent::Episode(e) if e.finished);
            p.items.iter().map(|i| episode(&i.content)).collect()
        }
        other => panic!("unexpected {other:?}"),
    };
    let all = || Query::ShowEpisodes(Uri::show("s"), EpisodeView::default(), 0);

    // Without an answer the episodes still come, and the next look asks again.
    lab.break_down(&[("/paging", 500)]);
    assert_eq!(finished(all()), [false; 3]);
    lab.break_down(&[]);
    assert_eq!(finished(all()), [false, true, false]);
    assert_eq!(marks(), 2);
    assert_eq!(finished(Query::Episode(Uri::episode("e1"))), [true]);
    assert_eq!(finished(Query::Collection(Collection::Episodes, 0)), [true]);
    let unplayed = EpisodeView { filter: EpisodeFilter::Unplayed, ..Default::default() };
    assert_eq!(lab.episodes(&unplayed, 0), (2, vec!["n0".into(), "n2".into()]));

    lab.change(Change::Played { episode: Uri::episode("e1"), to: false }).unwrap();
    lab.change(Change::Played { episode: Uri::episode("e2"), to: true }).unwrap();
    assert_eq!(finished(all()), [false, false, true]);
    assert_eq!(lab.episodes(&unplayed, 0), (2, vec!["n0".into(), "n1".into()]));
    lab.break_down(&[("/write", 500)]);
    lab.change(Change::Played { episode: Uri::episode("e2"), to: false }).unwrap_err();
    assert_eq!(finished(all()), [false, false, true]);
    assert_eq!(marks(), 0, "read once");
}

#[test]
fn an_episode_shows_its_text_without_chapters_but_not_without_both() {
    let lab = Lab::new();
    let query = Query::EpisodeSections(Uri::episode("e1"));
    let Ok(Answer::EpisodeSections(all)) = lab.ask(query.clone()) else { panic!() };
    assert_eq!((all.transcript[0].start_ms, &*all.transcript[0].text), (Some(5), "Hi"));
    assert!(all.chapters.is_empty() && !all.creator_provided);
    lab.break_down(&[("extended-metadata", 500)]);
    let Ok(Answer::EpisodeSections(all)) = lab.ask(query.clone()) else { panic!() };
    assert_eq!(all.transcript.len(), 1);
    lab.break_down(&[("extended-metadata", 500), ("getEpisodeOrChapter", 500)]);
    assert!(lab.ask(query).is_err());
}

#[test]
fn a_book_goes_on_in_the_chapter_that_was_started_last() {
    let lab = Lab::new();
    let resume = |rows: &[(u64, bool)]| {
        // The sample comes first in the list and is no chapter.
        lab.list([(0, false)].into_iter().chain(rows.iter().copied()));
        let Ok(Answer::BookDetails(book)) = lab.ask(Query::BookDetails(Uri::show("s"))) else { panic!() };
        assert_eq!((&*book.sample.unwrap().name, book.duration_ms), ("Sample", 1000 * rows.len() as u64));
        (book.resume.map(|u| u.id().to_owned()), book.position_ms, book.finished)
    };
    assert_eq!(resume(&[(0, false), (0, false)]), (None, 0, false));
    assert_eq!(resume(&[(0, true), (400, false), (0, false)]), (Some("e2".into()), 1400, false));
    assert_eq!(resume(&[(0, true), (0, false)]), (Some("e2".into()), 1000, false));
    assert_eq!(resume(&[(0, true), (0, true)]), (None, 2000, true));
}

#[test]
fn genres_know_their_songs() {
    let lab = Lab::new();
    let Ok(Answer::LikedGenres(tags)) = lab.ask(Query::LikedGenres) else { panic!() };
    // "Rare" has no song and is left out.
    assert_eq!((tags.len(), &*tags[0].name), (1, "Indie"));
    assert_eq!(tags[0].tracks, [Uri::track("a")].into());
    assert_eq!(lab.names().len(), 3);
    // The page asks for both, but the songs are read once.
    assert_eq!(lab.liked_ms(), 200_000);
    assert!(lab.names().is_empty());
}

#[test]
fn the_length_of_the_liked_songs_follows_a_change() {
    let lab = Lab::new();
    lab.break_down(&[("/collection/v2/paging", 500)]);
    assert!(lab.ask(Query::LikedLength).is_err());
    lab.break_down(&[]);
    assert_eq!(lab.liked_ms(), 200_000);
    lab.names();
    let save = |id: &str, to| lab.change(Change::Save { uris: [Uri::track(id)].into(), to }).unwrap();
    save("c", true);
    assert_eq!(lab.liked_ms(), 300_000);
    save("a", false);
    assert_eq!(lab.liked_ms(), 200_000);
    let asked = lab.names();
    assert!(!asked.iter().any(|name| name.contains("/paging")), "{asked:?}");
}

#[test]
fn a_refused_collection_rests_for_every_artist() {
    let lab = Lab::new();
    lab.break_down(&[("/collection/v2/paging", 429)]);
    for artist in ["a", "b", "c"] {
        assert!(matches!(lab.ask(Query::ArtistSaved(Uri::artist(artist))), Err(Failure::Busy(_))));
    }
    assert_eq!(lab.names().iter().filter(|name| name.contains("/paging")).count(), 1);
}

#[test]
fn a_page_of_the_library_does_not_wait_for_the_types_of_its_albums() {
    let lab = Lab::new();
    assert!(matches!(lab.ask(Query::Library(Default::default(), 0)), Ok(Answer::Library(_))));
    let asked = lab.names();
    assert!(!asked.iter().any(|name| name.contains("extended-metadata")), "{asked:?}");
}

#[test]
fn hidden_songs_need_both_answers_and_the_taste_profile_has_its_own() {
    let lab = Lab::new();
    // The fake server has the same two songs in every set, and no context for them.
    let Ok(Answer::Hidden(hidden)) = lab.ask(Query::Hidden) else { panic!() };
    assert!(hidden.in_context.is_empty() && hidden.artists.len() == 2);
    assert_eq!(lab.names(), ["/collection/v2/paging"; 2]);
    assert!(matches!(lab.ask(Query::Taste), Ok(Answer::Taste(all)) if all.len() == 2));
    lab.break_down(&[("ignoreinrecs", 403)]);
    assert!(lab.ask(Query::Taste).is_err(), "a failure is told, so that somebody asks again");
    assert!(lab.ask(Query::Hidden).is_ok());
    lab.break_down(&[("artistban", 403)]);
    assert!(lab.ask(Query::Hidden).is_err());
}

fn lines(answer: Result<Answer, Failure>) -> Vec<String> {
    let Ok(Answer::Recents(page)) = answer else { panic!("unexpected {answer:?}") };
    let line = |e: &Recent| match e {
        Recent::Date(day) => format!("# {day}"),
        Recent::Item(entry) => entry.item.title.to_string(),
    };
    page.entries.iter().map(line).collect()
}

#[test]
fn recents_take_their_names_from_a_second_request() {
    let lab = Lab::new();
    let (song, episode) = ("spotify:track:a", "spotify:episode:e");
    assert_eq!(
        lines(lab.ask(Query::Recents(Filter::All))),
        ["# Fri, Jan 2, 1970", song, "# Thu, Jan 1, 1970", episode]
    );
    assert_eq!(lab.names(), ["/playlist/v2/list/recents/page?format=json", "/extended-metadata/v0/extended-metadata"]);
    assert_eq!(lines(lab.ask(Query::Recents(Filter::Podcasts))), ["# Thu, Jan 1, 1970", episode]);
    assert_eq!(lines(lab.ask(Query::Recents(Filter::Music))), ["# Fri, Jan 2, 1970", song]);
    lab.break_down(&[("extended-metadata", 500)]);
    assert!(lab.ask(Query::Recents(Filter::All)).is_err());
}

#[test]
fn releases_and_authors_are_answered() {
    let lab = Lab::new();
    let Ok(Answer::Releases(all)) = lab.ask(Query::Releases(Filter::Podcasts)) else { panic!() };
    assert_eq!((&*all[0].card.title, all[0].unread_id.as_deref()), ("One", Some("1")));
    assert_eq!(all[0].details, ["Episode".into(), "1 sec".into()]);
    // A wide picture only where there is a video to it. The ends of the colors are the least and the most contrast.
    let looks = |r: &gravify_state::feeds::Release| (r.wide, r.card.images.largest().unwrap_or_default().to_string());
    let (wide, square) = ("https://i/wide".to_owned(), "https://i/square".to_owned());
    assert_eq!(
        all[1..].iter().map(looks).collect::<Vec<_>>(),
        [(true, wide), (false, square.clone()), (false, square)]
    );
    let gray = |n| RgbColor::new(n, n, n);
    assert_eq!((all[0].shades, all[2].shades), (None, Some((gray(90), gray(30)))));
    lab.break_down(&[("queryWhatsNewFeed", 403)]);
    assert!(lab.ask(Query::Releases(Filter::All)).is_err());
    lab.break_down(&[]);
    let uri = Uri::parse("spotify:author:w").unwrap();
    let Ok(Answer::Author(author)) = lab.ask(Query::Author(uri.clone())) else { panic!() };
    assert_eq!((&*author.person.title, author.person.kind), ("spotify:author:w", UriKind::Author));
}

#[test]
fn saved_episodes_come_in_pages() {
    let lab = Lab::new();
    for offset in [0, 100] {
        let answer = lab.ask(Query::Collection(Collection::Episodes, offset));
        let Ok(Answer::Collection(page)) = answer else { panic!("unexpected {answer:?}") };
        assert_eq!((page.offset, page.total, page.items.len()), (offset as u64, Some(101), 1));
        assert_eq!(page.items[0].content.uri(), &Uri::episode("e1"));
    }
    assert!(lab.names().iter().any(|n| n.ends_with(" 100+100")));
}

#[test]
fn local_files_follow_the_settings_and_ask_nobody() {
    let lab = Lab::new();
    let folder = lab._dir.path().join("music");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("Song.mp3"), b"damaged").unwrap();
    let count = || match lab.ask(Query::Collection(Collection::Local, 0)) {
        Ok(Answer::Collection(page)) => page.total.unwrap(),
        other => panic!("unexpected {other:?}"),
    };
    lab.runtime.update_settings(|s| s.local_file_sources = vec![folder.to_string_lossy().into()]);
    assert_eq!(count(), 0);
    lab.runtime.update_settings(|s| s.show_local_files = true);
    // The player finds a song also when no page has asked for the list, and when its length was counted differently.
    let (player, uri) = (lab.runtime.local_files(), Uri::parse("spotify:local:::Song:0").unwrap());
    let song = Some(folder.join("Song.mp3"));
    assert_eq!(player.find(&Uri::parse("spotify:local:::song:2").unwrap()), song);
    assert_eq!(player.find(&Uri::parse("spotify:local:::Song:9").unwrap()), None);
    assert_eq!(player.about(std::slice::from_ref(&uri)).first().map(|(_, t)| &*t.name), Some("Song"));
    assert_eq!(count(), 1);
    assert_eq!(lab.runtime.local_file(&uri), song);
    let rows = player.all();
    assert!(rows.len() == 1 && !rows[0].uid.contains("music"), "other devices are not told the folder");
    lab.runtime.update_settings(|s| s.show_local_files = false);
    assert_eq!(player.find(&uri), None, "switched off, nothing of them plays");
    assert!(lab.names().is_empty());
}

#[test]
fn updates_are_read_and_watched() {
    let lab = Lab::new();
    let next = || lab.runtime.events.recv_timeout(Duration::from_secs(5)).unwrap();
    // The first word comes even when there is nothing, and when nobody answers.
    lab.runtime.send(Effect::WatchUpdates);
    assert!(matches!(next(), Event::UpdatesUnread(false)));
    lab.break_down(&[("GetUserHasUnread", 500)]);
    lab.runtime.send(Effect::WatchUpdates);
    assert!(matches!(next(), Event::UpdatesUnread(false)));
    lab.break_down(&[]);
    *lab.server.unread.lock().unwrap() = true;
    lab.runtime.send(Effect::WatchUpdates);
    assert!(matches!(next(), Event::UpdatesUnread(true)));
    lab.names();

    lab.runtime.send(Effect::FetchUpdates(None));
    let Event::Updates(page) = next() else { panic!() };
    assert_eq!((page.cursor, page.next.as_deref(), page.latest.as_deref()), (None, Some("f"), Some("l")));
    assert_eq!((page.items[0].unread, &page.items[0].item.uri), (true, &Uri::playlist("p")));
    lab.runtime.send(Effect::FetchUpdates(Some("f".into())));
    let Event::Updates(page) = next() else { panic!() };
    assert_eq!(page.cursor.as_deref(), Some("f"));
    lab.break_down(&[("GetNotifications", 403)]);
    lab.runtime.send(Effect::FetchUpdates(None));
    assert!(matches!(next(), Event::UpdatesFailed));
    lab.names();

    lab.runtime.send(Effect::ResetUpdates("l".into()));
    lab.runtime.send(Effect::SeenReleases(["1".into()].into()));
    let until = std::time::Instant::now() + Duration::from_secs(5);
    while lab.server.asked.lock().unwrap().len() < 2 && std::time::Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
    let mut names = lab.names();
    names.sort();
    assert_eq!(names, ["/gander/v2/ResetLatestCursor", "SetItemsStateInWhatsNewFeed"]);

    lab.runtime.sign_out();
    assert!(matches!(next(), Event::SignedOut));
    lab.runtime.send(Effect::WatchUpdates);
    lab.runtime.send(Effect::SeenReleases(["1".into()].into()));
    lab.runtime.send(Effect::FetchUpdates(None));
    assert!(matches!(next(), Event::UpdatesFailed));
    assert!(lab.names().is_empty());
}
