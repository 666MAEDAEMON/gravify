//! A file that comes from a server which does not always behave.

mod common;

use common::{cache, counted, data, encrypt, error, invented, remote, sweep, wav, Asked, Reply, Server, FRAMES};
use gravify_audio::cache::PIECE;
use gravify_audio::stream::{Addresses, Remote};
use gravify_audio::{Cache, Decoder, Reader, Step};
use std::io::{ErrorKind, Read, Seek, SeekFrom};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const PATIENCE: Duration = Duration::from_secs(20);

fn noise(n: usize) -> Vec<u8> {
    let mut x = 1u32;
    let next = |_| {
        x = x.wrapping_mul(1664525).wrapping_add(1013904223);
        (x >> 24) as u8
    };
    (0..n).map(next).collect()
}

/// Reads as the player does: when nothing is there it waits until it is told.
struct Patient {
    reader: Reader,
    told: Receiver<()>,
}

impl Patient {
    fn open(remote: Remote) -> Self {
        let (tx, told) = channel();
        let tx = Mutex::new(tx);
        let notify = Arc::new(move || {
            let _ = tx.lock().unwrap().send(());
        });
        Self { reader: remote.open(notify, &tokio::runtime::Handle::current()), told }
    }

    fn wait(&self) {
        self.told.recv_timeout(PATIENCE).expect("nobody told that there is more");
    }

    fn read(&mut self, at: usize, n: usize) -> Result<Vec<u8>, String> {
        let mut out = vec![0; n];
        let mut done = 0;
        self.reader.seek(SeekFrom::Start(at as u64)).unwrap();
        while done < n {
            match self.reader.read(&mut out[done..]) {
                Ok(0) => break,
                Ok(n) => done += n,
                Err(e) if e.kind() == ErrorKind::WouldBlock => self.wait(),
                Err(e) => return Err(e.to_string()),
            }
        }
        out.truncate(done);
        Ok(out)
    }

    fn decoder(&self) -> Decoder {
        loop {
            match Decoder::open(&self.reader).unwrap() {
                Some(d) => return d,
                None => self.wait(),
            }
        }
    }

    fn rest(&self, d: &mut Decoder) -> Vec<f32> {
        let mut out = Vec::new();
        loop {
            match d.next(&mut out) {
                Step::Done => {}
                Step::Dry => self.wait(),
                Step::End => return out,
                Step::Failed(e) => panic!("{e}"),
            }
        }
    }
}

