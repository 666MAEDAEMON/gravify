//! Mock-server tests for session rotation, cross-process locking, crash recovery,
//! DPAPI encryption, device login, 401/429/403 handling, coalescing, concurrency,
//! compression, client-token, language headers, and secret redaction.

use flate2::write::{DeflateEncoder, GzEncoder};
use flate2::Compression;
use gravify_api::session::{
    poll_device_authorization, start_device_login, DeviceAuthorization, DevicePollOutcome, InMemoryKeyStore,
    PersistStage, SessionConfig, SessionManager, StoredSession, UnavailableKeyStore,
};
use gravify_api::transport::{AuthMode, HttpMethod, LiveConfig, LiveTransport, Transport, TransportRequest};
use gravify_api::{ApiError, SecretString};
use std::collections::HashMap;
use std::io::Write;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

// ---------------------------------------------------------------------------
// Minimal local HTTP/1.1 mock server (zero external crates)

#[derive(Clone, Debug)]
struct MockReq {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

#[derive(Clone, Debug)]
struct MockResp {
    status: u16,
    reason: &'static str,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl MockResp {
    fn json(status: u16, body: impl Into<String>) -> Self {
        Self {
            status,
            reason: status_reason(status),
            headers: vec![("Content-Type".into(), "application/json".into())],
            body: body.into().into_bytes(),
        }
    }

    fn bytes(status: u16, content_type: &str, body: Vec<u8>) -> Self {
        Self {
            status,
            reason: status_reason(status),
            headers: vec![("Content-Type".into(), content_type.into())],
            body,
        }
    }

    fn with_header(mut self, k: impl Into<String>, v: impl Into<String>) -> Self {
        self.headers.push((k.into(), v.into()));
        self
    }
}

fn status_reason(code: u16) -> &'static str {
    match code {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        _ => "Status",
    }
}

struct MockServer {
    addr: SocketAddr,
    _task: tokio::task::JoinHandle<()>,
}

impl MockServer {
    async fn start<F, Fut>(handler: F) -> Self
    where
        F: Fn(MockReq) -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = MockResp> + Send + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind mock");
        let addr = listener.local_addr().expect("local addr");
        let handler = Arc::new(handler);
        let task = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let handler = handler.clone();
                tokio::spawn(async move {
                    let Some(req) = read_http_request(&mut stream).await else {
                        return;
                    };
                    let resp = handler(req).await;
                    let mut raw = format!(
                        "HTTP/1.1 {} {}\r\nContent-Length: {}\r\nConnection: close\r\n",
                        resp.status,
                        resp.reason,
                        resp.body.len()
                    );
                    for (k, v) in &resp.headers {
                        raw.push_str(&format!("{k}: {v}\r\n"));
                    }
                    raw.push_str("\r\n");
                    let _ = stream.write_all(raw.as_bytes()).await;
                    let _ = stream.write_all(&resp.body).await;
                    let _ = stream.shutdown().await;
                });
            }
        });
        Self { addr, _task: task }
    }

    fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }
}

async fn read_http_request(stream: &mut tokio::net::TcpStream) -> Option<MockReq> {
    let mut buf = Vec::with_capacity(4096);
    let mut chunk = [0u8; 2048];
    let header_end = loop {
        let n = stream.read(&mut chunk).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos;
        }
        if buf.len() > 128 * 1024 {
            return None;
        }
    };

    let head = String::from_utf8_lossy(&buf[..header_end]);
    let mut lines = head.lines();
    let request_line = lines.next()?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next()?.to_string();
    let path = parts.next()?.to_string();

    let mut headers = HashMap::new();
    let mut content_length = 0usize;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().to_string();
            if key == "content-length" {
                content_length = val.parse().unwrap_or(0);
            }
            // A header that is sent twice has to be seen.
            headers.entry(key).and_modify(|old: &mut String| *old = format!("{old}, {val}")).or_insert(val);
        }
    }

    let body_start = header_end + 4;
    let mut body = buf[body_start..].to_vec();
    while body.len() < content_length {
        let n = stream.read(&mut chunk).await.ok()?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    body.truncate(content_length);

    Some(MockReq { method, path, headers, body })
}

fn unique_mutex_name(tag: &str) -> String {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    format!("Local\\GravifyTest_{tag}_{}_{nanos}", std::process::id())
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

fn form_value<'a>(body: &'a str, key: &str) -> Option<&'a str> {
    body.split('&').filter_map(|pair| pair.split_once('=')).find(|(k, _)| *k == key).map(|(_, v)| v)
}

/// Builds a protobuf `ClientTokenResponse { granted_token { token, expires_after_seconds, refresh_after_seconds } }`.
fn encode_mock_client_token_response(token: &str, refresh_after_secs: u64) -> Vec<u8> {
    fn write_varint(buf: &mut Vec<u8>, mut v: u64) {
        loop {
            let b = (v & 0x7f) as u8;
            v >>= 7;
            if v == 0 {
                buf.push(b);
                break;
            }
            buf.push(b | 0x80);
        }
    }
    fn write_bytes(buf: &mut Vec<u8>, num: u32, data: &[u8]) {
        write_varint(buf, ((num as u64) << 3) | 2);
        write_varint(buf, data.len() as u64);
        buf.extend_from_slice(data);
    }
    fn write_varint_field(buf: &mut Vec<u8>, num: u32, val: u64) {
        write_varint(buf, (num as u64) << 3);
        write_varint(buf, val);
    }

    let mut granted = Vec::new();
    write_bytes(&mut granted, 1, token.as_bytes());
    write_varint_field(&mut granted, 2, refresh_after_secs * 2);
    write_varint_field(&mut granted, 3, refresh_after_secs);

    let mut outer = Vec::new();
    write_varint_field(&mut outer, 1, 1);
    write_bytes(&mut outer, 2, &granted);
    outer
}

fn test_session_config(dir: impl Into<PathBuf>, mutex: impl Into<String>) -> SessionConfig {
    #[cfg_attr(windows, allow(unused_mut))]
    let mut cfg = SessionConfig::new(dir, mutex);
    #[cfg(not(windows))]
    {
        cfg.key_store = Some(Arc::new(InMemoryKeyStore::new([0x42; 32])));
    }
    #[cfg(windows)]
    let _ = InMemoryKeyStore::new([0x42; 32]);
    cfg
}

// ---------------------------------------------------------------------------
// Session, DPAPI, rotation, redaction, crash recovery, and multi-process tests

#[tokio::test]
async fn no_secure_storage_refuses_to_write_unencrypted_session() {
    let dir = TempDir::new().unwrap();
    let mut cfg = SessionConfig::new(dir.path(), unique_mutex_name("nosec"));
    cfg.key_store = Some(Arc::new(UnavailableKeyStore("Secret Service unavailable".into())));
    let mgr = SessionManager::new(cfg.clone());
    let session = StoredSession {
        access_token: SecretString::new("secret_access_1"),
        refresh_token: SecretString::new("secret_refresh_1"),
        expires_at_ms: now_ms() + 3_600_000,
        scope: None,
        username: Some("someone".into()),
    };
    let err = mgr.save_session(session).await.unwrap_err();
    assert!(matches!(err, ApiError::NoSecureStorage(_)), "unexpected error: {err:?}");
    assert!(!cfg.session_path().exists(), "must never write unencrypted session.json");
    assert!(!cfg.staged_path().exists(), "must never write unencrypted session.json.new");
}

