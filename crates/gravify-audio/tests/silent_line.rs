//! A song on its way over a connection that is up and says nothing any more, as after sleep or a change of the network.

use gravify_audio::download::{download, Failure, Http};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::{timeout, Instant};

/// How a connection answers its request.
#[derive(Clone, Copy, Debug)]
enum How {
    All,
    /// As many bytes of the body as this, and then nothing.
    Silent(usize),
    Cut(usize),
    /// It knows no parts and starts from the beginning.
    Whole,
    Thinks(Duration),
    /// It refuses.
    Status(u16),
    /// It gives another place than the one that was asked for.
    Shifted,
}

/// Where each request started, and how many connections are open.
#[derive(Default)]
struct Seen {
    from: Vec<usize>,
    open: usize,
}

struct Server {
    url: String,
    seen: Arc<Mutex<Seen>>,
}

/// 251 is a prime number, so no two places that could be mixed up look the same.
fn song(size: usize) -> Vec<u8> {
    (0..=250).cycle().take(size).collect()
}

impl Server {
    async fn start(body: Vec<u8>, how: impl Fn(usize) -> How + Send + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (body, seen) = (Arc::new(body), Arc::<Mutex<Seen>>::default());
        let log = seen.clone();
        tokio::spawn(async move {
            for number in 0..=usize::MAX {
                let stream = listener.accept().await.unwrap().0;
                let (how, body, log) = (how(number), body.clone(), log.clone());
                tokio::spawn(async move {
                    log.lock().unwrap().open += 1;
                    let _ = answer(stream, how, &body, &log).await;
                    log.lock().unwrap().open -= 1;
                });
            }
        });
        Self { url, seen }
    }

    fn from(&self) -> Vec<usize> {
        self.seen.lock().unwrap().from.clone()
    }

    fn open(&self) -> usize {
        self.seen.lock().unwrap().open
    }
}

async fn answer(mut stream: TcpStream, how: How, body: &[u8], log: &Mutex<Seen>) -> std::io::Result<()> {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        head.push(stream.read_u8().await?);
    }
    let head = String::from_utf8_lossy(&head).to_lowercase();
    let from: usize = head.split("range: bytes=").nth(1).and_then(|r| r.split('-').next()?.parse().ok()).unwrap();
    log.lock().unwrap().from.push(from);
    let (first, most) = match how {
        How::All => (from, usize::MAX),
        How::Silent(most) | How::Cut(most) => (from, most),
        How::Whole => (0, usize::MAX),
        How::Shifted => (from - 1, usize::MAX),
        How::Status(status) => {
            let refusal = format!("HTTP/1.1 {status} x\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");
            return stream.write_all(refusal.as_bytes()).await;
        }
        How::Thinks(time) => {
            tokio::time::sleep(time).await;
            (from, usize::MAX)
        }
    };
    if most > 0 {
        let rest = &body[first..];
        let status = match how {
            How::Whole => "200 x".to_owned(),
            _ => format!("206 x\r\ncontent-range: bytes {first}-{}/{}", body.len() - 1, body.len()),
        };
        let start = format!("HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", rest.len());
        stream.write_all(start.as_bytes()).await?;
        stream.write_all(&rest[..most.min(rest.len())]).await?;
    }
    if matches!(how, How::Silent(_)) {
        // Until the other side has had enough.
        while stream.read(&mut [0; 100]).await? > 0 {}
    }
    Ok(())
}

fn http() -> reqwest::Client {
    reqwest::Client::builder().no_proxy().build().unwrap()
}

/// `None` when it takes far longer than anybody would wait.
async fn get(urls: &[String]) -> Option<(Result<(), Failure>, Vec<u8>, Duration)> {
    let (mut got, began) = (Vec::new(), Instant::now());
    let http = http().into();
    let end = download(&http, urls, |part| {
        got.extend(part);
        std::future::ready(true)
    });
    let end = timeout(Duration::from_secs(25), end).await.ok()?;
    Some((end, got, began.elapsed()))
}

