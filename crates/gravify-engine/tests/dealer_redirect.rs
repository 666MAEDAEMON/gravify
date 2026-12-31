//! The address of the dealer holds the token. Another server must not get to know it.

use gravify_engine::connect::dealer::{Dealer, Rhythm};
use gravify_engine::connect::net::{Call, Net, Reply};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

struct To(u16);

impl Net for To {
    fn dealer(&self) -> Reply<'_, String> {
        Box::pin(async { Ok(format!("ws://127.0.0.1:{}", self.0)) })
    }
    fn token(&self, _: Option<String>) -> Reply<'_, String> {
        Box::pin(async { Ok("good".into()) })
    }
    fn send(&self, _: Call) -> Reply<'_, Vec<u8>> {
        Box::pin(async { Err(Default::default()) })
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_dealer_leads_nobody_to_another_server() {
    let (door, other) =
        (TcpListener::bind("127.0.0.1:0").await.unwrap(), TcpListener::bind("127.0.0.1:0").await.unwrap());
    let elsewhere = other.local_addr().unwrap();
    let _dealer = Dealer::start(
        &tokio::runtime::Handle::current(),
        Arc::new(To(door.local_addr().unwrap().port())),
        Rhythm::default(),
        |_| {},
    );
    let patience = Duration::from_secs(20);
    let (mut s, _) = tokio::time::timeout(patience, door.accept()).await.unwrap().unwrap();
    let _ = s.read(&mut [0; 4096]).await.unwrap();
    let answer = format!("HTTP/1.1 302 Found\r\nLocation: http://{elsewhere}/\r\nContent-Length: 0\r\n\r\n");
    s.write_all(answer.as_bytes()).await.unwrap();
    // The dealer itself is asked again after a while, and that is all.
    tokio::select! {
        _ = other.accept() => panic!("the other server was asked"),
        again = tokio::time::timeout(patience, door.accept()) => drop(again.unwrap()),
    }
}
