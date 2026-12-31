//! Numbers for `docs/spec/audio.md`: how long decoding takes, and what a playing song needs. Makes no sound.
//!
//! `measure decode <files>`, or `measure play <seconds> <file>` with the file on a server in this process and a cache
//! in a temporary directory. `measure effects` is the same with normalization, mono, equalizer and a crossfade of
//! 12 s. `measure transition <parts> <file>` goes from the song into itself and also tells how long the output takes for
//! its blocks. The parts are `fade`, or besides it `tempo`, `reverb`, `phrase` or `all`. Only generated songs, please.

use gravify_audio::ring::Feed;
use gravify_audio::stream::{Addresses, Later, Remote, Tuning};
use gravify_audio::transition::{Curve, Effect, Lane, Phrase, Room};
use gravify_audio::{
    Cache, Decoder, Handover, Level, Output, Player, Reader, Request, Silent, Sound, Step, Transition,
};
use std::alloc::{GlobalAlloc, Layout, System};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct Counting;

static LIVE: AtomicUsize = AtomicUsize::new(0);
static MOST: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let live = LIVE.fetch_add(l.size(), Relaxed) + l.size();
        MOST.fetch_max(live, Relaxed);
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        LIVE.fetch_sub(l.size(), Relaxed);
        System.dealloc(p, l)
    }
}

#[global_allocator]
static HEAP: Counting = Counting;

#[cfg(windows)]
fn cpu_time() -> Duration {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> isize;
        fn GetProcessTimes(p: isize, a: *mut u64, b: *mut u64, kernel: *mut u64, user: *mut u64) -> i32;
    }
    let (mut a, mut b, mut kernel, mut user) = (0, 0, 0, 0);
    unsafe { GetProcessTimes(GetCurrentProcess(), &mut a, &mut b, &mut kernel, &mut user) };
    Duration::from_nanos((kernel + user) * 100)
}

#[cfg(not(windows))]
fn cpu_time() -> Duration {
    Duration::ZERO
}

fn kib(bytes: usize) -> usize {
    bytes / 1024
}

fn decode(path: &str) {
    let data: Arc<[u8]> = std::fs::read(path).unwrap().into();
    let mut best = Duration::MAX;
    let mut seconds = 0.0;
    for _ in 0..5 {
        let mut d = Decoder::open(&Reader::memory(data.clone())).unwrap().unwrap();
        let (began, mut out, mut frames) = (Instant::now(), Vec::new(), 0);
        while d.next(&mut out) == Step::Done {
            frames += out.len() / 2;
            out.clear();
        }
        best = best.min(began.elapsed());
        seconds = frames as f64 / f64::from(d.rate());
    }
    let mut d = Decoder::open(&Reader::memory(data)).unwrap().unwrap();
    let mut out = Vec::new();
    let began = Instant::now();
    for i in 0..200u64 {
        assert_eq!(d.seek((i * 7919 % 200) * (seconds * f64::from(d.rate())) as u64 / 200), Step::Done);
        out.clear();
        d.next(&mut out);
    }
    let name = std::path::Path::new(path).file_name().unwrap().to_string_lossy().into_owned();
    let cores = std::thread::available_parallelism().map_or(1, usize::from) as f64;
    let share = best.as_secs_f64() / seconds * 100.0;
    println!(
        "{name:16} {seconds:6.1} s in {best:7.1?}, {:5.0} times as fast, {share:.3} % of a core, {:.4} % of the PC, a jump {:.0?}",
        seconds / best.as_secs_f64(),
        share / cores,
        began.elapsed() / 200
    );
}

fn serve(data: Vec<u8>) -> String {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", server.local_addr().unwrap());
    std::thread::spawn(move || {
        for mut socket in server.incoming().flatten() {
            let (mut head, mut byte) = (Vec::new(), [0]);
            while !head.ends_with(b"\r\n\r\n") && socket.read(&mut byte).is_ok_and(|n| n > 0) {
                head.push(byte[0]);
            }
            let head = String::from_utf8_lossy(&head).to_lowercase();
            let Some(range) = head.split("range: bytes=").nth(1).and_then(|r| r.split("\r\n").next()) else { continue };
            let (from, to) = range.split_once('-').unwrap();
            let (from, to) = (from.parse::<usize>().unwrap(), to.parse::<usize>().unwrap().min(data.len() - 1));
            let head = format!(
                "HTTP/1.1 206 OK\r\ncontent-range: bytes {from}-{to}/{}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                data.len(),
                to + 1 - from
            );
            let _ = socket.write_all(head.as_bytes()).and_then(|()| socket.write_all(&data[from..=to]));
        }
    });
    url
}

