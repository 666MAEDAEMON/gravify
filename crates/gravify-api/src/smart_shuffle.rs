//! What Smart Shuffle asks the service: is the playlist eligible, and which songs fit it.
use crate::{wire::*, ReplayTransport, SpotifyClient, DEFAULT_SPCLIENT_BASE};
use gravify_model::Uri;
use serde_json::json;
use std::fs;
use std::sync::Arc;

#[tokio::test]
async fn smart_shuffle_uses_the_matching_eligibility_and_filters_extender_results() {
    let dir = tempfile::tempdir().unwrap();
    let playlist = Uri::playlist("list");
    let skip = [Uri::track("old")];
    let mut any = Vec::new();
    write_bytes_field(&mut any, 2, &[8, 1]);
    let mut row = Vec::new();
    write_string_field(&mut row, 2, playlist.as_str());
    write_bytes_field(&mut row, 3, &any);
    let mut group = Vec::new();
    write_varint_field(&mut group, 2, 86);
    write_bytes_field(&mut group, 3, &row);
    let mut data = Vec::new();
    write_bytes_field(&mut data, 2, &group);
    fs::write(dir.path().join("metadata"), data).unwrap();
    let items = json!({"recommendedTracks":[
        {"id":"old","name":"Skipped"}, {"id":"bad:id","name":"Invalid"},
        {"id":"new","name":"New","duration":170000,"explicit":true,"artists":[{"id":"a","name":"Artist"}],
         "album":{"id":"b","name":"Album","imageUrl":"https://example.invalid/cover"}},
        {"id":"new","name":"Duplicate"}
    ]});
    fs::write(dir.path().join("tracks"), items.to_string()).unwrap();
    let entry = |seq: u32, path: &str, file: &str| {
        json!({
            "seq":seq, "source":"http","method":"POST","url":format!("{DEFAULT_SPCLIENT_BASE}{path}"),
            "status":200,"body_file":file
        })
    };
    let manifest = format!(
        "{}\n{}\n",
        entry(1, "/extended-metadata/v0/extended-metadata", "metadata"),
        entry(2, "/playlistextender/extendp/", "tracks")
    );
    fs::write(dir.path().join("manifest.jsonl"), manifest).unwrap();
    let client = SpotifyClient::new(Arc::new(ReplayTransport::open(dir.path()).unwrap()));
    assert!(client.smart_shuffle_eligible(&playlist).await.unwrap());
    assert!(!client.smart_shuffle_eligible(&Uri::playlist("other")).await.unwrap());
    assert!(!client.smart_shuffle_eligible(&Uri::album("b")).await.unwrap());
    let tracks = client.playlist_recommendations(&playlist, &skip, 20).await.unwrap().items;
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0].uri, Uri::track("new"));
    assert_eq!(tracks[0].artists[0].uri, Uri::artist("a"));
    assert_eq!(tracks[0].duration_ms, 170000);
    assert!(tracks[0].explicit);
    assert_eq!(tracks[0].images.len(), 1);
}

#[tokio::test]
#[ignore = "local recording, counts only"]
async fn replay_extender_counts_only() {
    let root =
        std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join("GravifyLab/snapshot/2026-12-29");
    let transport = ReplayTransport::open(root).unwrap_or_else(|_| panic!("missing snapshot"));
    let client = SpotifyClient::new(Arc::new(transport));
    let mut count = 0;
    for _ in 0..6 {
        let tracks = client
            .playlist_recommendations(&Uri::playlist("fixture"), &[], 20)
            .await
            .unwrap_or_else(|_| panic!("missing extender response"))
            .items;
        assert!(tracks.iter().all(|t| !t.name.is_empty() && t.duration_ms > 0 && !t.artists.is_empty()));
        count += tracks.len();
    }
    assert!(count > 0);
    println!("extender tracks={count}");
}
