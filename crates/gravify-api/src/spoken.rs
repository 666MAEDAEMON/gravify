//! What belongs to spoken content: the transcript and the chapters of an episode, and what an audiobook says about
//! itself besides its chapters.

use crate::client::SpotifyClient;
use crate::error::ApiError;
use crate::wire::{decode_fields, first_bytes, first_string, first_varint, WireField};
use crate::wire::{write_bytes_field, write_string_field, write_varint_field};
use gravify_model::{Uri, UriKind};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use time::{format_description::well_known::Rfc3339, OffsetDateTime};

const SHOW_ACCESS: u64 = 31;
const DISPLAY_SEGMENTS: u64 = 38;
const AUDIOBOOK_SPECIFICS: u64 = 52;
const IDENTITY: u64 = 178;
/// A segment that is a song. The chapters of an episode come as talk (1), although there is a kind for them (3).
const MUSIC: u64 = 2;
/// The only place a transcript is read from.
const TRANSCRIPTS: &str = "https://spclient.wg.spotify.com/transcript-read-along/v2";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TimedText {
    /// Missing when the transcript does not follow the sound.
    pub start_ms: Option<u64>,
    pub text: Arc<str>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Transcript {
    pub parts: Vec<TimedText>,
    /// Written by the people who made the episode, not by a machine.
    pub by_creator: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BookFacts {
    /// In the order of the names. Some authors have no page.
    pub authors: Vec<(Arc<str>, Option<Uri>)>,
    pub duration_ms: u64,
    pub published: Option<Arc<str>>,
    pub signifier: Option<Arc<str>>,
    /// The listening hours of the plan are used up.
    pub capped: bool,
}

pub(crate) fn repeated<'a, 'b>(fields: &'b [WireField<'a>], n: u32) -> impl Iterator<Item = &'a [u8]> + 'b {
    fields.iter().filter(move |f| f.number == n && f.wire_type == 2).map(|f| f.bytes)
}

pub(crate) fn some_text(text: String) -> Option<Arc<str>> {
    (!text.is_empty()).then(|| text.into())
}

/// A `Timestamp` as it is written elsewhere.
pub(crate) fn moment(data: Option<&[u8]>) -> Result<Option<Arc<str>>, ApiError> {
    let seconds = first_varint(&decode_fields(data.unwrap_or_default())?, 1);
    let at = seconds.and_then(|s| OffsetDateTime::from_unix_timestamp(s as i64).ok()?.format(&Rfc3339).ok());
    Ok(at.map(Into::into))
}

/// What the answer holds for each thing and kind. What the server has nothing for is left out.
pub(crate) fn extensions(bytes: &[u8]) -> Result<HashMap<(Uri, u64), &[u8]>, ApiError> {
    let mut found = HashMap::new();
    for group in repeated(&decode_fields(bytes)?, 2) {
        let group = decode_fields(group)?;
        let Some(kind) = first_varint(&group, 2) else { continue };
        for entry in repeated(&group, 3) {
            let row = decode_fields(entry)?;
            let status = first_varint(&decode_fields(first_bytes(&row, 1).unwrap_or_default())?, 1);
            if !matches!(status, None | Some(0 | 200)) {
                continue;
            }
            let any = decode_fields(first_bytes(&row, 3).unwrap_or_default())?;
            if let (Some(uri), Some(value)) = (Uri::from_api(&first_string(&row, 2)), first_bytes(&any, 2)) {
                found.insert((uri, kind), value);
            }
        }
    }
    Ok(found)
}

fn transcript(answer: &Value) -> Transcript {
    let synced = match answer.get("timeSyncedStatus") {
        Some(Value::String(s)) => s == "SENTENCE_SYNCED" || s == "SYLLABLE_SYNCED",
        Some(n) => matches!(n.as_u64(), Some(2 | 3)),
        None => false,
    };
    let parts = answer.get("section").and_then(Value::as_array).into_iter().flatten().filter_map(|part| {
        let heading = part.pointer("/title/title").and_then(Value::as_str);
        let text = heading.or_else(|| part.pointer("/text/sentence/text")?.as_str()).filter(|s| !s.is_empty())?;
        let start = part.get("startMs").and_then(crate::parsers::parse_u64_loose).unwrap_or(0);
        Some(TimedText { start_ms: synced.then_some(start), text: text.into() })
    });
    Transcript {
        parts: parts.collect(),
        by_creator: answer.get("creatorProvided").and_then(Value::as_bool).unwrap_or(false),
    }
}

fn chapters(data: &[u8]) -> Result<Vec<TimedText>, ApiError> {
    let mut found = Vec::new();
    for segment in repeated(&decode_fields(data)?, 2) {
        let segment = decode_fields(segment)?;
        let title = first_string(&segment, 6);
        if first_varint(&segment, 2) != Some(MUSIC) && !title.is_empty() {
            let start_ms = Some(first_varint(&segment, 4).unwrap_or(0));
            found.push(TimedText { start_ms, text: title.into() });
        }
    }
    found.sort_by_key(|c| c.start_ms);
    Ok(found)
}

impl SpotifyClient {
    pub(crate) async fn extended(&self, uris: &[Uri], kinds: &[u64]) -> Result<Vec<u8>, ApiError> {
        let mut body = Vec::new();
        for uri in uris {
            let mut entity = Vec::new();
            write_string_field(&mut entity, 1, uri.as_str());
            for &kind in kinds {
                let mut query = Vec::new();
                write_varint_field(&mut query, 1, kind);
                write_bytes_field(&mut entity, 2, &query);
            }
            write_bytes_field(&mut body, 2, &entity);
        }
        self.spclient_post_proto("/extended-metadata/v0/extended-metadata", body).await
    }

    /// Reads the transcript an [`Episode`](gravify_model::Episode) names in `transcript_url`.
    pub async fn transcript(&self, episode: &Uri, url: &str) -> Result<Transcript, ApiError> {
        let path = url.strip_prefix(TRANSCRIPTS).map(|p| p.split(['?', '#']).next().unwrap_or(p));
        // The address comes with the episode, so it is only followed when it is about this episode.
        let path = path.filter(|p| p.starts_with('/') && !episode.id().is_empty() && p.contains(episode.id()));
        let path = path.ok_or_else(|| ApiError::InvalidInput("not the transcript of this episode".into()))?;
        let query = "format=json&maxSentenceLength=500&excludeCC=true";
        let answer = self.spclient_get_json(&format!("/transcript-read-along/v2{path}?{query}")).await?;
        Ok(transcript(&answer))
    }

    pub async fn episode_chapters(&self, episode: &Uri) -> Result<Vec<TimedText>, ApiError> {
        let bytes = self.extended(std::slice::from_ref(episode), &[DISPLAY_SEGMENTS]).await?;
        extensions(&bytes)?.get(&(episode.clone(), DISPLAY_SEGMENTS)).map_or(Ok(Vec::new()), |data| chapters(data))
    }

    pub async fn book_facts(&self, book: &Uri) -> Result<BookFacts, ApiError> {
        if book.kind() != UriKind::Show {
            return Err(ApiError::InvalidInput("not an audiobook".into()));
        }
        let bytes = self.extended(std::slice::from_ref(book), &[AUDIOBOOK_SPECIFICS, SHOW_ACCESS, IDENTITY]).await?;
        let found = extensions(&bytes)?;
        let of = |kind| decode_fields(found.get(&(book.clone(), kind)).copied().unwrap_or_default());
        let (about, access, identity) = (of(AUDIOBOOK_SPECIFICS)?, of(SHOW_ACCESS)?, of(IDENTITY)?);
        let mut authors = Vec::new();
        for person in repeated(&identity, 5) {
            let person = decode_fields(person)?;
            let uri = Uri::from_api(&first_string(&person, 2)).filter(|u| u.kind() == UriKind::Author);
            authors.push((first_string(&person, 1).into(), uri));
        }
        Ok(BookFacts {
            authors,
            duration_ms: first_varint(&about, 4).unwrap_or(0),
            published: moment(first_bytes(&about, 5))?,
            signifier: some_text(first_string(&decode_fields(first_bytes(&access, 15).unwrap_or_default())?, 1)),
            capped: first_bytes(&access, 13).is_some(),
        })
    }
}
