//! Whether he nods where a person would. The band plays, and only as much of the song is known as the player has decoded.

mod band;
mod old;

use band::{Song, RATE};
use gravify_beat::{Head, Heard, Tracker};

/// As the players do: they fill up to so many seconds of what is heard, and again when a quarter of that is gone.
const AHEAD: f64 = 2.0;

pub struct Run {
    /// The place in the song at which his head was lowest, how far down it was, and the second at which that was heard.
    pub nods: Vec<(f64, f32, f64)>,
    /// The most that his head moved in a 240th of a second.
    pub jump: f32,
    pub taken: u64,
}

/// What somebody does while a song plays.
#[derive(Default)]
struct Story {
    /// Seconds of the song that go by in one, from a second on.
    speeds: Vec<(f64, f64)>,
    /// At a second to a place.
    seeks: Vec<(f64, f64)>,
    hint: Option<f64>,
    seconds: f64,
}

fn listen(sound: &[f32], rate: u32, story: &Story) -> Run {
    let mut tracker = Tracker::new(rate);
    tracker.hint = story.hint;
    let rate = f64::from(rate);
    let (mut head, mut place, mut done, mut now) = (Head::default(), 0.0f64, 0usize, 0.0f64);
    let (mut run, mut last) = (Run { nods: vec![], jump: 0.0, taken: 0 }, [0.0f32; 2]);
    // Only what comes back up a little is another nod.
    let mut up = 0.0f32;
    let (mut full, mut seeks) = (false, story.seeks.iter().peekable());
    let end = if story.seconds > 0.0 { story.seconds } else { f64::MAX };
    while place < sound.len() as f64 / rate - 0.1 && now < end {
        let speed = story.speeds.iter().rfind(|(at, _)| *at <= now).map_or(1.0, |s| s.1);
        if let Some((_, to)) = seeks.next_if(|(at, _)| *at <= now) {
            (place, done, full) = (*to, (to * rate) as usize, false);
        }
        tracker.speed = speed;
        let ahead = (done as f64 / rate - place) / speed;
        full = if ahead >= AHEAD { true } else { full && ahead > AHEAD * 0.75 };
        // It makes a tenth of a second at once, several times faster than it is heard.
        for _ in 0..if full { 0 } else { 2 } {
            let end = (done + (0.1 * speed * rate) as usize).min(sound.len());
            tracker.push(done as u64, &sound[done..end], 1);
            done = end;
        }
        head.hear(Some(&Heard { song: 1, place, speed, plan: tracker.plan() }), 10.0 + now);
        let down = head.bow(10.0 + now).down;
        run.jump = run.jump.max((down - last[1]).abs());
        up = up.min(down);
        if last[1] > last[0] && down <= last[1] && last[1] > (up + 0.1).max(0.12) {
            run.nods.push((place - speed / 240.0, last[1], now));
            up = last[1];
        }
        last = [last[1], down];
        now += 1.0 / 240.0;
        place += speed / 240.0;
    }
    run.taken = tracker.taken;
    run
}

fn off(nod: f64, all: &[f64]) -> f64 {
    all.iter().map(|b| nod - b).min_by(|a, b| a.abs().total_cmp(&b.abs())).unwrap_or(f64::MAX)
}

#[derive(Default, Debug, Clone, Copy)]
struct Score {
    /// Per cent of his nods within 40 ms of where a person nods, and of any beat.
    right: f64,
    beat: f64,
    /// Per cent of the nods of a person that he does.
    done: f64,
    /// Nods between the beats in a minute.
    between: f64,
    /// How late he is, in ms.
    late: f64,
    /// Seconds until four nods in a row are right.
    finds: f64,
}

fn score(song: &Song, nods: &[f64]) -> Score {
    let near = |all: &[f64], t: f64| off(t, all).abs() <= 0.04;
    let right: Vec<bool> = nods.iter().map(|t| near(&song.nods, *t)).collect();
    let found = right.windows(4).position(|w| w.iter().all(|r| *r)).map(|i| nods[i]);
    let share = |n: usize, of: usize| 100.0 * n as f64 / of.max(1) as f64;
    let begun = song.nods.iter().filter(|t| **t > 2.0);
    let on: Vec<f64> = nods.iter().filter(|t| near(&song.beats, **t)).map(|t| off(*t, &song.beats)).collect();
    let minutes = song.sound.len() as f64 / f64::from(RATE) / 60.0;
    Score {
        right: share(right.iter().filter(|r| **r).count(), nods.len()),
        beat: share(on.len(), nods.len()),
        done: share(begun.clone().filter(|t| near(nods, **t)).count(), begun.count()),
        between: (nods.len() - on.len()) as f64 / minutes,
        late: 1000.0 * on.iter().sum::<f64>() / on.len().max(1) as f64,
        finds: found.map_or(f64::NAN, |t| t - song.nods[0]),
    }
}

