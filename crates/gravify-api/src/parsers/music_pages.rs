//! Extra sections carried by the album and artist page requests.
use super::*;
use serde_json::json;

fn array<'a>(node: &'a Value, path: &str) -> impl Iterator<Item = &'a Value> {
    node.pointer(path).and_then(Value::as_array).into_iter().flatten()
}

/// An id becomes part of an address, so nothing else may be in it.
fn plain_id(v: &Value) -> Option<&str> {
    v["id"].as_str().filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric()))
}

pub fn playlist_recommendations(v: &Value) -> Result<Page<Track>, ApiError> {
    let tracks =
        v["recommendedTracks"].as_array().ok_or_else(|| ApiError::Decode("missing recommendedTracks".into()))?;
    let items: Vec<_> = tracks
        .iter()
        .filter_map(|t| {
            let album = &t["album"];
            let artists: Vec<_> = array(t, "/artists")
                .filter_map(|a| Some(ArtistRef { uri: Uri::artist(plain_id(a)?), name: arc_str(a["name"].as_str()?) }))
                .collect();
            let covers = [("imageUrl", 300), ("largeImageUrl", 640)]
                .into_iter()
                .filter_map(|(field, side)| Some((album[field].as_str()?, side)))
                .filter(|(url, _)| url.starts_with("https://"))
                .map(|(url, side)| Image::new(url, Some(side), Some(side)))
                .collect();
            Some(Track {
                uri: Uri::track(plain_id(t)?),
                name: arc_str(t["name"].as_str()?),
                artists: artists.into(),
                album: plain_id(album)
                    .map(|id| AlbumRef { uri: Uri::album(id), name: arc_str(album["name"].as_str().unwrap_or("")) }),
                images: ImageSet::from_vec(covers),
                duration_ms: t["duration"].as_u64().unwrap_or_default(),
                explicit: t["explicit"].as_bool().unwrap_or_default(),
                playable: true,
                ..Track::default()
            })
        })
        .collect();
    let n = items.len() as u64;
    Ok(Page { items, offset: 0, limit: n, total: Some(n), next: None })
}

fn cards(node: &Value, path: &str) -> Vec<EntityCard> {
    array(node, path)
        .filter_map(|entry| {
            let data = entry.get("data").unwrap_or(entry);
            let plain = || {
                let title = data.pointer("/identityTrait/name")?.as_str()?;
                let uri = Uri::from_api(data["uri"].as_str()?)?;
                Some(EntityCard {
                    kind: uri.kind(),
                    uri,
                    title: arc_str(title),
                    images: parse_images(&data["visualIdentityTrait"]["sixteenByNineCoverImage"]["image"]["data"]),
                    ..Default::default()
                })
            };
            parse_entity_card(data).or_else(plain).or_else(|| place(entry))
        })
        .collect()
}

/// The entry an artist put on top of their page, and the kind of a release with whether it is still to come.
fn pick(pinned: &Value, now_ms: u64) -> Option<(EntityCard, Option<(ReleaseKind, bool)>)> {
    let data = pinned.pointer("/itemV2/data")?;
    let release = |content: &Value, coming| {
        let kind = ReleaseKind::from_api(content["type"].as_str().unwrap_or_default());
        Some((kind, coming))
    };
    let (mut card, release) = match data["__typename"].as_str() {
        Some("PreRelease") => {
            let mut content = data["preReleaseContent"].clone();
            content["__typename"] = json!("Album");
            content["uri"] = data["uri"].clone();
            (parse_entity_card(&content)?, release(&content, true))
        }
        Some("Album") => {
            let coming = remaining(&data["preReleaseEndDateTime"], now_ms).is_some_and(|left| left > 0.);
            (parse_entity_card(data)?, release(data, coming))
        }
        _ => (parse_entity_card(data)?, None),
    };
    card.subtitle = Default::default();
    if pinned["type"] == "MUSIC_VIDEO" {
        let text = |key: &str| pinned[key].as_str().filter(|t| !t.is_empty()).map(arc_str);
        card.title = text("title").unwrap_or(card.title);
        card.subtitle = text("subtitle").unwrap_or_default();
        card.uri = pinned["uri"].as_str().and_then(Uri::from_api).unwrap_or(card.uri);
        let still = parse_images(&pinned["thumbnailImage"]["data"]);
        if !still.is_empty() {
            card.images = still
        }
    }
    Some((card, release))
}

/// A concert of an artist.
pub(crate) fn concert(data: &Value) -> Option<Concert> {
    let uri = data["uri"].as_str().filter(|u| u.starts_with("spotify:concert:")).and_then(Uri::from_api)?;
    let date = data["startDateIsoString"].as_str()?;
    Some(Concert {
        uri,
        title: arc_str(data["title"].as_str().unwrap_or_default()),
        city: arc_str(data["location"]["city"].as_str().unwrap_or_default()),
        venue: arc_str(data["location"]["name"].as_str().unwrap_or_default()),
        date: arc_str(date.get(..10).unwrap_or(date)),
        time: arc_str(date.get(11..16).unwrap_or_default()),
    })
}

