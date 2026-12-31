use gravify_ext::{
    AppEvent, ExtensionHost, PlaybackCommand, PlaybackState, PositionSync, PositionSyncReason, QueueSummary,
    RepeatMode, SpotifyImageId, TrackInfo,
};
use gravify_model::{PlaylistItemContent as Item, Uri, UriKind};
use gravify_state::{player::Playing, Action, Command, Player, QueueRow, Repeat, Shuffle};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct Now {
    current: Option<Arc<Playing>>,
    upcoming: Arc<[QueueRow]>,
    state: PlaybackState,
    seek: bool,
}

fn track(item: &Item) -> TrackInfo {
    let (name, artists, album, parent, explicit, images) = match item {
        Item::Track(t) => (
            &t.name,
            t.artists.iter().map(|a| a.name.to_string()).collect(),
            t.album.as_ref().map_or_else(String::new, |a| a.name.to_string()),
            t.album.as_ref().map(|a| &a.uri),
            t.explicit,
            &t.images,
        ),
        Item::Episode(e) => (
            &e.name,
            vec![e.publisher.to_string()],
            e.show_name.to_string(),
            e.show_uri.as_ref(),
            e.explicit,
            &e.images,
        ),
    };
    TrackInfo {
        uri: item.uri().as_str().into(),
        id: item.uri().id().into(),
        name: name.to_string(),
        artists,
        album,
        album_id: parent.map(|u| u.id().into()),
        duration_ms: item.duration_ms(),
        explicit,
        image_id: images
            .largest()
            .and_then(|url| url.strip_prefix("https://i.scdn.co/image/"))
            .and_then(|hash| SpotifyImageId::parse(hash).ok()),
    }
}

impl Now {
    pub fn snapshot(p: &Player, time: f64, seek: bool) -> Self {
        Self {
            current: p.playing.clone(),
            upcoming: p.queue.upcoming.clone(),
            seek,
            state: PlaybackState {
                is_playing: p.is_playing.get(),
                position_ms: p.position_ms(time),
                volume: p.volume.get().unwrap_or_default(),
                shuffle: p.shuffle.get() != Shuffle::Off,
                repeat: match p.repeat.get() {
                    Repeat::Off => RepeatMode::Off,
                    Repeat::Track => RepeatMode::Track,
                    Repeat::Context => RepeatMode::Context,
                },
            },
        }
    }
    pub(super) fn publish(&self, h: &ExtensionHost, old: Option<&Self>) {
        let changed = old.is_none_or(|o| o.current != self.current);
        let playing = old.is_none_or(|o| o.state.is_playing != self.state.is_playing);
        if changed || old.is_none_or(|o| !Arc::ptr_eq(&o.upcoming, &self.upcoming)) {
            let current = self.current.as_ref().map(|p| track(&p.item));
            if changed {
                h.dispatch_event(AppEvent::TrackChanged(current.clone()));
            }
            h.dispatch_event(AppEvent::QueueChanged(QueueSummary {
                current,
                upcoming: self.upcoming.iter().take(50).map(|row| track(&row.item)).collect(),
            }));
        }
        if changed
            || playing
            || self.seek
            || old.is_some_and(|o| {
                o.state.repeat != self.state.repeat
                    || o.state.volume != self.state.volume
                    || o.state.shuffle != self.state.shuffle
            })
        {
            h.dispatch_event(AppEvent::PlaybackChanged(self.state.clone()));
        }
        if changed || playing || self.seek {
            let reason = if changed {
                PositionSyncReason::TrackChange
            } else if playing {
                PositionSyncReason::PlayStateChange
            } else {
                PositionSyncReason::Seek
            };
            h.dispatch_event(AppEvent::PositionSynced(PositionSync {
                position_ms: self.state.position_ms,
                duration_ms: self.current.as_ref().map_or(0, |p| p.item.duration_ms()),
                reason,
            }));
        }
    }
}

pub fn player_action(cmd: PlaybackCommand, p: &Player) -> Option<Action> {
    use PlaybackCommand::*;
    let a = p.allowed;
    Some(match cmd {
        Play if !p.is_playing.get() && a.resume => Action::TogglePlay,
        Pause if p.is_playing.get() && a.pause => Action::TogglePlay,
        TogglePlay => Action::TogglePlay,
        Next if a.next => Action::Player(Command::Next),
        Previous if a.previous => Action::Player(Command::Previous),
        Seek { position_ms } if a.seek => Action::Seek(position_ms.min(p.duration_ms)),
        SetVolume { volume } if p.volume.get().is_some() && volume.is_finite() => {
            Action::SetVolume(volume.clamp(0., 1.))
        }
        SetShuffle { enabled } if a.shuffle => Action::SetShuffle(if enabled { Shuffle::On } else { Shuffle::Off }),
        SetRepeat { mode } => Action::Player(Command::SetRepeat(match mode {
            RepeatMode::Off if a.repeat_track || a.repeat_context => Repeat::Off,
            RepeatMode::Track if a.repeat_track => Repeat::Track,
            RepeatMode::Context if a.repeat_context => Repeat::Context,
            _ => return None,
        })),
        AddToQueue { uri } if a.queue => {
            let uri = Uri::from_api(&uri)?;
            if !matches!(uri.kind(), UriKind::Track | UriKind::Episode) {
                return None;
            }
            Action::Player(Command::AddToQueue([uri].into()))
        }
        _ => return None,
    })
}
