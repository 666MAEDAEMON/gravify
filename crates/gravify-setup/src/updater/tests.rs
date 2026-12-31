//! A server on this computer plays GitHub.

use super::*;
use crate::package::tests::{made as signed, public};
use crate::version::Channel::{Nightly, Stable};
use ring::digest::{digest, SHA256};
use std::io::{BufRead, BufReader, Read};
use std::net::{TcpListener, TcpStream};

const PLATFORM: &str = "windows-x86_64";
const SOON: Duration = Duration::from_secs(20);

/// What the server does with a download.
#[derive(Clone, Copy, PartialEq)]
enum How {
    Whole,
    /// Ends the connection after half of it, once.
    Half,
    /// Changes a byte.
    Damaged,
    /// Sends some bytes and then nothing more.
    Hangs,
    /// Sends the reader somewhere else.
    Away,
    /// Sends another list than it has named, once.
    OtherList,
}

struct Web {
    address: String,
    asked: Arc<Mutex<Vec<String>>>,
}

#[derive(Clone)]
struct Made {
    version: String,
    file: Vec<u8>,
    feed: Vec<u8>,
}

#[derive(Clone)]
struct Offer {
    stable: Option<Made>,
    nightly: Option<Made>,
    how: How,
    /// The status of every answer about releases.
    refuses: Option<u16>,
}

impl Offer {
    fn stable(version: &str) -> Self {
        Self { stable: Some(made(version, 1)), nightly: None, how: How::Whole, refuses: None }
    }
}

fn program(version: &str) -> Vec<u8> {
    format!("gravify {version} ").repeat(20_000).into_bytes()
}

fn made(version: &str, seed: u8) -> Made {
    let (file, feed) = signed(&program(version), version, PLATFORM, seed);
    Made { version: version.into(), file, feed }
}

fn signed_file(version: &str) -> Vec<u8> {
    made(version, 1).file
}

fn say(to: &mut TcpStream, status: &str, headers: &str, length: usize, body: &[u8]) {
    let _ = write!(to, "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {length}\r\n{headers}\r\n");
    let _ = to.write_all(body);
}

fn serve(mut to: TcpStream, address: &str, offer: &Offer, asked: &Mutex<Vec<String>>) {
    let mut lines = BufReader::new(to.try_clone().unwrap()).lines().map_while(Result::ok).take_while(|l| !l.is_empty());
    let Some(first) = lines.next() else { return };
    let path = first.split(' ').nth(1).unwrap_or_default().to_owned();
    let headers: Vec<String> = lines.map(|l| l.to_lowercase()).collect();
    let header = |name: &str| headers.iter().find_map(|h| h.strip_prefix(name)).map(|v| v.trim().to_owned());
    let from: usize = header("range: bytes=").and_then(|r| r.trim_end_matches('-').parse().ok()).unwrap_or(0);
    let again = {
        let mut asked = asked.lock().unwrap();
        asked.push(if from > 0 { format!("{path} from {from}") } else { path.clone() });
        asked.iter().filter(|a| a.starts_with(&path)).count() > 1
    };
    let (channel, found) = match path.as_str() {
        "/latest" => ("stable", &offer.stable),
        "/tags/nightly" => ("nightly", &offer.nightly),
        "/stable.zip" => ("file", &offer.stable),
        "/stable.json" => ("feed", &offer.stable),
        "/nightly.json" => ("feed", &offer.nightly),
        _ => ("file", &offer.nightly),
    };
    let Some(Made { version, file: bytes, feed }) = found else { return say(&mut to, "404 Not Found", "", 0, b"") };
    if channel == "feed" {
        if offer.how == How::OtherList && !again {
            return say(&mut to, "200 OK", "", 2, b"{}");
        }
        return say(&mut to, "200 OK", "", feed.len(), feed);
    }
    if channel != "file" {
        if let Some(status) = offer.refuses {
            return say(&mut to, &format!("{status} No"), "", 0, b"");
        }
        let tag = format!("\"{version}\"");
        if header("if-none-match:").is_some_and(|t| t == tag) {
            return say(&mut to, "304 Not Modified", "", 0, b"");
        }
        let asset = |name: &str, bytes: &[u8], end: &str| {
            let sha256 = hex::write(digest(&SHA256, bytes).as_ref());
            serde_json::json!({"name": name, "size": bytes.len(), "digest": format!("sha256:{sha256}"),
                "browser_download_url": format!("{address}{channel}.{end}")})
        };
        let nightly = channel == "nightly";
        let answer = serde_json::json!({
            "tag_name": if nightly { "nightly".into() } else { format!("v{version}") }, "name": format!("gravify {version}"),
            "html_url": format!("{address}page"), "prerelease": nightly,
            "assets": [asset("gravify-portable.zip", bytes, "zip"), asset("feed.json", feed, "json")]
        });
        let body = answer.to_string().into_bytes();
        return say(&mut to, "200 OK", &format!("ETag: {tag}\r\n"), body.len(), &body);
    }
    let mut bytes = bytes[from..].to_vec();
    let (status, range) = match from {
        0 => ("200 OK", String::new()),
        n => ("206 Partial Content", format!("Content-Range: bytes {n}-{}/*\r\n", n + bytes.len() - 1)),
    };
    let (length, half) = (bytes.len(), bytes.len() / 2);
    match offer.how {
        How::Half if !again => bytes.truncate(half),
        How::Damaged => bytes[half] ^= 1,
        How::Away => {
            return say(&mut to, "302 Found", "Location: http://127.0.0.2:9/a\r\n", 0, b"");
        }
        How::Hangs => {
            say(&mut to, status, &range, length, &bytes[..half]);
            // Until the other side has given up.
            let _ = to.read(&mut [0]);
            return;
        }
        _ => {}
    }
    say(&mut to, status, &range, length, &bytes);
}

