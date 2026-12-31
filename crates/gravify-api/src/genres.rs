//! The genres above Liked Songs: which ones there are, which songs are saved, and what describes a song.

use crate::client::SpotifyClient;
use crate::error::ApiError;
use crate::personal::{CollectionSet, Entry};
use crate::spoken::{extensions, repeated, some_text};
use crate::wire::{decode_fields, first_bytes, first_string, first_varint};
use gravify_model::{Uri, UriKind};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

const TRACK_DESCRIPTOR: u64 = 6;
const IDENTITY: u64 = 178;
const CONSUMPTION_EXPERIENCE: u64 = 182;
/// Songs asked about in one request.
pub const BATCH: usize = 500;

/// A chip above Liked Songs. A song belongs to it when `word` is one of the words that describe it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Genre {
    pub title: Arc<str>,
    pub word: Arc<str>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrackFacts {
    /// Words that describe the song, for example its genres.
    pub words: Vec<Arc<str>>,
    pub duration_ms: u64,
}

/// What is in the `collection` set.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Saved {
    pub tracks: Vec<Uri>,
    pub albums: Vec<Uri>,
    /// The newest first.
    pub local: Vec<SavedLocal>,
}

/// A saved song that lies on a PC.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedLocal {
    pub uri: Uri,
    /// Unix seconds.
    pub added: u64,
}

impl Saved {
    fn of(entries: Vec<Entry>) -> Self {
        let mut saved = Self::default();
        for Entry { uri, added, .. } in entries {
            match uri.kind() {
                UriKind::Track => saved.tracks.push(uri),
                UriKind::Album => saved.albums.push(uri),
                UriKind::Local => saved.local.push(SavedLocal { uri, added }),
                _ => {}
            }
        }
        saved.local.sort_by_key(|song| std::cmp::Reverse(song.added));
        saved
    }
}

fn genre(chip: &Value) -> Option<Genre> {
    // This is the only form of the query that is understood. A chip with another one is left out.
    let word = chip.get("query")?.as_str()?.strip_prefix("tags contains ")?.trim();
    let title = chip.get("title")?.as_str()?;
    (!word.is_empty() && !title.is_empty()).then(|| Genre { title: title.into(), word: word.into() })
}

impl SpotifyClient {
    pub async fn liked_genres(&self) -> Result<Vec<Genre>, ApiError> {
        let answer = self.spclient_get_json("/content-filter/v1/liked-songs?subjective=true").await?;
        Ok(answer.get("contentFilters").and_then(Value::as_array).into_iter().flatten().filter_map(genre).collect())
    }

    /// All saved songs and albums from the `collection` set, only their addresses.
    pub async fn saved_collection(&self, username: &str) -> Result<Saved, ApiError> {
        Ok(Saved::of(self.read_entries(username, CollectionSet::Saved, |_| true).await?))
    }

    /// All saved songs of Spotify, only their addresses.
    pub async fn saved_tracks(&self, username: &str) -> Result<Vec<Uri>, ApiError> {
        Ok(self.saved_collection(username).await?.tracks)
    }

    /// The saved songs that lie on a PC, the newest first. They stand before the songs of Spotify in the set, so the
    /// first page is enough unless there are hundreds of albums.
    pub async fn saved_local(&self, username: &str) -> Result<Vec<SavedLocal>, ApiError> {
        let before_songs = |page: &[Entry]| page.last().is_some_and(|e| e.uri.kind() != UriKind::Track);
        Ok(Saved::of(self.read_entries(username, CollectionSet::Saved, before_songs).await?).local)
    }

    /// Songs the server knows nothing about are left out.
    pub async fn track_facts(&self, tracks: &[Uri]) -> Result<HashMap<Uri, TrackFacts>, ApiError> {
        let mut found: HashMap<Uri, TrackFacts> = HashMap::new();
        for group in tracks.chunks(BATCH) {
            let bytes = self.extended(group, &[TRACK_DESCRIPTOR, CONSUMPTION_EXPERIENCE]).await?;
            for ((uri, kind), data) in extensions(&bytes)? {
                let facts = found.entry(uri).or_default();
                let data = decode_fields(data)?;
                if kind == TRACK_DESCRIPTOR {
                    for word in repeated(&data, 1) {
                        facts.words.extend(some_text(first_string(&decode_fields(word)?, 1)));
                    }
                } else if kind == CONSUMPTION_EXPERIENCE {
                    let length = decode_fields(first_bytes(&data, 1).unwrap_or_default())?;
                    let part = |field| first_varint(&length, field).unwrap_or(0);
                    facts.duration_ms = part(1).saturating_mul(1000).saturating_add(part(2) / 1_000_000);
                }
            }
        }
        Ok(found)
    }

