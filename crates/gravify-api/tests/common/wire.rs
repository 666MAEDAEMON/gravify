//! A server and the line to it, both on 127.0.0.1. The server speaks HTTP/2 and HTTP/1.1. The line can be slow, and it
//! can fall silent: the connection stays, requests still arrive, but nothing comes back, not even the answer to a ping.
#![allow(dead_code)]

use bytes::Bytes;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, Semaphore};

#[derive(Clone, Debug)]
pub struct Reply {
    /// How long the server thinks before the first byte.
    pub think: Duration,
    pub status: u16,
    pub retry_after: Option<u32>,
    pub body: Bytes,
}

impl Default for Reply {
    fn default() -> Self {
        Self { think: Duration::ZERO, status: 200, retry_after: None, body: Bytes::from_static(b"{}") }
    }
}

pub fn after(think: Duration, size: usize) -> Reply {
    Reply { think, body: vec![b'x'; size].into(), ..Reply::default() }
}

type Rule = dyn Fn(&str, usize) -> Reply + Send + Sync;

pub struct Wire {
    /// Where a client connects to.
    pub url: String,
    /// Every request that reached the server: when, on which connection, and what.
    pub seen: Mutex<Vec<(Instant, usize, String)>>,
    rule: Mutex<Arc<Rule>>,
    /// Connections made so far.
    made: AtomicUsize,
    /// The first so many connections are silent.
    silent: AtomicUsize,
    all_silent: AtomicBool,
    trip: Duration,
    /// Bytes a second, each way, for all connections together. 0 is no limit.
    width: usize,
    lanes: [tokio::sync::Mutex<()>; 2],
}

/// What waits in the routers of a slow line.
const PIPE: usize = 128 * 1024;

impl Wire {
    pub async fn start() -> Arc<Self> {
        Self::slow(Duration::ZERO, 0).await
    }

    pub async fn slow(trip: Duration, width: usize) -> Arc<Self> {
        let near = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let far = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let to = far.local_addr().unwrap();
        let wire = Arc::new(Self {
            url: format!("http://{}", near.local_addr().unwrap()),
            seen: Mutex::default(),
            rule: Mutex::new(Arc::new(|_, _| Reply::default())),
            made: AtomicUsize::new(0),
            silent: AtomicUsize::new(0),
            all_silent: AtomicBool::new(false),
            trip,
            width,
            lanes: Default::default(),
        });
        let line = wire.clone();
        tokio::spawn(async move {
            while let Ok((client, _)) = near.accept().await {
                let nth = line.made.fetch_add(1, SeqCst);
                let Ok(server) = TcpStream::connect(to).await else { return };
                let Ok((at_server, _)) = far.accept().await else { return };
                let _ = (client.set_nodelay(true), server.set_nodelay(true), at_server.set_nodelay(true));
                tokio::spawn(line.clone().serve(at_server, nth));
                let (from_client, to_client) = client.into_split();
                let (from_server, to_server) = server.into_split();
                tokio::spawn(line.clone().carry(from_client, to_server, nth, 0));
                tokio::spawn(line.clone().carry(from_server, to_client, nth, 1));
            }
        });
        wire
    }

    /// Nothing comes back any more on the connections there are. New ones work.
    pub fn fall_silent(&self) {
        self.silent.store(self.made.load(SeqCst), SeqCst);
    }

    /// The same for new ones too, until it is taken back. What was swallowed stays lost.
    pub fn all_silent(&self, silent: bool) {
        if !silent {
            self.fall_silent();
        }
        self.all_silent.store(silent, SeqCst);
    }

    pub fn answer(&self, rule: impl Fn(&str, usize) -> Reply + Send + Sync + 'static) {
        *self.rule.lock().unwrap() = Arc::new(rule);
    }

    pub fn connections(&self) -> usize {
        self.made.load(SeqCst)
    }

    pub fn count(&self, what: &str) -> usize {
        self.seen.lock().unwrap().iter().filter(|(_, _, name)| name.contains(what)).count()
    }

