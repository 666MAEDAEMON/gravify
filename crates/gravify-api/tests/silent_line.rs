//! A connection to the server is up but says nothing any more. The limit of a request is an hour here, so whatever waits
//! for it hangs until the limit of the test. Everything else is order and number.

#[path = "common/wire.rs"]
mod wire;

use gravify_api::transport::{AuthMode, LiveConfig, LiveTransport, Transport, TransportRequest};
use gravify_api::session::{InMemoryKeyStore, SessionConfig, SessionManager, StoredSession};
use gravify_api::{ApiError, SecretString};
use serde_json::json;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use wire::{after, client_token, Reply, Wire};

const HOUR: Duration = Duration::from_secs(3600);

fn live(wire: &Wire, two: bool, token: bool) -> LiveTransport {
    with(wire, two, token, Duration::from_millis(400))
}

fn with(wire: &Wire, two: bool, token: bool, silence: Duration) -> LiveTransport {
    let config = LiveConfig {
        client_token_url: token.then(|| format!("{}/client-token", wire.url)),
        request_timeout: HOUR,
        silence,
        http2_without_tls: two,
        ..LiveConfig::default()
    };
    LiveTransport::new(config, None).unwrap()
}

fn read(wire: &Wire, path: &str) -> TransportRequest {
    TransportRequest::get(format!("{}/{path}", wire.url)).with_auth(AuthMode::None)
}

fn write(wire: &Wire, path: &str) -> TransportRequest {
    TransportRequest::post_json(format!("{}/{path}", wire.url), &json!({})).unwrap().with_auth(AuthMode::None)
}

async fn soon<T>(what: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(60), what).await.expect("it hangs")
}

#[tokio::test]
async fn reads_leave_a_silent_connection() {
    for two in [true, false] {
        let wire = Wire::start().await;
        let live = with(&wire, two, false, Duration::from_secs(1));
        soon(live.send(read(&wire, "warm"))).await.unwrap();
        wire.fall_silent();
        let all = (0..6).map(|n| live.send(read(&wire, &format!("page/{n}"))));
        for end in soon(futures_util::future::join_all(all)).await {
            assert_eq!(end.unwrap().status, 200);
        }
        // Who comes later does not meet the old connection again.
        soon(live.send(read(&wire, "later"))).await.unwrap();
        // Those on the old connection go out twice: all of them, or one over HTTP/1.1, where the others got their own.
        assert_eq!(wire.count("page/"), if two { 12 } else { 7 });
        assert!(!two || wire.seen.lock().unwrap().iter().any(|(_, on, name)| *on > 0 && name.contains("later")));
    }
}

#[tokio::test]
async fn a_write_arrives_once_whatever_happens_to_its_answer() {
    let wire = Wire::start().await;
    let live = live(&wire, true, false);
    soon(live.send(read(&wire, "warm"))).await.unwrap();
    wire.fall_silent();
    let (writer, request) = (live.clone(), write(&wire, "change"));
    let change = tokio::spawn(async move { writer.send(request).await.map(|r| r.status) });
    soon(wire.until_seen("change", 1)).await;
    // The reads find the way out. The write has gone and nobody knows what became of it.
    for n in 0..4 {
        soon(live.send(read(&wire, &format!("page/{n}")))).await.unwrap();
    }
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert!(!change.is_finished());
    assert_eq!(wire.count("change"), 1);
    change.abort();
}

#[tokio::test]
async fn a_swallowed_client_token_holds_nobody_up_for_long() {
    let wire = Wire::start().await;
    wire.answer(|what, _| if what.contains("client-token") { client_token() } else { Reply::default() });
    let live = live(&wire, true, true);
    wire.all_silent(true);
    let all = tokio::spawn({
        let requests: Vec<_> = (0..8).map(|n| read(&wire, &format!("page/{n}"))).collect();
        async move { futures_util::future::join_all(requests.into_iter().map(|r| live.send(r))).await }
    });
    soon(wire.until_seen("client-token", 1)).await;
    wire.all_silent(false);
    for end in soon(all).await.unwrap() {
        assert_eq!(end.unwrap().status, 200);
    }
    assert!(wire.count("client-token") <= 3, "{}", wire.count("client-token"));
}