const NAMES: &str =
    "| pattern | right old | new | on a beat old | new | done old | new | between old | new | late old | new | finds old | new | depth | jump |";

/// Plays all songs, three at a time so that the PC stays free for other things.
fn table(by: f64, seed: u32) -> Vec<(Song, Score, f32)> {
    let mut songs = band::all(by, seed);
    if let Ok(only) = std::env::var("ONLY") {
        songs.retain(|s| s.name.contains(&only));
    }
    let next = std::sync::Mutex::new(songs.into_iter().enumerate());
    let out = std::sync::Mutex::new(vec![]);
    std::thread::scope(|scope| {
        for _ in 0..3 {
            scope.spawn(|| loop {
                let Some((n, song)) = next.lock().unwrap().next() else { return };
                let (line, new, jump) = line(&song);
                out.lock().unwrap().push((n, line, (song, new, jump)));
            });
        }
    });
    let mut out = out.into_inner().unwrap();
    out.sort_by_key(|o| o.0);
    // In one piece, because other tests write too.
    let lines = out.iter().map(|o| o.1.clone() + "\n").collect::<String>();
    println!("\nAt {:.0} % of the tempo\n{NAMES}\n{lines}", by * 100.0);
    out.into_iter().map(|o| o.2).collect()
}

fn line(song: &Song) -> (String, Score, f32) {
    let run = listen(&song.sound, RATE, &Story::default());
    let nods: Vec<f64> = run.nods.iter().map(|n| n.0).collect();
    let (new, old) = (score(song, &nods), score(song, &old::nods(&song.sound)));
    let force = run.nods.iter().map(|n| n.1).sum::<f32>() / run.nods.len().max(1) as f32;
    let mut out = format!(
        "| {:<32} | {:3.0} | {:3.0} | {:3.0} | {:3.0} | {:3.0} | {:3.0} | {:3.0} | {:3.0} | {:3.0} | {:3.0} | {:4.1} | {:4.1} | {force:.2} | {:.3} |",
        song.name, old.right, new.right, old.beat, new.beat, old.done, new.done, old.between, new.between, old.late, new.late,
        old.finds, new.finds, run.jump
    );
    if std::env::var_os("ONLY").is_some() {
        out += &run.nods.iter().map(|(t, f, _)| format!(" {t:.2}/{f:.2}")).collect::<String>();
    }
    (out, new, run.jump)
}

/// At a tempo that is in between he may nod to every beat or to every second one. So `right` is asked only where the
/// tempo is the one that the nods were written down for.
fn check(by: f64, seed: u32, right: bool) {
    let all = table(by, seed);
    for (song, score, jump) in &all {
        let name = song.name;
        assert!(*jump < 0.05, "{name}: his head jumps by {jump}");
        if song.beats.is_empty() {
            assert!(score.between < 40.0, "{name}: {} nods in a minute to nothing", score.between);
            continue;
        }
        assert!(score.beat >= 80.0 && score.done >= 80.0 && score.late.abs() < 20.0, "{name}: {score:?}");
        assert!(!right || score.right >= 90.0 && score.finds < 4.0, "{name}: {score:?}");
    }
    let with: Vec<f64> = all.iter().filter(|a| !a.0.beats.is_empty()).map(|a| a.1.beat).collect();
    let mean = with.iter().sum::<f64>() / with.len() as f64;
    println!("{mean:.1} % of all nods are on a beat");
    assert!(mean > 96.0);
}

#[test]
fn he_nods_where_a_person_would() {
    check(1.0, 99, true);
}

#[test]
fn a_little_slower_he_does_too() {
    check(0.96, 7, false);
}

#[test]
fn a_little_faster_he_does_too() {
    check(1.04, 12345, false);
}

