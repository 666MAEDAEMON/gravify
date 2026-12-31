//! What the song controls outside the window show, and what a press on one of them means.

use gravify_model::{PlaylistItemContent, Uri};
use gravify_state::player::Playing;
use gravify_state::{Action, App, Change, Command, PlayingKind, Repeat, Shuffle};
use std::sync::Arc;
use std::time::Instant;

/// A song that is somewhere else than expected by more than this was moved by somebody.
const JUMP_MS: u64 = 1500;

/// The name of the window while nothing plays.
pub const PRODUCT: &str = "gravify";

/// A picture of the player at one moment. Between two of them the position is worked out.
#[derive(Clone, Debug)]
pub struct Now {
    pub playing: Option<Arc<Playing>>,
    pub is_playing: bool,
    /// False while another device plays.
    pub here: bool,
    pub can: Can,
    pub shuffle: bool,
    pub repeat: Repeat,
    /// `None` when the item cannot be liked or it is not known yet.
    pub liked: Option<bool>,
    pub duration_ms: u64,
    position_ms: u64,
    at: Instant,
    /// 0 while nothing moves.
    speed: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Can {
    pub play: bool,
    pub pause: bool,
    pub previous: bool,
    pub next: bool,
    pub seek: bool,
    pub shuffle: bool,
}

impl Now {
    pub fn nothing() -> Self {
        Self {
            playing: None,
            is_playing: false,
            here: true,
            can: Can::default(),
            shuffle: false,
            repeat: Repeat::Off,
            liked: None,
            duration_ms: 0,
            position_ms: 0,
            at: Instant::now(),
            speed: 0.0,
        }
    }

    pub fn of(app: &App, time: f64) -> Self {
        let p = &app.player;
        let Some(playing) = p.playing.clone() else { return Self { here: p.plays_here(), ..Self::nothing() } };
        let is_playing = p.is_playing.get();
        let liked = if playing.kind == PlayingKind::Ad { None } else { app.store.saved.get(playing.item.uri()) };
        Self {
            is_playing,
            here: p.plays_here(),
            can: Can {
                play: p.allowed.resume,
                pause: p.allowed.pause,
                previous: p.can_go_back(),
                next: p.allowed.next,
                seek: p.allowed.seek && p.duration_ms > 0,
                shuffle: p.allowed.shuffle,
            },
            shuffle: p.shuffle.get() != Shuffle::Off,
            repeat: p.repeat.get(),
            liked,
            duration_ms: p.duration_ms,
            position_ms: p.position_ms(time),
            at: Instant::now(),
            speed: if is_playing && !p.is_buffering { p.speed.get() } else { 0.0 },
            playing: Some(playing),
        }
    }

    pub fn position_ms(&self, at: Instant) -> u64 {
        let passed = at.saturating_duration_since(self.at).as_secs_f64() * 1000.0 * f64::from(self.speed);
        (self.position_ms + passed as u64).min(self.duration_ms)
    }