#[tokio::test]
async fn session_dpapi_format_and_secret_redaction() {
    let dir = TempDir::new().unwrap();
    let cfg = test_session_config(dir.path(), unique_mutex_name("dpapi"));
    let mgr = SessionManager::new(cfg.clone());

    let session = StoredSession {
        access_token: SecretString::new("access_secret_value_12345"),
        refresh_token: SecretString::new("refresh_secret_value_67890"),
        expires_at_ms: now_ms() + 3_600_000,
        scope: Some("streaming user-library-read".into()),
        username: Some("demo_listener".into()),
    };

    // Debug output must never leak tokens or username.
    let dbg = format!("{session:?}");
    assert!(!dbg.contains("access_secret_value_12345"), "{dbg}");
    assert!(!dbg.contains("refresh_secret_value_67890"), "{dbg}");
    assert!(!dbg.contains("demo_listener"), "{dbg}");

    let dev = DeviceAuthorization {
        device_code: SecretString::new("device_secret_code_xyz"),
        user_code: "ABCD-EFGH".into(),
        verification_uri: "https://spotify.com/pair".into(),
        verification_uri_complete: "https://spotify.com/pair?code=ABCD-EFGH".into(),
        expires_in: 300,
        interval: 5,
    };
    let dev_dbg = format!("{dev:?}");
    assert!(!dev_dbg.contains("device_secret_code_xyz"), "{dev_dbg}");
    assert!(dev_dbg.contains("ABCD-EFGH"));

    mgr.save_session(session.clone()).await.unwrap();

    // The on-disk file must never contain plaintext tokens or username.
    let raw = std::fs::read_to_string(cfg.session_path()).unwrap();
    assert!(!raw.contains("access_secret_value_12345"));
    assert!(!raw.contains("refresh_secret_value_67890"));
    assert!(!raw.contains("demo_listener"));
    #[cfg(windows)]
    {
        let envelope: serde_json::Value = serde_json::from_str(&raw).unwrap();
        let obj = envelope.as_object().unwrap();
        assert_eq!(obj.len(), 1);
        assert!(obj.get("dpapi_v1").and_then(|v| v.as_str()).is_some());
    }

    let reopened = SessionManager::open(cfg.clone()).await.unwrap();
    let loaded = reopened.load_session().await.unwrap().unwrap();
    assert_eq!(loaded.access_token.expose(), "access_secret_value_12345");
    assert_eq!(loaded.refresh_token.expose(), "refresh_secret_value_67890");
    assert_eq!(loaded.scope.as_deref(), Some("streaming user-library-read"));
    assert_eq!(loaded.username.as_deref(), Some("demo_listener"));

    assert!(!cfg.staged_path().exists());
    assert!(!cfg.backup_path().exists());
}

