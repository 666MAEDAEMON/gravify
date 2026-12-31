//! Plays a few seconds of one liked song without sound and reports only numbers.
//! Run it through `tools/probe-playback.ps1`, which selects the lab session.

use gravify_api::{LiveConfig, LiveTransport, SessionConfig, SessionManager, SpotifyClient, LAB_MUTEX_NAME};
use gravify_model::{PageCursor, LIKED_SONGS_URI};
use rustify_core::catalog::Track;
use rustify_core::{AudioCache, AuthSession};
use rustify_player::Player;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[tokio::main]
async fn main() {
    let root = PathBuf::from(std::env::var("GRAVIFY_LAB_ROOT").expect("GRAVIFY_LAB_ROOT"));
    let data_dir = PathBuf::from(std::env::var("GRAVIFY_DATA_DIR").expect("GRAVIFY_DATA_DIR"));
    let cache_dir = PathBuf::from(std::env::var("GRAVIFY_CACHE_DIR").expect("GRAVIFY_CACHE_DIR"));
    assert!(data_dir.starts_with(&root), "data_dir must stay inside GRAVIFY_LAB_ROOT");
    assert!(cache_dir.starts_with(&root), "cache_dir must stay inside GRAVIFY_LAB_ROOT");
    assert!(std::env::var_os("GRAVIFY_SILENT_AUDIO").is_some(), "refusing to run with audible output");
    rustify_audio::set_silent_output(true);

    let manager = SessionManager::open(SessionConfig::new(&data_dir, LAB_MUTEX_NAME))
        .await
        .unwrap_or_else(|_| panic!("cannot open lab session"));
    let token = manager.access_token().await.unwrap_or_else(|_| panic!("lab authentication failed"));
    manager.flush_pending().await.unwrap_or_else(|_| panic!("cannot persist lab session"));
    let stored = manager.load_session().await.ok().flatten().expect("lab session unavailable");
    assert!(stored.access_token.expose() == token.expose(), "lab session changed");
    let session = AuthSession::from_access_token(token.expose().to_owned(), stored.username);

    let device_id = gravify_engine::connect::publish::device_id(&root.join("probe-data"));
    let live = LiveConfig { device_id: device_id.clone(), ..Default::default() };
    let transport = Arc::new(
        LiveTransport::new(live, Some(manager.clone())).unwrap_or_else(|_| panic!("cannot build live transport")),
    );
    let client = SpotifyClient::new(transport);
    let page = client.liked_songs(PageCursor::first(50)).await.unwrap_or_else(|_| panic!("cannot load liked songs"));
    let tracks: Vec<Track> = page
        .items
        .into_iter()
        .filter(|t| t.playable)
        .take(3)
        .map(|s| Track {
            uri: s.uri.as_str().to_owned(),
            duration_ms: s.duration_ms,
            playable: s.playable,
            ..Track::default()
        })
        .collect();
    println!("tracks ready: {}", tracks.len());

    let cache = AudioCache::new(cache_dir, 256 << 20);
    let player = Player::spawn_with(session, cache, device_id);
    let asked = Instant::now();
    player.play_context(LIKED_SONGS_URI.to_owned(), tracks, 0);

    let mut started = None;
    while asked.elapsed() < Duration::from_secs(40) {
        let s = player.snapshot();
        if !s.audio_backend.is_empty() {
            assert_eq!(s.audio_backend, "silent lab output");
        }
        if s.error.is_some() {
            println!("playback failed");
            std::process::exit(1);
        }
        if started.is_none() && s.is_playing() && s.position_ms > 0 {
            started = Some(asked.elapsed());
            println!(
                "started after {:?}, format {:?}, {} Hz, backend {}",
                asked.elapsed(),
                s.stream_format,
                s.sample_rate,
                s.audio_backend
            );
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(started.is_some(), "nothing played within 40 s");

    let (from, at) = (player.snapshot().position_ms, Instant::now());
    std::thread::sleep(Duration::from_secs(5));
    let after_5s = player.snapshot();
    println!(
        "position moved {} ms in {} ms (underruns={})",
        after_5s.position_ms - from,
        at.elapsed().as_millis(),
        after_5s.underruns
    );
    let target = player.snapshot().duration_ms / 2;
    player.seek_ms(target);
    std::thread::sleep(Duration::from_secs(2));
    println!("2 s after a seek to the middle: {} ms past it", player.snapshot().position_ms as i64 - target as i64);
    let asked = Instant::now();
    let before = player.snapshot().playback_generation;
    player.next();
    while asked.elapsed() < Duration::from_secs(20) {
        let s = player.snapshot();
        if s.playback_generation != before && s.is_playing() && s.position_ms > 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    println!("next song after {:?}, failed {}", asked.elapsed(), player.snapshot().error.is_some());
    player.stop();
    std::thread::sleep(Duration::from_millis(300));
}
