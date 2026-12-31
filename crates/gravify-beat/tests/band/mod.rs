//! A band that plays invented patterns, so that the right nods are known exactly.
#![allow(dead_code)]

use std::f32::consts::TAU;

pub const RATE: u32 = 44_100;

/// A song and what a person would do to it. That was written down before anything was tuned.
pub struct Song {
    pub name: &'static str,
    pub sound: Vec<f32>,
    /// Where a person nods, and where a beat is at all.
    pub nods: Vec<f64>,
    pub beats: Vec<f64>,
    /// The part without drums.
    pub pause: Option<(f64, f64)>,
}

struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as f32 / (1 << 23) as f32 - 1.0
    }
}

thread_local! {
    static SEED: std::cell::Cell<u32> = const { std::cell::Cell::new(99) };
}

pub struct Band {
    sound: Vec<f32>,
    noise: Noise,
    /// Milliseconds that a drummer is off at most.
    loose: f32,
}

impl Band {
    pub fn new(seconds: f64) -> Self {
        Self { sound: vec![0.0; (seconds * f64::from(RATE)) as usize], noise: Noise(SEED.get()), loose: 0.0 }
    }

    fn add(&mut self, at: f64, seconds: f32, mut wave: impl FnMut(f32, &mut Noise) -> f32) {
        let off = self.noise.next() * self.loose / 1000.0;
        let from = ((at + f64::from(off)).max(0.0) * f64::from(RATE)) as usize;
        let to = self.sound.len().min(from + (seconds * RATE as f32) as usize);
        for i in from..to {
            self.sound[i] += wave((i - from) as f32 / RATE as f32, &mut self.noise);
        }
    }

    pub fn kick(&mut self, at: f64, loud: f32) {
        self.add(at, 0.35, |t, n| {
            let turn = TAU * (48.0 * t + 1.6 * (1.0 - (-t / 0.025).exp()));
            loud * (turn.sin() * (-t / 0.11).exp() * 0.8 + n.next() * (-t / 0.004).exp() * 0.12)
        });
    }

    pub fn snare(&mut self, at: f64, loud: f32) {
        let mut before = 0.0;
        self.add(at, 0.25, |t, n| {
            let x = n.next();
            let hiss = x - before;
            before = x;
            loud * ((TAU * 192.0 * t).sin() * (-t / 0.05).exp() * 0.35 + (0.25 * hiss + 0.15 * x) * (-t / 0.08).exp())
        });
    }

    pub fn hat(&mut self, at: f64, loud: f32, long: f32) {
        let mut before = [0.0; 2];
        self.add(at, long * 6.0, |t, n| {
            let x = n.next();
            let y = x - 2.0 * before[0] + before[1];
            before = [x, before[0]];
            loud * 0.09 * y * (-t / long).exp()
        });
    }

    pub fn bass(&mut self, at: f64, hz: f32, seconds: f32, loud: f32) {
        self.add(at, seconds, |t, _| {
            let edge = (t / 0.006).min(1.0) * ((seconds - t) / 0.02).clamp(0.0, 1.0);
            let turn = TAU * hz * t;
            loud * edge * 0.4 * (turn.sin() + 0.4 * (2.0 * turn).sin() + 0.25 * (3.0 * turn).sin())
        });
    }

    /// A chord that comes and goes slowly.
    pub fn pad(&mut self, at: f64, root: f32, seconds: f32, loud: f32) {
        for (n, by) in [1.0, 1.26, 1.5, 2.0].into_iter().enumerate() {
            let hz = root * by * (1.0 + 0.002 * n as f32);
            self.add(at, seconds, |t, _| {
                let edge = (t / 0.7).min(1.0) * ((seconds - t) / 0.7).clamp(0.0, 1.0);
                let turn = TAU * hz * t;
                loud * edge * 0.07 * (turn.sin() + 0.5 * (2.0 * turn).sin() + 0.33 * (3.0 * turn).sin())
            });
        }
    }

    /// A loud guitar that is struck.
    pub fn guitar(&mut self, at: f64, root: f32, seconds: f32, loud: f32) {
        self.add(at, seconds, |t, n| {
            let edge = (t / 0.004).min(1.0) * ((seconds - t) / 0.03).clamp(0.0, 1.0);
            let turn = TAU * root * t;
            let sum = turn.sin() + (1.5 * turn).sin() + (2.0 * turn).sin() + 0.1 * n.next();
            loud * edge * 0.22 * (3.0 * sum).tanh()
        });
    }