fn play(seconds: u64, path: &str, effects: bool) {
    let url = serve(std::fs::read(path).unwrap());
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let dir = std::env::temp_dir().join(format!("gravify-measure-{}", std::process::id()));
    let cache = Cache::new(&dir, 1 << 30).unwrap();
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let open = Arc::new(move |notify| -> Later<_> {
        let urls = vec![url.clone()];
        let locate = Arc::new(move || -> Later<_> {
            let urls = urls.clone();
            Box::pin(async move { Ok(Addresses { urls, good_for: None }) })
        });
        let (http, cache, tuning) = (http.clone(), Some(cache.clone()), Tuning::default());
        let remote = Remote { name: "song".into(), locate, cipher: None, http, cache, tuning };
        Box::pin(async move { Ok(remote.open(notify, &tokio::runtime::Handle::current()).into()) })
    });
    let base = LIVE.load(Relaxed);
    MOST.store(base, Relaxed);
    let player = Player::start(runtime.handle().clone(), Silent::RATE, 1.0, Silent::start, Arc::new(|| {})).unwrap();
    if effects {
        player.set_sound(Sound {
            normalize: Some(Level::Loud),
            mono: true,
            equalizer: Some([5.0, 3.0, -2.0, 1.0, 4.0, 6.0]),
            crossfade: Duration::from_secs(12),
            gapless: true,
        });
    }
    let asked = Instant::now();
    let next =
        Request { id: "b".into(), title: None, duration: None, spoken: false, costly: false, open: open.clone() };
    let request = Request { id: "a".into(), title: None, duration: None, spoken: false, costly: false, open };
    player.load(request.clone(), Duration::ZERO, true);
    while player.state().position.is_zero() {
        std::thread::sleep(Duration::from_millis(1));
    }
    println!("starts after {:.0?}", asked.elapsed());
    let report = |what: &str, seconds: u64| {
        let (cpu, turns, began) = (cpu_time(), player.turns(), Instant::now());
        let mut sum = 0;
        for _ in 0..seconds * 10 {
            std::thread::sleep(Duration::from_millis(100));
            sum += LIVE.load(Relaxed) - base;
        }
        let share = (cpu_time() - cpu).as_secs_f64() / began.elapsed().as_secs_f64() * 100.0;
        let cores = std::thread::available_parallelism().map_or(1, usize::from) as f64;
        println!(
            "{what}: {share:.3} % of a core, {:.4} % of the PC, decoder woke up {} times in {seconds} s, heap {} KiB",
            share / cores,
            player.turns() - turns,
            kib(sum / (seconds as usize * 10))
        );
    };
    report("while it loads", 5);
    println!("the most so far: {} KiB", kib(MOST.load(Relaxed) - base));
    std::thread::sleep(Duration::from_secs(10));
    report("playing", seconds);
    player.pause();
    std::thread::sleep(Duration::from_millis(500));
    report("paused", 5);
    MOST.store(0, Relaxed);
    player.load(request, player.state().duration - Duration::from_secs(20), true);
    player.follow(Some(next));
    std::thread::sleep(Duration::from_secs(2));
    report("with the next song ready", 5);
    println!("the most from then on: {} KiB", kib(MOST.load(Relaxed) - base));
    drop(player);
    drop(runtime);
    let _ = std::fs::remove_dir_all(dir);
}

/// Cycles of the processor that this thread has used. Other programs do not count, unlike with a clock.
#[cfg(windows)]
fn cycles() -> u64 {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentThread() -> isize;
        fn QueryThreadCycleTime(thread: isize, cycles: *mut u64) -> i32;
    }
    let mut n = 0;
    unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut n) };
    n
}

#[cfg(not(windows))]
fn cycles() -> u64 {
    0
}

/// Takes 10 ms every 10 ms like a device, and notes how long each block took: by the clock, and of its own time.
struct Timed(Arc<AtomicBool>);

type Times = Arc<Mutex<Vec<[Duration; 2]>>>;

impl Timed {
    fn start(mut feed: Feed, times: Times) -> Box<dyn Output> {
        let stop = Arc::new(AtomicBool::new(false));
        let (stopped, began) = (stop.clone(), Instant::now());
        std::thread::spawn(move || {
            let (mut block, mut n) = ([0.0; 882], 0);
            // The best of a few tries, so that no other program is in between.
            let speed = (0..20).map(|_| {
                let (from, at) = (cycles(), Instant::now());
                while at.elapsed() < Duration::from_millis(2) {}
                (cycles() - from) as f64 / at.elapsed().as_secs_f64()
            });
            let speed = speed.fold(1.0, f64::max);
            while !stopped.load(Relaxed) {
                let (asked, used) = (Instant::now(), cycles());
                std::hint::black_box(feed.fill(&mut block));
                let own = Duration::from_secs_f64((cycles() - used) as f64 / speed);
                times.lock().unwrap().push([asked.elapsed(), own]);
                n += 1;
                std::thread::sleep((Duration::from_millis(10) * n).saturating_sub(began.elapsed()));
            }
        });
        Box::new(Self(stop))
    }
}

