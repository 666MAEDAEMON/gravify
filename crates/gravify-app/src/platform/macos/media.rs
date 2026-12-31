//! macOS Now Playing info center (`MPNowPlayingInfoCenter`) and media keys (`MPRemoteCommandCenter`).

use super::{Ask, Asker};
use crate::platform::common::{Now, Press};
use block2::RcBlock;
use gravify_state::Repeat;
use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{msg_send, AnyThread};
use objc2_app_kit::NSImage;
use objc2_foundation::{NSData, NSMutableDictionary, NSNumber, NSSize, NSString};
use std::cell::RefCell;
use std::ptr::NonNull;
use std::time::Instant;

#[link(name = "MediaPlayer", kind = "framework")]
extern "C" {
    static MPMediaItemPropertyTitle: &'static NSString;
    static MPMediaItemPropertyArtist: &'static NSString;
    static MPMediaItemPropertyAlbumTitle: &'static NSString;
    static MPMediaItemPropertyPlaybackDuration: &'static NSString;
    static MPMediaItemPropertyArtwork: &'static NSString;
    static MPNowPlayingInfoPropertyElapsedPlaybackTime: &'static NSString;
    static MPNowPlayingInfoPropertyPlaybackRate: &'static NSString;
}

const MP_REMOTE_COMMAND_HANDLER_STATUS_SUCCESS: isize = 0;
const MP_NOW_PLAYING_PLAYBACK_STATE_PLAYING: usize = 1;
const MP_NOW_PLAYING_PLAYBACK_STATE_PAUSED: usize = 2;
const MP_NOW_PLAYING_PLAYBACK_STATE_STOPPED: usize = 3;

pub struct Controls {
    targets: Vec<(Retained<AnyObject>, Retained<AnyObject>)>,
    artwork: RefCell<Option<Retained<AnyObject>>>,
}

impl Controls {
    pub fn start(ask: Asker) -> Option<Self> {
        let center_cls = AnyClass::get(c"MPRemoteCommandCenter")?;
        let center: Retained<AnyObject> = unsafe { msg_send![center_cls, sharedCommandCenter] };
        let mut targets = Vec::new();

        unsafe {
            let register_simple = |cmd_obj: Retained<AnyObject>, press: Press, targets: &mut Vec<_>| {
                let ask = ask.clone();
                let block = RcBlock::new(move |_event: NonNull<AnyObject>| -> isize {
                    ask.ask(Ask::Press(press));
                    MP_REMOTE_COMMAND_HANDLER_STATUS_SUCCESS
                });
                let _: () = msg_send![&*cmd_obj, setEnabled: true];
                let token: Retained<AnyObject> = msg_send![&*cmd_obj, addTargetWithHandler: &*block];
                targets.push((cmd_obj, token));
            };

            let play_cmd: Retained<AnyObject> = msg_send![&*center, playCommand];
            register_simple(play_cmd, Press::Play, &mut targets);

            let pause_cmd: Retained<AnyObject> = msg_send![&*center, pauseCommand];
            register_simple(pause_cmd, Press::Pause, &mut targets);

            let toggle_cmd: Retained<AnyObject> = msg_send![&*center, togglePlayPauseCommand];
            register_simple(toggle_cmd, Press::PlayPause, &mut targets);

            let stop_cmd: Retained<AnyObject> = msg_send![&*center, stopCommand];
            register_simple(stop_cmd, Press::Stop, &mut targets);

            let next_cmd: Retained<AnyObject> = msg_send![&*center, nextTrackCommand];
            register_simple(next_cmd, Press::Next, &mut targets);

            let prev_cmd: Retained<AnyObject> = msg_send![&*center, previousTrackCommand];
            register_simple(prev_cmd, Press::Previous, &mut targets);

            let skip_fwd: Retained<AnyObject> = msg_send![&*center, skipForwardCommand];
            register_simple(skip_fwd, Press::Forward, &mut targets);

            let skip_back: Retained<AnyObject> = msg_send![&*center, skipBackwardCommand];
            register_simple(skip_back, Press::Rewind, &mut targets);

            // Seek (scrubbing in Now Playing widget / Touch Bar)
            let pos_cmd: Retained<AnyObject> = msg_send![&*center, changePlaybackPositionCommand];
            let ask_seek = ask.clone();
            let seek_block = RcBlock::new(move |event: NonNull<AnyObject>| -> isize {
                let secs: f64 = msg_send![event.as_ref(), positionTime];
                if secs.is_finite() && secs >= 0.0 {
                    ask_seek.ask(Ask::Seek((secs * 1000.0) as u64));
                }
                MP_REMOTE_COMMAND_HANDLER_STATUS_SUCCESS
            });
            let _: () = msg_send![&*pos_cmd, setEnabled: true];
            let token: Retained<AnyObject> = msg_send![&*pos_cmd, addTargetWithHandler: &*seek_block];
            targets.push((pos_cmd, token));

            // Shuffle mode
            let shuffle_cmd: Retained<AnyObject> = msg_send![&*center, changeShuffleModeCommand];
            let ask_shuffle = ask.clone();
            let shuffle_block = RcBlock::new(move |event: NonNull<AnyObject>| -> isize {
                let mode: isize = msg_send![event.as_ref(), shuffleType];
                // MPShuffleTypeOff == 0, Items == 1, Collections == 2
                ask_shuffle.ask(Ask::Shuffle(mode != 0));
                MP_REMOTE_COMMAND_HANDLER_STATUS_SUCCESS
            });
            let _: () = msg_send![&*shuffle_cmd, setEnabled: true];
            let token: Retained<AnyObject> = msg_send![&*shuffle_cmd, addTargetWithHandler: &*shuffle_block];
            targets.push((shuffle_cmd, token));

            // Repeat mode
            let repeat_cmd: Retained<AnyObject> = msg_send![&*center, changeRepeatModeCommand];
            let ask_repeat = ask;
            let repeat_block = RcBlock::new(move |event: NonNull<AnyObject>| -> isize {
                let mode: isize = msg_send![event.as_ref(), repeatType];
                // MPRepeatTypeOff == 0, One == 1, All == 2
                let repeat = match mode {
                    1 => Repeat::Track,
                    2 => Repeat::Context,
                    _ => Repeat::Off,
                };
                ask_repeat.ask(Ask::Repeat(repeat));
                MP_REMOTE_COMMAND_HANDLER_STATUS_SUCCESS
            });
            let _: () = msg_send![&*repeat_cmd, setEnabled: true];
            let token: Retained<AnyObject> = msg_send![&*repeat_cmd, addTargetWithHandler: &*repeat_block];
            targets.push((repeat_cmd, token));
        }

        Some(Self { targets, artwork: RefCell::new(None) })
    }

