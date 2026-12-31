//! Track lyrics with optional line and syllable timestamps.

use crate::media::RgbColor;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LyricsSyncType {
    #[default]
    Unsynced,
    LineSynced,
    SyllableSynced,
}

impl LyricsSyncType {
    pub fn from_api(s: &str) -> Self {
        match s.to_ascii_uppercase().as_str() {
            "LINE_SYNCED" => Self::LineSynced,
            "SYLLABLE_SYNCED" => Self::SyllableSynced,
            _ => Self::Unsynced,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LyricSyllable {
    /// Byte offset inside [`LyricLine::words`].
    pub start_byte: usize,
    pub start_ms: u64,
    pub end_ms: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LyricLine {
    pub start_ms: u64,
    pub end_ms: Option<u64>,
    pub words: Arc<str>,
    #[serde(default)]
    pub transliterated_words: Option<Arc<str>>,
    pub syllables: Vec<LyricSyllable>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LyricsColors {
    pub background: Option<RgbColor>,
    pub text: Option<RgbColor>,
    pub highlight_text: Option<RgbColor>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LyricsAlternative {
    pub language: Arc<str>,
    pub lines: Vec<Arc<str>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lyrics {
    #[serde(default)]
    pub alternatives: Vec<LyricsAlternative>,
    pub sync_type: LyricsSyncType,
    pub lines: Vec<LyricLine>,
    pub provider: Option<Arc<str>>,
    pub provider_display_name: Option<Arc<str>>,
    pub language: Option<Arc<str>>,
    pub is_rtl: bool,
    #[serde(default)]
    pub colors: Option<LyricsColors>,
    #[serde(default)]
    pub has_vocal_removal: bool,
}
