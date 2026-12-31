//! What a listener hears when the connection over which a song is loaded goes silent, breaks or is slow. The server is
//! made up and on 127.0.0.1, the song is a made-up tone, and nothing opens a device. Build with `--features silent`.
//!
//! `song_goes_on play`: both players with their own download, all cases at the same time. For each: the sound that is
//! missing at the output that only keeps time, when it goes on, and the requests. Neither the license nor the lock of a
//! real song is part of it: what the server sends is the song.
//! `song_goes_on lines`: both downloads alone on slow lines that live, until the last byte.

#[cfg(not(feature = "silent"))]
fn main() {
    eprintln!("needs --features silent");
}

#[cfg(feature = "silent")]
fn main() {
    // Before anything else: from here on no device can be opened.
    rustify_audio::set_silent_output(true);
    lab::main();
}

#[cfg(feature = "silent")]
mod lab {
    use gravify_audio::stream::{Later, Notify};
    use gravify_audio::{Reader, Silent};
    use gravify_engine::borrowed::BorrowedDeck;
    use gravify_engine::deck::Deck;
    use gravify_engine::own::{OwnDeck, Shelf, ShelfOpen};
    use gravify_engine::queue::{From as Origin, Item};
    use gravify_engine::service::BorrowedGrowing;
    use gravify_model::Uri;
    use rustify_audio::GrowingAudio;
    use rustify_core::spclient::Chunk;
    use rustify_core::{ApiClient, AudioCache, AuthSession, SpClient};
    use rustify_player::{LabOpen, LabStream, Player};
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::{Arc, Mutex};
    use std::thread::sleep;
    use std::time::{Duration, Instant};
    use tokio::sync::mpsc;

    const RATE: u32 = 22_050;
    /// What a second of the song needs: 353 kbit/s.
    const SECOND: usize = RATE as usize * 2;

    fn secs(s: f64) -> Duration {
        Duration::from_secs_f64(s)
    }

    /// A tone that slowly gets higher, so that no two places look the same for long.
    fn song(seconds: usize) -> Vec<u8> {
        let size = (seconds * SECOND) as u32;
        let mut out = [b"RIFF".as_slice(), &(size + 36).to_le_bytes(), b"WAVEfmt \x10\0\0\0\x01\0\x01\0"].concat();
        out.extend([RATE.to_le_bytes(), (RATE * 2).to_le_bytes()].concat());
        out.extend([b"\x02\0\x10\0data".as_slice(), &size.to_le_bytes()].concat());
        let mut turn = 0.0f64;
        for n in 0..seconds * RATE as usize {
            turn += (200.0 + n as f64 / 2000.0) / f64::from(RATE);
            out.extend((((turn * std::f64::consts::TAU).sin() * 9000.0) as i16).to_le_bytes());
        }
        out
    }

    #[derive(Clone, Copy, Debug)]
    enum End {
        /// Nothing comes any more, and the connection stays.
        Silent,
        Cut,
    }

    #[derive(Clone)]
    struct Line {
        trip: f64,
        /// Bytes for each second, all connections together.
        rate: f64,
        /// Before each answer.
        think: f64,
        /// How the first requests end, and after how many bytes of their own.
        ends: Vec<(End, usize)>,
        /// From the first of them on nobody gets through for so long. New connections meet the same.
        offline: Option<(End, f64)>,
        /// It holds its breath for so long after every so many bytes.
        breaks: Option<(usize, f64)>,
    }

    impl Default for Line {
        fn default() -> Self {
            Self { trip: 0.03, rate: 2e6, think: 0.0, ends: vec![], offline: None, breaks: None }
        }
    }

    #[derive(Default)]
    struct Log {
        asked: Vec<(f64, usize)>,
        sent: usize,
        down_until: Option<Instant>,
        /// When the line is free for the next bytes.
        free: Option<Instant>,
        breaths: usize,
    }

