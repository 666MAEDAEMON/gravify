//! What a free account is told when music does not play here. Nothing is refused because of the account: every order goes
//! to the player, and only what comes of it is put into other words. See `docs/spec/free-account.md`.

use crate::app::Message;
use crate::player::StartAt;
use crate::{Action, App, Command, RightPanel};
use gravify_model::{Uri, UriKind};

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Free {
    told: bool,
    /// The last order was for a file of this PC or for something else that is no song of Spotify.
    other: bool,
}

/// A podcast, or a file of this PC. For both a failure has other reasons.
fn is_other(uri: &Uri) -> bool {
    matches!(uri.kind(), UriKind::Local | UriKind::Episode | UriKind::Show | UriKind::Audiobook | UriKind::Chapter)
        || uri.is_your_episodes()
        || uri.as_str() == "spotify:collection:local-files"
}

impl App {
    /// `false` as long as nobody said so.
    pub fn is_free(&self) -> bool {
        let product = self.store.account.view(&()).ready().and_then(|account| account.product.as_deref());
        product.is_some_and(|product| product.eq_ignore_ascii_case("free") || product.eq_ignore_ascii_case("open"))
    }

    pub(crate) fn note_file(&mut self, command: &Command) {
        self.free.other = match command {
            Command::PlayContext { start: Some(StartAt::Item(uri)), .. } | Command::PlayContext { uri, .. } => {
                is_other(uri)
            }
            Command::PlayItems { items, start, .. } => items.get(*start).is_some_and(is_other),
            _ => self.player.playing.as_ref().is_some_and(|playing| is_other(playing.item.uri())),
        };
    }

    pub(crate) fn tell_failure(&mut self, now: f64) {
        if !self.is_free() || self.free.other || !self.online || !self.player.plays_here() {
            self.toasts.show(Message::CantPlay, None, now);
            return;
        }
        let first = !std::mem::replace(&mut self.free.told, true);
        let devices = Action::RightButton { panel: RightPanel::Devices, same_subject: true };
        let closed = self.panels.right_panel.open() != Some(RightPanel::Devices);
        self.toasts.show(Message::NeedsPremium { first }, closed.then_some(devices), now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Answer;
    use crate::{Event, Query};

    fn app(product: &str) -> App {
        let mut app = App::new(1440, &Default::default());
        app.handle(Event::SignedIn, 0.);
        app.act(Action::Want(Query::Account), 0.);
        let account = gravify_model::AccountProfile { product: Some(product.into()), ..Default::default() };
        app.handle(Event::Answer(Query::Account, Ok(Answer::Account(account))), 0.);
        app
    }

    /// The order always goes out. Then it fails.
    fn fails(app: &mut App, uri: Uri, now: f64) -> Message {
        let play = Command::PlayItems { context: None, items: [uri].into(), start: 0 };
        let effects = app.act(Action::Player(play), now);
        assert!(effects.iter().any(|e| matches!(e, crate::Effect::Player(Command::PlayItems { .. }))));
        app.handle(Event::PlayerFailed, now + 1.);
        app.toasts.shown().last().unwrap().text.clone()
    }

    #[test]
    fn a_free_account_is_told_once_what_works_and_then_only_why() {
        let mut free = app("free");
        assert_eq!(fails(&mut free, Uri::track("a"), 0.), Message::NeedsPremium { first: true });
        let id = free.toasts.shown()[0].id;
        free.act(Action::ToastAction(id), 2.);
        assert_eq!(free.panels.right_panel.open(), Some(RightPanel::Devices));
        assert_eq!(fails(&mut free, Uri::track("b"), 20.), Message::NeedsPremium { first: false });
        assert!(free.toasts.shown().last().unwrap().action.is_none(), "the devices are open");
        let mut premium = app("premium");
        assert_eq!(fails(&mut premium, Uri::track("a"), 0.), Message::CantPlay);
    }

    #[test]
    fn files_podcasts_and_other_devices_fail_for_their_own_reasons() {
        let mut free = app("free");
        for uri in ["spotify:local:a:b:c:200", "spotify:episode:e"] {
            assert_eq!(fails(&mut free, Uri::parse(uri).unwrap(), 0.), Message::CantPlay);
        }
        let device = crate::Device { active: true, ..Default::default() };
        free.handle(Event::Devices([device].into()), 10.);
        assert_eq!(fails(&mut free, Uri::track("a"), 10.), Message::CantPlay);
    }
}
