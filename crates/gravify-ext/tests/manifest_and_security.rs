//! Tests for manifest parsing/validation, filesystem containment (traversal, absolute paths,
//! symlinks/junctions, size limits), network security (IPs, Spotify, redirects), and storage.

use std::collections::BTreeMap;
use std::fs;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::Path;
use std::sync::{Arc, Mutex};

use gravify_ext::{
    is_forbidden_ip, load_extension_dir, parse_manifest_str, validate_declared_host,
    validate_fetch_url, ExtensionStorage, HttpFetchError, HttpFetcher, HttpMethod, HttpRequest,
    HttpResponse, ManifestError, ManifestLimits, NetError, Permission, PermissionError,
    PermissionSet, SafeFetcher, StaticDnsResolver, StorageError, StorageLimits, VerifiedIp,
};
use serde_json::json;
use tempfile::TempDir;

fn write_ext(dir: &Path, manifest_json: &str, entry_name: &str, js: &str) {
    fs::create_dir_all(dir).unwrap();
    fs::write(dir.join("manifest.json"), manifest_json).unwrap();
    if let Some(parent) = dir.join(entry_name).parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(dir.join(entry_name), js).unwrap();
}

#[test]
fn valid_manifest_parses_and_loads() {
    let tmp = TempDir::new().unwrap();
    let ext_dir = tmp.path().join("good-ext");
    write_ext(
        &ext_dir,
        r#"{
            "id": "author.good-ext_1",
            "name": "Good Extension",
            "version": "1.2.3",
            "main": "src/main.js",
            "minApiVersion": 1,
            "permissions": [
                "playback.read",
                "playback.control",
                "ui.commands",
                "ui.menus",
                "ui.pages",
                "ui.toasts",
                "theme.write",
                "storage.local",
                "net.fetch:api.example.com"
            ]
        }"#,
        "src/main.js",
        "export function activate() {}",
    );

    let loaded = load_extension_dir(&ext_dir, &ManifestLimits::default()).unwrap();
    assert_eq!(loaded.manifest.id, "author.good-ext_1");
    assert_eq!(loaded.manifest.name, "Good Extension");
    assert_eq!(loaded.manifest.version.to_string(), "1.2.3");
    assert_eq!(loaded.manifest.main, "src/main.js");
    assert_eq!(loaded.manifest.min_api_version, 1);
    assert!(loaded.manifest.permissions.has(&Permission::PlaybackRead));
    assert!(loaded
        .manifest
        .permissions
        .allows_fetch_host("api.example.com"));
}

