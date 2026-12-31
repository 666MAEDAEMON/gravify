//! What is heard when gravify itself chooses how one song goes over into the next, in both players. The songs are invented,
//! see `songs`. The whole table comes from `examples/mix_table.rs`.

mod songs;

use gravify_model::{TransitionPreset, TransitionRecipe};
use songs::{apart, auto, hear, list, End, Heard, Made, Player, Ready};

fn both(a: &Ready, b: &Ready) -> (TransitionRecipe, [Heard; 2]) {
    let recipe = auto(a, b).expect("they are blended");
    let heard = [Player::Borrowed, Player::Own].map(|p| hear(p, a, b, Some(&recipe)));
    (recipe, heard)
}

fn even(heard: &Heard, why: &str) {
    let [before, meanwhile, least, after] = heard.levels;
    let quieter = before.min(after);
    assert!(least > quieter - 4.0, "{why}: there is a hole: {heard:?}");
    assert!(meanwhile < before.max(after) + 2.0, "{why}: it gets too loud: {heard:?}");
}

/// With the old rule these were heard together for one or two seconds, and some with silence in between.
#[test]
fn every_pair_of_the_list_is_heard_together_with_one_bass_and_without_a_hole() {
    let songs: Vec<Ready> = std::thread::scope(|s| {
        let all: Vec<_> = list().into_iter().map(|made| s.spawn(|| Ready::new(made))).collect();
        all.into_iter().map(|t| t.join().unwrap()).collect()
    });
    for pair in songs.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        let why = format!("{} to {}", a.made.bpm, b.made.bpm);
        let (recipe, heard) = both(a, b);
        let long = f64::from(recipe.overlap.as_ref().unwrap().duration_ms) / 1000.0;
        assert!(long >= 5.0, "{why}: {long} s");
        for h in &heard {
            assert!(h.over > 0.45 * long && h.over > 4.0, "{why}: {h:?} of {long} s");
            assert!(h.basses < 1.0, "{why}: two basses: {h:?}");
            even(h, &why);
        }
        if recipe.overlap.as_ref().unwrap().is_beatmatched {
            let off = apart(&a.made, &b.made, &recipe).unwrap();
            assert!(off < 15.0, "{why}: the beats are {off} ms apart");
        }
    }
}

/// Neither the silence after a song nor a long quiet beginning is mixed with anything.
#[test]
fn a_fade_out_and_a_quiet_beginning_leave_no_hole() {
    let song = |name, parts, end| Made { name, seconds: 140.0, bpm: 120.0, first: 0.0, key: "8A", parts, end };
    let fades = Ready::new(song("fades", &[(0.0, 0.0, true)], End::Fade(18.0, 3.0)));
    let slow = Ready::new(song("slow", &[(0.0, -30.0, false), (24.0, 0.0, true)], End::Stop(1.0)));
    let (recipe, heard) = both(&fades, &slow);
    let overlap = recipe.overlap.unwrap();
    assert!((overlap.start_b_ms - 24_000).abs() < 30, "{overlap:?}");
    for h in &heard {
        even(h, "fade-out");
        assert!(h.over > 8.0, "{h:?}");
    }
}

#[test]
fn a_song_without_a_beat_is_heard_with_the_next_one() {
    let song = |name, bpm, end| {
        let parts = &[(0.0, 0.0, true)];
        Made { name, seconds: 120.0, bpm, first: 0.0, key: "8A", parts, end }
    };
    let (pads, drums) =
        (Ready::new(song("pads", 0.0, End::Stop(2.0))), Ready::new(song("drums", 120.0, End::Stop(1.0))));
    let (recipe, heard) = both(&pads, &drums);
    assert!(!recipe.overlap.as_ref().unwrap().is_beatmatched);
    assert_eq!(recipe.preset.unwrap().id, TransitionPreset::BassSwap);
    assert!(heard.iter().all(|h| h.over > 4.0), "{heard:?}");
    // The borrowed player leaves a little of a bass that sounds all the time.
    assert!(heard[0].basses < 2.5 && heard[1].basses < 1.0, "{heard:?}");
}
