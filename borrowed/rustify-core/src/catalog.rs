//! Minimal track identity passed from `gravify-engine` into `rustify-player`.

#[derive(Clone, Debug, Default)]
pub struct Track {
    pub uri: String,
    /// Artists and title. The sound mixer of a Linux desktop shows them.
    pub label: String,
    pub duration_ms: u64,
    pub playable: bool,
}

impl Track {
    /// Whether it is worth a try. What Spotify says is about this very edition, and often there is
    /// another one that plays in its place. Songs that are gone have no length.
    pub fn is_playable(&self) -> bool {
        self.playable || self.duration_ms > 0 && self.uri.starts_with("spotify:track:")
    }
}
