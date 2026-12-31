//! Isolated HTTPS transport. SafeFetcher checks the URL, headers and permission first.
use gravify_ext::{HttpFetchError as Error, HttpFetcher, HttpMethod, HttpRequest, HttpResponse};
use reqwest::{
    dns::{Name, Resolve, Resolving},
    Method,
};
use std::{net::SocketAddr, sync::Arc, time::Duration};

/// The platform resolver can outlive a request. Cap both outstanding lookups and the wait.
pub(super) struct BoundedDns;

impl gravify_ext::DnsResolver for BoundedDns {
    fn resolve(&self, host: &str) -> Result<Vec<std::net::IpAddr>, Error> {
        use std::sync::{
            atomic::{AtomicUsize, Ordering},
            mpsc::sync_channel,
        };
        static ACTIVE: AtomicUsize = AtomicUsize::new(0);
        struct Permit;
        impl Drop for Permit {
            fn drop(&mut self) {
                ACTIVE.fetch_sub(1, Ordering::Relaxed);
            }
        }
        ACTIVE
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| (n < 4).then_some(n + 1))
            .map_err(|_| Error::Unavailable)?;
        let permit = Permit;
        let (tx, rx) = sync_channel(1);
        let host = host.to_owned();
        std::thread::Builder::new()
            .name("extension DNS".into())
            .spawn(move || {
                let _permit = permit;
                let _ = tx.send(gravify_ext::SystemDnsResolver.resolve(&host));
            })
            .map_err(|_| Error::Unavailable)?;
        rx.recv_timeout(Duration::from_secs(3)).map_err(|_| Error::Timeout)?
    }
}

struct Pins {
    host: String,
    addrs: Vec<SocketAddr>,
}

impl Resolve for Pins {
    fn resolve(&self, name: Name) -> Resolving {
        let ok = self.host == name.as_str() && !self.addrs.is_empty();
        let iter = self.addrs.clone().into_iter();
        Box::pin(async move {
            if !ok {
                return Err("unverified destination".into());
            }
            Ok(Box::new(iter) as reqwest::dns::Addrs)
        })
    }
}

fn transport(e: reqwest::Error) -> Error {
    if e.is_timeout() {
        Error::Timeout
    } else {
        Error::Transport("HTTPS request failed".into())
    }
}

fn append(body: &mut Vec<u8>, chunk: &[u8], max: usize) -> Result<(), Error> {
    if chunk.len() > max.saturating_sub(body.len()) {
        return Err(Error::ResponseTooLarge);
    }
    body.extend_from_slice(chunk);
    Ok(())
}

async fn send(r: &HttpRequest) -> Result<HttpResponse, Error> {
    let pins = Pins { host: r.host().into(), addrs: r.pinned_addrs().iter().map(|a| a.addr()).collect() };
    if pins.addrs.is_empty() {
        return Err(Error::Blocked("no verified address".into()));
    }
    // One client per request: no connection pool, cookie jar, session headers or proxy.
    let client = reqwest::Client::builder()
        .https_only(true)
        .http1_only()
        .no_proxy()
        .no_gzip()
        .no_brotli()
        .no_deflate()
        .no_zstd()
        .dns_resolver(Arc::new(pins))
        .redirect(reqwest::redirect::Policy::none())
        .timeout(r.timeout())
        .build()
        .map_err(transport)?;
    let method = match r.method() {
        HttpMethod::Get => Method::GET,
        HttpMethod::Post => Method::POST,
        HttpMethod::Put => Method::PUT,
        HttpMethod::Patch => Method::PATCH,
        HttpMethod::Delete => Method::DELETE,
        HttpMethod::Head => Method::HEAD,
    };
    let mut req = client.request(method, r.url_str());
    for (name, value) in r.headers() {
        req = req.header(name, value);
    }
    if let Some(body) = r.body() {
        req = req.body(body.to_vec());
    }
    let mut response = req.send().await.map_err(transport)?;
    let peer = r
        .pinned_addrs()
        .iter()
        .find(|a| Some(a.addr()) == response.remote_addr())
        .ok_or_else(|| Error::Blocked("unexpected HTTPS peer".into()))?
        .ip();
    // Reject here so the outer SafeFetcher cannot follow a Location either.
    if response.status().is_redirection() {
        return Err(Error::Blocked("redirects disabled".into()));
    }
    let mut result = HttpResponse {
        status: response.status().as_u16(),
        peer_ip: peer,
        final_url: Some(response.url().to_string()),
        headers: Default::default(),
        body: Vec::new(),
    };
    for (k, v) in response.headers() {
        if k != reqwest::header::SET_COOKIE {
            if let Ok(value) = v.to_str() {
                result.headers.insert(k.to_string(), value.into());
            }
        }
    }
    while let Some(chunk) = response.chunk().await.map_err(transport)? {
        append(&mut result.body, &chunk, r.max_response_bytes())?;
    }
    Ok(result)
}

pub struct Https;

impl HttpFetcher for Https {
    /// The address of the server is looked up and checked here, which a proxy would do itself. Around a proxy that
    /// the listener has set there is no way, not even for the name.
    fn is_disabled(&self) -> bool {
        use gravify_api::proxy::{chosen, ProxyKind};
        !matches!(chosen().kind, ProxyKind::System | ProxyKind::Direct)
    }

    fn fetch(&self, r: &HttpRequest) -> Result<HttpResponse, Error> {
        if r.is_cancelled() {
            return Err(Error::Blocked("cancelled".into()));
        }
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|_| Error::Unavailable)?;
        rt.block_on(async {
            tokio::select!{
                reply=tokio::time::timeout(r.timeout(),send(r))=>reply.map_err(|_|Error::Timeout)?,
                _=async {while !r.is_cancelled(){tokio::time::sleep(Duration::from_millis(20)).await;}}=>Err(Error::Blocked("cancelled".into())),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn resolver_has_no_fallback_and_size_is_checked_before_copy() {
        let pin = "93.184.216.34:443".parse().unwrap();
        let dns = Pins { host: "example.org".into(), addrs: vec![pin] };
        assert_eq!(dns.resolve("example.org".parse().unwrap()).await.unwrap().collect::<Vec<_>>(), [pin]);
        assert!(dns.resolve("example.com".parse().unwrap()).await.is_err());
        let mut body = vec![];
        append(&mut body, b"abc", 3).unwrap();
        assert!(append(&mut body, b"d", 3).is_err());
        assert_eq!(body, b"abc");
    }
}
