//! Integration tests for ExtensionHost: lazy startup (zero threads/runtimes), per-permission
//! enforcement, API v1 features, adversarial failure cases, hot reload, debounce watcher,
//! 1000-reload leak check, and the 3 bundled example extensions.

use std::collections::BTreeMap;
use std::fs;
use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gravify_ext::{
    AppEvent, ExtensionHost, ExtensionStatus, FaultReason, HostConfig, HostEvent, HttpFetchError,
    HttpFetcher, HttpRequest, HttpResponse, MenuContext, MenuTarget, PageAction, PlaybackCommand,
    PlaybackState, PositionSync, PositionSyncReason, QueueSummary, RepeatMode, RuntimeLimits,
    SpotifyImageId, StaticDnsResolver, TrackInfo, UiNode,
};
use tempfile::TempDir;

fn write_ext(root: &Path, id: &str, permissions: &[&str], js: &str) -> PathBuf {
    let dir = root.join(id);
    fs::create_dir_all(&dir).unwrap();
    let manifest = serde_json::json!({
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

/// Polls `host.drain_events()` until `pred` matches or timeout expires (non-blocking host API).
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

#[cfg(windows)]
fn current_process_thread_count() -> usize {
    use std::mem::size_of;

    const TH32CS_SNAPTHREAD: u32 = 0x0000_0004;
    const INVALID_HANDLE_VALUE: isize = -1;

    #[repr(C)]
    struct ThreadEntry32 {
        dw_size: u32,
        cnt_usage: u32,
        th32_thread_id: u32,
        th32_owner_process_id: u32,
        tp_base_pri: i32,
        tp_delta_pri: i32,
        dw_flags: u32,
    }

    extern "system" {
        fn GetCurrentProcessId() -> u32;
        fn CreateToolhelp32Snapshot(dw_flags: u32, th32_process_id: u32) -> isize;
        fn Thread32First(h_snapshot: isize, lpte: *mut ThreadEntry32) -> i32;
        fn Thread32Next(h_snapshot: isize, lpte: *mut ThreadEntry32) -> i32;
        fn CloseHandle(h_object: isize) -> i32;
    }

    unsafe {
        let pid = GetCurrentProcessId();
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        assert_ne!(snap, INVALID_HANDLE_VALUE);
        let mut entry = ThreadEntry32 {
            dw_size: size_of::<ThreadEntry32>() as u32,
            cnt_usage: 0,
            th32_thread_id: 0,
            th32_owner_process_id: 0,
            tp_base_pri: 0,
            tp_delta_pri: 0,
            dw_flags: 0,
        };
        let mut count = 0usize;
        if Thread32First(snap, &mut entry) != 0 {
            loop {
                if entry.th32_owner_process_id == pid {
                    count += 1;
                }
                if Thread32Next(snap, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
        count
    }
}

#[cfg(windows)]
fn current_process_private_bytes() -> usize {
    use std::mem::size_of;

    #[repr(C)]
    #[derive(Default)]
    struct ProcessMemoryCountersEx {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
        private_usage: usize,
    }

    extern "system" {
        fn GetCurrentProcess() -> isize;
        fn K32GetProcessMemoryInfo(
            process: isize,
            ppsmem_counters: *mut ProcessMemoryCountersEx,
            cb: u32,
        ) -> i32;
    }

    unsafe {
        let mut pmc = ProcessMemoryCountersEx {
            cb: size_of::<ProcessMemoryCountersEx>() as u32,
            ..Default::default()
        };
        let ok = K32GetProcessMemoryInfo(
            GetCurrentProcess(),
            &mut pmc,
            size_of::<ProcessMemoryCountersEx>() as u32,
        );
        assert_ne!(ok, 0);
        pmc.private_usage
    }
}

#[test]
fn every_permission_is_refused_without_grant() {
    let tmp = TempDir::new().unwrap();

    let cases: &[(&str, &str, &str)] = &[
        (
            "perm.playback-read-event",
            r#"export function activate() { gravify.events.on("trackChange", () => {}); }"#,
            "playback.read",
        ),
        (
            "perm.playback-read-get",
            r#"export function activate() { gravify.playback.getTrack(); }"#,
            "playback.read",
        ),
        (
            "perm.playback-control",
            r#"export function activate() { gravify.playback.play(); }"#,
            "playback.control",
        ),
        (
            "perm.ui-commands",
            r#"export function activate() { gravify.commands.register({ id: "c", title: "C", run() {} }); }"#,
            "ui.commands",
        ),
        (
            "perm.ui-menus",
            r#"export function activate() { gravify.menus.register({ id: "m", target: "track", label: "M", run() {} }); }"#,
            "ui.menus",
        ),
        (
            "perm.ui-pages",
            r#"export function activate() { gravify.pages.register({ id: "p", title: "P", render() { return { type: "text", text: "hi" }; } }); }"#,
            "ui.pages",
        ),
        (
            "perm.ui-toasts",
            r#"export function activate() { gravify.toasts.show("hello"); }"#,
            "ui.toasts",
        ),
        (
            "perm.theme-write",
            r##"export function activate() { gravify.themes.register({ id: "t", name: "T", tokens: { "bg.base": "#000000" } }); }"##,
            "theme.write",
        ),
        (
            "perm.storage-local",
            r#"export function activate() { gravify.storage.set("k", 1); }"#,
            "storage.local",
        ),
        (
            "perm.net-fetch",
            r#"export function activate() { gravify.net.fetch("https://api.example.com/v1"); }"#,
            "net.fetch:api.example.com",
        ),
    ];

    for (id, js, expected_perm) in cases {
        let mut host = ExtensionHost::new(HostConfig::new(tmp.path().join("storage")));
        let dir = write_ext(tmp.path(), id, &[], js);
        host.load_and_enable(&dir).unwrap();

        let events = wait_for_event(&mut host, Duration::from_secs(3), |e| {
            matches!(e, HostEvent::ExtensionFaulted { .. })
        });
        let fault = events.iter().find_map(|e| match e {
            HostEvent::ExtensionFaulted { reason, .. } => Some(reason.clone()),
            _ => None,
        });
        match fault {
            Some(FaultReason::LoadFailed(msg)) => {
                assert!(
                    msg.contains("permission denied") && msg.contains(expected_perm),
                    "case {id}: expected permission denied for '{expected_perm}', got '{msg}'"
                );
            }
            other => panic!("case {id}: expected LoadFailed(permission denied), got {other:?}"),
        }
    }
}

struct StubFetcher;

impl HttpFetcher for StubFetcher {
    fn fetch(&self, request: &HttpRequest) -> Result<HttpResponse, HttpFetchError> {
        let mut headers = BTreeMap::new();
        headers.insert("content-type".to_owned(), "application/json".to_owned());
        Ok(HttpResponse {
            status: 200,
            headers,
            body: format!(
                r#"{{"host":"{}","method":"{:?}"}}"#,
                request.host(),
                request.method()
            )
            .into_bytes(),
            final_url: Some(request.url_str().to_owned()),
            peer_ip: request.pinned_addrs()[0].ip(),
        })
    }
}

fn stub_dns() -> Arc<StaticDnsResolver> {
    Arc::new(StaticDnsResolver::new().with_host(
        "api.example.com",
        vec![IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34))],
    ))
}

#[test]
fn api_v1_full_surface_works_with_grants() {
    let tmp = TempDir::new().unwrap();
    let cfg = HostConfig::new(tmp.path().join("storage"))
        .with_fetcher(Arc::new(StubFetcher))
        .with_dns_resolver(stub_dns());
    let mut host = ExtensionHost::new(cfg);

    let js = r##"
      let fetchedHost = null;
      let lastPosReason = null;

      export function activate() {
        if (!gravify.hasPermission("ui.commands")) throw new Error("expected ui.commands");
        if (gravify.hasPermission("unknown.perm")) throw new Error("unknown must be false");

        gravify.commands.register({
          id: "ping",
          title: "Ping Command",
          shortcut: "Ctrl+Shift+P",
          async run() {
            const resp = await gravify.net.fetch("https://api.example.com/ping");
            const data = resp.json();
            fetchedHost = data.host;
            gravify.storage.set("fetchedHost", fetchedHost);
            gravify.playback.setVolume(0.75);
            gravify.playback.addToQueue("spotify:track:4cOdK2wGLETKBW3PvgPWqT");
            gravify.toasts.show({ message: `Fetched ${fetchedHost}`, level: "success" });
          }
        });

        for (const target of ["track", "album", "artist", "playlist", "player"]) {
          gravify.menus.register({
            id: `menu-${target}`,
            target,
            label: `Inspect ${target}`,
            run(ctx) {
              gravify.toasts.show(`Menu ${ctx.target}: ${ctx.name}`);
            }
          });
        }

        gravify.themes.register({
          id: "custom-dark",
          name: "Custom Dark",
          tokens: { "bg.base": "#111827", "radius.md": 8 }
        });

        gravify.pages.register({
          id: "home",
          title: "Demo Page",
          render() {
            return {
              type: "column",
              gap: 8,
              children: [
                { type: "text", text: `Host: ${fetchedHost || "none"}`, style: "heading" },
                { type: "image", spotifyId: "spotify:image:ab67616d0000b273e8b066f70c206551210d902b", width: 64, height: 64 },
                { type: "input", id: "q", value: "", placeholder: "Filter" },
                { type: "button", id: "go", label: "Go", variant: "primary" },
                { type: "list", items: [{ id: "1", title: "Row 1" }] }
              ]
            };
          },
          onAction(action) {
            return {
              type: "text",
              text: `Action ${action.type}:${action.id}`,
              style: "body"
            };
          }
        });

        gravify.events.on("positionSync", (sync) => {
          lastPosReason = sync.reason;
          gravify.log.info(`pos:${sync.positionMs}:${sync.reason}`);
        });
      }
    "##;

    let dir = write_ext(
        tmp.path(),
        "test.full-api",
        &[
            "playback.read",
            "playback.control",
            "ui.commands",
            "ui.menus",
            "ui.pages",
            "ui.toasts",
            "theme.write",
            "storage.local",
            "net.fetch:api.example.com",
        ],
        js,
    );

    let id = host.load_and_enable(&dir).unwrap();
    wait_for_event(&mut host, Duration::from_secs(3), |e| {
        matches!(e, HostEvent::ExtensionLoaded { .. })
    });

    assert_eq!(host.registry().commands().count(), 1);
    assert_eq!(host.registry().menu_items().count(), 5);
    assert_eq!(host.registry().pages().count(), 1);
    assert_eq!(host.registry().themes().count(), 1);

    // Invoke command -> exercises net.fetch, storage.set, playback.control, toasts
    assert!(host.invoke_command(&id, "ping"));
    let evts = wait_for_event(&mut host, Duration::from_secs(3), |e| {
        matches!(e, HostEvent::ToastShown { .. })
    });
    assert!(evts.iter().any(|e| matches!(
        e,
        HostEvent::PlaybackCommand {
            command: PlaybackCommand::SetVolume { volume },
            ..
        } if (*volume - 0.75).abs() < 1e-5
    )));
    assert!(evts.iter().any(|e| matches!(
        e,
        HostEvent::PlaybackCommand {
            command: PlaybackCommand::AddToQueue { uri },
            ..
        } if uri == "spotify:track:4cOdK2wGLETKBW3PvgPWqT"
    )));
    assert!(evts.iter().any(|e| matches!(
        e,
        HostEvent::ToastShown { toast, .. } if toast.message == "Fetched api.example.com"
    )));

    // Invoke artist menu item
    assert!(host.invoke_menu_item(
        &id,
        "menu-artist",
        MenuContext {
            target: MenuTarget::Artist,
            uri: Some("spotify:artist:1234567890123456789012".to_owned()),
            id: Some("1234567890123456789012".to_owned()),
            name: Some("Daft Punk".to_owned()),
        }
    ));
    let evts = wait_for_event(&mut host, Duration::from_secs(3), |e| {
        matches!(e, HostEvent::ToastShown { .. })
    });
    assert!(evts.iter().any(|e| matches!(
        e,
        HostEvent::ToastShown { toast, .. } if toast.message == "Menu artist: Daft Punk"
    )));

    // Render declarative page & dispatch page action
    assert!(host.render_page(&id, "home"));
    let evts = wait_for_event(&mut host, Duration::from_secs(3), |e| {
        matches!(e, HostEvent::PageRendered { .. })
    });
    assert!(evts.iter().any(|e| matches!(
        e,
        HostEvent::PageRendered {
            page_id,
            root: UiNode::Column { children, .. },
            ..
        } if page_id == "home" && children.len() == 5
    )));

    assert!(host.dispatch_page_action(
        &id,
        "home",
        PageAction::ButtonClick {
            id: "go".to_owned()
        }
    ));
    let evts = wait_for_event(&mut host, Duration::from_secs(3), |e| {
        matches!(e, HostEvent::PageRendered { .. })
    });
    assert!(evts.iter().any(|e| matches!(
        e,
        HostEvent::PageRendered {
            root: UiNode::Text { text, .. },
            ..
        } if text == "Action buttonClick:go"
    )));

    // Position sync (seek)
    host.dispatch_event(AppEvent::PositionSynced(PositionSync {
        position_ms: 42_000,
        duration_ms: 180_000,
        reason: PositionSyncReason::Seek,
    }));
    let evts = wait_for_event(&mut host, Duration::from_secs(3), |e| {
        matches!(e, HostEvent::Log { message, .. } if message == "pos:42000:seek")
    });
    assert!(evts
        .iter()
        .any(|e| matches!(e, HostEvent::Log { message, .. } if message == "pos:42000:seek")));

    // Disable cleans up all registry entries automatically
    host.disable(&id).unwrap();
    let _ = host.drain_events();
    assert_eq!(host.active_runtime_count(), 0);
    assert_eq!(host.registry().commands().count(), 0);
    assert_eq!(host.registry().menu_items().count(), 0);
    assert_eq!(host.registry().pages().count(), 0);
    assert_eq!(host.registry().themes().count(), 0);
}

#[test]
fn sandbox_stops_endless_loop_without_blocking_host() {
    let tmp = TempDir::new().unwrap();
    let limits = RuntimeLimits {
        callback_timeout: Duration::from_millis(50),
        ..RuntimeLimits::default()
    };
    let mut host =
        ExtensionHost::new(HostConfig::new(tmp.path().join("storage")).with_runtime_limits(limits));

    let dir = write_ext(
        tmp.path(),
        "evil.loop",
        &["ui.commands"],
        r#"
        export function activate() {
          gravify.commands.register({
            id: "hang",
            title: "Hang",
            run() {
              while (true) {}
            }
          });
        }
        "#,
    );

    let id = host.load_and_enable(&dir).unwrap();
    wait_for_event(&mut host, Duration::from_secs(3), |e| {
        matches!(e, HostEvent::ExtensionLoaded { .. })
    });

    let start = Instant::now();
    assert!(host.invoke_command(&id, "hang"));
    let evts = wait_for_event(&mut host, Duration::from_secs(3), |e| {
        matches!(e, HostEvent::ExtensionFaulted { .. })
    });
    let elapsed = start.elapsed();

    assert!(
        evts.iter().any(|e| matches!(
            e,
            HostEvent::ExtensionFaulted {
                reason: FaultReason::Timeout { .. },
                ..
            }
        )),
        "expected Timeout fault, got {evts:?}"
    );
    assert!(
        elapsed < Duration::from_secs(3),
        "interrupt took too long: {elapsed:?}"
    );
    assert_eq!(host.active_runtime_count(), 0);
    assert_eq!(host.registry().commands().count(), 0);
}

#[test]
fn sandbox_stops_memory_bomb() {
    let tmp = TempDir::new().unwrap();
    let limits = RuntimeLimits {
        max_memory_bytes: 4 * 1024 * 1024,
        callback_timeout: Duration::from_secs(2),
        ..RuntimeLimits::default()
    };
    let mut host =
        ExtensionHost::new(HostConfig::new(tmp.path().join("storage")).with_runtime_limits(limits));

    let dir = write_ext(
        tmp.path(),
        "evil.oom",
        &["ui.commands"],
        r#"
        export function activate() {
          gravify.commands.register({
            id: "bomb",
            title: "Bomb",
            run() {
              const a = [];
              while (true) {
                a.push(new Array(10000).fill(1));
              }
            }
          });
        }
        "#,
    );

    let id = host.load_and_enable(&dir).unwrap();
    wait_for_event(&mut host, Duration::from_secs(3), |e| {
        matches!(e, HostEvent::ExtensionLoaded { .. })
    });

    assert!(host.invoke_command(&id, "bomb"));
    let evts = wait_for_event(&mut host, Duration::from_secs(3), |e| {
        matches!(e, HostEvent::ExtensionFaulted { .. })
    });

    assert!(
        evts.iter().any(|e| matches!(
            e,
            HostEvent::ExtensionFaulted {
                reason: FaultReason::MemoryLimitExceeded { .. },
                ..
            }
        )),
        "expected MemoryLimitExceeded fault, got {evts:?}"
    );
    assert_eq!(host.active_runtime_count(), 0);
}

#[test]
fn sandbox_catches_deep_recursion_and_handler_exception() {
    let tmp = TempDir::new().unwrap();
    let mut host = ExtensionHost::new(HostConfig::new(tmp.path().join("storage")));

    let dir = write_ext(
        tmp.path(),
        "test.errors",
        &["ui.commands", "ui.toasts"],
        r#"
        export function activate() {
          gravify.commands.register({
            id: "recurse",
            title: "Recurse",
            run() {
              function dive(n) { return dive(n + 1); }
              dive(0);
            }
          });
          gravify.commands.register({
            id: "throw",
            title: "Throw",
            run() {
              throw new Error("boom in handler");
            }
          });
          gravify.commands.register({
            id: "healthy",
            title: "Healthy",
            run() {
              gravify.toasts.show("still alive");
            }
          });
        }
        "#,
    );

    let id = host.load_and_enable(&dir).unwrap();
    wait_for_event(&mut host, Duration::from_secs(3), |e| {
        matches!(e, HostEvent::ExtensionLoaded { .. })
    });

    // Deep recursion -> RuntimeError, no crash
    assert!(host.invoke_command(&id, "recurse"));
    let evts = wait_for_event(&mut host, Duration::from_secs(3), |e| {
        matches!(e, HostEvent::RuntimeError { .. })
    });
    assert!(
        evts.iter().any(|e| matches!(
            e,
            HostEvent::RuntimeError { message, .. }
                if message.to_ascii_lowercase().contains("stack")
        )),
        "expected stack overflow RuntimeError, got {evts:?}"
    );

    // Exception in handler -> RuntimeError, no crash
    assert!(host.invoke_command(&id, "throw"));
    let evts = wait_for_event(&mut host, Duration::from_secs(3), |e| {
        matches!(e, HostEvent::RuntimeError { .. })
    });
    assert!(
        evts.iter().any(|e| matches!(
            e,
            HostEvent::RuntimeError { message, .. } if message.contains("boom in handler")
        )),
        "expected handler RuntimeError, got {evts:?}"
    );

    // Runtime is still healthy afterwards
    assert!(host.invoke_command(&id, "healthy"));
    let evts = wait_for_event(&mut host, Duration::from_secs(3), |e| {
        matches!(e, HostEvent::ToastShown { .. })
    });
    assert!(evts.iter().any(|e| matches!(
        e,
        HostEvent::ToastShown { toast, .. } if toast.message == "still alive"
    )));
}

#[test]
fn sandbox_does_not_hang_on_unresolved_promise() {
    let tmp = TempDir::new().unwrap();
    let mut host = ExtensionHost::new(HostConfig::new(tmp.path().join("storage")));

    let dir = write_ext(
        tmp.path(),
        "test.never-promise",
        &["ui.commands", "ui.toasts"],
        r#"
        export function activate() {
          gravify.commands.register({
            id: "hang-promise",
            title: "Never Resolves",
            run() {
              return new Promise(() => {});
            }
          });
          gravify.commands.register({
            id: "after",
            title: "After",
            run() {
              gravify.toasts.show("not blocked");
            }
          });
          return new Promise(() => {});
        }
        "#,
    );

    let id = host.load_and_enable(&dir).unwrap();
    let start = Instant::now();
    let evts = wait_for_event(&mut host, Duration::from_secs(2), |e| {
        matches!(e, HostEvent::ExtensionLoaded { .. })
    });
    assert!(evts
        .iter()
        .any(|e| matches!(e, HostEvent::ExtensionLoaded { .. })));
    assert!(start.elapsed() < Duration::from_secs(3));

    assert!(host.invoke_command(&id, "hang-promise"));
    assert!(host.invoke_command(&id, "after"));
    let evts = wait_for_event(&mut host, Duration::from_secs(2), |e| {
        matches!(e, HostEvent::ToastShown { .. })
    });
    assert!(evts.iter().any(|e| matches!(
        e,
        HostEvent::ToastShown { toast, .. } if toast.message == "not blocked"
    )));
}

#[test]
fn sandbox_stops_message_flood_even_when_caught() {
    let tmp = TempDir::new().unwrap();
    let limits = RuntimeLimits {
        max_messages_per_callback: 32,
        outbound_queue_capacity: 64,
        ..RuntimeLimits::default()
    };
    let mut host =
        ExtensionHost::new(HostConfig::new(tmp.path().join("storage")).with_runtime_limits(limits));

    let dir = write_ext(
        tmp.path(),
        "evil.flood",
        &["ui.commands", "ui.toasts"],
        r#"
        export function activate() {
          gravify.commands.register({
            id: "flood",
            title: "Flood",
            run() {
              for (let i = 0; i < 10000; i++) {
                try {
                  gravify.toasts.show(`spam ${i}`);
                } catch (_) {}
              }
            }
          });
        }
        "#,
    );

    let id = host.load_and_enable(&dir).unwrap();
    wait_for_event(&mut host, Duration::from_secs(3), |e| {
        matches!(e, HostEvent::ExtensionLoaded { .. })
    });

    assert!(host.invoke_command(&id, "flood"));
    let evts = wait_for_event(&mut host, Duration::from_secs(3), |e| {
        matches!(e, HostEvent::ExtensionFaulted { .. })
    });
    assert!(
        evts.iter().any(|e| matches!(
            e,
            HostEvent::ExtensionFaulted {
                reason: FaultReason::MessageFlood { .. },
                ..
            }
        )),
        "expected MessageFlood fault, got {evts:?}"
    );
    assert_eq!(host.active_runtime_count(), 0);
}

#[test]
fn sandbox_reports_syntax_error() {
    let tmp = TempDir::new().unwrap();
    let mut host = ExtensionHost::new(HostConfig::new(tmp.path().join("storage")));

    let dir = write_ext(tmp.path(), "bad.syntax", &[], "export function activate( {");
    let id = host.load_and_enable(&dir).unwrap();

    let evts = wait_for_event(&mut host, Duration::from_secs(3), |e| {
        matches!(e, HostEvent::ExtensionFaulted { .. })
    });
    assert!(
        evts.iter().any(|e| matches!(
            e,
            HostEvent::ExtensionFaulted {
                reason: FaultReason::SyntaxError(_),
                ..
            }
        )),
        "expected SyntaxError fault, got {evts:?}"
    );
    assert!(matches!(
        host.status(&id),
        Some(ExtensionStatus::Faulted(FaultReason::SyntaxError(_)))
    ));
}

#[test]
fn reload_during_active_callback_interrupts_and_switches_to_new_code() {
    let tmp = TempDir::new().unwrap();
    let limits = RuntimeLimits {
        // Long callback timeout so we prove reload cancels it early rather than waiting for timeout.
        callback_timeout: Duration::from_secs(10),
        ..RuntimeLimits::default()
    };
    let mut host =
        ExtensionHost::new(HostConfig::new(tmp.path().join("storage")).with_runtime_limits(limits));

    let dir = write_ext(
        tmp.path(),
        "test.reload-mid-cb",
        &["ui.commands", "ui.toasts"],
        r#"
        export function activate() {
          gravify.commands.register({
            id: "work",
            title: "Work v1",
            run() {
              gravify.toasts.show("v1 started");
              while (true) {}
            }
          });
        }
        "#,
    );

    let id = host.load_and_enable(&dir).unwrap();
    wait_for_event(&mut host, Duration::from_secs(3), |e| {
        matches!(e, HostEvent::ExtensionLoaded { .. })
    });

    assert!(host.invoke_command(&id, "work"));
    // Wait until we are certain v1 is inside the callback loop.
    wait_for_event(&mut host, Duration::from_secs(3), |e| {
        matches!(e, HostEvent::ToastShown { toast, .. } if toast.message == "v1 started")
    });

    // Update main.js to v2 and reload while v1 is spinning in its 10s loop.
    fs::write(
        dir.join("main.js"),
        r#"
        export function activate() {
          gravify.commands.register({
            id: "work",
            title: "Work v2",
            run() {
              gravify.toasts.show("v2 complete");
            }
          });
        }
        "#,
    )
    .unwrap();

    let reload_start = Instant::now();
    host.reload(&id).unwrap();
    let reload_elapsed = reload_start.elapsed();
    assert!(
        reload_elapsed < Duration::from_secs(2),
        "reload during callback waited for timeout instead of interrupting: {reload_elapsed:?}"
    );

    wait_for_event(&mut host, Duration::from_secs(3), |e| {
        matches!(e, HostEvent::ExtensionReloaded { .. })
    });

    assert!(host.invoke_command(&id, "work"));
    let evts = wait_for_event(&mut host, Duration::from_secs(3), |e| {
        matches!(e, HostEvent::ToastShown { toast, .. } if toast.message == "v2 complete")
    });
    assert!(evts.iter().any(|e| matches!(
        e,
        HostEvent::ToastShown { toast, .. } if toast.message == "v2 complete"
    )));
}

#[test]
fn file_watcher_debounces_edits_and_hot_reloads() {
    let tmp = TempDir::new().unwrap();
    let cfg = HostConfig::new(tmp.path().join("storage"))
        .with_watch_debounce(Duration::from_millis(120));
    let mut host = ExtensionHost::new(cfg);

    let dir = write_ext(
        tmp.path(),
        "test.watch",
        &["ui.commands", "ui.toasts"],
        r#"
        export function activate() {
          gravify.commands.register({
            id: "say",
            title: "Say",
            run() { gravify.toasts.show("v1"); }
          });
        }
        "#,
    );

    let id = host.load_and_enable(&dir).unwrap();
    wait_for_event(&mut host, Duration::from_secs(3), |e| {
        matches!(e, HostEvent::ExtensionLoaded { .. })
    });

    assert!(!host.is_watcher_active());
    host.watch_extension(&id).unwrap();
    assert!(host.is_watcher_active());

    // Rapid edits within the debounce window should coalesce into one reload.
    for version in ["v2", "v3", "v4"] {
        fs::write(
            dir.join("main.js"),
            format!(
                r#"
                export function activate() {{
                  gravify.commands.register({{
                    id: "say",
                    title: "Say",
                    run() {{ gravify.toasts.show("{version}"); }}
                  }});
                }}
                "#
            ),
        )
        .unwrap();
        let _ = host.poll_hot_reloads();
        std::thread::sleep(Duration::from_millis(25));
    }

    let deadline = Instant::now() + Duration::from_secs(4);
    let mut reload_count = 0usize;
    while Instant::now() < deadline {
        let reloaded = host.poll_hot_reloads();
        reload_count += reloaded.len();
        if reload_count > 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(reload_count, 1, "expected debounced single reload");

    wait_for_event(&mut host, Duration::from_secs(3), |e| {
        matches!(e, HostEvent::ExtensionReloaded { .. })
    });
    assert!(host.invoke_command(&id, "say"));
    let evts = wait_for_event(&mut host, Duration::from_secs(3), |e| {
        matches!(e, HostEvent::ToastShown { toast, .. } if toast.message == "v4")
    });
    assert!(evts
        .iter()
        .any(|e| matches!(e, HostEvent::ToastShown { toast, .. } if toast.message == "v4")));

    host.unwatch_extension(&id);
    assert!(!host.is_watcher_active());
}

#[test]
fn hot_reload_1000_times_does_not_leak_threads_or_memory() {
    let tmp = TempDir::new().unwrap();
    let mut host = ExtensionHost::new(HostConfig::new(tmp.path().join("storage")));

    let dir = write_ext(
        tmp.path(),
        "test.leak-check",
        &["ui.commands", "theme.write"],
        r##"
        export function activate() {
          const payload = new Array(512).fill("gravify-reload-test");
          gravify.commands.register({ id: "c", title: `Cmd ${payload.length}`, run() {} });
          gravify.themes.register({ id: "t", name: "T", tokens: { "bg.base": "#101010" } });
        }
        "##,
    );

    let id = host.load_and_enable(&dir).unwrap();
    let evts = wait_for_event(&mut host, Duration::from_secs(30), |e| {
        matches!(e, HostEvent::ExtensionLoaded { .. })
    });
    assert!(
        evts.iter()
            .any(|e| matches!(e, HostEvent::ExtensionLoaded { .. })),
        "initial load failed: {evts:?}"
    );

    // Warm up a few reloads so allocator arenas stabilize before taking baseline.
    for i in 0..10 {
        host.reload(&id).unwrap();
        let evts = wait_for_event(&mut host, Duration::from_secs(30), |e| {
            matches!(e, HostEvent::ExtensionReloaded { .. })
        });
        assert!(
            evts.iter()
                .any(|e| matches!(e, HostEvent::ExtensionReloaded { .. })),
            "warmup reload {i} failed: {evts:?}"
        );
    }

    #[cfg(windows)]
    let (threads_before, mem_before) = (
        current_process_thread_count(),
        current_process_private_bytes(),
    );

    for i in 0..1000 {
        host.reload(&id).unwrap();
        let evts = wait_for_event(&mut host, Duration::from_secs(30), |e| {
            matches!(e, HostEvent::ExtensionReloaded { .. })
        });
        assert!(
            evts.iter()
                .any(|e| matches!(e, HostEvent::ExtensionReloaded { .. })),
            "reload {i} failed: {evts:?}"
        );
    }

    assert_eq!(host.active_runtime_count(), 1);
    assert_eq!(host.registry().commands().count(), 1);
    assert_eq!(host.registry().themes().count(), 1);

    #[cfg(windows)]
    {
        let threads_after = current_process_thread_count();
        let mem_after = current_process_private_bytes();
        let growth_bytes = mem_after.saturating_sub(mem_before);
        // Thread count must not leak (allow +-2 for OS threadpool jitter).
        assert!(
            threads_after <= threads_before + 2,
            "thread leak after 1000 reloads: {threads_before} -> {threads_after}"
        );
        // 1000 reloads * ~1 MiB per runtime would leak ~1 GiB if runtimes leaked;
        // staying well under 16 MiB proves clean teardown.
        assert!(
            growth_bytes < 16 * 1024 * 1024,
            "private memory grew by {} MiB after 1000 reloads ({} -> {})",
            growth_bytes as f64 / (1024.0 * 1024.0),
            mem_before,
            mem_after
        );
    }
}

#[test]
fn bundled_example_extensions_load_and_execute() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let examples_dir = repo_root.join("examples").join("extensions");

    let tmp = TempDir::new().unwrap();
    let mut host = ExtensionHost::new(HostConfig::new(tmp.path().join("storage")));

    let logger_id = host
        .load_and_enable(&examples_dir.join("track-logger"))
        .unwrap();
    let theme_id = host
        .load_and_enable(&examples_dir.join("midnight-theme"))
        .unwrap();
    let inspector_id = host
        .load_and_enable(&examples_dir.join("track-inspector"))
        .unwrap();

    let mut loaded_count = 0usize;
    let deadline = Instant::now() + Duration::from_secs(5);
    while loaded_count < 3 && Instant::now() < deadline {
        for evt in host.drain_events() {
            if matches!(evt, HostEvent::ExtensionLoaded { .. }) {
                loaded_count += 1;
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(loaded_count, 3, "all 3 example extensions must load");
    assert_eq!(host.active_runtime_count(), 3);
    assert_eq!(host.registry().commands().count(), 1);
    assert_eq!(host.registry().themes().count(), 1);
    assert_eq!(host.registry().menu_items().count(), 1);
    assert_eq!(host.registry().pages().count(), 1);

    // Send a track change and verify track-logger records it & command shows toast
    let sample_track = TrackInfo {
        uri: "spotify:track:4cOdK2wGLETKBW3PvgPWqT".to_owned(),
        id: "4cOdK2wGLETKBW3PvgPWqT".to_owned(),
        name: "Sample Track".to_owned(),
        artists: vec!["Sample Artist".to_owned()],
        album: "Sample Album".to_owned(),
        album_id: Some("4cOdK2wGLETKBW3PvgPWqA".to_owned()),
        image_id: Some(
            SpotifyImageId::parse("spotify:image:ab67616d0000b273e8b066f70c206551210d902b")
                .unwrap(),
        ),
        duration_ms: 213_000,
        explicit: false,
    };
    host.dispatch_event(AppEvent::TrackChanged(Some(sample_track)));
    host.dispatch_event(AppEvent::PlaybackChanged(PlaybackState {
        is_playing: true,
        volume: 0.8,
        shuffle: false,
        repeat: RepeatMode::Off,
        position_ms: 0,
    }));
    host.dispatch_event(AppEvent::QueueChanged(QueueSummary::default()));

    wait_for_event(&mut host, Duration::from_secs(3), |e| {
        matches!(e, HostEvent::Log { extension_id, message, .. }
            if extension_id == &logger_id && message.contains("Sample Track"))
    });

    assert!(host.invoke_command(&logger_id, "show-last-logged"));
    let evts = wait_for_event(&mut host, Duration::from_secs(3), |e| {
        matches!(e, HostEvent::ToastShown { extension_id, .. } if extension_id == &logger_id)
    });
    assert!(evts.iter().any(|e| matches!(
        e,
        HostEvent::ToastShown { toast, .. } if toast.message.contains("Sample Track")
    )));

    // Exercise track-inspector menu item + declarative page + input + button
    assert!(host.invoke_menu_item(
        &inspector_id,
        "inspect-track",
        MenuContext {
            target: MenuTarget::Track,
            uri: Some("spotify:track:4cOdK2wGLETKBW3PvgPWqT".to_owned()),
            id: Some("4cOdK2wGLETKBW3PvgPWqT".to_owned()),
            name: Some("Sample Track".to_owned()),
        }
    ));
    wait_for_event(&mut host, Duration::from_secs(3), |e| {
        matches!(e, HostEvent::PageRendered { extension_id, .. } if extension_id == &inspector_id)
    });

    assert!(host.dispatch_page_action(
        &inspector_id,
        "inspector",
        PageAction::InputChange {
            id: "note-input".to_owned(),
            value: "Great bassline".to_owned(),
        }
    ));
    assert!(host.dispatch_page_action(
        &inspector_id,
        "inspector",
        PageAction::ButtonClick {
            id: "save-note".to_owned(),
        }
    ));
    let evts = wait_for_event(&mut host, Duration::from_secs(3), |e| {
        matches!(e, HostEvent::ToastShown { extension_id, toast, .. }
            if extension_id == &inspector_id && toast.message == "Note saved.")
    });
    assert!(evts
        .iter()
        .any(|e| matches!(e, HostEvent::ToastShown { toast, .. } if toast.message == "Note saved.")));

    assert!(host.manifest(&theme_id).is_some());
}

#[test]
fn sandbox_exposes_no_host_globals_or_module_fs_access() {
    let tmp = TempDir::new().unwrap();
    let mut host = ExtensionHost::new(HostConfig::new(tmp.path().join("storage")));

    let dir = write_ext(
        tmp.path(),
        "test.no-globals",
        &["ui.toasts"],
        r#"
        export function activate() {
          const forbidden = [
            "process", "require", "fs", "os", "std", "fetch", "XMLHttpRequest",
            "WebSocket", "Deno", "Bun", "Buffer", "bridge", "global"
          ];
          const leaked = forbidden.filter((name) => typeof globalThis[name] !== "undefined");
          if (leaked.length > 0) {
            throw new Error("leaked globals: " + leaked.join(","));
          }
          // gravify global must be non-writable and frozen
          let frozenOk = Object.isFrozen(gravify) && Object.isFrozen(gravify.net);
          if (!frozenOk) {
            throw new Error("gravify API is not frozen");
          }
          gravify.toasts.show("sandbox-clean");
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
            HostEvent::ToastShown { toast, .. } if toast.message == "sandbox-clean"
        )),
        "expected sandbox-clean toast, got {evts:?}"
    );
}

#[test]
fn faulted_extension_does_not_affect_sibling_extension_and_deactivate_is_bounded() {
    let tmp = TempDir::new().unwrap();
    let limits = RuntimeLimits {
        callback_timeout: Duration::from_millis(50),
        deactivate_timeout: Duration::from_millis(50),
        ..RuntimeLimits::default()
    };
    let mut host =
        ExtensionHost::new(HostConfig::new(tmp.path().join("storage")).with_runtime_limits(limits));

    let good_dir = write_ext(
        tmp.path(),
        "sibling.good",
        &["ui.commands", "ui.toasts"],
        r#"
        export function activate() {
          gravify.commands.register({
            id: "ping",
            title: "Ping",
            run() { gravify.toasts.show("pong"); }
          });
        }
        export function deactivate() {
          // Even a stuck deactivate() must not hang disable()
          while (true) {}
        }
        "#,
    );
    let bad_dir = write_ext(
        tmp.path(),
        "sibling.bad",
        &["ui.commands"],
        r#"
        export function activate() {
          gravify.commands.register({
            id: "hang",
            title: "Hang",
            run() { while (true) {} }
          });
        }
        "#,
    );

    let good_id = host.load_and_enable(&good_dir).unwrap();
    let bad_id = host.load_and_enable(&bad_dir).unwrap();

    let mut loaded = 0usize;
    let deadline = Instant::now() + Duration::from_secs(3);
    while loaded < 2 && Instant::now() < deadline {
        for e in host.drain_events() {
            if matches!(e, HostEvent::ExtensionLoaded { .. }) {
                loaded += 1;
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(loaded, 2);

    // Trigger endless loop in bad sibling
    assert!(host.invoke_command(&bad_id, "hang"));
    let evts = wait_for_event(&mut host, Duration::from_secs(3), |e| {
        matches!(e, HostEvent::ExtensionFaulted { id, .. } if id == &bad_id)
    });
    assert!(evts
        .iter()
        .any(|e| matches!(e, HostEvent::ExtensionFaulted { id, .. } if id == &bad_id)));

    // Healthy sibling continues working normally
    assert_eq!(host.active_runtime_count(), 1);
    assert!(host.invoke_command(&good_id, "ping"));
    let evts = wait_for_event(&mut host, Duration::from_secs(3), |e| {
        matches!(e, HostEvent::ToastShown { extension_id, .. } if extension_id == &good_id)
    });
    assert!(evts.iter().any(|e| matches!(
        e,
        HostEvent::ToastShown { toast, .. } if toast.message == "pong"
    )));

    // Disabling good_id interrupts its infinite-loop deactivate() cleanly within timeout
    let disable_start = Instant::now();
    host.disable(&good_id).unwrap();
    assert!(
        disable_start.elapsed() < Duration::from_secs(3),
        "disable() blocked on hanging deactivate(): {:?}",
        disable_start.elapsed()
    );
    assert_eq!(host.active_runtime_count(), 0);
}

#[test]
fn js_net_fetch_refuses_undeclared_spotify_and_loopback_hosts() {
    let tmp = TempDir::new().unwrap();
    let cfg = HostConfig::new(tmp.path().join("storage"))
        .with_fetcher(Arc::new(StubFetcher))
        .with_dns_resolver(stub_dns());
    let mut host = ExtensionHost::new(cfg);

    let dir = write_ext(
        tmp.path(),
        "test.net-gate",
        &["net.fetch:api.example.com", "ui.toasts"],
        r#"
        export async function activate() {
          // Allowed host succeeds
          const okResp = await gravify.net.fetch("https://api.example.com/ok");
          if (!okResp.ok) throw new Error("allowed host failed");

          const blocked = [
            "https://other.example.org/steal",
            "https://api.spotify.com/v1/me",
            "https://spclient.wg.spotify.com/x",
            "https://localhost/admin",
            "https://127.0.0.1/admin",
            "http://api.example.com/downgrade"
          ];
          for (const url of blocked) {
            let threw = false;
            try {
              await gravify.net.fetch(url);
            } catch (_) {
              threw = true;
            }
            if (!threw) {
              throw new Error("URL should have been blocked: " + url);
            }
          }
          gravify.toasts.show("net-gate-ok");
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
            HostEvent::ToastShown { toast, .. } if toast.message == "net-gate-ok"
        )),
        "expected net-gate-ok toast, got {evts:?}"
    );
}