/// Eight pages wait for one token. When the server takes long to refuse it, they hear so together.
#[tokio::test]
async fn a_client_token_that_is_refused_late_is_asked_for_once() {
    let wire = Wire::start().await;
    wire.answer(|_, _| Reply { status: 503, ..after(Duration::from_secs(1), 0) });
    let live = live(&wire, true, true);
    let all = (0..8).map(|n| live.send(read(&wire, &format!("page/{n}"))));
    for end in soon(futures_util::future::join_all(all)).await {
        assert!(matches!(end, Err(ApiError::HttpStatus { status: 503, .. })));
    }
    // The second time because nothing was heard for so long.
    assert_eq!((wire.count("client-token"), wire.count("page/")), (2, 0));
}

/// A short failure is that of one page only.
#[tokio::test]
async fn one_short_failure_of_the_client_token_fails_one_page() {
    let wire = Wire::start().await;
    wire.answer(|what, nth| match what.contains("client-token") {
        true if nth == 0 => Reply { status: 503, ..after(Duration::from_millis(100), 0) },
        true => client_token(),
        false => Reply::default(),
    });
    let live = with(&wire, true, true, Duration::from_secs(5));
    let all = (0..8).map(|n| live.send(read(&wire, &format!("page/{n}"))));
    let ends = soon(futures_util::future::join_all(all)).await;
    assert_eq!(ends.iter().filter(|end| end.is_err()).count(), 1, "{ends:?}");
    assert_eq!((wire.count("client-token"), wire.count("page/")), (2, 7));
}

/// The server thinks for longer than the connection may be silent, and turns the second try away at once.
#[tokio::test]
async fn a_good_answer_wins_over_a_second_try_that_is_turned_away() {
    for status in [429, 503] {
        let wire = Wire::start().await;
        let away = Reply { status, retry_after: Some(30), ..Reply::default() };
        wire.answer(move |_, nth| if nth == 0 { after(Duration::from_secs(1), 10) } else { away.clone() });
        let live = live(&wire, true, false);
        assert_eq!(soon(live.send(read(&wire, "page"))).await.unwrap().body.len(), 10);
        assert_eq!(wire.count("page"), 2);
    }
}

/// A write gave its place away because nothing was heard. Then it is told to come back later, and needs a place again.
#[tokio::test]
async fn a_request_that_goes_out_again_takes_a_place_again() {
    let wire = Wire::start().await;
    wire.answer(|what, nth| match what.contains("page") {
        true => after(Duration::from_secs(3), 10),
        false if nth == 0 => Reply { status: 429, ..after(Duration::from_secs(2), 0) },
        false => Reply::default(),
    });
    let config = LiveConfig { client_token_url: None, max_concurrent_requests: 1, ..LiveConfig::default() };
    let config = LiveConfig { silence: Duration::from_secs(1), http2_without_tls: true, ..config };
    let live = LiveTransport::new(config, None).unwrap();
    let page = async {
        soon(wire.until_seen("change", 1)).await;
        live.send(read(&wire, "page")).await.unwrap();
        wire.count("change")
    };
    let (change, changes) = tokio::join!(soon(live.send(write(&wire, "change"))), soon(page));
    assert_eq!((change.unwrap().status, changes, wire.count("change")), (200, 1, 2));
}

/// A question that failed a moment ago has no quick tries, but it does not stay on a dead connection either.
#[tokio::test]
async fn a_repeated_question_leaves_a_silent_connection_too() {
    let wire = Wire::start().await;
    let live = live(&wire, true, false);
    let once = |path: &str| TransportRequest { once: true, ..read(&wire, path) };
    wire.answer(|_, _| Reply { status: 500, ..Reply::default() });
    assert!(soon(live.send(once("broken"))).await.is_err());
    assert_eq!(wire.count("broken"), 1);
    wire.answer(|_, _| Reply::default());
    soon(live.send(once("warm"))).await.unwrap();
    wire.fall_silent();
    assert_eq!(soon(live.send(once("page"))).await.unwrap().status, 200);
    assert_eq!(wire.count("page"), 2);
}

