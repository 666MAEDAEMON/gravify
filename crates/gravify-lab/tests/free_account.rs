//! What somebody with a free account meets. The account is made up, see `docs/spec/free-account.md`.
use gravify_lab::{Lab, Setup, Step, Target};
use gravify_state::{Command, Effect, Event, PlayingKind, RightPanel};

fn free(page: &str, language: &str) -> Lab {
    let mut l = Lab::new(&Setup { page: page.into(), width: 1440, height: 900, ..Setup::default() }).unwrap();
    l.act(gravify_state::Action::Set(gravify_state::Setting::Language(language.into())));
    l.free();
    l.wait(300);
    l
}

fn has(l: &Lab, name: &str) -> bool {
    l.find(&Target::Name(name.into())).is_ok()
}

fn click(l: &mut Lab, name: &str) {
    l.step(&Step::Click(Target::Name(name.into()))).unwrap_or_else(|e| panic!("click {name}: {e}"));
    l.wait(400);
}

/// Songs of Spotify play with a free account too, so a failure has the same reasons as with Premium.
#[test]
fn a_free_account_meets_nothing_of_its_own() {
    let mut l = free("/playlist/x", "en");
    click(&mut l, "play-button");
    assert!(l.effects().iter().any(|e| matches!(e, Effect::Player(Command::PlayContext { .. } | Command::Resume))));
    l.event(Event::PlayerFailed);
    l.wait(400);
    let shown: Vec<_> = l.app().toasts.shown().iter().map(|toast| toast.text.clone()).collect();
    assert_eq!(shown, [gravify_state::Message::CantPlay]);
}

#[test]
fn an_advertisement_on_the_phone_is_shown_as_one() {
    let mut l = free("/", "en");
    l.far();
    let mut report = gravify_lab::fake::playing();
    std::sync::Arc::make_mut(report.playing.as_mut().unwrap()).kind = PlayingKind::Ad;
    l.event(Event::Player(Box::new(report)));
    l.wait(400);
    assert_eq!(l.app().panels.right_panel.open(), Some(RightPanel::NowPlaying));
    assert!(has(&l, "advertisement") && has(&l, "ad-controls") && has(&l, "ad-type-ad"));
    for one in gravify_state::BuiltIn::ALL {
        l.built_in(one.key(), true).unwrap();
    }
    l.event(Event::Player(Box::new({
        let mut report = gravify_lab::fake::playing();
        std::sync::Arc::make_mut(report.playing.as_mut().unwrap()).kind = PlayingKind::Ad;
        report.is_playing = true;
        report
    })));
    l.wait(2_000);
    let touched = |e: &&Effect| matches!(e, Effect::Player(_));
    assert_eq!(l.effects().iter().find(touched), None, "no extension touches it");
}