    pub fn same_item(&self, o: &Self) -> bool {
        match (&self.playing, &o.playing) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b) || (a.uid == b.uid && a.item == b.item && a.kind == b.kind),
            (None, None) => true,
            _ => false,
        }
    }

    /// Whether `self`, seen after `old`, tells nothing that `old` did not.
    pub fn follows(&self, old: &Self) -> bool {
        self.same_item(old)
            && (self.is_playing, self.here, self.can, self.shuffle) == (old.is_playing, old.here, old.can, old.shuffle)
            && (self.repeat, self.liked, self.duration_ms) == (old.repeat, old.liked, old.duration_ms)
            && self.speed == old.speed
            && self.position_ms.abs_diff(old.position_ms(self.at)) < JUMP_MS
    }

    pub fn title(&self) -> &str {
        match self.playing.as_ref().map(|p| &p.item) {
            Some(PlaylistItemContent::Track(t)) => &t.name,
            Some(PlaylistItemContent::Episode(e)) => &e.name,
            None => "",
        }
    }

    /// The show of an episode, or who publishes it.
    pub fn artist(&self) -> String {
        match self.playing.as_ref().map(|p| &p.item) {
            Some(PlaylistItemContent::Track(t)) => t.artist_names(),
            Some(PlaylistItemContent::Episode(e)) if e.show_name.is_empty() => e.publisher.to_string(),
            Some(PlaylistItemContent::Episode(e)) => e.show_name.to_string(),
            None => String::new(),
        }
    }

    pub fn album(&self) -> &str {
        match self.playing.as_ref().map(|p| &p.item) {
            Some(PlaylistItemContent::Track(t)) => t.album.as_ref().map_or("", |a| &a.name),
            _ => "",
        }
    }

    pub fn cover(&self, px: u32) -> Option<&str> {
        match &self.playing.as_ref()?.item {
            PlaylistItemContent::Track(t) => t.images.pick(px),
            PlaylistItemContent::Episode(e) => e.images.pick(px),
        }
    }

    /// What the taskbar and Alt+Tab call the window. Behavior: `docs/spec/window-and-native.md`, the measurements of the
    /// frame. What the official client does with several artists, episodes and ads is `unconfirmed`.
    pub fn window_title(&self) -> String {
        let (artist, title) = (self.artist(), self.title());
        match (artist.as_str(), title) {
            (_, "") => PRODUCT.into(),
            _ if !self.is_playing || self.is_ad() => PRODUCT.into(),
            ("", title) => title.into(),
            (artist, title) => format!("{artist} - {title}"),
        }
    }

    pub fn is_ad(&self) -> bool {
        self.playing.as_ref().is_some_and(|p| p.kind == PlayingKind::Ad)
    }

    pub fn uri(&self) -> Option<&Uri> {
        Some(self.playing.as_ref()?.item.uri())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Play,
    Pause,
    PlayPause,
    Stop,
    Next,
    Previous,
    Forward,
    Rewind,
    Like,
    /// The key that opens the music program.
    Show,
    Back,
    Onward,
}

impl Press {
    /// `code` is an `APPCOMMAND_*`. The browser keys only count while the window has the focus.
    pub fn from_command(code: u32, focused: bool) -> Option<Self> {
        Some(match code {
            1 if focused => Self::Back,
            2 if focused => Self::Onward,
            11 => Self::Next,
            12 => Self::Previous,
            13 => Self::Stop,
            14 => Self::PlayPause,
            16 => Self::Show,
            46 => Self::Play,
            47 => Self::Pause,
            49 => Self::Forward,
            50 => Self::Rewind,
            _ => return None,
        })
    }

    pub fn action(self, app: &App) -> Option<Action> {
        /// The step of the media controls. For the keys it is `unconfirmed`.
        const STEP_MS: i64 = 10_000;
        let p = &app.player;
        let playing = p.is_playing.get();
        match self {
            Self::Play => (!playing).then_some(Action::TogglePlay),
            Self::Pause | Self::Stop => playing.then_some(Action::TogglePlay),
            Self::PlayPause => Some(Action::TogglePlay),
            Self::Next => p.allowed.next.then_some(Action::Player(Command::Next)),
            Self::Previous => p.can_go_back().then_some(Action::Player(Command::Previous)),
            Self::Forward => Some(Action::SeekBy(STEP_MS)),
            Self::Rewind => Some(Action::SeekBy(-STEP_MS)),
            Self::Like => {
                let now = Now::of(app, 0.0);
                let (uri, liked) = (now.uri()?.clone(), now.liked?);
                Some(Action::Do(Change::Save { uris: [uri].into(), to: !liked }))
            }
            Self::Back => Some(Action::Travel(-1)),
            Self::Onward => Some(Action::Travel(1)),
            Self::Show => None,
        }
    }

