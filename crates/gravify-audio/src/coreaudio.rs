//! Sound output for macOS over CoreAudio (`cpal` for AudioUnit streams and `objc2-core-audio`
//! for device hotplug and default-device notifications). Not part of a build with the feature `silent`.

use crate::device::{play, Call, Choice, Device, Error, Found, Selector, Shared, Stream, System, Want};
use crate::output::Output;
use crate::pcm::{self, Bridge};
use crate::ring::Feed;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, ErrorKind, OutputCallbackInfo, StreamConfig};
use objc2_core_audio::{
    kAudioHardwareNoError, kAudioHardwarePropertyDefaultOutputDevice, kAudioHardwarePropertyDevices,
    kAudioObjectPropertyElementMain, kAudioObjectPropertyScopeGlobal, kAudioObjectSystemObject,
    AudioObjectAddPropertyListener, AudioObjectID, AudioObjectPropertyAddress, AudioObjectPropertySelector,
    AudioObjectRemovePropertyListener,
};
use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

/// Room between the output thread and the callback. How much of it is filled depends on the device, see [`pcm::level`].
const BRIDGE_FRAMES: usize = 1 << 14;
/// Fallback hardware period used until the first render callback runs.
const DEFAULT_HW_FRAMES: usize = 512;
/// A running stream whose callback stays silent for this long is assumed gone.
const DEAF: Duration = Duration::from_secs(2);

/// Lock-free wakeup between the output thread, control callers, property listeners and the audio callback.
struct Signal {
    woken: AtomicBool,
    thread: OnceLock<Thread>,
}

impl Signal {
    fn new() -> Self {
        Self { woken: AtomicBool::new(false), thread: OnceLock::new() }
    }

    fn bind(&self) {
        let _ = self.thread.set(thread::current());
    }

    /// Wakes the output thread for a control or device change (`Want::Called`).
    fn notify(&self) {
        self.woken.store(true, Release);
        self.unpark_only();
    }

    /// Wakes the output thread when the audio callback has freed bridge space.
    fn unpark_only(&self) {
        if let Some(thread) = self.thread.get() {
            thread.unpark();
        }
    }

    fn take_woken(&self) -> bool {
        self.woken.swap(false, AcqRel)
    }

    fn sleep(&self, longest: Option<Duration>) {
        let began = Instant::now();
        loop {
            if self.take_woken() {
                return;
            }
            match longest {
                None => thread::park(),
                Some(limit) => {
                    let left = limit.saturating_sub(began.elapsed());
                    if left.is_zero() {
                        return;
                    }
                    thread::park_timeout(left);
                }
            }
        }
    }
}

struct WatchData {
    shared: Arc<Shared>,
    signal: Arc<Signal>,
}

/// Those who want to hear of changes. CoreAudio only gets their numbers: it does not promise that a callback that is
/// already running is over when a listener has been removed, so a pointer could lead to freed memory.
static WATCHES: Mutex<Vec<(usize, WatchData)>> = Mutex::new(Vec::new());
static NEXT_WATCH: AtomicUsize = AtomicUsize::new(1);

/// CoreAudio system-object property listener.
struct PropertyWatch {
    address: AudioObjectPropertyAddress,
    number: usize,
}

fn watches() -> std::sync::MutexGuard<'static, Vec<(usize, WatchData)>> {
    WATCHES.lock().unwrap_or_else(|e| e.into_inner())
}

impl PropertyWatch {
    fn new(selector: AudioObjectPropertySelector, shared: Arc<Shared>, signal: Arc<Signal>) -> Option<Self> {
        let address = AudioObjectPropertyAddress {
            mSelector: selector,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain,
        };
        let watch = Self { address, number: NEXT_WATCH.fetch_add(1, Relaxed) };
        watches().push((watch.number, WatchData { shared, signal }));
        // SAFETY: `address` is valid for the duration of the call, `property_callback` matches the
        // CoreAudio ABI, and the last argument is a number that nobody follows as a pointer.
        let status = unsafe {
            AudioObjectAddPropertyListener(
                kAudioObjectSystemObject as AudioObjectID,
                NonNull::from(&address),
                Some(property_callback),
                std::ptr::without_provenance_mut(watch.number),
            )
        };
        // Dropped if it failed. Removing a listener that is not there does nothing.
        (status == kAudioHardwareNoError).then_some(watch)
    }
}

