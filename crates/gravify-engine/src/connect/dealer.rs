//! Keeps one connection to the dealer open and hands on what arrives.

use super::message::{self, Frame, Message, Request};
use super::net::{Net, Refused};
use futures_util::{SinkExt, StreamExt};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::handshake::{client::generate_key, derive_accept_key};
use tokio_tungstenite::tungstenite::{protocol::Role, Message as Ws};
use tokio_tungstenite::WebSocketStream;

#[derive(Debug, PartialEq)]
pub enum News {
    Online(Arc<str>),
    Offline,
    Message(Message),
    Request(Request),
}

#[derive(Clone, Copy, Debug)]
pub struct Rhythm {
    pub ping: Duration,
    /// How long the dealer may take to answer a ping, and to send the connection id.
    pub patience: Duration,
    pub first_wait: Duration,
    pub longest_wait: Duration,
}

impl Default for Rhythm {
    fn default() -> Self {
        Self {
            ping: Duration::from_secs(30),
            patience: Duration::from_secs(10),
            first_wait: Duration::from_secs(1),
            longest_wait: Duration::from_secs(120),
        }
    }
}

impl Rhythm {
    /// The wait before the next try after `failed` tries in a row. `dice` is between 0 and 1: without it every client
    /// would come back at the same moment after an outage.
    pub fn wait(&self, failed: u32, dice: f64) -> Duration {
        let grown = self.first_wait.saturating_mul(1 << failed.min(16)).min(self.longest_wait);
        grown.mul_f64(0.75 + 0.5 * dice.clamp(0.0, 1.0))
    }
}

/// A connection that held this long was a good one, and the waits start small again.
const GOOD: Duration = Duration::from_secs(60);

pub struct Dealer {
    out: mpsc::UnboundedSender<String>,
    task: tokio::task::JoinHandle<()>,
}

impl Dealer {
    pub fn start(
        tokio: &tokio::runtime::Handle,
        net: Arc<dyn Net>,
        rhythm: Rhythm,
        tell: impl Fn(News) + Send + Sync + 'static,
    ) -> Self {
        let (out, rx) = mpsc::unbounded_channel();
        Self { out, task: tokio.spawn(keep_connected(net, rhythm, rx, tell)) }
    }

    pub fn reply(&self, key: &str, ok: bool) {
        let _ = self.out.send(message::reply(key, ok));
    }
}

impl Drop for Dealer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn dice() -> f64 {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
    f64::from(nanos % 1000) / 1000.0
}

async fn keep_connected(
    net: Arc<dyn Net>,
    rhythm: Rhythm,
    mut out: mpsc::UnboundedReceiver<String>,
    tell: impl Fn(News) + Send + Sync,
) {
    let mut failed = 0;
    let mut refreshed_for: Option<String> = None;
    loop {
        let began = Instant::now();
        let mut online = false;
        let end = connection(&*net, rhythm, &mut out, &tell, &mut online, &mut refreshed_for).await;
        let why = end.as_ref().err().and_then(|refused| refused.status);
        gravify_log::note!("connect", "the line ended after {} s, answer {why:?}", began.elapsed().as_secs());
        if online {
            tell(News::Offline);
        }
        if online && began.elapsed() >= GOOD {
            failed = 0;
        }
        let mut wait = rhythm.wait(failed, dice());
        failed += 1;
        if let Err(refused) = end {
            if refused.is_final() {
                return;
            }
            if let Some(retry_after) = refused.retry_after {
                wait = wait.max(retry_after);
            }
            // A 401 that comes this far was the answer to a new token. More of them, and soon, would not help.
            if refused.wants_rest() || refused.status == Some(401) {
                wait = wait.max(refused.retry_after.unwrap_or(rhythm.longest_wait));
            }
        }
        tokio::time::sleep(wait).await;
    }
}

