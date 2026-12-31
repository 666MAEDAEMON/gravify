//! Listening activity and silent Canvas references. No media is downloaded here.
use crate::wire::{
    decode_fields, first_bytes, first_string, first_varint, write_bytes_field, write_string_field, write_varint_field,
    WireField,
};
use crate::{ApiError, SpotifyClient};
use gravify_model::{AlbumRef, ArtistRef, Image, ImageSet, ProfilePerson, Track, Uri, UriKind};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use time::{format_description::well_known::Rfc3339, OffsetDateTime};

const SMART_SHUFFLE: u64 = 86;
const IDENTITY: u64 = 178;
const VISUAL: u64 = 179;
const LIST: u64 = 205;
const VIDEO_RELATIONS: u64 = 216;

#[derive(Clone)]
pub struct ListeningActivity {
    pub user: ProfilePerson,
    pub track: Track,
    pub context: Option<(Uri, Arc<str>)>,
    pub playing: Option<bool>,
    pub timestamp_ms: u64,
}

#[derive(Clone)]
pub struct CanvasMedia {
    pub url: Arc<str>,
    pub poster: ImageSet,
}

/// Metadata for the playing track, its confirmed counterpart and the related video shelf.
#[derive(Default)]
pub struct RelatedMedia {
    pub cover: ImageSet,
    pub videos: Vec<Track>,
    pub audio: Option<Track>,
    pub alternate: Option<Uri>,
}

#[derive(Default)]
struct Details {
    name: Arc<str>,
    images: ImageSet,
    album: Option<AlbumRef>,
    artists: Vec<ArtistRef>,
    can_open: bool,
    smart_shuffle: bool,
    author: Option<(Uri, Arc<str>)>,
    audio: Option<Uri>,
}

struct Row {
    user: Uri,
    item: Uri,
    context: Option<Uri>,
    playing: Option<bool>,
    timestamp_ms: u64,
}

fn parse_row(entity: &Value) -> Option<Row> {
    let entry = entity.get("followEntity").or_else(|| entity.get("userEntity"))?;
    let user = entry.get("user").unwrap_or(entry);
    let user = user
        .get("uri")
        .and_then(Value::as_str)
        .and_then(Uri::from_api)
        .or_else(|| user.get("username")?.as_str().map(Uri::user))?;
    let activity = entry.get("activity")?;
    let item = Uri::from_api(activity.get("entityUri").or_else(|| activity.get("uri"))?.as_str()?)?;
    if user.kind() != UriKind::User || item.kind() != UriKind::Track {
        return None;
    }
    let time = activity.get("timestamp")?;
    let timestamp_ms = time.as_u64().or_else(|| {
        let date = OffsetDateTime::parse(time.as_str()?, &Rfc3339).ok()?;
        u64::try_from(date.unix_timestamp_nanos() / 1_000_000).ok()
    })?;
    Some(Row {
        user,
        item,
        context: activity.get("contextUri").and_then(Value::as_str).and_then(Uri::from_api),
        playing: activity.get("isPlaying").and_then(Value::as_bool),
        timestamp_ms,
    })
}

fn add_entity(body: &mut Vec<u8>, uri: &Uri, kinds: &[u64]) {
    let mut entity = Vec::new();
    write_string_field(&mut entity, 1, uri.as_str());
    for &kind in kinds {
        let mut query = Vec::new();
        write_varint_field(&mut query, 1, kind);
        write_bytes_field(&mut entity, 2, &query);
    }
    write_bytes_field(body, 2, &entity);
}

fn nested<'a>(fields: &[WireField<'a>], n: u32) -> Result<Vec<WireField<'a>>, ApiError> {
    decode_fields(first_bytes(fields, n).unwrap_or_default())
}

fn repeated<'a, 'b>(fields: &'b [WireField<'a>], n: u32) -> impl Iterator<Item = &'a [u8]> + 'b {
    fields.iter().filter(move |f| f.number == n && f.wire_type == 2).map(|f| f.bytes)
}

