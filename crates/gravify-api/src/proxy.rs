//! The proxy between gravify and the network. It is chosen before the first client is built and holds until the
//! program ends, as the settings page says with its restart button.

use crate::error::ApiError;
use crate::session::dpapi;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::{Client, ClientBuilder};
use std::path::Path;
use std::sync::{Arc, RwLock};
use std::time::Duration;
use url::Url;
use zeroize::Zeroizing;

/// Windows gives up on an address that does not answer only after a long time.
const PATIENCE: Duration = Duration::from_secs(20);
/// SOCKS5 has one byte for the length of each.
const LONGEST: usize = 255;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProxyKind {
    /// What Windows or the environment names.
    #[default]
    System,
    Direct,
    Http,
    Socks4,
    Socks5,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Proxy {
    pub kind: ProxyKind,
    pub host: String,
    pub port: Option<u16>,
    pub username: String,
    pub password: String,
}

impl std::fmt::Debug for Proxy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Proxy").field("kind", &self.kind).finish_non_exhaustive()
    }
}

impl Proxy {
    fn url(&self) -> Option<Url> {
        let scheme = match self.kind {
            ProxyKind::System | ProxyKind::Direct => return None,
            ProxyKind::Http => "http",
            ProxyKind::Socks4 => "socks4",
            // The proxy looks up the names.
            ProxyKind::Socks5 => "socks5h",
        };
        let port = self.port.filter(|p| *p != 0)?;
        let host = self.host.trim().trim_start_matches('[').trim_end_matches(']');
        let host = match host.parse::<std::net::Ipv6Addr>() {
            Ok(ip) => format!("[{ip}]"),
            Err(_) if host.contains(|c: char| !(c.is_alphanumeric() || matches!(c, '.' | '-' | '_'))) => return None,
            Err(_) => host.to_owned(),
        };
        // Read as http first: only then are foreign letters in the name turned into what a name server knows.
        let host = Url::parse(&format!("http://{host}")).ok()?.host_str().filter(|h| h.len() <= LONGEST)?.to_owned();
        let mut url = Url::parse(&format!("{scheme}://{host}:{port}")).ok()?;
        if self.kind != ProxyKind::Socks4 && !(self.username.is_empty() && self.password.is_empty()) {
            if self.username.len() > LONGEST || self.password.len() > LONGEST {
                return None;
            }
            url.set_username(&self.username).ok()?;
            url.set_password(Some(&self.password)).ok()?;
        }
        Some(url)
    }

    /// Settings that name no usable proxy lead nowhere. A direct connection would show the server the address that
    /// the listener wanted to keep from it.
    pub fn client(&self) -> ClientBuilder {
        let builder = Client::builder();
        match self.kind {
            ProxyKind::System => return builder,
            ProxyKind::Direct => return builder.no_proxy(),
            _ => {}
        }
        let proxy = self.url().and_then(|url| reqwest::Proxy::all(url).ok()).unwrap_or_else(|| {
            // Nothing can listen on port 0.
            reqwest::Proxy::all("http://127.0.0.1:0").expect("a fixed address")
        });
        let builder = builder.proxy(proxy).connect_timeout(PATIENCE);
        match self.kind {
            ProxyKind::Socks4 => builder.dns_resolver(Arc::new(OldAddresses)),
            _ => builder,
        }
    }
}

/// A SOCKS4 request holds an IPv4 address and nothing else.
struct OldAddresses;

impl Resolve for OldAddresses {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let found = tokio::net::lookup_host((name.as_str(), 0)).await?;
            let usable: Vec<_> = found.filter(std::net::SocketAddr::is_ipv4).collect();
            Ok(Box::new(usable.into_iter()) as Addrs)
        })
    }
}

static CHOSEN: RwLock<Option<Proxy>> = RwLock::new(None);

/// Clients that exist already keep the proxy they were built with.
pub fn choose(proxy: Proxy) {
    *CHOSEN.write().unwrap_or_else(|e| e.into_inner()) = Some(proxy);
}

pub fn chosen() -> Proxy {
    CHOSEN.read().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

/// The start of every HTTP client of the program.
pub fn client() -> ClientBuilder {
    chosen().client()
}

/// The password is kept apart from the other settings, readable only for this user of the system.
/// An empty one removes the file.
pub fn write_password(path: &Path, password: &str) -> Result<(), ApiError> {
    let failed = |e: std::io::Error| ApiError::SessionStorage(format!("the proxy password could not be kept: {e}"));
    if password.is_empty() {
        return match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(failed(e)),
            _ => Ok(()),
        };
    }
    let bytes = dpapi::encode_protected(&password)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(failed)?;
    }
    let partial = path.with_extension("tmp");
    std::fs::write(&partial, bytes).and_then(|()| std::fs::rename(&partial, path)).map_err(failed)
}

