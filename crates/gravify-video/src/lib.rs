//! Silent, demand-driven Canvas playback. The drawing thread only swaps a single pending frame.
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
use gravify_runtime::PictureService;
use gravify_runtime::Runtime;
use std::sync::Arc;
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
use tokio::runtime::Handle;

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod clip;
#[cfg(windows)]
mod decoder;
#[cfg(windows)]
use windows::Win32::Graphics::Direct3D11::ID3D11Device as Device;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
mod mp4;
#[cfg(feature = "ui")]
mod ui;
#[cfg(feature = "ui")]
pub use ui::Canvas;

#[cfg(windows)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Backend {
    D3d11,
    Software,
}

/// Real clips are 720 x 1280: the processor alone needs three times as long for them. See docs/bench/canvas.md.
#[cfg(windows)]
const BACKENDS: &[Backend] = &[Backend::D3d11, Backend::Software];

#[derive(Clone)]
pub struct Request {
    pub url: Arc<str>,
    pub height: u32,
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    service: PictureService,
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    handle: Handle,
    #[cfg(windows)]
    backends: &'static [Backend],
    #[cfg(windows)]
    device: Option<Device>,
}

impl Request {
    /// Height in physical pixels of the full portrait image, before cropping.
    pub fn new(_runtime: &Runtime, url: Arc<str>, height: u32) -> Self {
        Self {
            url,
            height: height.min(1080),
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            service: _runtime.picture_service().clone(),
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            handle: _runtime.handle().clone(),
            #[cfg(windows)]
            backends: BACKENDS,
            #[cfg(windows)]
            device: None,
        }
    }

    /// Whether two ask for the same.
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    fn key(&self) -> impl PartialEq + use<> {
        #[cfg(windows)]
        return (self.url.clone(), self.height, self.device.clone());
        #[cfg(not(windows))]
        (self.url.clone(), self.height)
    }

    /// Decodes with this device and leaves the pictures on the graphics card, see [`Frame::surface`]. A device of the
    /// decoder's own takes as much memory as the whole window.
    #[cfg(windows)]
    pub fn on(self, device: Option<Device>) -> Self {
        Self { device, ..self }
    }
}

pub struct Frame {
    pub url: Arc<str>,
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    /// Top down, opaque BGRA. The private UI adapter requests RGBA instead.
    pub pixels: Vec<u8>,
    pub timestamp: std::time::Duration,
    /// The picture on the device of the request. There are no `pixels` then.
    #[cfg(windows)]
    pub surface: Option<decoder::Surface>,
}

pub struct Video {
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    worker: worker::Worker,
}

impl Video {
    pub fn new(waker: impl Fn() + Send + Sync + 'static) -> Self {
        Self::start(waker, false)
    }

    fn start(_waker: impl Fn() + Send + Sync + 'static, _rgba: bool) -> Self {
        Self {
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            worker: worker::Worker::new(_waker, _rgba),
        }
    }

    /// Pass None on hide, minimize, or when the visual is out of view.
    pub fn want(&mut self, request: Option<Request>) {
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        self.worker.want(request.filter(|r| r.height >= 2));
        #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
        drop(request);
    }

    /// Takes the next frame. Until the host takes it, the decoder sleeps.
    pub fn frame(&self) -> Option<Frame> {
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        return self.worker.frame();
        #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
        None
    }
}

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
mod worker {
    use super::*;
    use std::sync::{Condvar, Mutex, MutexGuard};
    use std::thread::{self, JoinHandle};
    use std::time::Instant;

    struct Job {
        epoch: u64,
        bytes: Vec<u8>,
        url: Arc<str>,
        height: u32,
        #[cfg(windows)]
        backends: &'static [Backend],
        #[cfg(windows)]
        device: Option<Device>,
    }

    #[derive(Default)]
    struct State {
        epoch: u64,
        ready: Option<Job>,
        frame: Option<Frame>,
        closed: bool,
        thread: Option<JoinHandle<()>>,
    }

    #[derive(Default)]
    pub(crate) struct Shared {
        state: Mutex<State>,
        changed: Condvar,
    }

    impl Shared {
        fn lock(&self) -> MutexGuard<'_, State> {
            self.state.lock().unwrap_or_else(|e| e.into_inner())
        }
        pub(crate) fn wait(&self, epoch: u64, until: Instant) -> bool {
            let mut state = self.lock();
            while !state.closed && state.epoch == epoch {
                if state.frame.is_some() {
                    state = self.changed.wait(state).unwrap_or_else(|e| e.into_inner());
                } else if let Some(left) = until.checked_duration_since(Instant::now()) {
                    state = self.changed.wait_timeout(state, left).unwrap_or_else(|e| e.into_inner()).0;
                } else {
                    return true;
                }
            }
            false
        }

