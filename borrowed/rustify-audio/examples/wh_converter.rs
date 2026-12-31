//! What turning a song into the rate of the device costs and what it does to the sound. All signals are made up, and no
//! output is opened.
//!
//! ```text
//! wh_converter quality                    # response, noise, foldback, impulse, clipping, of the borrowed one and ours
//! wh_converter time <from> <to> <channels> # 3 minutes through the borrowed one, in blocks of 100 ms
//! wh_converter own <from> <to>            # and through ours
//! wh_converter song <file> <to> <times>   # a whole song, decoded, converted, mixed
//! ```

#[path = "../tests/common/mod.rs"]
mod common;
use common::*;
use rustify_audio::{Converter, StreamDecoder, Way};
use std::alloc::{GlobalAlloc, Layout, System};
use std::f64::consts::TAU;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::Arc;
use std::time::Instant;

struct Counted;
static HELD: AtomicUsize = AtomicUsize::new(0);
static MOST: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        MOST.fetch_max(HELD.fetch_add(layout.size(), Relaxed) + layout.size(), Relaxed);
        System.alloc(layout)
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        HELD.fetch_sub(layout.size(), Relaxed);
        System.dealloc(at, layout);
    }
}

#[global_allocator]
static ALLOCATOR: Counted = Counted;

const SECONDS: usize = 180;
const RATES: [u32; 6] = [22_050, 32_000, 44_100, 48_000, 88_200, 96_000];
const OUTPUTS: [u32; 4] = [44_100, 48_000, 96_000, 192_000];

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let number = |i: usize| args[i].parse::<usize>().expect("a number");
    match args.first().map(String::as_str) {
        Some("time") => time(number(1) as u32, number(2) as u32, number(3)),
        Some("own") => time_own(number(1) as u32, number(2) as u32),
        Some("song") => whole(&args[1], number(2) as u32, number(3)),
        _ => quality(),
    }
}

/// One second of something with a bit of everything, 16 bit, again and again.
fn music(rate: u32, channels: usize) -> Vec<f32> {
    let noise = noise(rate as usize);
    (0..rate as usize * channels).map(|i| (i as f32 * 0.03).sin() * 0.4 + noise[i % noise.len()] * 0.3).collect()
}

fn report(what: &str, took: f64, mut blocks: Vec<f64>, frames: usize, extra: String) {
    let first = blocks[0];
    blocks.sort_by(f64::total_cmp);
    let (middle, most) = (blocks[blocks.len() / 2], blocks[blocks.len() - 1]);
    println!(
        "{what}: {:.1} ms, {:.3} % of the time it plays; {frames} frames; blocks: first {first:.3}, middle {middle:.3}, \
         longest {most:.3} ms{extra}",
        took * 1e3,
        took * 100. / SECONDS as f64
    );
}

fn time(from: u32, to: u32, channels: usize) {
    let second = music(from, channels);
    // Mapping 60 MB of a file is not what is measured, so the song is short and begins again.
    const PART: usize = 20;
    let reader = song(from, channels, &second.repeat(PART));
    let held = HELD.load(Relaxed);
    let mut converter = Converter::new(reader, Way::PLAIN, to, channels);
    let mut out = Vec::with_capacity(to as usize / 10 * channels);
    MOST.store(HELD.load(Relaxed), Relaxed);
    let (mut blocks, mut frames, mut took) = (Vec::with_capacity(SECONDS * 11), 0, 0.);
    for _ in 0..SECONDS / PART {
        converter.seek(0, Way::PLAIN);
        let mut over = false;
        while !over {
            out.clear();
            let start = Instant::now();
            over = converter.render(to as usize / 10 * channels, &mut out);
            let block = start.elapsed().as_secs_f64();
            took += block;
            blocks.push(block * 1e3);
            frames += out.len() / channels;
        }
    }
    let kib = (MOST.load(Relaxed) - held) as f64 / 1024.;
    report(
        &format!("borrowed {from} to {to}, {channels} channels"),
        took,
        blocks,
        frames,
        format!("; {kib:.0} KiB at most"),
    );
}

fn time_own(from: u32, to: u32) {
    let second = music(from, 2);
    let mut converter = gravify_audio::resample::Resampler::new(from, to);
    let mut out = Vec::with_capacity(to as usize / 5);
    let (mut blocks, mut frames, mut took) = (Vec::new(), 0, 0.);
    for part in std::iter::repeat_n(&second, SECONDS).flat_map(|s| s.chunks(from as usize / 10 * 2)) {
        out.clear();
        let start = Instant::now();
        converter.push(part, &mut out);
        let block = start.elapsed().as_secs_f64();
        took += block;
        blocks.push(block * 1e3);
        frames += out.len() / 2;
    }
    report(&format!("ours {from} to {to}"), took, blocks, frames, String::new());
}

fn whole(path: &str, to: u32, times: usize) {
    let data = Arc::new(std::fs::read(path).expect("a song"));
    let ext = path.rsplit('.').next().unwrap_or_default();
    let (start, mut frames) = (Instant::now(), 0);
    for _ in 0..times {
        frames += rustify_audio::render_to_rate(StreamDecoder::bytes(data.clone(), ext).expect("a song"), to).len() / 2;
    }
    println!("{frames} frames at {to} in {:.1} ms", start.elapsed().as_secs_f64() * 1e3);
}