fn one(name: &str) -> Song {
    band::all(1.0, 99).into_iter().find(|s| s.name.starts_with(name)).unwrap()
}

/// Per cent of the nods heard from second `from` to `to` that are right, and how many there are.
fn right(song: &Song, run: &Run, from: f64, to: f64) -> (f64, usize) {
    let all: Vec<_> = run.nods.iter().filter(|n| (from..to).contains(&n.2)).collect();
    let right = all.iter().filter(|n| off(n.0, &song.nods).abs() <= 0.04).count();
    (100.0 * right as f64 / all.len().max(1) as f64, all.len())
}

#[test]
fn he_finds_the_beat_again_after_a_jump() {
    for name in ["four on", "rock, snare", "half time", "breakbeat, 104", "shuffle"] {
        let song = one(name);
        let story = Story { seeks: vec![(10.0, 25.13), (16.0, 3.4)], seconds: 24.0, ..Story::default() };
        let run = listen(&song.sound, RATE, &story);
        let found = |from: f64| {
            let after = run.nods.iter().filter(|n| n.2 > from + 0.1);
            after.clone().find(|n| off(n.0, &song.nods).abs() <= 0.04 && n.1 > 0.3).map_or(9.0, |n| n.2 - from)
        };
        let after = [right(&song, &run, 12.6, 16.0), right(&song, &run, 18.0, 24.0)];
        println!(
            "{name}: found after {:.1} and {:.1} s, then right {after:?}, jump {:.3}",
            found(10.0),
            found(16.0),
            run.jump
        );
        if std::env::var_os("ONLY").is_some() {
            let all = run.nods.iter().map(|n| (n.2, (off(n.0, &song.nods) * 1000.0) as i32));
            println!("{:?}", all.collect::<Vec<_>>());
        }
        assert!(found(10.0) < 2.5 && found(16.0) < 2.5, "{name}");
        assert!(after[0].0 > 80.0 && after[1].0 > 95.0 && after.iter().all(|a| a.1 > 3) && run.jump < 0.08, "{name}");
    }
}

#[test]
fn another_speed_is_another_speed_of_his_nods_at_once() {
    for name in ["four on", "rock, snare", "shuffle", "breakbeat, 104"] {
        let song = one(name);
        let speeds = vec![(0.0, 1.0), (8.0, 1.2), (14.0, 0.85), (20.0, 1.03)];
        let run = listen(&song.sound, RATE, &Story { speeds, seconds: 26.0, ..Story::default() });
        // Within 40 ms of the song also right behind each change.
        let parts = [8.0, 14.0, 20.0].map(|t| right(&song, &run, t, t + 6.0));
        println!("{name}: right after each change {parts:?}, jump {:.3}", run.jump);
        assert!(parts.iter().all(|p| p.0 >= 90.0 && p.1 >= 5) && run.jump < 0.08, "{name} {parts:?}");
    }
}

#[test]
fn a_wrong_tempo_that_somebody_tells_does_not_mislead_him() {
    for (name, bpm) in [("rock, snare", 98.0), ("half time", 146.0), ("four on", 122.0)] {
        let song = one(name);
        for by in [1.0, 0.5, 2.0, 1.17] {
            let run = listen(&song.sound, RATE, &Story { hint: Some(bpm * by), seconds: 20.0, ..Story::default() });
            let (share, count) = right(&song, &run, 2.0, 20.0);
            println!("{name} with {} for {bpm}: {share:.0} % of {count}", bpm * by);
            assert!(share > 95.0 && count > 15, "{name} {by}");
        }
    }
}

#[test]
fn listening_costs_next_to_nothing() {
    let song = one("everything");
    let mut tracker = Tracker::new(RATE);
    let begun = std::time::Instant::now();
    song.sound.chunks(1024).enumerate().for_each(|(n, part)| {
        tracker.push(n as u64 * 1024, part, 1);
    });
    let share = begun.elapsed().as_secs_f64() / 40.0;
    println!("listening takes {:.3} % of a core, {} KiB", 100.0 * share, tracker.holds() / 1024);
    assert!(tracker.holds() < 256 * 1024);
}

