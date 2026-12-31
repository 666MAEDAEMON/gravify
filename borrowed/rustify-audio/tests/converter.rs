//! The sound of a song that is not in the rate of the device, in numbers. Everything is made up, and no output is opened.
//! `cargo run --release -p rustify-audio --features lab --example wh_converter quality` prints all of them.

mod common;
use common::*;
use rustify_audio::{render_blend, Converter, Tune, Way};
use std::f64::consts::TAU;

const PAIRS: [[u32; 2]; 2] = [[44_100, 48_000], [48_000, 44_100]];
const RATES: [u32; 6] = [22_050, 32_000, 44_100, 48_000, 88_200, 96_000];
const OUTPUTS: [u32; 4] = [44_100, 48_000, 96_000, 192_000];

fn wave(hz: f64, rate: u32) -> impl Fn(usize) -> f64 {
    move |n| 0.5 * (TAU * hz * n as f64 / f64::from(rate)).sin()
}

#[test]
fn every_tone_stays_as_loud_as_it_was_and_comes_in_time() {
    for rates in PAIRS {
        for hz in [20., 100., 1e3, 5e3, 10e3, 15e3, 18e3, 19e3, 20e3] {
            let (gain, late, _) = tone(|x| borrowed(rates[0], rates[1], 2, x), rates, hz, 0.5);
            assert!(gain.abs() < 0.02, "{rates:?}, {hz} Hz: {gain} dB");
            assert!(late.abs() < 0.001, "{rates:?}, {hz} Hz: {late} frames late");
        }
    }
}

#[test]
fn nothing_else_is_heard_behind_a_tone() {
    for rates in PAIRS {
        let convert = |x: &[f32]| borrowed(rates[0], rates[1], 2, x);
        for hz in [20., 1e3, 5e3, 10e3, 15e3, 18e3, 20e3] {
            let (_, _, rest) = tone(convert, rates, hz, 0.5);
            assert!(rest < -100., "{rates:?}, {hz} Hz: {rest} dB");
        }
        for (what, far) in [("sweep", error(convert, rates, sweep)), ("noise", error(convert, rates, hiss))] {
            assert!(far < -100., "{rates:?}, {what}: {far} dB");
        }
    }
}

#[test]
fn every_rate_becomes_every_other_one() {
    for from in RATES {
        for to in OUTPUTS.into_iter().filter(|to| *to != from) {
            for hz in [1e3, 0.4 * f64::from(from.min(to))] {
                let (gain, late, rest) = tone(|x| borrowed(from, to, 2, x), [from, to], hz, 0.5);
                let what = format!("{from} to {to}, {hz} Hz: {gain} dB, {late} frames late, rest {rest} dB");
                assert!(gain.abs() < 0.02 && late.abs() < 0.001 && rest < -115.9, "{what}");
            }
            let too_high = 0.6 * f64::from(to);
            if too_high < f64::from(from) / 2. {
                let left = foldback(|x| borrowed(from, to, 2, x), from, too_high);
                assert!(left < -95., "{from} to {to}: {left} dB come back");
            }
        }
    }
    // Of rates with nothing in common only the nearest place is known.
    let (_, _, rest) = tone(|x| borrowed(44_100, 47_999, 2, x), [44_100, 47_999], 18e3, 0.5);
    assert!(rest < -60., "{rest} dB");
}

#[test]
fn a_click_stays_short_and_where_it_was() {
    for rates in PAIRS {
        let at = rates[0] as usize / 2;
        let out = left(&borrowed(rates[0], rates[1], 2, &both(|n| f64::from(u8::from(n == at)), rates[0] as usize)));
        let peak = (0..out.len()).max_by(|a, b| out[*a].total_cmp(&out[*b])).unwrap();
        assert_eq!(peak, rates[1] as usize / 2);
        let reach = 80 * rates[1] as usize / rates[0] as usize + 1;
        for (i, x) in out.iter().enumerate() {
            assert!(*x == 0. || i.abs_diff(peak) <= reach, "{rates:?}: {x} at {i}");
        }
    }
}