/// Real connections that die, are cut, start anew or are refused, also right before the end and at the last byte.
#[tokio::test(flavor = "multi_thread")]
async fn every_byte_comes_once_whatever_becomes_of_the_connections() {
    const SIZE: usize = 500_000;
    let body = song(SIZE);
    let mut runs = Vec::new();
    for at in [1, 65_535, 65_536, 65_537, 250_000, SIZE - 65_536, SIZE - 1] {
        for first in [How::Silent(at), How::Cut(at)] {
            for second in [How::All, How::Whole, How::Status(403), How::Status(503), How::Shifted, How::Cut(1)] {
                runs.push((first, second));
            }
        }
    }
    let all = runs.into_iter().map(|(first, second)| {
        let body = body.clone();
        tokio::spawn(async move {
            let server =
                Server::start(body.clone(), move |n| [first, second].get(n).copied().unwrap_or(How::All)).await;
            let got = get(&[format!("{}/a", server.url), format!("{}/b", server.url)]).await;
            let (end, bytes, _) = got.unwrap_or_else(|| panic!("{first:?} {second:?}: no end"));
            assert!(end.is_ok() && bytes == body, "{first:?} {second:?}: {end:?}, {} bytes", bytes.len());
            assert!(server.from().len() <= 4, "{first:?} {second:?}: {:?}", server.from());
        })
    });
    for run in all.collect::<Vec<_>>() {
        run.await.unwrap();
    }
}

#[tokio::test]
async fn a_song_goes_on_when_its_connection_falls_silent() {
    let body = song(700_000);
    let run = async |how: Vec<How>| {
        let server = Server::start(body.clone(), move |n| how.get(n).copied().unwrap_or(How::All)).await;
        let got = get(&[format!("{}/a", server.url)]).await;
        (got, server.from())
    };
    let (middle, first, twice, whole) = tokio::join!(
        run(vec![How::Silent(300_000)]),
        run(vec![How::Silent(0)]),
        run(vec![How::Silent(300_000), How::Silent(100_000)]),
        run(vec![How::Silent(300_000), How::Whole]),
    );
    let asked = [vec![0, 300_000], vec![0, 0], vec![0, 300_000, 400_000], vec![0, 300_000]];
    for ((got, from), asked) in [middle, first, twice, whole].into_iter().zip(asked) {
        let (end, got, took) = got.expect("silence without an end");
        assert_eq!((end, got == body), (Ok(()), true), "{from:?}");
        assert_eq!(from, asked);
        assert!(took < Duration::from_secs(3 * asked.len() as u64), "{took:?}");
    }
}

/// The music can be stopped for minutes while nobody takes the next bytes. That is not the silence of the server.
#[tokio::test]
async fn a_pause_is_no_silence_and_a_connection_that_died_in_it_is_replaced() {
    let body = song(700_000);
    let dies = |n| if n == 0 { How::Silent(300_000) } else { How::All };
    let server = Server::start(body.clone(), dies).await;
    let (to, mut parts) = tokio::sync::mpsc::channel(2);
    let urls = [format!("{}/a", server.url)];
    let loading = tokio::spawn(async move {
        let http = http().into();
        let give = |part| {
            let to = to.clone();
            async move { to.send(part).await.is_ok() }
        };
        download(&http, &urls, give).await
    });
    let mut got: Vec<u8> = parts.recv().await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    // Five minutes, a second at a time so that everything that waits for one of them has its turn.
    tokio::time::pause();
    for _ in 0..300 {
        tokio::time::advance(Duration::from_secs(1)).await;
        tokio::task::yield_now().await;
    }
    tokio::time::resume();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(server.from(), [0], "asked again although nobody wanted more");
    let rest = async {
        while let Some(part) = parts.recv().await {
            got.extend(part);
        }
    };
    timeout(Duration::from_secs(10), rest).await.expect("it did not go on after the pause");
    assert_eq!((loading.await.unwrap(), got == body), (Ok(()), true));
    assert_eq!(server.from(), [0, 300_000]);
}

#[tokio::test]
async fn a_server_that_thinks_for_long_is_not_given_up() {
    let server = Server::start(song(1000), |_| How::Thinks(Duration::from_secs(8))).await;
    let (end, got, took) = get(&[format!("{}/a", server.url)]).await.unwrap();
    assert_eq!((end, got.len()), (Ok(()), 1000));
    assert!(took < Duration::from_millis(8500), "{took:?}: the first request was the one to be answered first");
    assert!(server.from().len() <= 3, "{:?}", server.from());
}

