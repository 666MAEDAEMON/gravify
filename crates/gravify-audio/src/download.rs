//! A file from the first byte to the last, in one request as long as the connection holds. For songs of the service,
//! whose bytes can only be used in order. `stream.rs` loads what can be read from any place.

use crate::line::{Addresses, Line};
use std::future::Future;

pub use crate::line::Http;

/// A fast connection hands over far more at once.
const PART: usize = 64 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The server wants to be left alone, for as long as this value of `Retry-After` says.
    Busy(Option<String>),
    Status(u16),
    /// The answer is not the part of the file that was asked for.
    WrongPart,
    Broken(String),
    NoAddress,
}

/// Gives the file to `give`, piece by piece, until it says that nobody wants it any more. The next piece is not read
/// before that one is taken. After a failure it goes on where it was, with the next address. See `line.rs` for how often
/// and for how long.
pub async fn download<F, T>(http: &Http, urls: &[String], mut give: F) -> Result<(), Failure>
where
    F: FnMut(Vec<u8>) -> T,
    T: Future<Output = bool>,
{
    if urls.is_empty() {
        return Err(Failure::NoAddress);
    }
    let mut line = Line::new(Addresses { http, urls });
    while let Some(bytes) = line.next().await? {
        if bytes.len() <= PART {
            if !give(bytes).await {
                return Ok(());
            }
            continue;
        }
        for part in bytes.chunks(PART) {
            if !give(part.to_vec()).await {
                return Ok(());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::Client;
    use std::io::{BufRead, BufReader, Write};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    type Asked = Arc<Mutex<Vec<String>>>;

    /// Answers each connection with the next head, and with as much of `body` from the wanted place as is said.
    fn server(answers: Vec<(&'static str, usize)>, body: Vec<u8>) -> (String, Asked) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let asked = Asked::default();
        let seen = asked.clone();
        std::thread::spawn(move || {
            for (head, most) in answers {
                let stream = listener.accept().unwrap().0;
                let lines = BufReader::new(&stream).lines().map_while(Result::ok);
                let lines: Vec<String> = lines.take_while(|l| !l.is_empty()).collect();
                assert!(lines.contains(&"accept-encoding: identity".to_owned()), "{lines:?}");
                let at = lines.iter().find_map(|l| l.strip_prefix("range: bytes=")?.strip_suffix('-')).unwrap();
                let path = lines[0].split(' ').nth(1).unwrap();
                seen.lock().unwrap().push(format!("{path} {at}"));
                let rest = &body[at.parse::<usize>().unwrap()..];
                let head = head.replace("{at}", at).replace("{rest}", &rest.len().to_string());
                let _ = write!(&stream, "HTTP/1.1 {head}\r\nconnection: close\r\n\r\n");
                let _ = (&stream).write_all(&rest[..most.min(rest.len())]);
                // WSL 1 forgets to tell of an end that comes together with the last bytes.
                std::thread::sleep(Duration::from_millis(50));
            }
        });
        (url, asked)
    }

    const PARTIAL: &str = "206 x\r\ncontent-range: bytes {at}-9/10\r\ncontent-length: {rest}";

    async fn get(
        answers: Vec<(&'static str, usize)>,
        body: &[u8],
        paths: &[&str],
    ) -> (Result<(), Failure>, Vec<u8>, Vec<String>) {
        let (url, asked) = server(answers, body.to_vec());
        let urls: Vec<String> = paths.iter().map(|p| format!("{url}/{p}")).collect();
        let http = Client::builder().no_proxy().build().unwrap().into();
        let mut got = Vec::new();
        let end = download(&http, &urls, |part| {
            assert!(part.len() <= PART);
            got.extend(part);
            std::future::ready(true)
        });
        let end = end.await;
        let asked = asked.lock().unwrap().clone();
        (end, got, asked)
    }

    #[tokio::test]
    async fn it_goes_on_where_it_stopped_with_the_next_address() {
        // 251 is a prime number, so no two places that could be mixed up look the same.
        let body: Vec<u8> = (0..=250).cycle().take(300_000).collect();
        let answers = vec![(PARTIAL, 120_000), ("500 x\r\ncontent-length: 0", 0), (PARTIAL, usize::MAX)];
        let (end, got, asked) = get(answers, &body, &["a", "b"]).await;
        assert_eq!((end, got == body), (Ok(()), true));
        assert_eq!(asked, ["/a 0", "/b 120000", "/a 120000"]);
    }

    #[tokio::test]
    async fn it_gives_up_after_three_more_tries_and_at_once_when_it_has_to_wait() {
        let gone = ("403 x\r\ncontent-length: 0", 0);
        let (end, _, asked) = get(vec![gone; 9], &[0; 10], &["a", "b"]).await;
        assert_eq!((end, asked.len()), (Err(Failure::Status(403)), 5));
        let busy = ("429 x\r\nretry-after: 90\r\ncontent-length: 0", 0);
        let (end, _, asked) = get(vec![gone, busy, gone], &[0; 10], &["a", "b"]).await;
        assert_eq!((end, asked.len()), (Err(Failure::Busy(Some("90".into()))), 2));
        let none = download(&Client::new().into(), &[], |_| std::future::ready(true)).await;
        assert_eq!(none, Err(Failure::NoAddress));
    }

    /// Such an end looks like that of a whole file, which would stay in the cache.
    #[tokio::test]
    async fn a_file_that_ends_too_early_is_not_taken_for_whole() {
        const NO_LENGTH: &str = "206 x\r\ncontent-range: bytes {at}-9/10";
        let (end, got, asked) = get(vec![(NO_LENGTH, 4), (NO_LENGTH, 6)], &[7; 10], &["a"]).await;
        assert_eq!((end, got.len(), asked), (Ok(()), 10, vec!["/a 0".to_owned(), "/a 4".into()]));
        let unknown = "206 x\r\ncontent-range: bytes {at}-9/*";
        assert_eq!(get(vec![(unknown, 10)], &[7; 10], &["a"]).await.0, Ok(()));
    }

    /// The length is known from the first answer, also when a later one leaves it open and just hangs up.
    #[tokio::test]
    async fn a_file_is_as_long_as_the_first_answer_said() {
        const UNKNOWN: &str = "206 x\r\ncontent-range: bytes {at}-9/*";
        let (end, got, asked) =
            get(vec![(PARTIAL, 4), (UNKNOWN, 3), (UNKNOWN, 0), (UNKNOWN, 0)], &[7; 10], &["a"]).await;
        assert!(matches!(end, Err(Failure::Broken(_))), "{end:?} after {} bytes, {asked:?}", got.len());
        let answers = vec![(PARTIAL, 4), (UNKNOWN, 3), (UNKNOWN, 0), (UNKNOWN, 3)];
        let (end, got, asked) = get(answers, &[7; 10], &["a"]).await;
        assert_eq!((end, got.len(), asked), (Ok(()), 10, ["/a 0", "/a 4", "/a 7", "/a 7"].map(String::from).into()));
    }

    #[tokio::test]
    async fn an_answer_about_a_file_of_another_length_is_not_taken() {
        const OTHER: &str = "206 x\r\ncontent-range: bytes {at}-10/11\r\ncontent-length: {rest}";
        let (end, got, asked) = get(vec![(PARTIAL, 4), (OTHER, 6), (PARTIAL, 6)], &[7; 10], &["a"]).await;
        assert_eq!((end, got.len(), asked), (Ok(()), 10, ["/a 0", "/a 4", "/a 4"].map(String::from).into()));
        let (end, got, _) = get(vec![(PARTIAL, 4), (OTHER, 6), (OTHER, 6), (OTHER, 6)], &[7; 10], &["a"]).await;
        assert_eq!((end, got.len()), (Err(Failure::WrongPart), 4));
    }

    #[tokio::test]
    async fn an_error_does_not_show_the_address() {
        let door = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let urls = [format!("http://{}/file?signature=secret", door.local_addr().unwrap())];
        drop(door);
        let http = Client::builder().no_proxy().build().unwrap().into();
        let end = download(&http, &urls, |_| std::future::ready(true)).await;
        let Err(Failure::Broken(why)) = end else { panic!("{end:?}") };
        assert!(!why.contains("secret") && !why.contains("127.0.0.1"), "{why}");
    }

    #[tokio::test]
    async fn another_part_than_the_wanted_one_is_not_taken() {
        let whole = "200 x\r\ncontent-length: {rest}";
        let (end, got, _) = get(vec![(whole, usize::MAX)], &[7; 10], &["a"]).await;
        assert_eq!((end, got), (Ok(()), vec![7; 10]), "a server that knows no parts sends all of it");
        let shifted = "206 x\r\ncontent-range: bytes 1-9/10\r\ncontent-length: {rest}";
        let answers = vec![(PARTIAL, 4), (shifted, usize::MAX), (PARTIAL, usize::MAX)];
        let (end, got, asked) = get(answers, &[7; 10], &["a"]).await;
        assert_eq!((end, got.len(), asked.len()), (Ok(()), 10, 3));
    }

    #[tokio::test]
    async fn it_ends_when_nobody_wants_it() {
        let (url, _) = server(vec![(PARTIAL, usize::MAX)], vec![0; PART * 4]);
        let (http, urls, mut parts) = (Client::builder().no_proxy().build().unwrap().into(), [url], 0);
        let end = download(&http, &urls, |_| {
            parts += 1;
            std::future::ready(false)
        });
        assert_eq!(end.await, Ok(()));
        assert_eq!(parts, 1);
    }
}
