use gravify_api::parsers::*;
use gravify_model::*;
use serde_json::{json, Value};

fn playlist(items: Value) -> Value {
    json!({"data":{"playlistV2":{"__typename":"Playlist","content":{"items":items, "totalCount":25}}}})
}

#[test]
fn mixed_playlist_preserves_indices_uids_and_unavailable_rows() {
    let rows = json!([
        null,
        {"uid":"missing","itemV2":{"data":null}},
        {"uid":"local","itemV2":{"_uri":"spotify:local:a:b:c:123","data":{"__typename":"LocalTrack","name":"Local"}}},
        {"uid":"gone","itemV2":{"_uri":"spotify:track:x","data":{"__typename":"NotFound"}}},
        {"uid":"denied","itemV2":{"data":{"__typename":"Track","uri":"spotify:track:y","playability":{"playable":false}}}},
        {"uid":"episode","itemV2":{"data":{"__typename":"Episode","uri":"spotify:episode:e","duration":{"totalMilliseconds":1250}}}},
        {"uid":"bad","itemV2":{"data":{"__typename":"Episode"}}},
        {"uid":"last","itemV2":{"data":{"__typename":"Track","uri":"spotify:track:z"}}}
    ]);
    let page = parse_playlist(&playlist(rows), &Uri::playlist("p"), PageCursor::new(5, 50)).unwrap();
    assert_eq!(page.items.len(), 8);
    assert_eq!(page.items[7].uid.as_ref(), "last");
    assert_eq!(page.items[2].content.uri().kind(), UriKind::Local);
    assert_eq!(page.items[3].content.uri(), &Uri::track("x"));
    for row in &page.items[..5] {
        assert!(!row.content.as_track().unwrap().playable);
    }
    assert!(matches!(page.items[5].content, PlaylistItemContent::Episode(_)));
    assert_eq!(page.total_duration_ms, 124_250, "the length of the local song counts too");
    assert_eq!(page.total_count, 25);
    assert_eq!(page.next_cursor, Some(PageCursor::new(13, 50)));
}

/// The service sends only the title of a song that lies on somebody's PC. The rest is in its address.
#[test]
fn a_local_song_has_the_names_of_its_address() {
    let song = json!({"_uri":"spotify:local:F%C3%A9rn%2C+Elm:A%3A+B:Green+Year:61","data":{"__typename":"LocalTrack","name":"Green Year"}});
    let rows = json!([{"uid":"one","itemV2":song}]);
    let list = parse_playlist(&playlist(rows), &Uri::playlist("p"), PageCursor::first(2)).unwrap();
    let liked = json!({"data":{"me":{"library":{"tracks":{"items":[{"track":song}],"totalCount":1}}}}});
    let liked = parse_liked_songs(&liked, PageCursor::first(2)).unwrap();
    for t in [list.items[0].content.as_track().unwrap(), &liked.items[0]] {
        let artists: Vec<_> = t.artists.iter().map(|a| &*a.name).collect();
        assert_eq!(
            (&*t.name, &artists[..], t.duration_ms, t.playable),
            ("Green Year", &["Férn, Elm"][..], 61_000, false)
        );
        let album = t.album.as_ref().unwrap();
        assert_eq!((&*album.name, album.uri.as_str()), ("A: B", ""));
    }
}

#[test]
fn liked_and_album_rows_keep_unavailable_slots() {
    let value = json!({"data":{"me":{"library":{"tracks":{"items":[null,{"track":{"data":{"__typename":"NotFound"}}},{"track":{"data":{"__typename":"Track","uri":"spotify:track:z"}}}],"totalCount":12}}}}});
    let page = parse_liked_songs(&value, PageCursor::new(4, 50)).unwrap();
    assert_eq!(page.items.len(), 3);
    assert!(!page.items[0].playable);
    assert_eq!(page.items[2].uri, Uri::track("z"));
    assert_eq!(page.next, Some(PageCursor::new(7, 50)));
    assert!(!parse_track(&Value::Null, None).playable);
}

#[test]
fn playlist_and_album_duration_saturate() {
    let track = json!({"__typename":"Track","uri":"spotify:track:x","duration":{"totalMilliseconds":u64::MAX}});
    let row = json!({"itemV2":{"data":track}});
    let page = parse_playlist(&playlist(json!([row, row])), &Uri::playlist("p"), PageCursor::first(2)).unwrap();
    assert_eq!(page.total_duration_ms, u64::MAX);
    let album = json!({"data":{"albumUnion":{"tracksV2":{"items":[track,track]}}}});
    assert_eq!(parse_album(&album, PageCursor::first(2)).unwrap().total_duration_ms, u64::MAX);
}

