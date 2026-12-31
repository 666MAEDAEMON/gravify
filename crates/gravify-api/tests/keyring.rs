//! The Linux keyring against a Secret Service of our own, on a bus that only this test knows. The keyring of the
//! desktop is not touched. One test, because the address of the bus belongs to the whole process.
#![cfg(target_os = "linux")]

use gravify_api::session::{SessionConfig, SessionManager, StoredSession};
use gravify_api::{ApiError, SecretString};
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use zbus::blocking::connection::Builder;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

const BASE: &str = "/org/freedesktop/secrets";
const COLLECTION: &str = "/org/freedesktop/secrets/aliases/default";
const ITEM: &str = "/org/freedesktop/secrets/collection/login/1";
const PROMPT: &str = "/org/freedesktop/secrets/prompt/1";
const SESSION: &str = "/org/freedesktop/secrets/session/1";

type Secret = (OwnedObjectPath, Vec<u8>, Vec<u8>, String);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Person {
    Unlocks,
    Dismisses,
    IsAway,
}

struct Ring {
    locked: bool,
    key: Option<Vec<u8>>,
    person: Person,
    asked: u32,
    /// Whoever asked was gone before the person answered.
    abandoned: u32,
}

#[derive(Clone)]
struct Shared(Arc<Mutex<Ring>>);

impl Shared {
    fn with<T>(&self, f: impl FnOnce(&mut Ring) -> T) -> T {
        f(&mut self.0.lock().unwrap())
    }
}

fn path(p: &str) -> OwnedObjectPath {
    OwnedObjectPath::try_from(p).unwrap()
}

struct Service(Shared);
struct Collection(Shared);
struct Item(Shared);
struct Prompt(Shared);
struct Session;

#[zbus::interface(name = "org.freedesktop.Secret.Service")]
impl Service {
    fn open_session(&self, _algorithm: String, _input: OwnedValue) -> (OwnedValue, OwnedObjectPath) {
        (OwnedValue::try_from(Value::from("")).unwrap(), path(SESSION))
    }

    fn search_items(&self, _attributes: HashMap<String, String>) -> (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) {
        self.0.with(|ring| {
            let found: Vec<_> = ring.key.iter().map(|_| path(ITEM)).collect();
            if ring.locked {
                (Vec::new(), found)
            } else {
                (found, Vec::new())
            }
        })
    }

    fn unlock(&self, objects: Vec<OwnedObjectPath>) -> (Vec<OwnedObjectPath>, OwnedObjectPath) {
        if self.0.with(|ring| ring.locked) {
            (Vec::new(), path(PROMPT))
        } else {
            (objects, path("/"))
        }
    }
}

#[zbus::interface(name = "org.freedesktop.Secret.Session")]
impl Session {
    fn close(&self) {}
}

#[zbus::interface(name = "org.freedesktop.Secret.Collection")]
impl Collection {
    fn create_item(
        &self,
        _properties: HashMap<String, OwnedValue>,
        secret: Secret,
        _replace: bool,
    ) -> (OwnedObjectPath, OwnedObjectPath) {
        self.0.with(|ring| {
            assert!(!ring.locked);
            ring.key = Some(secret.2);
        });
        (path(ITEM), path("/"))
    }
}

#[zbus::interface(name = "org.freedesktop.Secret.Item")]
impl Item {
    fn get_secret(&self, session: OwnedObjectPath) -> zbus::fdo::Result<(Secret,)> {
        self.0.with(|ring| match (&ring.key, ring.locked) {
            (Some(key), false) => Ok(((session, Vec::new(), key.clone(), "text/plain".into()),)),
            _ => Err(zbus::fdo::Error::Failed("locked".into())),
        })
    }
}

#[zbus::interface(name = "org.freedesktop.Secret.Prompt")]
impl Prompt {
    fn prompt(
        &self,
        _window: String,
        #[zbus(header)] header: zbus::message::Header<'_>,
        #[zbus(connection)] connection: &zbus::Connection,
    ) {
        let asker = header.sender().unwrap().to_string();
        let connection = zbus::blocking::Connection::from(connection.clone());
        let ring = self.0.clone();
        let person = ring.with(|ring| {
            ring.asked += 1;
            ring.person
        });
        std::thread::spawn(move || {
            // A person needs a moment, and a dialog closes when nobody waits for it any more.
            for _ in 0..if person == Person::IsAway { 50 } else { 5 } {
                std::thread::sleep(Duration::from_millis(100));
                let bus = "org.freedesktop.DBus";
                let there = connection
                    .call_method(Some(bus), "/org/freedesktop/DBus", Some(bus), "NameHasOwner", &(asker.as_str(),))
                    .unwrap();
                if !there.body().deserialize::<bool>().unwrap() {
                    ring.with(|ring| ring.abandoned += 1);
                    return;
                }
            }
            let dismissed = person == Person::Dismisses;
            ring.with(|ring| ring.locked = dismissed);
            let result = (dismissed, Value::from(""));
            let interface = "org.freedesktop.Secret.Prompt";
            connection.emit_signal(None::<&str>, PROMPT, interface, "Completed", &result).unwrap();
        });
    }
}