/// In a mix two songs are decoded at once, each with an ear of its own. A packet is what an MP3 decoder gives.
#[test]
fn listening_to_both_songs_of_a_mix() {
    let song = one("everything");
    for (rate, songs) in [(44_100, 1), (44_100, 2), (96_000, 2)] {
        let stage = std::sync::Arc::new(gravify_beat::Stage::default());
        let mut ears: Vec<_> = (0..songs).map(|_| stage.ear()).collect();
        let stereo: Vec<f32> = song.sound.iter().flat_map(|s| [*s; 2]).collect();
        let (mut all, mut worst) = (std::time::Duration::ZERO, std::time::Duration::ZERO);
        for (n, part) in stereo.as_chunks::<{ 1152 * 2 }>().0.iter().enumerate() {
            stage.ask(None);
            for ear in &mut ears {
                let begun = std::time::Instant::now();
                ear.hear(n as u64 * 1152, part, 2, rate, 1.0);
                let took = begun.elapsed();
                all += took;
                worst = worst.max(took);
            }
        }
        let seconds = song.sound.len() as f64 / f64::from(rate);
        println!(
            "{songs} at {rate} Hz: {:.3} % of a core, worst packet {worst:?}",
            100.0 * all.as_secs_f64() / seconds
        );
        assert_eq!(stage.taken(), (song.sound.len() / 1152 * 1152 * songs) as u64);
    }
}

/// A song that is not in the repository: `BEAT_SONG` is a file of 32 bit samples, mono at 48 kHz. Nobody wrote down where
/// a person nods to it, so his nods at other speeds are compared, and what the drums do at them.
#[test]
#[ignore = "needs a song"]
fn a_real_song_is_the_same_at_every_speed() {
    let raw = std::fs::read(std::env::var("BEAT_SONG").unwrap()).unwrap();
    let sound: Vec<f32> = raw.as_chunks().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
    let hint = std::env::var("BEAT_HINT").ok().and_then(|h| h.parse().ok());
    let runs = std::thread::scope(|scope| {
        let sound = &sound;
        let all = [1.0, 0.85, 1.2].map(|s| {
            scope.spawn(move || listen(sound, 48_000, &Story { speeds: vec![(0.0, s)], hint, ..Story::default() }))
        });
        all.map(|t| t.join().unwrap())
    });
    let places: Vec<f64> = runs[0].nods.iter().map(|n| n.0).collect();
    for (run, speed) in runs.iter().zip([100, 85, 120]) {
        let same = run.nods.iter().filter(|n| off(n.0, &places).abs() <= 0.04).count();
        let minutes = run.nods.last().unwrap().2 / 60.0;
        println!(
            "at {speed} %: {} nods, {:.1} in a minute, {:.0} % where he nods at 100 %, jump {:.3}",
            run.nods.len(),
            run.nods.len() as f64 / minutes,
            100.0 * same as f64 / run.nods.len() as f64,
            run.jump
        );
    }
    if let Ok(to) = std::env::var("BEAT_NODS") {
        let lines =
            runs.iter().flat_map(|r| r.nods.iter().map(|n| format!("{:.3} {:.2} ", n.0, n.1)).chain(["\n".into()]));
        std::fs::write(to, lines.collect::<String>()).unwrap();
    }
}

#[test]
fn a_bare_pulse_is_enough_at_every_speed() {
    let mut pulse = band::Band::new(8.0);
    (0..16).for_each(|n| pulse.kick(f64::from(n) * 0.5, 0.8));
    let sound = pulse.finish(1.0);
    for speed in [0.5, 0.8, 1.0, 1.2, 1.5, 2.0] {
        let mut tracker = Tracker::new(RATE);
        tracker.speed = speed;
        for (n, part) in sound.chunks(4096).enumerate() {
            tracker.push(n as u64 * 4096, part, 1);
            let (at, plan) = (n as f64 * 4096.0 / f64::from(RATE), tracker.plan());
            let Some(next) = plan.around(at).1.filter(|_| at > 2.5) else { continue };
            assert!(
                (next.at * 2.0 - (next.at * 2.0).round()).abs() < 0.06,
                "{speed} at {at:.2}: {next:?} {}",
                plan.period
            );
            assert!((0.41..1.36).contains(&(plan.period / speed)), "{speed}: a nod every {} s", plan.period / speed);
        }
    }
}

