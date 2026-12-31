//! What can be loaded for a song or episode, and from where. `docs/spec/audio.md` names the sources of every number here.

use crate::client::ensure_http_ok;
use crate::error::ApiError;
use crate::wire::{self, WireField};
use crate::{parsers, SpotifyClient, TransportRequest};
use gravify_model::{Uri, UriKind};
use serde_json::Value;
use std::time::Duration;

const AUDIO_FILES: u64 = 5;
const TRACK_V4: u64 = 10;
const EPISODE_V4: u64 = 12;

/// Addresses are given up this long before the server says they end, as the official web player does.
const EXPIRY_MARGIN: u64 = 120;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AudioFormat {
    OggVorbis96,
    OggVorbis160,
    OggVorbis320,
    Mp3_256,
    Mp3_320,
    Mp3_160,
    Mp3_96,
    Mp3_160Encrypted,
    Aac24,
    Aac48,
    Flac,
    Flac24Bit,
    Other(u32),
}

impl AudioFormat {
    pub fn from_number(n: u32) -> Self {
        match n {
            0 => Self::OggVorbis96,
            1 => Self::OggVorbis160,
            2 => Self::OggVorbis320,
            3 => Self::Mp3_256,
            4 => Self::Mp3_320,
            5 => Self::Mp3_160,
            6 => Self::Mp3_96,
            7 => Self::Mp3_160Encrypted,
            8 => Self::Aac24,
            9 => Self::Aac48,
            16 => Self::Flac,
            22 => Self::Flac24Bit,
            n => Self::Other(n),
        }
    }

