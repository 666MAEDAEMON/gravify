//! Recents, "Your Updates" and authors: the exact requests and what the answers become. Everything here is invented.

mod common;

use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use common::*;
use gravify_api::recents::{RecentContent, RecentReason};
use gravify_api::{ApiError, HttpMethod, SpotifyClient, Transport, TransportRequest, TransportResponse};
use gravify_model::{RgbColor, Uri, UriKind};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};

/// One message made of texts and messages.
fn message(fields: &[(u64, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    fields.iter().for_each(|(field, value)| text(&mut out, *field, value));
    out
}

fn number(field: u64, value: u64) -> Vec<u8> {
    let mut out = Vec::new();
    num(&mut out, field, value);
    out
}

/// What the server knows: kind, thing, value. `None` is a 404.
fn known(rows: &[(u64, &str, Option<Vec<u8>>)]) -> (u16, Vec<u8>) {
    let mut out = Vec::new();
    for (kind, uri, value) in rows {
        let row = match value {
            Some(value) => message(&[(2, uri.as_bytes()), (3, &message(&[(2, value)]))]),
            None => message(&[(1, &number(1, 404)), (2, uri.as_bytes())]),
        };
        text(&mut out, 2, [number(2, *kind), message(&[(3, &row)])].concat());
    }
    (200, out)
}

/// The things a request asks about and the kinds it wants of the first one.
fn wanted(body: &[u8]) -> (Vec<String>, Vec<u64>) {
    let (mut uris, mut kinds) = (Vec::new(), Vec::new());
    for entity in read(body) {
        let Field::Bytes(2, entity) = entity else { panic!("unexpected {entity:?}") };
        for field in read(&entity) {
            match field {
                Field::Bytes(1, uri) => uris.push(String::from_utf8(uri).unwrap()),
                Field::Bytes(2, query) if uris.len() == 1 => match read(&query)[..] {
                    [Field::Num(1, kind)] => kinds.push(kind),
                    ref other => panic!("unexpected {other:?}"),
                },
                _ => {}
            }
        }
    }
    (uris, kinds)
}

#[tokio::test]
async fn recents_say_what_happened_to_what() {
    let item = |uri: &str, at: Value, words: &[(&str, &str)]| {
        let words: Vec<_> = words.iter().map(|(key, value)| json!({ "key": key, "value": value })).collect();
        json!({ "uri": uri, "attributes": { "timestamp": at, "formatAttributes": words } })
    };
    let count = BASE64.encode(number(1, 12));
    let list = json!({ "revision": "r", "contents": { "items": [
        item("spotify:album:a", json!("1700000000000"), &[("recent_type_played", ""), ("content_type_music", ""),
            ("children_group_id", "7"), ("group_metadata", &count), ("group_id_0", "")]),
        item("spotify:track:t", json!(1_700_000_000_000u64), &[("recent_type_played", ""), ("content_type_music", ""),
            ("group_id_7", "")]),
        item("", json!("1690000000000"), &[("recent_type_played", ""), ("recent_type_saved", ""),
            ("content_type_podcasts", ""), ("content_type_audiobooks", ""), ("group_metadata", "not base64")]),
        // Without a time there is no day to put it under.
        item("spotify:track:u", json!(0), &[]),
    ] } });
    let empty = json_body(json!({ "revision": "r", "contents": {} }));
    let (client, asked) = script([json_body(list), empty, json_body(json!({}))]);
    let all = client.recents().await.unwrap();
    assert_eq!(all.len(), 3);
    assert_eq!((all[0].thing(), all[0].at_ms, all[0].count), (Some(Uri::album("a")), 1_700_000_000_000, 12));
    assert_eq!((all[0].opens.as_deref(), all[0].inside.as_deref()), (Some("7"), None));
    assert_eq!((all[0].reason, &all[0].content[..]), (Some(RecentReason::Played), &[RecentContent::Music][..]));
    assert_eq!((all[1].opens.as_deref(), all[1].inside.as_deref()), (None, Some("7")));
    assert_eq!((all[2].thing(), all[2].reason, all[2].count), (None, Some(RecentReason::Saved), 0));
    assert_eq!(all[2].content, [RecentContent::Podcasts, RecentContent::Audiobooks]);
    assert!(client.recents().await.unwrap().is_empty());
    assert!(matches!(client.recents().await, Err(ApiError::Decode(_))));
    let asked = asked.asked();
    assert_eq!(asked[0].method, HttpMethod::Get);
    assert_eq!(asked[0].url, format!("{SPCLIENT}/playlist/v2/list/recents/page?format=json"));
}

#[tokio::test]
async fn updates_come_in_pages_and_can_be_read() {
    let page = json!({ "notifications": [
        { "title": " News ", "action": { "uri": "spotify:playlist:p" }, "createdTimestamp": "1970-01-01T00:00:02.500Z",
            "isNew": true, "userAndEntityImage": { "userImage": { "imageUrl": "https://i/u" },
                "entityImage": { "imageUrl": "https://i/c" } } },
        { "title": "Two", "createdTimestamp": 7, "multiUserImage": { "userImages": [{ "imageUrl": "https://i/1" }, {}] } },
        { "title": "Three", "entityImage": { "imageUrl": "https://i/e" } },
        { "action": {} },
    ], "forwardCursor": "a+b/c", "latestCursor": "l" });
    let unread = json_body(json!({ "userHasUnreadNotification": true }));
    let (client, asked) = script([
        json_body(page),
        json_body(json!({})),
        unread,
        json_body(json!({})),
        (200, b"{}".into()),
        (403, vec![]),
    ]);
    let first = client.notifications(None).await.unwrap();
    assert_eq!((first.next.as_deref(), first.latest.as_deref()), (Some("a+b/c"), Some("l")));
    let [a, b, c] = &first.items[..] else { panic!("{:?}", first.items) };
    assert_eq!(
        (&*a.title, a.target.as_deref(), a.created_ms, a.unread),
        ("News", Some("spotify:playlist:p"), Some(2500), true)
    );
    assert_eq!((a.cover.as_deref(), &a.people[..]), (Some("https://i/c"), &["https://i/u".into()][..]));
    assert_eq!((b.created_ms, b.unread, &b.people[..]), (Some(7), false, &["https://i/1".into(), "".into()][..]));
    assert_eq!((c.cover.as_deref(), c.people.len(), c.target.is_none()), (Some("https://i/e"), 0, true));
    assert!(client.notifications(first.next.as_deref()).await.unwrap().items.is_empty());
    assert!(client.has_unread_notifications().await.unwrap());
    assert!(!client.has_unread_notifications().await.unwrap());
    client.read_notifications("l").await.unwrap();
    assert!(matches!(client.read_notifications("l").await, Err(ApiError::Forbidden { .. })));

    let asked = asked.asked();
    let paths: Vec<_> = asked.iter().map(|r| r.url.strip_prefix(&format!("{SPCLIENT}/gander/v2/")).unwrap()).collect();
    assert_eq!(
        paths[..5],
        [
            "GetNotifications?locale=&limit=20",
            "GetNotifications?locale=&limit=20&cursor=a%2Bb%2Fc",
            "GetUserHasUnreadNotification?postFix=a",
            "GetUserHasUnreadNotification?postFix=a",
            "ResetLatestCursor",
        ]
    );
    assert_eq!((asked[0].method, asked[4].method), (HttpMethod::Get, HttpMethod::Post));
    assert_eq!(serde_json::from_slice::<Value>(asked[4].body.as_ref().unwrap()).unwrap(), json!({ "cursor": "l" }));
    // A refusal is not tried again.
    assert_eq!(asked.len(), 6);
}

fn looks(url: &str) -> Vec<u8> {
    let picture = [message(&[(1, &message(&[(1, url.as_bytes())]))]), number(2, 2)].concat();
    let color = [number(1, 10), number(2, 20), number(3, 30)].concat();
    let colors = message(&[(3, &message(&[(1, &color)]))]);
    message(&[(1, &message(&[(1, &picture), (2, &colors)]))])
}

#[tokio::test]
async fn things_have_names_pictures_and_people() {
    let song = "spotify:track:t";
    let who = message(&[
        (2, b"Song"),
        (4, &message(&[(1, b"Album"), (2, b"spotify:album:a")])),
        (5, &message(&[(1, b"One"), (2, b"spotify:artist:1")])),
        (5, &message(&[(1, b"Two")])),
    ]);
    let gone = "spotify:playlist:gone";
    let answer = known(&[
        (178, song, Some(who)),
        (179, song, Some(looks("https://i/s"))),
        (220, song, Some(number(1, 1))),
        (178, gone, None),
    ]);
    let (client, asked) = script([answer]);
    let uris = [song, gone, song].map(|u| Uri::parse(u).unwrap());
    let all = client.identities(&uris).await.unwrap();
    assert_eq!(all.len(), 1);
    let song = &all[&uris[0]];
    assert_eq!((&*song.name, song.kind, song.color), ("Song", Some(UriKind::Track), Some(RgbColor::new(10, 20, 30))));
    assert_eq!(song.parent, Some(("Album".into(), Some(Uri::album("a")))));
    assert_eq!(song.people, [("One".into(), Some(Uri::artist("1"))), ("Two".into(), None)]);
    assert_eq!((&*song.images.sources[0].url, song.images.sources[0].width), ("https://i/s", Some(300)));
    let asked = asked.asked();
    assert_eq!(asked[0].url, format!("{SPCLIENT}/extended-metadata/v0/extended-metadata"));
    // What is there twice is asked for once.
    let (things, kinds) = wanted(asked[0].body.as_ref().unwrap());
    assert_eq!((things, kinds), (vec!["spotify:track:t".into(), gone.into()], vec![178, 179, 220]));
}

#[tokio::test]
async fn many_things_are_asked_about_in_groups() {
    let (client, asked) = script([known(&[]), known(&[])]);
    let uris: Vec<_> = (0..101).map(|i| Uri::track(&i.to_string())).collect();
    assert!(client.identities(&uris).await.unwrap().is_empty());
    let sizes: Vec<_> = asked.asked().iter().map(|r| wanted(r.body.as_ref().unwrap()).0.len()).collect();
    assert_eq!(sizes, [100, 1]);
}

#[tokio::test]
async fn an_author_has_books() {
    let (me, a, b) = ("spotify:author:w", "spotify:show:a", "spotify:show:b");
    let book = |uri: &str| message(&[(1, uri.as_bytes())]);
    let genre = |name: &str, page: &str| message(&[(1, b"id"), (2, name.as_bytes()), (5, page.as_bytes())]);
    // The average is a double, how many there are and whether to show it follow.
    let rated = |average: f64, shown: bool| {
        [&[1 << 3 | 1][..], &average.to_le_bytes(), &number(2, 40), &number(3, shown.into())].concat()
    };
    let who = known(&[
        (178, me, Some(message(&[(2, b"Writer"), (3, b"short")]))),
        (184, me, Some(message(&[(1, b"A long life")]))),
        (
            179,
            me,
            Some(
                [
                    looks("https://i/small"),
                    message(&[(2, &message(&[(1, &message(&[(1, &message(&[(1, b"https://i/wide")]))]))]))]),
                ]
                .concat(),
            ),
        ),
        (189, me, Some(message(&[(1, &book(a)), (1, &book(b)), (1, &book("spotify:show:c"))]))),
    ]);
    let books = known(&[
        (178, a, Some(message(&[(2, b"A"), (5, &message(&[(1, b"Writer"), (2, me.as_bytes())]))]))),
        (52, a, Some([number(4, 60_000), message(&[(5, &number(1, 1_730_764_800)), (6, b"A, the book")])].concat())),
        (11, a, Some(number(68, 1))),
        (37, a, Some(message(&[(1, &rated(4.56, true))]))),
        (83, a, Some(message(&[(1, &genre("Crime", "spotify:genre:crime")), (1, &genre("Noir", ""))]))),
        (37, b, Some(message(&[(1, &rated(4.9, false))]))),
        (54, a, Some(message(&[(2, b"<p>Text</p>")]))),
        (78, a, Some(number(1, 0))),
        (178, b, Some(message(&[(2, b"B")]))),
    ]);
    let (client, asked) = script([who, books, known(&[(178, me, None)])]);
    let uri = Uri::parse(me).unwrap();
    let page = client.author(&uri, 2).await.unwrap();
    assert_eq!((&*page.identity.name, &*page.identity.description), ("Writer", "A long life"));
    assert_eq!(&*page.identity.images.sources[0].url, "https://i/wide");
    let [first, second] = &page.books[..] else { panic!("{:?}", page.books) };
    assert_eq!(
        (&*first.identity.name, first.duration_ms, &*first.description, first.playable),
        ("A, the book", 60_000, "<p>Text</p>", false)
    );
    assert_eq!((&*second.identity.name, second.playable), ("B", true));
    assert_eq!((first.explicit, first.rating), (true, Some(4.56)));
    assert_eq!(first.published.as_deref(), Some("2024-11-05T00:00:00Z"));
    let (topic, page) = first.topic.as_ref().unwrap();
    assert_eq!((&**topic, page.as_ref().unwrap().as_str()), ("Crime", "spotify:genre:crime"));
    assert_eq!((second.explicit, second.rating), (false, None), "too few ratings for an average");
    assert_eq!((&second.topic, &second.published), (&None, &None));
    assert!(client.author(&uri, 2).await.is_err());
    assert!(matches!(client.author(&Uri::artist("x"), 2).await, Err(ApiError::InvalidInput(_))));
    let asked = asked.asked();
    let of = |i: usize| wanted(asked[i].body.as_ref().unwrap());
    assert_eq!(of(0), (vec![me.into()], vec![178, 184, 179, 189]));
    assert_eq!(of(1), (vec![a.into(), b.into()], vec![178, 179, 52, 54, 31, 78, 11, 37, 83]));
}

#[tokio::test]
async fn a_book_is_announced_before_it_is_out() {
    let book = "spotify:show:b";
    let cover = [message(&[(1, b"https://i/big")]), number(3, 640), number(4, 640)].concat();
    let entity = [
        message(&[(1, book.as_bytes()), (3, b"Later"), (4, &message(&[(1, b"spotify:author:i"), (2, b"Ida")]))]),
        message(&[(5, &cover)]),
        number(6, 1),
    ]
    .concat();
    let announced = message(&[(1, book.as_bytes()), (2, &number(1, 1_823_472_000)), (3, &entity)]);
    let genre = |name: &str, page: &str| message(&[(1, b"id"), (2, name.as_bytes()), (5, page.as_bytes())]);
    let (client, asked) = script([
        known(&[
            (138, book, Some(announced.clone())),
            (52, book, Some(number(4, 60_000))),
            (54, book, Some(message(&[(2, b"<p>Text</p>")]))),
            (83, book, Some(message(&[(1, &genre("Crime", "spotify:genre:crime")), (1, &genre("Noir", ""))]))),
        ]),
        // A podcast has no facts of a book, and a book that is out is not announced.
        known(&[(138, book, Some(announced))]),
        known(&[(52, book, Some(number(4, 60_000)))]),
    ]);
    let uri = Uri::audiobook("b");
    let found = client.coming_book(&uri).await.unwrap().unwrap();
    assert_eq!((&found.uri, &*found.name, &*found.description), (&uri, "Later", "Text"));
    assert_eq!((found.authors, &*found.images.sources[0].url), (vec!["Ida".into()], "https://i/big"));
    let coming = found.coming.unwrap();
    assert_eq!((&*coming.release, coming.release_unix), ("2027-10-14T00:00:00Z", 1_823_472_000));
    assert_eq!((coming.duration_ms, coming.explicit), (60_000, true));
    assert_eq!(coming.author_uris, [Uri::parse("spotify:author:i").unwrap()]);
    assert_eq!(coming.topics.iter().map(|t| &*t.title).collect::<Vec<_>>(), ["Crime"], "no chip without a page");
    assert_eq!(client.coming_book(&uri).await.unwrap(), None);
    assert_eq!(client.coming_book(&uri).await.unwrap(), None);
    assert_eq!(wanted(asked.asked()[0].body.as_ref().unwrap()), (vec![book.into()], vec![138, 178, 179, 52, 54, 83]));
}

/// Answers after a moment and remembers how many wait at the same time.
#[derive(Default)]
struct Slow {
    waiting: AtomicUsize,
    most: AtomicUsize,
    asked: Mutex<Vec<String>>,
}

#[async_trait::async_trait]
impl Transport for Slow {
    async fn send(&self, request: TransportRequest) -> Result<TransportResponse, ApiError> {
        let (uris, _) = wanted(&request.body.unwrap());
        self.most.fetch_max(self.waiting.fetch_add(1, SeqCst) + 1, SeqCst);
        // The first batches answer last.
        let wait = if uris[0].ends_with(":0") { 60 } else { 20 };
        tokio::time::sleep(std::time::Duration::from_millis(wait)).await;
        self.waiting.fetch_sub(1, SeqCst);
        let rows: Vec<_> = uris.iter().map(|uri| (178, uri.as_str(), Some(message(&[(2, uri.as_bytes())])))).collect();
        let body = known(&rows).1;
        self.asked.lock().unwrap().extend(uris);
        Ok(TransportResponse { status: 200, content_type: None, headers: Vec::new(), body })
    }
}

/// The second of many batches is refused.
#[derive(Default)]
struct Refuses(Mutex<Vec<String>>);

#[async_trait::async_trait]
impl Transport for Refuses {
    async fn send(&self, request: TransportRequest) -> Result<TransportResponse, ApiError> {
        let first = wanted(&request.body.unwrap()).0.swap_remove(0);
        self.0.lock().unwrap().push(first.clone());
        // All of them are there at the same moment, in the order in which they began.
        tokio::task::yield_now().await;
        match first.ends_with(":100") {
            true => Err(ApiError::Forbidden { message: "no".into() }),
            false => Ok(TransportResponse { status: 200, content_type: None, headers: Vec::new(), body: Vec::new() }),
        }
    }
}

#[tokio::test]
async fn no_batch_begins_after_one_was_refused() {
    let refuses = Arc::new(Refuses::default());
    let uris: Vec<Uri> = (0..950).map(|i| Uri::track(&i.to_string())).collect();
    let answer = SpotifyClient::new(refuses.clone()).identities(&uris).await;
    assert!(matches!(answer, Err(ApiError::Forbidden { .. })));
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    assert_eq!(refuses.0.lock().unwrap().len(), 4);
}

#[tokio::test]
async fn many_names_are_asked_for_side_by_side_but_not_all_at_once() {
    let slow = Arc::new(Slow::default());
    let client = SpotifyClient::new(slow.clone());
    let uris: Vec<Uri> = (0..950).map(|i| Uri::track(&i.to_string())).collect();
    let known = client.identities(&uris).await.unwrap();
    assert_eq!(slow.most.load(SeqCst), 4);
    assert_eq!((known.len(), slow.asked.lock().unwrap().len()), (950, 950));
    assert!(known.iter().all(|(uri, identity)| *identity.name == *uri.as_str()));
}
