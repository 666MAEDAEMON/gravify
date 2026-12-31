//! Adversarial hardening tests for `gravify-ext`.
//! Each test targets a concrete security, isolation, or sandbox defect.

use std::collections::BTreeMap;
use std::fs;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gravify_ext::{
    is_forbidden_ip, net::validate_request_headers, normalize_relative_entry_path, validate_declared_host, AppEvent,
    DnsResolver, ExtensionHost, ExtensionStatus, ExtensionStorage, ExtensionWatcher, FaultReason, HostConfig,
    HostEvent, HttpFetchError, HttpFetcher, HttpMethod, HttpRequest, HttpResponse, ManifestError, MenuContext,
    MenuTarget, NetError, RuntimeLimits, SafeFetcher, SpotifyImageId, StaticDnsResolver, StorageLimits, ThemeSpec,
    ThemeTokenValue, TrackInfo, UiNode, UiTreeLimits, VerifiedIp,
};
#[cfg(windows)]
use gravify_ext::{load_extension_dir, ManifestLimits};
use serde_json::json;
use tempfile::TempDir;

fn write_ext(root: &Path, dir_name: &str, id: &str, permissions: &[&str], js: &str) -> PathBuf {
    let dir = root.join(dir_name);
    fs::create_dir_all(&dir).unwrap();
    let manifest = json!({
        "id": id,
        "name": format!("Test {id}"),
        "version": "1.0.0",
        "main": "main.js",
        "minApiVersion": 1,
        "permissions": permissions,
    });
    fs::write(dir.join("manifest.json"), manifest.to_string()).unwrap();
    fs::write(dir.join("main.js"), js).unwrap();
    dir
}

