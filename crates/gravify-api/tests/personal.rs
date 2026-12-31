//! Blocking, hiding, the taste profile, played episodes, covers and the account's list of playlists: the exact
//! requests, and what happens when they fail. Everything here is invented.

mod common;

use common::*;
use gravify_api::{ApiError, AuthMode, HttpMethod, TransportRequest};
use gravify_model::{PlaylistPosition, RootlistItem, RootlistPosition, Uri};
use serde_json::{json, Value};

#[tokio::test]
async fn blocking_a_person_posts_and_lifting_it_deletes_without_a_body() {
    let (client, script) = script([(200, vec![]), (204, vec![])]);
    let user = Uri::user("bob%20b/c");
    client.set_user_blocked("ali ce", &user, true).await.unwrap();
    client.set_user_blocked("spotify:user:ali ce", &user, false).await.unwrap();
    let asked = script.asked();
    assert_eq!(asked[0].method, HttpMethod::Post);
    assert_eq!(asked[1].method, HttpMethod::Delete);
    for request in asked {
        assert_eq!(
            request.url,
            format!("{SPCLIENT}/socialgraph/v4/ali%20ce/is-blocking/bob%20b%2Fc?market=from_token")
        );
        assert!(request.body.is_none() && !request.coalesce && request.auth == AuthMode::Required);
    }
}