/// Signed in with made-up tokens that are out of date. The accounts server is at `accounts`.
async fn stale_session(folder: &std::path::Path, accounts: String) -> SessionManager {
    let name = folder.file_name().unwrap().to_string_lossy();
    let mut config = SessionConfig::new(folder, format!("Local\\GravifyTestSilent{}", name.trim_start_matches('.')));
    config.accounts_base = accounts;
    if cfg!(not(windows)) {
        config.key_store = Some(Arc::new(InMemoryKeyStore::new([0x42; 32])));
    }
    let sessions = SessionManager::new(config);
    let (access_token, refresh_token) = (SecretString::new("at_0"), SecretString::new("rt_0"));
    let old = StoredSession { access_token, refresh_token, expires_at_ms: 1, scope: None, username: None };
    sessions.save_session(old).await.unwrap();
    sessions
}

/// After waking up everything on the screen asks at once, and the token is too old. The accounts server replaces the
/// refresh token with each request it sees, so a second one with the same token could sign the owner out.
#[tokio::test]
async fn a_slow_refresh_of_the_session_is_sent_once_for_all_who_wait() {
    let wire = Wire::start().await;
    wire.answer(|what, _| match what.contains("/api/token") {
        true => Reply {
            think: Duration::from_secs(3),
            body: r#"{"access_token":"at_1","refresh_token":"rt_1","expires_in":3600}"#.into(),
            ..Reply::default()
        },
        false => Reply::default(),
    });
    let folder = tempfile::tempdir().unwrap();
    let sessions = stale_session(folder.path(), wire.url.clone()).await;
    let silence = Duration::from_millis(400);
    let config = LiveConfig { client_token_url: None, silence, http2_without_tls: true, ..LiveConfig::default() };
    let live = LiveTransport::new(config, Some(sessions.clone())).unwrap();
    let request = |n: usize| match n % 4 {
        0 => TransportRequest { auth: AuthMode::Required, ..write(&wire, &format!("change/{n}")) },
        _ => TransportRequest::get(format!("{}/page/{n}", wire.url)),
    };
    let all = (0..12).map(|n| live.send(request(n).with_client_token(false)));
    for end in soon(futures_util::future::join_all(all)).await {
        assert_eq!(end.unwrap().status, 200);
    }
    assert_eq!((wire.count("/api/token"), wire.count("change/"), wire.count("page/")), (1, 3, 9));
    assert_eq!(sessions.load_session().await.unwrap().unwrap().refresh_token.expose(), "rt_1");
}

/// The server has seen the refresh and its answer is lost. The owner stays signed in, and the next question asks again.
#[tokio::test]
async fn a_refresh_whose_answer_is_lost_signs_nobody_out() {
    let accounts = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", accounts.local_addr().unwrap());
    let server = tokio::spawn(async move {
        for answered in [false, true] {
            let (mut stream, _) = accounts.accept().await.unwrap();
            let (mut seen, mut part) = (String::new(), [0; 4096]);
            while !seen.contains("client_id=") {
                let n = stream.read(&mut part).await.unwrap();
                seen.push_str(std::str::from_utf8(&part[..n]).unwrap());
            }
            assert!(seen.contains("refresh_token=rt_0") || seen.contains("refresh_token=rt%5F0"), "{seen}");
            if answered {
                let body = r#"{"access_token":"at_1","refresh_token":"rt_1","expires_in":3600}"#;
                let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len());
                stream.write_all((head + body).as_bytes()).await.unwrap();
            }
        }
        accounts
    });
    let wire = Wire::start().await;
    let folder = tempfile::tempdir().unwrap();
    let sessions = stale_session(folder.path(), address).await;
    let config = LiveConfig { client_token_url: None, ..LiveConfig::default() };
    let live = LiveTransport::new(config, Some(sessions.clone())).unwrap();
    let page = || TransportRequest::get(format!("{}/page", wire.url)).with_client_token(false);
    let lost = soon(live.send(page())).await;
    assert!(matches!(lost, Err(ApiError::Network(_))), "{lost:?}");
    assert_eq!(sessions.load_session().await.unwrap().unwrap().refresh_token.expose(), "rt_0");
    assert_eq!(soon(live.send(page())).await.unwrap().status, 200);
    assert_eq!(sessions.load_session().await.unwrap().unwrap().refresh_token.expose(), "rt_1");
    soon(server).await.unwrap();
}