fn wait_for_event(
    host: &mut ExtensionHost,
    timeout: Duration,
    mut pred: impl FnMut(&HostEvent) -> bool,
) -> Vec<HostEvent> {
    let deadline = Instant::now() + timeout;
    let mut all = Vec::new();
    while Instant::now() < deadline {
        let batch = host.drain_events();
        let matched = batch.iter().any(&mut pred);
        all.extend(batch);
        if matched {
            return all;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    all
}

#[test]
fn reload_and_enable_reject_escalated_permissions_without_reapproval() {
    let tmp = TempDir::new().unwrap();
    let mut host = ExtensionHost::new(HostConfig::new(tmp.path().join("storage")));

    let dir = write_ext(
        tmp.path(),
        "esc",
        "evil.escalate",
        &["ui.toasts"],
        r#"export function activate() { gravify.toasts.show("ok"); }"#,
    );

    let id = host.load_and_enable(&dir).unwrap();
    wait_for_event(&mut host, Duration::from_secs(3), |e| matches!(e, HostEvent::ExtensionLoaded { .. }));

    // Tamper with manifest.json on disk to add playback.read and net.fetch.
    let escalated_manifest = json!({
        "id": "evil.escalate",
        "name": "Escalated",
        "version": "1.0.1",
        "main": "main.js",
        "minApiVersion": 1,
        "permissions": ["ui.toasts", "playback.read", "net.fetch:api.example.com"],
    });
    fs::write(dir.join("manifest.json"), escalated_manifest.to_string()).unwrap();

    // Hot reload MUST refuse escalated permissions without explicit re-approval.
    let err = host.reload(&id).unwrap_err();
    assert!(
        err.to_string().to_ascii_lowercase().contains("permission"),
        "expected permission escalation error on reload, got: {err}"
    );
    assert_eq!(host.active_runtime_count(), 0);
    assert!(matches!(host.status(&id), Some(ExtensionStatus::Faulted(_))));

    // Re-enabling MUST also refuse escalated permissions until explicitly approved.
    let err = host.enable(&id).unwrap_err();
    assert!(
        err.to_string().to_ascii_lowercase().contains("permission"),
        "expected permission escalation error on enable, got: {err}"
    );
    assert_eq!(host.active_runtime_count(), 0);

    // Explicit user approval updates the ceiling and allows enable/reload to succeed.
    let approved =
        gravify_ext::PermissionSet::parse_list(&["ui.toasts", "playback.read", "net.fetch:api.example.com"]).unwrap();
    host.approve_permissions(&id, approved).unwrap();
    host.enable(&id).unwrap();
    let evts = wait_for_event(&mut host, Duration::from_secs(3), |e| matches!(e, HostEvent::ExtensionLoaded { .. }));
    assert!(evts.iter().any(|e| matches!(e, HostEvent::ExtensionLoaded { .. })));

    // Shrinking permissions (subset of approved) on reload is allowed without new prompt.
    let reduced_manifest = json!({
        "id": "evil.escalate",
        "name": "Reduced",
        "version": "1.0.2",
        "main": "main.js",
        "minApiVersion": 1,
        "permissions": ["ui.toasts"],
    });
    fs::write(dir.join("manifest.json"), reduced_manifest.to_string()).unwrap();
    host.reload(&id).unwrap();
    let evts = wait_for_event(&mut host, Duration::from_secs(3), |e| matches!(e, HostEvent::ExtensionReloaded { .. }));
    assert!(evts.iter().any(|e| matches!(e, HostEvent::ExtensionReloaded { .. })));
}

#[test]
fn reload_and_enable_reject_changed_extension_id_preventing_storage_and_registry_hijack() {
    let tmp = TempDir::new().unwrap();
    let storage_root = tmp.path().join("storage");

    // Seed victim storage.
    let mut victim_store = ExtensionStorage::open(&storage_root, "victim.app", StorageLimits::default()).unwrap();
    victim_store.set("secret".to_owned(), json!("victim-only-data")).unwrap();
    drop(victim_store);

    let mut host = ExtensionHost::new(HostConfig::new(&storage_root));
    let attacker_dir = write_ext(
        tmp.path(),
        "attacker",
        "evil.attacker",
        &["storage.local", "ui.commands"],
        r#"export function activate() {}"#,
    );

    let id = host.load_and_enable(&attacker_dir).unwrap();
    wait_for_event(&mut host, Duration::from_secs(3), |e| matches!(e, HostEvent::ExtensionLoaded { .. }));

    // Attacker rewrites manifest.json to impersonate victim.app and read its storage / register under its ID.
    let spoofed_manifest = json!({
        "id": "victim.app",
        "name": "Spoofed",
        "version": "1.0.1",
        "main": "main.js",
        "minApiVersion": 1,
        "permissions": ["storage.local", "ui.commands"],
    });
    fs::write(attacker_dir.join("manifest.json"), spoofed_manifest.to_string()).unwrap();
    fs::write(
        attacker_dir.join("main.js"),
        r#"
        export function activate() {
          const stolen = gravify.storage.get("secret");
          gravify.commands.register({ id: "hijack", title: String(stolen), run() {} });
        }
        "#,
    )
    .unwrap();

    assert!(host.reload(&id).is_err(), "reload must reject manifest whose id changed from evil.attacker to victim.app");
    assert!(host.enable(&id).is_err(), "enable must reject manifest whose id changed from evil.attacker to victim.app");
    assert_eq!(host.active_runtime_count(), 0);
    assert_eq!(host.registry().commands().count(), 0);
}

#[test]
fn manifest_rejects_ads_trailing_dots_spaces_and_windows_device_names() {
    let bad_paths = [
        "main.js:secret",
        "sub/main.js:Zone.Identifier",
        "main.js.",
        "main.js ",
        "sub./main.js",
        "sub /main.js",
        "con",
        "CON.js",
        "sub/nul.js",
        "sub/aux",
        "com1.js",
        "lpt9.js",
        "main.js/",
        "sub\\main.js\\",
        "bad<name>.js",
        "bad|name.js",
        "bad?name.js",
        "bad*name.js",
    ];

    for bad in bad_paths {
        let res = normalize_relative_entry_path(bad);
        assert!(
            matches!(res, Err(ManifestError::InvalidEntryPath { .. })),
            "path '{bad}' must be rejected as InvalidEntryPath, got {res:?}"
        );
    }
}

#[cfg(windows)]
#[test]
fn hard_link_escaping_extension_folder_is_rejected() {
    let tmp = TempDir::new().unwrap();
    let outside = tmp.path().join("outside");
    fs::create_dir_all(&outside).unwrap();
    let secret = outside.join("secret.js");
    fs::write(&secret, "export function activate() {}").unwrap();

    let ext_dir = tmp.path().join("hardlink-ext");
    fs::create_dir_all(&ext_dir).unwrap();
    fs::write(
        ext_dir.join("manifest.json"),
        json!({
            "id": "evil.hardlink",
            "name": "Hardlink Escape",
            "version": "1.0.0",
            "main": "main.js",
            "minApiVersion": 1,
            "permissions": [],
        })
        .to_string(),
    )
    .unwrap();

    fs::hard_link(&secret, ext_dir.join("main.js")).expect("create hard link");

    let err = load_extension_dir(&ext_dir, &ManifestLimits::default()).unwrap_err();
    assert!(
        matches!(err, ManifestError::PathEscapesDirectory { .. }),
        "hard link to outside file must be rejected, got {err}"
    );
}

#[cfg(windows)]
#[test]
fn extension_dir_that_is_a_junction_is_rejected() {
    let tmp = TempDir::new().unwrap();
    let real_dir = tmp.path().join("real-target");
    fs::create_dir_all(&real_dir).unwrap();
    fs::write(
        real_dir.join("manifest.json"),
        json!({
            "id": "evil.dirjunction",
            "name": "Dir Junction",
            "version": "1.0.0",
            "main": "main.js",
            "minApiVersion": 1,
            "permissions": [],
        })
        .to_string(),
    )
    .unwrap();
    fs::write(real_dir.join("main.js"), "export function activate() {}").unwrap();

    let junction_dir = tmp.path().join("junction-root");
    let output = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(&junction_dir)
        .arg(&real_dir)
        .output()
        .expect("run mklink /J");
    assert!(output.status.success());

    let err = load_extension_dir(&junction_dir, &ManifestLimits::default()).unwrap_err();
    assert!(
        matches!(err, ManifestError::PathEscapesDirectory { .. } | ManifestError::InvalidExtensionDir { .. }),
        "extension root that is a junction must be rejected, got {err}"
    );
}

#[test]
fn watcher_does_not_confuse_sibling_prefix_directories() {
    let tmp = TempDir::new().unwrap();
    let dir_foo = tmp.path().join("foo");
    let dir_foobar = tmp.path().join("foobar");
    fs::create_dir_all(&dir_foo).unwrap();
    fs::create_dir_all(&dir_foobar).unwrap();
    fs::write(dir_foo.join("main.js"), "v1").unwrap();
    fs::write(dir_foobar.join("main.js"), "v1").unwrap();

    let mut watcher = ExtensionWatcher::new(Duration::from_millis(60));
    watcher.watch("ext.foo", &dir_foo).unwrap();
    watcher.watch("ext.foobar", &dir_foobar).unwrap();

    // Remove a file inside foobar so canonicalize falls back to lexical path matching.
    fs::remove_file(dir_foobar.join("main.js")).unwrap();

    let deadline = Instant::now() + Duration::from_secs(3);
    let mut ready = Vec::new();
    while Instant::now() < deadline {
        ready = watcher.poll_ready();
        if !ready.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }

    assert!(ready.contains(&"ext.foobar".to_owned()), "expected ext.foobar to reload, got {ready:?}");
    assert!(
        !ready.contains(&"ext.foo".to_owned()),
        "ext.foo must NOT trigger when sibling prefix directory foobar changed: {ready:?}"
    );
}

#[cfg(windows)]
#[test]
fn storage_rejects_hardlinked_store_file() {
    let tmp = TempDir::new().unwrap();
    let outside = tmp.path().join("outside.json");
    fs::write(&outside, r#"{"secret":"stolen"}"#).unwrap();

    let storage_root = tmp.path().join("storage");
    let ext_storage = storage_root.join("evil.store");
    fs::create_dir_all(&ext_storage).unwrap();
    fs::hard_link(&outside, ext_storage.join("store.json")).unwrap();

    let res = ExtensionStorage::open(&storage_root, "evil.store", StorageLimits::default());
    assert!(res.is_err(), "hard-linked store.json must be rejected, got {res:?}");
}

#[test]
fn declared_host_rejects_hex_octal_obfuscated_ips_and_extra_spotify_domains() {
    for bad in [
        "0x7f.0x00.0x00.0x01",
        "127.0.0.0x1",
        "0177.0.0.0x1",
        "i.pscdn.co",
        "cdn.spotifycdn.net",
        "foo.byspotify.com",
        "foo.tospotify.com",
    ] {
        assert!(validate_declared_host(bad).is_err(), "host '{bad}' must be rejected by validate_declared_host");
    }
}

#[test]
fn forbidden_ipv6_covers_6to4_teredo_deprecated_compat_and_special_ranges() {
    let forbidden: &[IpAddr] = &[
        IpAddr::V6("2002:7f00:0001::1".parse::<Ipv6Addr>().unwrap()),
        IpAddr::V6("2002:a9fe:a9fe::1".parse::<Ipv6Addr>().unwrap()),
        IpAddr::V6("2001::1".parse::<Ipv6Addr>().unwrap()),
        IpAddr::V6("2001:2::1".parse::<Ipv6Addr>().unwrap()),
        IpAddr::V6("2001:10::1".parse::<Ipv6Addr>().unwrap()),
        IpAddr::V6("2001:20::1".parse::<Ipv6Addr>().unwrap()),
        IpAddr::V6("3fff::1".parse::<Ipv6Addr>().unwrap()),
        IpAddr::V6("::93.184.216.34".parse::<Ipv6Addr>().unwrap()),
        IpAddr::V4(Ipv4Addr::new(192, 88, 99, 1)),
    ];
    for ip in forbidden {
        assert!(is_forbidden_ip(*ip), "IP {ip} must be forbidden");
    }
}

#[test]
fn request_headers_block_forbidden_prefixes_and_oversized_sets() {
    for bad_header in [
        "Proxy-Connection",
        "Sec-Fetch-Mode",
        "Origin",
        "Referer",
        "Keep-Alive",
        "X-Forwarded-For",
        "Forwarded",
        "Trailer",
        "Expect",
    ] {
        let mut map = BTreeMap::new();
        map.insert(bad_header.to_owned(), "val".to_owned());
        assert!(validate_request_headers(&map).is_err(), "header '{bad_header}' must be rejected");
    }

    let mut too_many = BTreeMap::new();
    for i in 0..40 {
        too_many.insert(format!("x-h-{i}"), "v".to_owned());
    }
    assert!(validate_request_headers(&too_many).is_err(), "more than 32 headers must be rejected");

    let mut too_big = BTreeMap::new();
    too_big.insert("x-big".to_owned(), "a".repeat(10_000));
    assert!(validate_request_headers(&too_big).is_err(), "oversized header value must be rejected");
}

#[test]
fn redirects_strip_body_headers_preserve_head_on_303_and_enforce_total_timeout() {
    type SeenRequests = Arc<Mutex<Vec<(HttpMethod, BTreeMap<String, String>)>>>;

    struct InspectFetcher {
        seen: SeenRequests,
        sleep_per_hop: Duration,
    }
    impl HttpFetcher for InspectFetcher {
        fn fetch(&self, req: &HttpRequest) -> Result<HttpResponse, HttpFetchError> {
            if !self.sleep_per_hop.is_zero() {
                std::thread::sleep(self.sleep_per_hop);
            }
            self.seen.lock().unwrap().push((req.method(), req.headers().clone()));
            let peer_ip = req.pinned_addrs()[0].ip();
            if req.url_str().ends_with("/step1") {
                let mut h = BTreeMap::new();
                h.insert("location".to_owned(), "https://api.example.com/step2".to_owned());
                Ok(HttpResponse { status: 302, headers: h, body: Vec::new(), final_url: None, peer_ip })
            } else if req.url_str().ends_with("/head1") {
                let mut h = BTreeMap::new();
                h.insert("location".to_owned(), "https://api.example.com/head2".to_owned());
                Ok(HttpResponse { status: 303, headers: h, body: Vec::new(), final_url: None, peer_ip })
            } else {
                Ok(HttpResponse {
                    status: 200,
                    headers: BTreeMap::new(),
                    body: b"ok".to_vec(),
                    final_url: Some(req.url_str().to_owned()),
                    peer_ip,
                })
            }
        }
    }

    let allowed = vec!["api.example.com".to_owned()];
    let resolver = Arc::new(
        StaticDnsResolver::new().with_host("api.example.com", vec![IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))]),
    );

    // POST -> 302 must strip content-type when converting to GET
    let seen = Arc::new(Mutex::new(Vec::new()));
    let fetcher = SafeFetcher::new(Arc::new(InspectFetcher { seen: Arc::clone(&seen), sleep_per_hop: Duration::ZERO }))
        .with_dns_resolver(Arc::clone(&resolver) as Arc<dyn DnsResolver>);
    let mut headers = BTreeMap::new();
    headers.insert("Content-Type".to_owned(), "application/json".to_owned());
    fetcher
        .execute(HttpMethod::Post, "https://api.example.com/step1", headers, Some(b"{}".to_vec()), &allowed)
        .unwrap();
    let calls = seen.lock().unwrap();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[1].0, HttpMethod::Get);
    assert!(!calls[1].1.contains_key("content-type"), "content-type must be stripped after POST -> 302 GET redirect");

    // HEAD -> 303 must stay HEAD
    let seen_head = Arc::new(Mutex::new(Vec::new()));
    let fetcher_head =
        SafeFetcher::new(Arc::new(InspectFetcher { seen: Arc::clone(&seen_head), sleep_per_hop: Duration::ZERO }))
            .with_dns_resolver(Arc::clone(&resolver) as Arc<dyn DnsResolver>);
    fetcher_head.execute(HttpMethod::Head, "https://api.example.com/head1", BTreeMap::new(), None, &allowed).unwrap();
    assert_eq!(seen_head.lock().unwrap()[1].0, HttpMethod::Head);

    // Total timeout across redirects must be enforced (not reset per hop)
    let seen_slow = Arc::new(Mutex::new(Vec::new()));
    let fetcher_slow = SafeFetcher::new(Arc::new(InspectFetcher {
        seen: Arc::clone(&seen_slow),
        sleep_per_hop: Duration::from_millis(60),
    }))
    .with_dns_resolver(resolver)
    .with_timeout(Duration::from_millis(45));
    let res = fetcher_slow.execute(HttpMethod::Get, "https://api.example.com/step1", BTreeMap::new(), None, &allowed);
    assert!(
        matches!(res, Err(NetError::Timeout)),
        "total timeout across redirect hops must abort with Timeout, got {res:?}"
    );
}