/// Opens the web socket with a client of the program, so that it goes through the same proxy as everything else.
async fn open(url: &str) -> Result<WebSocketStream<impl AsyncRead + AsyncWrite + Unpin>, Refused> {
    let lost = |_| Refused::default();
    let key = generate_key();
    // The address holds the token, so no error of the client is handed on or written down, and nobody is followed to
    // another server: that one would be told where we come from.
    let http = gravify_api::proxy::client().http1_only().redirect(reqwest::redirect::Policy::none());
    let http = http.build().map_err(lost)?;
    let request = http
        .get(url.replacen("ws", "http", 1))
        .header("Connection", "Upgrade")
        .header("Upgrade", "websocket")
        .header("Sec-WebSocket-Version", "13")
        .header("Sec-WebSocket-Key", &key);
    let answer = request.send().await.map_err(|e| {
        let why = if e.is_timeout() {
            "no answer in time"
        } else if e.is_connect() {
            "no connection"
        } else {
            "broken off"
        };
        gravify_log::note!("connect", "the line does not open: {why}");
        Refused::default()
    })?;
    let said = |name: &str| answer.headers().get(name).and_then(|v| v.to_str().ok()).map(str::trim);
    if answer.status().as_u16() != 101 {
        let seconds = said("retry-after").and_then(|v| v.parse().ok());
        return Err(Refused {
            status: Some(answer.status().as_u16()),
            retry_after: seconds.map(Duration::from_secs),
            revoked: false,
        });
    }
    if said("sec-websocket-accept") != Some(&derive_accept_key(key.as_bytes())) {
        return Err(Refused::default());
    }
    let line = answer.upgrade().await.map_err(lost)?;
    Ok(WebSocketStream::from_raw_socket(line, Role::Client, None).await)
}

async fn connection(
    net: &dyn Net,
    rhythm: Rhythm,
    out: &mut mpsc::UnboundedReceiver<String>,
    tell: &(impl Fn(News) + Send + Sync),
    online: &mut bool,
    refreshed_for: &mut Option<String>,
) -> Result<(), Refused> {
    let address = net.dealer().await?;
    let mut token = net.token(None).await?;
    let mut refreshed = false;
    let socket = loop {
        let url = format!("{}/?access_token={token}", address.trim_end_matches('/'));
        let opened = tokio::time::timeout(rhythm.patience, open(&url)).await;
        let late = |_| {
            gravify_log::note!("connect", "the line does not open: no answer in time");
            Refused::default()
        };
        match opened.map_err(late)? {
            Ok(socket) => {
                *refreshed_for = None;
                break socket;
            }
            // Refresh once per refused token; honor Retry-After and back off on repeated refusals.
            Err(r) if r.status == Some(401) && !refreshed && refreshed_for.as_deref() != Some(token.as_str()) => {
                refreshed = true;
                // Without an answer the old token is still the one to replace.
                let next = net.token(Some(token.clone())).await?;
                let same = next == token;
                *refreshed_for = Some(token);
                if r.retry_after.is_some() || same {
                    return Err(r);
                }
                token = next;
            }
            Err(r) => return Err(r),
        }
    };
    let (mut write, mut read) = socket.split();
    // Answers that were meant for the connection before are of no use here.
    while out.try_recv().is_ok() {}
    let mut deadline = tokio::time::Instant::now() + rhythm.patience;
    let mut waits_for_pong = false;
    loop {
        tokio::select! {
            frame = read.next() => match frame {
                Some(Ok(Ws::Text(text))) => match message::parse(&text) {
                    Frame::Connection(id) if !*online => {
                        *online = true;
                        deadline = tokio::time::Instant::now();
                        tell(News::Online(id));
                    }
                    Frame::Pong => {
                        waits_for_pong = false;
                        deadline = tokio::time::Instant::now() + rhythm.ping;
                    }
                    Frame::Message(m) => tell(News::Message(m)),
                    Frame::Request(r) => tell(News::Request(r)),
                    Frame::Connection(_) | Frame::Other => {}
                },
                Some(Ok(Ws::Close(_))) | Some(Err(_)) | None => return Ok(()),
                Some(Ok(_)) => {}
            },
            text = out.recv() => {
                let Some(text) = text else { return Ok(()) };
                write.send(Ws::text(text)).await.map_err(|_| Refused::default())?;
            }
            _ = tokio::time::sleep_until(deadline) => {
                if waits_for_pong || !*online {
                    return Ok(());
                }
                write.send(Ws::text(r#"{"type":"ping"}"#)).await.map_err(|_| Refused::default())?;
                waits_for_pong = true;
                deadline = tokio::time::Instant::now() + rhythm.patience;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_grow_to_a_limit_and_differ() {
        let r = Rhythm::default();
        let waits: Vec<u64> = (0..10).map(|n| r.wait(n, 0.5).as_secs()).collect();
        assert_eq!(waits, [1, 2, 4, 8, 16, 32, 64, 120, 120, 120]);
        assert!(r.wait(3, 0.0) < r.wait(3, 1.0));
        assert_eq!(r.wait(u32::MAX, 1.0), Duration::from_secs(150));
    }
}