/// Without a readable password the proxy itself refuses the login.
pub fn read_password(path: &Path) -> Option<Zeroizing<String>> {
    dpapi::decode_protected(std::fs::read(path).ok()?).ok().map(Zeroizing::new)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn proxy(kind: ProxyKind, host: &str, port: u16) -> Proxy {
        Proxy { kind, host: host.into(), port: Some(port), username: "na me@x".into(), password: "p:a/s%4ß".into() }
    }

    fn get(proxy: &Proxy, url: &str) -> Result<String, reqwest::Error> {
        let client = proxy.client().timeout(Duration::from_secs(10)).build().unwrap();
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async { client.get(url).send().await?.text().await })
    }

    fn head(stream: &mut impl Read) -> String {
        let mut text = Vec::new();
        while !text.ends_with(b"\r\n\r\n") {
            let mut byte = [0];
            stream.read_exact(&mut byte).unwrap();
            text.push(byte[0]);
        }
        String::from_utf8(text).unwrap()
    }

    const ANSWER: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok";

    #[test]
    fn http_sends_the_whole_address_and_the_login() {
        let door = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = door.local_addr().unwrap().port();
        let seen = std::thread::spawn(move || {
            let (mut stream, _) = door.accept().unwrap();
            let seen = head(&mut stream);
            stream.write_all(ANSWER).unwrap();
            seen
        });
        assert_eq!(get(&proxy(ProxyKind::Http, " localhost ", port), "http://gravify.invalid/a").unwrap(), "ok");
        let seen = seen.join().unwrap();
        assert!(seen.starts_with("GET http://gravify.invalid/a HTTP/1.1\r\n"), "{seen}");
        use base64::Engine;
        let login = base64::engine::general_purpose::STANDARD.encode("na me@x:p:a/s%4ß");
        assert!(
            seen.to_lowercase().contains(&format!("proxy-authorization: basic {login}\r\n").to_lowercase()),
            "{seen}"
        );
    }

    #[test]
    fn socks5_logs_in_and_lets_the_proxy_look_up_the_name() {
        let door = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = door.local_addr().unwrap().port();
        let seen = std::thread::spawn(move || {
            let (mut s, _) = door.accept().unwrap();
            let take = |s: &mut std::net::TcpStream, n: usize| {
                let mut bytes = vec![0; n];
                s.read_exact(&mut bytes).unwrap();
                bytes
            };
            let ways = take(&mut s, 2)[1];
            assert!(take(&mut s, ways.into()).contains(&2));
            s.write_all(&[5, 2]).unwrap();
            let n = take(&mut s, 2)[1];
            let name = String::from_utf8(take(&mut s, n.into())).unwrap();
            let n = take(&mut s, 1)[0];
            let password = String::from_utf8(take(&mut s, n.into())).unwrap();
            s.write_all(&[1, 0]).unwrap();
            let kind = take(&mut s, 4)[3];
            let n = take(&mut s, 1)[0];
            let host = String::from_utf8(take(&mut s, n.into())).unwrap();
            take(&mut s, 2);
            s.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).unwrap();
            head(&mut s);
            s.write_all(ANSWER).unwrap();
            (name, password, kind, host)
        });
        assert_eq!(get(&proxy(ProxyKind::Socks5, "127.0.0.1", port), "http://gravify.invalid/").unwrap(), "ok");
        assert_eq!(seen.join().unwrap(), ("na me@x".into(), "p:a/s%4ß".into(), 3, "gravify.invalid".into()));
    }

    #[test]
    fn socks4_gets_an_old_address_and_no_login() {
        let door = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = door.local_addr().unwrap().port();
        let seen = std::thread::spawn(move || {
            let (mut s, _) = door.accept().unwrap();
            let mut bytes = [0; 9];
            s.read_exact(&mut bytes).unwrap();
            s.write_all(&[0, 90, 0, 0, 0, 0, 0, 0]).unwrap();
            head(&mut s);
            s.write_all(ANSWER).unwrap();
            bytes
        });
        assert_eq!(get(&proxy(ProxyKind::Socks4, "127.0.0.1", port), "http://localhost:80/").unwrap(), "ok");
        assert_eq!(seen.join().unwrap(), [4, 1, 0, 80, 127, 0, 0, 1, 0], "no name and no password in it");
    }

    #[test]
    fn settings_without_a_usable_proxy_do_not_connect_directly() {
        let door = TcpListener::bind("127.0.0.1:0").unwrap();
        door.set_nonblocking(true).unwrap();
        let url = format!("http://{}/", door.local_addr().unwrap());
        let long = "x".repeat(300);
        for bad in [
            Proxy { kind: ProxyKind::Http, ..Default::default() },
            Proxy { port: None, ..proxy(ProxyKind::Socks5, "localhost", 1) },
            proxy(ProxyKind::Socks4, "localhost", 0),
            proxy(ProxyKind::Http, "a@b", 80),
            proxy(ProxyKind::Http, "a/b?c", 80),
            Proxy { username: long, ..proxy(ProxyKind::Socks5, "localhost", 80) },
        ] {
            assert!(get(&bad, &url).is_err(), "{bad:?}");
        }
        assert!(door.accept().is_err(), "somebody came directly");
    }

    #[test]
    fn the_password_is_not_in_logs() {
        let shown = format!("{:?}", proxy(ProxyKind::Http, "secret-host", 1));
        assert!(!shown.contains("secret-host") && !shown.contains("p:a") && !shown.contains("na me"));
    }

    /// Elsewhere this would need the keyring of the user.
    #[cfg(windows)]
    #[test]
    fn the_password_is_unreadable_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("new").join("proxy-password.json");
        assert!(read_password(&path).is_none());
        write_password(&path, "first").unwrap();
        write_password(&path, "p:a/s%4ß").unwrap();
        assert_eq!(read_password(&path).unwrap().as_str(), "p:a/s%4ß");
        assert!(!String::from_utf8(std::fs::read(&path).unwrap()).unwrap().contains("p:a"));
        write_password(&path, "").unwrap();
        write_password(&path, "").unwrap();
        assert!(!path.exists());
    }
}
