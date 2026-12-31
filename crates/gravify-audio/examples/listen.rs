//! What gravify finds in files: `listen <list of files>`, one path in a line, `threads=4` for more at once. Prints a line
//! for each, in the order of the list: tempo, key (0 for C, and whether it is minor), seconds of sound, and the
//! milliseconds it took, with the decoder and without it. Only reads, and makes no sound.

use gravify_audio::{Decoder, Reader, Step};
use gravify_beat::song::Listener;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant};

fn one(path: &str) -> Option<String> {
    let began = Instant::now();
    let file = Reader::file(path).ok()?;
    let mut decoder = Decoder::open(&file).ok()??;
    let (mut listener, mut out, mut frames) = (Listener::new(decoder.rate(), 2), Vec::new(), 0);
    let mut own = Duration::ZERO;
    while decoder.next(&mut out) == Step::Done {
        frames += out.len() / 2;
        let now = Instant::now();
        listener.push(&out);
        own += now.elapsed();
        out.clear();
    }
    let now = Instant::now();
    let song = listener.finish();
    own += now.elapsed();
    let bpm = song.bpm.map_or("null".into(), |bpm| format!("{bpm:.3}"));
    let key = song.key.map_or("null".into(), |(root, minor)| format!("[{root},{minor}]"));
    let (seconds, ms) = (frames as f64 / f64::from(decoder.rate()), began.elapsed().as_millis());
    Some(format!("{{\"bpm\":{bpm},\"key\":{key},\"seconds\":{seconds:.1},\"ms\":{ms},\"own_ms\":{}}}", own.as_millis()))
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let threads = args.iter().find_map(|a| a.strip_prefix("threads=")?.parse().ok()).unwrap_or(1);
    let list = std::fs::read_to_string(args.get(1).expect("a list of files")).expect("a list of files");
    let paths: Vec<&str> = list.lines().collect();
    let (next, done) = (AtomicUsize::new(0), Mutex::new(vec![None; paths.len()]));
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| loop {
                let at = next.fetch_add(1, Relaxed);
                let Some(path) = paths.get(at) else { return };
                let line = one(path);
                done.lock().expect("no thread stops")[at] = line;
            });
        }
    });
    for line in done.into_inner().expect("no thread stops") {
        println!("{}", line.unwrap_or("null".into()));
    }
}
