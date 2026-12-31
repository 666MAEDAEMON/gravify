//! What the server says about any kind of thing: its name, the people behind it, its pictures and colours. Also the
//! page of an author, which is made of nothing else.

use crate::client::SpotifyClient;
use crate::described::described;
use crate::error::ApiError;
use crate::spoken::{extensions, moment, repeated, some_text};
use crate::wire::{decode_fields, first_bytes, first_string, first_varint};
use futures_util::{stream, StreamExt};
use gravify_model::{Audiobook, ComingBook, Image, ImageSet, ReleaseKind, RgbColor, TopicTag, Uri, UriKind};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

const SHOW: u64 = 11;
const SHOW_ACCESS: u64 = 31;
const PODCAST_RATING: u64 = 37;
const AUDIOBOOK_SPECIFICS: u64 = 52;
const HTML_DESCRIPTION: u64 = 54;
const PLAYABILITY: u64 = 78;
const AUDIOBOOK_GENRE: u64 = 83;
const PRERELEASE: u64 = 138;
const IDENTITY: u64 = 178;
const LOOKS: u64 = 179;
const ABOUT: u64 = 184;
const RELEASES: u64 = 189;
const ENTITY_TYPE: u64 = 220;
/// Things asked about in one request, as many as one page of the list of recents has.
pub const BATCH: usize = 100;
/// Batches on their way at a time. Half of what the transport allows, so that a click does not wait behind them.
pub const AT_ONCE: usize = 4;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Identity {
    pub name: Arc<str>,
    pub description: Arc<str>,
    /// `None` for a kind this client does not know.
    pub kind: Option<UriKind>,
    /// Album release type (`Album`, `Single`, `EP`, `Compilation`) when `IDENTITY` reports it.
    pub release_kind: Option<ReleaseKind>,
    /// The album of a song, the show of an episode.
    pub parent: Option<(Arc<str>, Option<Uri>)>,
    pub people: Vec<(Arc<str>, Option<Uri>)>,
    pub images: ImageSet,
    /// The background of a page about it.
    pub color: Option<RgbColor>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AuthorPage {
    pub identity: Identity,
    pub books: Vec<Book>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Book {
    pub uri: Uri,
    pub identity: Identity,
    pub duration_ms: u64,
    /// May hold HTML.
    pub description: Arc<str>,
    pub signifier: Option<Arc<str>>,
    pub playable: bool,
    pub explicit: bool,
    /// Missing while there are too few to show an average.
    pub rating: Option<f64>,
    pub topic: Option<(Arc<str>, Option<Uri>)>,
    pub published: Option<Arc<str>>,
}

/// The average, when the server wants it shown.
fn rating(data: &[u8]) -> Result<Option<f64>, ApiError> {
    let fields = decode_fields(first_bytes(&decode_fields(data)?, 1).unwrap_or_default())?;
    let average = fields.iter().find(|f| f.number == 1 && f.wire_type == 1);
    let average = average.and_then(|f| f.bytes.try_into().ok()).map(f64::from_le_bytes);
    let shown = first_varint(&fields, 3) == Some(1);
    Ok(average.filter(|average| shown && average.is_finite()))
}

/// A name and the page behind it.
type Linked = (Arc<str>, Option<Uri>);

fn topics(data: &[u8]) -> Result<Vec<Linked>, ApiError> {
    let mut found = Vec::new();
    for genre in repeated(&decode_fields(data)?, 1) {
        let genre = decode_fields(genre)?;
        found.extend(some_text(first_string(&genre, 2)).map(|name| (name, Uri::from_api(&first_string(&genre, 5)))));
    }
    Ok(found)
}

type Found<'a> = HashMap<(Uri, u64), &'a [u8]>;

fn named(data: &[u8]) -> Result<(Arc<str>, Option<Uri>), ApiError> {
    let fields = decode_fields(data)?;
    Ok((first_string(&fields, 1).into(), Uri::from_api(&first_string(&fields, 2))))
}

fn color(data: &[u8]) -> Result<Option<RgbColor>, ApiError> {
    // The set with the highest contrast, and its plain background.
    let set = decode_fields(first_bytes(&decode_fields(data)?, 3).unwrap_or_default())?;
    let Some(base) = first_bytes(&set, 1) else { return Ok(None) };
    let base = decode_fields(base)?;
    let part = |n| first_varint(&base, n).unwrap_or(0).min(255) as u8;
    Ok(Some(RgbColor::new(part(1), part(2), part(3))))
}

fn images(data: &[u8]) -> Result<ImageSet, ApiError> {
    let mut sources = Vec::new();
    for instance in repeated(&decode_fields(data)?, 1) {
        let instance = decode_fields(instance)?;
        let url = first_string(&decode_fields(first_bytes(&instance, 1).unwrap_or_default())?, 1);
        // The server names sizes, not pixels. These are the ones the official client reads into the names.
        let px = match first_varint(&instance, 2) {
            Some(2) => 300,
            Some(3) => 640,
            Some(4 | 5) => 1000,
            _ => 100,
        };
        if !url.is_empty() {
            sources.push(Image::named(&url, Some(px), Some(px)));
        }
    }
    Ok(ImageSet::from_vec(sources))
}

fn kind(number: u64) -> Option<UriKind> {
    Some(match number {
        1 => UriKind::Track,
        2 => UriKind::Album,
        3 => UriKind::Episode,
        4 => UriKind::Show,
        5 => UriKind::Chapter,
        6 => UriKind::Audiobook,
        10 => UriKind::Author,
        11 => UriKind::Artist,
        12 => UriKind::Playlist,
        13 => UriKind::User,
        _ => return None,
    })
}

fn parse_album_release_kind(raw: &str) -> Option<ReleaseKind> {
    match raw.trim().to_ascii_uppercase().as_str() {
        "ALBUM" => Some(ReleaseKind::Album),
        "SINGLE" => Some(ReleaseKind::Single),
        "EP" => Some(ReleaseKind::Ep),
        "COMPILATION" => Some(ReleaseKind::Compilation),
        _ => None,
    }
}

/// `None` when the server does not even have a name.
fn identity(found: &Found, uri: &Uri) -> Result<Option<Identity>, ApiError> {
    let of = |kind| decode_fields(found.get(&(uri.clone(), kind)).copied().unwrap_or_default());
    let who = of(IDENTITY)?;
    let name = first_string(&who, 2);
    if name.is_empty() {
        return Ok(None);
    }
    let looks = of(LOOKS)?;
    let cover = first_bytes(&looks, 1);
    let release_kind =
        (uri.kind() == UriKind::Album).then(|| parse_album_release_kind(&first_string(&who, 1))).flatten();
    Ok(Some(Identity {
        name: name.into(),
        description: first_string(&who, 3).into(),
        kind: first_varint(&of(ENTITY_TYPE)?, 1).and_then(kind),
        release_kind,
        parent: first_bytes(&who, 4).map(named).transpose()?.filter(|(name, _)| !name.is_empty()),
        people: repeated(&who, 5).map(named).collect::<Result<_, _>>()?,
        images: cover.map(images).transpose()?.unwrap_or_default(),
        color: match cover {
            Some(cover) => first_bytes(&decode_fields(cover)?, 2).map(color).transpose()?.flatten(),
            None => None,
        },
    }))
}

impl SpotifyClient {
    /// The name, kind and picture of each thing. What the server knows nothing about is left out.
    pub async fn identities(&self, uris: &[Uri]) -> Result<HashMap<Uri, Identity>, ApiError> {
        let (mut out, mut seen) = (HashMap::new(), HashSet::new());
        let uris: Vec<Uri> = uris.iter().filter(|u| seen.insert(*u)).cloned().collect();
        // Collected first: the compiler cannot send a stream to another thread that still holds the closure.
        let ask = |group| async move { (group, self.extended(group, &[IDENTITY, LOOKS, ENTITY_TYPE]).await) };
        let asked: Vec<_> = uris.chunks(BATCH).map(ask).collect();
        let mut answers = stream::iter(asked).buffer_unordered(AT_ONCE);
        while let Some((group, bytes)) = answers.next().await {
            let bytes = bytes?;
            let found = extensions(&bytes)?;
            for uri in group {
                if let Some(identity) = identity(&found, uri)? {
                    out.insert(uri.clone(), identity);
                }
            }
        }
        Ok(out)
    }

    /// An author with at most `limit` books.
    pub async fn author(&self, author: &Uri, limit: usize) -> Result<AuthorPage, ApiError> {
        if author.kind() != UriKind::Author {
            return Err(ApiError::InvalidInput("not an author".into()));
        }
        let bytes = self.extended(std::slice::from_ref(author), &[IDENTITY, ABOUT, LOOKS, RELEASES]).await?;
        let found = extensions(&bytes)?;
        let mut who = identity(&found, author)?.ok_or_else(|| ApiError::Decode("the author has no name".into()))?;
        let of = |kind| decode_fields(found.get(&(author.clone(), kind)).copied().unwrap_or_default());
        if let Some(about) = some_text(first_string(&of(ABOUT)?, 1)) {
            who.description = about;
        }
        // The page prefers the wide picture when there is one.
        if let Some(wide) = first_bytes(&of(LOOKS)?, 2) {
            who.images = Some(images(wide)?).filter(|i| !i.sources.is_empty()).unwrap_or(who.images);
        }
        let mut books = Vec::new();
        for release in repeated(&of(RELEASES)?, 1) {
            books.extend(Uri::from_api(&first_string(&decode_fields(release)?, 1)));
        }
        books.truncate(limit);
        Ok(AuthorPage { identity: who, books: self.books(&books).await? })
    }

    /// A book that the server announces but does not have yet. `None` for anything else.
    pub async fn coming_book(&self, book: &Uri) -> Result<Option<Audiobook>, ApiError> {
        let uri = Uri::show(book.id());
        let kinds = [PRERELEASE, IDENTITY, LOOKS, AUDIOBOOK_SPECIFICS, HTML_DESCRIPTION, AUDIOBOOK_GENRE];
        let bytes = self.extended(std::slice::from_ref(&uri), &kinds).await?;
        let found = extensions(&bytes)?;
        let raw = |kind| found.get(&(uri.clone(), kind)).copied();
        let of = |kind| decode_fields(raw(kind).unwrap_or_default());
        let (Some(announced), Some(about)) = (raw(PRERELEASE), raw(AUDIOBOOK_SPECIFICS)) else { return Ok(None) };
        let announced = decode_fields(announced)?;
        let release = first_bytes(&announced, 2);
        let seconds = first_varint(&decode_fields(release.unwrap_or_default())?, 1);
        let (Some(date), Some(release_unix)) = (moment(release)?, seconds) else { return Ok(None) };
        let entity = decode_fields(first_bytes(&announced, 3).unwrap_or_default())?;
        let who = identity(&found, &uri)?.unwrap_or_default();
        let mut covers = Vec::new();
        for cover in repeated(&entity, 5) {
            let cover = decode_fields(cover)?;
            let side = |n| first_varint(&cover, n).map(|px| px as u32);
            let url = first_string(&cover, 1);
            if !url.is_empty() {
                covers.push(Image::named(&url, side(3), side(4)));
            }
        }
        let people = match who.people.is_empty() {
            true => repeated(&entity, 4)
                .map(|agent| {
                    decode_fields(agent).map(|a| (first_string(&a, 2).into(), Uri::from_api(&first_string(&a, 1))))
                })
                .collect::<Result<Vec<Linked>, _>>()?,
            false => who.people,
        };
        let page = |person: &Linked| person.1.clone().filter(|u| u.kind() == UriKind::Author);
        let topics = topics(raw(AUDIOBOOK_GENRE).unwrap_or_default())?;
        Ok(Some(Audiobook {
            uri: Uri::audiobook(uri.id()),
            name: some_text(first_string(&entity, 3)).unwrap_or(who.name),
            authors: people.iter().map(|(name, _)| name.clone()).collect(),
            description: described(&first_string(&of(HTML_DESCRIPTION)?, 2)).0.into(),
            images: if covers.is_empty() { who.images } else { ImageSet::from_vec(covers) },
            color: who.color,
            coming: Some(Box::new(ComingBook {
                release: date,
                release_unix: release_unix as i64,
                duration_ms: first_varint(&decode_fields(about)?, 4).unwrap_or(0),
                explicit: first_varint(&entity, 6) == Some(1),
                topics: topics.into_iter().filter_map(|(title, uri)| Some(TopicTag { title, uri: uri? })).collect(),
                author_uris: people.iter().map_while(page).collect(),
            })),
            ..Default::default()
        }))
    }

    async fn books(&self, uris: &[Uri]) -> Result<Vec<Book>, ApiError> {
        let mut out = Vec::new();
        for group in uris.chunks(BATCH) {
            let kinds = [
                IDENTITY,
                LOOKS,
                AUDIOBOOK_SPECIFICS,
                HTML_DESCRIPTION,
                SHOW_ACCESS,
                PLAYABILITY,
                SHOW,
                PODCAST_RATING,
                AUDIOBOOK_GENRE,
            ];
            let bytes = self.extended(group, &kinds).await?;
            let found = extensions(&bytes)?;
            for uri in group {
                let of = |kind| decode_fields(found.get(&(uri.clone(), kind)).copied().unwrap_or_default());
                let Some(mut identity) = identity(&found, uri)? else { continue };
                let about = of(AUDIOBOOK_SPECIFICS)?;
                identity.name = some_text(first_string(&about, 6)).unwrap_or(identity.name);
                let label = of(SHOW_ACCESS)?;
                let raw = |kind| found.get(&(uri.clone(), kind)).copied().unwrap_or_default();
                out.push(Book {
                    explicit: first_varint(&of(SHOW)?, 68) == Some(1),
                    rating: rating(raw(PODCAST_RATING))?,
                    topic: topics(raw(AUDIOBOOK_GENRE))?.into_iter().next(),
                    published: moment(first_bytes(&about, 5))?,
                    uri: uri.clone(),
                    duration_ms: first_varint(&about, 4).unwrap_or(0),
                    description: first_string(&of(HTML_DESCRIPTION)?, 2).into(),
                    signifier: some_text(first_string(&decode_fields(first_bytes(&label, 15).unwrap_or_default())?, 1)),
                    // Without an answer nothing speaks against it.
                    playable: found
                        .get(&(uri.clone(), PLAYABILITY))
                        .map_or(Ok(true), |data| decode_fields(data).map(|f| first_varint(&f, 1) == Some(1)))?,
                    identity,
                });
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::write_string_field;

    #[test]
    fn identity_decodes_album_release_kind_from_type_field() {
        for (raw, expected) in [
            ("Single", Some(ReleaseKind::Single)),
            ("EP", Some(ReleaseKind::Ep)),
            ("Compilation", Some(ReleaseKind::Compilation)),
            ("Album", Some(ReleaseKind::Album)),
            ("Audiobook", None),
        ] {
            let uri = Uri::album("alb1");
            let mut who = Vec::new();
            write_string_field(&mut who, 1, raw);
            write_string_field(&mut who, 2, "Quiet Hours");
            let mut found = HashMap::new();
            found.insert((uri.clone(), IDENTITY), who.as_slice());
            let decoded = identity(&found, &uri).unwrap().unwrap();
            assert_eq!(decoded.release_kind, expected, "raw={raw}");
        }
    }
}
