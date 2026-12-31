//! Device approval walks use invented values. The lab records browser effects without executing them.
use gravify_lab::{Lab, Setup, Step, Target};
use gravify_state::{App, Effect, Event, SignIn, SignInProblem};
use gravify_ui::{
    rust_glass::{vec2, Context},
    Interface,
};

fn shown(lab: &Lab, name: &str) -> bool {
    lab.find(&Target::Name(name.into())).is_ok()
}
fn click(lab: &mut Lab, name: &str) {
    lab.step(&Step::Click(Target::Name(name.into()))).unwrap();
}

#[test]
fn startup_never_offers_login_before_the_session_check() {
    let mut ui = Interface::new(App::new(800, &Default::default()));
    ui.marks = Some(vec![]);
    let mut ctx = Context::new();
    for frame in 0..2 {
        if frame == 1 {
            ui.event(Event::SignedIn, 0.1);
        }
        ctx.begin_frame(vec2(800., 600.), 1., frame as f64 * 0.1, &[]);
        let todo = ui.frame(&mut ctx);
        let has = |name: &str| ui.marks.as_ref().unwrap().iter().any(|m| m.name == name);
        assert!(!has("login-page") && !has("login-button"));
        assert_eq!(has("startup"), frame == 0);
        assert_eq!(has("main-view"), frame == 1);
        if frame == 0 {
            assert!(todo.effects.is_empty());
        }
        ctx.end_frame();
    }
}

#[test]
fn browser_approval_can_be_reopened_or_cancelled() {
    let mut lab = Lab::new(&Setup { width: 800, height: 600, ..Default::default() }).unwrap();
    lab.event(Event::SignedOut);
    assert!(shown(&lab, "login-page") && shown(&lab, "Close"));
    click(&mut lab, "login-button");
    assert!(shown(&lab, "loading") && !shown(&lab, "login-button"));
    assert_eq!(lab.effects().iter().filter(|e| matches!(e, Effect::SignIn)).count(), 1);
    lab.event(Event::SignIn(SignIn::Code {
        code: "ABCD-1234".into(),
        page: "https://example.test/link".into(),
        link: "https://example.test/approve".into(),
    }));
    assert!(shown(&lab, "login-code"));
    click(&mut lab, "login-page-link");
    click(&mut lab, "login-button");
    let urls: Vec<_> = lab
        .effects()
        .iter()
        .filter_map(|e| if let Effect::OpenUrl(url) = e { Some(url.as_str()) } else { None })
        .collect();
    assert_eq!(urls, ["https://example.test/approve", "https://example.test/link", "https://example.test/approve"]);
    lab.step(&Step::Key("Escape".into())).unwrap();
    assert!(lab.effects().contains(&Effect::CancelSignIn));
    assert!(!shown(&lab, "login-code"));
}

#[test]
fn login_can_retry_and_complete() {
    let mut lab = Lab::new(&Setup { width: 1200, height: 900, scale: 1.5, ..Default::default() }).unwrap();
    lab.event(Event::SignedOut);
    for why in [SignInProblem::Offline, SignInProblem::Denied, SignInProblem::Expired, SignInProblem::Other] {
        click(&mut lab, "login-button");
        lab.event(Event::SignIn(SignIn::Failed(why)));
        assert!(shown(&lab, "login-button") && !shown(&lab, "loading"));
    }
    click(&mut lab, "login-button");
    lab.event(Event::SignedIn);
    assert!(shown(&lab, "main-view") && !shown(&lab, "login-page"));
}
