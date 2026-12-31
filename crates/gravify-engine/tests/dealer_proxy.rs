//! The connection to the dealer uses the proxy of the settings. Alone in its file, because the choice holds for the
//! whole process.

use futures_util::{SinkExt, StreamExt};
use gravify_api::proxy::{choose, Proxy, ProxyKind};
use gravify_engine::connect::dealer::{Dealer, News, Rhythm};
use gravify_engine::connect::net::{Call, Net, Reply};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_tungstenite::tungstenite::Message as Ws;

struct Nowhere;

impl Net for Nowhere {
    fn dealer(&self) -> Reply<'_, String> {
        Box::pin(async { Ok("ws://dealer.invalid".into()) })
    }
    fn token(&self, _: Option<String>) -> Reply<'_, String> {
        Box::pin(async { Ok("good".into()) })
    }
    fn send(&self, _: Call) -> Reply<'_, Vec<u8>> {
        Box::pin(async { Err(Default::default()) })
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_dealer_is_reached_through_the_proxy() {
    let door = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = door.local_addr().unwrap().port();
    choose(Proxy { kind: ProxyKind::Socks5, host: "127.0.0.1".into(), port: Some(port), ..Proxy::default() });
    let proxy = tokio::spawn(async move {
        let (mut s, _) = door.accept().await.unwrap();
        let mut ways = [0; 2];
        s.read_exact(&mut ways).await.unwrap();
        s.read_exact(&mut vec![0; ways[1].into()]).await.unwrap();
        s.write_all(&[5, 0]).await.unwrap();
        let mut asked = [0; 5];
        s.read_exact(&mut asked).await.unwrap();
        let mut host = vec![0; usize::from(asked[4]) + 2];
        s.read_exact(&mut host).await.unwrap();
        host.truncate(host.len() - 2);
        s.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).await.unwrap();
        // Behind the proxy waits the dealer.
        let mut socket = tokio_tungstenite::accept_async(s).await.unwrap();
        let hello =
            r#"{"type":"message","uri":"hm://pusher/v1/connections/x","headers":{"Spotify-Connection-Id":"x"}}"#;
        socket.send(Ws::text(hello)).await.unwrap();
        let ping = socket.next().await.unwrap().unwrap().into_text().unwrap().to_string();
        (String::from_utf8(host).unwrap(), ping)
    });
    let (tx, mut news) = tokio::sync::mpsc::unbounded_channel();
    let rhythm = Rhythm { ping: Duration::from_millis(20), ..Rhythm::default() };
    let _dealer = Dealer::start(&tokio::runtime::Handle::current(), Arc::new(Nowhere), rhythm, move |n| {
        let _ = tx.send(n);
    });
    let patience = Duration::from_secs(20);
    let (host, ping) = tokio::time::timeout(patience, proxy).await.unwrap().unwrap();
    assert_eq!(host, "dealer.invalid");
    assert!(ping.contains("ping"), "{ping}");
    assert_eq!(news.recv().await, Some(News::Online("x".into())));
}
