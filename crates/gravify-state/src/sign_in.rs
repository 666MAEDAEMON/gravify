//! Signing in with a code: the program shows it, the user approves it in the browser, and the password never comes near us.

use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignInProblem {
    /// The code was not used in time.
    Expired,
    Denied,
    Offline,
    /// The session was ended elsewhere, or by Spotify. Nobody chose "Log out" here.
    Ended,
    /// No system keyring (Secret Service / Keychain) is available to store the session safely.
    NoSecureStorage,
    Other,
}

/// Where signing in stands. It only matters while nobody is signed in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum SignIn {
    #[default]
    Idle,
    /// The code has been asked for.
    Starting,
    Code {
        code: Arc<str>,
        /// The page that takes the code.
        page: Arc<str>,
        /// The same page with the code filled in.
        link: Arc<str>,
    },
    Failed(SignInProblem),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Action, App, Effect, Event};

    fn code() -> SignIn {
        SignIn::Code { code: "ABCD".into(), page: "https://x.test".into(), link: "https://x.test?c=ABCD".into() }
    }

    #[test]
    fn the_browser_opens_once_with_the_code_and_the_end_forgets_it() {
        let mut a = App::new(1200, &Default::default());
        a.handle(Event::SignedOut, 0.0);
        assert_eq!(a.act(Action::SignIn, 1.0), [Effect::SignIn]);
        assert_eq!(a.sign_in, SignIn::Starting);
        assert!(a.act(Action::SignIn, 1.1).is_empty(), "a second click starts nothing");
        assert_eq!(a.handle(Event::SignIn(code()), 2.0), [Effect::OpenUrl("https://x.test?c=ABCD".into())]);
        a.handle(Event::SignedIn, 9.0);
        assert_eq!(a.sign_in, SignIn::Idle);
    }

    #[test]
    fn a_session_that_ended_by_itself_is_not_taken_for_a_first_start() {
        let mut a = App::new(1200, &Default::default());
        a.handle(Event::SignedOut, 0.0);
        assert_eq!(a.sign_in, SignIn::Idle, "nobody was signed in yet");
        a.handle(Event::SignedIn, 1.0);
        a.handle(Event::SignedOut, 2.0);
        assert_eq!(a.sign_in, SignIn::Failed(SignInProblem::Ended));
        assert_eq!(a.act(Action::SignIn, 3.0), [Effect::SignIn]);
        a.handle(Event::SignedIn, 4.0);
        assert_eq!(a.act(Action::LogOut, 5.0), [Effect::LogOut]);
        a.handle(Event::SignedOut, 6.0);
        assert_eq!(a.sign_in, SignIn::Idle, "the user wanted it");
    }

    #[test]
    fn a_cancelled_or_failed_attempt_can_be_repeated() {
        let mut a = App::new(1200, &Default::default());
        a.handle(Event::SignedOut, 0.0);
        a.act(Action::SignIn, 1.0);
        assert_eq!(a.act(Action::CancelSignIn, 2.0), [Effect::CancelSignIn]);
        assert!(a.handle(Event::SignIn(code()), 2.1).is_empty(), "an answer after cancelling opens nothing");
        assert_eq!(a.sign_in, SignIn::Idle);
        a.act(Action::SignIn, 3.0);
        a.handle(Event::SignIn(SignIn::Failed(SignInProblem::Expired)), 4.0);
        assert_eq!(a.act(Action::SignIn, 5.0), [Effect::SignIn]);
    }
}
