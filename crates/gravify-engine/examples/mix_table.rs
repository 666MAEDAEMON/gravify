//! What is heard between invented songs with the tempos of a real list, old rule and new rule, both players. Plays nothing.
//!
//! cargo run -p gravify-engine --features silent --example mix_table [-- folder for the sound of each]

#[path = "../tests/songs/old.rs"]
mod old;
#[path = "../tests/songs/mod.rs"]
mod songs;

use gravify_model::*;
use songs::*;

fn line(name: &str, player: Player, a: &Ready, b: &Ready, recipe: Option<&TransitionRecipe>) -> String {
    let h = hear(player, a, b, recipe);
    let o = recipe.and_then(|r| r.overlap.as_ref());
    let preset = recipe.and_then(|r| r.preset.as_ref()).map_or("-".into(), |p| format!("{:?}", p.id));
    let beats = recipe.and_then(|r| apart(&a.made, &b.made, r)).map_or("-".into(), |ms| format!("{ms:.0}"));
    format!(
        "{name} {player:?}\t{}\t{preset}\t{}\t{:.1}\t{:.1}\t{:.1}\t{:.1}\t{}\t{}",
        o.map_or("-".into(), |o| format!(
            "{:.1} > {:.1}",
            f64::from(o.start_a_ms) / 1000.0,
            f64::from(o.start_b_ms) / 1000.0
        )),
        o.and_then(|o| o.duration_bars).map_or("-".into(), |b| b.to_string()),
        o.map_or(0.0, |o| f64::from(o.duration_ms) / 1000.0),
        h.both,
        h.over,
        h.basses,
        h.levels.map(|l| format!("{l:.1}")).join(" / "),
        beats,
    )
}

/// From seven seconds before to twelve after the transition, without playing it.
fn save(folder: &str, name: &str, player: Player, a: &Ready, b: &Ready, recipe: &TransitionRecipe) {
    let o = recipe.overlap.as_ref().unwrap();
    let from = (o.start_a_ms as u64).saturating_sub(7_000);
    let seconds = f64::from(o.duration_ms) / 1000.0 + 19.0;
    let songs = [(&a.file, a.made.uri(), a.ms), (&b.file, b.made.uri(), b.ms)];
    let sound = render(player, songs, Some(recipe), from, seconds);
    std::fs::write(format!("{folder}/{name}.wav"), wav(&sound.iter().step_by(2).copied().collect::<Vec<_>>(), 1))
        .unwrap();
}

fn main() {
    let songs: Vec<Ready> = std::thread::scope(|s| {
        let all: Vec<_> = list().into_iter().map(|made| s.spawn(|| Ready::new(made))).collect();
        all.into_iter().map(|t| t.join().unwrap()).collect()
    });
    if let Some(folder) = std::env::args().nth(1) {
        for (i, at) in [0, 1, 2, 5, 3, 6].into_iter().enumerate() {
            let (a, b) = (&songs[at], &songs[at + 1]);
            let old = old::recipe(&a.made.uri(), a.ms, Some(&a.audio), &b.made.uri(), b.ms, Some(&b.audio));
            let name = format!("{}-{}-den-{}-e", i + 1, a.made.bpm, b.made.bpm);
            save(&folder, &format!("{name}-once"), Player::Borrowed, a, b, &old);
            save(&folder, &format!("{name}-sonra"), Player::Borrowed, a, b, &auto(a, b).unwrap());
            if at == 1 {
                save(&folder, &format!("{name}-sonra-kendi-calarimiz"), Player::Own, a, b, &auto(a, b).unwrap());
            }
        }
        return;
    }
    println!("pair\trule player\tleave > enter\tpreset\tbars\tseconds\tboth\tover bass\tbasses\tbefore / mean / least / after\tbeats apart");
    let mut cases: Vec<(String, &Ready, &Ready, Option<TransitionRecipe>)> = Vec::new();
    for pair in songs.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        let name = format!("{}>{}", a.made.bpm, b.made.bpm);
        let old = old::recipe(&a.made.uri(), a.ms, Some(&a.audio), &b.made.uri(), b.ms, Some(&b.audio));
        cases.push((format!("{name}\told"), a, b, Some(old)));
        cases.push((format!("{name}\tnew"), a, b, auto(a, b)));
    }
    cases.push(("116>129\tclosed".into(), &songs[2], &songs[3], None));
    // Three at a time: the computer is used by somebody.
    for some in cases.chunks(3) {
        let lines: Vec<String> = std::thread::scope(|s| {
            let work = |c: &'_ (String, &Ready, &Ready, Option<TransitionRecipe>)| {
                [Player::Borrowed, Player::Own].map(|p| line(&c.0, p, c.1, c.2, c.3.as_ref())).join("\n")
            };
            let all: Vec<_> = some.iter().map(|c| s.spawn(move || work(c))).collect();
            all.into_iter().map(|t| t.join().unwrap()).collect()
        });
        println!("{}", lines.join("\n"));
    }
}