fn load_details(info: &mut Details, kind: u64, data: &[u8]) -> Result<(), ApiError> {
    let fields = decode_fields(data)?;
    match kind {
        SMART_SHUFFLE => info.smart_shuffle = first_varint(&fields, 1) == Some(1),
        IDENTITY => {
            info.name = first_string(&fields, 2).into();
            let parent = nested(&fields, 4)?;
            if let Some(uri) = Uri::from_api(&first_string(&parent, 2)).filter(|u| u.kind() == UriKind::Album) {
                info.album = Some(AlbumRef { uri, name: first_string(&parent, 1).into() });
            }
            for entry in repeated(&fields, 5) {
                let artist = decode_fields(entry)?;
                let Some(uri) = Uri::from_api(&first_string(&artist, 2)) else { continue };
                let name = first_string(&artist, 1).into();
                match uri.kind() {
                    UriKind::Artist => info.artists.push(ArtistRef { uri, name }),
                    UriKind::Author if info.author.is_none() => info.author = Some((uri, name)),
                    _ => {}
                }
            }
        }
        VISUAL => {
            let cover = nested(&fields, 1)?;
            let mut images = Vec::new();
            for entry in repeated(&cover, 1) {
                let image = decode_fields(entry)?;
                let url = first_string(&nested(&image, 1)?, 1);
                let size = first_varint(&image, 2).and_then(|n| u32::try_from(n).ok());
                let picture = Image::named(&url, size, size);
                if picture.url.starts_with("https://") {
                    images.push(picture);
                }
            }
            info.images = ImageSet::from_vec(images);
        }
        VIDEO_RELATIONS => {
            for entry in repeated(&fields, 1) {
                let related = decode_fields(entry)?;
                let Some(uri) = Uri::from_api(&first_string(&related, 1)).filter(|u| u.kind() == UriKind::Track) else {
                    continue;
                };
                for relation in repeated(&related, 2) {
                    if first_bytes(&decode_fields(relation)?, 5).is_some() {
                        info.audio = Some(uri);
                        return Ok(());
                    }
                }
            }
        }
        LIST => {
            let capabilities = nested(&fields, 9)?;
            let format = first_string(&fields, 23);
            info.name = first_string(&fields, 3).into();
            info.can_open = first_varint(&capabilities, 1) == Some(1)
                && matches!(
                    format.as_str(),
                    "" | "artistsets"
                        | "chart"
                        | "editorial"
                        | "format-shows"
                        | "format-shows-shuffle"
                        | "inspiredby-mix"
                        | "sporty"
                        | "topic-mix"
                );
        }
        _ => {}
    }
    Ok(())
}

fn parse_metadata(bytes: &[u8], details: &mut HashMap<Uri, Details>) -> Result<(), ApiError> {
    let batch = decode_fields(bytes)?;
    for group in repeated(&batch, 2) {
        let group = decode_fields(group)?;
        let Some(kind) = first_varint(&group, 2) else { continue };
        for entry in repeated(&group, 3) {
            let row = decode_fields(entry)?;
            let header = nested(&row, 1)?;
            if !matches!(first_varint(&header, 1), None | Some(0 | 200)) {
                continue;
            }
            let Some(uri) = Uri::from_api(&first_string(&row, 2)) else { continue };
            let Some(info) = details.get_mut(&uri) else { continue };
            let any = nested(&row, 3)?;
            if let Some(payload) = first_bytes(&any, 2) {
                load_details(info, kind, payload)?;
            }
        }
    }
    Ok(())
}

impl SpotifyClient {
    /// The service decides eligibility per context. A missing answer grants no mode.
    pub async fn smart_shuffle_eligible(&self, context: &Uri) -> Result<bool, ApiError> {
        if context.kind() != UriKind::Playlist {
            return Ok(false);
        }
        let mut body = Vec::new();
        add_entity(&mut body, context, &[SMART_SHUFFLE]);
        let data = self.spclient_post_proto("/extended-metadata/v0/extended-metadata", body).await?;
        let mut details = HashMap::from([(context.clone(), Details::default())]);
        parse_metadata(&data, &mut details)?;
        Ok(details[context].smart_shuffle)
    }

    async fn panel_details(
        &self,
        uris: impl Iterator<Item = Uri> + Send,
        video: Option<&Uri>,
    ) -> Result<HashMap<Uri, Details>, ApiError> {
        let mut details = HashMap::new();
        let mut keys = Vec::new();
        for uri in uris.chain(video.cloned()) {
            if let std::collections::hash_map::Entry::Vacant(slot) = details.entry(uri) {
                keys.push(slot.key().clone());
                slot.insert(Details::default());
            }
        }
        for group in keys.chunks(100) {
            let mut body = Vec::new();
            for uri in group {
                let kinds: &[u64] = if Some(uri) == video {
                    &[VISUAL, VIDEO_RELATIONS]
                } else if video.is_some() {
                    &[IDENTITY, VISUAL, VIDEO_RELATIONS]
                } else if uri.kind() == UriKind::Playlist {
                    &[LIST]
                } else {
                    &[IDENTITY, VISUAL]
                };
                add_entity(&mut body, uri, kinds);
            }
            let data = self.spclient_post_proto("/extended-metadata/v0/extended-metadata", body).await?;
            parse_metadata(&data, &mut details)?;
        }
        Ok(details)
    }