    struct Server {
        url: String,
        log: Arc<Mutex<Log>>,
    }

    impl Server {
        fn start(line: Line, body: Arc<Vec<u8>>) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            let (log, began) = (Arc::<Mutex<Log>>::default(), Instant::now());
            let seen = log.clone();
            std::thread::spawn(move || {
                for stream in listener.incoming().flatten() {
                    let (line, body, log) = (line.clone(), body.clone(), seen.clone());
                    std::thread::spawn(move || drop(serve(stream, &line, &body, &log, began)));
                }
            });
            Self { url, log }
        }

        fn urls(&self) -> Vec<String> {
            ["one", "two"].map(|name| format!("{}/{name}", self.url)).to_vec()
        }

        fn asked(&self) -> Vec<(f64, usize)> {
            self.log.lock().unwrap().asked.clone()
        }
    }

    fn stop(mut stream: &TcpStream, how: End) {
        if matches!(how, End::Silent) {
            // Until the other side has had enough.
            while stream.read(&mut [0; 100]).is_ok_and(|n| n > 0) {}
        }
    }

    fn serve(mut stream: TcpStream, line: &Line, body: &[u8], log: &Mutex<Log>, began: Instant) -> std::io::Result<()> {
        stream.set_nodelay(true)?;
        let down = || log.lock().unwrap().down_until.is_some_and(|until| Instant::now() < until);
        sleep(secs(line.trip));
        loop {
            let (mut head, mut byte) = (Vec::new(), [0]);
            while !head.ends_with(b"\r\n\r\n") {
                if stream.read(&mut byte)? == 0 {
                    return Ok(());
                }
                head.push(byte[0]);
            }
            let head = String::from_utf8_lossy(&head).to_lowercase();
            let from: usize =
                head.split("range: bytes=").nth(1).and_then(|r| r.split('-').next()?.parse().ok()).unwrap();
            let number = {
                let mut log = log.lock().unwrap();
                log.asked.push((began.elapsed().as_secs_f64(), from));
                log.asked.len() - 1
            };
            if let Some((how, _)) = line.offline.filter(|_| down()) {
                stop(&stream, how);
                return Ok(());
            }
            sleep(secs(line.trip + line.think));
            let end = if line.offline.is_some() && number > 0 { None } else { line.ends.get(number).copied() };
            if matches!(end, Some((_, 0))) {
                stop(&stream, end.unwrap().0);
                return Ok(());
            }
            let (len, rest) = (body.len(), &body[from..]);
            write!(
                stream,
                "HTTP/1.1 206 x\r\ncontent-range: bytes {from}-{}/{len}\r\ncontent-length: {}\r\n\r\n",
                len - 1,
                rest.len()
            )?;
            let mut own = 0;
            for part in rest.chunks(1400) {
                let turn = {
                    let mut log = log.lock().unwrap();
                    let now = Instant::now();
                    let mut turn = log.free.map_or(now, |f| f.max(now));
                    if let Some((_, pause)) = line.breaks.filter(|(every, _)| log.sent / every > log.breaths) {
                        log.breaths += 1;
                        turn += secs(pause);
                    }
                    log.free = Some(turn + secs(part.len() as f64 / line.rate));
                    log.sent += part.len();
                    turn
                };
                sleep(turn.saturating_duration_since(Instant::now()));
                stream.write_all(part)?;
                own += part.len();
                if let Some((how, _)) = end.filter(|(_, after)| own >= *after) {
                    if let Some((_, seconds)) = line.offline {
                        log.lock().unwrap().down_until = Some(Instant::now() + secs(seconds));
                    }
                    stop(&stream, how);
                    return Ok(());
                }
            }
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Which {
        Borrowed,
        Ours,
    }

    /// What the loaders do with a file once they know its addresses.
    fn download(which: Which, urls: Vec<String>, to: mpsc::Sender<Chunk>) -> Later<Result<(), String>> {
        match which {
            Which::Borrowed => Box::pin(async move {
                let urls: Vec<&str> = urls.iter().map(String::as_str).collect();
                SpClient::new(ApiClient::new("made up")).download_from(&urls, to).await.map_err(|e| e.to_string())
            }),
            Which::Ours => Box::pin(async move {
                let http = reqwest::Client::builder().no_proxy().build().unwrap();
                let give = |part| {
                    let to = to.clone();
                    async move { to.send(Chunk::Data(part)).await.is_ok() }
                };
                gravify_audio::download::download(&http.into(), &urls, give).await.map_err(|e| format!("{e:?}"))?;
                let _ = to.send(Chunk::End).await;
                Ok(())
            }),
        }
    }

    /// The same as the loaders do, without a license.
    async fn fill(which: Which, urls: Vec<String>, audio: Arc<GrowingAudio>) {
        let (to, mut chunks) = mpsc::channel(32);
        let sink = audio.clone();
        let opening = tokio::task::spawn_blocking(move || loop {
            match chunks.blocking_recv() {
                Some(Chunk::Data(data)) => sink.push(&data).unwrap(),
                Some(Chunk::End) => return true,
                None => return false,
            }
        });
        let loaded = download(which, urls, to).await;
        match (loaded, opening.await.unwrap()) {
            (Ok(()), true) => audio.finish(),
            (end, _) => audio.fail(format!("{end:?}")),
        }
    }

    /// Ends the load with the last reader, as the service shelf does.
    struct Reading(BorrowedGrowing, tokio::task::AbortHandle);

    impl Drop for Reading {
        fn drop(&mut self) {
            self.1.abort();
        }
    }

    impl gravify_audio::Growing for Reading {
        fn read_at(&self, at: u64, buf: &mut [u8]) -> std::io::Result<usize> {
            self.0.read_at(at, buf)
        }
        fn available(&self) -> u64 {
            self.0.available()
        }
        fn complete_len(&self) -> Option<u64> {
            self.0.complete_len()
        }
        fn error(&self) -> Option<String> {
            self.0.error()
        }
        fn subscribe(&self, wake: std::sync::Weak<dyn Fn() + Send + Sync>) {
            self.0.subscribe(wake);
        }
    }

    struct Songs(Vec<String>);

    impl Shelf for Songs {
        fn open(&self, _: &Uri, notify: Notify, _: Option<&gravify_api::Offer>) -> Option<Later<ShelfOpen>> {
            let urls = self.0.clone();
            Some(Box::pin(async move {
                let audio = GrowingAudio::in_memory();
                let task = tokio::spawn(fill(Which::Ours, urls, audio.clone())).abort_handle();
                let reader = Reader::growing(Arc::new(Reading(BorrowedGrowing(audio), task)), notify);
                ShelfOpen::Found(reader.into())
            }))
        }
    }

    fn deck(which: Which, urls: Vec<String>, dir: &std::path::Path, tokio: &tokio::runtime::Handle) -> Box<dyn Deck> {
        if which == Which::Ours {
            let output = |feed| (Silent::start(feed), None);
            return Box::new(
                OwnDeck::new(vec![Arc::new(Songs(urls))], tokio.clone(), 0.5, Silent::RATE, output, || {}).unwrap(),
            );
        }
        let hook: LabOpen = Arc::new(move |_: &str, _: bool| {
            let urls = urls.clone();
            Box::pin(async move {
                let audio = GrowingAudio::in_memory();
                tokio::spawn(fill(Which::Borrowed, urls, audio.clone()));
                Ok(LabStream::Growing(u32::MAX, audio))
            })
        });
        let session = AuthSession::from_access_token("made up".into(), None);
        let (cache, wait) = (AudioCache::new(dir, 1 << 30), secs(10.0));
        let files = Arc::new(|_: &str| None);
        let player =
            Player::spawn_lab(session, cache.clone(), "0".repeat(40), files, hook, wait, secs(4.0), secs(300.0));
        Box::new(BorrowedDeck::new(player, cache, 0.5, || {}))
    }

    /// Plays until some seconds after the trouble, and tells what was missing.
    fn listen(which: Which, name: &str, line: Line, body: Arc<Vec<u8>>, tokio: &tokio::runtime::Handle) -> String {
        let trouble: usize = line.ends.iter().map(|(_, after)| after).sum();
        let until = (trouble / SECOND) as u64 * 1000 + 6000;
        let limit = secs(45.0 + line.offline.map_or(0.0, |o| o.1));
        let server = Server::start(line, body.clone());
        let dir = tempfile::tempdir().unwrap();
        let mut deck = deck(which, server.urls(), dir.path(), tokio);
        let item = Item { queued_by: None, uri: Uri::track("a"), uid: "a".into(), from: Origin::Context };
        let began = Instant::now();
        deck.load(&item, None, 0, true);
        let mut first: Option<(Instant, u64)> = None;
        let (mut at, mut moved, mut longest, mut end) = (0, Instant::now(), 0.0f64, "went on".to_owned());
        loop {
            let s = deck.state();
            let now = Instant::now();
            if s.position_ms > at {
                if first.is_some() {
                    longest = longest.max((now - moved).as_secs_f64());
                }
                first.get_or_insert((now, s.position_ms));
                (at, moved) = (s.position_ms, now);
            }
            if s.failures > 0 {
                end = format!(
                    "failed after {:.1} s at {:.1} s of the song",
                    began.elapsed().as_secs_f64(),
                    at as f64 / 1e3
                );
                break;
            }
            if at >= until {
                break;
            }
            if began.elapsed() > limit {
                end = format!(
                    "SILENT for {:.1} s, playing {}, loading {}",
                    moved.elapsed().as_secs_f64(),
                    s.playing,
                    s.loading
                );
                break;
            }
            sleep(secs(0.005));
        }
        let start = first.map_or("never".into(), |(when, _)| format!("{:.2} s", (when - began).as_secs_f64()));
        let missing = first.map_or(0.0, |(when, from)| (moved - when).as_secs_f64() - (at - from) as f64 / 1e3);
        let asked: Vec<String> =
            server.asked().iter().map(|(when, from)| format!("{when:.1} s from {} KiB", from >> 10)).collect();
        format!(
            "{name:44} {which:8?} first sound {start:>7}, missing {:5.2} s, longest gap {longest:5.2} s, {end}; {} requests: {}",
            missing.max(0.0),
            asked.len(),
            asked.join(", ")
        )
    }

    fn cases() -> Vec<(&'static str, Line)> {
        let store = |seconds: usize| seconds * SECOND;
        let once = |end, seconds| Line { ends: vec![(end, store(seconds))], ..Line::default() };
        let offline = |end, seconds, length| Line { offline: Some((end, length)), ..once(end, seconds) };
        vec![
            ("undisturbed", Line::default()),
            ("silent, 3 s in store", once(End::Silent, 3)),
            ("silent, 9 s in store", once(End::Silent, 9)),
            ("silent before the first byte", once(End::Silent, 0)),
            (
                "silent twice, 5 s in store each time",
                Line { ends: vec![(End::Silent, store(5)); 2], ..Line::default() },
            ),
            ("silent twice before the first byte", Line { ends: vec![(End::Silent, 0); 2], ..Line::default() }),
            ("cut, 3 s in store", once(End::Cut, 3)),
            ("offline 5 s, silent, 9 s in store", offline(End::Silent, 9, 5.0)),
            ("offline 5 s, cut, 9 s in store", offline(End::Cut, 9, 5.0)),
            ("offline 20 s, silent, 9 s in store", offline(End::Silent, 9, 20.0)),
            ("offline 20 s, cut, 9 s in store", offline(End::Cut, 9, 20.0)),
            ("offline 60 s, silent, 9 s in store", offline(End::Silent, 9, 60.0)),
            ("offline 60 s, cut, 9 s in store", offline(End::Cut, 9, 60.0)),
            ("offline 60 s, silent, 70 s in store", offline(End::Silent, 70, 60.0)),
            ("offline 60 s, cut, 70 s in store", offline(End::Cut, 70, 60.0)),
        ]
    }

    fn living() -> Vec<(&'static str, usize, Line)> {
        let slow = |mbit: f64| Line { trip: 0.6, rate: mbit * 125_000.0, ..Line::default() };
        vec![
            ("0.1 Mbit/s, 600 ms", 5, slow(0.1)),
            ("0.3 Mbit/s, 600 ms", 15, slow(0.3)),
            ("0.1 Mbit/s, 600 ms, 8 s of thought", 5, Line { think: 8.0, ..slow(0.1) }),
            ("0.3 Mbit/s, 600 ms, 8 s of thought", 15, Line { think: 8.0, ..slow(0.3) }),
            ("fast, 8 s of thought", 15, Line { think: 8.0, ..Line::default() }),
            ("0.3 Mbit/s, stops for 2 s every 40 KB", 10, Line { breaks: Some((40_000, 2.0)), ..slow(0.3) }),
            ("0.3 Mbit/s, stops for 5 s every 100 KB", 10, Line { breaks: Some((100_000, 5.0)), ..slow(0.3) }),
        ]
    }

    fn load(which: Which, name: &str, body: Vec<u8>, line: Line, tokio: &tokio::runtime::Handle) -> String {
        let body = Arc::new(body);
        let server = Server::start(line, body.clone());
        let (to, mut chunks) = mpsc::channel(32);
        let began = Instant::now();
        let ended = tokio.spawn(download(which, server.urls(), to));
        let (mut got, mut first) = (Vec::new(), None);
        while let Some(Chunk::Data(part)) = chunks.blocking_recv() {
            first.get_or_insert(began.elapsed());
            got.extend(part);
        }
        let took = began.elapsed().as_secs_f64();
        let ended = tokio.block_on(ended).unwrap();
        // What is cut off arrives a moment later.
        sleep(secs(0.2));
        let log = server.log.lock().unwrap();
        format!(
            "{name:40} {which:8?} first byte {:5.2} s, last byte {took:6.2} s, {} requests, {:4} KiB sent for {}, same bytes: {}, {ended:?}",
            first.unwrap_or_default().as_secs_f64(),
            log.asked.len(),
            log.sent >> 10,
            body.len() >> 10,
            got == *body
        )
    }

    pub fn main() {
        rustify_core::proxy::choose(rustify_core::proxy::ProxySettings {
            mode: rustify_core::proxy::ProxyMode::Off,
            ..Default::default()
        });
        let what = std::env::args().nth(1).unwrap_or_default();
        let only = std::env::args().nth(2).unwrap_or_default();
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let tokio = runtime.handle();
        let body = Arc::new(song(120));
        std::thread::scope(|scope| {
            let mut running = Vec::new();
            for which in [Which::Borrowed, Which::Ours] {
                match &*what {
                    "play" => {
                        running.extend(cases().into_iter().filter(|c| c.0.contains(&only)).map(|(name, line)| {
                            let body = body.clone();
                            scope.spawn(move || listen(which, name, line, body, tokio))
                        }))
                    }
                    "lines" => running.extend(living().into_iter().filter(|c| c.0.contains(&only)).map(
                        |(name, seconds, line)| scope.spawn(move || load(which, name, song(seconds), line, tokio)),
                    )),
                    _ => eprintln!("play | lines"),
                }
            }
            for one in running {
                println!("  {}", one.join().unwrap());
            }
        });
        // Downloads that nobody waits for any more.
        runtime.shutdown_background();
    }
}