    /// Play, pause and stop come from the same key.
    fn key(self) -> Self {
        if matches!(self, Self::Play | Self::Pause | Self::Stop) {
            Self::PlayPause
        } else {
            self
        }
    }
}

/// The three ways on which Windows reports one press of a media key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// The media transport controls.
    Controls,
    /// A message to every window that asked for it.
    Hook,
    /// A message to our window, which has the focus.
    Focus,
}

/// Lets one press through once.
#[derive(Debug, Default)]
pub struct Keys {
    hook: Option<(Press, Instant)>,
    last: Option<(Press, Way, Instant)>,
}

impl Keys {
    pub fn accept(&mut self, press: Press, way: Way, controls: bool, now: Instant) -> bool {
        let within = |at: Instant, ms: u128| now.saturating_duration_since(at).as_millis() < ms;
        if way == Way::Hook {
            if controls {
                return false;
            }
            // Also a dropped one moves the time on.
            let old = self.hook.replace((press, now));
            if old.is_some_and(|(p, at)| p == press && within(at, 50)) {
                return false;
            }
        }
        // The same press on another way. The official client is not known to look for that.
        if self.last.is_some_and(|(p, w, at)| w != way && p == press.key() && within(at, 300)) {
            return false;
        }
        self.last = Some((press.key(), way, now));
        true
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use gravify_model::{ArtistRef, Track};
    use gravify_state::player::Allowed;
    use gravify_state::{Answer, Event, Query, Report, SavedPanels};
    use std::time::Duration;

    pub fn report(id: &str) -> Report {
        let track =
            Track { uri: Uri::track(id), name: format!("Song {id}").into(), duration_ms: 200_000, ..Track::default() };
        let item = PlaylistItemContent::Track(Box::new(track));
        Report {
            playing: Some(Arc::new(Playing { item, uid: id.into(), kind: PlayingKind::Audio })),
            is_playing: true,
            duration_ms: 200_000,
            position_ms: 10_000,
            speed: 1.0,
            allowed: Allowed {
                resume: true,
                pause: true,
                next: true,
                previous: true,
                seek: true,
                ..Allowed::default()
            },
            ..Report::default()
        }
    }

    pub fn app(report: Report) -> App {
        let mut app = App::new(1600, &SavedPanels::default());
        app.handle(Event::SignedIn, 0.0);
        app.handle(Event::Player(Box::new(report)), 0.0);
        app
    }

    #[test]
    fn only_news_is_sent() {
        let mut app = app(report("a"));
        let first = Now::of(&app, 0.0);
        assert!(Now::of(&app, 0.0).follows(&first));
        // The same moment of the clock, but three seconds further in the song.
        assert!(!Now::of(&app, 3.0).follows(&first));
        let later = Now { at: first.at + Duration::from_secs(3), ..Now::of(&app, 3.0) };
        assert!(later.follows(&first));
        assert_eq!(first.position_ms(first.at + Duration::from_secs(3)), 13_000);
        assert_eq!(first.position_ms(first.at + Duration::from_secs(900)), 200_000);

        app.act(Action::TogglePlay, 0.0);
        let paused = Now::of(&app, 0.0);
        assert!(!paused.follows(&first));
        assert_eq!(paused.position_ms(paused.at + Duration::from_secs(9)), 10_000);
        app.handle(Event::Player(Box::new(report("b"))), 0.0);
        assert!(!Now::of(&app, 0.0).same_item(&first));
    }

    #[test]
    fn the_window_is_called_after_what_plays() {
        let title = |artists: &[&str], kind, is_playing| {
            let mut now = Now::of(&app(report("a")), 0.0);
            let artists = artists.iter().map(|n| ArtistRef { name: (*n).into(), ..ArtistRef::default() }).collect();
            let track = Track { uri: Uri::track("a"), name: "Song - a".into(), artists, ..Track::default() };
            let item = PlaylistItemContent::Track(Box::new(track));
            now.playing = Some(Arc::new(Playing { item, uid: "a".into(), kind }));
            now.is_playing = is_playing;
            now.window_title()
        };
        use PlayingKind::{Ad, Audio};
        assert_eq!(title(&["Band"], Audio, true), "Band - Song - a");
        assert_eq!(title(&["Band", "Guest"], Audio, true), "Band, Guest - Song - a");
        assert_eq!(title(&[], Audio, true), "Song - a", "a file without tags");
        assert_eq!(title(&["Band"], Audio, false), "gravify", "paused");
        assert_eq!(title(&["Shop"], Ad, true), "gravify");
        assert_eq!(Now::nothing().window_title(), "gravify");
    }

    #[test]
    fn a_press_does_what_the_player_allows() {
        let mut playing = app(report("a"));
        assert_eq!(Press::Play.action(&playing), None);
        assert_eq!(Press::Stop.action(&playing), Some(Action::TogglePlay));
        assert_eq!(Press::Next.action(&playing), Some(Action::Player(Command::Next)));
        assert_eq!(Press::Rewind.action(&playing), Some(Action::SeekBy(-10_000)));
        assert_eq!(Press::Next.action(&app(Report { allowed: Allowed::default(), ..report("a") })), None);

        // Not before it is known whether the song is liked.
        assert_eq!(Press::Like.action(&playing), None);
        let query = Query::Saved([Uri::track("a")].into());
        playing.act(Action::Want(query.clone()), 0.0);
        playing.handle(Event::Answer(query, Ok(Answer::Saved(vec![(Uri::track("a"), true)]))), 0.0);
        let unlike = Change::Save { uris: [Uri::track("a")].into(), to: false };
        assert_eq!(Press::Like.action(&playing), Some(Action::Do(unlike)));

        let nothing = App::new(1600, &SavedPanels::default());
        assert_eq!(Press::Previous.action(&nothing), None);
        assert_eq!(Press::Pause.action(&nothing), None);
    }

    #[test]
    fn a_media_key_counts_once() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut keys = Keys::default();
        // With the media controls on, the other global way is silent.
        assert!(keys.accept(Press::Pause, Way::Controls, true, at(0)));
        assert!(!keys.accept(Press::PlayPause, Way::Hook, true, at(5)));
        assert!(!keys.accept(Press::PlayPause, Way::Focus, true, at(10)));
        assert!(keys.accept(Press::Play, Way::Controls, true, at(100)), "a fast second press on the same way counts");
        assert!(keys.accept(Press::Next, Way::Focus, true, at(110)));

        let mut keys = Keys::default();
        assert!(keys.accept(Press::Next, Way::Hook, false, at(0)));
        assert!(!keys.accept(Press::Next, Way::Hook, false, at(40)));
        assert!(!keys.accept(Press::Next, Way::Hook, false, at(80)), "a dropped one moves the time on");
        assert!(keys.accept(Press::Previous, Way::Hook, false, at(81)));
        assert!(keys.accept(Press::Next, Way::Hook, false, at(200)));
    }

    #[test]
    fn the_browser_keys_go_back_and_forward_through_the_pages() {
        use gravify_state::Route;
        let mut app = app(report("a"));
        app.act(Action::Go(Route::LocalFiles.into()), 0.0);
        for (code, page) in [(1, Route::Home), (2, Route::LocalFiles)] {
            let action = Press::from_command(code, true).unwrap().action(&app).unwrap();
            app.act(action, 0.0);
            assert_eq!(app.page().route, page);
        }
    }

    #[test]
    fn browser_keys_need_the_focus() {
        assert_eq!(Press::from_command(1, false), None);
        assert_eq!(Press::from_command(2, true), Some(Press::Onward));
        assert_eq!(Press::from_command(14, false), Some(Press::PlayPause));
        assert_eq!(Press::from_command(48, true), None);
    }
}