impl Web {
    fn new(offer: Offer) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/", listener.local_addr().unwrap());
        let asked: Arc<Mutex<Vec<String>>> = Arc::default();
        let (here, seen) = (address.clone(), asked.clone());
        std::thread::spawn(move || {
            for to in listener.incoming().flatten() {
                let (here, offer, seen) = (here.clone(), offer.clone(), seen.clone());
                std::thread::spawn(move || serve(to, &here, &offer, &seen));
            }
        });
        Self { address, asked }
    }

    fn downloads(&self) -> usize {
        self.asked.lock().unwrap().iter().filter(|a| a.contains(".zip")).count()
    }
}

struct Pc(tempfile::TempDir);

impl Pc {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("gravify.exe"), "old").unwrap();
        Self(dir)
    }

    fn setup(&self, web: &Web, current: &str, channel: Channel) -> Setup {
        Setup {
            exe: self.0.path().join("gravify.exe"),
            folder: Folder::new(self.0.path().join("update")),
            current: Version::parse(current).unwrap(),
            platform: Some(PLATFORM),
            source: Source::local(&web.address).unwrap(),
            key: public(1),
            channel,
            automatic: true,
            patience: Patience { connect: Duration::from_secs(10), silence: Duration::from_secs(10) },
            client: || Client::builder().no_proxy(),
        }
    }

    /// Runs until the updater has nothing more to do.
    fn run(&self, web: &Web, current: &str, channel: Channel) -> Phase {
        settled(&Updater::start(self.setup(web, current, channel)).unwrap())
    }

    /// Nothing but the program and the folder.
    fn is_clean(&self) -> bool {
        fs::read_dir(self.0.path()).unwrap().count() == 2
    }
}

