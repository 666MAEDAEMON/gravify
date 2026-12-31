//! The song in Windows' own controls: the media flyout, the lock screen, keyboards and headsets. Behavior:
//! `docs/spec/window-and-native.md` section 3.3.

use super::now::{Now, Press, Way};
use super::{Ask, Asker};
use ::windows::core::{factory, Ref, Result, HSTRING};
use ::windows::Foundation::{TimeSpan, TypedEventHandler};
use ::windows::Media::{
    AutoRepeatModeChangeRequestedEventArgs, MediaPlaybackAutoRepeatMode, MediaPlaybackStatus, MediaPlaybackType,
    PlaybackPositionChangeRequestedEventArgs, ShuffleEnabledChangeRequestedEventArgs, SystemMediaTransportControls,
    SystemMediaTransportControlsButton as Key, SystemMediaTransportControlsButtonPressedEventArgs,
    SystemMediaTransportControlsTimelineProperties,
};
use ::windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream, RandomAccessStreamReference};
use ::windows::Win32::Foundation::HWND;
use ::windows::Win32::System::WinRT::ISystemMediaTransportControlsInterop;
use gravify_state::Repeat;
use std::time::{Duration, Instant};

/// How often the position is told while a song plays. Windows moves the bar by itself in between.
pub const TIMELINE: Duration = Duration::from_secs(5);

fn press(key: Key) -> Option<Press> {
    Some(match key {
        Key::Play => Press::Play,
        Key::Pause => Press::Pause,
        Key::Stop => Press::Stop,
        Key::Next => Press::Next,
        Key::Previous => Press::Previous,
        Key::FastForward => Press::Forward,
        Key::Rewind => Press::Rewind,
        _ => return None,
    })
}

fn repeat(mode: MediaPlaybackAutoRepeatMode) -> Repeat {
    match mode {
        MediaPlaybackAutoRepeatMode::Track => Repeat::Track,
        MediaPlaybackAutoRepeatMode::List => Repeat::Context,
        _ => Repeat::Off,
    }
}

fn mode(repeat: Repeat) -> MediaPlaybackAutoRepeatMode {
    match repeat {
        Repeat::Track => MediaPlaybackAutoRepeatMode::Track,
        Repeat::Context => MediaPlaybackAutoRepeatMode::List,
        Repeat::Off => MediaPlaybackAutoRepeatMode::None,
    }
}

fn span(ms: u64) -> TimeSpan {
    TimeSpan { Duration: ms as i64 * 10_000 }
}

fn millis(span: TimeSpan) -> u64 {
    (span.Duration / 10_000).max(0) as u64
}

pub struct Controls {
    smtc: SystemMediaTransportControls,
    shown: Now,
    /// The song the picture was set for.
    told: Option<Instant>,
}