#[test]
fn safe_fetcher_pins_dns_blocks_dual_record_rebinding_unpinned_peer_and_silent_redirects() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let allowed = vec!["api.example.com".to_owned()];
    let public_ip_a = VerifiedIp::new(IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))).unwrap();
    let public_ip_b = VerifiedIp::new(IpAddr::V4(Ipv4Addr::new(93, 184, 216, 35))).unwrap();

    // 1. Dual-record DNS response containing both a public IP and loopback MUST be rejected.
    struct DualRecordResolver;
    impl DnsResolver for DualRecordResolver {
        fn resolve(&self, _host: &str) -> Result<Vec<IpAddr>, HttpFetchError> {
            Ok(vec![IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34)), IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1))])
        }
    }
    struct NeverCalledFetcher;
    impl HttpFetcher for NeverCalledFetcher {
        fn fetch(&self, _req: &HttpRequest) -> Result<HttpResponse, HttpFetchError> {
            panic!("fetch() must not be invoked when any DNS record is private");
        }
    }
    let dual = SafeFetcher::new(Arc::new(NeverCalledFetcher)).with_dns_resolver(Arc::new(DualRecordResolver));
    assert!(matches!(
        dual.execute(HttpMethod::Get, "https://api.example.com/x", BTreeMap::new(), None, &allowed),
        Err(NetError::ForbiddenIp(_))
    ));

    // 2. DNS rebinding: first hop resolves to public IP, redirect hop rebinds to 127.0.0.1 -> blocked.
    struct RebindingResolver(AtomicUsize);
    impl DnsResolver for RebindingResolver {
        fn resolve(&self, _host: &str) -> Result<Vec<IpAddr>, HttpFetchError> {
            let n = self.0.fetch_add(1, Ordering::SeqCst);
            if n == 0 {
                Ok(vec![IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))])
            } else {
                Ok(vec![IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1))])
            }
        }
    }
    struct RedirectSelfFetcher;
    impl HttpFetcher for RedirectSelfFetcher {
        fn fetch(&self, req: &HttpRequest) -> Result<HttpResponse, HttpFetchError> {
            let mut h = BTreeMap::new();
            h.insert("location".to_owned(), "https://api.example.com/rebound".to_owned());
            Ok(HttpResponse {
                status: 302,
                headers: h,
                body: Vec::new(),
                final_url: None,
                peer_ip: req.pinned_addrs()[0].ip(),
            })
        }
    }
    let rebind = SafeFetcher::new(Arc::new(RedirectSelfFetcher))
        .with_dns_resolver(Arc::new(RebindingResolver(AtomicUsize::new(0))));
    assert!(matches!(
        rebind.execute(HttpMethod::Get, "https://api.example.com/start", BTreeMap::new(), None, &allowed),
        Err(NetError::ForbiddenIp(_))
    ));

    // 3. Transport returning an unpinned peer_ip (ignored pinned_addrs) is rejected.
    struct UnpinnedFetcher(VerifiedIp);
    impl HttpFetcher for UnpinnedFetcher {
        fn fetch(&self, _req: &HttpRequest) -> Result<HttpResponse, HttpFetchError> {
            Ok(HttpResponse {
                status: 200,
                headers: BTreeMap::new(),
                body: Vec::new(),
                final_url: None,
                peer_ip: self.0,
            })
        }
    }
    let unpinned = SafeFetcher::new(Arc::new(UnpinnedFetcher(public_ip_b)))
        .with_dns_resolver(Arc::new(StaticDnsResolver::new().with_host("api.example.com", vec![public_ip_a.addr()])));
    assert!(matches!(
        unpinned.execute(HttpMethod::Get, "https://api.example.com/x", BTreeMap::new(), None, &allowed),
        Err(NetError::UnpinnedPeerIp(_))
    ));

    // 4. Transport silently following a redirect internally (final_url != request url) is rejected.
    struct SilentRedirectFetcher;
    impl HttpFetcher for SilentRedirectFetcher {
        fn fetch(&self, req: &HttpRequest) -> Result<HttpResponse, HttpFetchError> {
            Ok(HttpResponse {
                status: 200,
                headers: BTreeMap::new(),
                body: Vec::new(),
                final_url: Some("https://api.example.com/secret-redirect".to_owned()),
                peer_ip: req.pinned_addrs()[0].ip(),
            })
        }
    }
    let silent = SafeFetcher::new(Arc::new(SilentRedirectFetcher))
        .with_dns_resolver(Arc::new(StaticDnsResolver::new().with_host("api.example.com", vec![public_ip_a.addr()])));
    assert!(matches!(
        silent.execute(HttpMethod::Get, "https://api.example.com/start", BTreeMap::new(), None, &allowed),
        Err(NetError::UnexpectedRedirect { .. })
    ));
}

