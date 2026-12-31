//! Translation has no access to the Spotify transport. One batch at a time, with
//! cancellable low-priority inference and no resident model or language worker.
mod cache;
mod models;
mod providers;

use crate::settings::write_file_atomic;
use gravify_state::{
    translation::{language, skip, Preferences, Provider, Request, Update},
    Event,
};
use reqwest::blocking::{Client, Response};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::Sender,
        Arc,
    },
    time::Duration,
};

const DISK: &str = "Couldn’t read or save the translation files.";
const NETWORK: &str = "Couldn’t reach the translation service.";
const CANCEL: &str = "Translation cancelled.";
const SETTINGS: &str = "Check the language, service address and API key in Settings.";
type Result<T> = std::result::Result<T, &'static str>;

pub struct Service {
    live: bool,
    /// Settings, models and finished translations.
    root: Arc<Path>,
    generation: Arc<AtomicU64>,
    lock: Arc<tokio::sync::Mutex<()>>,
}
impl Service {
    pub fn new(live: bool, root: PathBuf) -> Self {
        Self { live, root: root.into(), generation: Default::default(), lock: Default::default() }
    }
    pub fn cancel(&self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
    }
    pub fn send(
        &self,
        req: Request,
        handle: &tokio::runtime::Handle,
        events: Sender<Event>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) {
        if !matches!(req, Request::Inspect) {
            self.cancel();
        }
        if matches!(req, Request::Cancel) {
            return;
        }
        let (live, root) = (self.live, self.root.clone());
        let lock = self.lock.clone();
        let generation = self.generation.clone();
        let ticket = generation.load(Ordering::Relaxed);
        let serial = match &req {
            Request::Translate { serial, .. } => *serial,
            _ => 0,
        };
        let emit = move |msg| {
            if events.send(Event::Translation(msg)).is_ok() {
                wake();
            }
        };
        handle.spawn(async move {
            let guard = lock.lock_owned().await;
            let job = Job { serial, generation, ticket, emit: Arc::new(emit) };
            let notify = job.emit.clone();
            let result = tokio::task::spawn_blocking(move || {
                let _guard = guard;
                if !live {
                    return Err("Online translation is disabled in replay.");
                }
                run(&root, req, &job)
            })
            .await
            .unwrap_or(Err("Translation stopped unexpectedly."));
            if let Err(e) = result {
                if e != CANCEL {
                    notify(if serial == 0 { Update::SettingsError(e) } else { Update::Error(serial, e) });
                }
            }
        });
    }
}
struct Job {
    serial: u64,
    generation: Arc<AtomicU64>,
    ticket: u64,
    emit: Arc<dyn Fn(Update) + Send + Sync>,
}
impl Job {
    fn check(&self) -> Result<()> {
        if self.generation.load(Ordering::Relaxed) == self.ticket {
            Ok(())
        } else {
            Err(CANCEL)
        }
    }
}