impl Output for Timed {
    fn wake(&self) {}
}

impl Drop for Timed {
    fn drop(&mut self) {
        self.0.store(true, Relaxed);
    }
}

fn transition(path: &str, parts: &str) {
    const LEAVE: f64 = 12.0;
    const LENGTH: f64 = 10.0;
    let data: Arc<[u8]> = std::fs::read(path).unwrap().into();
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let request = |id: &str| {
        let data = data.clone();
        let open = Arc::new(move |_| -> Later<_> {
            let reader = Reader::memory(data.clone());
            Box::pin(async move { Ok(reader.into()) })
        });
        Request { id: id.into(), title: None, duration: None, spoken: false, costly: false, open }
    };
    let secs = Duration::from_secs_f64;
    let line = |a: f32, b: f32| Curve::new([(0.0, a), (1.0, b)]).unwrap();
    let lane = |from: f32, to: f32| Lane {
        volume: line(from, to),
        low: line(from, to),
        mid: line(from, to),
        high: line(from, to),
        high_pass: line(to, from),
        low_pass: line(to, from),
    };
    let (leave, length) = (secs(LEAVE), secs(LENGTH));
    let full = Transition {
        old: lane(1.0, 0.0),
        new: lane(0.0, 1.0),
        effect: Some(Effect { room: Room::Reverb, level: 0.5, send: line(0.0, 1.0), rings: true }),
        noise: Some(line(0.0, 1.0)),
        phrase: Some(Phrase { every: secs(2.0), halves: true }),
        pace: Some(1.04),
        ..Transition::new(leave, secs(1.0), length)
    };
    let fade = Transition::new(leave, secs(1.0), length);
    let plan = match parts {
        "tempo" => Transition { pace: full.pace, ..fade },
        "reverb" => Transition { effect: full.effect, ..fade },
        "phrase" => Transition { phrase: full.phrase, ..fade },
        "all" => full,
        _ => fade,
    };
    let times: Times = Arc::new(Mutex::new(Vec::with_capacity(1 << 16)));
    let base = LIVE.load(Relaxed);
    let output = |feed| Timed::start(feed, times.clone());
    let player = Player::start(runtime.handle().clone(), Silent::RATE, 1.0, output, Arc::new(|| {})).unwrap();
    player.load(request("a"), Duration::ZERO, true);
    player.follow_with(Some(request("b")), Handover::Mixed(Arc::new(plan)));
    let began = Instant::now();
    // The decoder works about a second ahead, and the glide takes four.
    for (what, from, to) in [
        ("before", 5.0, LEAVE - 2.0),
        ("both songs", LEAVE, LEAVE + LENGTH - 2.0),
        ("gliding", LEAVE + LENGTH + 0.5, LEAVE + LENGTH + 3.5),
        ("afterwards", LEAVE + LENGTH + 7.0, LEAVE + LENGTH + 17.0),
    ] {
        std::thread::sleep(secs(from).saturating_sub(began.elapsed()));
        times.lock().unwrap().clear();
        MOST.store(0, Relaxed);
        let cpu = cpu_time();
        std::thread::sleep(secs(to).saturating_sub(began.elapsed()));
        let share = (cpu_time() - cpu).as_secs_f64() / (to - from) * 100.0;
        let blocks = times.lock().unwrap().clone();
        let [clock, own] = [0, 1].map(|i| {
            let mut all: Vec<Duration> = blocks.iter().map(|b| b[i]).collect();
            all.sort();
            [all.len() / 2, all.len() * 99 / 100, all.len() - 1].map(|n| all[n])
        });
        println!(
            "{what:10} {share:.2} % of a core, heap {} KiB, at most {} KiB; a block of 10 ms (middle, 99 of 100, longest) takes \
             {own:.1?} of its thread and {clock:.1?} by the clock; song {}",
            kib(LIVE.load(Relaxed) - base),
            kib(MOST.load(Relaxed) - base),
            player.state().starts
        );
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["decode", ref files @ ..] => files.iter().for_each(|f| decode(f)),
        ["play", seconds, file] => play(seconds.parse().unwrap(), file, false),
        ["effects", seconds, file] => play(seconds.parse().unwrap(), file, true),
        ["transition", parts, file] => transition(file, parts),
        _ => eprintln!("measure decode <files> | (play | effects) <seconds> <file> | transition <parts> <file>"),
    }
}