    pub async fn listening_activity(&self) -> Result<Vec<ListeningActivity>, ApiError> {
        let v =
            self.spclient_post_json("/listening-activity/v1/feed", &json!({"unused":true,"resultLimit":100})).await?;
        let entities = v.get("entities").and_then(Value::as_array);
        if entities.is_none() && !v.as_object().is_some_and(|obj| obj.is_empty()) {
            return Err(ApiError::Decode("missing listening activity entities".into()));
        }
        let mut rows: Vec<_> = entities.into_iter().flatten().take(100).filter_map(parse_row).collect();
        rows.sort_by_key(|r| std::cmp::Reverse((r.playing == Some(true), r.timestamp_ms)));
        let keys = rows.iter().flat_map(|r| {
            [
                Some(&r.user),
                Some(&r.item),
                r.context.as_ref().filter(|u| matches!(u.kind(), UriKind::Album | UriKind::Artist | UriKind::Playlist)),
            ]
            .into_iter()
            .flatten()
            .cloned()
        });
        let details = self.panel_details(keys, None).await?;
        Ok(rows
            .into_iter()
            .filter_map(|row| {
                let user = details.get(&row.user)?;
                let track = track_from_details(&row.item, details.get(&row.item)?);
                let context = row
                    .context
                    .and_then(|u| {
                        let info = details.get(&u)?;
                        let allowed = match u.kind() {
                            UriKind::Playlist => info.can_open,
                            UriKind::Album | UriKind::Artist => true,
                            _ => false,
                        };
                        (allowed && !info.name.is_empty()).then(|| (u, info.name.clone()))
                    })
                    .or_else(|| track.album.as_ref().map(|a| (a.uri.clone(), a.name.clone())));
                Some(ListeningActivity {
                    user: ProfilePerson {
                        uri: row.user,
                        name: user.name.clone(),
                        images: user.images.clone(),
                        is_artist: false,
                    },
                    track,
                    context,
                    playing: row.playing,
                    timestamp_ms: row.timestamp_ms,
                })
            })
            .collect())
    }

    pub async fn related_tracks(&self, current: &Uri, videos: &[Uri]) -> Result<(Vec<Track>, Option<Track>), ApiError> {
        let media = self.related_media(current, videos).await?;
        Ok((media.videos, media.audio))
    }

    pub async fn related_media(&self, current: &Uri, videos: &[Uri]) -> Result<RelatedMedia, ApiError> {
        let details = self.panel_details(videos.iter().take(100).cloned(), Some(current)).await?;
        let mut media = RelatedMedia::default();
        if let Some(info) = details.get(current) {
            media.cover = info.images.clone();
            if let Some(uri) = info.audio.as_ref().filter(|uri| *uri != current) {
                let audio = self.panel_details(std::iter::once(uri.clone()), None).await?;
                media.audio = audio.get(uri).map(|info| track_from_details(uri, info));
                media.alternate = Some(uri.clone());
            }
        }
        // The shelf can include different songs. Only a video linked back to this
        // exact audio URI can be offered by the Switch to Video button.
        for uri in videos.iter().take(100).filter(|u| *u != current) {
            let Some(info) = details.get(uri) else { continue };
            if media.alternate.is_none() && info.audio.as_ref() == Some(current) {
                media.alternate = Some(uri.clone());
            }
            media.videos.push(track_from_details(uri, info));
        }
        Ok(media)
    }

    pub async fn chapter_author(&self, chapter: &Uri) -> Result<Option<gravify_model::EntityCard>, ApiError> {
        let chapter_info = self.panel_details(std::iter::once(chapter.clone()), None).await?;
        let Some((uri, name)) = chapter_info.get(chapter).and_then(|info| info.author.clone()) else { return Ok(None) };
        let mut profiles = self.panel_details(std::iter::once(uri.clone()), None).await?;
        let author = profiles.remove(&uri).unwrap_or_default();
        Ok(Some(gravify_model::EntityCard {
            uri,
            kind: UriKind::Author,
            title: if author.name.is_empty() { name } else { author.name },
            images: author.images,
            round: true,
            ..Default::default()
        }))
    }

    pub async fn canvas(&self, uri: &Uri) -> Result<Option<CanvasMedia>, ApiError> {
        if uri.kind() != UriKind::Track {
            return Ok(None);
        }
        let mut entity = Vec::new();
        write_string_field(&mut entity, 1, uri.as_str());
        let mut request = Vec::new();
        write_bytes_field(&mut request, 1, &entity);
        let response = self.spclient_post_proto("/canvaz-cache/v0/canvases", request).await?;
        parse_canvas(&response, uri)
    }
}

fn track_from_details(uri: &Uri, info: &Details) -> Track {
    Track {
        uri: uri.clone(),
        name: info.name.clone(),
        images: info.images.clone(),
        artists: info.artists.clone().into(),
        album: info.album.clone(),
        ..Default::default()
    }
}

fn parse_canvas(data: &[u8], requested: &Uri) -> Result<Option<CanvasMedia>, ApiError> {
    let response = decode_fields(data)?;
    for entry in repeated(&response, 1) {
        let fields = decode_fields(entry)?;
        let entity = first_string(&fields, 5);
        if !entity.is_empty() && entity != requested.as_str() {
            continue;
        }
        let raw = first_string(&fields, 2);
        let Ok(url) = url::Url::parse(&raw) else { continue };
        if url.scheme() != "https" || !url.path().ends_with(".mp4") {
            continue;
        }
        // A clip URL alone does not tell us whether a thumbnail exists.
        return Ok(Some(CanvasMedia { url: raw.into(), poster: ImageSet::default() }));
    }
    Ok(None)
}
