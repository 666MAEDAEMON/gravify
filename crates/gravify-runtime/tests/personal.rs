//! What the account decides about songs, people and playlists, and where a song can be added: from the effect of the
//! interface to the requests and back. Everything here is invented.

use async_trait::async_trait;
use gravify_api::{ApiError, HttpMethod, Transport, TransportRequest, TransportResponse};
use gravify_model::Uri;
use gravify_runtime::{Runtime, RuntimeConfig};
use gravify_state::store::{Destination, DestinationOrder, DestinationPage, Destinations};
use gravify_state::{Answer, Change, Effect, Event, Failure, Query};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tempfile::TempDir;

/// A line of the list: address, name, may be edited, time, revision.
type Line = (String, String, bool, u64, u8);

/// A small account on the server.
#[derive(Default)]
struct Server {
    asked: Mutex<Vec<(HttpMethod, String, Vec<u8>)>>,
    /// Answers with this status when the operation or the address contains the text.
    broken: Mutex<Option<(&'static str, u16)>>,
    /// The library knows where the playlists are and nothing else about them.
    nameless: Mutex<bool>,
    /// Answers after a minute and a half when the operation or the address contains the text.
    slow: Mutex<Option<&'static str>>,
    list: Mutex<Vec<Line>>,
    songs: Mutex<HashMap<String, Vec<String>>>,
}

fn varint(out: &mut Vec<u8>, mut v: u64) {
    while v > 0x7f {
        out.push(v as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

fn num(out: &mut Vec<u8>, field: u64, v: u64) {
    varint(out, field << 3);
    varint(out, v);
}

fn text(out: &mut Vec<u8>, field: u64, v: impl AsRef<[u8]>) {
    varint(out, field << 3 | 2);
    varint(out, v.as_ref().len() as u64);
    out.extend_from_slice(v.as_ref());
}

impl Server {
    fn list(&self) -> Vec<u8> {
        let (mut items, mut metas) = (Vec::new(), Vec::new());
        for (uri, name, can_edit, time, revision) in self.list.lock().unwrap().iter() {
            let (mut item, mut meta, mut attributes, mut capabilities) = (vec![], vec![], vec![], vec![]);
            text(&mut item, 1, uri);
            text(&mut items, 3, item);
            if !name.is_empty() {
                text(&mut attributes, 1, name);
                num(&mut capabilities, 5, (*can_edit).into());
                text(&mut meta, 1, [*revision]);
                text(&mut meta, 2, attributes);
                num(&mut meta, 3, 1);
                num(&mut meta, 4, *time);
                text(&mut meta, 5, if name.starts_with("Bob") { "bob" } else { "alice" });
                text(&mut meta, 7, capabilities);
            }
            text(&mut metas, 4, meta);
        }
        let (mut out, mut contents) = (Vec::new(), items);
        contents.extend(metas);
        text(&mut out, 1, "r");
        text(&mut out, 5, contents);
        out
    }

    fn answer(&self, request: &TransportRequest) -> Vec<u8> {
        let v = match request.operation.as_deref() {
            Some("profileAttributes") => json!({
                "data": { "me": { "profile": { "uri": "spotify:user:alice", "username": "alice", "name": "Alice" } } }
            }),
            Some("accountAttributes") => json!({ "data": { "me": { "account": { "product": "premium" } } } }),
            Some("recentSearches") => json!({ "data": { "recentSearches": { "recentSearchesItems": { "items": [
                { "data": { "__typename": "Artist", "uri": "spotify:artist:a", "profile": { "name": "A" } } }
            ] } } } }),
            Some("removeRecentSearches") => {
                json!({ "data": { "removeFromRecentSearches": { "__typename": "EmptyResponse" } } })
            }
            Some("libraryV3") => {
                let item = |kind: &str, uri: &str, name: &str, more: Value| {
                    let mut data = json!({ "__typename": kind, "uri": uri, "name": name });
                    data.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
                    if kind == "Playlist" && *self.nameless.lock().unwrap() {
                        data = json!({ "__typename": "GenericError" });
                    }
                    json!({ "pinned": name.starts_with("Pinned"), "item": { "_uri": uri, "data": data } })
                };
                let liked = json!({ "count": 7 });
                let mut items = vec![item("PseudoPlaylist", "spotify:collection:tracks", "Pinned songs", liked)];
                // The library has them the other way round.
                items.extend(self.list.lock().unwrap().iter().rev().filter(|l| l.0.contains(":playlist:")).map(|l| {
                    let url = format!("https://covers.test/{}", l.0);
                    let images = json!({ "items": [{ "sources": [{ "url": url, "width": 64, "height": 64 }] }] });
                    item("Playlist", &l.0, &l.1, json!({ "images": images }))
                }));
                json!({ "data": { "me": { "libraryV3": {
                    "__typename": "LibraryPage", "totalCount": items.len(), "items": items
                } } } })
            }
            Some("fetchPlaylist") => {
                let uri = request.variables.as_ref().unwrap()["uri"].as_str().unwrap().to_owned();
                let songs = self.songs.lock().unwrap().get(&uri).cloned().unwrap_or_default();
                let rows: Vec<Value> = songs
                    .iter()
                    .enumerate()
                    .map(|(i, id)| {
                        json!({ "uid": format!("row{i}"), "itemV2": { "data": {
                            "__typename": "Track", "uri": format!("spotify:track:{id}"), "name": id
                        } } })
                    })
                    .collect();
                json!({ "data": { "playlistV2": { "__typename": "Playlist", "uri": uri, "name": "P",
                    "content": { "totalCount": rows.len(), "items": rows } } } })
            }
            Some(other) => json!({ "data": { (other): { "__typename": "EmptyResponse" } } }),
            None if request.url.contains("/rootlist?") => return self.list(),
            None if request.url.ends_with("/v4/playlist") => json!({ "uploadToken": "tok" }),
            None if request.url.ends_with("/register-image") => json!({ "picture": "cGlj" }),
            None if request.url.ends_with("/changes") => json!({}),
            None if request.url.ends_with("/v2/playlist") => {
                json!({ "uri": "spotify:playlist:new", "revision": "cg==" })
            }
            None if request.url.ends_with("/extendp/") => {
                // There are 25 songs for every playlist.
                let asked: Value = serde_json::from_slice(request.body.as_deref().unwrap()).unwrap();
                let skip = asked["trackSkipIDs"].as_array().unwrap();
                let songs = (0..25).map(|i| format!("s{i}")).filter(|id| skip.iter().all(|s| s != id.as_str()));
                let songs = songs.take(asked["numResults"].as_u64().unwrap() as usize);
                let album = json!({ "id": "r", "name": "R" });
                let songs: Vec<_> = songs.map(|id| json!({ "id": id, "name": id, "album": album })).collect();
                json!({ "recommendedTracks": songs })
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
            (Some(op), Some(v)) if op == "fetchPlaylist" => format!("{op} {}", v["uri"].as_str().unwrap()),
            (Some(op), _) => op.clone(),
            _ => request.url.clone(),
        };
        let broken = *self.broken.lock().unwrap();
        let status = broken.filter(|(what, _)| name.contains(what)).map_or(200, |(_, status)| status);
        let late = self.slow.lock().unwrap().is_some_and(|what| name.contains(what));
        self.asked.lock().unwrap().push((request.method, name, request.body.clone().unwrap_or_default()));
        if late {
            tokio::time::sleep(Duration::from_secs(90)).await;
        }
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
        Self::with(Arc::default(), TempDir::new().unwrap())
    }

    /// Another start with the files of an earlier one.
    fn with(server: Arc<Server>, dir: TempDir) -> Self {
        let mut config = RuntimeConfig::custom(server.clone(), true);
        config.settings_path = dir.path().join("settings.json");
        config.pictures.cache_dir = dir.path().join("pictures");
        config.time_zone = Some("UTC".into());
        config.covers = Some(Arc::new(|handle| (handle == 7).then(|| b"picture".to_vec())));
        let runtime = Runtime::start(config, || {}).unwrap();
        assert!(matches!(runtime.events.recv().unwrap(), Event::SignedIn));
        Self { server, runtime, _dir: dir }
    }

    fn stop(self) -> (Arc<Server>, TempDir) {
        (self.server, self._dir)
    }

    fn ask(&self, query: Query) -> Result<Answer, Failure> {
        self.runtime.send(Effect::Fetch(query));
        match self.next() {
            Event::Answer(_, answer) => answer,
            other => panic!("unexpected {other:?}"),
        }
    }

    fn next(&self) -> Event {
        self.runtime.events.recv_timeout(Duration::from_secs(5)).unwrap()
    }

    fn change(&self, change: Change) -> Result<Option<Uri>, Failure> {
        self.runtime.send(Effect::Change(change.clone()));
        match self.next() {
            Event::Changed(c, result) if c == change => result,
            other => panic!("unexpected {other:?}"),
        }
    }

    fn places(&self, view: Destinations, offset: usize) -> Result<(usize, Vec<Destination>), Failure> {
        self.runtime.send(Effect::Fetch(Query::Destinations(view, offset)));
        match self.next() {
            Event::Answer(_, Ok(Answer::Destinations(places))) => Ok((places.total, places.rows)),
            Event::Answer(_, Err(e)) => Err(e),
            other => panic!("unexpected {other:?}"),
        }
    }

    /// What was asked for since the last look, without the questions for the own name.
    fn asked(&self) -> Vec<(HttpMethod, String, Vec<u8>)> {
        let all = std::mem::take(&mut *self.server.asked.lock().unwrap());
        all.into_iter().filter(|(_, name, _)| !name.ends_with("Attributes")).collect()
    }

    fn names(&self) -> Vec<String> {
        self.asked().into_iter().map(|(_, name, _)| name.replace("https://spclient.wg.spotify.com", "")).collect()
    }

    fn lines(&self, lines: &[(&str, &str, bool, u64)]) {
        let lines =
            lines.iter().map(|(uri, name, edit, time)| (format!("spotify:{uri}"), name.to_string(), *edit, *time, 1));
        *self.server.list.lock().unwrap() = lines.collect();
    }
}

fn contains(body: &[u8], text: &str) -> bool {
    body.windows(text.len()).any(|w| w == text.as_bytes())
}

#[test]
fn every_decision_reaches_the_server() {
    let lab = Lab::new();
    let (song, artist) = (Uri::track("t"), Uri::artist("a"));
    for (method, to) in [(HttpMethod::Post, true), (HttpMethod::Delete, false)] {
        assert_eq!(lab.change(Change::Block { user: Uri::user("bob"), to }), Ok(None));
        let asked = lab.asked();
        assert_eq!(asked[0].0, method);
        assert!(asked[0].1.contains("/socialgraph/v4/alice/is-blocking/bob"));
    }
    let list = Some(Uri::playlist("p"));
    for (change, set, uri) in [
        (Change::Hide { uri: song.clone(), context: list, to: true }, "playcontextbans", "spotify:playlist:p"),
        (Change::Hide { uri: song.clone(), context: None, to: true }, "ban", "spotify:track:t"),
        (Change::Hide { uri: artist.clone(), context: None, to: false }, "artistban", "spotify:artist:a"),
        (Change::Exclude { uri: song.clone(), to: true }, "ignoreinrecs", "spotify:track:t"),
        (Change::Played { episode: Uri::episode("e"), to: true }, "markedasfinished", "spotify:episode:e"),
    ] {
        assert_eq!(lab.change(change), Ok(None));
        let asked = lab.asked();
        assert_eq!(asked.len(), 1);
        assert!(asked[0].1.ends_with("/collection/v2/write"));
        assert!(contains(&asked[0].2, "alice") && contains(&asked[0].2, set) && contains(&asked[0].2, uri));
    }
    // Never playing an artist also stops following them.
    assert_eq!(lab.change(Change::Hide { uri: artist, context: None, to: true }), Ok(None));
    assert_eq!(lab.names(), ["/collection/v2/write", "removeFromLibrary"]);

    assert_eq!(lab.change(Change::ForgetSearches(None)), Ok(None));
    assert_eq!(lab.names(), ["recentSearches", "removeRecentSearches"]);
}

#[test]
fn a_refused_decision_is_reported_and_not_repeated() {
    let lab = Lab::new();
    let artist = Uri::artist("a");
    for (what, status, change, expected, requests) in [
        ("is-blocking", 404, Change::Block { user: Uri::user("bob"), to: true }, Failure::NotFound, 1),
        ("/write", 403, Change::Exclude { uri: artist.clone(), to: true }, Failure::Other, 1),
        ("/write", 500, Change::Hide { uri: artist.clone(), context: None, to: true }, Failure::Other, 1),
        ("removeFromLibrary", 500, Change::Hide { uri: artist, context: None, to: true }, Failure::Other, 2),
        ("recentSearches", 500, Change::ForgetSearches(None), Failure::Other, 1),
        ("register", 500, Change::Cover { playlist: Uri::playlist("p"), handle: Some(7) }, Failure::Other, 2),
    ] {
        *lab.server.broken.lock().unwrap() = Some((what, status));
        assert_eq!(lab.change(change), Err(expected), "{what}");
        assert_eq!(lab.names().len(), requests, "{what}");
    }
}

#[test]
fn a_chosen_cover_is_uploaded_and_a_lost_file_sends_nothing() {
    let lab = Lab::new();
    let cover = |handle| Change::Cover { playlist: Uri::playlist("p"), handle };
    assert_eq!(lab.change(cover(Some(7))), Ok(None));
    let asked = lab.asked();
    assert_eq!(asked[0].1, "https://image-upload.spotify.com/v4/playlist");
    assert_eq!(asked[0].2, b"picture");
    assert!(asked[1].1.ends_with("/playlist/p/register-image") && contains(&asked[1].2, "tok"));
    assert!(asked[2].1.ends_with("/playlist/p/changes") && contains(&asked[2].2, "cGlj"));

    assert_eq!(lab.change(cover(None)), Ok(None));
    let asked = lab.asked();
    assert!(asked.len() == 1 && contains(&asked[0].2, "LIST_PICTURE"));

    assert_eq!(lab.change(cover(Some(8))), Err(Failure::Other));
    assert!(lab.asked().is_empty());
}

#[test]
fn places_for_a_song_come_from_one_list() {
    let lab = Lab::new();
    lab.lines(&[
        ("playlist:a", "Alpha", true, 1),
        ("start-group:0f:Trips", "", false, 0),
        ("playlist:b", "Bob and me", true, 2),
        ("end-group:0f", "", false, 0),
        ("playlist:c", "Bob alone", false, 3),
    ]);
    let (total, places) = lab.places(Destinations::default(), 0).unwrap();
    let names: Vec<_> = places.iter().map(|p| (&*p.name, p.collaborative)).collect();
    assert_eq!((total, names), (2, vec![("Alpha", false), ("Trips", false)]));
    let inside = Destinations { folder: Some(places[1].uri.clone()), ..Default::default() };
    let (total, places) = lab.places(inside, 0).unwrap();
    assert_eq!((total, &*places[0].name, places[0].collaborative), (1, "Bob and me", true));
    // Every letter of a search is a question, but not a request.
    for text in ["b", "bo", "bob"] {
        let (total, places) = lab.places(Destinations { search: text.into(), ..Default::default() }, 0).unwrap();
        assert_eq!((total, &places[0].uri), (1, &Uri::playlist("b")));
    }
    let asked = lab.names();
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(asked[0].starts_with("/playlist/v2/user/alice/rootlist?decorate="));

    // The own change shows in the next answer.
    assert_eq!(lab.change(Change::DeletePlaylist(Uri::playlist("a"))), Ok(None));
    lab.names();
    lab.lines(&[]);
    assert_eq!(lab.places(Destinations::default(), 0).unwrap(), (0, vec![]));
    assert_eq!(lab.names().len(), 1);
}

#[test]
fn a_song_is_found_in_the_playlists_on_the_page_and_unchanged_ones_are_read_once() {
    let lab = Lab::new();
    let ids: Vec<String> = (0..60).map(|i| format!("playlist:p{i}")).collect();
    let lines: Vec<_> = ids.iter().enumerate().map(|(i, id)| (&**id, "List", true, 1000 - i as u64)).collect();
    lab.lines(&lines);
    lab.server.songs.lock().unwrap().insert("spotify:playlist:p9".into(), ["x", "y", "x"].map(String::from).into());
    let view = |song: &str| Destinations { item: Some(Uri::track(song)), ..Default::default() };

    let (total, places) = lab.places(view("x"), 0).unwrap();
    assert_eq!((total, places.len()), (60, 50));
    assert_eq!((&places[0].uri, places[0].holds), (&Uri::playlist("p9"), true));
    assert_eq!(places[1].uri, Uri::playlist("p0"));
    assert!(places[1..].iter().all(|p| !p.holds));
    // One request for the list, one for the covers and one for each playlist that is shown.
    assert_eq!(lab.names().len(), 52);

    let (_, places) = lab.places(view("y"), 0).unwrap();
    assert!(places[0].holds);
    assert!(lab.names().is_empty());
    assert_eq!(lab.places(view("y"), 50).unwrap().1.len(), 10);
    assert_eq!(lab.names().len(), 10);

    // After a change only the playlist with a new revision is read again.
    lab.server.songs.lock().unwrap().clear();
    lab.server.list.lock().unwrap()[9].4 = 2;
    let uids = ["row1".into()].into();
    assert_eq!(lab.change(Change::RemoveFromPlaylist { playlist: Uri::playlist("p9"), uids }), Ok(None));
    lab.names();
    assert!(lab.places(view("y"), 0).unwrap().1.iter().all(|p| !p.holds));
    let asked = lab.names();
    assert!(asked.len() == 3 && asked[2] == "fetchPlaylist spotify:playlist:p9", "{asked:?}");
}

#[test]
fn songs_of_the_own_playlists_are_known_and_kept_until_a_playlist_changes() {
    use gravify_state::store::mark;
    let songs = |lab: &Lab| match lab.ask(Query::Placed) {
        Ok(Answer::Placed(songs)) => Ok(songs),
        Ok(other) => panic!("{other:?}"),
        Err(failure) => Err(failure),
    };
    let lab = Lab::new();
    lab.lines(&[("playlist:a", "A", true, 1), ("playlist:b", "B", true, 1), ("playlist:c", "Bob's", false, 1)]);
    let put = |list: &str, of: &[&str]| {
        let of = of.iter().map(|s| s.to_string()).collect();
        lab.server.songs.lock().unwrap().insert(format!("spotify:playlist:{list}"), of);
    };
    put("a", &["x", "y"]);
    put("b", &["y", "z"]);
    put("c", &["foreign"]);
    let known = songs(&lab).unwrap();
    assert_eq!(known.len(), 3);
    assert!(known.contains(&mark(&Uri::track("z"))) && !known.contains(&mark(&Uri::track("foreign"))));
    assert_eq!(lab.names().iter().filter(|n| n.starts_with("fetchPlaylist")).count(), 2);

    // The next start finds them on the disk, and reads only what has changed since.
    let (server, dir) = lab.stop();
    server.songs.lock().unwrap().insert("spotify:playlist:b".into(), vec!["new".into()]);
    server.list.lock().unwrap()[1].4 = 2;
    let lab = Lab::with(server, dir);
    let known = songs(&lab).unwrap();
    assert!(known.contains(&mark(&Uri::track("new"))) && !known.contains(&mark(&Uri::track("z"))));
    let read: Vec<String> = lab.names().into_iter().filter(|n| n.starts_with("fetchPlaylist")).collect();
    assert_eq!(read, ["fetchPlaylist spotify:playlist:b"]);
}

#[test]
fn the_sheet_gets_covers_pins_counts_and_the_order_with_its_first_answer() {
    let lab = Lab::new();
    lab.lines(&[
        ("playlist:a", "Alpha", true, 3),
        ("start-group:0f:Trips", "", false, 0),
        ("playlist:b", "Beta", true, 2),
        ("end-group:0f", "", false, 0),
        ("playlist:c", "Pinned one", true, 1),
    ]);
    lab.server.songs.lock().unwrap().insert("spotify:playlist:b".into(), vec!["x".into()]);
    // Known from the marks beside the songs, so the sheet has not to look into any playlist.
    lab.ask(Query::Placed).unwrap();
    lab.names();
    let ask = |order| {
        let view = Destinations { item: Some(Uri::track("x")), order, ..Default::default() };
        match lab.ask(Query::Destinations(view, 0)) {
            Ok(Answer::Destinations(page)) => page,
            other => panic!("{other:?}"),
        }
    };
    let names = |page: &DestinationPage| page.rows.iter().map(|p| p.name.to_string()).collect::<Vec<_>>();
    let page = ask(DestinationOrder::Updated);
    assert_eq!(names(&page), ["Beta", "Pinned one", "Alpha", "Trips"]);
    let beta = &page.rows[0];
    assert!(beta.holds && beta.from.as_deref() == Some("Trips") && beta.songs == Some(1));
    assert!(beta.images.largest().is_some_and(|url| url.ends_with("playlist:b")));
    assert!(page.rows[1].pinned && page.rows[3].inside == (0, 1));
    let own = page.own.as_ref().unwrap();
    assert!(own.uri.is_liked_songs() && own.songs == Some(7) && own.pinned);
    let asked = lab.names();
    assert!(!asked.iter().any(|n| n.starts_with("fetchPlaylist")), "{asked:?}");

    assert_eq!(names(&ask(DestinationOrder::Alphabetical)), ["Beta", "Pinned one", "Alpha", "Trips"]);
    assert!(lab.names().is_empty());
    assert_eq!(names(&ask(DestinationOrder::Added)), ["Beta", "Pinned one", "Alpha", "Trips"]);
    assert_eq!(lab.names(), ["libraryV3"]);

    // A library that cannot describe its playlists, or does not answer, takes no cover away.
    *lab.server.nameless.lock().unwrap() = true;
    for broken in [None, Some(("libraryV3", 500))] {
        *lab.server.broken.lock().unwrap() = broken;
        lab.change(Change::Exclude { uri: Uri::track("x"), to: true }).unwrap();
        let page = ask(DestinationOrder::Updated);
        assert_eq!(names(&page), ["Beta", "Pinned one", "Alpha", "Trips"]);
        assert!(page.rows[0].holds && page.rows[1].pinned);
        assert!(page.rows[0].images.largest().is_some_and(|url| url.ends_with("playlist:b")), "{broken:?}");
        assert_eq!(page.own.unwrap().songs, Some(7));
    }
}

#[test]
fn the_sheet_opens_without_the_library() {
    let lab = Lab::new();
    lab.lines(&[("playlist:a", "Alpha", true, 3)]);
    *lab.server.broken.lock().unwrap() = Some(("libraryV3", 500));
    let view = Destinations { item: Some(Uri::track("x")), ..Default::default() };
    let Ok(Answer::Destinations(page)) = lab.ask(Query::Destinations(view, 0)) else { panic!() };
    assert!(page.rows.len() == 1 && page.rows[0].images.largest().is_none());
}

#[test]
fn playlists_the_library_cannot_name_get_the_name_from_the_accounts_own_list() {
    let lab = Lab::new();
    lab.lines(&[("playlist:a", "Alpha", true, 3), ("playlist:b", "Beta", true, 2)]);
    let library = || match lab.ask(Query::Library(Default::default(), 0)).unwrap() {
        Answer::Library(page) => page.items,
        other => panic!("unexpected {other:?}"),
    };
    let whole = library();
    let names = |items: &[gravify_model::LibraryItem]| items.iter().map(|i| i.name.clone()).collect::<Vec<_>>();
    assert!(whole.len() > 2 && whole.iter().all(|i| !i.incomplete));
    assert!(!lab.names().iter().any(|n| n.contains("/rootlist?")), "it is only asked for when it is needed");
    *lab.server.nameless.lock().unwrap() = true;
    let half = library();
    assert_eq!(names(&half), names(&whole));
    assert_eq!(half.iter().filter(|i| i.incomplete).count(), whole.len() - 1);
    // The other list is gone as well: the rows still come, for the program may know them.
    *lab.server.broken.lock().unwrap() = Some(("rootlist", 500));
    lab.change(Change::Exclude { uri: Uri::track("x"), to: true }).unwrap();
    assert_eq!(library().len(), whole.len());
}

#[tokio::test(start_paused = true)]
async fn the_library_does_not_wait_long_for_names_and_does_not_ask_for_them_with_every_page() {
    let server = Arc::new(Server::default());
    *server.list.lock().unwrap() = vec![("spotify:playlist:a".into(), "Alpha".into(), true, 1, 1)];
    *server.nameless.lock().unwrap() = true;
    let client = gravify_api::SpotifyClient::new(server.clone());
    let (account, memory) = Default::default();
    let ask = |offset| {
        let query = Query::Library(Default::default(), offset);
        let (client, account, memory) = (&client, &account, &memory);
        async move { gravify_runtime::fetch::fetch(client, &query, "UTC", account, memory).await.unwrap() }
    };
    let asked = || server.asked.lock().unwrap().iter().filter(|(_, name, _)| name.contains("/rootlist?")).count();
    *server.slow.lock().unwrap() = Some("rootlist");
    let start = tokio::time::Instant::now();
    tokio::join!(ask(0), ask(50));
    assert!(start.elapsed() < Duration::from_secs(5), "{:?}", start.elapsed());
    assert_eq!(asked(), 1);
    *server.slow.lock().unwrap() = None;
    *server.broken.lock().unwrap() = Some(("rootlist", 500));
    ask(0).await;
    assert_eq!(asked(), 1, "it failed a moment ago");
}

#[test]
fn done_sends_exactly_what_was_chosen() {
    let lab = Lab::new();
    lab.server.songs.lock().unwrap().insert("spotify:playlist:old".into(), ["x", "y", "x"].map(String::from).into());
    let place = |id: &str| Destination { uri: Uri::playlist(id), ..Default::default() };
    let change = Change::Curate {
        item: Uri::track("x"),
        saved: Some(false),
        add: [place("new")].into(),
        remove: [place("old")].into(),
        placed: [true, true],
    };
    assert_eq!(lab.change(change.clone()), Ok(None));
    let asked = lab.asked();
    let names: Vec<&str> = asked.iter().map(|(_, name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        ["addToPlaylist", "fetchPlaylist spotify:playlist:old", "removeFromPlaylist", "removeFromLibrary"]
    );
    assert!(contains(&asked[0].2, "spotify:playlist:new") && contains(&asked[0].2, "spotify:track:x"));
    // Every row of the song, and no other.
    assert!(contains(&asked[2].2, "row0") && contains(&asked[2].2, "row2") && !contains(&asked[2].2, "row1"));

    // The like is last: after a failure it did not happen.
    *lab.server.broken.lock().unwrap() = Some(("removeFromPlaylist", 500));
    assert_eq!(lab.change(change), Err(Failure::Other));
    assert!(!lab.names().iter().any(|n| n == "removeFromLibrary"));
}

#[test]
fn unknown_occurrences_are_a_failure_and_not_an_empty_answer() {
    let lab = Lab::new();
    lab.lines(&[("playlist:a", "Alpha", true, 1), ("playlist:b", "Beta", true, 1)]);
    let view = Destinations { item: Some(Uri::track("x")), ..Default::default() };
    *lab.server.broken.lock().unwrap() = Some(("playlist:b", 403));
    assert_eq!(lab.places(view.clone(), 0), Err(Failure::Refused));
    // Deleted a moment ago is no failure.
    *lab.server.broken.lock().unwrap() = Some(("playlist:b", 404));
    assert_eq!(lab.places(view.clone(), 0).unwrap().0, 2);
    *lab.server.broken.lock().unwrap() = Some(("rootlist", 500));
    lab.runtime.send(Effect::Change(Change::Exclude { uri: Uri::track("x"), to: true }));
    assert!(matches!(lab.next(), Event::Changed(_, Ok(None))));
    assert_eq!(lab.places(view, 0), Err(Failure::Other));
}

#[test]
fn songs_are_proposed_for_a_playlist_only() {
    let lab = Lab::new();
    let ask = |uri: Uri, skip: &[Uri], count| {
        lab.runtime.send(Effect::Fetch(Query::Recommendations(uri, 0, skip.into(), count)));
        match lab.next() {
            Event::Answer(_, Ok(Answer::Tracks(p))) => Ok(p.items.iter().map(|t| t.uri.id().to_owned()).collect()),
            Event::Answer(_, Err(e)) => Err(e),
            other => panic!("unexpected {other:?}"),
        }
    };
    let ids = |of: &[&str]| Ok::<Vec<String>, Failure>(of.iter().map(|id| id.to_string()).collect());
    assert_eq!(ask(Uri::playlist("p"), &[], 2), ids(&["s0", "s1"]));
    assert_eq!(ask(Uri::playlist("p"), &[Uri::track("s0"), Uri::track("s2")], 3), ids(&["s1", "s3", "s4"]));
    assert_eq!(ask(Uri::track("x"), &[], 5), Err(Failure::Other));
}

#[test]
fn a_mixed_playlist_opens_also_when_the_mixing_is_refused() {
    let lab = Lab::new();
    for (broken, requests) in [(None, 3), (Some(("/signals", 403)), 3)] {
        *lab.server.broken.lock().unwrap() = broken;
        let change = Change::CreateMixedPlaylist { name: "My Playlist #1".into(), folder: None };
        assert_eq!(lab.change(change), Ok(Some(Uri::playlist("new"))));
        let asked = lab.names();
        assert!(asked.len() == requests && asked[2] == "/playlist/v2/playlist/new/signals", "{asked:?}");
    }
    *lab.server.broken.lock().unwrap() = Some(("/v2/playlist", 500));
    assert_eq!(lab.change(Change::CreateMixedPlaylist { name: "N".into(), folder: None }), Err(Failure::Other));
    assert_eq!(lab.names().len(), 1);
}

/// The sign beside a song of this PC, from the question to the click. The web part is asked nothing about it.
#[test]
fn a_song_of_this_pc_is_looked_up_and_saved_in_the_collection() {
    let lab = Lab::new();
    let song = gravify_model::local::address("Fern", "", "Green Year", 61);
    let saved = |lab: &Lab, uris: &[Uri]| match lab.ask(Query::Saved(uris.into())) {
        Ok(Answer::Saved(all)) => all,
        other => panic!("unexpected {other:?}"),
    };
    let one = std::slice::from_ref(&song);
    assert_eq!(saved(&lab, one), [(song.clone(), false)]);
    assert_eq!(lab.names(), ["/collection/v2/paging"]);
    lab.change(Change::Save { uris: one.into(), to: true }).unwrap();
    assert_eq!(saved(&lab, one), [(song.clone(), true)]);
    assert_eq!(lab.names(), ["/collection/v2/write"], "its own change is known without a question");
    // A refusal is not remembered as "not saved".
    let lab = Lab::new();
    *lab.server.broken.lock().unwrap() = Some(("/collection/v2/paging", 403));
    assert!(lab.ask(Query::Saved(one.into())).is_err());
}

/// The sheet of a song of this PC: into one playlist, out of another one.
#[test]
fn the_sheet_moves_a_song_of_this_pc() {
    let lab = Lab::new();
    let song = gravify_model::local::address("Fern", "", "Green Year", 61);
    let place = |id: &str, holds| Destination { uri: Uri::playlist(id), holds, ..Default::default() };
    lab.change(Change::Curate {
        item: song.clone(),
        saved: Some(true),
        add: [place("new", false)].into(),
        remove: [].into(),
        placed: [false, true],
    })
    .unwrap();
    let asked = lab.asked();
    let sent: Vec<_> = asked.iter().map(|(_, name, _)| name.rsplit("spotify.com").next().unwrap()).collect();
    assert_eq!(sent, ["/playlist/v2/playlist/new/changes", "/collection/v2/write"]);
    assert!(asked.iter().all(|(_, _, body)| contains(body, song.as_str())));
}