async fn until(what: &str, done: impl Fn() -> bool) {
    let began = Instant::now();
    while !done() {
        assert!(began.elapsed() < PATIENCE, "{what}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

fn files(dir: &tempfile::TempDir) -> Vec<String> {
    let names = std::fs::read_dir(dir.path()).unwrap().flatten();
    names.map(|e| e.file_name().into_string().unwrap()).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn every_format_plays_while_it_is_loaded() {
    for name in ["sweep.ogg", "sweep.mp3", "vbr.mp3", "sweep.m4a", "sweep.flac"] {
        let dir = tempfile::tempdir().unwrap();
        let server = Server::start(encrypt(&data(name)), |_, _| Reply::Slow(20_000)).await;
        let file = Remote { cipher: Some(invented()), cache: cache(&dir), ..server.remote(&["a"]) };
        let p = Patient::open(file);
        let mut d = p.decoder();
        let whole = p.rest(&mut d);
        assert_eq!((whole.len(), d.total()), (FRAMES * 2, Some(FRAMES as u64)), "{name}");
        assert!(error(&whole[10_000..], 5000) < 0.03, "{name}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_jump_goes_there_at_once() {
    let samples: Vec<i16> = (0..FRAMES * 6).flat_map(|i| sweep(i % FRAMES).map(|s| (s * 32767.0) as i16)).collect();
    let song = wav(44100, &samples);
    // It takes 9 seconds to load all of it.
    let server = Server::start(song.clone(), |_, _| Reply::Slow(20_000)).await;
    let p = Patient::open(server.remote(&["a"]));
    let mut d = p.decoder();
    let began = Instant::now();
    let at = FRAMES * 5 + 1234;
    while d.seek(at as u64) == Step::Dry {
        p.wait();
    }
    let mut got = Vec::new();
    while got.is_empty() {
        if d.next(&mut got) == Step::Dry {
            p.wait();
        }
    }
    assert!(began.elapsed() < Duration::from_millis(4500), "{:?}", began.elapsed());
    assert!(error(&got, 1234) < 0.001);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_next_seconds_come_first_and_the_rest_in_larger_parts() {
    let dir = tempfile::tempdir().unwrap();
    let song = noise(PIECE * 12 + 77);
    let server = Server::start(song.clone(), |_, _| Reply::Range).await;
    let mut p = Patient::open(Remote { cache: cache(&dir), ..server.remote(&["a"]) });
    assert_eq!(p.read(0, 10).unwrap(), song[..10]);
    until("the whole file is kept", || files(&dir) == ["song"]).await;
    let asked: Vec<_> = server.asked.lock().unwrap().iter().map(|a| (a.from / PIECE, a.to / PIECE)).collect();
    assert_eq!(asked, [(0, 2), (3, 6), (7, 10), (11, 12)]);
    assert_eq!(p.read(0, song.len() + 5).unwrap(), song);
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_disk_only_the_next_seconds_are_loaded() {
    let song = noise(PIECE * 40);
    let server = Server::start(song.clone(), |_, _| Reply::Range).await;
    let mut p = Patient::open(server.remote(&["a"]));
    p.read(0, 10).unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let furthest = server.asked.lock().unwrap().iter().map(|a| a.to).max().unwrap();
    assert!(furthest < PIECE * 5, "{furthest}");
    assert_eq!(p.read(0, song.len()).unwrap(), song, "and it goes on with the reader");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_broken_connection_is_picked_up_again() {
    let song = noise(PIECE * 5);
    let reply = |n: usize, _: &Asked| if n.is_multiple_of(2) { Reply::Cut(PIECE + 1000) } else { Reply::Range };
    let server = Server::start(song.clone(), reply).await;
    let mut p = Patient::open(server.remote(&["a"]));
    assert_eq!(p.read(0, song.len()).unwrap(), song);
    let asked = server.asked.lock().unwrap();
    assert_eq!(asked[1].from, PIECE, "what is there is not loaded again");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_silent_server_is_left_for_the_next_address() {
    let song = noise(1000);
    let reply = |_: usize, a: &Asked| if a.path == "/bad" { Reply::Silence } else { Reply::Range };
    let server = Server::start(song.clone(), reply).await;
    let mut p = Patient::open(server.remote(&["bad", "good"]));
    assert_eq!(p.read(0, 1000).unwrap(), song);
}

#[tokio::test(flavor = "multi_thread")]
async fn refused_addresses_are_replaced() {
    let song = noise(PIECE * 9);
    let reply = |_: usize, a: &Asked| {
        // Each address is good for one request.
        static USED: Mutex<Vec<String>> = Mutex::new(Vec::new());
        let mut used = USED.lock().unwrap();
        let old = used.contains(&a.path);
        used.push(a.path.clone());
        if old {
            Reply::Status(403)
        } else {
            Reply::Range
        }
    };
    let server = Server::start(song.clone(), reply).await;
    let (url, number) = (server.url.clone(), Arc::new(Mutex::new(0)));
    let locate = move || {
        let mut n = number.lock().unwrap();
        *n += 1;
        let urls = vec![format!("{url}/{n}")];
        let answer = Addresses { urls, good_for: None };
        Box::pin(async move { Ok(answer) }) as gravify_audio::stream::Later<_>
    };
    let mut p = Patient::open(Remote { locate: Arc::new(locate), ..remote(vec![]) });
    assert_eq!(p.read(0, song.len()).unwrap(), song);
}

#[tokio::test(flavor = "multi_thread")]
async fn addresses_that_ended_are_not_used() {
    let song = noise(PIECE * 9);
    let server = Server::start(song.clone(), |_, _| Reply::Range).await;
    let mut file = server.remote(&["a"]);
    let url = format!("{}/a", server.url);
    file.locate = Arc::new(move || {
        let urls = vec![url.clone()];
        Box::pin(async move { Ok(Addresses { urls, good_for: Some(Duration::ZERO) }) })
    });
    let count = counted(&mut file);
    let mut p = Patient::open(file);
    p.read(0, song.len()).unwrap();
    assert_eq!(count.load(Ordering::SeqCst), server.count(), "new ones for every request");
}

#[tokio::test(flavor = "multi_thread")]
async fn it_gives_up_when_nothing_helps() {
    for (reply, asked) in [(Reply::Status(404), 2), (Reply::Status(500), 6), (Reply::Cut(5), 6)] {
        let server = Server::start(noise(1000), move |_, _| reply.clone()).await;
        let mut p = Patient::open(server.remote(&["a"]));
        assert!(p.read(100, 10).is_err());
        assert_eq!(server.count(), asked);
    }
    let mut p = Patient::open(remote(vec!["http://127.0.0.1:1/secret".into()]));
    let error = p.read(0, 10).unwrap_err();
    assert!(!error.contains("secret"), "addresses may hold signatures: {error}");
    let mut p = Patient::open(remote(vec![]));
    assert!(p.read(0, 10).is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_without_ranges_sends_all_of_it() {
    let dir = tempfile::tempdir().unwrap();
    let song = noise(PIECE * 11 + 5);
    let server = Server::start(song.clone(), |_, _| Reply::Whole).await;
    let mut p = Patient::open(Remote { cache: cache(&dir), ..server.remote(&["a"]) });
    assert_eq!(p.read(PIECE * 10, PIECE).unwrap(), song[PIECE * 10..PIECE * 11]);
    assert_eq!(p.read(0, song.len()).unwrap(), song);
    assert_eq!(server.count(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_kept_file_needs_no_server_and_is_encrypted_on_the_disk() {
    let dir = tempfile::tempdir().unwrap();
    let song = data("sweep.ogg");
    let secret = encrypt(&song);
    let server = Server::start(secret.clone(), |_, _| Reply::Range).await;
    let file = || Remote { cipher: Some(invented()), cache: cache(&dir), ..server.remote(&["a"]) };
    let mut p = Patient::open(file());
    assert_eq!(p.read(0, song.len()).unwrap(), song);
    until("it is kept", || files(&dir) == ["song"]).await;
    drop(p);
    let raw = std::fs::read(dir.path().join("song")).unwrap();
    assert_eq!(raw[..secret.len()], secret);

    let before = server.count();
    let mut p = Patient::open(file());
    assert_eq!(p.read(5000, 5000).unwrap(), song[5000..10_000]);
    assert_eq!(server.count(), before);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_damaged_file_is_loaded_again() {
    let dir = tempfile::tempdir().unwrap();
    let song = noise(PIECE * 6);
    let server = Server::start(song.clone(), |_, _| Reply::Range).await;
    let file = || Remote { cache: cache(&dir), ..server.remote(&["a"]) };
    let mut p = Patient::open(file());
    p.read(0, song.len()).unwrap();
    until("it is kept", || files(&dir) == ["song"]).await;
    drop(p);
    let path = dir.path().join("song");
    let mut raw = std::fs::read(&path).unwrap();
    raw[PIECE * 4 + 9] ^= 0x10;
    std::fs::write(&path, raw).unwrap();
    let before = server.count();
    let mut p = Patient::open(file());
    assert_eq!(p.read(0, song.len()).unwrap(), song);
    assert_eq!(server.count(), before + 1, "only the piece that is damaged");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_song_that_is_left_stops_loading_and_leaves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(noise(PIECE * 50), |_, _| Reply::Slow(2000)).await;
    let mut p = Patient::open(Remote { cache: cache(&dir), ..server.remote(&["a"]) });
    p.read(0, 10).unwrap();
    assert_eq!(files(&dir).len(), 1);
    drop(p);
    until("the unfinished file is gone", || files(&dir).is_empty()).await;
    let asked = server.count();
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(server.count(), asked);
}

#[tokio::test(flavor = "multi_thread")]
async fn two_readers_of_one_song_do_not_disturb_each_other() {
    let dir = tempfile::tempdir().unwrap();
    let song = noise(PIECE * 6);
    let server = Server::start(song.clone(), |_, _| Reply::Range).await;
    let file = || Remote { cache: Some(Cache::new(dir.path(), 1 << 30).unwrap()), ..server.remote(&["a"]) };
    let (first, second) = (file(), file());
    let (mut a, mut b) = (Patient::open(first), Patient::open(second));
    assert_eq!(a.read(0, song.len()).unwrap(), song);
    assert_eq!(b.read(0, song.len()).unwrap(), song);
}