/// A skip, a jump or the end of the program drop the download.
#[tokio::test]
async fn nothing_is_left_of_a_download_that_is_dropped_in_the_silence() {
    let server = Server::start(song(700_000), |_| How::Silent(100_000)).await;
    let urls = [format!("{}/a", server.url)];
    for wait in [1, 4, 8] {
        let http = http().into();
        let gone = timeout(Duration::from_secs(wait), download(&http, &urls, |_| std::future::ready(true))).await;
        assert!(gone.is_err(), "it ended by itself: {gone:?}");
        drop(http);
        let left = Instant::now();
        while server.open() > 0 {
            assert!(left.elapsed() < Duration::from_secs(1), "{} connections are still open", server.open());
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
}

/// Each answer brings a little, so there is always something new, and still the server is not asked without an end.
#[tokio::test]
async fn a_server_that_cuts_every_answer_is_not_asked_all_the_time() {
    let server = Server::start(song(3_000_000), |_| How::Cut(1000)).await;
    let (end, got, _) = get(&[format!("{}/a", server.url)]).await.unwrap();
    assert!(matches!(end, Err(Failure::Broken(_))), "{end:?}");
    assert_eq!((got.len(), server.from().len()), (4000, 4));
}

/// It is counted for each 512 KB, not for the whole file.
#[tokio::test]
async fn a_server_that_cuts_every_answer_after_much_gives_the_whole_file() {
    let body = song(5_000_000);
    let server = Server::start(body.clone(), |_| How::Cut(600_000)).await;
    let (end, got, _) = get(&[format!("{}/a", server.url)]).await.unwrap();
    assert_eq!((end, got == body, server.from().len()), (Ok(()), true, 9));
}

/// Speaks HTTP/2, as the real servers do: all requests of a client share a connection.
struct Server2 {
    url: String,
    /// The number of the connection, the path, and from where.
    asked: Arc<Mutex<Vec<(usize, String, usize)>>>,
    /// Connections, and answers on them that nobody has given back.
    open: Arc<AtomicUsize>,
    answers: Arc<AtomicUsize>,
}

/// Counts down at the end.
struct One(Arc<AtomicUsize>);

impl One {
    fn of(count: &Arc<AtomicUsize>) -> Self {
        count.fetch_add(1, SeqCst);
        Self(count.clone())
    }
}

impl Drop for One {
    fn drop(&mut self) {
        self.0.fetch_sub(1, SeqCst);
    }
}

impl Server2 {
    /// The answers on the first connections end in silence after so many bytes. That for "/slow" comes in pieces for
    /// 5 s, over any of them.
    async fn start(body: Vec<u8>, dead: usize, after: usize) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (body, all) = (
            bytes::Bytes::from(body),
            Self { url, asked: Arc::default(), open: Arc::default(), answers: Arc::default() },
        );
        let (asked, open, answers) = (all.asked.clone(), all.open.clone(), all.answers.clone());
        tokio::spawn(async move {
            for number in 0..=usize::MAX {
                let stream = listener.accept().await.unwrap().0;
                let (body, asked, answers, one) = (body.clone(), asked.clone(), answers.clone(), One::of(&open));
                tokio::spawn(async move {
                    let window = 1 << 20;
                    let mut builder = h2::server::Builder::new();
                    builder.initial_window_size(window).initial_connection_window_size(window);
                    let mut line = builder.handshake::<_, bytes::Bytes>(stream).await.unwrap();
                    while let Some(Ok((request, mut answer))) = line.accept().await {
                        let range = request.headers()["range"].to_str().unwrap().to_owned();
                        let from: usize = range.trim_start_matches("bytes=").trim_end_matches('-').parse().unwrap();
                        let path = request.uri().path().to_owned();
                        asked.lock().unwrap().push((number, path.clone(), from));
                        let head = http::Response::builder().status(206);
                        let head =
                            head.header("content-range", format!("bytes {from}-{}/{}", body.len() - 1, body.len()));
                        let mut out = answer.send_response(head.body(()).unwrap(), false).unwrap();
                        let (body, one) = (body.clone(), One::of(&answers));
                        tokio::spawn(async move {
                            let _one = one;
                            if path == "/slow" {
                                for at in 0..50 {
                                    let size = body.len() / 50;
                                    let _ = out.send_data(body.slice(at * size..(at + 1) * size), at == 49);
                                    tokio::time::sleep(Duration::from_millis(100)).await;
                                }
                                return;
                            }
                            let dead = number < dead;
                            let end = if dead { body.len().min(after) } else { body.len() };
                            let _ = out.send_data(body.slice(from.min(end)..end), !dead);
                            if dead {
                                let _ = std::future::poll_fn(|cx| out.poll_reset(cx)).await;
                            }
                        });
                    }
                    drop(one);
                });
            }
        });
        all
    }

    fn asked(&self) -> Vec<(usize, String, usize)> {
        self.asked.lock().unwrap().clone()
    }

    async fn load(&self, http: &Http, path: &str) -> (Result<(), Failure>, Vec<u8>) {
        let (mut got, urls) = (Vec::new(), [format!("{}{path}", self.url)]);
        let end = download(http, &urls, |part| {
            got.extend(part);
            std::future::ready(true)
        });
        (timeout(Duration::from_secs(20), end).await.expect("silence without an end"), got)
    }
}

/// Another request on the dead connection would wait as well.
#[tokio::test]
async fn it_goes_on_over_another_connection_with_http2() {
    let body = song(700_000);
    let server = Server2::start(body.clone(), 1, 300_000).await;
    let (end, got) = server.load(&renewable(|| http2(1 << 20)), "/a").await;
    assert_eq!((end, got == body), (Ok(()), true));
    assert_eq!(server.asked(), [(0, "/a".to_owned(), 0), (1, "/a".into(), 300_000)]);
}

/// Two find out that their shared connection is dead, and a third one is still heard on it.
#[tokio::test]
async fn songs_that_share_their_client_do_not_harm_each_other_when_it_is_exchanged() {
    let body = song(700_000);
    let server = Server2::start(body.clone(), 1, 300_000).await;
    let http = renewable(|| http2(1 << 20));
    let (a, b, slow) = tokio::join!(server.load(&http, "/a"), server.load(&http, "/b"), server.load(&http, "/slow"));
    for (end, got) in [a, b, slow] {
        assert_eq!((end, got == body), (Ok(()), true));
    }
    let of = |path: &str| server.asked().into_iter().filter(|a| a.1 == path).map(|a| (a.0, a.2)).collect::<Vec<_>>();
    assert_eq!(of("/slow"), [(0, 0)]);
    for path in ["/a", "/b"] {
        assert!(matches!(of(path)[..], [(0, 0), (1.., 300_000)]), "{path}: {:?}", server.asked());
    }
    let (end, got) = server.load(&http, "/next").await;
    assert_eq!((end, got == body), (Ok(()), true));
    assert!(matches!(of("/next")[..], [(1 | 2, 0)]), "a new connection, or the dead one: {:?}", server.asked());
}

/// The connection of the shared client stays for the next song, without the answer that nobody wants.
#[tokio::test]
async fn nothing_is_left_over_http2_of_a_download_that_is_dropped_in_the_silence() {
    let server = Server2::start(song(700_000), 9, 300_000).await;
    let http = renewable(|| http2(1 << 20));
    let open = || (server.open.load(SeqCst), server.answers.load(SeqCst));
    let is = async |wanted| {
        let since = Instant::now();
        while open() != wanted {
            assert!(since.elapsed() < Duration::from_secs(2), "{:?} instead of {wanted:?}", open());
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    let urls = [format!("{}/a", server.url)];
    let gone = timeout(Duration::from_secs(10), download(&http, &urls, |_| std::future::ready(true))).await;
    assert!(gone.is_err(), "it ended by itself: {gone:?}");
    assert_eq!(server.asked().len(), 3);
    is((1, 0)).await;
    drop(http);
    is((0, 0)).await;
}

fn http2(window: u32) -> reqwest::Client {
    let http = reqwest::Client::builder().no_proxy().http2_prior_knowledge();
    http.http2_initial_stream_window_size(window).http2_initial_connection_window_size(window).build().unwrap()
}

/// A client that can be made once more.
fn renewable(make: impl Fn() -> reqwest::Client + Send + Sync + 'static) -> Http {
    Http::new(make(), move || Some(make()))
}