#[test]
fn silence_is_silent_and_nothing_is_cut_off_at_full_scale() {
    let convert = |x: &[f32]| borrowed(44_100, 48_000, 2, x);
    assert!(convert(&[0.; 40_000]).iter().all(|x| *x == 0.));
    let quiet = both(wave(1e3, 44_100), 88_200);
    let loud: Vec<f32> = quiet.iter().map(|x| x * 8.).collect();
    let (quiet, loud) = (convert(&quiet), convert(&loud));
    assert!(loud.iter().any(|x| *x > 3.9), "four times full scale goes through");
    assert!(quiet.iter().zip(&loud).all(|(a, b)| a * 8. == *b));
    let square = convert(&both(|n| if n / 50 % 2 == 0 { 1. } else { -1. }, 44_100));
    let peak = square.iter().fold(0f32, |a, b| a.max(b.abs()));
    assert!((1.2..1.3).contains(&peak), "a filter goes over the corners of a square: {peak}");
}

#[test]
fn blocks_of_any_length_give_the_same_samples() {
    for (channels, outputs) in [(1, 1), (1, 2), (2, 1), (2, 2), (2, 6), (2, 8), (6, 2)] {
        for [from, to] in [[44_100, 48_000], [48_000, 44_100], [22_050, 192_000], [96_000, 44_100]] {
            let noise: Vec<f32> = noise(8_000).into_iter().take(8_000 / channels * channels).collect();
            let whole = |space: &mut dyn FnMut() -> usize| {
                let mut converter = Converter::new(song(from, channels, &noise), Way::PLAIN, to, outputs);
                let mut out = Vec::new();
                while !converter.render(space(), &mut out) {}
                out
            };
            let one = whole(&mut || 1 << 24);
            let frames = (noise.len() as u64 / channels as u64 * u64::from(to)).div_ceil(u64::from(from)) as usize;
            assert_eq!(one.len(), frames * outputs, "{from} to {to}");
            let mut n = 0;
            let mut turns = || {
                n += 1;
                [1, 7, 160, 3, 1_000, 41][n % 6] * outputs
            };
            assert_eq!(one, whole(&mut turns), "{channels} to {outputs} channels, {from} to {to}");
        }
    }
}

#[test]
fn channels_stay_apart_and_mono_is_the_same_on_all() {
    let (a, b) = (wave(1e3, 44_100), wave(15e3, 44_100));
    let stereo: Vec<f32> = (0..44_100).flat_map(|n| [a(n) as f32, b(n) as f32]).collect();
    let [one, other] =
        [&a as &dyn Fn(usize) -> f64, &b].map(|w| -> Vec<f32> { (0..44_100).map(|n| w(n) as f32).collect() });
    let out = borrowed(44_100, 48_000, 2, &stereo);
    let (one, other) = (borrowed(44_100, 48_000, 1, &one), borrowed(44_100, 48_000, 1, &other));
    assert!(out.chunks(2).zip(one.iter().zip(&other)).all(|(both, (a, b))| both == [*a, *b]));
    assert_eq!(out.len(), one.len() * 2);
}

/// Also what happens when the sound goes on at another device in the middle of a song.
#[test]
fn a_song_goes_on_at_the_right_place() {
    let hz = 10e3;
    for to in [48_000u32, 96_000, 192_000] {
        let input = both(wave(hz, 44_100), 88_200);
        let mut converter = Converter::new(song(44_100, 2, &input), Way::PLAIN, to, 2);
        converter.render(4_000, &mut Vec::new());
        // A place where a frame of the song lies on one of the output.
        let at = to as usize / 2;
        converter.seek(at as u64, Way::PLAIN);
        let mut out = Vec::new();
        while !converter.render(9_600, &mut out) {}
        assert_eq!(out.len() / 2, 2 * to as usize - at, "to its end, {to}");
        let heard = without(inner(&left(&out)), EDGE + at, to, hz);
        assert!(heard.late.abs() < 0.001, "{to}: {} frames late", heard.late);
        assert!(db(rms(&heard.rest)) < -90., "{to}: {} dB", db(rms(&heard.rest)));
    }
}