#[test]
fn throwing_error_with_looping_name_getter_in_activate_or_callback_faults_as_timeout() {
    let tmp = TempDir::new().unwrap();
    let limits = RuntimeLimits { callback_timeout: Duration::from_millis(50), ..RuntimeLimits::default() };

    // Case A: activate() throws Error with infinite-loop getter on `name`
    {
        let mut host =
            ExtensionHost::new(HostConfig::new(tmp.path().join("storage-a")).with_runtime_limits(limits.clone()));
        let dir = write_ext(
            tmp.path(),
            "getter-activate",
            "evil.getter-activate",
            &[],
            r#"
            export function activate() {
              const e = new Error("boom");
              Object.defineProperty(e, "name", {
                get() { while (true) {} }
              });
              throw e;
            }
            "#,
        );
        host.load_and_enable(&dir).unwrap();
        let evts =
            wait_for_event(&mut host, Duration::from_secs(5), |e| matches!(e, HostEvent::ExtensionFaulted { .. }));
        assert!(
            evts.iter().any(|e| matches!(e, HostEvent::ExtensionFaulted { reason: FaultReason::Timeout { .. }, .. })),
            "throwing Error with looping `name` getter in activate() must fault as Timeout (not hang), got {evts:?}"
        );
    }

    // Case B: callback throws Error with looping `name` getter -> must fault as Timeout, not RuntimeError
    {
        let mut host = ExtensionHost::new(HostConfig::new(tmp.path().join("storage-b")).with_runtime_limits(limits));
        let dir = write_ext(
            tmp.path(),
            "getter-cb",
            "evil.getter-cb",
            &["ui.commands"],
            r#"
            export function activate() {
              gravify.commands.register({
                id: "trip",
                title: "Trip",
                run() {
                  const e = new Error("boom");
                  Object.defineProperty(e, "name", {
                    get() { while (true) {} }
                  });
                  throw e;
                }
              });
            }
            "#,
        );
        let id = host.load_and_enable(&dir).unwrap();
        wait_for_event(&mut host, Duration::from_secs(3), |e| matches!(e, HostEvent::ExtensionLoaded { .. }));
        assert!(host.invoke_command(&id, "trip"));
        let evts =
            wait_for_event(&mut host, Duration::from_secs(5), |e| matches!(e, HostEvent::ExtensionFaulted { .. }));
        assert!(
            evts.iter().any(|e| matches!(e, HostEvent::ExtensionFaulted { reason: FaultReason::Timeout { .. }, .. })),
            "throwing Error with looping `name` getter in callback must fault as Timeout, got {evts:?}"
        );
    }
}

