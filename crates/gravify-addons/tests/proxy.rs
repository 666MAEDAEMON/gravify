//! Extensions do not go around the proxy of the settings. Alone in its file, because the choice holds for the whole
//! process.

use gravify_addons::network::Https;
use gravify_api::proxy::{choose, Proxy, ProxyKind};
use gravify_ext::HttpFetcher;

#[test]
fn a_chosen_proxy_closes_the_network_for_extensions() {
    assert!(!Https.is_disabled());
    for kind in [ProxyKind::Http, ProxyKind::Socks4, ProxyKind::Socks5] {
        // Without a host as well: then nothing may connect at all.
        choose(Proxy { kind, ..Proxy::default() });
        assert!(Https.is_disabled(), "{kind:?}");
    }
    choose(Proxy { kind: ProxyKind::Direct, ..Proxy::default() });
    assert!(!Https.is_disabled());
}