pub fn artist_details(v: &Value, now_ms: u64) -> Result<ArtistDetails, ApiError> {
    let artist = parse_artist(v)?;
    let a = &v["data"]["artistUnion"];
    let concerts = array(a, "/goods/concerts/items").filter_map(|row| concert(&row["data"])).collect();
    let merch =
        array(a, "/goods/merch/items").filter_map(|row| parse_merch_item(row.get("data").unwrap_or(row))).collect();
    let pinned = &a["profile"]["pinnedItem"];
    let (pick, pick_release) = pick(pinned, now_ms).map_or((None, None), |(card, release)| (Some(card), release));
    let upcoming = a.pointer("/preReleaseV2/data/preReleaseContent").and_then(|c| parse_album_summary(c, None));
    Ok(ArtistDetails {
        artist,
        concerts,
        merch,
        pick,
        pick_release,
        pick_comment: arc_str(pinned["comment"].as_str().unwrap_or_default()),
        pick_backdrop: parse_images(&pinned["backgroundImageV2"]["data"]),
        pick_video: pinned["type"] == "MUSIC_VIDEO",
        upcoming,
        rank: parse_u64_loose(&a["stats"]["worldRank"]).and_then(|n| u32::try_from(n).ok()).filter(|n| *n > 0),
        discovered: cards(a, "/relatedContent/discoveredOnV2/items"),
        playlists: cards(a, "/profile/playlistsV2/items"),
        videos: cards(a, "/relatedMusicVideos/items"),
        other_videos: cards(a, "/unmappedMusicVideosV2/items"),
        ..Default::default()
    })
}

// Absolute RFC 3339 instants only. Never interpret an unspecified zone as local time.
fn timestamp(iso: &str) -> Option<f64> {
    let date = time::OffsetDateTime::parse(iso, &time::format_description::well_known::Rfc3339).ok()?;
    Some(date.unix_timestamp_nanos() as f64 / 1_000_000_000.)
}

fn remaining(date: &Value, now_ms: u64) -> Option<f64> {
    let iso = date.get("isoString").unwrap_or(date).as_str()?;
    Some(timestamp(iso)? - now_ms as f64 / 1000.)
}

pub fn album_page(v: &Value, cursor: PageCursor, now_ms: u64) -> Result<AlbumPage, ApiError> {
    let album = parse_album(v, cursor)?;
    let a = &v["data"]["albumUnion"];
    let versions = array(a, "/releases/items")
        .filter_map(|r| {
            let uri = Uri::from_api(r["uri"].as_str()?)?;
            (uri != album.uri).then(|| AlbumRef { uri, name: arc_str(r["name"].as_str().unwrap_or_default()) })
        })
        .collect();
    let more = array(a, "/moreAlbumsByArtist/items")
        .flat_map(|artist| flatten_releases(artist.pointer("/discography/popularReleasesAlbums/items")))
        .filter_map(card_or_place)
        .filter(|c| c.uri != album.uri)
        .collect();
    let release = if a["isPreRelease"] == true { remaining(&a["preReleaseEndDateTime"], now_ms) } else { None };
    let artist_image = a.pointer("/artists/items/0/visuals/avatarImage").map(parse_images).unwrap_or_default();
    Ok(AlbumPage {
        album,
        versions,
        more,
        release,
        artist_image,
        courtesy: opt_arc_str(a.get("courtesyLine")).filter(|t| !t.is_empty()),
        released_album: None,
    })
}

pub fn prerelease(v: &Value, uri: &Uri, cursor: PageCursor, now_ms: u64) -> Result<AlbumPage, ApiError> {
    let data = array(v, "/data/lookup")
        .map(|item| &item["data"])
        .find(|data| data["uri"] == uri.as_str() && data["__typename"] == "PreRelease")
        .ok_or_else(|| ApiError::Decode("missing prerelease in lookup".into()))?;
    let mut content = data["preReleaseContent"].clone();
    if !content.is_object() {
        return Err(ApiError::Decode("missing prerelease content".into()));
    }
    let released_album = content["uri"].as_str().and_then(Uri::from_api).filter(|u| u.kind() == UriKind::Album);
    content["uri"] = json!(uri.as_str());
    if let Some(c) = content["copyright"].as_str() {
        content["copyright"] = json!({"items":c.lines().map(|line|json!({"text":line})).collect::<Vec<_>>()});
    }
    let mut page = album_page(&json!({"data":{"albumUnion":content}}), cursor, now_ms)?;
    page.release = remaining(&data["releaseDate"], now_ms);
    page.released_album = released_album;
    Ok(page)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn zone_and_fraction_are_part_of_countdown() {
        assert_eq!(timestamp("1970-01-01T03:00:00.500+03:00"), Some(0.5));
        assert_eq!(timestamp("2000-02-29T00:00:00Z"), Some(951782400.));
        assert_eq!(timestamp("2025-02-29T00:00:00Z"), None);
        assert_eq!(timestamp("1970-01-01T00:00:00"), None);
    }
}