#[test]
fn songs_of_different_rates_follow_each_other_without_a_gap() {
    for (first, second, to) in
        [(44_100, 48_000, 48_000), (48_000, 44_100, 48_000), (44_100, 96_000, 48_000), (22_050, 44_100, 44_100)]
    {
        // Both are the same tone, and the second goes on where the first stops.
        let (hz, half) = (500., 0.5);
        let songs = [first, second].map(|rate| song(rate, 2, &both(wave(hz, rate), (f64::from(rate) * half) as usize)));
        let out = left(&render_blend(songs, [Way::PLAIN; 2], [500; 2], None, 0, to, to as usize));
        assert_eq!(out.len(), to as usize);
        let far = out.iter().enumerate().map(|(n, x)| (x - wave(hz, to)(n)).abs());
        let seam = to as usize / 2;
        let worst = |near: bool| {
            far.clone()
                .enumerate()
                .filter(|(n, _)| (n.abs_diff(seam) < 200) == near && (200..seam * 2 - 200).contains(n))
                .fold(0f64, |a, (_, x)| a.max(x))
        };
        assert!(worst(false) < 1e-4, "{first}, then {second} to {to}: {}", worst(false));
        // The filter sees the last frame again and again at the end, so there it is only close.
        assert!(worst(true) < 0.05, "{first}, then {second} to {to}, at the seam: {}", worst(true));
    }
}

#[test]
fn another_key_and_tempo_are_changed_with_the_rate() {
    let way = Way::Music(Tune { semitones: 3, tempo: 1.25, ..Tune::NEUTRAL });
    let input = both(wave(1e3, 44_100), 4 * 44_100);
    let mut lengths = Vec::new();
    for to in [48_000u32, 44_100, 96_000] {
        let mut converter = Converter::new(song(44_100, 2, &input), way, to, 2);
        let mut out = Vec::new();
        while !converter.render(to as usize / 5, &mut out) {}
        let out = left(&out);
        lengths.push(out.len() as f64 / f64::from(to));
        let part = &out[to as usize..2 * to as usize];
        let (level, hz) = strongest(part, to);
        assert!((hz - 1e3 * 2f64.powf(0.25)).abs() < 4., "{to}: {hz} Hz");
        assert!((level - db(0.5)).abs() < 1.5, "{to}: {level} dB");
    }
    assert!(lengths.iter().all(|l| (l - lengths[1]).abs() < 0.001 && (l - 3.2).abs() < 0.1), "{lengths:?}");
}

/// The player goes over like this while the sound of before goes on.
#[test]
fn key_and_tempo_can_change_in_the_middle_of_a_song() {
    let (hz, to) = (1e3, 48_000);
    let way = Way::Music(Tune { semitones: 3, tempo: 1.25, ..Tune::NEUTRAL });
    let mut converter = Converter::new(song(44_100, 2, &both(wave(hz, 44_100), 8 * 44_100)), Way::PLAIN, to, 2);
    let mut second = |frame: u64, way: Option<Way>| {
        way.into_iter().for_each(|way| converter.seek(frame, way));
        let mut out = Vec::new();
        while out.len() < 2 * to as usize {
            assert!(!converter.render(2 * to as usize - out.len(), &mut out), "it is longer than that");
        }
        left(&out)
    };
    let first = without(inner(&second(0, None)), EDGE, to, hz);
    let (_, changed) = strongest(&second(48_000, Some(way)), to);
    let back = without(inner(&second(96_000, Some(Way::PLAIN))), EDGE + 96_000, to, hz);
    assert!((changed - hz * 2f64.powf(0.25)).abs() < 4., "{changed} Hz");
    for heard in [first, back] {
        assert!(heard.late.abs() < 0.001 && db(rms(&heard.rest)) < -115., "{} dB", db(rms(&heard.rest)));
    }
}