/// Both converters after each other, for one pair of rates.
fn each(rates: [u32; 2], show: impl Fn(&dyn Fn(&[f32]) -> Vec<f32>) -> String) -> String {
    let [from, to] = rates;
    format!("{} | {}", show(&|x| borrowed(from, to, 2, x)), show(&|x| own(from, to, x)))
}

fn quality() {
    println!("each: borrowed | ours");
    for rates in [[44_100, 48_000], [48_000, 44_100]] {
        println!(
            "\n{} to {}: gain dB, late in frames, everything else dB below the tone, strongest of it",
            rates[0], rates[1]
        );
        for hz in [20., 50., 100., 1e3, 5e3, 10e3, 12e3, 15e3, 16e3, 17e3, 18e3, 19e3, 19.5e3, 20e3] {
            let line = each(rates, |convert| {
                let (gain, late, rest) = tone(convert, rates, hz, 0.5);
                let input = both(|n| 0.5 * (TAU * hz * n as f64 / f64::from(rates[0])).sin(), rates[0] as usize);
                let out = left(&convert(&input));
                let (spur, at) = strongest(&without(inner(&out), EDGE, rates[1], hz).rest, rates[1]);
                format!("{gain:8.3} {late:7.4} {rest:7.1} {:7.1} at {at:6.0} Hz", spur - db(0.5))
            });
            println!("{hz:6} Hz: {line}");
        }
        println!("sweep:  {}", each(rates, |c| format!("{:.1} dB off", error(c, rates, sweep))));
        println!("hiss:   {}", each(rates, |c| format!("{:.1} dB off", error(c, rates, hiss))));
        println!(
            "18,000 and 18,300 Hz, the rest: {}",
            each(rates, |c| {
                let wave = |n: usize| {
                    [18_000., 18_300.]
                        .map(|hz: f64| (TAU * hz * n as f64 / f64::from(rates[0])).sin())
                        .iter()
                        .sum::<f64>()
                        * 0.25
                };
                let out = left(&c(&both(wave, rates[0] as usize)));
                let (mut x, _) = (inner(&out).to_vec(), ());
                // Each takes a little of the other along, so more than once.
                for _ in 0..4 {
                    x = without(&without(&x, EDGE, rates[1], 18_000.).rest, EDGE, rates[1], 18_300.).rest;
                }
                let (spur, at) = strongest(&x, rates[1]);
                format!("{:.1} dB, strongest {:.1} at {at:.0} Hz", db(rms(&x) * 2f64.sqrt() / 0.25), spur - db(0.25))
            })
        );
        println!(
            "impulse: {}",
            each(rates, |c| {
                let at = rates[0] as usize / 2;
                let out = left(&c(&both(|n| f64::from(u8::from(n == at)), rates[0] as usize)));
                let peak = out.iter().fold(0f64, |a, b| a.max(b.abs()));
                let loud = |limit: f64| {
                    let over: Vec<usize> = (0..out.len()).filter(|&i| db(out[i].abs() / peak) > limit).collect();
                    over[over.len() - 1] - over[0] + 1
                };
                let power: f64 = out.iter().map(|x| x * x).sum();
                let centre = out.iter().enumerate().map(|(i, x)| i as f64 * x * x).sum::<f64>() / power;
                format!(
                    "{} frames over -60 dB, {} over -90, {:.4} frames late",
                    loud(-60.),
                    loud(-90.),
                    centre - rates[1] as f64 / 2.
                )
            })
        );
        println!(
            "silence: {}",
            each(rates, |c| format!("{:?}", c(&vec![0.; 40_000]).iter().fold(0f32, |a, b| a.max(b.abs()))))
        );
        println!(
            "noise:   {}",
            each(rates, |c| {
                let out = left(&c(&noise(rates[0] as usize)));
                format!(
                    "{:.3} dB rms, {:.3} dB peak",
                    db(rms(inner(&out))),
                    db(out.iter().fold(0., |a, b| a.max(b.abs())))
                )
            })
        );
        println!(
            "square at full scale, peak: {}",
            each(rates, |c| {
                let out = c(&both(|n| if n / 50 % 2 == 0 { 1. } else { -1. }, rates[0] as usize));
                format!("{:.4}", out.iter().fold(0f32, |a, b| a.max(b.abs())))
            })
        );
        println!(
            "1 kHz at full scale and 12 dB over it, gain and rest: {}",
            each(rates, |c| {
                [1., 4.]
                    .map(|level| tone(c, rates, 1e3, level))
                    .map(|(gain, _, rest)| format!("{gain:.3} {rest:.1}"))
                    .join(", ")
            })
        );
    }
    println!("\nall rates: the rest behind 1 kHz, behind 0.4 of the lower rate and its gain, what is left of 0.6 of the output");
    for from in RATES {
        for to in OUTPUTS.into_iter().filter(|to| *to != from) {
            let high = 0.4 * f64::from(from.min(to));
            println!(
                "{from:5} to {to:6}: {}",
                each([from, to], |c| {
                    let ((_, _, low), (gain, _, rest)) =
                        (tone(c, [from, to], 1e3, 0.5), tone(c, [from, to], high, 0.5));
                    let folded = 0.6 * f64::from(to);
                    let left = if folded < f64::from(from) / 2. {
                        format!("{:.1}", foldback(c, from, folded))
                    } else {
                        "-".into()
                    };
                    format!("{low:7.1} {rest:7.1} {gain:7.3} {left:>6}")
                })
            );
        }
    }
}
