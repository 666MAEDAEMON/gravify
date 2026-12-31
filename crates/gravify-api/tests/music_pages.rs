use async_trait::async_trait;
use gravify_api::transport::{ReplayTransport, Transport, TransportRequest, TransportResponse};
use gravify_api::{parsers, ApiError, SpotifyClient};
use gravify_model::{PageCursor, ReleaseKind, Uri};
use serde_json::{json, Value};
use std::sync::Arc;

fn answer(reply: &Value) -> TransportResponse {
    TransportResponse {
        status: 200,
        content_type: Some("application/json".into()),
        headers: vec![],
        body: serde_json::to_vec(reply).unwrap(),
    }
}

struct Music;
#[async_trait]
impl Transport for Music {
    async fn send(&self, r: TransportRequest) -> Result<TransportResponse, ApiError> {
        let reply = if r.url.ends_with("/playlistextender/extendp/") {
            assert_eq!(r.method.as_str(), "POST");
            assert_eq!(
                serde_json::from_slice::<Value>(r.body.as_deref().unwrap()).unwrap(),
                json!({"playlistURI":"spotify:playlist:test","trackSkipIDs":["skip"],"numResults":11})
            );
            json!({"recommendedTracks":[{"id":"next","name":"Right Here","duration":198000,"explicit":true,
              "artists":[{"id":"singer","name":"Singer"}],"album":{"id":"record","name":"Record","imageUrl":"https://example.invalid/image"}}]})
        } else {
            match r.operation.as_deref() {
                Some("albumPreRelease") => assert_eq!(r.variables, Some(json!({"uri":"spotify:prerelease:test"}))),
                Some("albumPreReleaseTracks") => {
                    assert_eq!(r.variables, Some(json!({"uri":"spotify:prerelease:test","offset":50,"limit":50})))
                }
                Some("getTrack") => {
                    let song = json!({"__typename":"Track","uri":"spotify:track:song",
                        "albumOfTrack":{"uri":"spotify:album:record","name":"Record"}});
                    let audio = json!({"items":[{"trackAudio":{"data":song}}]});
                    let reply = json!({"data":{"trackUnion":{"__typename":"Track","uri":"spotify:track:video","name":"V",
                        "mediaType":"VIDEO","associationsV3":{"audioAssociations":audio}}}});
                    return Ok(answer(&reply));
                }
                _ => panic!("unexpected operation"),
            }
            json!({"data":{"lookup":[{"data":{"__typename":"PreRelease","uri":"spotify:prerelease:test",
              "releaseDate":"2099-03-31T00:00:00Z","preReleaseContent":{
                "uri":"spotify:album:future","name":"Next","artists":{"items":[{"data":{"__typename":"Artist","profile":{"name":"Singer"},"uri":"spotify:artist:singer"}}]},
                "tracks":{"items":[{"uri":"spotify:track:preview","name":"Preview","duration":{"totalMilliseconds":54000}}],"totalCount":51}}}}]}})
        };
        Ok(answer(&reply))
    }
}

#[tokio::test]
async fn recommendations_are_refilled() {
    let client = SpotifyClient::new(Arc::new(Music));
    let page = client.playlist_recommendations(&Uri::playlist("test"), &[Uri::track("skip")], 11).await.unwrap();
    let t = &page.items[0];
    assert_eq!(t.uri, Uri::track("next"));
    assert_eq!(t.artists[0].uri, Uri::artist("singer"));
    assert_eq!(t.album.as_ref().unwrap().uri, Uri::album("record"));
    assert!(t.explicit && !t.images.is_empty());
    assert_eq!(t.duration_ms, 198000);
    assert!(client.playlist_recommendations(&Uri::track("not-a-playlist"), &[], 10).await.is_err());
}

#[tokio::test]
async fn prerelease_has_its_own_cache_identity_and_pages() {
    let client = SpotifyClient::new(Arc::new(Music));
    let uri = Uri::from_api("spotify:prerelease:test").unwrap();
    for offset in [0, 50] {
        let page = client.album_page(&uri, PageCursor::new(offset, 50)).await.unwrap();
        assert_eq!(page.uri, uri);
        assert_eq!(page.released_album, Some(Uri::album("future")));
        assert_eq!(page.tracks[0].uri, Uri::track("preview"));
        assert_eq!(&*page.artists[0].name, "Singer");
        assert!(page.release.is_some_and(|s| s > 0.));
    }
}