#[test]
fn malformed_track_ids_are_rejected() {
    for id in ["1", "00000000000000000000001", "ZZZZZZZZZZZZZZZZZZZZZZ", "000000000000000000000é"] {
        assert!(base62_to_hex_gid(id).is_none());
    }
    assert!(hex_gid_to_base62("+0000000000000000000000000000001").is_none());
    let max = "ffffffffffffffffffffffffffffffff";
    assert_eq!(base62_to_hex_gid(&hex_gid_to_base62(max).unwrap()).as_deref(), Some(max));
}

#[test]
fn profile_page_without_total_advances_over_unreadable_rows() {
    let page = parse_profile_playlists_proto(&[10, 0, 10, 0], PageCursor::new(8, 2)).unwrap();
    assert_eq!(page.total, None);
    assert_eq!(page.items.len(), 2);
    assert_eq!(page.next, Some(PageCursor::new(10, 2)));
}

#[test]
fn protobuf_rejects_overflowing_numbers() {
    assert!(parse_profile_privacy_proto(&[24, 255, 255, 255, 255, 255, 255, 255, 255, 255, 3]).is_err());
    assert!(parse_profile_privacy_proto(&[152, 128, 128, 128, 128, 1, 1]).is_err());
}

#[test]
fn unknown_totals_do_not_terminate_full_pages_or_repeat_max_offset() {
    let value = json!({"data":{"playlistV2":{"__typename":"Playlist","content":{"items":[null]}}}});
    let page = parse_playlist(&value, &Uri::playlist("p"), PageCursor::new(5, 1)).unwrap();
    assert_eq!(page.total_count, 6);
    assert_eq!(page.next_cursor, Some(PageCursor::new(6, 1)));
    let value = json!({"data":{"albumUnion":{"tracksV2":{"items":[null]}}}});
    let album = parse_album(&value, PageCursor::new(5, 1)).unwrap();
    assert_eq!(album.total_tracks, 6);
    assert_eq!(album.next_cursor, Some(PageCursor::new(6, 1)));
    assert_eq!(parse_album_tracks(&value, PageCursor::new(u64::MAX, 1)).unwrap().next, None);
}
#[test]
fn large_lists_preserve_row_order() {
    let rows: Vec<_> = (0..10000).map(|i| json!({"uid":i.to_string(),"itemV2":{"data":null}})).collect();
    let page = parse_playlist(&playlist(json!(rows)), &Uri::playlist("p"), PageCursor::first(10000)).unwrap();
    assert_eq!(page.items.len(), 10000);
    assert_eq!(page.items[9999].uid.as_ref(), "9999");

    let mut contributors: Vec<_> =
        (0..10000).map(|i| json!({"name":"Fixture","roleGroup":{"name":i.to_string()}})).collect();
    contributors.push(contributors[0].clone());
    let credits =
        parse_track_credits(&json!({"data":{"trackUnion":{"creditsTrait":{"contributors":{"items":contributors}}}}}));
    assert_eq!(credits.groups.len(), 10000);
    assert_eq!(credits.groups[0].contributors.len(), 2);
    assert_eq!(credits.groups[9999].name.as_ref(), "9999");
}

#[test]
fn missing_library_and_search_rows_do_not_shift_the_page() {
    let value = json!({"data":{"me":{"libraryV3":{"items":[null,{"item":{"_uri":"spotify:playlist:p","data":{"__typename":"Playlist"}}}]}}}});
    let page = parse_library_v3(&value, PageCursor::new(5, 2)).unwrap();
    // Neither row has a name, so there is nothing to show; they still count for the place of the next page.
    assert!(page.items.is_empty());
    assert_eq!(page.total_count, 7);
    assert_eq!(page.next_cursor, Some(PageCursor::new(7, 2)));
    let value = json!({"data":{"searchV2":{"tracksV2":{"items":[null,{"item":{"data":{"__typename":"Track","uri":"spotify:track:t"}}}]}}}});
    let page = parse_search(&value, "example", PageCursor::new(5, 2));
    assert_eq!(page.tracks.items.len(), 2);
    assert!(!page.tracks.items[0].playable);
}

#[test]
fn oversized_numbers_never_wrap_into_valid_track_numbers_or_dimensions() {
    let large = u64::from(u32::MAX) + 2;
    let t = parse_track(&json!({"trackNumber":large,"discNumber":large}), None);
    assert_eq!((t.track_number, t.disc_number), (0, 0));
    let m = parse_track_metadata_v4(&json!({"canonical_uri":"spotify:track:t","number":large,"disc_number":large}))
        .unwrap();
    assert_eq!((m.track.track_number, m.track.disc_number), (0, 0));
    let images = parse_images(&json!({"sources":[{"url":"https://example.invalid","width":large,"height":large}]}));
    let image = images.sources.first().unwrap();
    assert_eq!((image.width, image.height), (None, None));
}

