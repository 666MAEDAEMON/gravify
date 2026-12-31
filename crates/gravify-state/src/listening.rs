//! Player snapshots and the additional information shown alongside playback.

use crate::player::Context;
use crate::store::Text;
use gravify_model::{EntityCard, ImageSet, PlaylistItemContent, ProfilePerson, Track};
use std::sync::Arc;

/// Where the player found this occurrence of an item.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum QueueSource {
    User,
    #[default]
    Context,
    Suggestion,
    Autoplay,
}

/// One occurrence keeps its uid when moved, even among copies of the same track.
#[derive(Clone, Debug, PartialEq)]
pub struct QueueRow {
    pub queued_by: Option<Text>,
    pub uid: Text,
    pub item: PlaylistItemContent,
    pub source: QueueSource,
}

/// The current item is in Player::playing, followed by upcoming rows in play order and a separate newest-first history.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Queue {
    pub current_source: QueueSource,
    /// User rows come first, then context and autoplay.
    pub upcoming: Arc<[QueueRow]>,
    /// None while history has not arrived.
    pub history: Option<Arc<[QueueRow]>>,
}

impl crate::Player {
    /// Repeat-all hides the autoplay tail immediately, even before the next queue report.
    pub fn upcoming(&self) -> &[QueueRow] {
        let rows = &self.queue.upcoming;
        if self.repeat.get() == crate::Repeat::Context {
            &rows[..rows.partition_point(|row| row.source != QueueSource::Autoplay)]
        } else {
            rows
        }
    }
}

impl Queue {
    pub fn sections(&self) -> (&[QueueRow], &[QueueRow]) {
        self.upcoming.split_at(self.upcoming.partition_point(|r| r.source == QueueSource::User))
    }
}

/// One Connect destination uses the id accepted by Command::TransferTo.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Device {
    pub id: Text,
    pub name: Text,
    /// Connect device type, for example COMPUTER or SPEAKER.
    pub kind: Text,
    pub local: bool,
    pub active: bool,
    pub connecting: bool,
    pub other_network: bool,
    pub restricted: bool,
    pub offline: bool,
    /// It plays the transitions of mixed playlists.
    pub supports_playlist_mixing: bool,
    pub last_transfer_ms: Option<u64>,
}

/// One listening activity entry has an age measured when the runtime received the feed.
#[derive(Clone, Debug, Default)]
pub struct Activity {
    pub user: ProfilePerson,
    pub track: Track,
    /// Only a context the listener can open, otherwise fall back to the album.
    pub context: Option<Context>,
    pub playing: Option<bool>,
    pub age_ms: u64,
}

impl Activity {
    pub fn live(&self, elapsed_ms: u64) -> bool {
        self.playing.unwrap_or(self.age_ms.saturating_add(elapsed_ms) < 900_000)
    }
}

/// A feed is stamped with app time on arrival so relative times work without a wall clock.
#[derive(Clone, Debug)]
pub struct Feed {
    pub entries: Vec<Activity>,
    pub received: f64,
}

/// A chapter points to a position in the current episode.
#[derive(Clone, Debug, Default)]
pub struct Chapter {
    pub title: Text,
    pub start_ms: u64,
}

/// These are the higher-contrast background, active and inactive text colors extracted from a cover.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CoverPalette {
    pub background: gravify_model::RgbColor,
    pub text: gravify_model::RgbColor,
    pub subdued: gravify_model::RgbColor,
}

/// Additional cards for the playing item complement the existing artist, show, credits and lyrics queries.
#[derive(Clone, Debug, Default)]
pub struct NowPlaying {
    pub advertiser_url: Option<Text>,
    pub advertiser_subtitle: Option<Text>,
    pub ad_feedback: bool,
    pub promotional_content: bool,
    pub audio_quality: Option<Text>,
    pub playback_signifier: Option<Text>,
    pub track_quality_limit: Option<Text>,
    pub device_quality_limit: Option<Text>,
    pub can_hide: bool,
    pub palette: Option<CoverPalette>,
    /// The corresponding video for an audio track or the original audio for a video.
    pub alternate: Option<gravify_model::Uri>,
    pub related_videos: Vec<EntityCard>,
    pub related_audio: Vec<EntityCard>,
    pub tour: Option<gravify_model::OnTour>,
    pub merch: Vec<EntityCard>,
    /// Product links are separate from Spotify URIs, which identify the cards.
    pub merch_links: std::collections::HashMap<gravify_model::Uri, Text>,
    pub chapters: Vec<Chapter>,
    pub author: Option<EntityCard>,
}

