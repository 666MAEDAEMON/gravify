//! Requests without an answer do not keep the places at the gate from the page that is opened next.

#[path = "../../gravify-api/tests/common/wire.rs"]
mod wire;

use gravify_api::transport::{AuthMode, LiveConfig, LiveTransport, TransportRequest};
use gravify_runtime::{Runtime, RuntimeConfig};
use std::sync::Arc;
use std::time::Duration;
use wire::Wire;

#[test]
fn writes_without_an_answer_let_the_next_page_through() {
    let own = tokio::runtime::Runtime::new().unwrap();
    let wire = own.block_on(Wire::start());
    let live = LiveConfig {
        client_token_url: None,
        // Whatever waits for this one hangs.
        request_timeout: Duration::from_secs(3600),
        silence: Duration::from_millis(400),
        http2_without_tls: true,
        ..LiveConfig::default()
    };
    let dir = tempfile::tempdir().unwrap();
    let mut config = RuntimeConfig::custom(Arc::new(LiveTransport::new(live, None).unwrap()), true);
    config.endpoints.api_partner_base = wire.url.clone();
    config.endpoints.spclient_base = wire.url.clone();
    config.settings_path = dir.path().join("settings.json");
    config.pictures.cache_dir = dir.path().join("pictures");
    let places = config.max_parallel_per_host;
    let app = Runtime::start(config, || ()).unwrap();
    let transport = app.client().transport().clone();
    let read = |path: &str| TransportRequest::get(format!("{}/{path}", wire.url)).with_auth(AuthMode::None);

    app.handle().block_on(async {
        transport.send(read("warm")).await.unwrap();
        wire.fall_silent();
        let writes: Vec<_> = (0..places)
            .map(|n| {
                let to = format!("{}/write/{n}", wire.url);
                let write = TransportRequest::post_proto(to, Vec::new()).with_auth(AuthMode::None);
                let transport = transport.clone();
                tokio::spawn(async move { transport.send(write).await.map(drop) })
            })
            .collect();
        wire.until_seen("write/", places).await;
        for page in 0..places * 2 {
            let answer = tokio::time::timeout(Duration::from_secs(60), transport.send(read(&format!("page/{page}"))));
            assert_eq!(answer.await.expect("the page waits for the writes").unwrap().status, 200);
        }
        assert_eq!(wire.count("write/"), places, "a write arrived twice");
        for write in writes {
            assert!(!write.is_finished(), "nobody knows what became of it");
            write.abort();
        }
    });
}