    pub async fn until_seen(&self, what: &str, n: usize) {
        while self.count(what) < n {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    }

    async fn carry(
        self: Arc<Self>,
        mut from: tokio::net::tcp::OwnedReadHalf,
        mut to: tokio::net::tcp::OwnedWriteHalf,
        nth: usize,
        way: usize,
    ) {
        let (tx, mut rx) = mpsc::unbounded_channel::<(tokio::time::Instant, Vec<u8>, _)>();
        let line = self.clone();
        tokio::spawn(async move {
            while let Some((read_at, bytes, _room)) = rx.recv().await {
                if line.width > 0 {
                    let _one = line.lanes[way].lock().await;
                    tokio::time::sleep(Duration::from_secs_f64(bytes.len() as f64 / line.width as f64)).await;
                }
                if !line.trip.is_zero() {
                    tokio::time::sleep_until(read_at + line.trip / 2).await;
                }
                let lost = nth < line.silent.load(SeqCst) || line.all_silent.load(SeqCst);
                if way == 1 && lost {
                    continue;
                }
                if to.write_all(&bytes).await.is_err() {
                    return;
                }
            }
            // The end of the other side is as silent as everything else.
            if way == 1 && (nth < line.silent.load(SeqCst) || line.all_silent.load(SeqCst)) {
                std::future::pending::<()>().await;
            }
        });
        let room = Arc::new(Semaphore::new(PIPE));
        let mut part = vec![0; if self.width > 0 { (self.width / 20).clamp(1400, 16_384) } else { 16_384 }];
        while let Ok(n @ 1..) = from.read(&mut part).await {
            let taken = room.clone().acquire_many_owned(n as u32).await.unwrap();
            if tx.send((tokio::time::Instant::now(), part[..n].to_vec(), taken)).is_err() {
                return;
            }
        }
    }

    fn note(&self, on: usize, name: String) -> Reply {
        let nth = {
            let mut seen = self.seen.lock().unwrap();
            seen.push((Instant::now(), on, name.clone()));
            seen.len() - 1
        };
        let rule = self.rule.lock().unwrap().clone();
        rule(&name, nth)
    }

    async fn serve(self: Arc<Self>, stream: TcpStream, on: usize) {
        let mut start = [0; 3];
        while stream.peek(&mut start).await.unwrap_or(0) < 3 {
            tokio::time::sleep(Duration::from_millis(1)).await;
            if stream.peek(&mut start[..1]).await.unwrap_or(0) == 0 {
                return;
            }
        }
        if &start == b"PRI" {
            self.serve_two(stream, on).await
        } else {
            let _ = self.serve_one(stream, on).await;
        }
    }

    async fn serve_two(self: Arc<Self>, stream: TcpStream, on: usize) {
        let Ok(mut connection) = h2::server::handshake(stream).await else { return };
        while let Some(Ok((request, mut respond))) = connection.accept().await {
            let me = self.clone();
            tokio::spawn(async move {
                let name = format!("{} {}", request.method(), request.uri().path());
                let mut body = request.into_body();
                while let Some(Ok(part)) = body.data().await {
                    let _ = body.flow_control().release_capacity(part.len());
                }
                let reply = me.note(on, name);
                // Somebody who has given up needs no answer.
                tokio::select! {
                    _ = tokio::time::sleep(reply.think) => {}
                    _ = std::future::poll_fn(|cx| respond.poll_reset(cx)) => return,
                }
                let mut head = http::Response::builder().status(reply.status);
                if let Some(wait) = reply.retry_after {
                    head = head.header("retry-after", wait);
                }
                if let Ok(mut send) = respond.send_response(head.body(()).unwrap(), false) {
                    let _ = send.send_data(reply.body, true);
                }
            });
        }
    }

    async fn serve_one(self: Arc<Self>, mut stream: TcpStream, on: usize) -> std::io::Result<()> {
        let (from, mut to) = stream.split();
        let mut from = BufReader::new(from);
        loop {
            let (mut name, mut length) = (String::new(), 0);
            loop {
                let mut line = String::new();
                if from.read_line(&mut line).await? == 0 {
                    return Ok(());
                }
                let line = line.trim_end();
                if line.is_empty() {
                    break;
                }
                if name.is_empty() {
                    name = line.rsplit_once(' ').map_or(line, |(name, _)| name).to_owned();
                } else if let Some((_, n)) = line.to_ascii_lowercase().split_once("content-length:") {
                    length = n.trim().parse().unwrap();
                }
            }
            from.read_exact(&mut vec![0; length]).await?;
            let reply = self.note(on, name);
            tokio::time::sleep(reply.think).await;
            let wait = reply.retry_after.map_or(String::new(), |s| format!("Retry-After: {s}\r\n"));
            let head = format!("HTTP/1.1 {} X\r\nContent-Length: {}\r\n{wait}\r\n", reply.status, reply.body.len());
            to.write_all(head.as_bytes()).await?;
            to.write_all(&reply.body).await?;
        }
    }
}

/// As the server for client tokens answers. The token is made up.
pub fn client_token() -> Reply {
    let mut granted = vec![0x0a, 7];
    granted.extend(b"made-up");
    // Good for an hour.
    granted.extend([0x18, 0x90, 0x1c]);
    let mut body = vec![0x12, granted.len() as u8];
    body.extend(granted);
    Reply { body: body.into(), ..Reply::default() }
}