#[test]
fn broken_manifests_produce_clear_errors() {
    let limits = ManifestLimits::default();

    // Bad JSON
    let err = parse_manifest_str("{ invalid json", &limits).unwrap_err();
    assert!(matches!(err, ManifestError::InvalidJson { .. }), "{err}");
    assert!(err.to_string().contains("line"), "{err}");

    // Missing required fields
    let err = parse_manifest_str("{}", &limits).unwrap_err();
    assert!(matches!(err, ManifestError::MissingField { field: "id" }));

    let err = parse_manifest_str(r#"{"id":"ok.id"}"#, &limits).unwrap_err();
    assert!(matches!(err, ManifestError::MissingField { field: "name" }));

    // Bad IDs (uppercase, spaces, traversal, reserved Windows device name)
    for bad_id in ["Bad.ID", "a", "has space", "a..b", "con", "nul.ext", ".lead"] {
        let json = format!(
            r#"{{"id":"{bad_id}","name":"X","version":"1.0.0","main":"main.js","minApiVersion":1,"permissions":[]}}"#
        );
        let err = parse_manifest_str(&json, &limits).unwrap_err();
        assert!(
            matches!(err, ManifestError::InvalidId { .. }),
            "expected InvalidId for {bad_id}, got {err}"
        );
    }

    // Bad semver
    let err = parse_manifest_str(
        r#"{"id":"ok.id","name":"X","version":"not-semver","main":"main.js","minApiVersion":1,"permissions":[]}"#,
        &limits,
    )
    .unwrap_err();
    assert!(matches!(err, ManifestError::InvalidVersion { .. }), "{err}");

    // Unsupported minApiVersion
    for bad_api in [0u32, 2, 99] {
        let json = format!(
            r#"{{"id":"ok.id","name":"X","version":"1.0.0","main":"main.js","minApiVersion":{bad_api},"permissions":[]}}"#
        );
        let err = parse_manifest_str(&json, &limits).unwrap_err();
        assert!(
            matches!(err, ManifestError::UnsupportedApiVersion { .. }),
            "{err}"
        );
    }

    // Unknown permission rejected with helpful error listing valid permissions
    let err = parse_manifest_str(
        r#"{"id":"ok.id","name":"X","version":"1.0.0","main":"main.js","minApiVersion":1,"permissions":["fs.read"]}"#,
        &limits,
    )
    .unwrap_err();
    assert!(
        matches!(
            err,
            ManifestError::InvalidPermission(PermissionError::Unknown { .. })
        ),
        "{err}"
    );
    assert!(err.to_string().contains("Valid permissions"), "{err}");

    // Unknown permission check at runtime is ALWAYS refused
    let perms = PermissionSet::parse_list(&["playback.read"]).unwrap();
    assert!(perms.check_raw("unknown.capability").is_err());
    assert!(perms.check_raw("net.fetch:localhost").is_err());
    assert!(perms.check_raw("net.fetch:api.spotify.com").is_err());
}

#[test]
fn path_traversal_and_absolute_paths_rejected() {
    let limits = ManifestLimits::default();
    let bad_paths = [
        "../outside.js",
        "sub/../../outside.js",
        r"..\outside.js",
        r"sub\..\..\outside.js",
        "/etc/passwd",
        r"\Windows\win.ini",
        r"C:\Windows\win.ini",
        "C:relative_drive.js",
        r"\\server\share\main.js",
        "",
        ".",
    ];

    for bad_path in bad_paths {
        let json = serde_json::json!({
            "id": "author.traversal",
            "name": "Traversal Test",
            "version": "1.0.0",
            "main": bad_path,
            "minApiVersion": 1,
            "permissions": []
        })
        .to_string();
        let err = parse_manifest_str(&json, &limits).unwrap_err();
        assert!(
            matches!(err, ManifestError::InvalidEntryPath { .. }),
            "expected InvalidEntryPath for '{bad_path}', got {err}"
        );
    }
}

#[test]
fn oversized_manifest_and_entry_files_rejected() {
    let tmp = TempDir::new().unwrap();
    let limits = ManifestLimits {
        max_manifest_bytes: 512,
        max_entry_bytes: 128,
        ..ManifestLimits::default()
    };

    // Oversized manifest
    let ext1 = tmp.path().join("big-manifest");
    fs::create_dir_all(&ext1).unwrap();
    let padding = "a".repeat(600);
    fs::write(
        ext1.join("manifest.json"),
        format!(
            r#"{{"id":"ok.big1","name":"Big","version":"1.0.0","main":"main.js","minApiVersion":1,"permissions":[],"description":"{padding}"}}"#
        ),
    )
    .unwrap();
    fs::write(ext1.join("main.js"), "").unwrap();
    let err = load_extension_dir(&ext1, &limits).unwrap_err();
    assert!(matches!(err, ManifestError::FileTooLarge { .. }), "{err}");

    // Oversized entry file
    let ext2 = tmp.path().join("big-entry");
    write_ext(
        &ext2,
        r#"{"id":"ok.big2","name":"Big2","version":"1.0.0","main":"main.js","minApiVersion":1,"permissions":[]}"#,
        "main.js",
        &"x".repeat(256),
    );
    let err = load_extension_dir(&ext2, &limits).unwrap_err();
    assert!(matches!(err, ManifestError::FileTooLarge { .. }), "{err}");
}

#[cfg(windows)]
#[test]
fn windows_junction_escaping_extension_folder_is_rejected() {
    let tmp = TempDir::new().unwrap();
    let outside = tmp.path().join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("secret.js"), "export function activate() {}").unwrap();

    let ext_dir = tmp.path().join("junction-ext");
    fs::create_dir_all(&ext_dir).unwrap();
    fs::write(
        ext_dir.join("manifest.json"),
        r#"{
            "id": "author.junction",
            "name": "Junction Escape",
            "version": "1.0.0",
            "main": "linked/secret.js",
            "minApiVersion": 1,
            "permissions": []
        }"#,
    )
    .unwrap();

    let link_path = ext_dir.join("linked");
    let status = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(&link_path)
        .arg(&outside)
        .output()
        .expect("run mklink /J");
    assert!(
        status.status.success(),
        "mklink /J failed: {}",
        String::from_utf8_lossy(&status.stderr)
    );

    let err = load_extension_dir(&ext_dir, &ManifestLimits::default()).unwrap_err();
    assert!(
        matches!(err, ManifestError::PathEscapesDirectory { .. }),
        "expected PathEscapesDirectory, got {err}"
    );
}