        #[cfg(not(windows))]
        pub(crate) fn deliver(&self, epoch: u64, frame: Frame) -> bool {
            let mut s = self.lock();
            if s.closed || s.epoch != epoch {
                return false;
            }
            s.frame = Some(frame);
            true
        }
    }

    pub(super) struct Worker {
        shared: Arc<Shared>,
        current: Option<Request>,
        loading: Option<tokio::task::JoinHandle<()>>,
        wake: Arc<dyn Fn() + Send + Sync>,
        rgba: bool,
    }

    impl Worker {
        pub(super) fn new(wake: impl Fn() + Send + Sync + 'static, rgba: bool) -> Self {
            Self { shared: Arc::default(), current: None, loading: None, wake: Arc::new(wake), rgba }
        }

        #[cfg(all(test, windows))]
        pub(super) fn idle(&self) -> bool {
            self.shared.lock().thread.is_none()
        }

        pub(super) fn want(&mut self, request: Option<Request>) {
            if self.current.as_ref().map(Request::key) == request.as_ref().map(Request::key) {
                return;
            }
            self.current.clone_from(&request);
            if let Some(task) = self.loading.take() {
                task.abort();
            }
            let shared = self.shared.clone();
            let epoch = {
                let mut s = shared.lock();
                s.epoch = s.epoch.wrapping_add(1);
                s.frame = None;
                s.ready = None;
                s.epoch
            };
            shared.changed.notify_one();
            #[cfg(windows)]
            let Some(Request { service, handle, url, height, backends, device }) = request
            else {
                return;
            };
            #[cfg(not(windows))]
            let Some(Request { service, handle, url, height }) = request
            else {
                return;
            };
            let (wake, rgba) = (self.wake.clone(), self.rgba);
            self.loading = Some(handle.spawn(async move {
                let Some(bytes) = service.canvas_clip(&url).await else { return };
                let mut s = shared.lock();
                if s.epoch != epoch || s.closed {
                    return;
                }
                s.ready = Some(Job {
                    epoch,
                    bytes,
                    url,
                    height,
                    #[cfg(windows)]
                    backends,
                    #[cfg(windows)]
                    device,
                });
                if s.thread.is_none() {
                    let state = shared.clone();
                    s.thread = thread::Builder::new()
                        .name("gravify-canvas".into())
                        .spawn(move || run(state, &*wake, rgba))
                        .ok();
                    if s.thread.is_none() {
                        s.ready = None;
                    }
                }
            }));
        }

        pub(super) fn frame(&self) -> Option<Frame> {
            let frame = self.shared.lock().frame.take();
            if frame.is_some() {
                self.shared.changed.notify_one();
            }
            frame
        }
    }

    impl Drop for Worker {
        fn drop(&mut self) {
            if let Some(task) = self.loading.take() {
                task.abort();
            }
            let thread = {
                let mut s = self.shared.lock();
                s.closed = true;
                s.ready = None;
                s.thread.take()
            };
            self.shared.changed.notify_one();
            if let Some(thread) = thread {
                let _ = thread.join();
            }
        }
    }

    // Retire on the worker, including MFShutdown. A replacement can arrive during teardown.
    fn run(shared: Arc<Shared>, wake: &dyn Fn(), rgba: bool) {
        loop {
            let job = {
                let mut s = shared.lock();
                let Some(job) = s.ready.take() else {
                    s.thread = None;
                    return;
                };
                job
            };
            #[cfg(windows)]
            {
                let Job { epoch, bytes, url, height, backends, device } = job;
                let Ok(_mf) = decoder::Foundation::start() else { continue };
                let Ok(clip) = decoder::Clip::new(bytes) else { continue };
                for &backend in backends {
                    let hardware = backend == Backend::D3d11;
                    if !shared.wait(epoch, Instant::now()) {
                        break;
                    }
                    let device = device.as_ref().filter(|_| hardware);
                    let result = decoder::Reader::open(&clip, height, hardware, device)
                        .or_else(|e| {
                            if device.is_some() {
                                decoder::Reader::open(&clip, height, true, None)
                            } else {
                                Err(e)
                            }
                        })
                        .and_then(|reader| play(&shared, epoch, &url, wake, reader, rgba));
                    let Err(error) = result else { break };
                    if error.code() == windows::Win32::Media::MediaFoundation::MF_E_LICENSE_REQUIRED {
                        break;
                    }
                    #[cfg(test)]
                    eprintln!("decoder hardware={hardware}, HRESULT={:?}", error.code());
                }
            }
            #[cfg(target_os = "linux")]
            {
                let Job { epoch, bytes, url, height } = job;
                linux::play(&shared, epoch, &bytes, &url, height, wake, rgba);
            }
            #[cfg(target_os = "macos")]
            {
                let Job { epoch, bytes, url, height } = job;
                macos::play(&shared, epoch, &bytes, &url, height, wake, rgba);
            }
        }
    }

    #[cfg(windows)]
    fn play(
        shared: &Shared,
        epoch: u64,
        url: &Arc<str>,
        wake: &dyn Fn(),
        mut reader: decoder::Reader,
        rgba: bool,
    ) -> windows::core::Result<()> {
        let mut origin = Instant::now();
        let mut first = true;
        let mut loop_length = std::time::Duration::ZERO;
        while shared.wait(epoch, Instant::now()) {
            let Some((frame, duration)) = reader.read(url.clone(), rgba)? else {
                if loop_length.is_zero() {
                    break;
                }
                reader.rewind()?;
                origin += loop_length;
                loop_length = std::time::Duration::ZERO;
                continue;
            };
            if first {
                origin = Instant::now();
                first = false;
            }
            let due = origin + frame.timestamp;
            if !shared.wait(epoch, due) {
                break;
            }
            let now = Instant::now();
            if now.saturating_duration_since(due) > duration {
                origin = now - frame.timestamp;
            }
            loop_length = frame.timestamp + duration;
            {
                let mut s = shared.lock();
                if s.closed || s.epoch != epoch {
                    break;
                }
                s.frame = Some(frame);
            }
            wake();
        }
        Ok(())
    }
}

#[cfg(all(test, windows))]
mod tests;