/// Sends one write to the collection and gives its set and its item.
fn written(request: &TransportRequest) -> (String, Vec<Field>) {
    assert_eq!(
        (request.method, request.url.as_str()),
        (HttpMethod::Post, "https://spclient.wg.spotify.com/collection/v2/write")
    );
    assert_eq!(header(request, "Content-Type"), ["application/vnd.collection-v2.spotify.proto"]);
    assert_eq!(header(request, "Accept"), ["application/vnd.collection-v2.spotify.proto"]);
    assert!(!request.coalesce);
    let body = read(request.body.as_deref().unwrap());
    let [user, Field::Bytes(2, set), Field::Bytes(3, item), Field::Bytes(4, id)] = &body[..] else {
        panic!("unexpected body {body:?}")
    };
    assert_eq!(*user, bytes(1, "alice"));
    assert!(id.len() == 16 && id.iter().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
    let mut item = read(item);
    let Field::Num(2, added) = item.remove(1) else { panic!("no time") };
    assert!((1_700_000_000..10_000_000_000).contains(&added), "not in seconds: {added}");
    (String::from_utf8(set.clone()).unwrap(), item)
}

#[tokio::test]
async fn each_mark_is_written_to_its_own_set() {
    let (song, artist, episode) = (Uri::track("t"), Uri::artist("a"), Uri::episode("e"));
    let context = Uri::parse("spotify:user:bob:playlist:p").unwrap();
    let (client, script) = script(vec![(200, vec![]); 10]);
    for to in [true, false] {
        client.set_excluded_from_taste("alice", &song, to).await.unwrap();
        client.set_hidden("alice", &song, Some(&context), to).await.unwrap();
        client.set_hidden("alice", &song, None, to).await.unwrap();
        client.set_hidden("alice", &artist, None, to).await.unwrap();
        client.set_finished("alice", &episode, to).await.unwrap();
    }
    let expected = [
        ("ignoreinrecs", &song, None),
        ("playcontextbans", &song, Some("spotify:playlist:p")),
        ("ban", &song, None),
        ("artistban", &artist, None),
        ("markedasfinished", &episode, None),
    ];
    let asked = script.asked();
    for (i, request) in asked.iter().enumerate() {
        let (set, uri, context) = &expected[i % 5];
        let mut item = vec![bytes(1, uri.as_str())];
        if i >= 5 {
            item.push(Field::Num(3, 1));
        }
        item.extend(context.map(|c| bytes(4, c)));
        assert_eq!(written(request), (set.to_string(), item));
    }
    let ids: std::collections::HashSet<_> = asked.iter().map(|r| r.body.as_ref().unwrap().clone()).collect();
    assert_eq!(ids.len(), 10);
}

#[tokio::test]
async fn refused_marks_are_errors_and_asked_once() {
    let (song, me) = (Uri::track("t"), "alice");
    let (client, script) = script([(403, vec![]), (500, vec![]), (404, vec![])]);
    assert!(matches!(client.set_excluded_from_taste(me, &song, true).await, Err(ApiError::Forbidden { .. })));
    assert!(matches!(client.set_finished(me, &song, true).await, Err(ApiError::HttpStatus { status: 500, .. })));
    let gone = client.set_user_blocked(me, &Uri::user("bob"), true).await;
    assert!(matches!(gone, Err(ApiError::HttpStatus { status: 404, .. })));
    assert_eq!(script.asked().len(), 3);
    // Without a name nothing is sent.
    assert!(matches!(client.set_finished("", &song, true).await, Err(ApiError::InvalidInput(_))));
    assert!(matches!(client.set_user_blocked(me, &song, true).await, Err(ApiError::InvalidInput(_))));
}

#[tokio::test]
async fn clearing_the_searches_removes_what_is_listed() {
    let list = |items: Value| {
        json_body(json!({ "data": { "recentSearches": { "recentSearchesItems": { "items": items } } } }))
    };
    let artist = |id: &str| json!({ "data": { "__typename": "Artist", "uri": format!("spotify:artist:{id}"), "profile": { "name": id } } });
    let removed = json_body(json!({ "data": { "removeFromRecentSearches": { "__typename": "EmptyResponse" } } }));
    let (client, asked) = script([list(json!([artist("a"), artist("b")])), removed]);
    client.clear_recent_searches(50).await.unwrap();
    let asked = asked.asked();
    assert_eq!(asked[0].operation.as_deref(), Some("recentSearches"));
    assert_eq!(asked[0].variables.as_ref().unwrap()["limit"], 50);
    assert_eq!(asked[1].operation.as_deref(), Some("removeRecentSearches"));
    assert_eq!(asked[1].variables, Some(json!({ "uris": ["spotify:artist:a", "spotify:artist:b"] })));

    // What the server cannot describe goes too, but not without an address.
    let odd = |address: Value| json!({ "_uri": address, "data": { "__typename": "GenericError" } });
    let removed = json_body(json!({ "data": { "removeFromRecentSearches": { "__typename": "EmptyResponse" } } }));
    let (client, asked) = script([list(json!([odd(Value::Null), odd(json!("spotify:artist:c"))])), removed]);
    client.clear_recent_searches(50).await.unwrap();
    assert_eq!(asked.asked()[1].variables, Some(json!({ "uris": ["spotify:artist:c"] })));

    let (client, asked) = script([list(json!([]))]);
    client.clear_recent_searches(50).await.unwrap();
    assert_eq!(asked.asked().len(), 1);
    let (client, asked) = script([(500, vec![])]);
    assert!(client.clear_recent_searches(50).await.is_err());
    assert_eq!(asked.asked().len(), 1);
}

#[tokio::test]
async fn a_cover_is_uploaded_registered_and_set() {
    let image = b"\x89PNG and the rest".to_vec();
    let answers =
        [json_body(json!({ "uploadToken": "tok" })), json_body(json!({ "picture": "cGlj" })), json_body(json!({}))];
    let (client, script) = script(answers);
    client.set_playlist_cover(&Uri::playlist("p"), image.clone()).await.unwrap();
    let asked = script.asked();
    assert!(asked.iter().all(|r| r.method == HttpMethod::Post && !r.coalesce && r.auth == AuthMode::Required));

    assert_eq!(asked[0].url, "https://image-upload.spotify.com/v4/playlist");
    assert_eq!(header(&asked[0], "Content-Type"), ["image/jpeg"]);
    assert_eq!(asked[0].body.as_ref(), Some(&image));
    assert!(!asked[0].global_headers && asked[0].timeout.is_some());

    let sent = |i: usize| serde_json::from_slice::<Value>(asked[i].body.as_ref().unwrap()).unwrap();
    assert_eq!(asked[1].url, format!("{SPCLIENT}/playlist/v2/playlist/p/register-image"));
    assert_eq!(sent(1), json!({ "uploadToken": "tok" }));
    assert_eq!(asked[2].url, format!("{SPCLIENT}/playlist/v2/playlist/p/changes"));
    assert_eq!(
        sent(2)["deltas"][0]["ops"],
        json!([{ "kind": "UPDATE_LIST_ATTRIBUTES",
            "updateListAttributes": { "newAttributes": { "values": { "picture": "cGlj" } } } }])
    );
}

#[tokio::test]
async fn removing_a_cover_clears_the_attribute() {
    let (client, script) = script([json_body(json!({}))]);
    client.remove_playlist_cover(&Uri::playlist("p")).await.unwrap();
    let asked = script.asked();
    assert_eq!(asked[0].url, format!("{SPCLIENT}/playlist/v2/playlist/p/changes"));
    let sent: Value = serde_json::from_slice(asked[0].body.as_ref().unwrap()).unwrap();
    assert_eq!(
        sent["deltas"][0]["ops"],
        json!([{ "kind": "UPDATE_LIST_ATTRIBUTES",
            "updateListAttributes": { "newAttributes": { "values": {}, "noValue": ["LIST_PICTURE"] } } }])
    );
}

#[tokio::test]
async fn a_cover_stops_at_the_first_step_that_fails() {
    let ok = || json_body(json!({ "uploadToken": "tok" }));
    for answers in [
        vec![(413, vec![])],
        vec![json_body(json!({}))],
        vec![(200, b"not json".to_vec())],
        vec![ok(), (400, vec![])],
        vec![ok(), json_body(json!({ "picture": "" }))],
        vec![ok(), (200, vec![])],
        vec![ok(), json_body(json!({ "picture": "cGlj" })), (403, vec![])],
    ] {
        let steps = answers.len();
        let (client, script) = script(answers);
        assert!(client.set_playlist_cover(&Uri::playlist("p"), vec![1]).await.is_err());
        assert_eq!(script.asked().len(), steps);
    }
}

/// A line of the list with the message that describes it.
fn line(uri: &str, name: &str, owner: &str, can_edit: Option<bool>) -> (Vec<u8>, Vec<u8>) {
    let (mut item, mut meta) = (Vec::new(), Vec::new());
    text(&mut item, 1, uri);
    if !name.is_empty() {
        let mut attributes = Vec::new();
        text(&mut attributes, 1, name);
        text(&mut meta, 1, [0xab, 0x01]);
        text(&mut meta, 2, attributes);
        num(&mut meta, 3, 12);
        num(&mut meta, 4, 1_700_000_000_000);
        text(&mut meta, 5, owner);
    }
    if let Some(can_edit) = can_edit {
        let mut capabilities = Vec::new();
        num(&mut capabilities, 1, 1);
        num(&mut capabilities, 5, can_edit.into());
        text(&mut meta, 7, capabilities);
    }
    (item, meta)
}

fn list(revision: &str, lines: &[(Vec<u8>, Vec<u8>)], truncated: bool) -> (u16, Vec<u8>) {
    let (mut out, mut contents) = (Vec::new(), Vec::new());
    num(&mut contents, 1, 0);
    num(&mut contents, 2, truncated.into());
    lines.iter().for_each(|(item, _)| text(&mut contents, 3, item));
    lines.iter().for_each(|(_, meta)| text(&mut contents, 4, meta));
    text(&mut out, 1, revision);
    text(&mut out, 5, contents);
    (200, out)
}

#[tokio::test]
async fn the_list_of_playlists_keeps_folders_order_and_who_may_edit() {
    let first = [
        line("spotify:playlist:mine", "Mine", "alice", Some(true)),
        line("spotify:start-group:0a:Road+trips+%26+more", "", "", None),
        line("spotify:user:bob:playlist:shared", "Shared", "bob", Some(true)),
        line("spotify:start-group:0b:Inner", "", "", None),
    ];
    let second = [
        line("spotify:playlist:followed", "Followed", "bob", Some(false)),
        line("spotify:end-group:0b", "", "", None),
        line("spotify:playlist:gone", "", "", None),
        line("spotify:end-group:0a", "", "", None),
        line("spotify:playlist:plain", "Plain", "alice", None),
        line("spotify:playlist:other", "Other", "bob", None),
    ];
    let (client, script) = script([list("r", &first, true), list("r", &second, false)]);
    let found = client.rootlist("alice").await.unwrap();
    let (outer, inner) = (Uri::folder("alice", "0a"), Uri::folder("alice", "0b"));
    let short: Vec<(&str, &str, Option<&Uri>, bool)> =
        found.iter().map(|i| (i.uri.id(), &*i.name, i.parent.as_ref(), i.writable)).collect();
    assert_eq!(
        short,
        [
            ("mine", "Mine", None, true),
            ("0a", "Road trips & more", None, false),
            ("shared", "Shared", Some(&outer), true),
            ("0b", "Inner", Some(&outer), false),
            ("followed", "Followed", Some(&inner), false),
            ("plain", "Plain", None, true),
            ("other", "Other", None, false),
        ]
    );
    assert_eq!(
        found[2],
        RootlistItem {
            uri: Uri::playlist("shared"),
            name: "Shared".into(),
            parent: Some(outer),
            writable: true,
            owner: "bob".into(),
            length: Some(12),
            updated_at_ms: Some(1_700_000_000_000),
            revision: Some("ab01".into()),
        }
    );
    let asked = script.asked();
    let path = "/playlist/v2/user/alice/rootlist?decorate=revision%2Cattributes%2Clength%2Cowner%2Ccapabilities%2Cstatus_code%2Ctimestamp&from=";
    assert_eq!(asked[0].url, format!("{SPCLIENT}{path}0"));
    assert_eq!(asked[1].url, format!("{SPCLIENT}{path}4"));
    assert!(asked.iter().all(|r| r.method == HttpMethod::Get && header(r, "Accept") == ["application/x-protobuf"]));
}

#[tokio::test]
async fn a_list_that_cannot_be_trusted_is_an_error() {
    let lines = [line("spotify:playlist:a", "A", "alice", Some(true))];
    let mut undescribed = Vec::new();
    text(&mut undescribed, 3, &lines[0].0);
    let mut no_details = Vec::new();
    text(&mut no_details, 1, "r1");
    text(&mut no_details, 5, undescribed);
    for answers in [
        vec![(200, no_details)],
        vec![(200, vec![0x2a, 0x7f])],
        vec![list("r1", &lines, true), list("r2", &lines, false)],
        vec![list("r1", &[], true)],
        vec![(500, vec![])],
        vec![(200, vec![])],
    ] {
        let (client, script) = script(answers);
        assert!(client.rootlist("alice").await.is_err());
        script.asked();
    }
    let (client, _script) = script([list("r1", &[], false)]);
    assert_eq!(client.rootlist("alice").await.unwrap(), []);
}

#[tokio::test]
async fn a_mixed_playlist_is_created_and_then_told_to_mix() {
    let answers =
        [json_body(json!({ "uri": "spotify:playlist:new", "revision": "cmV2" })), (200, vec![]), (200, vec![])];
    let (client, script) = script(answers);
    let made = client.create_mixed_playlist("alice", "My Playlist #3", RootlistPosition::Top).await.unwrap();
    assert!(made.0 == Uri::playlist("new") && made.1.is_ok());
    let asked = script.asked();
    let urls: Vec<_> = asked.iter().map(|r| r.url.strip_prefix(SPCLIENT).unwrap()).collect();
    assert_eq!(
        urls,
        ["/playlist/v2/playlist", "/playlist/v2/user/alice/rootlist/changes", "/playlist/v2/playlist/new/signals"]
    );
    let signal = &asked[2];
    assert!(signal.method == HttpMethod::Post && !signal.coalesce);
    assert_eq!(header(signal, "spotify-apply-lenses"), ["mix"]);
    let body: Value = serde_json::from_slice(signal.body.as_deref().unwrap()).unwrap();
    // Field 1 is "mix" in the first one and true in the second.
    let sent = json!({ "identifier": "mix-state", "data": "CgNtaXg=", "clientPayload": "CAE=" });
    assert_eq!(body, json!({ "baseRevision": "cmV2", "emittedSignals": [sent] }));
}

#[tokio::test]
async fn a_playlist_that_cannot_be_mixed_is_still_a_new_playlist() {
    let made = |revision| json_body(json!({ "uri": "spotify:playlist:new", "revision": revision }));
    let (client, refused) = script([made("cmV2"), (200, vec![]), (403, vec![])]);
    let (uri, mixed) = client.create_mixed_playlist("alice", "N", RootlistPosition::Top).await.unwrap();
    assert!(uri == Uri::playlist("new") && matches!(mixed, Err(ApiError::Forbidden { .. })));
    assert_eq!(refused.asked().len(), 3);

    let (client, unknown) = script([made(""), (200, vec![])]);
    assert!(client.create_mixed_playlist("alice", "N", RootlistPosition::Top).await.unwrap().1.is_err());
    assert_eq!(unknown.asked().len(), 2);

    let (client, script) = script([(500, vec![])]);
    assert!(client.create_mixed_playlist("alice", "N", RootlistPosition::Top).await.is_err());
    assert_eq!(script.asked().len(), 1);
}

#[tokio::test]
async fn songs_for_a_playlist_leave_out_the_ones_shown_before() {
    let (client, script) = script([
        json_body(json!({ "recommendedTracks": [{
            "id": "t", "name": "Song", "duration": 61000, "explicit": true, "contentRating": [],
            "artists": [{ "id": "a", "name": "One" }, { "id": "b", "name": "Two" }],
            "album": { "id": "r", "name": "Record", "imageUrl": "https://i.example/300", "largeImageUrl": "https://i.example/640" }
        }] })),
        json_body(json!({ "error": "no" })),
        (403, vec![]),
    ]);
    let (list, skip) = (Uri::playlist("p"), [Uri::track("x"), Uri::episode("e")]);
    let found = client.playlist_recommendations(&list, &skip, 10).await.unwrap().items;
    assert_eq!((found.len(), &found[0].uri, &*found[0].artist_names()), (1, &Uri::track("t"), "One, Two"));
    assert_eq!((found[0].duration_ms, found[0].explicit, found[0].playable), (61000, true, true));
    assert_eq!(found[0].album.as_ref().unwrap().uri, Uri::album("r"));
    assert_eq!(
        (found[0].images.pick(300), found[0].images.largest()),
        (Some("https://i.example/300"), Some("https://i.example/640"))
    );
    assert!(client.playlist_recommendations(&list, &[], 10).await.is_err());
    assert!(client.playlist_recommendations(&list, &[], 10).await.is_err());
    assert!(client.playlist_recommendations(&Uri::album("r"), &[], 10).await.is_err());
    let asked = script.asked();
    assert_eq!(
        (asked[0].method, &*asked[0].url),
        (HttpMethod::Post, &*format!("{SPCLIENT}/playlistextender/extendp/"))
    );
    let body: Value = serde_json::from_slice(asked[0].body.as_deref().unwrap()).unwrap();
    assert_eq!(body, json!({ "playlistURI": "spotify:playlist:p", "trackSkipIDs": ["x"], "numResults": 10 }));
}

fn local(title: &str) -> Uri {
    gravify_model::local::address("Fern", "", title, 61)
}

#[tokio::test]
async fn songs_of_a_pc_are_saved_and_removed_together_in_the_collection() {
    let (client, script) = script([(200, vec![]), (200, vec![]), (403, vec![])]);
    let songs = [local("One"), local("Two")];
    client.set_in_collection("alice", &songs, true).await.unwrap();
    client.set_in_collection("alice", &songs[..1], false).await.unwrap();
    assert!(matches!(client.set_in_collection("alice", &songs, true).await, Err(ApiError::Forbidden { .. })));
    let asked = script.asked();
    assert_eq!(asked.len(), 3, "a refusal is not tried again");
    assert_eq!(asked[0].url, format!("{SPCLIENT}/collection/v2/write"));
    let body = read(asked[0].body.as_deref().unwrap());
    let items: Vec<_> =
        body.iter().filter_map(|f| if let Field::Bytes(3, item) = f { Some(read(item)) } else { None }).collect();
    let uris: Vec<_> = items.iter().map(|item| item[0].clone()).collect();
    assert_eq!(uris, songs.each_ref().map(|uri| bytes(1, uri.as_str())));
    assert!(items.iter().all(|item| item.len() == 2), "nothing says that they are removed");
    let (set, item) = written(&asked[1]);
    assert_eq!((set.as_str(), item), ("collection", vec![bytes(1, songs[0].as_str()), Field::Num(3, 1)]));
}

#[tokio::test]
async fn songs_of_a_pc_go_into_the_playlist_itself() {
    let row = |uid: &str, uri: &Uri| json!({ "uid": uid, "itemV2": { "data": { "__typename": "Track", "uri": uri.as_str(), "name": uid } } });
    // The order stays when songs of both kinds go together.
    let songs = [Uri::track("t"), local("One")];
    let list = json!({ "data": { "playlistV2": { "__typename": "Playlist", "uri": "spotify:playlist:p", "name": "P",
        "content": { "totalCount": 4, "items": [row("a", &Uri::track("a")), row("b", &Uri::track("b")), row("n1", &songs[0]), row("n2", &songs[1])] } } } });
    let done = || (200, b"{}".to_vec());
    let playlist = Uri::playlist("p");
    let moved = json_body(json!({ "data": { "moveItemsInPlaylist": { "__typename": "MoveItemsInPlaylistPayload" } } }));
    let (client, script) = script([
        done(),
        done(),
        done(),
        json_body(list.clone()),
        moved,
        done(),
        json_body(list),
        (500, vec![]),
        (403, vec![]),
    ]);
    client.add_to_playlist(&playlist, &songs, PlaylistPosition::Bottom).await.unwrap();
    client.add_to_playlist(&playlist, &songs[1..], PlaylistPosition::Top).await.unwrap();
    client.add_to_playlist(&playlist, &songs, PlaylistPosition::AfterUid("a".into())).await.unwrap();
    // They are in the list, though not at that place.
    client.add_to_playlist(&playlist, &songs, PlaylistPosition::BeforeUid("b".into())).await.unwrap();
    assert!(client.add_to_playlist(&playlist, &songs, PlaylistPosition::AfterUid("".into())).await.is_err());
    assert!(client.add_to_playlist(&playlist, &songs, PlaylistPosition::Bottom).await.is_err());
    let asked = script.asked();
    let changes: Vec<_> = asked.iter().filter(|r| r.url.ends_with("/playlist/v2/playlist/p/changes")).collect();
    assert_eq!((asked.len(), changes.len()), (9, 5));
    let op = |i: usize| {
        let sent: Value = serde_json::from_slice(changes[i].body.as_deref().unwrap()).unwrap();
        let ops = sent["deltas"][0]["ops"].as_array().unwrap().clone();
        assert_eq!((ops.len(), ops[0]["kind"].as_str()), (1, Some("ADD")));
        ops[0]["add"].clone()
    };
    let uris = |add: &Value| add["items"].as_array().unwrap().iter().map(|i| i["uri"].clone()).collect::<Vec<_>>();
    assert_eq!((uris(&op(0)), &op(0)["addLast"]), (songs.each_ref().map(|u| json!(u.as_str())).into(), &json!(true)));
    assert_eq!((uris(&op(1)).len(), &op(1)["addFirst"]), (1, &json!(true)));
    assert_eq!((&op(2)["addLast"], &op(2)["fromIndex"]), (&json!(true), &Value::Null));
    let to = asked[4].variables.as_ref().unwrap().to_string();
    assert!(to.contains("n1") && to.contains("n2") && to.contains("AFTER_UID"), "{to}");
    // Without a song of a PC the request is the one of the web part.
    let (client, script) = common::script([json_body(json!({ "data": { "addItemsToPlaylist": {} } }))]);
    let _ = client.add_to_playlist(&playlist, &songs[..1], PlaylistPosition::Bottom).await;
    assert_eq!(script.asked()[0].operation.as_deref(), Some("addToPlaylist"));
}