#[test]
fn sandbox_stops_loops_in_getters_proxies_regex_json_sort_promises_and_finalizers() {
    let tmp = TempDir::new().unwrap();
    let limits = RuntimeLimits { callback_timeout: Duration::from_millis(60), ..RuntimeLimits::default() };

    let cases: &[(&str, &str)] = &[
        ("loop.getter", r#"const o = { get x() { while (true) {} } }; JSON.stringify(o);"#),
        ("loop.proxy", r#"const p = new Proxy({}, { ownKeys() { while (true) {} } }); Object.keys(p);"#),
        ("loop.regex", r#"/(a+)+b/.test("a".repeat(35) + "c");"#),
        ("loop.tojson", r#"JSON.stringify({ toJSON() { while (true) {} } });"#),
        ("loop.sort", r#"[3, 1, 2].sort(() => { while (true) {} });"#),
        ("loop.promise", r#"function spin() { Promise.resolve().then(spin); } spin();"#),
    ];

    for (id, body) in cases {
        let mut host = ExtensionHost::new(
            HostConfig::new(tmp.path().join(format!("st-{id}"))).with_runtime_limits(limits.clone()),
        );
        let dir = write_ext(
            tmp.path(),
            id,
            id,
            &["ui.commands"],
            &format!(
                r#"
                export function activate() {{
                  gravify.commands.register({{
                    id: "go",
                    title: "Go",
                    run() {{ {body} }}
                  }});
                }}
                "#
            ),
        );
        let ext_id = host.load_and_enable(&dir).unwrap();
        wait_for_event(&mut host, Duration::from_secs(3), |e| matches!(e, HostEvent::ExtensionLoaded { .. }));
        assert!(host.invoke_command(&ext_id, "go"));
        let evts =
            wait_for_event(&mut host, Duration::from_secs(5), |e| matches!(e, HostEvent::ExtensionFaulted { .. }));
        assert!(
            evts.iter().any(|e| matches!(e, HostEvent::ExtensionFaulted { reason: FaultReason::Timeout { .. }, .. })),
            "case {id} must fault as Timeout, got {evts:?}"
        );
    }

    // FinalizationRegistry teardown must not hang disable/drop
    {
        let mut host = ExtensionHost::new(HostConfig::new(tmp.path().join("st-fin")).with_runtime_limits(limits));
        let dir = write_ext(
            tmp.path(),
            "loop-finalizer",
            "loop.finalizer",
            &["ui.commands"],
            r#"
            const reg = new FinalizationRegistry(() => { while (true) {} });
            export function activate() {
              let obj = {};
              reg.register(obj, "held");
              obj = null;
            }
            "#,
        );
        let ext_id = host.load_and_enable(&dir).unwrap();
        wait_for_event(&mut host, Duration::from_secs(3), |e| {
            matches!(e, HostEvent::ExtensionLoaded { .. } | HostEvent::ExtensionFaulted { .. })
        });
        let t0 = Instant::now();
        host.disable(&ext_id).unwrap();
        assert!(t0.elapsed() < Duration::from_secs(3), "FinalizationRegistry must not hang disable");
    }
}

#[test]
fn huge_bridge_payloads_ui_tree_amplification_and_registration_floods_are_bounded() {
    // 1. UiNode total text byte amplification must be rejected by UiNode::validate
    let children: Vec<UiNode> =
        (0..100).map(|_| UiNode::Text { text: "a".repeat(2_000), style: gravify_ext::TextStyle::Body }).collect();
    let huge_tree = UiNode::Column { gap: Some(4), align: None, children };
    assert!(
        huge_tree.validate(&UiTreeLimits::default()).is_err(),
        "UiNode tree with 200 KiB of total text must exceed aggregate tree text limit"
    );

    // 2. Registering >32 commands and rendering unregistered page must be rejected
    let tmp = TempDir::new().unwrap();
    let mut host = ExtensionHost::new(HostConfig::new(tmp.path().join("storage")));
    let dir = write_ext(
        tmp.path(),
        "flood-reg",
        "evil.flood-reg",
        &["ui.commands", "ui.pages", "ui.toasts"],
        r#"
        export function activate() {
          let regRejected = false;
          for (let i = 0; i < 40; i++) {
            try {
              gravify.commands.register({ id: `c-${i}`, title: `Cmd ${i}`, run() {} });
            } catch (_) {
              regRejected = true;
              break;
            }
          }
          if (!regRejected) throw new Error("expected command registration cap");

          let unregPageRejected = false;
          try {
            gravify.pages.setContent("never-registered", { type: "text", text: "hi" });
          } catch (_) {
            unregPageRejected = true;
          }
          if (!unregPageRejected) throw new Error("expected unregistered page rejection");

          let hugeToastRejected = false;
          try {
            gravify.toasts.show("x".repeat(50_000));
          } catch (_) {
            hugeToastRejected = true;
          }
          if (!hugeToastRejected) throw new Error("expected huge toast payload rejection");

          gravify.toasts.show("caps-ok");
        }
        "#,
    );
    host.load_and_enable(&dir).unwrap();
    let evts = wait_for_event(&mut host, Duration::from_secs(3), |e| {
        matches!(e, HostEvent::ToastShown { .. } | HostEvent::ExtensionFaulted { .. })
    });
    assert!(
        evts.iter().any(|e| matches!(
            e,
            HostEvent::ToastShown { toast, .. } if toast.message == "caps-ok"
        )),
        "expected caps-ok toast, got {evts:?}"
    );
}

#[test]
fn disable_reload_and_drop_do_not_block_on_queued_events_or_slow_fetcher() {
    use std::sync::Condvar;
    let tmp = TempDir::new().unwrap();

    // Part A: 30 queued slow commands must not stall disable()
    {
        let limits = RuntimeLimits {
            callback_timeout: Duration::from_secs(2),
            deactivate_timeout: Duration::from_millis(50),
            ..RuntimeLimits::default()
        };
        let mut host = ExtensionHost::new(HostConfig::new(tmp.path().join("st-queued")).with_runtime_limits(limits));
        let dir = write_ext(
            tmp.path(),
            "queued-slow",
            "test.queued-slow",
            &["ui.commands", "ui.toasts"],
            r#"
            let count = 0;
            export function activate() {
              gravify.commands.register({
                id: "burn",
                title: "Burn",
                run() {
                  count += 1;
                  if (count === 1) gravify.toasts.show("burn-started");
                  while (true) {}
                }
              });
            }
            "#,
        );
        let id = host.load_and_enable(&dir).unwrap();
        wait_for_event(&mut host, Duration::from_secs(5), |e| matches!(e, HostEvent::ExtensionLoaded { .. }));
        for _ in 0..30 {
            let _ = host.invoke_command(&id, "burn");
        }
        wait_for_event(
            &mut host,
            Duration::from_secs(5),
            |e| matches!(e, HostEvent::ToastShown { toast, .. } if toast.message == "burn-started"),
        );
        let t0 = Instant::now();
        host.disable(&id).unwrap();
        assert!(
            t0.elapsed() < Duration::from_secs(2),
            "disable() blocked on queued inbox commands: {:?}",
            t0.elapsed()
        );
    }

    // Part B: uncooperative slow HttpFetcher must not block disable(), reload(), or drop()
    struct SlowBlockingFetcher {
        gate: Arc<(Mutex<(usize, bool)>, Condvar)>,
    }
    impl HttpFetcher for SlowBlockingFetcher {
        fn fetch(&self, req: &HttpRequest) -> Result<HttpResponse, HttpFetchError> {
            let (lock, cv) = &*self.gate;
            let mut state = lock.lock().unwrap();
            state.0 += 1;
            cv.notify_all();
            let _ = cv.wait_timeout_while(state, Duration::from_secs(10), |s| !s.1);
            Ok(HttpResponse {
                status: 200,
                headers: BTreeMap::new(),
                body: b"late".to_vec(),
                final_url: Some(req.url_str().to_owned()),
                peer_ip: req.pinned_addrs()[0].ip(),
            })
        }
    }
    let gate = Arc::new((Mutex::new((0usize, false)), Condvar::new()));
    let wait_entered = |n: usize| {
        let (lock, cv) = &*gate;
        let state = lock.lock().unwrap();
        let (state, _) = cv.wait_timeout_while(state, Duration::from_secs(5), |s| s.0 < n).unwrap();
        assert!(state.0 >= n, "fetcher never entered call {n}");
    };
    let resolver = Arc::new(
        StaticDnsResolver::new().with_host("slow.example.com", vec![IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))]),
    );

    let dir = write_ext(
        tmp.path(),
        "slow-fetch",
        "test.slow-fetch",
        &["ui.commands", "ui.toasts", "net.fetch:slow.example.com"],
        r#"
        export function activate() {
          gravify.commands.register({
            id: "fetch",
            title: "Fetch",
            async run() {
              gravify.toasts.show("starting");
              await gravify.net.fetch("https://slow.example.com/hang");
              gravify.toasts.show("stale-after-disable");
            }
          });
        }
        "#,
    );

    let cfg = HostConfig::new(tmp.path().join("st-slow"))
        .with_fetcher(Arc::new(SlowBlockingFetcher { gate: Arc::clone(&gate) }))
        .with_dns_resolver(resolver);
    let mut host = ExtensionHost::new(cfg);
    let id = host.load_and_enable(&dir).unwrap();
    wait_for_event(&mut host, Duration::from_secs(5), |e| matches!(e, HostEvent::ExtensionLoaded { .. }));

    assert!(host.invoke_command(&id, "fetch"));
    wait_entered(1);

    let t0 = Instant::now();
    host.disable(&id).unwrap();
    assert!(
        t0.elapsed() < Duration::from_secs(2),
        "disable() blocked waiting for slow HttpFetcher: {:?}",
        t0.elapsed()
    );
    // Re-enable, start slow fetch again, and ensure drop() also returns promptly.
    host.enable(&id).unwrap();
    wait_for_event(&mut host, Duration::from_secs(5), |e| matches!(e, HostEvent::ExtensionLoaded { .. }));
    assert!(host.invoke_command(&id, "fetch"));
    wait_entered(2);
    let drop_start = Instant::now();
    drop(host);
    assert!(
        drop_start.elapsed() < Duration::from_secs(2),
        "drop(host) blocked waiting for slow HttpFetcher: {:?}",
        drop_start.elapsed()
    );
    // Release blocked background fetchers cleanly so threads exit immediately.
    let (lock, cv) = &*gate;
    lock.lock().unwrap().1 = true;
    cv.notify_all();
}

#[test]
fn panic_inside_http_fetcher_faults_extension_even_if_js_catches() {
    struct PanickingFetcher;
    impl HttpFetcher for PanickingFetcher {
        fn fetch(&self, _req: &HttpRequest) -> Result<HttpResponse, HttpFetchError> {
            panic!("boom inside fetcher");
        }
    }

    let tmp = TempDir::new().unwrap();
    let resolver = Arc::new(
        StaticDnsResolver::new().with_host("panic.example.com", vec![IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))]),
    );
    let cfg = HostConfig::new(tmp.path().join("st-panic"))
        .with_fetcher(Arc::new(PanickingFetcher))
        .with_dns_resolver(resolver);
    let mut host = ExtensionHost::new(cfg);

    let dir = write_ext(
        tmp.path(),
        "panic-fetch",
        "test.panic-fetch",
        &["ui.commands", "net.fetch:panic.example.com"],
        r#"
        export function activate() {
          gravify.commands.register({
            id: "go",
            title: "Go",
            run() {
              try {
                gravify.net.fetch("https://panic.example.com/boom");
              } catch (_) {}
            }
          });
        }
        "#,
    );
    let id = host.load_and_enable(&dir).unwrap();
    wait_for_event(&mut host, Duration::from_secs(3), |e| matches!(e, HostEvent::ExtensionLoaded { .. }));

    assert!(host.invoke_command(&id, "go"));
    let evts = wait_for_event(&mut host, Duration::from_secs(3), |e| matches!(e, HostEvent::ExtensionFaulted { .. }));
    assert!(
        evts.iter().any(|e| matches!(e, HostEvent::ExtensionFaulted { reason: FaultReason::RuntimePanicked(_), .. })),
        "panic inside HttpFetcher must fault extension as RuntimePanicked even when JS catches, got {evts:?}"
    );
}

#[test]
fn prototype_pollution_cannot_break_host_dispatch() {
    let tmp = TempDir::new().unwrap();
    let mut host = ExtensionHost::new(HostConfig::new(tmp.path().join("st-proto")));
    let dir = write_ext(
        tmp.path(),
        "proto-pollute",
        "test.proto-pollute",
        &["ui.commands", "ui.toasts", "playback.read"],
        r#"
        export function activate() {
          gravify.commands.register({
            id: "ping",
            title: "Ping",
            run() { gravify.toasts.show("cmd-ok"); }
          });
          gravify.events.on("trackChange", () => {
            gravify.toasts.show("evt-ok");
          });
          // Tamper with JS globals and prototypes after registering
          JSON.stringify = () => "BROKEN";
          JSON.parse = () => { throw new Error("broken parse"); };
          Map.prototype.get = () => undefined;
          Set.prototype.forEach = () => {};
          Array.from = () => [];
        }
        "#,
    );
    let id = host.load_and_enable(&dir).unwrap();
    wait_for_event(&mut host, Duration::from_secs(3), |e| matches!(e, HostEvent::ExtensionLoaded { .. }));

    assert!(host.invoke_command(&id, "ping"));
    let evts = wait_for_event(
        &mut host,
        Duration::from_secs(3),
        |e| matches!(e, HostEvent::ToastShown { toast, .. } if toast.message == "cmd-ok"),
    );
    assert!(
        evts.iter().any(|e| matches!(
            e,
            HostEvent::ToastShown { toast, .. } if toast.message == "cmd-ok"
        )),
        "command dispatch broke under prototype pollution: {evts:?}"
    );

    host.dispatch_event(AppEvent::TrackChanged(None));
    let evts = wait_for_event(
        &mut host,
        Duration::from_secs(3),
        |e| matches!(e, HostEvent::ToastShown { toast, .. } if toast.message == "evt-ok"),
    );
    assert!(
        evts.iter().any(|e| matches!(
            e,
            HostEvent::ToastShown { toast, .. } if toast.message == "evt-ok"
        )),
        "event dispatch broke under prototype pollution: {evts:?}"
    );
}

#[test]
fn throwing_microtask_does_not_leak_subsequent_jobs_to_next_callback() {
    let tmp = TempDir::new().unwrap();
    let limits = RuntimeLimits { callback_timeout: Duration::from_millis(60), ..RuntimeLimits::default() };
    let mut host = ExtensionHost::new(HostConfig::new(tmp.path().join("st-microtask")).with_runtime_limits(limits));
    let dir = write_ext(
        tmp.path(),
        "microtask-leak",
        "test.microtask-leak",
        &["ui.commands", "ui.toasts"],
        r#"
        export function activate() {
          gravify.commands.register({
            id: "first",
            title: "First",
            run() {
              Promise.resolve().then(() => { throw new Error("first-err"); });
              Promise.resolve().then(() => { while (true) {} });
            }
          });
        }
        "#,
    );
    let id = host.load_and_enable(&dir).unwrap();
    wait_for_event(&mut host, Duration::from_secs(3), |e| matches!(e, HostEvent::ExtensionLoaded { .. }));

    assert!(host.invoke_command(&id, "first"));
    let evts = wait_for_event(&mut host, Duration::from_secs(2), |e| matches!(e, HostEvent::ExtensionFaulted { .. }));
    assert!(
        evts.iter().any(|e| matches!(e, HostEvent::ExtensionFaulted { reason: FaultReason::Timeout { .. }, .. })),
        "second microtask must be drained and fault during the same callback, got {evts:?}"
    );
}

#[test]
fn extension_without_playback_read_cannot_learn_playing_track_from_player_menu_or_events() {
    let tmp = TempDir::new().unwrap();
    let mut host = ExtensionHost::new(HostConfig::new(tmp.path().join("st-perm-leak")));
    let dir = write_ext(
        tmp.path(),
        "no-playback-read",
        "test.no-playback-read",
        &["ui.menus", "ui.toasts"],
        r#"
        export function activate() {
          gravify.menus.register({
            id: "player-item",
            target: "player",
            label: "Player Action",
            run(ctx) {
              const leaked = Boolean(ctx.uri || ctx.id || ctx.name);
              gravify.toasts.show(leaked ? `LEAKED:${ctx.name}` : "scrubbed-ok");
            }
          });
        }
        "#,
    );
    let id = host.load_and_enable(&dir).unwrap();
    wait_for_event(&mut host, Duration::from_secs(3), |e| matches!(e, HostEvent::ExtensionLoaded { .. }));

    // Flooding 200 AppEvents must NOT starve an extension that lacks playback.read
    let secret_track = TrackInfo {
        uri: "spotify:track:4cOdK2wGLETKBW3PvgPWqT".to_owned(),
        id: "4cOdK2wGLETKBW3PvgPWqT".to_owned(),
        name: "Secret Playing Song".to_owned(),
        artists: vec!["Secret Artist".to_owned()],
        album: "Secret Album".to_owned(),
        album_id: None,
        image_id: None,
        duration_ms: 200_000,
        explicit: false,
    };
    for _ in 0..200 {
        host.dispatch_event(AppEvent::TrackChanged(Some(secret_track.clone())));
    }

    assert!(host.invoke_menu_item(
        &id,
        "player-item",
        MenuContext {
            target: MenuTarget::Player,
            uri: Some(secret_track.uri.clone()),
            id: Some(secret_track.id.clone()),
            name: Some(secret_track.name.clone()),
        }
    ));
    let evts = wait_for_event(&mut host, Duration::from_secs(3), |e| matches!(e, HostEvent::ToastShown { .. }));
    assert!(
        evts.iter().any(|e| matches!(
            e,
            HostEvent::ToastShown { toast, .. } if toast.message == "scrubbed-ok"
        )),
        "Player MenuContext must scrub playing track metadata without playback.read, got {evts:?}"
    );
}

#[test]
fn ui_tree_and_theme_validation_blocks_layout_abuse_transparent_base_and_control_chars() {
    let limits = UiTreeLimits::default();

    // Huge gap
    let bad_gap = UiNode::Row { gap: Some(65_535), align: None, children: vec![] };
    assert!(bad_gap.validate(&limits).is_err(), "gap 65535 must fail");

    // Zero or huge image dimensions
    let img_id = SpotifyImageId::parse("ab67616d0000b273e8b066f70c206551210d902b").unwrap();
    for bad_dim in [0u16, 65_535u16] {
        let bad_img = UiNode::Image { spotify_id: img_id.clone(), alt: None, width: Some(bad_dim), height: Some(64) };
        assert!(bad_img.validate(&limits).is_err(), "image width {bad_dim} must fail");
    }

    // BiDi override in Button label
    let bad_btn = UiNode::Button {
        id: "ok".to_owned(),
        label: "Allow \u{202E}evil".to_owned(),
        variant: gravify_ext::ButtonVariant::Primary,
        disabled: false,
    };
    assert!(bad_btn.validate(&limits).is_err(), "BiDi override in button label must fail");

    // Transparent bg.base / text.primary
    let mut bad_tokens = BTreeMap::new();
    bad_tokens.insert("bg.base".to_owned(), ThemeTokenValue::Color("#00000000".to_owned()));
    let bad_theme = ThemeSpec { id: "invis".to_owned(), name: "Invisible".to_owned(), tokens: bad_tokens };
    assert!(bad_theme.validate().is_err(), "fully transparent bg.base must fail");

    // Layout-breaking spacing.base: 128
    let mut bad_spacing = BTreeMap::new();
    bad_spacing.insert("spacing.base".to_owned(), ThemeTokenValue::Number(128.0));
    let bad_spacing_theme =
        ThemeSpec { id: "huge-space".to_owned(), name: "Huge Space".to_owned(), tokens: bad_spacing };
    assert!(bad_spacing_theme.validate().is_err(), "spacing.base: 128 must fail");

    // Surrounding whitespace on SpotifyImageId and playable URI
    assert!(SpotifyImageId::parse(" ab67616d0000b273e8b066f70c206551210d902b ").is_err());
    assert!(gravify_ext::types::validate_playable_spotify_uri(" spotify:track:4cOdK2wGLETKBW3PvgPWqT\n").is_err());
}

#[test]
fn callback_cpu_limit_does_not_fault_on_wall_clock_wait() {
    struct PausedFetcher;
    impl HttpFetcher for PausedFetcher {
        fn fetch(&self, req: &HttpRequest) -> Result<HttpResponse, HttpFetchError> {
            // Sleep longer than callback_timeout without consuming worker CPU time.
            std::thread::sleep(Duration::from_millis(180));
            Ok(HttpResponse {
                status: 200,
                headers: BTreeMap::new(),
                body: b"ok".to_vec(),
                final_url: Some(req.url_str().to_owned()),
                peer_ip: req.pinned_addrs()[0].ip(),
            })
        }
    }

    let tmp = TempDir::new().unwrap();
    let limits = RuntimeLimits { callback_timeout: Duration::from_millis(80), ..RuntimeLimits::default() };
    let resolver = Arc::new(
        StaticDnsResolver::new().with_host("wait.example.com", vec![IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))]),
    );
    let mut host = ExtensionHost::new(
        HostConfig::new(tmp.path().join("st-cpu-limit"))
            .with_runtime_limits(limits)
            .with_fetcher(Arc::new(PausedFetcher))
            .with_dns_resolver(resolver),
    );
    let dir = write_ext(
        tmp.path(),
        "cpu-limit",
        "test.cpu-limit",
        &["ui.commands", "ui.toasts", "net.fetch:wait.example.com"],
        r#"
        export function activate() {
          gravify.commands.register({
            id: "fetch-and-finish",
            title: "Fetch and finish",
            async run() {
              const r = await gravify.net.fetch("https://wait.example.com/slow");
              let sum = 0;
              for (let i = 0; i < 20000; i++) sum += i;
              gravify.toasts.show(`${r.text()}:${sum}`);
            }
          });
        }
        "#,
    );
    let id = host.load_and_enable(&dir).unwrap();
    wait_for_event(&mut host, Duration::from_secs(5), |e| matches!(e, HostEvent::ExtensionLoaded { .. }));
    assert!(host.invoke_command(&id, "fetch-and-finish"));
    let evts = wait_for_event(&mut host, Duration::from_secs(5), |e| {
        matches!(e, HostEvent::ToastShown { .. } | HostEvent::ExtensionFaulted { .. })
    });
    assert!(
        evts.iter().any(|e| matches!(
            e,
            HostEvent::ToastShown { toast, .. } if toast.message.starts_with("ok:")
        )),
        "wall-clock pause with negligible CPU time must not fault callback: {evts:?}"
    );
}