    /// The artists of songs, in the order of the server. Songs it knows nothing about are left out.
    pub async fn singers(&self, tracks: &[Uri]) -> Result<HashMap<Uri, Arc<[Uri]>>, ApiError> {
        let mut found = HashMap::new();
        // An artist has many songs in a collection. Each address is kept once.
        let mut names: HashSet<Uri> = HashSet::new();
        for group in tracks.chunks(BATCH) {
            let bytes = self.extended(group, &[IDENTITY]).await?;
            for ((uri, _), data) in extensions(&bytes)? {
                let mut singers = Vec::new();
                for person in repeated(&decode_fields(data)?, 5) {
                    let person = Uri::from_api(&first_string(&decode_fields(person)?, 2));
                    let Some(artist) = person.filter(|uri| uri.kind() == UriKind::Artist) else { continue };
                    let artist = names.get(&artist).cloned().unwrap_or(artist);
                    names.insert(artist.clone());
                    singers.push(artist);
                }
                found.insert(uri, singers.into());
            }
        }
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::{Transport, TransportRequest, TransportResponse};
    use crate::wire::{write_bytes_field, write_string_field, write_varint_field};
    use async_trait::async_trait;
    use std::sync::Arc;

    struct Stub(Vec<u8>);

    #[async_trait]
    impl Transport for Stub {
        async fn send(&self, _req: TransportRequest) -> Result<TransportResponse, ApiError> {
            Ok(TransportResponse { status: 200, body: self.0.clone(), content_type: None, headers: Vec::new() })
        }
    }

    fn ext_item(uri: &str, kind: u64, value: Vec<u8>) -> Vec<u8> {
        let mut any = Vec::new();
        write_bytes_field(&mut any, 2, &value);
        let mut ext = Vec::new();
        write_string_field(&mut ext, 2, uri);
        write_bytes_field(&mut ext, 3, &any);
        let mut array = Vec::new();
        write_varint_field(&mut array, 2, kind);
        write_bytes_field(&mut array, 3, &ext);
        let mut out = Vec::new();
        write_bytes_field(&mut out, 2, &array);
        out
    }

    #[tokio::test]
    async fn songs_have_words_a_length_and_artists() {
        let uri = Uri::track("song1");
        let artist = Uri::artist("art1");

        let mut word = Vec::new();
        write_string_field(&mut word, 1, "ambient");
        let mut desc = Vec::new();
        write_bytes_field(&mut desc, 1, &word);

        let mut contrib = Vec::new();
        write_string_field(&mut contrib, 1, "The Lanterns");
        write_string_field(&mut contrib, 2, artist.as_str());
        let mut identity = Vec::new();
        write_bytes_field(&mut identity, 5, &contrib);

        let mut dur = Vec::new();
        write_varint_field(&mut dur, 1, 185);
        let mut exp = Vec::new();
        write_bytes_field(&mut exp, 1, &dur);

        let mut body = ext_item(uri.as_str(), TRACK_DESCRIPTOR, desc);
        body.extend(ext_item(uri.as_str(), CONSUMPTION_EXPERIENCE, exp));
        let client = SpotifyClient::new(Arc::new(Stub(body)));
        let facts = client.track_facts(std::slice::from_ref(&uri)).await.unwrap();
        let entry = &facts[&uri];
        assert_eq!(entry.words, [Arc::from("ambient")]);
        assert_eq!(entry.duration_ms, 185_000);
        let client = SpotifyClient::new(Arc::new(Stub(ext_item(uri.as_str(), IDENTITY, identity))));
        let singers = client.singers(std::slice::from_ref(&uri)).await.unwrap();
        assert_eq!(*singers[&uri], [artist]);
    }
}
