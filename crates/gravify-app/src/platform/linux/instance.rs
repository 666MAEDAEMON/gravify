//! Single-instance locking (`flock`) and URI handover over a private Unix domain socket.

use crate::platform::common;
use gravify_model::Uri;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::io::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct Paths {
    pub lock: PathBuf,
    pub socket: PathBuf,
}

impl Paths {
    pub fn new(apart: Option<&str>) -> Self {
        let dir = std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .unwrap_or_else(std::env::temp_dir);
        let uid = unsafe { libc::geteuid() };
        let suffix = apart.map_or(String::new(), |a| format!("-{a}"));
        let base = format!("gravify-{uid}{suffix}");
        Self { lock: dir.join(format!("{base}.lock")), socket: dir.join(format!("{base}.sock")) }
    }
}

pub struct Instance {
    _lock: File,
    paths: Paths,
    listener: Option<UnixListener>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Instance {
    pub fn claim_soon(paths: &Paths, patience: Duration) -> Option<Self> {
        let end = Instant::now() + patience;
        loop {
            if let Some(instance) = Self::claim(paths) {
                return Some(instance);
            }
            if Instant::now() >= end {
                return None;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn claim(paths: &Paths) -> Option<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(&paths.lock)
            .ok()?;
        // SAFETY: `file` is a valid open descriptor; LOCK_EX | LOCK_NB releases on process exit or crash.
        let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        if rc != 0 {
            return None;
        }
        let _ = fs::remove_file(&paths.socket);
        let listener = UnixListener::bind(&paths.socket).ok();
        if listener.is_some() {
            let _ = fs::set_permissions(&paths.socket, fs::Permissions::from_mode(0o600));
        }
        Some(Self { _lock: file, paths: paths.clone(), listener, stop: Arc::new(AtomicBool::new(false)), thread: None })
    }

    pub fn listen(&mut self, on_open: impl Fn(Option<Uri>) + Send + 'static) {
        let Some(listener) = self.listener.take() else { return };
        let _ = listener.set_nonblocking(true);
        let stop = self.stop.clone();
        self.thread = std::thread::Builder::new()
            .name("gravify-ipc".into())
            .spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((stream, _)) => handle_client(stream, &on_open),
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(50));
                        }
                        Err(_) => break,
                    }
                }
            })
            .ok();
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = UnixStream::connect(&self.paths.socket);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
        let _ = fs::remove_file(&self.paths.socket);
    }
}

fn handle_client(mut stream: UnixStream, on_open: &dyn Fn(Option<Uri>)) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let mut line = String::new();
    let mut reader = BufReader::new(&stream);
    if reader.read_line(&mut line).is_ok() {
        let trimmed = line.trim();
        let uri = if trimmed.is_empty() { None } else { common::page(trimmed) };
        on_open(uri);
        let _ = stream.write_all(b"ok\n");
    }
}

pub fn hand_over(paths: &Paths, uri: Option<&Uri>) -> bool {
    let stream = (0..50).find_map(|i| {
        if i > 0 {
            std::thread::sleep(Duration::from_millis(100));
        }
        UnixStream::connect(&paths.socket).ok()
    });
    let Some(mut stream) = stream else { return false };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));
    let msg = format!("{}\n", uri.map_or("", |u| u.as_str()));
    if stream.write_all(msg.as_bytes()).is_err() {
        return false;
    }
    let mut reply = String::new();
    BufReader::new(stream).read_line(&mut reply).is_ok() && reply.trim() == "ok"
}