/// The extension that repeats a part goes back to its start again and again.
#[test]
fn he_nods_on_while_a_part_is_repeated() {
    for name in ["four on", "rock, snare", "half time", "breakbeat, 104"] {
        let song = one(name);
        for length in [2.0, 6.0, 12.0] {
            let seeks: Vec<_> =
                (0..(40.0 / length) as usize).map(|n| (12.0 + n as f64 * length, 12.0 - length)).collect();
            let run = listen(&song.sound, RATE, &Story { seeks, seconds: 50.0, ..Story::default() });
            let (share, count) = right(&song, &run, 12.0, 50.0);
            let before = right(&song, &run, 2.0, 12.0);
            println!("{name}, {length} s: {share:.0} % of {count}, before {before:?}, jump {:.3}", run.jump);
            // Where it starts anew in the middle of a bar, the nod on the way has to be let go.
            assert!(
                share >= if length < 4.0 { 60.0 } else { 85.0 } && count > 40 && run.jump < 0.08,
                "{name}, {length} s"
            );
        }
    }
}

/// How far each of his nods is from the next beat after a jump to each of the places, how far down it goes, and the
/// seconds since the jump. `story` is what was heard before.
fn after_jumps(sound: &[f32], rate: u32, beats: &[f64], story: &Story, tos: &[f64]) -> Vec<(f64, f32, f64)> {
    let from = story.seconds;
    let each = |to: &f64| {
        let seeks = story.seeks.iter().copied().chain([(from, *to)]).collect();
        let run = listen(sound, rate, &Story { seeks, seconds: from + 9.0, ..Story::default() });
        let nods = run.nods.into_iter().filter(|n| n.2 > from + 0.05);
        nods.map(|(at, down, now)| (off(at, beats), down, now - from)).collect::<Vec<_>>()
    };
    tos.iter().flat_map(each).collect()
}

/// The first hits fit to more than one beat. A nod at the wrong place is worse than none.
#[test]
fn after_a_jump_he_goes_on_with_the_beat_or_waits_until_he_knows_it() {
    let tos: Vec<f64> = (0..8).map(|n| 4.0 + 2.37 * f64::from(n)).collect();
    for (name, before) in
        [("breakbeat, 104", 14.0), ("breakbeat, 168", 14.0), ("trap", 14.0), ("everything", 14.0), ("everything", 0.1)]
    {
        let song = one(name);
        let story = Story { seconds: before, ..Story::default() };
        let nods = after_jumps(&song.sound, RATE, &song.beats, &story, &tos);
        // The jump itself can be in the middle of a nod.
        let first: Vec<_> = nods.iter().filter(|n| (0.5..4.0).contains(&n.2)).collect();
        let wrong: Vec<_> = first.iter().filter(|n| n.0.abs() > 0.05 && n.1 > 0.4).collect();
        println!("{name}, {before} s before: {} nods, {wrong:?}", first.len());
        assert!(wrong.is_empty(), "{name}, {before} s before: {wrong:?} of {}", first.len());
        assert!(before < 1.0 || first.len() >= 24, "{name}: he knows the beat, but nods {} times", first.len());
    }
}

/// `BEAT_SONG` as below but at 44,1 kHz, `BEAT_GRID` "first beat, seconds from one to the next", `BEAT_JUMPS` lines of
/// "heard from, seconds, places to jump to".
#[test]
#[ignore = "needs a song"]
fn a_real_song_after_a_jump() {
    let raw = std::fs::read(std::env::var("BEAT_SONG").unwrap()).unwrap();
    let sound: Vec<f32> = raw.as_chunks().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
    let numbers = |s: &str| s.split(',').map(|n| n.trim().parse().unwrap()).collect::<Vec<f64>>();
    let grid = numbers(&std::env::var("BEAT_GRID").unwrap());
    let end = sound.len() as f64 / f64::from(RATE);
    let beats: Vec<f64> = (0..).map(|n| grid[0] + f64::from(n) * grid[1]).take_while(|t| *t < end).collect();
    for line in std::env::var("BEAT_JUMPS").unwrap().split('\n') {
        let [from, seconds, tos @ ..] = &numbers(line)[..] else { panic!("{line}") };
        let story = Story { seeks: vec![(0.0, *from)], seconds: *seconds, ..Story::default() };
        let nods = after_jumps(&sound, RATE, &beats, &story, tos);
        println!("{seconds} s from {from}, then {tos:?}");
        for (off, down, since) in nods {
            println!("  {since:.2} s after it: {:+4.0} ms, {down:.2} down", off * 1000.0);
        }
    }
}