#[test]
fn forbidden_hosts_and_ips_are_rejected() {
    // Declared host validation
    for bad in [
        "",
        "localhost",
        "sub.localhost",
        "printer.local",
        "service.internal",
        "127.0.0.1",
        "192.168.1.10",
        "10.0.0.1",
        "::1",
        "[::1]",
        "spotify.com",
        "api.spotify.com",
        "spclient.wg.spotify.com",
        "i.scdn.co",
        "image.spotifycdn.com",
        "open.spotilocal.com",
        "*.example.com",
        "api.example.com:443",
        "https://api.example.com",
        "api.example.com/path",
        "api.spotify.com.",
    ] {
        assert!(
            validate_declared_host(bad).is_err(),
            "host '{bad}' should have been rejected"
        );
    }

    assert_eq!(
        validate_declared_host("API.Example.COM").unwrap(),
        "api.example.com"
    );

    // IP denylist
    let forbidden_ips: &[IpAddr] = &[
        IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)),
        IpAddr::V4(Ipv4Addr::new(127, 255, 255, 254)),
        IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)),
        IpAddr::V4(Ipv4Addr::new(172, 16, 0, 1)),
        IpAddr::V4(Ipv4Addr::new(192, 168, 0, 1)),
        IpAddr::V4(Ipv4Addr::new(169, 254, 169, 254)),
        IpAddr::V4(Ipv4Addr::new(100, 64, 0, 1)),
        IpAddr::V4(Ipv4Addr::new(0, 0, 0, 0)),
        IpAddr::V4(Ipv4Addr::new(224, 0, 0, 1)),
        IpAddr::V4(Ipv4Addr::new(255, 255, 255, 255)),
        IpAddr::V6(Ipv6Addr::LOCALHOST),
        IpAddr::V6(Ipv6Addr::UNSPECIFIED),
        IpAddr::V6("fe80::1".parse().unwrap()),
        IpAddr::V6("fc00::1".parse().unwrap()),
        IpAddr::V6("fd12:3456::1".parse().unwrap()),
        IpAddr::V6("::ffff:127.0.0.1".parse().unwrap()),
        IpAddr::V6("::ffff:10.0.0.1".parse().unwrap()),
        IpAddr::V6("::ffff:169.254.169.254".parse().unwrap()),
        IpAddr::V6("64:ff9b::127.0.0.1".parse().unwrap()),
    ];
    for ip in forbidden_ips {
        assert!(is_forbidden_ip(*ip), "IP {ip} must be forbidden");
    }

    assert!(!is_forbidden_ip(IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))));
    assert!(!is_forbidden_ip(IpAddr::V6(
        "2606:2800:220:1:248:1893:25c8:1946".parse().unwrap()
    )));
}

type MockHandler = Box<dyn Fn(&HttpRequest) -> Result<HttpResponse, HttpFetchError> + Send + Sync>;

struct MockFetcher {
    handler: MockHandler,
}

impl HttpFetcher for MockFetcher {
    fn fetch(&self, request: &HttpRequest) -> Result<HttpResponse, HttpFetchError> {
        (self.handler)(request)
    }
}