impl Controls {
    pub fn new(window: HWND, app: &str, ask: &Asker) -> Result<Self> {
        let interop = factory::<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>()?;
        let smtc: SystemMediaTransportControls = unsafe { interop.GetForWindow(window)? };
        smtc.SetIsEnabled(false)?;
        smtc.DisplayUpdater()?.SetAppMediaId(&HSTRING::from(app))?;

        let to = ask.clone();
        smtc.ButtonPressed(&TypedEventHandler::new(
            move |_, e: Ref<'_, SystemMediaTransportControlsButtonPressedEventArgs>| {
                let e = e.ok()?;
                if let Some(press) = press(e.Button()?) {
                    to.ask(Ask::Press(press, Way::Controls));
                }
                Ok(())
            },
        ))?;
        let to = ask.clone();
        smtc.PlaybackPositionChangeRequested(&TypedEventHandler::new(
            move |_, e: Ref<'_, PlaybackPositionChangeRequestedEventArgs>| {
                let e = e.ok()?;
                to.ask(Ask::Seek(millis(e.RequestedPlaybackPosition()?)));
                Ok(())
            },
        ))?;
        let to = ask.clone();
        smtc.ShuffleEnabledChangeRequested(&TypedEventHandler::new(
            move |_, e: Ref<'_, ShuffleEnabledChangeRequestedEventArgs>| {
                let e = e.ok()?;
                to.ask(Ask::Shuffle(e.RequestedShuffleEnabled()?));
                Ok(())
            },
        ))?;
        let to = ask.clone();
        smtc.AutoRepeatModeChangeRequested(&TypedEventHandler::new(
            move |_, e: Ref<'_, AutoRepeatModeChangeRequestedEventArgs>| {
                let e = e.ok()?;
                to.ask(Ask::Repeat(repeat(e.RequestedAutoRepeatMode()?)));
                Ok(())
            },
        ))?;
        Ok(Self { smtc, shown: Now::nothing(), told: None })
    }

    /// Tells Windows what is new.
    pub fn show(&mut self, now: &Now) -> Result<()> {
        let old = std::mem::replace(&mut self.shown, now.clone());
        let s = &self.smtc;
        if now.playing.is_none() {
            if old.playing.is_some() {
                s.SetPlaybackStatus(MediaPlaybackStatus::Closed)?;
                s.DisplayUpdater()?.ClearAll()?;
                s.DisplayUpdater()?.Update()?;
                s.SetIsEnabled(false)?;
            }
            return Ok(());
        }
        let first = old.playing.is_none();
        if first {
            s.SetIsEnabled(true)?;
            s.SetIsChannelUpEnabled(false)?;
            s.SetIsChannelDownEnabled(false)?;
        }
        if first || now.can != old.can {
            s.SetIsPlayEnabled(now.can.play)?;
            s.SetIsPauseEnabled(now.can.pause)?;
            s.SetIsStopEnabled(now.can.pause)?;
            s.SetIsNextEnabled(now.can.next)?;
            s.SetIsPreviousEnabled(now.can.previous)?;
            s.SetIsFastForwardEnabled(now.can.seek)?;
            s.SetIsRewindEnabled(now.can.seek)?;
        }
        if first || now.shuffle != old.shuffle {
            s.SetShuffleEnabled(now.shuffle)?;
        }
        if first || now.repeat != old.repeat {
            s.SetAutoRepeatMode(mode(now.repeat))?;
        }
        if first || !now.same_item(&old) {
            let display = s.DisplayUpdater()?;
            display.SetType(MediaPlaybackType::Music)?;
            let music = display.MusicProperties()?;
            let artist = HSTRING::from(now.artist());
            music.SetTitle(&HSTRING::from(now.title()))?;
            music.SetArtist(&artist)?;
            music.SetAlbumTitle(&HSTRING::from(now.album()))?;
            // The state knows no artist of the album.
            music.SetAlbumArtist(&artist)?;
            // Better none than the one of the song before.
            display.SetThumbnail(None::<&RandomAccessStreamReference>)?;
            display.Update()?;
        }
        if first || now.is_playing != old.is_playing {
            let status = if now.is_playing { MediaPlaybackStatus::Playing } else { MediaPlaybackStatus::Paused };
            s.SetPlaybackStatus(status)?;
        }
        self.tell_position()
    }

    /// An encoded picture, as it came from the network.
    pub fn show_cover(&self, picture: &[u8]) -> Result<()> {
        if self.shown.playing.is_none() {
            return Ok(());
        }
        let stream = InMemoryRandomAccessStream::new()?;
        let writer = DataWriter::CreateDataWriter(&stream)?;
        writer.WriteBytes(picture)?;
        let stored = writer.StoreAsync()?;
        while stored.Status()?.0 == 0 {
            std::thread::sleep(Duration::from_millis(1));
        }
        stored.GetResults()?;
        writer.DetachStream()?;
        stream.Seek(0)?;
        let display = self.smtc.DisplayUpdater()?;
        display.SetThumbnail(&RandomAccessStreamReference::CreateFromStream(&stream)?)?;
        display.Update()
    }

    /// Called now and then. Tells the position again when it is time.
    pub fn tick(&mut self) {
        if self.shown.is_playing && self.told.is_none_or(|at| at.elapsed() >= TIMELINE) {
            let _ = self.tell_position();
        }
    }

    fn tell_position(&mut self) -> Result<()> {
        let (now, end) = (Instant::now(), span(self.shown.duration_ms));
        let timeline = SystemMediaTransportControlsTimelineProperties::new()?;
        timeline.SetStartTime(span(0))?;
        timeline.SetMinSeekTime(span(0))?;
        timeline.SetEndTime(end)?;
        timeline.SetMaxSeekTime(end)?;
        timeline.SetPosition(span(self.shown.position_ms(now)))?;
        self.told = Some(now);
        self.smtc.UpdateTimelineProperties(&timeline)
    }
}

impl Drop for Controls {
    fn drop(&mut self) {
        let _ = self.smtc.DisplayUpdater().and_then(|d| d.ClearAll().and_then(|_| d.Update()));
        let _ = self.smtc.SetIsEnabled(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seven_buttons_are_handled() {
        let all = (0..12).map(Key).filter_map(press).count();
        assert_eq!(all, 7);
        assert_eq!(press(Key::Record), None);
        assert_eq!(press(Key::ChannelUp), None);
    }

    #[test]
    fn repeat_and_times_go_there_and_back() {
        for r in [Repeat::Off, Repeat::Context, Repeat::Track] {
            assert_eq!(repeat(mode(r)), r);
        }
        assert_eq!(millis(span(183_250)), 183_250);
        assert_eq!(millis(TimeSpan { Duration: -5 }), 0);
    }
}