fn system_language() -> String {
    #[cfg(windows)]
    {
        let mut buf = [0u16; 85];
        // SAFETY: Windows writes at most the supplied number of UTF-16 units including NUL.
        let n =
            unsafe { windows_sys::Win32::Globalization::GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
        if n > 1 {
            let lang = language(&String::from_utf16_lossy(&buf[..n as usize - 1]));
            if !lang.is_empty() {
                return lang;
            }
        }
    }
    #[cfg(not(windows))]
    {
        for var in ["LC_ALL", "LC_MESSAGES", "LANG"] {
            if let Ok(val) = std::env::var(var) {
                let raw = val.split('.').next().unwrap_or(&val).replace('_', "-");
                if !raw.is_empty() && !raw.eq_ignore_ascii_case("C") && !raw.eq_ignore_ascii_case("POSIX") {
                    let lang = language(&raw);
                    if !lang.is_empty() {
                        return lang;
                    }
                }
            }
        }
    }
    "en".into()
}

#[derive(Serialize, Deserialize)]
struct Config {
    target: String,
    provider: Provider,
    key: String,
    endpoint: String,
}
impl Default for Config {
    fn default() -> Self {
        Self { target: system_language(), provider: Provider::Mozilla, key: String::new(), endpoint: String::new() }
    }
}
impl Config {
    fn load(root: &Path) -> Result<Self> {
        let file = root.join("preferences");
        if !file.exists() {
            return Ok(Self::default());
        }
        let raw = fs::read(file).map_err(|_| DISK)?;
        #[cfg(windows)]
        return gravify_api::session::decode_protected(raw).map_err(|_| DISK);
        #[cfg(not(windows))]
        {
            if let Ok(cfg) = gravify_api::session::decode_protected::<Self>(raw.clone()) {
                return Ok(cfg);
            }
            serde_json::from_slice(&raw).map_err(|_| DISK)
        }
    }
    fn save(&self, root: &Path) -> Result<()> {
        #[cfg(windows)]
        let raw = gravify_api::session::encode_protected(self).map_err(|_| DISK)?;
        #[cfg(not(windows))]
        let raw = if !self.key.is_empty() || !self.endpoint.is_empty() {
            gravify_api::session::encode_protected(self).map_err(|_| SETTINGS)?
        } else {
            serde_json::to_vec(self).map_err(|_| DISK)?
        };
        write_file_atomic(&root.join("preferences"), &raw).map_err(|_| DISK)
    }
}

fn run(root: &Path, request: Request, job: &Job) -> Result<()> {
    let mut config = match Config::load(root) {
        // A damaged file, or one of another Windows account, must not keep the settings from being saved again.
        Err(_) if matches!(request, Request::Save { .. }) => Config::default(),
        loaded => loaded?,
    };
    match request {
        Request::Inspect => {}
        Request::Cancel => return Ok(()),
        Request::Save { target, provider, key, endpoint } => {
            let target = language(target.trim());
            if target.is_empty() {
                return Err(SETTINGS);
            }
            // Never carry a DeepL key over to a user-configured server.
            let same = provider == config.provider;
            if !same || (!endpoint.0.is_empty() && endpoint.0 != config.endpoint) {
                config.key.clear();
                config.endpoint.clear();
            }
            if !key.0.is_empty() {
                config.key = key.0.trim().into();
            }
            if !endpoint.0.is_empty() {
                config.endpoint = endpoint.0.trim().into();
            }
            match provider {
                Provider::Mozilla | Provider::MyMemory => {
                    config.endpoint.clear();
                    config.key.clear();
                }
                Provider::DeepL if config.key.is_empty() => return Err(SETTINGS),
                Provider::LibreTranslate => {
                    providers::address(&config.endpoint)?;
                }
                _ => {}
            }
            config.target = target;
            config.provider = provider;
            config.save(root)?;
        }
        Request::Delete(pair) => models::remove(root, &pair)?,
        Request::Translate { uri, from, to, lines, .. } => {
            job.check()?;
            if to != config.target || from == to {
                return Err(SETTINGS);
            }
            cache::translate(root, &config, job, uri.as_str(), &from, &lines)?;
            job.check()?;
            (job.emit)(Update::Finished(job.serial));
        }
    }
    (job.emit)(Update::Settings(Preferences {
        target: config.target,
        provider: config.provider,
        credentials: !config.key.is_empty() || !config.endpoint.is_empty(),
        models: models::installed(root),
    }));
    Ok(())
}

/// A service on this computer is asked directly, everything else through the proxy of the settings.
fn client(local: bool) -> Result<Client> {
    let client = gravify_api::proxy::client();
    reqwest::blocking::ClientBuilder::from(if local { client.no_proxy() } else { client })
        .no_gzip()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(100))
        .build()
        .map_err(|_| NETWORK)
}
fn success(r: Response) -> Result<Response> {
    match r.status().as_u16() {
        200 => Ok(r),
        429 => Err("Translation limit reached. Try again later."),
        401 | 403 => Err("The translation service refused this request."),
        _ => Err(NETWORK),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gravify_state::translation::Secret;
    use std::sync::Mutex;

    fn test_job(events: Arc<Mutex<Vec<Update>>>) -> Job {
        Job {
            serial: 7,
            generation: Default::default(),
            ticket: 0,
            emit: Arc::new(move |u| events.lock().unwrap().push(u)),
        }
    }

    #[test]
    fn the_service_keeps_its_files_in_the_folder_that_it_was_given() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("translation");
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let (send, events) = std::sync::mpsc::channel();
        let save = Request::Save {
            target: "tr".into(),
            provider: Provider::Mozilla,
            key: Secret(String::new()),
            endpoint: Secret(String::new()),
        };
        Service::new(true, root.clone()).send(save, runtime.handle(), send, Arc::new(|| {}));
        let answer = events.recv_timeout(Duration::from_secs(20)).unwrap();
        assert!(matches!(answer, Event::Translation(Update::Settings(p)) if p.target == "tr"));
        assert_eq!(Config::load(&root).unwrap().target, "tr");
    }

    #[test]
    #[cfg(windows)]
    fn settings_protect_keys_and_never_reuse_a_key_for_another_provider() {
        let root = tempfile::tempdir().unwrap();
        let job = test_job(Default::default());
        let save = |provider, key: &str, endpoint: &str| Request::Save {
            target: "tr".into(),
            provider,
            key: Secret(key.into()),
            endpoint: Secret(endpoint.into()),
        };
        let req = save(Provider::DeepL, "invented-secret", "");
        assert!(!format!("{req:?}").contains("invented-secret"));
        run(root.path(), req, &job).unwrap();
        let saved = fs::read_to_string(root.path().join("preferences")).unwrap();
        assert!(!saved.contains("invented-secret"));
        assert_eq!(Config::load(root.path()).unwrap().key, "invented-secret");
        run(root.path(), save(Provider::LibreTranslate, "", "https://example.org"), &job).unwrap();
        assert!(Config::load(root.path()).unwrap().key.is_empty());
    }

    #[test]
    fn a_damaged_file_can_be_replaced_by_saving() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("preferences"), b"damaged").unwrap();
        let job = test_job(Default::default());
        assert!(run(root.path(), Request::Inspect, &job).is_err());
        let save = Request::Save {
            target: "tr".into(),
            provider: Provider::Mozilla,
            key: Secret(String::new()),
            endpoint: Secret(String::new()),
        };
        run(root.path(), save, &job).unwrap();
        assert_eq!(Config::load(root.path()).unwrap().target, "tr");
    }

    #[test]
    #[ignore = "Downloads public Mozilla models to a temporary directory. No Spotify traffic."]
    fn verified_download_pivot_repeat_delete_then_cached() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let events = Arc::new(Mutex::new(Vec::new()));
        let job = test_job(events.clone());
        let config =
            Config { target: "tr".into(), provider: Provider::Mozilla, key: String::new(), endpoint: String::new() };
        config.save(root).unwrap();
        let request = || Request::Translate {
            serial: 7,
            uri: gravify_model::Uri::track("sample"),
            from: "es".into(),
            to: "tr".into(),
            lines: ["La tienda de mi barrio abre a las nueve.", "♪", "La tienda de mi barrio abre a las nueve."]
                .map(Arc::<str>::from)
                .into(),
        };
        run(root, request(), &job).unwrap();
        let read = || {
            events
                .lock()
                .unwrap()
                .iter()
                .filter_map(|u| if let Update::Line(_, i, s) = u { Some((*i, s.clone())) } else { None })
                .collect::<Vec<_>>()
        };
        let results = read();
        assert_eq!(results.len(), 2);
        assert_eq!((results[0].0, results[1].0), (0, 2));
        assert_eq!(results[0].1, results[1].1);
        println!("es-en-tr {}", results[0].1);
        for pair in ["es-en", "en-tr"] {
            assert!(events.lock().unwrap().iter().any(|u| matches!(u,Update::Download(_,p,100) if p==pair)));
            run(root, Request::Delete(pair.into()), &job).unwrap();
        }
        assert!(models::installed(root).is_empty());
        events.lock().unwrap().clear();
        run(root, request(), &job).unwrap();
        assert_eq!(read(), results);
        assert!(models::installed(root).is_empty());
    }
}