#[test]
fn overview_decodes_optional_shelves_without_losing_base_artist() {
    let playlist = json!({"data":{"__typename":"Playlist","name":"P","uri":"spotify:playlist:p"}});
    let data = json!({"data":{"artistUnion":{
        "uri":"spotify:artist:a","onPlatformReputationTrait":{"verification":{"isVerified":true}},
        "stats":{"worldRank":42},"profile":{"name":"Artist","biography":{"type":"AUTOBIOGRAPHY","text":"<p><b>Bio</b></p><p>More</p>"},
        "playlistsV2":{"items":[playlist]},"pinnedItem":{"type":"MUSIC_VIDEO","itemV2":playlist}},
        "relatedContent":{"featuringV2":{"items":[playlist]},"discoveredOnV2":{"items":[playlist]}},
        "goods":{"concerts":{"items":[{"data":{"uri":"spotify:concert:x","title":"Evening","location":{"name":"Venue","city":"City"},"startDateIsoString":"2030-04-23T14:00:00Z"}}]},
        "merch":{"items":[{"data":{"name":"Hat","uri":"spotify:merch:hat","url":"https://example.invalid/shop"}}]}}
    }}});
    let a = parsers::artist_details(&data, 0).unwrap();
    assert!(a.verified && a.bio_own);
    assert_eq!(&*a.bio, "Bio\n\nMore");
    assert_eq!(a.rank, Some(42));
    assert_eq!(a.playlists.len(), 1);
    assert_eq!(a.discovered.len(), 1);
    assert_eq!(a.featuring.len(), 1);
    assert!(a.pick.is_some());
    assert!(a.pick_video);
    let c = &a.concerts[0];
    assert_eq!(
        (&*c.title, &*c.date, &*c.time, c.uri.as_str()),
        ("Evening", "2030-04-23", "14:00", "spotify:concert:x")
    );
    assert_eq!(&*a.merch[0].name, "Hat");
}

#[test]
fn native_album_ignores_a_past_prerelease_end_when_already_released() {
    let mut value = json!({"data":{"albumUnion":{"uri":"spotify:album:test","name":"Record","isPreRelease":false,
        "preReleaseEndDateTime":{"isoString":"1970-01-01T00:01:00Z"},
        "releases":{"items":[{"uri":"spotify:album:test","name":"Record"},{"uri":"spotify:album:b","name":"Bonus"}]}}}});
    let a = parsers::album_page(&value, PageCursor::first(50), 1000).unwrap();
    assert!(a.release.is_none());
    assert_eq!(a.versions.len(), 1);
    value["data"]["albumUnion"]["isPreRelease"] = json!(true);
    let b = parsers::album_page(&value, PageCursor::first(50), 1000).unwrap();
    assert_eq!(b.release, Some(59.));
}

#[tokio::test]
#[ignore = "requires local offline music snapshot"]
async fn recorded_overviews_and_playlist_extender() {
    let root =
        std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join("GravifyLab/snapshot/2026-12-29");
    let replay = Arc::new(ReplayTransport::open(root).unwrap_or_else(|_| panic!("snapshot unavailable")));
    let client = SpotifyClient::new(replay.clone());
    let mut totals = [0; 10];
    for e in replay.entries().iter().filter(|e| e.status == 200) {
        if e.url.ends_with("/playlistextender/extendp/") {
            let result = client.playlist_recommendations(&Uri::playlist("offline"), &[], 20).await;
            if let Ok(page) = result {
                totals[0] += page.items.len();
            }
        }
        let Some(vars) = &e.variables else { continue };
        let Some(uri) = vars["uri"].as_str().and_then(Uri::from_api) else { continue };
        if e.operation.as_deref() == Some("queryArtistOverview") {
            let Ok(a) = client.artist_details(&uri).await else { continue };
            totals[1] += 1;
            totals[2] += a.concerts.len();
            totals[3] += a.gallery.len();
            totals[4] += a.playlists.len();
            totals[5] += a.featuring.len();
            totals[6] += a.related_artists.len();
            totals[7] += a.videos.len();
        } else if e.operation.as_deref() == Some("getAlbum") {
            let Ok(a) = client.album_page(&uri, PageCursor::first(50)).await else { continue };
            totals[8] += a.versions.len();
            totals[9] += a.more.len();
        }
    }
    println!("counts only for recommendations, overviews, concerts, gallery, playlists, featuring, related artists, videos, alternate releases and more releases {totals:?}");
    assert!(totals.into_iter().all(|count| count > 0));
}

#[tokio::test]
async fn a_video_belongs_to_the_album_of_its_song() {
    let video = SpotifyClient::new(Arc::new(Music)).track(&Uri::track("video")).await.unwrap();
    assert!(video.is_video);
    assert_eq!(video.album.unwrap().uri, Uri::album("record"));
}

