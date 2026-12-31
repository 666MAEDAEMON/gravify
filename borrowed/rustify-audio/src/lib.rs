//! Streaming Ogg Vorbis / FLAC decoding and audio output for the borrowed player.

#[cfg(all(windows, any(test, not(feature = "lab"))))]
mod alone;
pub mod eq;
pub mod growing;
pub mod local;
mod loudness;
mod mix;
pub mod ogg;
pub mod playback;
#[cfg(target_os = "linux")]
mod pulse;
mod resample;

pub use eq::{EqShared, EQ_BANDS};
pub use gravify_pitch::{Tune, Way};
pub use growing::GrowingAudio;
pub use local::StreamDecoder;
pub use loudness::measure;
pub use mix::{Blend, Curve, EqBlend, FilterBlend, VolumeBlend};
pub use playback::Player;
#[cfg(any(test, feature = "lab"))]
pub use playback::set_silent_output;
#[cfg(feature = "lab")]
pub use playback::{render_blend, render_to_rate, Converter};