fn wait(updater: &Updater, until: impl Fn(&Status) -> bool) -> Phase {
    let since = Instant::now();
    loop {
        let status = updater.status();
        if until(&status) {
            return status.phase;
        }
        assert!(since.elapsed() < SOON, "{status:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn settled(updater: &Updater) -> Phase {
    wait(updater, |s| match s.phase {
        Phase::Looking | Phase::Loading { .. } => false,
        Phase::Current => s.checked.is_some(),
        _ => true,
    })
}

fn ready(version: &str) -> Phase {
    Phase::Ready(Version::parse(version).unwrap())
}

#[test]
fn a_newer_version_is_loaded_checked_and_ready_for_the_next_start() {
    let (web, pc) = (Web::new(Offer::stable("0.2.0")), Pc::new());
    assert_eq!(pc.setup(&web, "0.1.0", Stable).at_start(), AtStart::Open, "nothing is known yet");
    assert_eq!(pc.run(&web, "0.1.0", Stable), ready("0.2.0"));
    let AtStart::Swap(found) = pc.setup(&web, "0.1.0", Stable).at_start() else { panic!("the next start uses it") };
    assert_eq!(fs::read(found.program).unwrap(), program("0.2.0"));
    assert_eq!(fs::read(pc.0.path().join("gravify.exe")).unwrap(), b"old", "nothing is replaced while it runs");
    assert_eq!(pc.run(&web, "0.1.0", Stable), ready("0.2.0"));
    assert_eq!(web.downloads(), 1, "it is not loaded again");
    assert_eq!(
        pc.setup(&web, "0.2.0", Stable).at_start(),
        AtStart::Open,
        "the new version does not start itself again"
    );
}

#[test]
fn the_same_and_an_older_version_are_left_alone() {
    for current in ["0.2.0", "0.3.0"] {
        let (web, pc) = (Web::new(Offer::stable("0.2.0")), Pc::new());
        assert_eq!(pc.run(&web, current, Stable), Phase::Current);
        assert_eq!((web.downloads(), pc.is_clean()), (0, true));
    }
}

#[test]
fn another_channel_brings_what_it_offers_at_once() {
    let nightly = Some(made("0.2.0-nightly.5", 1));
    let (web, pc) = (Web::new(Offer { nightly, ..Offer::stable("0.2.0") }), Pc::new());
    let updater = Updater::start(pc.setup(&web, "0.2.0", Stable)).unwrap();
    assert_eq!(settled(&updater), Phase::Current);
    updater.follow(Nightly, true);
    let is = |phase: Phase| move |s: &Status| s.phase == phase;
    wait(&updater, is(ready("0.2.0-nightly.5")));
    updater.follow(Stable, true);
    wait(&updater, is(Phase::Current));
    drop(updater);
    assert_eq!(pc.setup(&web, "0.2.0", Stable).at_start(), AtStart::Open, "the other channel's program is gone");
    assert_eq!(pc.run(&web, "0.2.0-nightly.5", Stable), ready("0.2.0"), "and back again");
}

#[test]
fn a_download_that_breaks_off_goes_on_where_it_was() {
    let (web, pc) = (Web::new(Offer { how: How::Half, ..Offer::stable("0.2.0") }), Pc::new());
    assert_eq!(pc.run(&web, "0.1.0", Stable), Phase::Trouble(Trouble::Offline));
    assert_eq!(pc.setup(&web, "0.1.0", Stable).at_start(), AtStart::Load(Version::parse("0.2.0").unwrap()));
    assert_eq!(pc.run(&web, "0.1.0", Stable), ready("0.2.0"));
    assert!(web.asked.lock().unwrap().iter().any(|a| a.contains(" from ")));
}

#[test]
fn damaged_and_badly_signed_files_are_deleted() {
    let signed = |seed| Offer { stable: Some(made("0.2.0", seed)), ..Offer::stable("0.2.0") };
    // The right key, but it is another version than the release says.
    let other = Offer { stable: Some(Made { version: "0.3.0".into(), ..made("0.2.0", 1) }), ..Offer::stable("0.2.0") };
    // A list of ours that is about another file.
    let mixed = Made { feed: made("0.2.0", 1).feed, file: signed_file("0.2.1"), version: "0.2.0".into() };
    let mixed = Offer { stable: Some(mixed), ..Offer::stable("0.2.0") };
    for offer in [Offer { how: How::Damaged, ..signed(1) }, signed(2), other, mixed] {
        let (web, pc) = (Web::new(offer), Pc::new());
        assert_eq!(pc.run(&web, "0.1.0", Stable), Phase::Trouble(Trouble::Damaged));
        assert!(pc.is_clean());
        let left: Vec<_> = fs::read_dir(pc.0.path().join("update")).unwrap().flatten().map(|f| f.file_name()).collect();
        assert_eq!(left, ["state.json"]);
    }
}

#[test]
fn a_file_that_is_not_ours_is_never_loaded_and_its_list_only_once() {
    let web = Web::new(Offer { stable: Some(made("0.2.0", 2)), ..Offer::stable("0.2.0") });
    let pc = Pc::new();
    for _ in 0..3 {
        assert_eq!(pc.run(&web, "0.1.0", Stable), Phase::Trouble(Trouble::Damaged));
        let lists = web.asked.lock().unwrap().iter().filter(|a| a.contains(".json")).count();
        assert_eq!((web.downloads(), lists), (0, 1));
        assert_eq!(pc.setup(&web, "0.1.0", Stable).at_start(), AtStart::Open);
    }
}

#[test]
fn a_list_that_was_wrong_does_not_stand_in_the_way_of_the_right_one() {
    let right = made("0.2.0", 1);
    let list =
        |feed: &[u8]| Offer { stable: Some(Made { feed: feed.into(), ..right.clone() }), ..Offer::stable("0.2.0") };
    // Uploaded before this platform had a file, signed with something else, not a list at all.
    let without = br#"{"version":"0.2.0","platforms":{}}"#;
    for wrong in [&without[..], &made("0.2.0", 2).feed, b"{"] {
        let (web, pc) = (Web::new(list(wrong)), Pc::new());
        assert_eq!(pc.run(&web, "0.1.0", Stable), Phase::Trouble(Trouble::Damaged));
        assert_eq!(pc.setup(&web, "0.1.0", Stable).at_start(), AtStart::Open);
        // The file is the same.
        assert_eq!(pc.run(&Web::new(list(&right.feed)), "0.1.0", Stable), ready("0.2.0"));
    }
    // Exchanged after GitHub had named the one before.
    let (web, pc) = (Web::new(Offer { how: How::OtherList, ..list(&right.feed) }), Pc::new());
    assert_eq!(pc.run(&web, "0.1.0", Stable), Phase::Trouble(Trouble::Damaged));
    assert_eq!(pc.run(&web, "0.1.0", Stable), ready("0.2.0"), "the next look finds it");
}

#[test]
fn an_answer_that_was_kept_for_another_platform_or_by_an_older_version_is_asked_for_again() {
    let (web, pc) = (Web::new(Offer::stable("0.2.0")), Pc::new());
    let changes: [fn(&mut Seen); 2] = [
        |s| s.platform = Some("linux-x86_64".into()),
        |s| {
            s.platform = None;
            let release = s.release.as_mut().unwrap();
            (release.file, release.feed) = (None, None);
        },
    ];
    for change in changes {
        pc.run(&web, "0.2.0", Stable);
        let setup = pc.setup(&web, "0.1.0", Stable);
        setup.folder.change(|s| change(s.seen.as_mut().unwrap())).unwrap();
        assert_eq!(setup.at_start(), AtStart::Open);
        assert_eq!(pc.run(&web, "0.1.0", Stable), ready("0.2.0"));
        setup.folder.unstage(&setup.exe);
    }
}

#[test]
fn a_server_that_hangs_or_leads_away_is_given_up() {
    // Only here: a server of the other tests may be this late on a busy computer.
    let run = |web: &Web, pc: &Pc| {
        let mut setup = pc.setup(web, "0.1.0", Stable);
        setup.patience.silence = Duration::from_millis(400);
        settled(&Updater::start(setup).unwrap())
    };
    for how in [How::Hangs, How::Away] {
        let (web, pc) = (Web::new(Offer { how, ..Offer::stable("0.2.0") }), Pc::new());
        assert_eq!(run(&web, &pc), Phase::Trouble(Trouble::Offline));
    }
    // Nobody answers at all.
    let silent = TcpListener::bind("127.0.0.1:0").unwrap();
    let web = Web { address: format!("http://{}/", silent.local_addr().unwrap()), asked: Arc::default() };
    assert_eq!(run(&web, &Pc::new()), Phase::Trouble(Trouble::Offline));
}

#[test]
fn ending_does_not_wait_for_a_server_that_hangs() {
    let (web, pc) = (Web::new(Offer { how: How::Hangs, ..Offer::stable("0.2.0") }), Pc::new());
    let mut setup = pc.setup(&web, "0.1.0", Stable);
    setup.patience.silence = Duration::from_secs(60);
    let updater = Updater::start(setup).unwrap();
    wait(&updater, |s| matches!(s.phase, Phase::Loading { percent: 1.., .. }));
    let since = Instant::now();
    drop(updater);
    assert!(since.elapsed() < Duration::from_secs(2));
}

#[test]
fn ending_does_not_wait_for_a_slow_disk() {
    let thread = std::thread::spawn(|| std::thread::sleep(SOON));
    let updater = Updater { asks: None, shared: Arc::default(), thread: Some(thread) };
    let since = Instant::now();
    drop(updater);
    assert!(since.elapsed() < SOON / 2);
}

#[test]
fn what_somebody_wrote_into_the_kept_answer_is_not_believed() {
    let changes: [fn(&mut Release); 5] = [
        |r| r.page = "https://example.com/".into(),
        |r| r.file.as_mut().unwrap().url = "https://example.com/a.zip".into(),
        |r| r.feed.as_mut().unwrap().url = "https://example.com/a.json".into(),
        |r| r.file.as_mut().unwrap().sha256 = "../../a".into(),
        |r| r.file.as_mut().unwrap().size = u64::MAX,
    ];
    for change in changes {
        let (web, pc) = (Web::new(Offer::stable("0.2.0")), Pc::new());
        pc.run(&web, "0.2.0", Stable);
        let setup = pc.setup(&web, "0.1.0", Stable);
        setup.folder.change(|s| change(s.seen.as_mut().unwrap().release.as_mut().unwrap())).unwrap();
        assert_eq!(setup.at_start(), AtStart::Open);
        // The server is asked for all of it again.
        assert_eq!(pc.run(&web, "0.1.0", Stable), ready("0.2.0"));
    }
}

#[test]
fn no_release_is_no_trouble_and_a_limit_is_respected() {
    let nothing = Offer { stable: None, ..Offer::stable("0.2.0") };
    let (web, pc) = (Web::new(nothing), Pc::new());
    assert_eq!(pc.run(&web, "0.1.0", Stable), Phase::Current);
    for (status, trouble) in [(403, Trouble::TooOften), (429, Trouble::TooOften), (500, Trouble::Server)] {
        let (web, pc) = (Web::new(Offer { refuses: Some(status), ..Offer::stable("0.2.0") }), Pc::new());
        assert_eq!(pc.run(&web, "0.1.0", Stable), Phase::Trouble(trouble));
        assert_eq!(web.asked.lock().unwrap().len(), 1);
    }
}

#[test]
fn an_answer_that_has_not_changed_is_used_again() {
    let (web, pc) = (Web::new(Offer::stable("0.2.0")), Pc::new());
    pc.run(&web, "0.2.0", Stable);
    let tag = pc.setup(&web, "0.2.0", Stable).folder.state().seen.unwrap().tag;
    assert_eq!(tag.as_deref(), Some("\"0.2.0\""));
    // The server answers 304 now, without a list of files.
    assert_eq!(pc.run(&web, "0.1.0", Stable), ready("0.2.0"));
}

#[test]
fn a_version_that_did_not_come_up_only_returns_when_the_user_asks() {
    let (web, pc) = (Web::new(Offer::stable("0.2.0")), Pc::new());
    assert_eq!(pc.run(&web, "0.1.0", Stable), ready("0.2.0"));
    let setup = || pc.setup(&web, "0.1.0", Stable);
    let bad = Version::parse("0.2.0").unwrap();
    // The computer stopped in the middle of the exchange.
    setup().folder.change(|s| s.attempt = Some(bad.clone())).unwrap();
    assert_eq!(setup().at_start(), AtStart::Open);
    setup().folder.change(|s| (s.attempt, s.refused) = (None, Some(bad.clone()))).unwrap();
    assert_eq!(setup().at_start(), AtStart::Open);
    let updater = Updater::start(setup()).unwrap();
    assert_eq!(settled(&updater), Phase::Trouble(Trouble::DidNotStart));
    updater.look();
    wait(&updater, |s| s.phase == ready("0.2.0"));
    drop(updater);
    assert!(matches!(setup().at_start(), AtStart::Swap(_)));
}

#[test]
fn a_start_waits_for_a_version_only_once() {
    let (web, pc) = (Web::new(Offer { how: How::Half, ..Offer::stable("0.2.0") }), Pc::new());
    pc.run(&web, "0.1.0", Stable);
    let setup = || pc.setup(&web, "0.1.0", Stable);
    assert!(matches!(setup().at_start(), AtStart::Load(_)));
    setup().folder.change(|s| s.waited = Version::parse("0.2.0")).unwrap();
    assert_eq!(setup().at_start(), AtStart::Open);
}

#[test]
fn whoever_does_not_want_updates_gets_none_until_they_ask() {
    let (web, pc) = (Web::new(Offer::stable("0.2.0")), Pc::new());
    let off = || Setup { automatic: false, ..pc.setup(&web, "0.1.0", Stable) };
    let updater = Updater::start(off()).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    assert!(web.asked.lock().unwrap().is_empty());
    updater.look();
    wait(&updater, |s| s.phase == ready("0.2.0"));
    drop(updater);
    assert_eq!(off().at_start(), AtStart::Open);
}

#[test]
fn a_copy_that_cannot_be_replaced_learns_of_the_page() {
    let web = Web::new(Offer::stable("0.2.0"));
    let page = |phase| matches!(phase, Phase::Page { url, .. } if url.ends_with("/page"));
    let pc = Pc::new();
    let setup = Setup { platform: None, ..pc.setup(&web, "0.1.0", Stable) };
    assert_eq!(setup.at_start(), AtStart::Open);
    assert!(page(settled(&Updater::start(setup).unwrap())));
    // The folder of the program is not there, as good as one that cannot be written.
    let setup = Setup { exe: pc.0.path().join("gone").join("gravify.exe"), ..pc.setup(&web, "0.1.0", Stable) };
    assert!(page(settled(&Updater::start(setup).unwrap())));
    assert_eq!(web.downloads(), 0);
}