    /// Somebody sings or talks: syllables of any length at any time.
    pub fn voice(&mut self, from: f64, to: f64, loud: f32) {
        let mut at = from;
        while at < to {
            let long = 0.09 + 0.16 * self.noise.next().abs();
            let (hz, wide) = (170.0 + 60.0 * self.noise.next(), 0.5 + 0.5 * self.noise.next().abs());
            let sharp = self.noise.next() > 0.3;
            self.add(at, long, |t, n| {
                let edge = (t / 0.025).min(1.0) * ((long - t) / 0.04).clamp(0.0, 1.0);
                let turn = TAU * (hz * t + 0.6 * (TAU * 5.0 * t).sin());
                let tone = (1..14).map(|h| (h as f32 * turn).sin() / (h as f32).powf(wide)).sum::<f32>() * 0.12;
                let hiss = if sharp && t < 0.06 { n.next() * 0.12 } else { 0.0 };
                loud * edge * (tone + hiss)
            });
            at += f64::from(long) + f64::from(self.noise.next().abs() * if sharp { 0.12 } else { 0.35 });
        }
    }

    /// All of it through a limiter, as loud songs are.
    pub fn finish(mut self, drive: f32) -> Vec<f32> {
        self.sound.iter_mut().for_each(|x| *x = (*x * drive).tanh() * 0.8);
        self.sound
    }
}

/// Beats at a tempo, from `first` up to `end`.
pub fn beats(first: f64, bpm: f64, end: f64) -> Vec<f64> {
    (0..).map(|n| first + f64::from(n) * 60.0 / bpm).take_while(|t| *t < end).collect()
}

fn every(all: &[f64], step: usize) -> Vec<f64> {
    all.iter().copied().step_by(step).collect()
}

/// Plays bars of `per` beats. Each of the drums is a list of places in a bar and how loud that is.
struct Bars<'a> {
    per: usize,
    kick: &'a [(f64, f32)],
    snare: &'a [(f64, f32)],
    hat: &'a [(f64, f32)],
    open: &'a [(f64, f32)],
}

impl Bars<'_> {
    fn play(&self, band: &mut Band, beats: &[f64], without: Option<(f64, f64)>) {
        for (bar, all) in beats.chunks(self.per).enumerate() {
            let step = |n: usize| beats.get(bar * self.per + n + 1).map_or(0.5, |b| b - all[n.min(all.len() - 1)]);
            let place = |at: f64| {
                let n = (at as usize).min(all.len() - 1);
                all[n] + (at - n as f64) * step(n)
            };
            let silent = |t: f64| without.is_some_and(|(a, b)| (a..b).contains(&(t + 0.02)));
            let on = |list: &[(f64, f32)]| -> Vec<(f64, f32)> {
                let on = list.iter().filter(|(at, _)| (*at as usize) < all.len());
                on.map(|(at, loud)| (place(*at), *loud)).filter(|(t, _)| !silent(*t)).collect()
            };
            on(self.kick).into_iter().for_each(|(t, l)| band.kick(t, l));
            on(self.snare).into_iter().for_each(|(t, l)| band.snare(t, l));
            on(self.hat).into_iter().for_each(|(t, l)| band.hat(t, l, 0.025));
            on(self.open).into_iter().for_each(|(t, l)| band.hat(t, l, 0.11));
        }
    }
}

const NONE: &[(f64, f32)] = &[];
const EIGHTHS: &[(f64, f32)] =
    &[(0.0, 0.9), (0.5, 0.6), (1.0, 0.8), (1.5, 0.6), (2.0, 0.9), (2.5, 0.6), (3.0, 0.8), (3.5, 0.6)];

fn song(name: &'static str, band: Band, drive: f32, all: Vec<f64>, step: usize) -> Song {
    Song { name, sound: band.finish(drive), nods: every(&all, step), beats: all, pause: None }
}

