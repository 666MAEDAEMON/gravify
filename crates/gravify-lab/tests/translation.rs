//! No network, accounts or recorded lyrics.
use gravify_lab::{Lab, Setup, Step, Target};
use gravify_model::{LyricLine, Lyrics, LyricsAlternative};
use gravify_state::{
    translation::{Phase, Preferences, Provider, Request, Update},
    Answer, Effect, Event,
};
use rust_glass::paint::{Mark, Painted};

fn show(native: bool, scale: f32) -> Lab {
    let mut lab = Lab::new(&Setup {
        page: "/lyrics".into(),
        width: (1250. * scale) as u32,
        height: (820. * scale) as u32,
        scale,
        ..Setup::default()
    })
    .unwrap();
    let uri = lab.app().player.playing.as_ref().unwrap().item.uri().clone();
    let mut lyrics = Lyrics {
        lines: ["The clock is on the shelf.", "La la la", "♪", "The clock is on the shelf."]
            .into_iter()
            .map(|s| LyricLine { words: s.into(), ..Default::default() })
            .collect(),
        ..Default::default()
    };
    if native {
        lyrics.alternatives.push(LyricsAlternative {
            language: "tr-TR".into(),
            lines: ["Saat rafta.", "La la la", "♪", "Saat rafta."].map(Into::into).into(),
        });
    }
    lab.seed_lyrics(uri, Ok(Answer::Lyrics(lyrics)));
    assert!(lab.find(&name("lyrics-translate")).is_err(), "English target should not show for English text");
    lab.event(Event::Translation(Update::Settings(Preferences { target: "tr".into(), ..Default::default() })));
    lab
}
fn name(id: &str) -> Target {
    Target::Name(id.into())
}
fn click(l: &mut Lab, id: &str) {
    l.step(&Step::Hover(name(id))).unwrap();
    l.wait(220);
    l.step(&Step::Click(name(id))).unwrap();
}
#[test]
fn native_translation_is_aligned_and_never_leaves_the_app() {
    for scale in [1., 1.25, 1.5] {
        let mut l = show(true, scale);
        click(&mut l, "lyrics-translate");
        assert_eq!(l.app().translation.phase, Phase::Ready);
        assert!(l.app().translation.lines[1].is_empty() && l.app().translation.lines[2].is_empty());
        assert!(!l.effects().iter().any(|e| matches!(e, Effect::Translation(Request::Translate { .. }))));
        let a = l.find(&name("lyrics-line")).unwrap();
        let b = l.find(&name("lyrics-translation-line")).unwrap();
        let c = l.find(&name("lyrics-line#1")).unwrap();
        assert!(a.y < b.y && b.y < c.y);
        click(&mut l, "lyrics-translate");
        assert_eq!(l.app().translation.phase, Phase::Off);
        assert!(l.find(&name("lyrics-translation-line")).is_err());
    }
}
/// How much of the words of the switch can be seen.
fn switch(l: &Lab) -> f32 {
    let words = |m: &&Mark| matches!(&m.what, Painted::Text(t) if t.starts_with("Translating to "));
    l.painted().iter().filter(words).map(|m| m.alpha).fold(0., f32::max)
}
/// `docs/spec/lyrics.md`, 4.3: hidden at first, there while the pointer is over the lyrics.
#[test]
fn a_translation_that_is_there_leaves_its_switch_hidden_until_the_pointer_comes() {
    let mut l = show(true, 1.);
    click(&mut l, "lyrics-translate");
    assert_eq!(l.app().translation.phase, Phase::Ready);
    l.wait(400);
    assert!(switch(&l) > 0.8);
    l.step(&Step::Hover(Target::At(5., 60.))).unwrap();
    l.wait(400);
    assert_eq!(switch(&l), 0.);
    l.step(&Step::Hover(name("lyrics-line"))).unwrap();
    l.wait(400);
    assert!(switch(&l) > 0.8);
}
#[test]
fn progress_partial_output_failure_retry_and_stop() {
    let mut l = show(false, 1.);
    click(&mut l, "lyrics-translate");
    let n = l
        .effects()
        .iter()
        .find_map(|e| match e {
            Effect::Translation(Request::Translate { serial, from, to, .. }) if from == "en" && to == "tr" => {
                Some(*serial)
            }
            _ => None,
        })
        .unwrap();
    l.event(Event::Translation(Update::Download(n, "en-tr".into(), 55)));
    assert!(matches!(l.app().translation.phase, Phase::Downloading(_, 55)));
    l.event(Event::Translation(Update::Line(n, 0, "Saat rafta.".into())));
    assert!(l.find(&name("lyrics-translation-line")).is_ok());
    l.event(Event::Translation(Update::Error(n, "Model unavailable")));
    assert!(l.find(&name("lyrics-translation-error")).is_ok());
    click(&mut l, "lyrics-translate");
    l.event(Event::Translation(Update::Finished(n)));
    assert_eq!(l.app().translation.phase, Phase::Translating);
    click(&mut l, "lyrics-translate");
    assert!(l.effects().contains(&Effect::Translation(Request::Cancel)));
}
#[test]
fn opt_in_and_model_deletion_are_explicit() {
    let mut l = Lab::new(&Setup { page: "/preferences".into(), ..Setup::default() }).unwrap();
    l.event(Event::Translation(Update::Settings(Preferences {
        target: "es".into(),
        models: vec![("en-tr".into(), 21123456)],
        ..Default::default()
    })));
    // It is the last section of the page. The search leaves only this one.
    click(&mut l, "settings-search-button");
    l.step(&Step::Type("lyrics tr".into())).unwrap();
    assert!(l.find(&name("Audio quality")).is_err());
    click(&mut l, "translation-provider:MyMemory");
    assert!(!l.effects().iter().any(|e| matches!(e, Effect::Translation(_))));
    click(&mut l, "translation-save");
    assert!(l
        .effects()
        .iter()
        .any(|e| matches!(e, Effect::Translation(Request::Save { provider: Provider::MyMemory, .. }))));
    l.event(Event::Translation(Update::Settings(Preferences {
        target: "en".into(),
        models: vec![("en-tr".into(), 21123456)],
        ..Default::default()
    })));
    click(&mut l, "translation-delete:en-tr");
    assert!(l.effects().contains(&Effect::Translation(Request::Delete("en-tr".into()))));
}
