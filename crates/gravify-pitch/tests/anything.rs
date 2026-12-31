//! Whatever comes in and in whatever parts, the sound is as long as it has to be and nothing in it is broken.

use gravify_pitch::{Course, Shifter, Tune, Tuner, Way};

const RATES: [u32; 13] =
    [1000, 4000, 8000, 11_025, 16_000, 22_050, 32_000, 44_100, 48_000, 88_200, 96_000, 176_400, 192_000];

struct Dice(u32);

impl Dice {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        self.0 >> 8
    }

    fn part(&mut self) -> f32 {
        self.next() as f32 / (1 << 24) as f32
    }
}

/// Tones like those of a voice, beats, noise, silence and numbers that are none, a quarter of a second each.
fn song(frames: usize, rate: u32, dice: &mut Dice) -> Vec<f32> {
    let mut out = Vec::with_capacity(frames * 2);
    let mut kind = 0;
    for i in 0..frames {
        if i % (rate as usize / 4) == 0 {
            kind = dice.next() % 6;
        }
        let t = i as f32 / rate as f32 * std::f32::consts::TAU;
        let x = match kind {
            0 => 0.0,
            1 => (1..12).map(|n| (t * 170.0 * n as f32).sin() / n as f32).sum::<f32>() * 0.4,
            2 => (dice.part() - 0.5) * (-((i % (rate as usize / 10)) as f32) / 200.0).exp() * 2.0,
            3 => dice.part() - 0.5,
            4 => (t * 55.0).sin() * 0.9,
            _ => [f32::NAN, 1e30, 0.0, -1.0, 1e-40][dice.next() as usize % 5],
        };
        out.extend([x, x * 0.7]);
    }
    out
}

fn run(name: &str, mut shifter: Shifter, song: &[f32], dice: &mut Dice) {
    let (mut out, mut rest) = (Vec::new(), song);
    while !rest.is_empty() {
        let most = [2, 300, 2400, 9000, 40_000][dice.next() as usize % 5];
        let n = (dice.next() as usize % most * 2).min(rest.len());
        shifter.push(&rest[..n], &mut out);
        rest = &rest[n..];
    }
    let want = shifter.expected_frames(song.len() as u64 / 2) as usize;
    assert!(out.len() / 2 <= want, "{name}: {} of {want} before the end", out.len() / 2);
    shifter.finish(&mut out);
    assert_eq!(out.len() / 2, want, "{name}");
    assert!(out.iter().all(|x| x.is_finite() && x.abs() < 100.0), "{name}");
}

#[test]
fn any_sound_at_any_rate_in_any_parts() {
    let hands: Vec<_> = RATES
        .into_iter()
        .map(|rate| {
            std::thread::spawn(move || {
                let mut dice = Dice(rate);
                for (semitones, tempo, vinyl) in [
                    (1, 1.0, false),
                    (-1, 1.0, false),
                    (0, 0.5, false),
                    (0, 1.07, false),
                    (0, 2.0, false),
                    (12, 0.5, false),
                    (12, 2.0, false),
                    (-12, 0.5, false),
                    (-12, 2.0, false),
                    (0, 1.3, true),
                    (-12, 0.5, true),
                ] {
                    let tune = Tune { semitones, cents: 7, tempo, vinyl };
                    let long = [0, 1, 700, rate as usize * 2][dice.next() as usize % 4].max(rate as usize / 3);
                    for frames in [0, 1, 700, long] {
                        let song = song(frames, rate, &mut dice);
                        let name = format!("{rate} Hz, {frames} frames, {tune:?}");
                        run(&name, Shifter::new(tune, rate, 48_000), &song, &mut dice);
                    }
                }
                // The next song of a mix goes from the pace of one song to its own.
                for (from, to) in [(0.7, 1.4), (1.6, 1.0), (0.97, 1.03), (1.0, 0.5)] {
                    let mut course = Course::steady(from);
                    for n in 1..=20 {
                        course = course.then(f64::from(n) * 0.07, from + (to - from) * f64::from(n) / 20.0);
                    }
                    let song = song(rate as usize * 2, rate, &mut dice);
                    let name = format!("{rate} Hz from x{from} to x{to}");
                    run(&name, Shifter::along(Tune::NEUTRAL, course, rate, 48_000), &song, &mut dice);
                }
            })
        })
        .collect();
    let failed: Vec<_> =
        hands.into_iter().zip(RATES).filter_map(|(h, rate)| h.join().is_err().then_some(rate)).collect();
    assert!(failed.is_empty(), "{failed:?}");
}

/// The limiter keeps the last moment back and has to give it at the end, for each channel in its place.
#[test]
fn a_ceiling_holds_for_every_channel_and_moves_nothing() {
    for channels in [1, 2, 3, 6] {
        let mut dice = Dice(9);
        let frames = 44_100;
        let song: Vec<f32> = (0..frames * channels).map(|_| (dice.part() - 0.5) * 2.0).collect();
        let way = Way::Music(Tune { semitones: 3, ..Tune::NEUTRAL });
        // The same parts each time, as they decide how the last bit is rounded.
        let play = |ceiling: Option<f32>| {
            let mut dice = Dice(5);
            let (mut tuner, mut out, mut rest) = (Tuner::new(way, channels, 44_100), Vec::new(), &song[..]);
            while !rest.is_empty() {
                if let Some(ceiling) = ceiling {
                    tuner.limit(ceiling);
                }
                let n = (dice.next() as usize % 3000 * channels).min(rest.len());
                tuner.push(&rest[..n], &mut out);
                rest = &rest[n..];
            }
            tuner.finish(&mut out);
            out
        };
        let (free, high, low) = (play(None), play(Some(1e9)), play(Some(0.5)));
        assert_eq!(free.len(), frames * channels);
        assert!(free == high, "{channels} channels");
        assert_eq!(low.len(), free.len());
        assert!(low.iter().all(|x| x.abs() <= 0.500_01), "{channels} channels");
        assert!(low.iter().zip(&free).all(|(a, b)| a.abs() <= b.abs() + 1e-6 && a * b >= 0.0), "{channels} channels");
    }
}
