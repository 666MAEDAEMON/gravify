//! Read-only check for account listening-activity settings and private-session timeout.
//! Plays NO audio and prints ONLY booleans and counts (never names, URIs, or tokens).
//!
//! Usage:
//!   GRAVIFY_LAB_SESSION=<path> cargo run -p gravify-engine --example plays_check

use gravify_api::{LiveConfig, LiveTransport, SessionConfig, SessionManager, SpotifyClient, LAB_MUTEX_NAME};
use std::path::PathBuf;
use std::sync::Arc;

#[tokio::main]
async fn main() {
    let login = PathBuf::from(std::env::var("GRAVIFY_LAB_SESSION").expect("GRAVIFY_LAB_SESSION"));
    let session = SessionManager::open(SessionConfig::new(login, LAB_MUTEX_NAME)).await.expect("session");
    let transport = LiveTransport::new(LiveConfig::default(), Some(session)).expect("transport");
    let client = SpotifyClient::new(Arc::new(transport));

    match client.account_settings().await {
        Ok(s) => {
            println!(
                "account_settings: share_activity={} all_followers={:?} top_artists={} private_session_seconds={:?}",
                s.share_activity, s.all_followers, s.top_artists, s.private_session_seconds
            );
        }
        Err(e) => {
            eprintln!("account_settings failed: {e}");
        }
    }
    match client.recents().await {
        Ok(list) => {
            println!("recents_entries={}", list.len());
        }
        Err(e) => {
            eprintln!("recents failed: {e}");
        }
    }
}