#[test]
fn a_pick_says_what_it_is() {
    let read = |pinned: Value| {
        let page =
            json!({"data":{"artistUnion":{"uri":"spotify:artist:a","profile":{"name":"A","pinnedItem":pinned}}}});
        parsers::artist_details(&page, 1_000).unwrap()
    };
    // The artists of the entry are not what stands below its name.
    let artists = json!({"items":[{"uri":"spotify:artist:a","profile":{"name":"A"}}]});
    let album = |kind: &str, out: &str| {
        json!({"type":"ALBUM","itemV2":{"data":{"__typename":"Album","uri":"spotify:album:x","name":"X","type":kind,
            "artists":artists,"preReleaseEndDateTime":{"isoString":out}}}})
    };
    let page = read(album("EP", "1970-01-01T00:00:00Z"));
    assert_eq!((&*page.pick.unwrap().subtitle, page.pick_release), ("", Some((ReleaseKind::Ep, false))));
    assert_eq!(read(album("SINGLE", "1970-01-01T00:01:00Z")).pick_release, Some((ReleaseKind::Single, true)));
    let song = json!({"itemV2":{"data":{"__typename":"Track","uri":"spotify:track:t","name":"T","artists":artists}}});
    let page = read(song);
    assert_eq!((&*page.pick.unwrap().subtitle, page.pick_release), ("", None));
    let coming = json!({"itemV2":{"data":{"__typename":"PreRelease","uri":"spotify:prerelease:p",
        "preReleaseContent":{"name":"Soon","type":"ALBUM"}}}});
    let page = read(coming);
    let pick = page.pick.unwrap();
    assert_eq!((pick.uri, &*pick.title), (Uri::prerelease("p"), "Soon"));
    assert_eq!(page.pick_release, Some((ReleaseKind::Album, true)));
    // A music video has a name, a line and a picture of its own.
    let video = json!({"type":"MUSIC_VIDEO","uri":"spotify:track:v","title":"The video","subtitle":"Music video",
        "thumbnailImage":{"data":{"sources":[{"url":"https://i.scdn.co/image/still","width":64,"height":64}]}},
        "itemV2":{"data":{"__typename":"Track","uri":"spotify:track:t","name":"T","artists":artists}}});
    let pick = read(video).pick.unwrap();
    assert_eq!((pick.uri, &*pick.title, &*pick.subtitle), (Uri::track("v"), "The video", "Music video"));
    assert_eq!(pick.images.pick(64), Some("https://i.scdn.co/image/still"));
}

#[test]
fn editorial_visibility_is_not_profile_publication() {
    let mut data = json!({"data":{"playlistV2":{"__typename":"Playlist","public":false,"ownerV2":{"data":{"username":"spotify"}},"content":{"items":[]}}}});
    let visibility =
        |v: &Value| parsers::parse_playlist(v, &Uri::playlist("mix"), PageCursor::first(50)).unwrap().public;
    assert_eq!(visibility(&data), Some(true));
    data["data"]["playlistV2"]["ownerV2"]["data"]["username"] = json!("editor");
    assert_eq!(visibility(&data), None);
    data["data"]["playlistV2"]["permissions"] = json!({"isPrivate":true});
    assert_eq!(visibility(&data), Some(false));
}

#[test]
fn a_row_that_is_withheld_still_says_what_it_is() {
    let row = |v2: Value, uri: &str| json!({"uid": "u", "itemV2": v2, "itemV3": {"data": {"uri": uri}}});
    let blocked = json!({"__typename":"EpisodeOrChapterResponseWrapper","data":{"__typename":"RestrictedContent"}});
    let gone = json!({"__typename":"TrackResponseWrapper","data":{"__typename":"NotFound"}});
    let saved = json!({"__typename":"EpisodeOrChapterResponseWrapper","data":{"__typename":"Episode",
        "uri":"spotify:episode:s","name":"S","episodeDuration":{"totalMilliseconds":41814}}});
    let items = [row(blocked, "spotify:episode:e"), row(gone, "spotify:track:t"), row(saved, "spotify:episode:s")];
    let v = json!({"data":{"playlistV2":{"__typename":"Playlist","uri":"spotify:playlist:p","name":"P",
        "content":{"totalCount":3,"items":items}}}});
    let list = parsers::parse_playlist(&v, &Uri::playlist("p"), PageCursor::first(50)).unwrap();
    let uris: Vec<_> = list.items.iter().map(|i| i.content.uri().as_str()).collect();
    assert_eq!(uris, ["spotify:episode:e", "spotify:track:t", "spotify:episode:s"]);
    assert!(matches!(&list.items[0].content, gravify_model::PlaylistItemContent::Episode(e) if !e.playable));
    // The length has another name here than on the page of the episode. It was shown as 0:00.
    assert!(
        matches!(&list.items[2].content, gravify_model::PlaylistItemContent::Episode(e) if e.duration_ms == 41_814)
    );
}
