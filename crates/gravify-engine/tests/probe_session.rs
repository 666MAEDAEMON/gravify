// The live probe is never launched by tests. Guard both entry points here.
#[test]
fn probe_leaves_session_rotation_to_gravify() {
    let wrapper = include_str!("../../../tools/probe-playback.ps1");
    let probe = include_str!("../examples/playback_probe.rs");
    assert!(!wrapper.to_ascii_lowercase().contains("rustify"));
    assert!(!wrapper.contains("WaitOne("));
    assert!(!probe.contains("AuthSession::from_default"));
    assert!(!probe.contains("load_liked_songs_for"));
    assert!(!probe.contains("SpClient"));
    assert!(!probe.contains("ApiClient"));
    assert!(probe.contains("LAB_MUTEX_NAME"));
    assert!(probe.contains("flush_pending().await"));
}