#[test]
fn the_user_name_of_an_owner_is_kept_where_it_is_sent() {
    let list = |owner| json!({"__typename":"Playlist","uri":"spotify:playlist:a","name":"A","ownerV2":{"data":owner}});
    for (owner, wanted) in [(json!({"name":"Mira","username":"mira"}), "mira"), (json!({"name":"Mira"}), "")] {
        assert_eq!(&*parse_entity_card(&json!({"data":list(owner.clone())})).unwrap().owner, wanted);
        let row = json!({"item":{"_uri":"spotify:playlist:a","data":list(owner)}});
        let library = json!({"data":{"me":{"libraryV3":{"items":[row]}}}});
        assert_eq!(&*parse_library_v3(&library, PageCursor::first(20)).unwrap().items[0].owner, wanted);
    }
}

#[test]
fn search_names_makers_where_a_page_describes_the_list() {
    let list = json!({"data":{"__typename":"Playlist","uri":"spotify:playlist:a","name":"A","description":"<a>Rain</a> &amp; fog","ownerV2":{"data":{"name":"Mira"}}}});
    let album = json!({"data":{"__typename":"Album","uri":"spotify:album:b","name":"B","date":{"year":1959},"artists":{"items":[{"uri":"spotify:artist:c","profile":{"name":"Mira"}}]}}});
    let book = json!({"data":{"__typename":"Audiobook","uri":"spotify:show:d","name":"D","authorsV2":[{"name":"Mira"},{"name":"Noor"}]}});
    let shown = parse_entity_card(&list).unwrap();
    assert_eq!((&*shown.subtitle, &*shown.description), ("Mira", "Rain & fog"));
    let results = json!({"data":{"searchV2":{
        "playlists":{"items":[list]},"albumsV2":{"items":[album]},"audiobooks":{"items":[book]}
    }}});
    let found = parse_search(&results, "a", PageCursor::first(20));
    assert_eq!(&*found.playlists.items[0].description, "");
    assert_eq!(found.albums.items[0].year, Some(1959));
    assert_eq!(&*found.audiobooks.items[0].subtitle, "Mira, Noor");
}

#[test]
fn an_audiobook_that_is_not_out_yet_says_when_it_comes() {
    let book = |ahead: bool, end: serde_json::Value| {
        let book = json!({"__typename":"Audiobook","uri":"spotify:show:d","name":"D","isPreRelease":ahead,
            "publishDate":{"isoString":"2027-10-14T00:00:00Z"},"preReleaseEndDateTime":end});
        parse_entity_card(&json!({ "data": book })).unwrap().releases
    };
    assert_eq!(book(true, json!(null)).as_deref(), Some("2027-10-14T00:00:00Z"));
    let end = json!({"isoString":"2027-10-13T22:00:00Z"});
    assert_eq!(book(true, end).as_deref(), Some("2027-10-13T22:00:00Z"));
    assert_eq!(book(false, json!(null)), None);
}

#[test]
fn a_list_made_for_someone_names_them_and_keeps_its_banner() {
    let mut value = playlist(json!([]));
    value["data"]["playlistV2"]["attributes"] = json!([
        {"key":"header_image_url_desktop","value":"https://example.com/wide"},
        {"key":"madeFor.username","value":"listener"},
        {"key":"madeFor.displayed","value":"1"}
    ]);
    let read = |v: &Value| parse_playlist(v, &Uri::playlist("p"), PageCursor::first(2)).unwrap();
    let page = read(&value);
    assert_eq!(page.header_image.largest(), Some("https://example.com/wide"));
    assert_eq!(&*page.made_for.unwrap().username, "listener");
    value["data"]["playlistV2"]["attributes"][2]["value"] = json!("0");
    assert!(read(&value).made_for.is_none());
    assert!(read(&playlist(json!([]))).made_for.is_none());
}

#[test]
fn albums_and_artists_bring_the_two_colors_of_their_header() {
    let set =
        |r: u8| json!({"backgroundBase":{"red":r,"green":2,"blue":3},"textSubdued":{"red":200,"green":r,"blue":1}});
    let palette = json!({"extractedColorSet":{"minContrast":set(90),"highContrast":set(60),"higherContrast":set(30)}});
    let expected = Some(HeaderColors {
        top: RgbColor::new(90, 2, 3),
        bottom: RgbColor::new(30, 2, 3),
        quiet: Some(RgbColor::new(200, 30, 1)),
    });
    let album = json!({"data":{"albumUnion":{"uri":"spotify:album:a","visualIdentity":{"squareCoverImage":palette},
        "tracksV2":{"items":[],"totalCount":0}}}});
    assert_eq!(parse_album(&album, PageCursor::first(2)).unwrap().shades, expected);
    let artist =
        json!({"data":{"artistUnion":{"uri":"spotify:artist:a","visualIdentity":{"wideFullBleedImage":palette}}}});
    assert_eq!(parse_artist(&artist).unwrap().shades, expected);
}

