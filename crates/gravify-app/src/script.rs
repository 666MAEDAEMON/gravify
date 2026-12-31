//! Lets the lab operate the real program without touching the desktop. Only in silent builds.
//!
//! `GRAVIFY_LAB_SCRIPT` names a file with lines such as `12.5 play spotify:album:…`, the seconds counted from the start.
//! What the player says is written to the standard output, without names or ids.

use gravify_state::player::Repeat;
use gravify_state::route::Location;
use gravify_state::{Action, App, Command, Setting, SettingsTask};
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Act(Action),
    /// Writes down the state.
    Look,
    Hide,
    Show,
    Mini,
    /// A made-up song of so many milliseconds begins, for the interface only. Nothing plays.
    Pretend(u64),
}

pub fn read(line: &str) -> Option<(Duration, Step)> {
    let mut words = line.split_whitespace();
    let at = Duration::try_from_secs_f64(words.next()?.parse().ok()?).ok()?;
    let verb = words.next()?;
    let arg = words.next().unwrap_or_default();
    let player = |c| Step::Act(Action::Player(c));
    let step = match verb {
        "go" => Step::Act(Action::Go(Location::parse(arg)?)),
        "open" => Step::Act(Action::Open(gravify_model::Uri::parse(arg).ok()?)),
        "play" => {
            let uri = gravify_model::Uri::parse(arg).ok()?;
            player(Command::PlayContext { uri, start: None, shuffle: None })
        }
        "toggle" => Step::Act(Action::TogglePlay),
        "next" => player(Command::Next),
        "previous" => player(Command::Previous),
        "seek" => Step::Act(Action::Seek(arg.parse().ok()?)),
        "back" => Step::Act(Action::Travel(-1)),
        "repeat-one" => player(Command::SetRepeat(Repeat::Track)),
        "look" => Step::Look,
        "icon" => Step::Act(Action::Set(Setting::Icon(arg.into()))),
        "restart" => Step::Act(Action::SettingsTask(SettingsTask::Restart)),
        "update" => Step::Act(Action::SettingsTask(SettingsTask::Update)),
        "hide" => Step::Hide,
        "show" => Step::Show,
        "mini" => Step::Mini,
        "pretend" => Step::Pretend(arg.parse().ok()?),
        _ => return None,
    };
    Some((at, step))
}

/// Starts the script, if there is one. `wake` is called after each step.
pub fn start(wake: impl Fn() + Send + 'static) -> Option<mpsc::Receiver<Step>> {
    let text = std::fs::read_to_string(std::env::var_os("GRAVIFY_LAB_SCRIPT")?).ok()?;
    let steps: Vec<_> = text.lines().filter_map(read).collect();
    let (tx, rx) = mpsc::channel();
    let began = Instant::now();
    std::thread::spawn(move || {
        for (at, step) in steps {
            std::thread::sleep(at.saturating_sub(began.elapsed()));
            if tx.send(step).is_err() {
                return;
            }
            wake();
        }
    });
    Some(rx)
}

pub fn pretend(duration_ms: u64) -> gravify_state::Report {
    let (uri, uid) = (gravify_model::Uri::track("pretend"), "pretend".into());
    let song = gravify_model::Track { uri, name: "Pretend".into(), duration_ms, ..Default::default() };
    let playing = gravify_state::player::Playing {
        item: gravify_model::PlaylistItemContent::Track(song.into()),
        uid,
        kind: gravify_state::PlayingKind::Audio,
    };
    gravify_state::Report {
        playing: Some(playing.into()),
        is_playing: true,
        duration_ms,
        speed: 1.,
        volume: Some(1.),
        ..Default::default()
    }
}

pub fn describe(app: &App, now: f64) -> String {
    let p = &app.player;
    let has = |b: bool, s: &'static str| if b { s } else { "-" };
    format!(
        "{now:.2} {} {} {} position {} of {} queue {} past {} messages {}",
        app.page().route.path().split('/').nth(1).unwrap_or_default(),
        has(p.playing.is_some(), "loaded"),
        has(p.is_playing.get(), "playing"),
        p.position_ms(now),
        p.duration_ms,
        p.queue.upcoming.len(),
        p.queue.history.as_ref().map_or(0, |h| h.len()),
        app.toasts.shown().len(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_a_time_and_a_step() {
        assert_eq!(read("1.5 next"), Some((Duration::from_millis(1500), Step::Act(Action::Player(Command::Next)))));
        assert_eq!(read("2 look"), Some((Duration::from_secs(2), Step::Look)));
        assert!(matches!(read("0 play spotify:album:a"), Some((_, Step::Act(Action::Player(_))))));
        assert_eq!(
            read("3 icon spotify"),
            Some((Duration::from_secs(3), Step::Act(Action::Set(Setting::Icon("spotify".into())))))
        );
        assert_eq!(read("4 pretend 90000"), Some((Duration::from_secs(4), Step::Pretend(90_000))));
        assert_eq!(read("x next"), None);
        assert_eq!(read("1 dance"), None);
    }
}
