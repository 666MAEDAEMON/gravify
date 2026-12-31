//! What a changed song costs, in per cent of one core. `cargo run --release -p gravify-pitch --example cost`

use gravify_pitch::{Shifter, Tune, Tuner, Way};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

const SECONDS: usize = 8;

/// Counts what is held.
struct Counted;
static HELD: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        HELD.fetch_add(layout.size(), Relaxed);
        System.alloc(layout)
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        HELD.fetch_sub(layout.size(), Relaxed);
        System.dealloc(at, layout);
    }
}

#[global_allocator]
static ALLOCATOR: Counted = Counted;

fn main() {
    let mut noise = 7u32;
    for rate in [44_100u32, 48_000, 96_000] {
        let song: Vec<f32> = (0..rate as usize * 2 * SECONDS)
            .map(|i| {
                noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (i as f32 * 0.03).sin() * 0.4 + (noise as f32 / u32::MAX as f32 - 0.5) * 0.3
            })
            .collect();
        for (semitones, tempo) in [
            (1, 1.0),
            (-3, 1.0),
            (0, 0.85),
            (0, 1.15),
            (12, 1.0),
            (-12, 1.0),
            (0, 0.5),
            (0, 2.0),
            (12, 0.5),
            (12, 2.0),
            (-12, 2.0),
        ] {
            let mut shifter = Shifter::new(Tune { semitones, tempo, ..Tune::NEUTRAL }, rate, rate);
            let (mut out, mut slowest) = (Vec::new(), 0.0f64);
            let start = Instant::now();
            for part in song.chunks(2 * 1152) {
                let before = Instant::now();
                out.clear();
                shifter.push(part, &mut out);
                slowest = slowest.max(before.elapsed().as_secs_f64());
            }
            // Of the time in which it is heard.
            let part = start.elapsed().as_secs_f64() / (SECONDS as f64 / f64::from(tempo));
            println!(
                "{rate} Hz {semitones:+} x{tempo}: {:.2} %, a packet at most {:.2} ms",
                part * 100.0,
                slowest * 1000.0
            );
        }
    }
    // Numbers so small that a processor may take its time over them.
    let faint: Vec<f32> = (0..44_100 * 2 * SECONDS).map(|i| (i as f32 * 0.03).sin() * 1e-39).collect();
    let mut shifter = Shifter::new(Tune { semitones: 1, ..Tune::NEUTRAL }, 44_100, 44_100);
    let (mut out, start) = (Vec::new(), Instant::now());
    faint.chunks(2 * 1152).for_each(|part| shifter.push(part, &mut out));
    println!("next to silence: {:.2} %", start.elapsed().as_secs_f64() / SECONDS as f64 * 100.0);
    // A change while a song plays: what has to be thrown away first, and then 0.15 s that go over into the old sound.
    let mut noise = 7u32;
    let song: Vec<f32> = (0..44_100 * 2 * 4)
        .map(|_| {
            noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            noise as f32 / u32::MAX as f32 - 0.5
        })
        .collect();
    for (semitones, tempo) in [(1, 1.0), (-3, 1.0), (0, 0.85), (0, 1.25), (12, 0.5), (-12, 2.0)] {
        let way = Way::Music(Tune { semitones, tempo, ..Tune::NEUTRAL });
        let need = ((way.lead() / way.speed() + 0.15) * 44_100.0) as usize * 2;
        let mut best = f64::MAX;
        let mut used = 0;
        for _ in 0..10 {
            let (start, mut out) = (Instant::now(), Vec::new());
            let mut tuner = Tuner::new(way, 2, 44_100);
            used = song
                .chunks(2 * 1152)
                .take_while(|part| {
                    tuner.push(part, &mut out);
                    out.len() < need
                })
                .count();
            best = best.min(start.elapsed().as_secs_f64());
        }
        println!(
            "heard after a change to {semitones:+} x{tempo}: {:.1} ms, from {:.2} s of the song",
            best * 1000.0,
            used as f64 * 1152.0 / 44_100.0
        );
    }
    for (rate, semitones, tempo) in [(44_100, 1, 1.0), (44_100, 12, 0.5), (44_100, -12, 2.0), (96_000, 1, 1.0)] {
        let before = HELD.load(Relaxed);
        let mut out = Vec::with_capacity(1 << 20);
        let mut tuner = Tuner::new(Way::Music(Tune { semitones, tempo, ..Tune::NEUTRAL }), 2, rate);
        for part in song.chunks(2 * 1152) {
            out.clear();
            tuner.push(part, &mut out);
        }
        let held = HELD.load(Relaxed) - before - out.capacity() * 4;
        println!("memory at {rate} Hz {semitones:+} x{tempo}: {:.2} MB", held as f64 / 1e6);
    }
}