/// All songs, `by` times as fast as their names say, and with other chances in what is loose.
pub fn all(by: f64, seed: u32) -> Vec<Song> {
    SEED.set(seed);
    let end = 40.0;
    let beats = |first: f64, bpm: f64, end: f64| beats(first * by, bpm * by, end);
    let mut out = Vec::new();

    let four = Bars {
        per: 4,
        kick: &[(0.0, 1.0), (1.0, 1.0), (2.0, 1.0), (3.0, 1.0)],
        snare: &[(1.0, 0.7), (3.0, 0.7)],
        hat: NONE,
        open: &[(0.5, 0.8), (1.5, 0.8), (2.5, 0.8), (3.5, 0.8)],
    };
    let (mut band, b) = (Band::new(end), beats(0.31, 122.0, end));
    four.play(&mut band, &b, None);
    (0..10).for_each(|i| band.pad(f64::from(i) * 4.0, 220.0 * [1.0, 0.8, 0.9, 1.2][i as usize % 4], 4.0, 1.0));
    out.push(song("four on the floor, 122", band, 1.0, b, 1));

    let rock = Bars {
        per: 4,
        kick: &[(0.0, 1.0), (2.0, 1.0), (2.5, 0.8)],
        snare: &[(1.0, 1.0), (3.0, 1.0)],
        hat: EIGHTHS,
        open: NONE,
    };
    let play_rock = |bpm: f64, step: usize, name| {
        let (mut band, b) = (Band::new(end), beats(0.4, bpm, end));
        band.loose = 6.0;
        rock.play(&mut band, &b, None);
        for (n, t) in b.iter().enumerate() {
            let root = 82.0 * [1.0, 1.0, 1.33, 1.5][n / 4 % 4];
            band.bass(*t, root / 1.5, 0.4 * 60.0 / (bpm * by) as f32, 0.6);
            band.bass(t + 30.0 / (bpm * by), root / 1.5, 0.4 * 60.0 / (bpm * by) as f32, 0.6);
            if n % 2 == 0 {
                band.guitar(*t, root * 1.5, 1.8 * 60.0 / (bpm * by) as f32, 0.5);
            }
        }
        song(name, band, 1.2, b, step)
    };
    out.push(play_rock(98.0, 1, "rock, snare on 2 and 4, 98"));
    out.push(play_rock(132.0, 2, "fast rock, 132"));

    let half = Bars { per: 4, kick: &[(0.0, 1.0), (1.5, 0.7)], snare: &[(2.0, 1.0)], hat: EIGHTHS, open: NONE };
    let (mut band, b) = (Band::new(end), beats(0.5, 146.0, end));
    half.play(&mut band, &b, None);
    b.iter().step_by(4).for_each(|t| band.bass(*t, 55.0, 1.2, 0.8));
    out.push(song("half time, 146", band, 1.2, b, 2));

    let sixteenths: Vec<(f64, f32)> = (0..16)
        .map(|n| (f64::from(n) / 4.0, if n % 2 == 0 { 0.8 } else { 0.5 }))
        .chain((0..6).map(|n| (3.0 + f64::from(n) / 6.0, 0.6)))
        .collect();
    let trap = Bars {
        per: 4,
        kick: &[(0.0, 1.0), (0.75, 0.8), (2.75, 0.9), (3.5, 0.8)],
        snare: &[(2.0, 1.0)],
        hat: &sixteenths,
        open: NONE,
    };
    let (mut band, b) = (Band::new(end), beats(0.2, 142.0, end));
    trap.play(&mut band, &b, None);
    b.iter().step_by(4).for_each(|t| band.bass(*t, 41.0, 1.0, 1.0));
    band.voice(6.0, 34.0, 0.5);
    out.push(song("trap with fast hats, 142", band, 1.6, b, 2));

    let house = Bars { snare: NONE, ..four };
    let offbeat = |bpm: f64, step: usize, name| {
        let (mut band, b) = (Band::new(end), beats(0.27, bpm, end));
        house.play(&mut band, &b, None);
        b.iter().for_each(|t| band.bass(t + 30.0 / (bpm * by), 55.0, 0.8 * 30.0 / (bpm * by) as f32, 0.9));
        song(name, band, 1.3, b, step)
    };
    out.push(offbeat(126.0, 1, "off-beat bass, 126"));
    out.push(offbeat(144.0, 2, "off-beat bass, 144"));

    let broken = Bars {
        per: 8,
        kick: &[(0.0, 1.0), (0.5, 0.9), (2.5, 0.9), (4.0, 1.0), (4.5, 0.8), (6.5, 1.0)],
        snare: &[(1.0, 1.0), (1.75, 0.35), (2.25, 0.35), (3.0, 1.0), (5.0, 1.0), (5.75, 0.35), (7.0, 1.0), (7.75, 0.4)],
        hat: &[
            (0.0, 0.8),
            (0.5, 0.8),
            (1.0, 0.8),
            (1.5, 0.8),
            (2.0, 0.8),
            (2.5, 0.8),
            (3.0, 0.8),
            (3.5, 0.8),
            (4.0, 0.8),
            (4.5, 0.8),
            (5.0, 0.8),
            (5.5, 0.8),
            (6.0, 0.8),
            (6.5, 0.8),
            (7.0, 0.8),
            (7.5, 0.8),
        ],
        open: NONE,
    };
    let breakbeat = |bpm: f64, step: usize, name| {
        let (mut band, b) = (Band::new(end), beats(0.35, bpm, end));
        band.loose = 8.0;
        broken.play(&mut band, &b, None);
        b.iter().step_by(8).for_each(|t| band.bass(*t, 49.0, 1.5, 0.6));
        song(name, band, 1.3, b, step)
    };
    out.push(breakbeat(104.0, 1, "breakbeat, 104"));
    out.push(breakbeat(168.0, 2, "breakbeat, 168"));

    let third = 2.0 / 3.0;
    let shuffle = Bars {
        per: 4,
        kick: &[(0.0, 1.0), (1.0 + third, 0.8), (2.0, 1.0)],
        snare: &[(1.0, 1.0), (3.0, 1.0)],
        hat: &[
            (0.0, 0.9),
            (third, 0.7),
            (1.0, 0.9),
            (1.0 + third, 0.7),
            (2.0, 0.9),
            (2.0 + third, 0.7),
            (3.0, 0.9),
            (3.0 + third, 0.7),
        ],
        open: NONE,
    };
    let (mut band, b) = (Band::new(end), beats(0.45, 108.0, end));
    band.loose = 6.0;
    shuffle.play(&mut band, &b, None);
    for (n, t) in b.iter().enumerate() {
        band.bass(*t, 55.0 * [1.0, 1.26, 1.5, 1.68][n % 4], 0.35, 0.6);
    }
    out.push(song("shuffle, 108", band, 1.2, b, 1));

    let waltz = Bars {
        per: 3,
        kick: &[(0.0, 1.0)],
        snare: &[(1.0, 0.7), (2.0, 0.7)],
        hat: &[(0.0, 0.7), (1.0, 0.7), (2.0, 0.7)],
        open: NONE,
    };
    let three = |bpm: f64, step: usize, name| {
        let (mut band, b) = (Band::new(end), beats(0.6, bpm, end));
        band.loose = 6.0;
        waltz.play(&mut band, &b, None);
        b.iter().step_by(3).for_each(|t| band.bass(*t, 65.0, 0.5, 0.6));
        song(name, band, 1.1, b, step)
    };
    out.push(three(92.0, 1, "3/4, 92"));
    out.push(three(174.0, 3, "3/4, 174"));

    let (mut band, b) = (Band::new(end), beats(0.31, 118.0, end));
    let pause = (b[32], b[48]);
    four.play(&mut band, &b, Some(pause));
    (0..10).for_each(|i| band.pad(f64::from(i) * 4.0, 196.0 * [1.0, 0.8, 0.9, 1.2][i as usize % 4], 4.0, 1.6));
    out.push(Song { pause: Some(pause), ..song("a break of 8 s, 118", band, 1.0, b, 1) });

    // From 92 to 108 in 40 s, by hand.
    let mut b = vec![0.4];
    while b[b.len() - 1] < end - 0.7 {
        let t = b[b.len() - 1];
        b.push(t + 60.0 / ((92.0 + 16.0 * t / end) * by));
    }
    let mut band = Band::new(end);
    band.loose = 10.0;
    rock.play(&mut band, &b, None);
    out.push(song("faster and faster, 92 to 108", band, 1.1, b, 1));

    let (mut band, b) = (Band::new(end), beats(0.4, 103.0, end));
    band.loose = 6.0;
    rock.play(&mut band, &b, None);
    band.voice(2.0, end, 1.0);
    (0..10).for_each(|i| band.pad(f64::from(i) * 4.0, 262.0, 4.0, 3.0));
    for (n, t) in b.iter().enumerate() {
        let root = 98.0 * [1.0, 1.33, 0.89, 1.5][n / 4 % 4];
        for half in [0.0, 0.5] {
            band.guitar(t + half * 60.0 / (103.0 * by), root, 0.27, 1.2);
            band.bass(t + half * 60.0 / (103.0 * by), root / 2.0, 0.27, 1.0);
        }
    }
    out.push(song("everything at once, 103", band, 3.5, b, 1));

    let slow =
        Bars { per: 4, kick: &[(0.0, 1.0), (2.0, 0.9)], snare: &[(1.0, 0.8), (3.0, 0.8)], hat: EIGHTHS, open: NONE };
    let (mut band, b) = (Band::new(end), beats(0.5, 63.0, end));
    slow.play(&mut band, &b, None);
    (0..10).for_each(|i| band.pad(f64::from(i) * 4.0, 220.0, 4.0, 1.5));
    out.push(song("slow, 63", band, 1.0, b, 1));

    let mut band = Band::new(end);
    (0..10).for_each(|i| band.pad(f64::from(i) * 4.0, 147.0 * [1.0, 0.75, 1.12, 0.84][i as usize % 4], 4.6, 2.0));
    out.push(song("only chords", band, 1.0, vec![], 1));
    let mut band = Band::new(end);
    band.voice(0.5, end, 1.5);
    out.push(song("somebody talks", band, 1.0, vec![], 1));
    out
}
