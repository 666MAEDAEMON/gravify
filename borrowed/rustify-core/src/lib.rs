//! Core transport/client layer for the borrowed Spotify audio playback engine.

pub mod auth;
pub mod cache;
pub mod catalog;
pub mod client;
pub mod error;
pub mod loudness;
#[allow(dead_code)]
pub mod playplay;
mod proto;
pub mod proxy;
pub mod spclient;

pub use auth::AuthSession;
pub use cache::AudioCache;
pub use client::ApiClient;
pub use error::SpotifyError;
pub use loudness::{Loudness, SongLoudness, VolumeLevel};
pub use spclient::SpClient;