/// Canvas supplies a silent video URL and still artwork for hosts without a video surface.
#[derive(Clone, Debug, Default)]
pub struct Canvas {
    pub url: Text,
    pub poster: ImageSet,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Action, Answer, App, Command, Effect, Event, Query, Report};
    use gravify_model::Uri;

    #[test]
    fn position_reports_leave_queue_history_and_devices_alone() {
        let mut a = App::new(1440, &Default::default());
        let row = |uid: &str, source| QueueRow {
            queued_by: None,
            uid: uid.into(),
            item: PlaylistItemContent::Track(Box::default()),
            source,
        };
        let upcoming =
            Arc::from([row("a", QueueSource::User), row("b", QueueSource::Context), row("c", QueueSource::Autoplay)]);
        let queue = Queue {
            upcoming: Arc::clone(&upcoming),
            history: Some(Arc::from([row("d", QueueSource::Context)])),
            ..Default::default()
        };
        let devices = Arc::from([Device { local: true, ..Default::default() }]);
        a.handle(Event::SignedIn, 0.0);
        a.handle(Event::Queue(queue.clone()), 1.0);
        a.handle(Event::Devices(Arc::clone(&devices)), 1.0);
        a.handle(Event::Player(Box::<Report>::default()), 2.0);
        assert!(Arc::ptr_eq(&a.player.queue.upcoming, &upcoming));
        assert!(Arc::ptr_eq(&a.player.devices, &devices));
        let (manual, next) = a.player.queue.sections();
        assert_eq!((manual.len(), next.len()), (1, 2));
        assert_eq!(next[1].source, QueueSource::Autoplay);
        assert_eq!(&*a.player.queue.history.as_ref().unwrap()[0].uid, "d");
        let command = Command::MoveInQueue { uid: next[0].uid.clone(), before: Some(manual[0].uid.clone()) };
        assert_eq!(a.act(Action::Player(command.clone()), 2.0), [Effect::Player(command)]);
        let report = Report { repeat: crate::Repeat::Context, ..Default::default() };
        a.handle(Event::Player(Box::new(report)), 2.5);
        assert_eq!(a.player.upcoming(), &upcoming[..2]);
        a.handle(Event::SignedOut, 3.0);
        a.handle(Event::Queue(queue), 4.0);
        a.handle(Event::Devices(devices), 4.0);
        assert!(a.player.queue.upcoming.is_empty() && a.player.queue.history.is_none() && a.player.devices.is_empty());
    }

    #[test]
    fn panel_answers_are_cached_per_item_and_feed_is_live_first() {
        let mut a = App::new(1440, &Default::default());
        a.handle(Event::SignedIn, 0.0);
        assert!(a.show_canvas);
        a.act(Action::ShowCanvas(false), 0.0);
        assert!(!a.show_canvas);
        let uri = Uri::track("song");
        for (q, answer) in [
            (Query::Canvas(uri.clone()), Answer::Canvas(None)),
            (
                Query::NowPlaying(uri.clone()),
                Answer::NowPlaying(Box::new(NowPlaying {
                    alternate: Some(Uri::track("alternate")),
                    palette: Some(CoverPalette {
                        background: gravify_model::RgbColor::new(20, 40, 60),
                        text: gravify_model::RgbColor::new(255, 255, 255),
                        subdued: gravify_model::RgbColor::new(140, 170, 190),
                    }),
                    ..Default::default()
                })),
            ),
            (
                Query::FriendActivity,
                Answer::FriendActivity(vec![
                    Activity { playing: Some(false), ..Default::default() },
                    Activity { age_ms: 899_999, ..Default::default() },
                ]),
            ),
        ] {
            assert_eq!(a.act(Action::Want(q.clone()), 0.0), [Effect::Fetch(q.clone())]);
            a.handle(Event::Answer(q.clone(), Ok(answer)), 1.0);
            assert!(a.act(Action::Want(q), 2.0).is_empty());
        }
        let feed = a.store.friends.view(&()).ready().unwrap();
        assert!(feed.entries[0].live(0) && !feed.entries[0].live(1));
        assert_eq!(feed.received, 1.0);
        assert!(a.store.canvases.view(&uri).ready().unwrap().is_none());
        let cards = a.store.now_playing.view(&uri).ready().unwrap();
        assert_eq!(cards.alternate, Some(Uri::track("alternate")));
        assert_eq!(cards.palette.unwrap().background.r, 20);
        assert!(a.store.now_playing.view(&Uri::track("other")).ready().is_none());
    }
}