impl Drop for PropertyWatch {
    fn drop(&mut self) {
        // SAFETY: the same arguments as in `new`.
        unsafe {
            let _ = AudioObjectRemovePropertyListener(
                kAudioObjectSystemObject as AudioObjectID,
                NonNull::from(&self.address),
                Some(property_callback),
                std::ptr::without_provenance_mut(self.number),
            );
        }
        watches().retain(|(number, _)| *number != self.number);
    }
}

unsafe extern "C-unwind" fn property_callback(
    _: AudioObjectID,
    _: u32,
    _: NonNull<AudioObjectPropertyAddress>,
    number: *mut c_void,
) -> i32 {
    // This runs on a thread of the system for notifications, not on the one for sound, so it may wait for a lock.
    if let Some((_, data)) = watches().iter().find(|(n, _)| *n == number.addr()) {
        data.shared.change();
        data.signal.notify();
    }
    kAudioHardwareNoError
}

struct CoreAudio {
    host: cpal::Host,
    signal: Arc<Signal>,
    _devices_watch: Option<PropertyWatch>,
    _default_watch: Option<PropertyWatch>,
}

impl CoreAudio {
    fn new(host: cpal::Host, shared: Arc<Shared>, signal: Arc<Signal>) -> Self {
        let devices_watch = PropertyWatch::new(kAudioHardwarePropertyDevices, shared.clone(), signal.clone());
        let default_watch = PropertyWatch::new(kAudioHardwarePropertyDefaultOutputDevice, shared, signal.clone());
        Self { host, signal, _devices_watch: devices_watch, _default_watch: default_watch }
    }
}

fn pick_config(device: &cpal::Device) -> Option<StreamConfig> {
    let default = device.default_output_config().ok()?;
    let channels = default.channels().max(1);
    let preferred = crate::Silent::RATE;
    let rate = device
        .supported_output_configs()
        .ok()
        .and_then(|mut configs| {
            configs.find(|c| {
                c.channels() == channels && c.min_sample_rate() <= preferred && preferred <= c.max_sample_rate()
            })
        })
        .map_or(default.sample_rate(), |_| preferred);
    Some(StreamConfig { channels, sample_rate: rate, buffer_size: BufferSize::Default })
}

impl System for CoreAudio {
    type Stream = CoreStream;
    const LATENCY: bool = true;

    fn list(&mut self) -> Vec<Found> {
        let Ok(devices) = self.host.output_devices() else {
            return Vec::new();
        };
        let mut found: Vec<Found> = devices
            .filter_map(|device| {
                let id = device.id().ok()?.to_string();
                let name = device.description().ok().map(|d| d.name().to_owned()).filter(|n| !n.trim().is_empty());
                let name = name.unwrap_or_else(|| id.clone());
                Some(Found { id, name, available: true, usual: false })
            })
            .collect();
        found.sort_by(|a, b| a.name.cmp(&b.name));
        found
    }

    fn usual(&mut self) -> Option<String> {
        self.host.default_output_device()?.id().ok().map(|id| id.to_string())
    }

    fn open(&mut self, id: &str, _exclusive: bool) -> Option<CoreStream> {
        let device = self
            .host
            .output_devices()
            .ok()?
            .find(|d| d.id().ok().map(|dev_id| dev_id.to_string()).as_deref() == Some(id))?;
        let config = pick_config(&device)?;
        let rate = config.sample_rate;
        let channels = usize::from(config.channels);
        let bridge = Arc::new(Bridge::new(BRIDGE_FRAMES));
        let broken = Arc::new(AtomicBool::new(false));
        let hw_latency_us = Arc::new(AtomicU64::new(0));
        let hw_frames = Arc::new(AtomicUsize::new(DEFAULT_HW_FRAMES));

        let build_err = || {
            let broken = broken.clone();
            let signal = self.signal.clone();
            move |err: cpal::Error| {
                if !matches!(err.kind(), ErrorKind::Xrun) {
                    broken.store(true, Release);
                    signal.notify();
                }
            }
        };

        let f32_stream = {
            let bridge = bridge.clone();
            let signal = self.signal.clone();
            let hw_latency_us = hw_latency_us.clone();
            let hw_frames = hw_frames.clone();
            device.build_output_stream(
                config,
                move |data: &mut [f32], info: &OutputCallbackInfo| {
                    record_callback(info, data.len() / channels, &hw_latency_us, &hw_frames);
                    bridge.pop_f32(channels, data);
                    signal.unpark_only();
                },
                build_err(),
                None,
            )
        };

        let stream = match f32_stream {
            Ok(stream) => stream,
            Err(_) => {
                let bridge = bridge.clone();
                let signal = self.signal.clone();
                let hw_latency_us = hw_latency_us.clone();
                let hw_frames = hw_frames.clone();
                device
                    .build_output_stream(
                        config,
                        move |data: &mut [i16], info: &OutputCallbackInfo| {
                            record_callback(info, data.len() / channels, &hw_latency_us, &hw_frames);
                            bridge.pop_i16(channels, data);
                            signal.unpark_only();
                        },
                        build_err(),
                        None,
                    )
                    .ok()?
            }
        };

        if let Ok(frames) = stream.buffer_size() {
            if frames > 0 {
                hw_frames.store(frames as usize, Relaxed);
            }
        }

        Some(CoreStream { stream, rate, bridge, broken, hw_latency_us, hw_frames, signal: self.signal.clone() })
    }

