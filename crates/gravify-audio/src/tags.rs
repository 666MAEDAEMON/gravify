//! What a file says about itself.

use crate::stream::Reader;
use crate::{ogg, Decoder};
use std::io::Read;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::{Limit, MetadataOptions, MetadataRevision, StandardTagKey};
use symphonia::core::probe::Hint;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tags {
    pub artist: String,
    pub album: String,
    pub title: String,
    /// Whole seconds, as far as they can be told.
    pub seconds: u64,
}

impl Tags {
    fn set(&mut self, key: StandardTagKey, value: &str) {
        let field = match key {
            StandardTagKey::Artist => &mut self.artist,
            StandardTagKey::Album => &mut self.album,
            StandardTagKey::TrackTitle => &mut self.title,
            _ => return,
        };
        // The first one counts.
        if field.is_empty() {
            *field = value.trim().into();
        }
    }

    fn add(&mut self, revision: Option<&MetadataRevision>) {
        for tag in revision.into_iter().flat_map(MetadataRevision::tags) {
            if let Some(key) = tag.std_key {
                self.set(key, &tag.value.to_string());
            }
        }
    }
}

/// `None` for a file that cannot be played.
pub fn read(file: &Reader) -> Option<Tags> {
    let mut decoder = Decoder::open(file).ok()??;
    let seconds = decoder.total().map_or(0, |n| n / u64::from(decoder.rate().max(1)));
    drop(decoder);
    let mut tags = Tags { seconds, ..Tags::default() };
    let mut head = [0; 4];
    file.again().ok()?.read_exact(&mut head).ok()?;
    if &head == b"OggS" {
        for (key, value) in ogg::comments(file.again().ok()?) {
            let key = match key.to_ascii_uppercase().as_str() {
                "ARTIST" => StandardTagKey::Artist,
                "ALBUM" => StandardTagKey::Album,
                "TITLE" => StandardTagKey::TrackTitle,
                _ => continue,
            };
            tags.set(key, &value);
        }
        return Some(tags);
    }
    let stream = MediaSourceStream::new(Box::new(file.again().ok()?), MediaSourceStreamOptions::default());
    // Pictures are of no use here.
    let about = MetadataOptions { limit_metadata_bytes: Limit::Default, limit_visual_bytes: Limit::Maximum(0) };
    let probe = symphonia::default::get_probe();
    // Without tags it is still a file that plays.
    if let Ok(mut probed) = probe.format(&Hint::new(), stream, &FormatOptions::default(), &about) {
        tags.add(probed.format.metadata().skip_to_latest());
        tags.add(probed.metadata.get().as_mut().and_then(|m| m.skip_to_latest()));
    }
    Some(tags)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made with ffmpeg: a second of silence with the same tags in every file.
    #[test]
    fn every_kind_of_file_tells_its_name() {
        for name in ["tags.mp3", "tags.m4a", "tags.flac", "tags.ogg"] {
            let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/").to_owned() + name;
            let file = Reader::file(path).unwrap();
            assert_eq!(Decoder::open(&file).err(), None, "{name}");
            let tags = read(&file).unwrap();
            assert_eq!(
                (tags.artist.as_str(), tags.album.as_str(), tags.title.as_str(), tags.seconds),
                ("Çağrı & Co", "A: B", "Ses 100%", 1),
                "{name}"
            );
        }
    }

    #[test]
    fn a_picture_is_no_song() {
        assert_eq!(read(&Reader::memory(vec![0x89; 5000])), None);
    }
}