#[test]
fn safe_fetcher_blocks_redirects_to_loopback_private_spotify_and_undeclared() {
    let allowed = vec!["api.example.com".to_owned(), "cdn.example.com".to_owned()];

    // Initial URL checks
    assert!(matches!(
        validate_fetch_url("http://api.example.com/v1", &allowed),
        Err(NetError::HttpsRequired(_))
    ));
    assert!(matches!(
        validate_fetch_url("https://other.example.org/v1", &allowed),
        Err(NetError::HostNotAllowed { .. })
    ));
    assert!(matches!(
        validate_fetch_url("https://api.spotify.com/v1/me", &allowed),
        Err(NetError::ForbiddenSpotifyHost(_))
    ));

    // Redirect targets that MUST be refused
    let evil_targets = [
        "https://127.0.0.1/admin",
        "https://localhost/admin",
        "https://192.168.1.1/router",
        "https://169.254.169.254/latest/meta-data/",
        "https://api.spotify.com/v1/me",
        "https://spclient.wg.spotify.com/foo",
        "http://api.example.com/downgrade",
        "https://undeclared.example.org/steal",
    ];

    let public_ip = VerifiedIp::new(IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))).unwrap();
    let cdn_ip = VerifiedIp::new(IpAddr::V4(Ipv4Addr::new(93, 184, 216, 35))).unwrap();
    let resolver = Arc::new(
        StaticDnsResolver::new()
            .with_host("api.example.com", vec![public_ip.addr()])
            .with_host("cdn.example.com", vec![cdn_ip.addr()]),
    );

    for target in evil_targets {
        let target_owned = target.to_owned();
        let fetcher = SafeFetcher::new(Arc::new(MockFetcher {
            handler: Box::new(move |_| {
                let mut headers = BTreeMap::new();
                headers.insert("location".to_owned(), target_owned.clone());
                Ok(HttpResponse {
                    status: 302,
                    headers,
                    body: Vec::new(),
                    final_url: None,
                    peer_ip: public_ip,
                })
            }),
        }))
        .with_dns_resolver(Arc::clone(&resolver) as Arc<dyn gravify_ext::DnsResolver>);

        let err = fetcher
            .execute(
                HttpMethod::Get,
                "https://api.example.com/start",
                BTreeMap::new(),
                None,
                &allowed,
            )
            .unwrap_err();
        assert!(
            matches!(
                err,
                NetError::IpLiteralNotAllowed(_)
                    | NetError::ForbiddenLocalHost(_)
                    | NetError::ForbiddenSpotifyHost(_)
                    | NetError::HttpsRequired(_)
                    | NetError::HostNotAllowed { .. }
            ),
            "redirect to '{target}' should fail cleanly, got {err}"
        );
    }

    // Forbidden IP returned by DNS is refused BEFORE fetch() is ever invoked
    assert!(matches!(
        VerifiedIp::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5))),
        Err(NetError::ForbiddenIp(_))
    ));
    let bad_dns_fetcher = SafeFetcher::new(Arc::new(MockFetcher {
        handler: Box::new(|_| panic!("fetch() must not be called when DNS resolves to private IP")),
    }))
    .with_dns_resolver(Arc::new(
        StaticDnsResolver::new().with_host(
            "api.example.com",
            vec![IpAddr::V4(Ipv4Addr::new(10, 0, 0, 5))],
        ),
    ));
    assert!(matches!(
        bad_dns_fetcher.execute(
            HttpMethod::Get,
            "https://api.example.com/data",
            BTreeMap::new(),
            None,
            &allowed,
        ),
        Err(NetError::ForbiddenIp(_))
    ));

    // Allowed cross-host redirect succeeds and strips Authorization header
    let seen_auth = Arc::new(Mutex::new(Vec::<Option<String>>::new()));
    let seen_auth_cb = Arc::clone(&seen_auth);
    let good_redirect = SafeFetcher::new(Arc::new(MockFetcher {
        handler: Box::new(move |req| {
            seen_auth_cb
                .lock()
                .unwrap()
                .push(req.headers().get("authorization").cloned());
            if req.host() == "api.example.com" {
                let mut headers = BTreeMap::new();
                headers.insert(
                    "location".to_owned(),
                    "https://cdn.example.com/final".to_owned(),
                );
                Ok(HttpResponse {
                    status: 302,
                    headers,
                    body: Vec::new(),
                    final_url: None,
                    peer_ip: public_ip,
                })
            } else {
                Ok(HttpResponse {
                    status: 200,
                    headers: BTreeMap::new(),
                    body: b"ok".to_vec(),
                    final_url: Some(req.url_str().to_owned()),
                    peer_ip: cdn_ip,
                })
            }
        }),
    }))
    .with_dns_resolver(resolver);
    let mut headers = BTreeMap::new();
    headers.insert("Authorization".to_owned(), "Bearer ext-token".to_owned());
    let resp = good_redirect
        .execute(
            HttpMethod::Get,
            "https://api.example.com/start",
            headers,
            None,
            &allowed,
        )
        .unwrap();
    assert_eq!(resp.status, 200);
    assert_eq!(resp.body, b"ok");
    let captured = seen_auth.lock().unwrap();
    assert_eq!(captured.as_slice(), &[Some("Bearer ext-token".to_owned()), None]);
}

#[test]
fn storage_enforces_cap_and_writes_atomically() {
    let tmp = TempDir::new().unwrap();
    let limits = StorageLimits {
        max_bytes: 256,
        max_keys: 10,
        max_key_len: 32,
    };

    let mut store = ExtensionStorage::open(tmp.path(), "author.storage-test", limits).unwrap();
    store.set("greeting".to_owned(), json!("hello")).unwrap();
    assert_eq!(store.get("greeting").unwrap(), Some(json!("hello")));

    // Exceeding quota must fail and preserve previous value on disk & in memory
    let err = store
        .set("huge".to_owned(), json!("x".repeat(400)))
        .unwrap_err();
    assert!(matches!(err, StorageError::QuotaExceeded { .. }), "{err}");
    assert_eq!(store.get("huge").unwrap(), None);
    assert_eq!(store.get("greeting").unwrap(), Some(json!("hello")));

    // No temp files left behind
    let ext_storage_dir = tmp.path().join("author.storage-test");
    let files: Vec<String> = fs::read_dir(&ext_storage_dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(files, vec!["store.json".to_owned()]);

    // Reopen from disk verifies durable persistence
    let reopened = ExtensionStorage::open(tmp.path(), "author.storage-test", limits).unwrap();
    assert_eq!(reopened.get("greeting").unwrap(), Some(json!("hello")));
}