    fn sleep(&mut self, longest: Option<Duration>) {
        self.signal.sleep(longest);
    }
}

fn record_callback(info: &OutputCallbackInfo, frames: usize, hw_latency_us: &AtomicU64, hw_frames: &AtomicUsize) {
    let ts = info.timestamp();
    let delay = ts.playback.saturating_duration_since(ts.callback);
    hw_latency_us.store(delay.as_micros().min(u64::MAX as u128) as u64, Relaxed);
    if frames > 0 {
        hw_frames.store(frames, Relaxed);
    }
}

struct CoreStream {
    stream: cpal::Stream,
    rate: u32,
    bridge: Arc<Bridge>,
    broken: Arc<AtomicBool>,
    hw_latency_us: Arc<AtomicU64>,
    hw_frames: Arc<AtomicUsize>,
    signal: Arc<Signal>,
}

impl CoreStream {
    /// Frames to keep in the bridge.
    fn level(&self) -> usize {
        pcm::level(self.hw_frames.load(Relaxed), self.rate, self.bridge.capacity())
    }
}

impl Stream for CoreStream {
    fn rate(&self) -> u32 {
        self.rate
    }

    fn size(&self) -> usize {
        self.level() + self.hw_frames.load(Relaxed)
    }

    fn room(&mut self) -> Option<usize> {
        (!self.broken.load(Acquire)).then(|| self.bridge.room(self.level()))
    }

    fn give(&mut self, frames: &[f32]) -> bool {
        if self.broken.load(Acquire) {
            return false;
        }
        self.bridge.push(frames);
        true
    }

    fn start(&mut self) -> bool {
        if self.stream.play().is_ok() {
            true
        } else {
            self.broken.store(true, Release);
            false
        }
    }

    fn stop(&mut self) {
        let _ = self.stream.pause();
        self.bridge.clear();
        self.hw_latency_us.store(0, Relaxed);
    }

    fn wait(&mut self) -> Want {
        let began = Instant::now();
        loop {
            if self.broken.load(Acquire) {
                return Want::Gone;
            }
            if self.signal.take_woken() {
                return Want::Called;
            }
            let level = self.level();
            if self.bridge.room(level) >= self.hw_frames.load(Relaxed).clamp(128, level / 2) {
                return Want::Sound;
            }
            let left = DEAF.saturating_sub(began.elapsed());
            if left.is_zero() {
                self.broken.store(true, Release);
                return Want::Gone;
            }
            thread::park_timeout(left);
        }
    }

    fn latency(&mut self) -> Duration {
        self.bridge.queued_duration(self.rate) + Duration::from_micros(self.hw_latency_us.load(Relaxed))
    }
}

/// Starts the CoreAudio output thread. No device is opened until something plays.
pub fn start(
    feed: Feed,
    choice: Choice,
    tell: impl Fn(Vec<Found>) + Send + 'static,
) -> Result<(Box<dyn Output>, Selector), Error> {
    if !cpal::Host::is_available() {
        return Err(Error("CoreAudio is not available on this system".into()));
    }
    let host = cpal::default_host();
    let shared = Arc::new(Shared::new(choice));
    let signal = Arc::new(Signal::new());
    let for_call = signal.clone();
    let call: Call = Arc::new(move || for_call.notify());
    let selector = Selector { shared: shared.clone(), call };
    let thread = thread::Builder::new()
        .name("output".into())
        .spawn(move || {
            signal.bind();
            let system = CoreAudio::new(host, shared.clone(), signal);
            play(feed, crate::Silent::RATE, system, &shared, tell);
        })
        .map_err(|e| Error(format!("could not start CoreAudio output thread: {e}")))?;
    Ok((Box::new(Device { selector: selector.clone(), thread: Some(thread) }), selector))
}