#[tokio::test]
async fn session_rotation_persists_new_tokens_and_rejects_old() {
    let expected_rt = Arc::new(Mutex::new("rt_gen_0".to_string()));
    let generation = Arc::new(AtomicUsize::new(0));

    let srv_rt = expected_rt.clone();
    let srv_gen = generation.clone();
    let server = MockServer::start(move |req| {
        let srv_rt = srv_rt.clone();
        let srv_gen = srv_gen.clone();
        async move {
            assert_eq!(req.path, "/api/token");
            let body = String::from_utf8_lossy(&req.body);
            let sent_rt = form_value(&body, "refresh_token").unwrap_or("");
            let mut expected = srv_rt.lock().unwrap();
            if sent_rt != *expected {
                return MockResp::json(400, r#"{"error":"invalid_grant"}"#);
            }
            let next = srv_gen.fetch_add(1, Ordering::SeqCst) + 1;
            let next_rt = format!("rt_gen_{next}");
            let next_at = format!("at_gen_{next}");
            *expected = next_rt.clone();
            MockResp::json(
                200,
                format!(
                    r#"{{"access_token":"{next_at}","refresh_token":"{next_rt}","expires_in":3600,"token_type":"Bearer"}}"#
                ),
            )
        }
    })
    .await;

    let dir = TempDir::new().unwrap();
    let mut cfg = test_session_config(dir.path(), unique_mutex_name("rotate"));
    cfg.accounts_base = server.base_url();

    let mgr = SessionManager::new(cfg.clone());
    mgr.save_session(StoredSession {
        access_token: SecretString::new("at_gen_0"),
        refresh_token: SecretString::new("rt_gen_0"),
        expires_at_ms: 1, // expired
        scope: Some("streaming".into()),
        username: Some("demo".into()),
    })
    .await
    .unwrap();

    // First refresh rotates rt_gen_0 -> rt_gen_1.
    let tok1 = mgr.access_token().await.unwrap();
    assert_eq!(tok1.expose(), "at_gen_1");

    // Force a second refresh via 401 notification -> rotates rt_gen_1 -> rt_gen_2.
    let tok2 = mgr.refresh_after_unauthorized(&tok1).await.unwrap();
    assert_eq!(tok2.expose(), "at_gen_2");

    assert_eq!(generation.load(Ordering::SeqCst), 2);
    let on_disk = SessionManager::open(cfg).await.unwrap().load_session().await.unwrap().unwrap();
    assert_eq!(on_disk.access_token.expose(), "at_gen_2");
    assert_eq!(on_disk.refresh_token.expose(), "rt_gen_2");
    assert_eq!(on_disk.username.as_deref(), Some("demo"));
}

/// Helper worker entrypoint executed as a real child OS process by
/// [`two_os_processes_refresh_concurrently_only_once`].
#[tokio::test]
async fn two_process_refresh_worker() {
    let Ok(mode) = std::env::var("GRAVIFY_TEST_WORKER") else {
        return;
    };
    if mode != "two_proc_refresh" {
        return;
    }
    let data_dir = PathBuf::from(std::env::var("GRAVIFY_TEST_DATA_DIR").unwrap());
    let mutex_name = std::env::var("GRAVIFY_TEST_MUTEX_NAME").unwrap();
    let accounts_base = std::env::var("GRAVIFY_TEST_ACCOUNTS_URL").unwrap();
    let ready_file = PathBuf::from(std::env::var("GRAVIFY_TEST_READY_FILE").unwrap());
    let go_file = PathBuf::from(std::env::var("GRAVIFY_TEST_GO_FILE").unwrap());
    let result_file = PathBuf::from(std::env::var("GRAVIFY_TEST_RESULT_FILE").unwrap());

    let mut cfg = test_session_config(data_dir, mutex_name);
    cfg.accounts_base = accounts_base;
    let mgr = SessionManager::open(cfg).await.unwrap();

    // Signal readiness to parent, then wait for simultaneous start barrier.
    std::fs::write(&ready_file, "ready").unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    while !go_file.exists() {
        assert!(Instant::now() < deadline, "timed out waiting for go barrier");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }

    let tok = mgr.access_token().await.unwrap();
    std::fs::write(&result_file, tok.expose()).unwrap();
}

#[tokio::test]
async fn two_os_processes_refresh_concurrently_only_once() {
    let hits = Arc::new(AtomicUsize::new(0));
    let srv_hits = hits.clone();
    let server = MockServer::start(move |req| {
        let srv_hits = srv_hits.clone();
        async move {
            let count = srv_hits.fetch_add(1, Ordering::SeqCst) + 1;
            let body = String::from_utf8_lossy(&req.body);
            let sent_rt = form_value(&body, "refresh_token").unwrap_or("");
            // Hold the request briefly so the second OS process is guaranteed to contend on the mutex.
            tokio::time::sleep(Duration::from_millis(250)).await;
            if count == 1 && sent_rt == "rt_shared_initial" {
                MockResp::json(
                    200,
                    r#"{"access_token":"at_shared_rotated","refresh_token":"rt_shared_rotated","expires_in":3600}"#,
                )
            } else {
                MockResp::json(400, r#"{"error":"invalid_grant"}"#)
            }
        }
    })
    .await;

    let dir = TempDir::new().unwrap();
    let mutex_name = unique_mutex_name("twoproc");
    let mut cfg = test_session_config(dir.path(), mutex_name.clone());
    cfg.accounts_base = server.base_url();

    let setup_mgr = SessionManager::new(cfg.clone());
    setup_mgr
        .save_session(StoredSession {
            access_token: SecretString::new("at_shared_expired"),
            refresh_token: SecretString::new("rt_shared_initial"),
            expires_at_ms: 1, // expired
            scope: Some("streaming".into()),
            username: Some("shared_user".into()),
        })
        .await
        .unwrap();

    let exe = std::env::current_exe().unwrap();
    let go_file = dir.path().join("go.barrier");
    let ready1 = dir.path().join("ready1");
    let ready2 = dir.path().join("ready2");
    let res1 = dir.path().join("res1");
    let res2 = dir.path().join("res2");

    let spawn_worker = |ready: &PathBuf, res: &PathBuf| {
        Command::new(&exe)
            .args(["--exact", "two_process_refresh_worker", "--nocapture"])
            .env("GRAVIFY_TEST_WORKER", "two_proc_refresh")
            .env("GRAVIFY_TEST_DATA_DIR", dir.path())
            .env("GRAVIFY_TEST_MUTEX_NAME", &mutex_name)
            .env("GRAVIFY_TEST_ACCOUNTS_URL", server.base_url())
            .env("GRAVIFY_TEST_READY_FILE", ready)
            .env("GRAVIFY_TEST_GO_FILE", &go_file)
            .env("GRAVIFY_TEST_RESULT_FILE", res)
            .spawn()
            .expect("spawn child process")
    };

    let mut child1 = spawn_worker(&ready1, &res1);
    let mut child2 = spawn_worker(&ready2, &res2);

    let deadline = Instant::now() + Duration::from_secs(15);
    while !(ready1.exists() && ready2.exists()) {
        assert!(Instant::now() < deadline, "children did not reach barrier");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    // Release both OS processes at the exact same moment.
    std::fs::write(&go_file, "go").unwrap();

    let status1 = tokio::task::spawn_blocking(move || child1.wait().unwrap()).await.unwrap();
    let status2 = tokio::task::spawn_blocking(move || child2.wait().unwrap()).await.unwrap();

    assert!(status1.success(), "child 1 failed: {status1}");
    assert!(status2.success(), "child 2 failed: {status2}");

    assert_eq!(std::fs::read_to_string(&res1).unwrap(), "at_shared_rotated");
    assert_eq!(std::fs::read_to_string(&res2).unwrap(), "at_shared_rotated");
    assert_eq!(hits.load(Ordering::SeqCst), 1, "two OS processes must perform only ONE token refresh");

    let final_disk = SessionManager::open(cfg).await.unwrap().load_session().await.unwrap().unwrap();
    assert_eq!(final_disk.refresh_token.expose(), "rt_shared_rotated");
}

/// Child worker that crashes (`exit(99)`) after staging the verified `.new` file and BEFORE
/// atomic replace, while still holding the Win32 named mutex.
#[tokio::test]
async fn crash_between_refresh_and_replace_worker() {
    let Ok(mode) = std::env::var("GRAVIFY_TEST_WORKER") else {
        return;
    };
    if mode != "crash_before_replace" {
        return;
    }
    let data_dir = PathBuf::from(std::env::var("GRAVIFY_TEST_DATA_DIR").unwrap());
    let mutex_name = std::env::var("GRAVIFY_TEST_MUTEX_NAME").unwrap();
    let accounts_base = std::env::var("GRAVIFY_TEST_ACCOUNTS_URL").unwrap();

    let mut cfg = test_session_config(data_dir, mutex_name);
    cfg.accounts_base = accounts_base;
    cfg.persist_hook = Some(Arc::new(|stage| {
        if stage == PersistStage::AfterStageVerifiedBeforeReplace {
            std::process::exit(99);
        }
        Ok(())
    }));

    let mgr = SessionManager::open(cfg).await.unwrap();
    let _ = mgr.access_token().await;
}

#[tokio::test]
async fn crash_between_refresh_and_replace_recovers_rotated_token() {
    let hits = Arc::new(AtomicUsize::new(0));
    let srv_hits = hits.clone();
    let server = MockServer::start(move |_| {
        let srv_hits = srv_hits.clone();
        async move {
            let n = srv_hits.fetch_add(1, Ordering::SeqCst) + 1;
            if n == 1 {
                MockResp::json(
                    200,
                    r#"{"access_token":"at_after_crash","refresh_token":"rt_after_crash","expires_in":3600}"#,
                )
            } else {
                MockResp::json(400, r#"{"error":"invalid_grant"}"#)
            }
        }
    })
    .await;

    let dir = TempDir::new().unwrap();
    let mutex_name = unique_mutex_name("crash");
    let mut cfg = test_session_config(dir.path(), mutex_name.clone());
    cfg.accounts_base = server.base_url();

    let setup_mgr = SessionManager::new(cfg.clone());
    setup_mgr
        .save_session(StoredSession {
            access_token: SecretString::new("at_before_crash"),
            refresh_token: SecretString::new("rt_before_crash"),
            expires_at_ms: 1,
            scope: Some("streaming".into()),
            username: Some("crash_user".into()),
        })
        .await
        .unwrap();

    let exe = std::env::current_exe().unwrap();
    let mut child = Command::new(&exe)
        .args(["--exact", "crash_between_refresh_and_replace_worker", "--nocapture"])
        .env("GRAVIFY_TEST_WORKER", "crash_before_replace")
        .env("GRAVIFY_TEST_DATA_DIR", dir.path())
        .env("GRAVIFY_TEST_MUTEX_NAME", &mutex_name)
        .env("GRAVIFY_TEST_ACCOUNTS_URL", server.base_url())
        .spawn()
        .expect("spawn crash worker");

    let status = tokio::task::spawn_blocking(move || child.wait().unwrap()).await.unwrap();
    assert_eq!(status.code(), Some(99), "worker should exit with 99");
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    assert!(cfg.session_path().exists(), "original session must still exist");
    assert!(cfg.staged_path().exists(), "staged .new file must exist after crash");

    // A fresh process acquires the abandoned mutex, promotes .new, and gets the rotated token
    // without calling /api/token again.
    let recovered = SessionManager::open(cfg.clone()).await.unwrap();
    let tok = recovered.access_token().await.unwrap();
    assert_eq!(tok.expose(), "at_after_crash");
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    assert!(!cfg.staged_path().exists(), ".new must be promoted into session.json");

    let persisted = recovered.load_session().await.unwrap().unwrap();
    assert_eq!(persisted.refresh_token.expose(), "rt_after_crash");
}

#[tokio::test]
async fn failed_write_keeps_previous_file_and_does_not_lose_new_token() {
    let hits = Arc::new(AtomicUsize::new(0));
    let srv_hits = hits.clone();
    let server = MockServer::start(move |_| {
        let srv_hits = srv_hits.clone();
        async move {
            let n = srv_hits.fetch_add(1, Ordering::SeqCst) + 1;
            if n == 1 {
                MockResp::json(
                    200,
                    r#"{"access_token":"at_survives_io_fail","refresh_token":"rt_survives_io_fail","expires_in":3600}"#,
                )
            } else {
                MockResp::json(400, r#"{"error":"invalid_grant"}"#)
            }
        }
    })
    .await;

    let fail_writes = Arc::new(AtomicBool::new(false));
    let dir = TempDir::new().unwrap();
    let mut cfg = test_session_config(dir.path(), unique_mutex_name("failwrite"));
    cfg.accounts_base = server.base_url();
    let hook_flag = fail_writes.clone();
    cfg.persist_hook = Some(Arc::new(move |stage| {
        if stage == PersistStage::BeforeStageWrite && hook_flag.load(Ordering::SeqCst) {
            return Err(ApiError::SessionStorage("injected disk full".into()));
        }
        Ok(())
    }));

    let mgr = SessionManager::new(cfg.clone());
    mgr.save_session(StoredSession {
        access_token: SecretString::new("at_prev_intact"),
        refresh_token: SecretString::new("rt_prev_intact"),
        expires_at_ms: 1,
        scope: None,
        username: None,
    })
    .await
    .unwrap();

    // Turn on write failure and trigger refresh.
    fail_writes.store(true, Ordering::SeqCst);
    let tok = mgr.access_token().await.unwrap();
    assert_eq!(tok.expose(), "at_survives_io_fail");
    assert!(mgr.has_pending_persist().await);

    // Previous file on disk must still be intact.
    let mut clean_cfg = cfg.clone();
    clean_cfg.persist_hook = None;
    let prev_disk = SessionManager::open(clean_cfg.clone()).await.unwrap().load_session().await.unwrap().unwrap();
    assert_eq!(prev_disk.refresh_token.expose(), "rt_prev_intact");

    // Once disk recovers, next call flushes the in-memory rotated token WITHOUT re-calling /api/token!
    fail_writes.store(false, Ordering::SeqCst);
    let tok = mgr.access_token().await.unwrap();
    assert_eq!(tok.expose(), "at_survives_io_fail");
    assert!(!mgr.has_pending_persist().await);
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    let after_disk = SessionManager::open(clean_cfg).await.unwrap().load_session().await.unwrap().unwrap();
    assert_eq!(after_disk.refresh_token.expose(), "rt_survives_io_fail");
}

#[tokio::test]
async fn corrupt_staged_file_and_backup_recovery() {
    let dir = TempDir::new().unwrap();
    let cfg = test_session_config(dir.path(), unique_mutex_name("corrupt"));
    let mgr = SessionManager::new(cfg.clone());
    mgr.save_session(StoredSession {
        access_token: SecretString::new("at_good"),
        refresh_token: SecretString::new("rt_good"),
        expires_at_ms: now_ms() + 3_600_000,
        scope: None,
        username: None,
    })
    .await
    .unwrap();

    // 1. Corrupt partial .new file must be ignored and cleaned up; live session remains valid.
    std::fs::write(cfg.staged_path(), b"{truncated-garbage").unwrap();
    let reopened = SessionManager::open(cfg.clone()).await.unwrap();
    let loaded = reopened.load_session().await.unwrap().unwrap();
    assert_eq!(loaded.refresh_token.expose(), "rt_good");
    assert!(!cfg.staged_path().exists());

    // 2. If live session is missing/corrupt but .prev backup exists, backup restores it.
    std::fs::copy(cfg.session_path(), cfg.backup_path()).unwrap();
    std::fs::write(cfg.session_path(), b"corrupt-live").unwrap();
    let restored = SessionManager::open(cfg.clone()).await.unwrap();
    let loaded2 = restored.load_session().await.unwrap().unwrap();
    assert_eq!(loaded2.refresh_token.expose(), "rt_good");
}

#[tokio::test]
async fn device_login_flow_handles_pending_slow_down_approval_and_failures() {
    let poll_step = Arc::new(AtomicUsize::new(0));
    let srv_step = poll_step.clone();
    let server = MockServer::start(move |req| {
        let srv_step = srv_step.clone();
        async move {
            if req.path == "/oauth2/device/authorize" {
                return MockResp::json(
                    200,
                    r#"{"device_code":"dev_secret_1","user_code":"WXYZ-1234","verification_uri":"https://spotify.com/pair","verification_uri_complete":"https://spotify.com/pair?code=WXYZ-1234","expires_in":300,"interval":1}"#,
                );
            }
            if req.path == "/api/token" {
                let n = srv_step.fetch_add(1, Ordering::SeqCst);
                return match n {
                    0 => MockResp::json(400, r#"{"error":"authorization_pending"}"#),
                    1 => MockResp::json(400, r#"{"error":"slow_down"}"#),
                    2 => MockResp::json(
                        200,
                        r#"{"access_token":"at_dev","refresh_token":"rt_dev","expires_in":3600,"scope":"streaming"}"#,
                    ),
                    3 => MockResp::json(400, r#"{"error":"expired_token"}"#),
                    _ => MockResp::json(400, r#"{"error":"access_denied"}"#),
                };
            }
            MockResp::json(404, "{}")
        }
    })
    .await;

    let dir = TempDir::new().unwrap();
    let mut cfg = test_session_config(dir.path(), unique_mutex_name("device"));
    cfg.accounts_base = server.base_url();

    let auth = start_device_login(&cfg, "streaming").await.unwrap();
    assert_eq!(auth.user_code, "WXYZ-1234");
    assert!(!format!("{auth:?}").contains("dev_secret_1"));

    assert!(matches!(poll_device_authorization(&cfg, &auth.device_code).await.unwrap(), DevicePollOutcome::Pending));
    assert!(matches!(poll_device_authorization(&cfg, &auth.device_code).await.unwrap(), DevicePollOutcome::SlowDown));
    match poll_device_authorization(&cfg, &auth.device_code).await.unwrap() {
        DevicePollOutcome::Approved(sess) => {
            assert_eq!(sess.access_token.expose(), "at_dev");
            assert_eq!(sess.refresh_token.expose(), "rt_dev");
        }
        other => panic!("expected Approved, got {other:?}"),
    }
    assert!(matches!(poll_device_authorization(&cfg, &auth.device_code).await.unwrap(), DevicePollOutcome::Expired));
    assert!(matches!(poll_device_authorization(&cfg, &auth.device_code).await.unwrap(), DevicePollOutcome::Denied));
}

// ---------------------------------------------------------------------------
// LiveTransport tests: 401, 429 + Retry-After, 403, coalescing, concurrency,
// compression, client-token, and Accept-Language

#[tokio::test]
async fn live_401_triggers_single_refresh_and_retries_once() {
    let api_hits = Arc::new(AtomicUsize::new(0));
    let token_hits = Arc::new(AtomicUsize::new(0));
    let always_401 = Arc::new(AtomicBool::new(false));

    let s_api = api_hits.clone();
    let s_tok = token_hits.clone();
    let s_401 = always_401.clone();

    let server = MockServer::start(move |req| {
        let s_api = s_api.clone();
        let s_tok = s_tok.clone();
        let s_401 = s_401.clone();
        async move {
            if req.path == "/api/token" {
                let n = s_tok.fetch_add(1, Ordering::SeqCst) + 1;
                return MockResp::json(
                    200,
                    format!(r#"{{"access_token":"at_fresh_{n}","refresh_token":"rt_fresh_{n}","expires_in":3600}}"#),
                );
            }
            s_api.fetch_add(1, Ordering::SeqCst);
            if s_401.load(Ordering::SeqCst) {
                return MockResp::json(401, r#"{"error":"unauthorized"}"#);
            }
            let auth = req.headers.get("authorization").cloned().unwrap_or_default();
            if auth == "Bearer at_fresh_1" {
                MockResp::json(200, r#"{"ok":true}"#)
            } else {
                MockResp::json(401, r#"{"error":"expired"}"#)
            }
        }
    })
    .await;

    let dir = TempDir::new().unwrap();
    let mut scfg = test_session_config(dir.path(), unique_mutex_name("live401"));
    scfg.accounts_base = server.base_url();
    let mgr = SessionManager::new(scfg);
    mgr.save_session(StoredSession {
        access_token: SecretString::new("at_stale"),
        refresh_token: SecretString::new("rt_0"),
        expires_at_ms: now_ms() + 3_600_000,
        scope: None,
        username: None,
    })
    .await
    .unwrap();

    let live = LiveTransport::new(LiveConfig { client_token_url: None, ..Default::default() }, Some(mgr)).unwrap();

    let resp = live.send(TransportRequest::get(format!("{}/v1/data", server.base_url()))).await.unwrap();
    assert_eq!(resp.status, 200);
    assert_eq!(token_hits.load(Ordering::SeqCst), 1);
    assert_eq!(api_hits.load(Ordering::SeqCst), 2);

    // Persistent 401 must refresh at most once and return Unauthorized (never loop).
    api_hits.store(0, Ordering::SeqCst);
    token_hits.store(0, Ordering::SeqCst);
    always_401.store(true, Ordering::SeqCst);
    let err = live.send(TransportRequest::get(format!("{}/v1/data", server.base_url()))).await.unwrap_err();
    assert!(matches!(err, ApiError::Unauthorized));
    assert_eq!(token_hits.load(Ordering::SeqCst), 1);
    assert_eq!(api_hits.load(Ordering::SeqCst), 2);
}

/// Several batches of names are on their way at the same time. When one is told to wait, the next must not begin.
#[tokio::test]
async fn after_a_429_nobody_asks_the_same_address_before_the_time_is_over() {
    let hits = Arc::new(Mutex::new(Vec::<(String, Instant)>::new()));
    let seen = hits.clone();
    let server = MockServer::start(move |req| {
        let seen = seen.clone();
        async move {
            let mut seen = seen.lock().unwrap();
            let first = req.path == "/names" && !seen.iter().any(|(path, _)| path == "/names");
            seen.push((req.path, Instant::now()));
            match first {
                true => MockResp::json(429, "{}").with_header("Retry-After", "1"),
                false => MockResp::json(200, "{}"),
            }
        }
    })
    .await;
    let live = LiveTransport::new(LiveConfig { client_token_url: None, ..Default::default() }, None).unwrap();
    let ask = |path: &str, batch: u8| {
        let request = TransportRequest::post_proto(format!("{}{path}", server.base_url()), vec![batch]);
        let live = live.clone();
        tokio::spawn(async move { live.send(request.with_auth(AuthMode::None)).await.unwrap() })
    };
    let start = Instant::now();
    let first = ask("/names", 1);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let (second, third, other) = (ask("/names", 2), ask("/names?again", 3), ask("/other", 4));
    other.await.unwrap();
    assert!(start.elapsed() < Duration::from_millis(900), "another address has nothing to do with it");
    for one in [first, second, third] {
        one.await.unwrap();
    }
    let hits = hits.lock().unwrap();
    let names: Vec<_> = hits.iter().filter(|(path, _)| path.starts_with("/names")).collect();
    assert_eq!(names.len(), 4);
    assert!(names[1..].iter().all(|(_, at)| *at - names[0].1 >= Duration::from_millis(950)), "{names:?}");
}

#[tokio::test]
async fn live_429_honors_retry_after_and_never_tight_loops() {
    let attempts = Arc::new(AtomicUsize::new(0));
    let mode = Arc::new(Mutex::new("recover_after_1"));

    let s_att = attempts.clone();
    let s_mode = mode.clone();
    let server = MockServer::start(move |_| {
        let s_att = s_att.clone();
        let s_mode = s_mode.clone();
        async move {
            let n = s_att.fetch_add(1, Ordering::SeqCst);
            let m = *s_mode.lock().unwrap();
            match m {
                "recover_after_1" => {
                    if n == 0 {
                        MockResp::json(429, r#"{"error":"rate limited"}"#).with_header("Retry-After", "1")
                    } else {
                        MockResp::json(200, r#"{"recovered":true}"#)
                    }
                }
                "persistent" => MockResp::json(429, r#"{"error":"rate limited"}"#).with_header("Retry-After", "1"),
                "imf_future" => MockResp::json(429, r#"{"error":"rate limited"}"#)
                    .with_header("Retry-After", "Wed, 21 Oct 2037 07:28:00 GMT"),
                _ => MockResp::json(429, r#"{"error":"rate limited"}"#).with_header("Retry-After", "600"),
            }
        }
    })
    .await;

    let live = LiveTransport::new(
        LiveConfig {
            client_token_url: None,
            max_rate_limit_retries: 1,
            max_retry_after: Duration::from_secs(5),
            min_rate_limit_wait: Duration::from_millis(50),
            ..Default::default()
        },
        None,
    )
    .unwrap();

    // 1. 429 with Retry-After: 1 -> waits ~1s and succeeds on retry.
    let start = Instant::now();
    let resp = live
        .send(TransportRequest::get(format!("{}/v1/items", server.base_url())).with_auth(AuthMode::None))
        .await
        .unwrap();
    let elapsed = start.elapsed();
    assert_eq!(resp.status, 200);
    assert_eq!(attempts.load(Ordering::SeqCst), 2);
    assert!(elapsed >= Duration::from_millis(850), "expected Retry-After delay >= 850ms, got {elapsed:?}");

    // 2. Persistent 429 -> stops after max_rate_limit_retries (no tight loop).
    attempts.store(0, Ordering::SeqCst);
    *mode.lock().unwrap() = "persistent";
    let err = live
        .send(TransportRequest::get(format!("{}/v1/items", server.base_url())).with_auth(AuthMode::None))
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        ApiError::RateLimited {
            retry_after: Some(d)
        } if d == Duration::from_secs(1)
    ));
    assert_eq!(attempts.load(Ordering::SeqCst), 2);

    // 3. Huge Retry-After (600s > max_retry_after) returns immediately without sleeping.
    attempts.store(0, Ordering::SeqCst);
    *mode.lock().unwrap() = "huge";
    let fast_start = Instant::now();
    let err = live
        .send(TransportRequest::get(format!("{}/v1/items", server.base_url())).with_auth(AuthMode::None))
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        ApiError::RateLimited {
            retry_after: Some(d)
        } if d == Duration::from_secs(600)
    ));
    assert_eq!(attempts.load(Ordering::SeqCst), 1);
    assert!(fast_start.elapsed() < Duration::from_millis(500));

    // 4. Far-future IMF-fixdate Retry-After is parsed and returns RateLimited immediately.
    attempts.store(0, Ordering::SeqCst);
    *mode.lock().unwrap() = "imf_future";
    let err = live
        .send(TransportRequest::get(format!("{}/v1/items", server.base_url())).with_auth(AuthMode::None))
        .await
        .unwrap_err();
    assert!(matches!(
        err,
        ApiError::RateLimited {
            retry_after: Some(d)
        } if d > Duration::from_secs(60)
    ));
    assert_eq!(attempts.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn live_403_never_retries_and_redacts_tokens_from_errors() {
    let hits = Arc::new(AtomicUsize::new(0));
    let s_hits = hits.clone();
    let server = MockServer::start(move |req| {
        let s_hits = s_hits.clone();
        async move {
            s_hits.fetch_add(1, Ordering::SeqCst);
            let auth = req.headers.get("authorization").cloned().unwrap_or_default();
            MockResp::json(
                403,
                format!(r#"{{"error":"forbidden","echo":"{auth}","refresh_token":"rt_leaked_secret_xyz"}}"#),
            )
        }
    })
    .await;

    let dir = TempDir::new().unwrap();
    let mgr = SessionManager::new(test_session_config(dir.path(), unique_mutex_name("live403")));
    mgr.save_session(StoredSession {
        access_token: SecretString::new("at_very_secret_bearer_token"),
        refresh_token: SecretString::new("rt_0"),
        expires_at_ms: now_ms() + 3_600_000,
        scope: None,
        username: None,
    })
    .await
    .unwrap();

    let live = LiveTransport::new(LiveConfig { client_token_url: None, ..Default::default() }, Some(mgr)).unwrap();

    let err = live.send(TransportRequest::get(format!("{}/v1/secret", server.base_url()))).await.unwrap_err();
    assert_eq!(hits.load(Ordering::SeqCst), 1, "403 must never retry");
    assert!(matches!(err, ApiError::Forbidden { .. }));
    let text = err.to_string();
    assert!(!text.contains("at_very_secret_bearer_token"), "leaked in: {text}");
    assert!(!text.contains("rt_leaked_secret_xyz"), "leaked in: {text}");
}

#[tokio::test]
async fn live_request_coalescing_and_mutation_bypass() {
    let get_hits = Arc::new(AtomicUsize::new(0));
    let post_hits = Arc::new(AtomicUsize::new(0));

    let s_get = get_hits.clone();
    let s_post = post_hits.clone();
    let server = MockServer::start(move |req| {
        let s_get = s_get.clone();
        let s_post = s_post.clone();
        async move {
            tokio::time::sleep(Duration::from_millis(150)).await;
            if req.method == "GET" {
                let n = s_get.fetch_add(1, Ordering::SeqCst) + 1;
                MockResp::json(200, format!(r#"{{"call":{n}}}"#))
            } else {
                let n = s_post.fetch_add(1, Ordering::SeqCst) + 1;
                MockResp::json(200, format!(r#"{{"mutation":{n}}}"#))
            }
        }
    })
    .await;

    let live = LiveTransport::new(
        LiveConfig { client_token_url: None, max_concurrent_requests: 8, ..Default::default() },
        None,
    )
    .unwrap();

    // 6 concurrent identical GET requests coalesce into 1 network call.
    let url = format!("{}/v1/coalesce", server.base_url());
    let mut handles = Vec::new();
    for _ in 0..6 {
        let t = live.clone();
        let u = url.clone();
        handles.push(tokio::spawn(
            async move { t.send(TransportRequest::get(u).with_auth(AuthMode::None)).await.unwrap() },
        ));
    }
    for h in handles {
        let resp = h.await.unwrap();
        assert_eq!(resp.status, 200);
        assert_eq!(resp.json().unwrap()["call"], 1);
    }
    assert_eq!(get_hits.load(Ordering::SeqCst), 1);

    // 2 concurrent mutations (coalesce = false) are NOT coalesced.
    let mut_url = format!("{}/v1/mutate", server.base_url());
    let r1 = TransportRequest::post_json(&mut_url, &serde_json::json!({"a":1}))
        .unwrap()
        .with_auth(AuthMode::None)
        .with_coalesce(false);
    let r2 = r1.clone();
    let (a, b) = tokio::join!(live.send(r1), live.send(r2));
    assert_eq!(a.unwrap().status, 200);
    assert_eq!(b.unwrap().status, 200);
    assert_eq!(post_hits.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn live_concurrency_limit_is_enforced() {
    let active = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));

    let s_act = active.clone();
    let s_peak = peak.clone();
    let server = MockServer::start(move |_| {
        let s_act = s_act.clone();
        let s_peak = s_peak.clone();
        async move {
            let cur = s_act.fetch_add(1, Ordering::SeqCst) + 1;
            s_peak.fetch_max(cur, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(120)).await;
            s_act.fetch_sub(1, Ordering::SeqCst);
            MockResp::json(200, "{}")
        }
    })
    .await;

    let live = LiveTransport::new(
        LiveConfig { client_token_url: None, max_concurrent_requests: 2, ..Default::default() },
        None,
    )
    .unwrap();

    let mut tasks = Vec::new();
    for i in 0..6 {
        let t = live.clone();
        let u = format!("{}/v1/item/{i}", server.base_url());
        tasks.push(tokio::spawn(
            async move { t.send(TransportRequest::get(u).with_auth(AuthMode::None)).await.unwrap() },
        ));
    }
    for task in tasks {
        assert_eq!(task.await.unwrap().status, 200);
    }
    let observed_peak = peak.load(Ordering::SeqCst);
    assert!(observed_peak <= 2, "peak concurrency {observed_peak} exceeded limit 2");
    assert_eq!(observed_peak, 2);
}

#[tokio::test]
async fn live_uploads_go_without_global_headers_and_a_write_without_a_body_says_so() {
    let seen = Arc::new(Mutex::new(Vec::<MockReq>::new()));
    let log = seen.clone();
    let server = MockServer::start(move |req| {
        log.lock().unwrap().push(req);
        async { MockResp::json(200, "{}") }
    })
    .await;
    let live = LiveTransport::new(LiveConfig { client_token_url: None, ..Default::default() }, None).unwrap();

    let upload = TransportRequest::post_proto(format!("{}/upload", server.base_url()), vec![7; 100_000]);
    let limit = Duration::from_secs(9);
    live.send(upload.with_auth(AuthMode::None).without_global_headers().with_timeout(limit)).await.unwrap();
    let mut write = TransportRequest::get(format!("{}/write", server.base_url())).with_auth(AuthMode::None);
    (write.method, write.coalesce) = (HttpMethod::Post, false);
    live.send(write.clone()).await.unwrap();
    live.send(write.with_header("Content-Length", "0")).await.unwrap();

    let seen = seen.lock().unwrap();
    assert_eq!(seen[0].body, vec![7; 100_000]);
    for name in ["app-platform", "spotify-app-version"] {
        assert!(!seen[0].headers.contains_key(name) && seen[1].headers.contains_key(name));
    }
    for said in &seen[1..] {
        let length = said.headers.get("content-length").map(String::as_str);
        assert_eq!((said.method.as_str(), length), ("POST", Some("0")));
    }
}

#[tokio::test]
async fn live_compression_client_token_and_language_headers() {
    let ct_hits = Arc::new(AtomicUsize::new(0));
    let observed_langs = Arc::new(Mutex::new(Vec::<String>::new()));

    let s_ct = ct_hits.clone();
    let s_langs = observed_langs.clone();
    let server = MockServer::start(move |req| {
        let s_ct = s_ct.clone();
        let s_langs = s_langs.clone();
        async move {
            if req.path == "/v1/clienttoken" {
                s_ct.fetch_add(1, Ordering::SeqCst);
                let body = encode_mock_client_token_response("ct_cached_token_abc", 3600);
                return MockResp::bytes(200, "application/x-protobuf", body);
            }
            assert_eq!(req.headers.get("client-token").map(String::as_str), Some("ct_cached_token_abc"));
            assert!(req.headers.get("accept-encoding").is_some_and(|v| v.contains("gzip") && v.contains("deflate")));
            if let Some(lang) = req.headers.get("accept-language") {
                s_langs.lock().unwrap().push(lang.clone());
            }

            if req.path == "/gzip" {
                let mut enc = GzEncoder::new(Vec::new(), Compression::default());
                enc.write_all(br#"{"encoding":"gzip"}"#).unwrap();
                let gz = enc.finish().unwrap();
                MockResp::bytes(200, "application/json", gz).with_header("Content-Encoding", "gzip")
            } else {
                let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
                enc.write_all(br#"{"encoding":"deflate"}"#).unwrap();
                let df = enc.finish().unwrap();
                MockResp::bytes(200, "application/json", df).with_header("Content-Encoding", "deflate")
            }
        }
    })
    .await;

    let live = LiveTransport::new(
        LiveConfig {
            client_token_url: Some(format!("{}/v1/clienttoken", server.base_url())),
            accept_language: Some("fr-FR,fr;q=0.9".into()),
            ..Default::default()
        },
        None,
    )
    .unwrap();

    assert_eq!(live.language_code().as_deref(), Some("fr"));

    let r1 = live
        .send(
            TransportRequest::get(format!("{}/gzip", server.base_url()))
                .with_auth(AuthMode::None)
                .with_client_token(true),
        )
        .await
        .unwrap();
    assert_eq!(r1.json().unwrap()["encoding"], "gzip");

    live.set_accept_language(Some("pt-BR,pt;q=0.9".into()));
    assert_eq!(live.language_code().as_deref(), Some("pt-BR"));

    let r2 = live
        .send(
            TransportRequest::get(format!("{}/deflate", server.base_url()))
                .with_auth(AuthMode::None)
                .with_client_token(true),
        )
        .await
        .unwrap();
    assert_eq!(r2.json().unwrap()["encoding"], "deflate");

    // Client-token was cached and fetched only once across both API calls.
    assert_eq!(ct_hits.load(Ordering::SeqCst), 1);
    assert_eq!(*observed_langs.lock().unwrap(), vec!["fr-FR,fr;q=0.9".to_string(), "pt-BR,pt;q=0.9".to_string()]);
    // Keep unused import warning away if HttpMethod is only used in other tests.
    assert_eq!(HttpMethod::Get.as_str(), "GET");
}

#[tokio::test]
async fn live_concurrent_401s_perform_single_refresh() {
    let token_hits = Arc::new(AtomicUsize::new(0));
    let s_tok = token_hits.clone();
    let server = MockServer::start(move |req| {
        let s_tok = s_tok.clone();
        async move {
            if req.path == "/api/token" {
                let n = s_tok.fetch_add(1, Ordering::SeqCst) + 1;
                tokio::time::sleep(Duration::from_millis(120)).await;
                return MockResp::json(
                    200,
                    format!(
                        r#"{{"access_token":"at_rotated_{n}","refresh_token":"rt_rotated_{n}","expires_in":3600}}"#
                    ),
                );
            }
            let auth = req.headers.get("authorization").cloned().unwrap_or_default();
            if auth == "Bearer at_rotated_1" {
                MockResp::json(200, r#"{"ok":true}"#)
            } else {
                MockResp::json(401, r#"{"error":"stale"}"#)
            }
        }
    })
    .await;

    let dir = TempDir::new().unwrap();
    let mut scfg = test_session_config(dir.path(), unique_mutex_name("conc401"));
    scfg.accounts_base = server.base_url();
    let mgr = SessionManager::new(scfg);
    mgr.save_session(StoredSession {
        access_token: SecretString::new("at_stale_concurrent"),
        refresh_token: SecretString::new("rt_0"),
        expires_at_ms: now_ms() + 3_600_000,
        scope: None,
        username: None,
    })
    .await
    .unwrap();

    let live = LiveTransport::new(LiveConfig { client_token_url: None, ..Default::default() }, Some(mgr)).unwrap();

    // 4 distinct URLs (so not coalesced) all receive 401 simultaneously; only 1 refresh may run.
    let mut tasks = Vec::new();
    for i in 0..4 {
        let t = live.clone();
        let u = format!("{}/v1/resource/{i}", server.base_url());
        tasks.push(tokio::spawn(async move { t.send(TransportRequest::get(u)).await.unwrap() }));
    }
    for task in tasks {
        assert_eq!(task.await.unwrap().status, 200);
    }
    assert_eq!(token_hits.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn live_503_retries_idempotent_get_but_not_mutation() {
    let get_hits = Arc::new(AtomicUsize::new(0));
    let post_hits = Arc::new(AtomicUsize::new(0));
    let s_get = get_hits.clone();
    let s_post = post_hits.clone();
    let server = MockServer::start(move |req| {
        let s_get = s_get.clone();
        let s_post = s_post.clone();
        async move {
            if req.method == "GET" {
                let n = s_get.fetch_add(1, Ordering::SeqCst);
                if n == 0 {
                    MockResp::json(503, r#"{"error":"temporary"}"#)
                } else {
                    MockResp::json(200, r#"{"ok":true}"#)
                }
            } else {
                s_post.fetch_add(1, Ordering::SeqCst);
                MockResp::json(503, r#"{"error":"temporary"}"#)
            }
        }
    })
    .await;

    let live = LiveTransport::new(
        LiveConfig {
            client_token_url: None,
            max_transient_retries: 2,
            base_backoff: Duration::from_millis(20),
            max_backoff: Duration::from_millis(50),
            ..Default::default()
        },
        None,
    )
    .unwrap();

    let resp = live
        .send(TransportRequest::get(format!("{}/v1/transient", server.base_url())).with_auth(AuthMode::None))
        .await
        .unwrap();
    assert_eq!(resp.status, 200);
    assert_eq!(get_hits.load(Ordering::SeqCst), 2);

    let err = live
        .send(
            TransportRequest::post_json(format!("{}/v1/transient", server.base_url()), &serde_json::json!({}))
                .unwrap()
                .with_auth(AuthMode::None)
                .with_coalesce(false),
        )
        .await
        .unwrap_err();
    assert!(matches!(err, ApiError::HttpStatus { status: 503, .. }));
    assert_eq!(post_hits.load(Ordering::SeqCst), 1);
}

fn expired_session() -> StoredSession {
    StoredSession {
        access_token: SecretString::new("at_0"),
        refresh_token: SecretString::new("rt_0"),
        expires_at_ms: 1,
        scope: None,
        username: None,
    }
}

/// The server replaces the refresh token as soon as it sees the request. When the caller goes away
/// before the answer arrives, the new token still has to reach the disk, or the user is signed out.
#[tokio::test]
async fn a_cancelled_caller_does_not_lose_the_rotated_token() {
    let server = MockServer::start(|_| async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        MockResp::json(200, r#"{"access_token":"at_1","refresh_token":"rt_1","expires_in":3600}"#)
    })
    .await;
    let dir = TempDir::new().unwrap();
    let mut cfg = test_session_config(dir.path(), unique_mutex_name("cancel"));
    cfg.accounts_base = server.base_url();
    let mgr = SessionManager::new(cfg.clone());
    mgr.save_session(expired_session()).await.unwrap();

    let cancelled = tokio::time::timeout(Duration::from_millis(100), mgr.access_token()).await;
    assert!(cancelled.is_err());

    // Waits for the refresh that is still running.
    let stored = mgr.load_session().await.unwrap().unwrap();
    assert_eq!(stored.refresh_token.expose(), "rt_1");
    let on_disk = SessionManager::open(cfg).await.unwrap().load_session().await.unwrap().unwrap();
    assert_eq!(on_disk.refresh_token.expose(), "rt_1");
}

#[tokio::test]
async fn a_refused_refresh_token_is_told_apart_from_other_errors() {
    let answer = Arc::new(Mutex::new(MockResp::json(400, r#"{"error":"invalid_grant"}"#)));
    let srv = answer.clone();
    let server = MockServer::start(move |_| {
        let resp = srv.lock().unwrap().clone();
        async move { resp }
    })
    .await;
    let dir = TempDir::new().unwrap();
    let mut cfg = test_session_config(dir.path(), unique_mutex_name("revoked"));
    cfg.accounts_base = server.base_url();
    let mgr = SessionManager::new(cfg);
    mgr.save_session(expired_session()).await.unwrap();

    assert!(matches!(mgr.access_token().await, Err(ApiError::SessionRevoked)));

    *answer.lock().unwrap() = MockResp::json(400, r#"{"error":"invalid_request"}"#);
    assert!(matches!(mgr.access_token().await, Err(ApiError::HttpStatus { status: 400, .. })));

    *answer.lock().unwrap() = MockResp::json(429, "{}").with_header("Retry-After", "7");
    assert!(matches!(
        mgr.access_token().await,
        Err(ApiError::RateLimited { retry_after: Some(d) }) if d == Duration::from_secs(7)
    ));

    // None of these answers may throw the stored session away.
    assert_eq!(mgr.load_session().await.unwrap().unwrap().refresh_token.expose(), "rt_0");
}

/// A file that is there but cannot be opened (virus scanner, backup tool) is not a missing session,
/// and an older copy must not replace it.
#[cfg(windows)]
#[tokio::test]
async fn a_locked_session_file_is_an_error_and_not_a_sign_out() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = TempDir::new().unwrap();
    let cfg = SessionConfig::new(dir.path(), unique_mutex_name("locked"));
    let mgr = SessionManager::new(cfg.clone());
    mgr.save_session(expired_session()).await.unwrap();
    std::fs::copy(cfg.session_path(), cfg.backup_path()).unwrap();

    let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(cfg.session_path()).unwrap();
    assert!(matches!(mgr.load_session().await, Err(ApiError::SessionStorage(_))));
    assert!(cfg.backup_path().exists());
    drop(held);
    assert_eq!(mgr.load_session().await.unwrap().unwrap().refresh_token.expose(), "rt_0");
}

#[tokio::test]
async fn live_sends_official_platform_version_language_and_allows_per_request_override() {
    let captured = Arc::new(Mutex::new(Vec::<HashMap<String, String>>::new()));
    let srv_cap = captured.clone();
    let server = MockServer::start(move |req| {
        let srv_cap = srv_cap.clone();
        async move {
            srv_cap.lock().unwrap().push(req.headers);
            MockResp::json(200, r#"{"ok":true}"#)
        }
    })
    .await;

    let live = LiveTransport::new(LiveConfig { client_token_url: None, ..Default::default() }, None).unwrap();

    // 1. Default request uses desktop App-Platform, desktop Spotify-App-Version, and Accept-Language: en.
    live.send(TransportRequest::get(format!("{}/default", server.base_url())).with_auth(AuthMode::None)).await.unwrap();

    // 2. Per-request spotify-app-version override (as used by getAlbum and queryArtistOverview).
    live.send(
        TransportRequest::get(format!("{}/override", server.base_url()))
            .with_auth(AuthMode::None)
            .with_header("spotify-app-version", "896000000"),
    )
    .await
    .unwrap();

    // 3. Another language of the app counts from the next request on.
    live.set_language("tr");
    live.send(TransportRequest::get(format!("{}/language", server.base_url())).with_auth(AuthMode::None))
        .await
        .unwrap();

    let all = captured.lock().unwrap();
    assert_eq!(all.len(), 3);
    assert_eq!(all[2].get("accept-language").map(String::as_str), Some("tr"));
    assert_eq!(
        all[0].get("app-platform").map(String::as_str),
        Some(gravify_api::transport::live::default_app_platform())
    );
    assert_eq!(
        all[0].get("spotify-app-version").map(String::as_str),
        Some(gravify_api::transport::live::DEFAULT_DESKTOP_VERSION)
    );
    assert_eq!(all[0].get("accept-language").map(String::as_str), Some("en"));
    assert_eq!(all[1].get("spotify-app-version").map(String::as_str), Some("896000000"));
}

// ---------------------------------------------------------------------------
// The name of the account beside the tokens

fn unnamed(tokens: &str) -> StoredSession {
    StoredSession {
        access_token: SecretString::new(format!("at_{tokens}")),
        refresh_token: SecretString::new(format!("rt_{tokens}")),
        expires_at_ms: now_ms() + 3_600_000,
        scope: Some("streaming".into()),
        username: None,
    }
}

fn same_but_for_the_name(a: &StoredSession, b: &StoredSession) -> bool {
    a.access_token == b.access_token
        && a.refresh_token == b.refresh_token
        && a.expires_at_ms == b.expires_at_ms
        && a.scope == b.scope
}

#[tokio::test]
async fn a_name_that_cannot_be_written_never_costs_the_session() {
    for at in [
        PersistStage::BeforeStageWrite,
        PersistStage::AfterStageVerifiedBeforeReplace,
        PersistStage::AfterReplaceBeforeBackupDelete,
    ] {
        let dir = TempDir::new().unwrap();
        let cfg = test_session_config(dir.path(), unique_mutex_name("name_fails"));
        let session = unnamed("kept");
        SessionManager::new(cfg.clone()).save_session(session.clone()).await.unwrap();
        let mut failing = cfg.clone();
        failing.persist_hook = Some(Arc::new(move |stage| match stage == at {
            true => Err(ApiError::SessionStorage("injected".into())),
            false => Ok(()),
        }));
        let mgr = SessionManager::open(failing).await.unwrap();
        assert!(mgr.name_account(mgr.sign_in_number(), "alice").await.is_err());
        assert!(!mgr.has_pending_persist().await);
        assert_eq!(mgr.access_token().await.unwrap().expose(), "at_kept");
        // The next start finds whatever was left behind.
        let next = SessionManager::open(cfg).await.unwrap();
        assert!(same_but_for_the_name(&next.load_session().await.unwrap().unwrap(), &session), "{at:?}");
        next.name_account(next.sign_in_number(), "alice").await.unwrap();
        let named = next.load_session().await.unwrap().unwrap();
        assert!(same_but_for_the_name(&named, &session) && named.username.as_deref() == Some("alice"));
    }
}

#[tokio::test]
async fn a_name_goes_only_to_the_session_it_was_given_to() {
    let dir = TempDir::new().unwrap();
    let cfg = test_session_config(dir.path(), unique_mutex_name("name_other"));
    let mgr = SessionManager::new(cfg.clone());
    mgr.save_session(unnamed("alice")).await.unwrap();
    let of_alice = mgr.sign_in_number();

    // She signs out, and nobody is there.
    mgr.logout().await.unwrap();
    assert!(!mgr.name_account(of_alice, "alice").await.unwrap());
    assert!(!cfg.session_path().exists());

    // Bob signs in before her name arrives.
    mgr.save_session(unnamed("bob")).await.unwrap();
    assert!(!mgr.name_account(of_alice, "alice").await.unwrap());
    assert!(!mgr.name_account(mgr.sign_in_number(), "").await.unwrap());
    let of_bob = mgr.sign_in_number();

    // Another program puts the session of Carol there. This one has not seen it.
    SessionManager::new(cfg.clone()).save_session(unnamed("carol")).await.unwrap();
    assert!(!mgr.name_account(of_bob, "bob").await.unwrap());
    // Now it has.
    assert!(mgr.load_session().await.unwrap().unwrap().username.is_none());
    assert_ne!(mgr.sign_in_number(), of_bob);
    assert!(!mgr.name_account(of_bob, "bob").await.unwrap());

    assert!(mgr.name_account(mgr.sign_in_number(), "carol").await.unwrap());
    assert!(!mgr.name_account(mgr.sign_in_number(), "carol").await.unwrap(), "once is enough");
}

/// The answer about the account comes while the token is being replaced.
#[tokio::test]
async fn a_name_and_a_refresh_at_the_same_time_keep_the_new_token_and_the_name() {
    let hits = Arc::new(AtomicUsize::new(0));
    let seen = hits.clone();
    let server = MockServer::start(move |_| {
        seen.fetch_add(1, Ordering::SeqCst);
        async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            MockResp::json(200, r#"{"access_token":"at_new","refresh_token":"rt_new","expires_in":3600}"#)
        }
    })
    .await;
    for name_first in [false, true] {
        hits.store(0, Ordering::SeqCst);
        let dir = TempDir::new().unwrap();
        let mut cfg = test_session_config(dir.path(), unique_mutex_name("name_refresh"));
        cfg.accounts_base = server.base_url();
        let mgr = SessionManager::new(cfg.clone());
        mgr.save_session(StoredSession { expires_at_ms: 1, ..unnamed("old") }).await.unwrap();
        let number = mgr.sign_in_number();
        let name = async {
            tokio::time::sleep(Duration::from_millis(if name_first { 0 } else { 30 })).await;
            mgr.name_account(number, "alice").await.unwrap()
        };
        let token = async {
            tokio::time::sleep(Duration::from_millis(if name_first { 1 } else { 0 })).await;
            mgr.access_token().await.unwrap()
        };
        let (written, token) = tokio::join!(name, token);
        assert!(written && token.expose() == "at_new");
        let disk = SessionManager::open(cfg).await.unwrap().load_session().await.unwrap().unwrap();
        assert_eq!((disk.refresh_token.expose(), disk.username.as_deref()), ("rt_new", Some("alice")));
        assert_eq!(hits.load(Ordering::SeqCst), 1, "a name asks for no token");
    }
}

/// Every request needs the same lock inside this program.
#[tokio::test]
async fn a_name_does_not_wait_for_another_program_that_refreshes() {
    let (began, mut begun) = tokio::sync::mpsc::unbounded_channel();
    let server = MockServer::start(move |_| {
        began.send(()).unwrap();
        std::future::pending()
    })
    .await;
    let name = unique_mutex_name("name_waits");
    let (ours, theirs) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let mgr = SessionManager::new(test_session_config(ours.path(), name.clone()));
    mgr.save_session(unnamed("ours")).await.unwrap();
    let mut cfg = test_session_config(theirs.path(), name);
    cfg.accounts_base = server.base_url();
    let other = SessionManager::new(cfg);
    other.save_session(expired_session()).await.unwrap();
    let refresh = tokio::spawn(async move { other.access_token().await.is_ok() });
    begun.recv().await.unwrap();
    assert!(mgr.name_account(mgr.sign_in_number(), "alice").await.is_err());
    assert_eq!(mgr.access_token().await.unwrap().expose(), "at_ours");
    assert!(!refresh.is_finished(), "the other one still holds the lock");
    refresh.abort();
}

#[tokio::test]
async fn the_answer_for_one_account_is_not_shared_with_the_next() {
    let (began, mut begun) = tokio::sync::mpsc::unbounded_channel();
    let go = Arc::new(tokio::sync::Notify::new());
    let gate = go.clone();
    let server = MockServer::start(move |req: MockReq| {
        let (began, gate) = (began.clone(), gate.clone());
        async move {
            let who = req.headers["authorization"].clone();
            began.send(()).unwrap();
            if who.ends_with("at_alice") {
                gate.notified().await;
            }
            MockResp::json(200, serde_json::json!({ "who": who }).to_string())
        }
    })
    .await;
    let dir = TempDir::new().unwrap();
    let mgr = SessionManager::new(test_session_config(dir.path(), unique_mutex_name("shared_answer")));
    mgr.save_session(unnamed("alice")).await.unwrap();
    let config = LiveConfig { client_token_url: None, ..Default::default() };
    let live = LiveTransport::new(config, Some(mgr.clone())).unwrap();
    let url = format!("{}/v1/me", server.base_url());
    let of_alice = tokio::spawn({
        let (live, url) = (live.clone(), url.clone());
        async move { live.send(TransportRequest::get(url)).await.unwrap().json().unwrap() }
    });
    begun.recv().await.unwrap();
    mgr.save_session(unnamed("bob")).await.unwrap();
    let of_bob = tokio::time::timeout(Duration::from_secs(20), live.send(TransportRequest::get(url))).await;
    assert_eq!(of_bob.expect("it waits for the answer of Alice").unwrap().json().unwrap()["who"], "Bearer at_bob");
    go.notify_one();
    assert_eq!(of_alice.await.unwrap()["who"], "Bearer at_alice");
}