/// The song up to `at`, then so many seconds in which only a chord and a voice are heard, then `then` from its start.
/// Places of the beats and of the nods of a person go with it.
fn with_break(song: &Song, at: f64, seconds: f64, then: &Song) -> (Vec<f32>, Vec<f64>) {
    let rate = f64::from(RATE);
    let cut = (at * rate) as usize;
    let mut sound = song.sound[..cut].to_vec();
    let mut phases = [0.0f64; 4];
    sound.extend((0..(seconds * rate) as usize).map(|n| {
        let t = n as f64 / rate;
        let ends = (t.min(seconds - t) / 0.15).clamp(0.0, 1.0);
        let voice = 330.0 * 2f64.powf(((t * 0.9).sin() * 2.0 + (t * 2.3).sin()) / 12.0);
        let mut sum = 0.0;
        for (phase, hertz) in phases.iter_mut().zip([110.0, 164.8, 220.0, voice]) {
            *phase += std::f64::consts::TAU * hertz / rate;
            sum += phase.sin();
        }
        (sum * ends * (0.05 + 0.02 * (t * 1.7).sin())) as f32
    }));
    let back = sound.len() as f64 / rate;
    sound.extend(&then.sound);
    let beats = song.beats.iter().copied().filter(|b| *b < at).chain(then.beats.iter().map(|b| b + back)).collect();
    (sound, beats)
}

/// How soon he nods again after breaks of 4 to 60 seconds in one song: the bars until then, his wrong nods, how many there
/// are from the third bar on, and what was played.
fn after_breaks(name: &str) -> Vec<(f64, usize, usize, String)> {
    let song = one(name);
    let beat = (song.beats[song.beats.len() - 1] - song.beats[0]) / (song.beats.len() - 1) as f64;
    let bar = 4.0 * beat;
    let other = band::all(1.17, 5).into_iter().find(|s| s.name.starts_with(name)).unwrap();
    let mut all = Vec::new();
    for length in [4.0f64, 8.0, 16.0, 30.0, 60.0] {
        for (what, late, then) in
            [("same", 0.0, &song), ("half a beat later", 0.5 * beat, &song), ("other", 0.0, &other)]
        {
            for hint in [None, Some(60.0 / beat)] {
                let at = song.beats[0] + (12.0 / bar).ceil() * bar;
                let seconds = (length / bar).ceil() * bar + late - then.beats[0];
                let (sound, beats) = with_break(&song, at, seconds, then);
                let back = at + seconds + then.beats[0];
                let run = listen(&sound, RATE, &Story { hint, seconds: back + 14.0, ..Story::default() });
                let after = run.nods.iter().filter(|n| n.2 > back - 0.1 && n.1 > 0.3);
                let after: Vec<_> = after.map(|n| (n.2 - back, off(n.0, &beats).abs() < 0.05)).collect();
                let found = after.windows(2).find(|w| w[0].1 && w[1].1).map_or(99.0, |w| w[0].0);
                let wrong = after.iter().filter(|n| !n.1).count();
                let later = after.iter().filter(|n| n.0 > 2.0 * bar).count();
                all.push((found / bar, wrong, later, format!("{name}, {length} s, {what}, hint {}", hint.is_some())));
            }
        }
    }
    all
}

/// After a part without drums he is there again after about two bars, whatever beat comes then.
#[test]
fn he_nods_again_soon_after_a_part_without_drums() {
    let names = ["four on", "rock, snare", "half time", "breakbeat, 104", "trap", "shuffle"];
    let mut all: Vec<_> = std::thread::scope(|s| {
        let each = names.map(|name| s.spawn(move || after_breaks(name)));
        each.into_iter().flat_map(|t| t.join().unwrap()).collect()
    });
    all.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (bars, wrong, later, what) in &all {
        println!("{bars:5.2} bars, {wrong} wrong, {later} from the third bar on: {what}");
    }
    // The first right nod is a beat after the first right place for one when his head is still on its way.
    let late: Vec<_> = all.iter().filter(|w| w.0 > 2.2 || w.2 < 4).collect();
    assert!(late.is_empty(), "{} of {}: {:?}", late.len(), all.len(), &late[..late.len().min(6)]);
    let wrong: usize = all.iter().map(|w| w.1).sum();
    assert!(wrong < all.len() / 2, "{wrong} nods beside the beat");
}