struct Bus(Child);

impl Bus {
    fn start() -> Self {
        let mut child = Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address=1"])
            .stdout(Stdio::piped())
            .spawn()
            .expect("dbus-daemon is needed for this test");
        let mut address = String::new();
        BufReader::new(child.stdout.take().unwrap()).read_line(&mut address).unwrap();
        std::env::set_var("DBUS_SESSION_BUS_ADDRESS", address.trim());
        Self(child)
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_locked_keyring_waits_for_the_person_and_is_read_again() {
    let _bus = Bus::start();
    let ring =
        Shared(Arc::new(Mutex::new(Ring { locked: true, key: None, person: Person::Unlocks, asked: 0, abandoned: 0 })));
    let _service = Builder::session()
        .unwrap()
        .serve_at(BASE, Service(ring.clone()))
        .unwrap()
        .serve_at(COLLECTION, Collection(ring.clone()))
        .unwrap()
        .serve_at(ITEM, Item(ring.clone()))
        .unwrap()
        .serve_at(PROMPT, Prompt(ring.clone()))
        .unwrap()
        .serve_at(SESSION, Session)
        .unwrap()
        .name("org.freedesktop.secrets")
        .unwrap()
        .build()
        .unwrap();

    let dir = tempfile::tempdir().unwrap();
    let config = SessionConfig::new(dir.path(), format!("Local\\GravifyTestKeyring{}", std::process::id()));
    let session = StoredSession {
        access_token: SecretString::new("made-up-access"),
        refresh_token: SecretString::new("made-up-refresh"),
        ..Default::default()
    };
    let minute = Duration::from_secs(60);
    let locked = |e: &ApiError| matches!(e, ApiError::NoSecureStorage(_));

    // Nothing is stored yet, so the keyring itself has to be opened. Reading and writing do not ask by themselves.
    let manager = SessionManager::new(config.clone());
    assert!(manager.save_session(session.clone()).await.is_err_and(|e| locked(&e)));
    assert_eq!(ring.with(|r| r.asked), 0);
    manager.unlock_keyring(minute).await.unwrap();
    manager.save_session(session.clone()).await.unwrap();
    assert_eq!(ring.with(|r| (r.asked, r.abandoned)), (1, 0));
    let file = std::fs::read(config.session_path()).unwrap();
    assert!(!String::from_utf8_lossy(&file).contains("made-up"));

    // The next start: locked again, and the person opens it.
    ring.with(|r| r.locked = true);
    let manager = SessionManager::new(config.clone());
    assert!(manager.load_session().await.is_err_and(|e| locked(&e)));
    manager.unlock_keyring(minute).await.unwrap();
    let read = manager.load_session().await.unwrap().unwrap();
    assert_eq!(read.refresh_token.expose(), "made-up-refresh");
    assert_eq!(ring.with(|r| (r.asked, r.abandoned)), (2, 0));
    manager.unlock_keyring(minute).await.unwrap();
    assert_eq!(ring.with(|r| r.asked), 2, "an open keyring needs no dialog");

    // The person says no.
    ring.with(|r| (r.locked, r.person) = (true, Person::Dismisses));
    let manager = SessionManager::new(config.clone());
    assert!(manager.unlock_keyring(minute).await.is_err_and(|e| locked(&e)));
    assert!(manager.load_session().await.is_err_and(|e| locked(&e)));

    // Nobody is there. After the limit the dialog is given up.
    ring.with(|r| r.person = Person::IsAway);
    assert!(manager.unlock_keyring(Duration::from_millis(500)).await.is_err_and(|e| locked(&e)));
    for _ in 0..50 {
        if ring.with(|r| r.abandoned) == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(ring.with(|r| (r.asked, r.abandoned)), (4, 1));
    assert_eq!(std::fs::read(config.session_path()).unwrap(), file, "the session stays for the next start");
}