#[test]
fn an_episode_keeps_its_wide_picture_beside_the_cover() {
    let picture =
        |url: &str| json!({"image":{"data":{"__typename":"ImageV2","sources":[{"url":url,"maxWidth":1280}]}}});
    let mut data = json!({
        "__typename":"Episode","uri":"spotify:episode:e","coverArt":{"sources":[{"url":"square","width":640}]},
        "visualIdentity":{"sixteenByNineCoverImage":picture("wide")}
    });
    let read = |data: &Value| parse_episode(&json!({"data":{"episodeUnionV2":data}})).unwrap();
    let episode = read(&data);
    assert_eq!((episode.images.pick(640), episode.wide_images.pick(640)), (Some("square"), Some("wide")));
    data["visualIdentity"]["sixteenByNineCoverImage"] = Value::Null;
    assert!(read(&data).wide_images.is_empty());
}

#[test]
fn songs_with_a_video_owners_with_a_portrait_and_clips_of_a_page_are_read() {
    let song = |videos: u64| {
        json!({"uid": videos.to_string(), "itemV2":{"data":{"__typename":"Track","uri":"spotify:track:z",
            "associationsV3":{"videoAssociations":{"totalCount":videos}}}}})
    };
    let mut answer = playlist(json!([song(0), song(1)]));
    let image =
        |name: &str| json!({"sources":[{"url":format!("https://i.scdn.co/image/{name}"),"width":64,"height":64}]});
    answer["data"]["playlistV2"]["ownerV2"] =
        json!({"data":{"__typename":"User","username":"o","name":"O","uri":"spotify:user:o","avatar":image("face")}});
    let page = parse_playlist(&answer, &Uri::playlist("p"), PageCursor::new(0, 50)).unwrap();
    let videos: Vec<_> = page.items.iter().map(|row| row.content.as_track().unwrap().has_video).collect();
    assert_eq!(videos, [false, true]);
    assert_eq!(page.owner.images.pick(64), Some("https://i.scdn.co/image/face"));

    let artist = json!({"data":{"artistUnion":{"__typename":"Artist","uri":"spotify:artist:a","profile":{"name":"A",
        "pinnedItem":{"comment":"Out now","backgroundImageV2":{"data":image("back")},
            "itemV2":{"data":{"__typename":"Playlist","uri":"spotify:playlist:p","name":"P"}}}},
        "watchFeedEntrypoint":{"thumbnailImage":image("clip")}}}});
    let page = artist_details(&artist, 0).unwrap();
    assert_eq!(page.artist.feed.pick(64), Some("https://i.scdn.co/image/clip"));
    assert_eq!(&*page.pick_comment, "Out now");
    assert_eq!(page.pick_backdrop.pick(64), Some("https://i.scdn.co/image/back"));
}

fn message(fields: &[(u8, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    for (field, bytes) in fields {
        out.push(field << 3 | 2);
        // Lengths of this test fit into two bytes.
        out.extend([bytes.len() as u8 | 0x80, (bytes.len() >> 7) as u8]);
        out.extend(*bytes);
    }
    out
}

#[test]
fn a_playlist_without_a_picture_shows_the_four_covers_of_its_songs() {
    let ids = ["a", "b", "c", "d"].map(|c| c.repeat(40));
    let picture = format!("spotify:mosaic:{}", ids.join(":"));
    let four = format!("https://mosaic.scdn.co/300/{}", ids.concat());
    let list = message(&[(1, b"spotify:playlist:p"), (2, b"Mine"), (3, picture.as_bytes())]);

    let all = parse_profile_playlists_proto(&message(&[(1, &list)]), PageCursor::new(0, 2)).unwrap();
    assert_eq!(all.items[0].images.largest(), Some(&*four), "all public playlists");
    let profile = parse_profile_view_proto(&message(&[(1, b"spotify:user:u"), (8, &list)]), "u").unwrap();
    assert_eq!(profile.public_playlists.items[0].images.largest(), Some(&*four), "the profile");

    let mut page = playlist(json!([]));
    page["data"]["playlistV2"]["images"] = json!({"items":[{"sources":[{"url": picture}]}]});
    let page = parse_playlist(&page, &Uri::playlist("p"), PageCursor::first(2)).unwrap();
    assert_eq!(page.images.largest(), Some(&*four), "the page of the playlist");
}
