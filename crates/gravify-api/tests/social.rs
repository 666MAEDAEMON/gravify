//! People, the own profile, ratings, transcripts, chapters and audiobooks: the exact requests, and what happens when
//! they fail. Everything here is invented.

mod common;

use common::*;
use gravify_api::spoken::TimedText;
use gravify_api::{ApiError, HttpMethod};
use gravify_model::{NewsContent, NewsKind, ReleaseKind, Uri};
use serde_json::{json, Value};

fn message(fields: &[(u64, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    fields.iter().for_each(|(field, value)| text(&mut out, *field, value));
    out
}

/// One answer of the metadata service: address, kind, status, data.
fn metadata(rows: &[(&str, u64, u64, Vec<u8>)]) -> (u16, Vec<u8>) {
    let mut out = Vec::new();
    for (uri, kind, status, data) in rows {
        let (mut header, mut group) = (Vec::new(), Vec::new());
        num(&mut header, 1, *status);
        num(&mut group, 2, *kind);
        let any = message(&[(1, b"type"), (2, data)]);
        text(&mut group, 3, message(&[(1, &header), (2, uri.as_bytes()), (3, &any)]));
        text(&mut out, 2, group);
    }
    (200, out)
}

#[tokio::test]
async fn the_menu_of_a_profile_asks_three_things() {
    let mut yes = Vec::new();
    num(&mut yes, 1, 1);
    let bob = Uri::user("bob%20b");
    let (client, asked) = script([(200, yes), (200, vec![])]);
    assert!(client.is_user_blocked("alice", &bob).await.unwrap());
    assert!(!client.is_user_blocked("alice", &bob).await.unwrap());
    for request in asked.asked() {
        assert_eq!(request.method, HttpMethod::Get);
        assert_eq!(request.url, format!("{SPCLIENT}/socialgraph/v4/alice/is-blocking/bob%20b?market=from_token"));
    }

    let states = [json!("VISIBLE_CAN_HIDE"), json!(2), json!("NOT_ELIGIBLE"), json!(0), Value::Null];
    let (client, asked) = script(states.map(|state| json_body(json!({ "state": state }))));
    for expected in [Some(false), Some(true), None, None, None] {
        assert_eq!(client.is_activity_hidden(&bob).await.unwrap(), expected);
    }
    for request in asked.asked() {
        assert_eq!(request.method, HttpMethod::Post);
        assert_eq!(request.url, format!("{SPCLIENT}/listening-activity/v1/hidden/state"));
        assert_eq!(request.body.unwrap(), br#"{"username":"bob b"}"#);
    }

    let mut refused = Vec::new();
    num(&mut refused, 13, 1);
    let (client, asked) = script([(200, vec![]), (200, refused)]);
    let page = client.profile_report_page(&Uri::user("bob")).await.unwrap().unwrap();
    assert!(page.starts_with("https://support.spotify.com/abuse/?uri=spotify%3Auser%3Abob&platform=desktop&version=1."));
    assert_eq!(client.profile_report_page(&Uri::user("bob")).await.unwrap(), None);
    assert!(asked.asked()[0].url.ends_with(
        "/user-profile-view/v3/profile/bob?playlist_limit=0&artist_limit=0&episode_limit=0&market=from_token"
    ));
}

#[tokio::test]
async fn the_audience_leaves_out_whom_the_server_restricts() {
    let two = json!({ "users": [{ "username": "a" }, { "username": "b", "restricted": true }, { "username": "c" }] });
    let answers = [json_body(two), json_body(json!({})), json_body(json!({ "users": 3 })), (403, vec![])];
    let (client, asked) = script(answers);
    assert_eq!(client.activity_audience().await.unwrap(), Some(2));
    assert_eq!(client.activity_audience().await.unwrap(), Some(0));
    assert_eq!(client.activity_audience().await.unwrap(), None);
    assert!(client.activity_audience().await.is_err());
    let request = &asked.asked()[0];
    assert_eq!(request.method, HttpMethod::Post);
    assert_eq!(request.url, format!("{SPCLIENT}/listening-activity/v1/audience"));
    assert_eq!(request.body.as_deref().unwrap(), br#"{"unused":true}"#);
}

#[tokio::test]
async fn hiding_activity_and_rating_are_sent_once() {
    let (client, asked) = script([(200, vec![]), json_body(json!({ "rating": 4 })), (403, vec![]), (500, vec![])]);
    let (bob, show) = (Uri::user("bob"), Uri::show("s"));
    client.set_activity_hidden(&bob, true).await.unwrap();
    client.rate_show(&show, 4).await.unwrap();
    assert!(client.set_activity_hidden(&bob, false).await.is_err());
    assert!(client.rate_show(&show, 5).await.is_err());
    // These never leave.
    for (uri, stars) in [(&show, 0), (&show, 6), (&bob, 3)] {
        assert!(matches!(client.rate_show(uri, stars).await, Err(ApiError::InvalidInput(_))));
    }
    let asked = asked.asked();
    let sent = |i: usize| -> Value { serde_json::from_slice(asked[i].body.as_deref().unwrap()).unwrap() };
    assert_eq!(asked[0].method, HttpMethod::Put);
    assert_eq!(asked[0].url, format!("{SPCLIENT}/listening-activity/v1/hide"));
    assert_eq!(sent(0), json!({ "username": "bob", "hide": true }));
    assert_eq!(asked[1].method, HttpMethod::Post);
    assert_eq!(asked[1].url, format!("{SPCLIENT}/ratings/v1/rating/show/s?market=from_token"));
    assert_eq!(sent(1), json!({ "rating": 4 }));
    assert_eq!(sent(2)["hide"], false);
}

#[tokio::test]
async fn artists_played_lately_come_as_people() {
    let artist = message(&[(1, b"spotify:artist:a"), (2, b"A"), (3, b"https://i.scdn.co/image/x")]);
    let (client, asked) = script([(200, message(&[(1, &artist)]))]);
    let found = client.recently_played_artists("spotify:user:bob", 50).await.unwrap();
    assert_eq!((found.len(), &found[0].uri, found[0].is_artist), (1, &Uri::artist("a"), true));
    let url = format!("{SPCLIENT}/user-profile-view/v3/profile/bob/artists?limit=50&market=from_token");
    assert_eq!(asked.asked()[0].url, url);
}

#[tokio::test]
async fn only_the_changed_privacy_is_named() {
    let (client, asked) = script([(200, vec![]), (200, vec![])]);
    client.set_profile_privacy("alice", Some(false), None).await.unwrap();
    client.set_profile_privacy("alice", None, Some(true)).await.unwrap();
    client.set_profile_privacy("alice", None, None).await.unwrap();
    let asked = asked.asked();
    assert!(asked.iter().all(|r| r.url == format!("{SPCLIENT}/profile-privacy/v2/store-settings")));
    let sent = |i: usize| read(asked[i].body.as_deref().unwrap());
    let mask = |name: &str| Field::Bytes(3, message(&[(1, name.as_bytes())]));
    assert_eq!(sent(0), [bytes(1, "alice"), mask("show_follows"), Field::Num(5, 0)]);
    assert_eq!(sent(1), [bytes(1, "alice"), mask("show_published_playlists"), Field::Num(6, 1)]);
}

#[tokio::test]
async fn a_profile_gets_a_name_and_a_picture() {
    let token = || json_body(json!({ "uploadToken": "to/k" }));
    let (client, asked) = script([(200, vec![]), token(), (200, vec![]), token(), (200, vec![]), (200, vec![])]);
    client.set_profile_name("ali ce", "Ada").await.unwrap();
    assert!(matches!(client.set_profile_name("alice", " ").await, Err(ApiError::InvalidInput(_))));
    client.set_profile_picture("alice", Some(b"\x89PNG....".to_vec())).await.unwrap();
    client.set_profile_picture("alice", Some(b"\xff\xd8....".to_vec())).await.unwrap();
    client.set_profile_picture("alice", None).await.unwrap();
    let asked = asked.asked();
    assert_eq!(asked[0].url, format!("{SPCLIENT}/identity/v3/user/username/ali%20ce"));
    let name = message(&[(2, &message(&[(1, b"Ada")]))]);
    assert_eq!(asked[0].body.as_deref().unwrap(), message(&[(1, &message(&[(1, b"name")])), (2, &name)]));
    for (i, kind) in [(1, "image/png"), (3, "image/jpeg")] {
        assert_eq!(asked[i].url, "https://image-upload.spotify.com/v4/user-profile");
        assert_eq!(header(&asked[i], "Content-Type"), [kind]);
        assert!(!asked[i].global_headers);
        assert_eq!(asked[i + 1].method, HttpMethod::Post);
        assert_eq!(asked[i + 1].url, format!("{SPCLIENT}/identity/v3/profile-image/alice/to%2Fk"));
        assert!(asked[i + 1].body.is_none());
    }
    assert_eq!(asked[5].method, HttpMethod::Delete);
    assert_eq!(asked[5].url, format!("{SPCLIENT}/identity/v3/profile-image/alice"));

    let (client, asked) = script([(500, vec![])]);
    assert!(client.set_profile_picture("alice", Some(b"x".to_vec())).await.is_err());
    assert_eq!(asked.asked().len(), 1);
}

#[tokio::test]
async fn a_transcript_is_only_read_from_its_own_address() {
    let parts = json!([
        { "startMs": 0, "title": { "title": "Speaker 1" } },
        { "startMs": "1500", "text": { "sentence": { "text": "Hello." } } },
        { "startMs": 2000, "musicTrack": { "uri": "spotify:track:t" } },
    ]);
    let answer =
        |status: Value| json_body(json!({ "section": parts, "timeSyncedStatus": status, "creatorProvided": true }));
    let (client, asked) = script([answer(json!("SENTENCE_SYNCED")), answer(json!(1)), (404, vec![])]);
    let (episode, url) = (Uri::episode("1a2b"), format!("{SPCLIENT}/transcript-read-along/v2/episode/1a2b?x=1"));
    let read = client.transcript(&episode, &url).await.unwrap();
    assert!(read.by_creator);
    let part = |start_ms, text: &str| TimedText { start_ms, text: text.into() };
    assert_eq!(read.parts, [part(Some(0), "Speaker 1"), part(Some(1500), "Hello.")]);
    // Without times the lines cannot be pressed.
    assert!(client.transcript(&episode, &url).await.unwrap().parts.iter().all(|p| p.start_ms.is_none()));
    assert!(client.transcript(&episode, &url).await.is_err());
    for wrong in [
        "https://example.invalid/transcript-read-along/v2/episode/1a2b",
        "https://spclient.wg.spotify.com/transcript-read-along/v2/episode/other",
        "https://spclient.wg.spotify.com/transcript-read-along/v2.example.invalid/1a2b",
    ] {
        assert!(matches!(client.transcript(&episode, wrong).await, Err(ApiError::InvalidInput(_))), "{wrong}");
    }
    let expected =
        format!("{SPCLIENT}/transcript-read-along/v2/episode/1a2b?format=json&maxSentenceLength=500&excludeCC=true");
    assert!(asked.asked().iter().all(|r| r.url == expected));
}

#[tokio::test]
async fn chapters_are_the_named_segments_without_songs() {
    let segment = |kind, start, title: &str| {
        let mut out = Vec::new();
        num(&mut out, 2, kind);
        if start > 0 {
            num(&mut out, 4, start);
        }
        text(&mut out, 6, title);
        out
    };
    let segments = [segment(1, 9000, "Two"), segment(3, 0, "One"), segment(2, 4000, "Song"), segment(1, 9500, "")];
    let data = message(&segments.each_ref().map(|s| (2, s.as_slice())));
    let (client, asked) = script([
        metadata(&[("spotify:episode:e", 38, 200, data)]),
        metadata(&[("spotify:episode:e", 38, 404, vec![])]),
    ]);
    let found = client.episode_chapters(&Uri::episode("e")).await.unwrap();
    let found: Vec<_> = found.iter().map(|c| (c.start_ms, &*c.text)).collect();
    assert_eq!(found, [(Some(0), "One"), (Some(9000), "Two")]);
    assert!(client.episode_chapters(&Uri::episode("e")).await.unwrap().is_empty());
    let asked = asked.asked();
    assert_eq!(asked[0].url, format!("{SPCLIENT}/extended-metadata/v0/extended-metadata"));
    let mut query = Vec::new();
    num(&mut query, 1, 38);
    let wanted = message(&[(2, &message(&[(1, b"spotify:episode:e"), (2, &query)]))]);
    assert_eq!(asked[0].body.as_deref().unwrap(), wanted);
}

#[tokio::test]
async fn a_book_says_who_wrote_it_and_whether_it_may_be_played() {
    let (mut about, mut published) = (Vec::new(), Vec::new());
    num(&mut published, 1, 86_400);
    num(&mut about, 4, 7000);
    text(&mut about, 5, published);
    let access = message(&[(13, b""), (15, &message(&[(1, b"Included")]))]);
    let people = [message(&[(1, b"Ida"), (2, b"spotify:author:i")]), message(&[(1, b"Tom")])];
    let identity = message(&[(5, &people[0]), (5, &people[1])]);
    let book = "spotify:show:b";
    let (client, _) = script([
        metadata(&[(book, 52, 200, about), (book, 31, 200, access), (book, 178, 200, identity)]),
        metadata(&[]),
        (500, vec![]),
    ]);
    let facts = client.book_facts(&Uri::show("b")).await.unwrap();
    assert_eq!((facts.duration_ms, facts.capped), (7000, true));
    assert_eq!(facts.published.as_deref(), Some("1970-01-02T00:00:00Z"));
    assert_eq!(facts.signifier.as_deref(), Some("Included"));
    assert_eq!(facts.authors, [("Ida".into(), Uri::from_api("spotify:author:i")), ("Tom".into(), None)]);
    assert_eq!(client.book_facts(&Uri::show("b")).await.unwrap(), Default::default());
    assert!(client.book_facts(&Uri::show("b")).await.is_err());
}

#[tokio::test]
async fn songs_are_described_five_hundred_at_a_time() {
    let words = message(&[(1, &message(&[(1, b"chill")])), (1, &message(&[(1, b"indie")]))]);
    let mut length = Vec::new();
    num(&mut length, 1, 200);
    num(&mut length, 2, 500_000_000);
    let length = message(&[(1, &length)]);
    let answer = metadata(&[("spotify:track:0", 6, 200, words), ("spotify:track:0", 182, 200, length)]);
    let (client, asked) = script([answer, metadata(&[])]);
    let songs: Vec<_> = (0..600).map(|i| Uri::track(&i.to_string())).collect();
    let found = client.track_facts(&songs).await.unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[&songs[0]].words, ["chill".into(), "indie".into()]);
    assert_eq!(found[&songs[0]].duration_ms, 200_500);
    let rows: Vec<_> = asked.asked().iter().map(|r| read(r.body.as_deref().unwrap()).len()).collect();
    assert_eq!(rows, [500, 100]);
}

#[tokio::test]
async fn genres_are_read_in_the_one_form_that_is_known() {
    let chip = |title: &str, query: &str| json!({ "title": title, "query": query });
    let chips = [chip("Hip-hop", "tags contains hip-hop"), chip("Drum and Bass", "tags contains drum and bass")];
    let odd = [chip("Old", "year < 1980"), chip("", "tags contains x"), chip("None", "tags contains ")];
    let all: Vec<Value> = chips.into_iter().chain(odd).collect();
    let (client, asked) = script([json_body(json!({ "contentFilters": all }))]);
    let found = client.liked_genres().await.unwrap();
    let found: Vec<_> = found.iter().map(|g| (&*g.title, &*g.word)).collect();
    assert_eq!(found, [("Hip-hop", "hip-hop"), ("Drum and Bass", "drum and bass")]);
    assert_eq!(asked.asked()[0].url, format!("{SPCLIENT}/content-filter/v1/liked-songs?subjective=true"));
}

#[tokio::test]
async fn saved_songs_are_read_page_by_page() {
    let item = |uri: &str, removed: bool| {
        let mut out = message(&[(1, uri.as_bytes())]);
        num(&mut out, 2, 1);
        if removed {
            num(&mut out, 3, 1);
        }
        out
    };
    let rows = [item("spotify:track:a", false), item("spotify:album:x", false), item("spotify:track:gone", true)];
    let first = message(&[(1, &rows[0]), (1, &rows[1]), (1, &rows[2]), (2, b"more")]);
    let last = message(&[(1, &item("spotify:track:b", false)), (3, b"sync")]);
    let (client, asked) = script([(200, first), (200, last), (500, vec![])]);
    assert_eq!(client.saved_tracks("al%20ice").await.unwrap(), [Uri::track("a"), Uri::track("b")]);
    assert!(client.saved_tracks("alice").await.is_err());
    let asked = asked.asked();
    let set = || vec![bytes(1, "al ice"), bytes(2, "collection")];
    assert_eq!(asked[0].url, format!("{SPCLIENT}/collection/v2/paging"));
    assert_eq!(header(&asked[0], "Content-Type"), ["application/vnd.collection-v2.spotify.proto"]);
    let sent = |i: usize| read(asked[i].body.as_deref().unwrap());
    assert_eq!(sent(0), [set(), vec![Field::Num(4, 300)]].concat());
    assert_eq!(sent(1), [set(), vec![bytes(3, "more"), Field::Num(4, 300)]].concat());
}

#[tokio::test]
async fn hidden_things_are_read_with_their_context() {
    let song = message(&[(1, b"spotify:track:a"), (4, b"spotify:playlist:p")]);
    let lost = message(&[(1, b"spotify:track:b")]);
    let artist = message(&[(1, b"spotify:artist:x")]);
    let list = message(&[(1, b"spotify:playlist:q")]);
    let answers = [message(&[(1, &song), (1, &lost)]), message(&[(1, &artist)]), message(&[(1, &list)])];
    let (client, asked) = script(answers.map(|a| (200, a)));
    let hidden = client.hidden_in_contexts("alice").await.unwrap();
    assert_eq!(hidden, [(Uri::playlist("p"), Uri::track("a"))]);
    assert_eq!(client.hidden_artists("alice").await.unwrap(), [Uri::artist("x")]);
    assert_eq!(client.excluded_from_taste("alice").await.unwrap(), [Uri::playlist("q")]);
    let sets: Vec<_> = asked.asked().iter().map(|r| read(r.body.as_deref().unwrap()).remove(1)).collect();
    assert_eq!(sets, [bytes(2, "playcontextbans"), bytes(2, "artistban"), bytes(2, "ignoreinrecs")]);
}

#[tokio::test]
async fn news_say_what_is_new_and_are_marked_as_seen() {
    let album = json!({ "__typename": "Album", "uri": "spotify:album:a", "name": "A", "albumType": "SINGLE",
        "date": { "isoString": "2026-12-01T00:00:00Z" } });
    let episode = json!({ "__typename": "Episode", "uri": "spotify:episode:e", "name": "E" });
    let row = |id: &str, state: &str, at: Option<&str>, data: &Value| {
        json!({ "id": id, "content": { "data": data },
            "state": { "state": state, "timestamp": at.map(|at| json!({ "isoString": at })) } })
    };
    let rows = [
        row("1", "NEW", None, &album),
        row("2", "SEEN", Some("1970-01-01T01:00:00.500Z"), &episode),
        row("3", "SEEN", None, &json!({ "__typename": "NotFound" })),
    ];
    let answer = |items: Value| json_body(json!({ "data": { "whatsNewFeedItems": items } }));
    let dot = |on: bool| json_body(json!({ "data": { "whatsNewFeedHasNewItems": on } }));
    let seen = json_body(json!({ "data": { "anything": {} } }));
    let (client, asked) = script([answer(json!({ "items": rows })), answer(Value::Null), dot(true), dot(false), seen]);
    let news = client.whats_new(NewsKind::Music).await.unwrap();
    assert_eq!(news.len(), 2);
    let NewsContent::Release(release) = &news[0].content else { panic!() };
    assert_eq!((release.release_kind, release.release_date.year), (ReleaseKind::Single, Some(2026)));
    assert!(matches!(&news[1].content, NewsContent::Episode(e) if &*e.name == "E"));
    assert_eq!((news[0].unseen, news[1].unseen, news[1].seen_at_ms), (true, false, Some(3_600_500)));
    // An hour after it was seen it moves to the earlier ones.
    assert!(news[0].is_new(u64::MAX) && news[1].is_new(7_200_500) && !news[1].is_new(7_200_501));
    assert!(client.whats_new(NewsKind::All).await.is_err());
    assert!(client.has_news().await.unwrap());
    assert!(!client.has_news().await.unwrap());
    client.mark_news_seen(&["1".into()]).await.unwrap();
    client.mark_news_seen(&[]).await.unwrap();
    let asked = asked.asked();
    let vars = |i: usize| asked[i].variables.clone().unwrap();
    assert_eq!(asked[0].operation.as_deref(), Some("queryWhatsNewFeed"));
    assert_eq!(
        vars(0),
        json!({ "offset": 0, "limit": 50, "onlyUnPlayedItems": false, "includedContentTypes": ["ALBUM"],
            "includeEpisodeContentRatingsV2": false })
    );
    assert_eq!(vars(1)["includedContentTypes"], json!([]));
    assert_eq!(asked[2].operation.as_deref(), Some("whatsNewFeedNewItems"));
    assert_eq!(asked[4].operation.as_deref(), Some("SetItemsStateInWhatsNewFeed"));
    assert_eq!(vars(4), json!({ "items": { "items": [{ "id": "1", "state": "SEEN" }] } }));
}

#[tokio::test]
async fn saved_songs_of_a_pc_are_read_without_the_other_songs() {
    let item = |uri: &str, added: u64| {
        let mut out = message(&[(1, uri.as_bytes())]);
        num(&mut out, 2, added);
        out
    };
    let page = |rows: &[(&str, u64)], next: &[u8]| {
        let mut out: Vec<u8> = rows.iter().flat_map(|(uri, added)| message(&[(1, &item(uri, *added))])).collect();
        out.extend(message(&[(2, next)]));
        (200, out)
    };
    let (old, new) = ("spotify:local:A::One:61", "spotify:local:B::Two:62");
    let pages = || {
        let first = page(&[("spotify:album:x", 9), (old, 3)], b"more");
        [first, page(&[(new, 7), ("spotify:track:a", 8)], b"more2"), page(&[("spotify:track:b", 1)], b"")]
    };
    // Songs of Spotify come last, so nobody asks for the third page.
    let (client, asked) = script(pages().into_iter().take(2));
    let found: Vec<_> = client.saved_local("alice").await.unwrap().into_iter().map(|s| (s.uri, s.added)).collect();
    let local = |uri: &str| Uri::parse(uri).unwrap();
    assert_eq!(found, [(local(new), 7), (local(old), 3)]);
    assert_eq!(asked.asked().len(), 2);
    let (client, asked) = script(pages());
    let all = client.saved_collection("alice").await.unwrap();
    assert_eq!((all.tracks, all.albums), (vec![Uri::track("a"), Uri::track("b")], vec![Uri::album("x")]));
    assert_eq!((all.local.len(), asked.asked().len()), (2, 3));
}