    pub fn number(self) -> u32 {
        match self {
            Self::OggVorbis96 => 0,
            Self::OggVorbis160 => 1,
            Self::OggVorbis320 => 2,
            Self::Mp3_256 => 3,
            Self::Mp3_320 => 4,
            Self::Mp3_160 => 5,
            Self::Mp3_96 => 6,
            Self::Mp3_160Encrypted => 7,
            Self::Aac24 => 8,
            Self::Aac48 => 9,
            Self::Flac => 16,
            Self::Flac24Bit => 22,
            Self::Other(n) => n,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AudioFile {
    /// Lowercase hex.
    pub id: String,
    pub format: AudioFormat,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Loudness {
    pub loudness_db: f32,
    pub true_peak_db: f32,
}

/// Countries in which something may be played. Two letters each.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Restriction {
    pub allowed: Option<Vec<String>>,
    pub forbidden: Vec<String>,
}

impl Restriction {
    pub fn permits(&self, country: &str) -> bool {
        let named = |list: &[String]| list.iter().any(|c| c.eq_ignore_ascii_case(country));
        self.allowed.as_deref().is_none_or(named) && !named(&self.forbidden)
    }
}

/// Everything one item offers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Offer {
    pub uri: Uri,
    pub files: Vec<AudioFile>,
    /// Episodes that are hosted elsewhere have a plain address.
    pub address: Option<String>,
    pub track_loudness: Option<Loudness>,
    pub album_loudness: Option<Loudness>,
    pub restrictions: Vec<Restriction>,
    /// The same recording from other releases, for countries in which this one is not available.
    pub alternatives: Vec<Offer>,
}

impl Offer {
    fn plays_in(&self, country: Option<&str>) -> bool {
        let permitted = country.is_none_or(|c| self.restrictions.iter().all(|r| r.permits(c)));
        permitted && (!self.files.is_empty() || self.address.is_some())
    }

    /// This item, or the first alternative that has files for the country.
    pub fn playable(&self, country: Option<&str>) -> Option<&Offer> {
        std::iter::once(self).chain(&self.alternatives).find(|o| o.plays_in(country))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileAddresses {
    /// All hold the same file. The first is meant to be used, the others when it fails.
    pub urls: Vec<String>,
    /// How long they can be used from now on.
    pub good_for: Option<Duration>,
}

fn hex_id(bytes: &[u8]) -> Option<String> {
    (bytes.len() == 20).then(|| hex::encode(bytes))
}

fn all<'a>(fields: &'a [WireField<'a>], number: u32) -> impl Iterator<Item = &'a [u8]> {
    fields.iter().filter(move |f| f.number == number && f.wire_type == 2).map(|f| f.bytes)
}

fn float(fields: &[WireField<'_>], number: u32) -> Option<f32> {
    let field = fields.iter().find(|f| f.number == number && f.wire_type == 5)?;
    Some(f32::from_le_bytes(field.bytes.try_into().ok()?)).filter(|v| v.is_finite())
}

fn audio_file(b: &[u8]) -> Result<Option<AudioFile>, ApiError> {
    let f = wire::decode_fields(b)?;
    let Some(id) = wire::first_bytes(&f, 1).and_then(hex_id) else { return Ok(None) };
    // Number 0 is the default value and may be left out.
    let format = AudioFormat::from_number(wire::first_varint(&f, 2).unwrap_or(0) as u32);
    Ok(Some(AudioFile { id, format }))
}

fn loudness(b: Option<&[u8]>) -> Result<Option<Loudness>, ApiError> {
    let Some(b) = b else { return Ok(None) };
    let f = wire::decode_fields(b)?;
    let value = |n| float(&f, n).unwrap_or(0.0);
    Ok(Some(Loudness { loudness_db: value(1), true_peak_db: value(2) }))
}

fn restriction(b: &[u8]) -> Result<Restriction, ApiError> {
    let f = wire::decode_fields(b)?;
    let countries = |n| {
        wire::first_bytes(&f, n)
            .map(|b| b.as_chunks::<2>().0.iter().map(|c| String::from_utf8_lossy(c).into_owned()).collect())
    };
    Ok(Restriction { allowed: countries(2), forbidden: countries(3).unwrap_or_default() })
}

/// `Track` and `Episode` of `metadata.proto` with the numbers of the fields that differ.
fn read_metadata(b: &[u8], episode: bool, deep: bool) -> Result<Offer, ApiError> {
    let f = wire::decode_fields(b)?;
    let (files, limits) = if episode { (12, 75) } else { (12, 11) };
    let mut offer = Offer::default();
    if let Some(id) = wire::first_bytes(&f, 1).and_then(|g| parsers::hex_gid_to_base62(&hex::encode(g))) {
        offer.uri = if episode { Uri::episode(&id) } else { Uri::track(&id) };
    }
    for b in all(&f, files) {
        offer.files.extend(audio_file(b)?);
    }
    for b in all(&f, limits) {
        offer.restrictions.push(restriction(b)?);
    }
    if episode {
        offer.address = Some(wire::first_string(&f, 83)).filter(|a| !a.is_empty());
    } else if deep {
        for b in all(&f, 13) {
            offer.alternatives.push(read_metadata(b, false, false)?);
        }
    }
    Ok(offer)
}

/// Reads the answer to [`SpotifyClient::offers`]. Items the server does not know are left out.
pub fn parse_offers(asked: &[Uri], body: &[u8]) -> Result<Vec<Offer>, ApiError> {
    let answer = wire::decode_fields(body)?;
    let mut found: Vec<Option<Offer>> = vec![None; asked.len()];
    let mut files: Vec<Option<Offer>> = vec![None; asked.len()];
    for array in all(&answer, 2) {
        let array = wire::decode_fields(array)?;
        let kind = wire::first_varint(&array, 2).unwrap_or(0);
        for data in all(&array, 3) {
            let data = wire::decode_fields(data)?;
            let header = wire::decode_fields(wire::first_bytes(&data, 1).unwrap_or_default())?;
            let status = wire::first_varint(&header, 1).unwrap_or(200);
            let uri = wire::first_string(&data, 2);
            let Some(at) = asked.iter().position(|u| u.as_str() == uri) else { continue };
            let any = wire::decode_fields(wire::first_bytes(&data, 3).unwrap_or_default())?;
            let Some(value) = wire::first_bytes(&any, 2).filter(|_| matches!(status, 0 | 200)) else { continue };
            match kind {
                AUDIO_FILES => {
                    let f = wire::decode_fields(value)?;
                    let mut offer = Offer::default();
                    for file in all(&f, 1) {
                        let file = wire::decode_fields(file)?;
                        if let Some(b) = wire::first_bytes(&file, 1) {
                            offer.files.extend(audio_file(b)?);
                        }
                    }
                    offer.track_loudness = loudness(wire::first_bytes(&f, 2))?;
                    offer.album_loudness = loudness(wire::first_bytes(&f, 3))?;
                    files[at] = Some(offer);
                }
                TRACK_V4 | EPISODE_V4 => found[at] = Some(read_metadata(value, kind == EPISODE_V4, true)?),
                _ => {}
            }
        }
    }
    let joined = asked.iter().zip(found).zip(files).filter_map(|((uri, about), files)| {
        let known = about.is_some() || files.is_some();
        let mut offer = about.unwrap_or_default();
        offer.uri = uri.clone();
        if let Some(files) = files {
            if !files.files.is_empty() {
                offer.files = files.files;
            }
            offer.track_loudness = files.track_loudness;
            offer.album_loudness = files.album_loudness;
        }
        known.then_some(offer)
    });
    Ok(joined.collect())
}

fn offers_request(uris: &[Uri]) -> Vec<u8> {
    let mut body = Vec::new();
    wire::write_bytes_field(&mut body, 1, &[]);
    for uri in uris {
        let about = if uri.kind() == UriKind::Track { TRACK_V4 } else { EPISODE_V4 };
        let mut entity = Vec::new();
        wire::write_string_field(&mut entity, 1, uri.as_str());
        for kind in [AUDIO_FILES, about] {
            let mut query = Vec::new();
            wire::write_varint_field(&mut query, 1, kind);
            wire::write_bytes_field(&mut entity, 2, &query);
        }
        wire::write_bytes_field(&mut body, 2, &entity);
    }
    body
}

pub(crate) fn address_path(file: &AudioFile) -> String {
    let (format, id) = (file.format.number(), &file.id);
    format!("/storage-resolve/v2/files/audio/interactive/{format}/{id}?version=10000000&product=9&platform=39&alt=json")
}

pub fn parse_addresses(v: &Value) -> Result<FileAddresses, ApiError> {
    if v.get("result").and_then(Value::as_str) == Some("RESTRICTED") {
        return Err(ApiError::Decode("the file is restricted".into()));
    }
    let urls: Vec<String> = v
        .get("cdnurl")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect();
    if urls.is_empty() {
        return Err(ApiError::Decode("no address for the file".into()));
    }
    let good_for = v.get("ttl").and_then(Value::as_u64).map(|s| Duration::from_secs(s.saturating_sub(EXPIRY_MARGIN)));
    Ok(FileAddresses { urls, good_for })
}

impl SpotifyClient {
    /// The files of songs and episodes, with alternatives where there are any.
    pub async fn offers(&self, uris: &[Uri]) -> Result<Vec<Offer>, ApiError> {
        if uris.iter().any(|u| !matches!(u.kind(), UriKind::Track | UriKind::Episode)) {
            return Err(ApiError::InvalidInput("only songs and episodes have files".into()));
        }
        if uris.is_empty() {
            return Ok(Vec::new());
        }
        let base = self.endpoints().spclient_base.trim_end_matches('/');
        let url = format!("{base}/extended-metadata/v0/extended-metadata");
        let request = TransportRequest::post_proto(url, offers_request(uris)).with_client_token(true);
        let response = self.transport().send(request).await?;
        ensure_http_ok(&response.status, &response.body)?;
        parse_offers(uris, &response.body)
    }

    /// Where a file can be loaded from.
    pub async fn file_addresses(&self, file: &AudioFile) -> Result<FileAddresses, ApiError> {
        if file.id.len() != 40 || !file.id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(ApiError::InvalidInput("not the id of a file".into()));
        }
        let base = self.endpoints().spclient_base.trim_end_matches('/');
        let url = format!("{base}{}", address_path(file));
        let request = TransportRequest::get(url).with_header("Accept", "application/json").with_client_token(true);
        let response = self.transport().send(request).await?;
        ensure_http_ok(&response.status, &response.body)?;
        parse_addresses(&response.json()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::{write_bytes_field as bytes, write_string_field as text, write_varint_field as number};
    use crate::{Transport, TransportResponse};
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    fn file(id: u8, format: u64) -> Vec<u8> {
        let mut b = Vec::new();
        bytes(&mut b, 1, &[id; 20]);
        if format > 0 {
            number(&mut b, 2, format);
        }
        b
    }

    fn answer(rows: &[(u64, &str, u64, Vec<u8>)]) -> Vec<u8> {
        let mut body = Vec::new();
        for (kind, uri, status, value) in rows {
            let (mut header, mut any, mut data, mut array) = (vec![], vec![], vec![], vec![]);
            number(&mut header, 1, *status);
            text(&mut any, 1, "type.googleapis.com/x");
            bytes(&mut any, 2, value);
            bytes(&mut data, 1, &header);
            text(&mut data, 2, uri);
            bytes(&mut data, 3, &any);
            number(&mut array, 2, *kind);
            bytes(&mut array, 3, &data);
            bytes(&mut body, 2, &array);
        }
        body
    }

    #[test]
    fn a_song_that_is_not_available_offers_its_alternative() {
        let uri = Uri::track("4uLU6hMCjMI75M1A2tKUQC");
        let (mut limit, mut other_limit, mut other, mut track) = (vec![], vec![], vec![], vec![]);
        text(&mut limit, 2, "");
        text(&mut other_limit, 3, "USCA");
        bytes(&mut other, 1, &[7; 16]);
        bytes(&mut other, 12, &file(2, 1));
        bytes(&mut other, 11, &other_limit);
        bytes(&mut track, 11, &limit);
        bytes(&mut track, 13, &other);
        let offers =
            parse_offers(std::slice::from_ref(&uri), &answer(&[(TRACK_V4, uri.as_str(), 200, track)])).unwrap();
        assert_eq!((offers[0].uri.clone(), offers[0].files.len()), (uri, 0));
        let other = offers[0].playable(Some("TR")).unwrap();
        assert_eq!(other.files, [AudioFile { id: "02".repeat(20), format: AudioFormat::OggVorbis160 }]);
        assert!(offers[0].playable(Some("us")).is_none(), "forbidden there");
    }

    #[test]
    fn files_and_loudness_come_with_the_list_of_files() {
        let uri = Uri::track("a");
        let (mut norm, mut row, mut row2, mut list) = (vec![], vec![], vec![], vec![]);
        norm.push(1 << 3 | 5);
        norm.extend((-7.5f32).to_le_bytes());
        bytes(&mut row, 1, &file(1, 0));
        bytes(&mut row2, 1, &file(3, 57));
        bytes(&mut list, 1, &row);
        bytes(&mut list, 1, &row2);
        bytes(&mut list, 2, &norm);
        let gone = Uri::track("b");
        let rows = [(AUDIO_FILES, uri.as_str(), 200, list), (AUDIO_FILES, gone.as_str(), 404, vec![])];
        let offers = parse_offers(&[uri.clone(), gone.clone()], &answer(&rows)).unwrap();
        assert_eq!(offers.len(), 1, "what the server does not know is left out");
        let formats: Vec<_> = offers[0].files.iter().map(|f| f.format).collect();
        assert_eq!(formats, [AudioFormat::OggVorbis96, AudioFormat::Other(57)]);
        assert_eq!(offers[0].track_loudness, Some(Loudness { loudness_db: -7.5, true_peak_db: 0.0 }));
    }

    #[test]
    fn a_hosted_episode_has_a_plain_address() {
        let uri = Uri::episode("e");
        let mut episode = vec![];
        text(&mut episode, 83, "https://example.org/e.mp3");
        let offers =
            parse_offers(std::slice::from_ref(&uri), &answer(&[(EPISODE_V4, uri.as_str(), 200, episode)])).unwrap();
        assert_eq!(offers[0].playable(Some("TR")).unwrap().address.as_deref(), Some("https://example.org/e.mp3"));
    }

    #[test]
    fn broken_answers_are_errors() {
        assert!(parse_offers(&[Uri::track("a")], &[0x12, 0x7f, 1]).is_err());
        assert!(parse_addresses(&json!({})).is_err());
        assert!(parse_addresses(&json!({"result": "RESTRICTED", "cdnurl": ["x"]})).is_err());
    }

    #[test]
    fn addresses_end_two_minutes_early() {
        let a = parse_addresses(&json!({"result": "CDN", "cdnurl": ["a", "b"], "ttl": 200})).unwrap();
        assert_eq!((a.urls.len(), a.good_for), (2, Some(Duration::from_secs(80))));
        assert_eq!(parse_addresses(&json!({"cdnurl": ["a"]})).unwrap().good_for, None);
    }

    #[derive(Default)]
    struct Recorder(Mutex<Vec<TransportRequest>>);

    #[async_trait::async_trait]
    impl Transport for Recorder {
        async fn send(&self, request: TransportRequest) -> Result<TransportResponse, ApiError> {
            let body = if request.url.contains("storage") { br#"{"cdnurl":["u"]}"#.to_vec() } else { Vec::new() };
            self.0.lock().unwrap().push(request);
            Ok(TransportResponse { status: 200, content_type: None, headers: vec![], body })
        }
    }

    #[tokio::test]
    async fn requests_have_the_shape_of_the_official_ones() {
        let recorder = Arc::new(Recorder::default());
        let client = SpotifyClient::new(recorder.clone());
        assert!(client.offers(&[Uri::track("a"), Uri::episode("b")]).await.unwrap().is_empty());
        assert!(client.offers(&[Uri::album("a")]).await.is_err());
        let file = AudioFile { id: "0f".repeat(20), format: AudioFormat::OggVorbis320 };
        client.file_addresses(&file).await.unwrap();
        assert!(client.file_addresses(&AudioFile { id: "../x".into(), ..file.clone() }).await.is_err());

        let sent = recorder.0.lock().unwrap();
        assert_eq!(sent.len(), 2);
        let body = wire::decode_fields(sent[0].body.as_ref().unwrap()).unwrap();
        let kinds: Vec<(String, Vec<u64>)> = all(&body, 2)
            .map(|e| {
                let e = wire::decode_fields(e).unwrap();
                let kind = |q| wire::first_varint(&wire::decode_fields(q).unwrap(), 1).unwrap();
                (wire::first_string(&e, 1), all(&e, 2).map(kind).collect())
            })
            .collect();
        assert_eq!(kinds, [("spotify:track:a".into(), vec![5, 10]), ("spotify:episode:b".into(), vec![5, 12])]);
        assert!(sent[1].url.contains(&format!("/storage-resolve/v2/files/audio/interactive/2/{}?", file.id)));
    }
}