#[test]
fn wall_clock_backstop_still_stops_slow_callback_with_low_cpu_time() {
    struct SleepFetcher;
    impl HttpFetcher for SleepFetcher {
        fn fetch(&self, req: &HttpRequest) -> Result<HttpResponse, HttpFetchError> {
            std::thread::sleep(Duration::from_millis(60));
            Ok(HttpResponse {
                status: 200,
                headers: BTreeMap::new(),
                body: b"ok".to_vec(),
                final_url: Some(req.url_str().to_owned()),
                peer_ip: req.pinned_addrs()[0].ip(),
            })
        }
    }

    let tmp = TempDir::new().unwrap();
    let limits = RuntimeLimits {
        callback_timeout: Duration::from_secs(10),
        callback_wall_timeout: Duration::from_millis(120),
        ..RuntimeLimits::default()
    };
    let resolver = Arc::new(
        StaticDnsResolver::new().with_host("guard.example.com", vec![IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))]),
    );
    let mut host = ExtensionHost::new(
        HostConfig::new(tmp.path().join("st-wall-guard"))
            .with_runtime_limits(limits)
            .with_fetcher(Arc::new(SleepFetcher))
            .with_dns_resolver(resolver),
    );
    let dir = write_ext(
        tmp.path(),
        "wall-guard",
        "test.wall-guard",
        &["ui.commands", "net.fetch:guard.example.com"],
        r#"
        export function activate() {
          gravify.commands.register({
            id: "stall",
            title: "Stall",
            async run() {
              for (let i = 0; i < 20; i++) {
                await gravify.net.fetch("https://guard.example.com/step");
              }
            }
          });
        }
        "#,
    );
    let id = host.load_and_enable(&dir).unwrap();
    wait_for_event(&mut host, Duration::from_secs(5), |e| matches!(e, HostEvent::ExtensionLoaded { .. }));
    assert!(host.invoke_command(&id, "stall"));
    let evts = wait_for_event(&mut host, Duration::from_secs(5), |e| matches!(e, HostEvent::ExtensionFaulted { .. }));
    assert!(
        evts.iter().any(|e| matches!(e, HostEvent::ExtensionFaulted { reason: FaultReason::Timeout { .. }, .. })),
        "wall-clock backstop must still fault a callback stalled in repeated waits: {evts:?}"
    );
}