    pub fn set_cover(&self, bytes: &[u8]) {
        let data = NSData::with_bytes(bytes);
        let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) else { return };
        let size: NSSize = image.size();
        let Some(artwork_cls) = AnyClass::get(c"MPMediaItemArtwork") else { return };
        let img = image.clone();
        let block = RcBlock::new(move |_requested: NSSize| -> *mut NSImage { Retained::as_ptr(&img).cast_mut() });
        unsafe {
            let alloc: Allocated<AnyObject> = msg_send![artwork_cls, alloc];
            let art: Option<Retained<AnyObject>> = msg_send![alloc, initWithBoundsSize: size, requestHandler: &*block];
            *self.artwork.borrow_mut() = art;
        }
    }

    pub fn clear_cover(&self) {
        *self.artwork.borrow_mut() = None;
    }

    pub fn update(&self, now: &Now) {
        let Some(info_cls) = AnyClass::get(c"MPNowPlayingInfoCenter") else { return };
        unsafe {
            let center: Retained<AnyObject> = msg_send![info_cls, defaultCenter];
            if now.playing.is_none() {
                let _: () = msg_send![&*center, setNowPlayingInfo: std::ptr::null::<AnyObject>()];
                let _: () = msg_send![&*center, setPlaybackState: MP_NOW_PLAYING_PLAYBACK_STATE_STOPPED];
                return;
            }
            let dict: Retained<NSMutableDictionary<NSString, AnyObject>> = NSMutableDictionary::dictionary();
            let title = NSString::from_str(now.title());
            let _: () = msg_send![&*dict, setObject: &*title, forKey: MPMediaItemPropertyTitle];

            let artist = now.artist();
            if !artist.is_empty() {
                let val = NSString::from_str(&artist);
                let _: () = msg_send![&*dict, setObject: &*val, forKey: MPMediaItemPropertyArtist];
            }
            let album = now.album();
            if !album.is_empty() {
                let val = NSString::from_str(album);
                let _: () = msg_send![&*dict, setObject: &*val, forKey: MPMediaItemPropertyAlbumTitle];
            }
            let dur = NSNumber::new_f64(now.duration_ms as f64 / 1000.0);
            let _: () = msg_send![&*dict, setObject: &*dur, forKey: MPMediaItemPropertyPlaybackDuration];

            let elapsed = NSNumber::new_f64(now.position_ms(Instant::now()) as f64 / 1000.0);
            let _: () = msg_send![&*dict, setObject: &*elapsed, forKey: MPNowPlayingInfoPropertyElapsedPlaybackTime];

            let rate = NSNumber::new_f64(if now.is_playing { f64::from(now.speed().max(0.01)) } else { 0.0 });
            let _: () = msg_send![&*dict, setObject: &*rate, forKey: MPNowPlayingInfoPropertyPlaybackRate];

            if let Some(art) = self.artwork.borrow().as_ref() {
                let _: () = msg_send![&*dict, setObject: &**art, forKey: MPMediaItemPropertyArtwork];
            }

            let _: () = msg_send![&*center, setNowPlayingInfo: &*dict];
            let state = if now.is_playing {
                MP_NOW_PLAYING_PLAYBACK_STATE_PLAYING
            } else {
                MP_NOW_PLAYING_PLAYBACK_STATE_PAUSED
            };
            let _: () = msg_send![&*center, setPlaybackState: state];
        }
    }
}

impl Drop for Controls {
    fn drop(&mut self) {
        unsafe {
            for (cmd, token) in self.targets.drain(..) {
                let _: () = msg_send![&*cmd, removeTarget: &*token];
                let _: () = msg_send![&*cmd, setEnabled: false];
            }
            if let Some(info_cls) = AnyClass::get(c"MPNowPlayingInfoCenter") {
                let center: Retained<AnyObject> = msg_send![info_cls, defaultCenter];
                let _: () = msg_send![&*center, setNowPlayingInfo: std::ptr::null::<AnyObject>()];
                let _: () = msg_send![&*center, setPlaybackState: MP_NOW_PLAYING_PLAYBACK_STATE_STOPPED];
            }
        }
    }
}
