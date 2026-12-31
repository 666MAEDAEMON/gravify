//! Which device plays, and what happens when it goes away, another one is chosen or playback is paused.
//!
//! This part knows nothing of Windows, so that it can be tested without a device.

use crate::output::Output;
use crate::resample::Resampler;
use crate::ring::{Fed, Feed};
use std::sync::atomic::{AtomicBool, Ordering::*};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// When a device could not be opened, for example because another program has it for itself.
const RETRY: Duration = Duration::from_secs(2);
/// Frames that are looked at before the device is started.
const FIRST: usize = 441;

/// Why an audio output could not be started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

/// What the user wants.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Choice {
    /// `None` for the default device of the system.
    pub id: Option<String>,
    /// Only for a device that was chosen, where the system supports it.
    pub exclusive: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub id: String,
    pub name: String,
    /// `false` when it is known but not plugged in.
    pub available: bool,
    /// The default device of the system.
    pub usual: bool,
}

pub(crate) enum Want {
    /// There is room for frames.
    Sound,
    /// Somebody called.
    Called,
    /// The device is gone or has another format now.
    Gone,
}

/// An open device.
pub(crate) trait Stream {
    fn rate(&self) -> u32;
    /// Frames it holds.
    fn size(&self) -> usize;
    /// Frames that can be given now. `None` when it is gone.
    fn room(&mut self) -> Option<usize>;
    fn give(&mut self, frames: &[f32]) -> bool;
    fn start(&mut self) -> bool;
    fn stop(&mut self);
    fn wait(&mut self) -> Want;
    /// How long the frame that was given last waits before it is heard.
    fn latency(&mut self) -> Duration {
        Duration::ZERO
    }
    /// Sets what is heard right now, for system mixers that show it.
    fn set_label(&mut self, _title: Option<&str>) {}
}

pub(crate) trait System {
    type Stream: Stream;
    /// Whether [`Stream::latency`] says something, so that the position can wait for it.
    const LATENCY: bool = false;
    fn list(&mut self) -> Vec<Found>;
    /// The id of the default device.
    fn usual(&mut self) -> Option<String>;
    fn open(&mut self, id: &str, exclusive: bool) -> Option<Self::Stream>;
    /// Until somebody calls.
    fn sleep(&mut self, longest: Option<Duration>);
}

pub type Call = Arc<dyn Fn() + Send + Sync>;

pub(crate) struct Shared {
    wish: Mutex<Choice>,
    /// Another choice, another default device, or something was plugged in or out.
    changed: AtomicBool,
    label: Mutex<Option<String>>,
    label_changed: AtomicBool,
    stop: AtomicBool,
}

impl Shared {
    pub fn new(wish: Choice) -> Self {
        Self {
            wish: Mutex::new(wish),
            changed: AtomicBool::new(true),
            label: Mutex::new(None),
            label_changed: AtomicBool::new(false),
            stop: AtomicBool::new(false),
        }
    }

    pub fn change(&self) {
        self.changed.store(true, Release);
    }

    pub fn label(&self) -> Option<String> {
        self.label.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn set_label(&self, title: Option<&str>) -> bool {
        let mut slot = self.label.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_deref() == title {
            return false;
        }
        *slot = title.map(str::to_owned);
        drop(slot);
        self.label_changed.store(true, Release);
        true
    }
}

/// Chooses the device while it plays.
#[derive(Clone)]
pub struct Selector {
    pub(crate) shared: Arc<Shared>,
    pub(crate) call: Call,
}

impl Selector {
    pub fn choose(&self, choice: Choice) {
        let mut wish = self.shared.wish.lock().unwrap_or_else(|e| e.into_inner());
        if *wish != choice {
            *wish = choice;
            drop(wish);
            self.shared.change();
            (self.call)();
        }
    }
}

pub(crate) struct Device {
    pub selector: Selector,
    pub thread: Option<JoinHandle<()>>,
}

impl Output for Device {
    fn wake(&self) {
        (self.selector.call)();
    }

    fn label(&self, title: Option<&str>) {
        if self.selector.shared.set_label(title) {
            (self.selector.call)();
        }
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        self.selector.shared.stop.store(true, Release);
        self.wake();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Plays on a sound output of this platform (WASAPI on Windows, PulseAudio/PipeWire on Linux,
/// CoreAudio on macOS). No device is opened until something plays.
#[cfg(all(any(windows, target_os = "linux", target_os = "macos"), not(feature = "silent")))]
pub fn start(
    feed: Feed,
    choice: Choice,
    tell: impl Fn(Vec<Found>) + Send + 'static,
) -> Result<(Box<dyn Output>, Selector), Error> {
    #[cfg(windows)]
    {
        Ok(crate::wasapi::start(feed, choice, tell))
    }
    #[cfg(target_os = "linux")]
    {
        crate::pulse::start(feed, choice, tell)
    }
    #[cfg(target_os = "macos")]
    {
        crate::coreaudio::start(feed, choice, tell)
    }
}

/// Frames in the rate of the device.
struct Tap {
    feed: Feed,
    rate: u32,
    /// What was taken to see whether there is anything to play.
    first: Vec<f32>,
    resampler: Option<Resampler>,
    raw: Vec<f32>,
    ready: Vec<f32>,
    /// How the last of what is in `ready` was.
    fed: Fed,
}

impl Tap {
    /// Whether there is anything to do for a device.
    fn wanted(&mut self) -> bool {
        if self.first.is_empty() {
            self.first.resize(FIRST * 2, 0.0);
            if self.feed.fill(&mut self.first) == Fed::Resting {
                self.first.clear();
            }
        }
        !self.first.is_empty()
    }

    /// Nobody can hear it, but whoever paused may not wait for a device for ever.
    fn give_up_if_paused(&mut self) {
        if !self.feed.playing() {
            self.first.resize(FIRST * 2, 0.0);
            while self.feed.fill(&mut self.first) != Fed::Resting {}
            self.first.clear();
        }
    }

    fn fit(&mut self, rate: u32) {
        self.ready.clear();
        self.resampler = (rate != self.rate).then(|| Resampler::new(self.rate, rate));
    }

    /// The frame that was given last is heard after this time.
    fn wait_for(&mut self, latency: Duration) {
        // What was taken and not given yet comes on top.
        let rate = self.resampler.as_ref().map_or(self.rate, Resampler::to);
        let time = |samples: usize, rate: u32| Duration::from_secs_f64((samples / 2) as f64 / f64::from(rate));
        self.feed.set_latency(latency + time(self.first.len(), self.rate) + time(self.ready.len(), rate));
    }

    fn take(&mut self, out: &mut [f32]) -> Fed {
        let Some(resampler) = &mut self.resampler else { return own(&mut self.feed, &mut self.first, out) };
        while self.ready.len() < out.len() {
            self.raw.resize(FIRST * 2, 0.0);
            self.fed = own(&mut self.feed, &mut self.first, &mut self.raw);
            resampler.push(&self.raw, &mut self.ready);
        }
        out.copy_from_slice(&self.ready[..out.len()]);
        self.ready.drain(..out.len());
        self.fed
    }
}

fn own(feed: &mut Feed, first: &mut Vec<f32>, out: &mut [f32]) -> Fed {
    let n = first.len().min(out.len());
    out[..n].copy_from_slice(&first[..n]);
    first.drain(..n);
    if n < out.len() {
        feed.fill(&mut out[n..])
    } else {
        Fed::Sound
    }
}

/// What the log knows of the device. One that breaks many times in a second, or stays away for hours, is written down once.
#[derive(Default)]
struct Told {
    rate: Option<u32>,
    fault: Option<&'static str>,
    /// Frames since the last fault.
    played: usize,
}

impl Told {
    /// Says whether that is worth a line.
    fn opens(&mut self, rate: u32) -> bool {
        self.rate.replace(rate) != Some(rate)
    }

    fn fails(&mut self, how: &'static str) -> bool {
        self.played = 0;
        if self.fault.replace(how) == Some(how) {
            return false;
        }
        self.rate = None;
        true
    }

    /// After a second of sound the next fault is a new one.
    fn plays(&mut self, frames: usize) {
        self.played = self.played.saturating_add(frames);
        if self.rate.is_some_and(|rate| self.played >= rate as usize) {
            self.fault = None;
        }
    }
}

/// Plays until it is told to stop. `tell` hears of every change in the list of devices.
pub(crate) fn play<S: System>(feed: Feed, rate: u32, mut system: S, shared: &Shared, tell: impl Fn(Vec<Found>)) {
    let (raw, ready, first) = (Vec::new(), Vec::new(), Vec::new());
    let mut tap = Tap { feed, rate, first, resampler: None, raw, ready, fed: Fed::Sound };
    if S::LATENCY {
        tap.feed.follow_latency();
    }
    let mut known = None;
    let mut target: Option<(String, bool)> = None;
    let mut stream: Option<S::Stream> = None;
    let (mut running, mut silent, mut block) = (false, 0, Vec::new());
    let mut told = Told::default();
    while !shared.stop.load(Acquire) {
        if shared.changed.swap(false, AcqRel) {
            let (mut found, usual) = (system.list(), system.usual());
            for d in &mut found {
                d.usual = usual.as_ref() == Some(&d.id);
            }
            let wish = shared.wish.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let there = wish.id.filter(|id| found.iter().any(|d| d.available && d.id == *id));
            // As long as the chosen one is not there the sound comes from the default device.
            let new = match there {
                Some(id) => Some((id, wish.exclusive)),
                None => usual.map(|id| (id, false)),
            };
            if new != target {
                (target, stream, running, silent) = (new, None, false, 0);
                tap.wait_for(Duration::ZERO);
            }
            if known.as_ref() != Some(&found) {
                tell(found.clone());
                known = Some(found);
            }
        }
        if !running {
            if !tap.wanted() {
                if target.as_ref().is_some_and(|t| t.1) {
                    // Others may use it while nothing plays.
                    stream = None;
                }
                system.sleep(None);
                continue;
            }
            if stream.is_none() {
                stream = target.as_ref().and_then(|(id, exclusive)| system.open(id, *exclusive));
                let Some(stream) = &mut stream else {
                    let why = if target.is_some() { "cannot be opened" } else { "is not there" };
                    if told.fails(why) {
                        gravify_log::note!("output", "the device {why}");
                    }
                    system.sleep(Some(RETRY));
                    tap.give_up_if_paused();
                    // The device may have come back without a word.
                    shared.change();
                    continue;
                };
                shared.label_changed.swap(false, AcqRel);
                stream.set_label(shared.label().as_deref());
                tap.fit(stream.rate());
                if told.opens(stream.rate()) {
                    let alone = target.as_ref().is_some_and(|t| t.1);
                    gravify_log::note!("output", "the device is open: {} Hz, wanted alone: {alone}", stream.rate());
                }
            }
        }
        let Some(open) = &mut stream else { continue };
        if shared.label_changed.swap(false, AcqRel) {
            open.set_label(shared.label().as_deref());
        }
        let ready = !running || matches!(open.wait(), Want::Sound);
        if shared.label_changed.swap(false, AcqRel) {
            open.set_label(shared.label().as_deref());
        }
        let went = if ready { pass(open, &mut tap, &mut block) } else { open.room().map(|_| (0, Fed::Sound)) };
        let Some((n, fed)) = went.filter(|_| running || open.start()) else {
            if told.fails("broke off") {
                gravify_log::note!("output", "the device broke off");
            }
            (stream, running, silent) = (None, false, 0);
            tap.wait_for(Duration::ZERO);
            shared.change();
            // One that breaks at once must not keep the PC busy.
            system.sleep(Some(Duration::from_millis(50)));
            continue;
        };
        running = true;
        told.plays(n);
        silent = match fed {
            // The end of the fade is still in the first of these blocks.
            Fed::Resting => match block.iter().rev().take_while(|s| **s == 0.0).count() / 2 {
                quiet if quiet >= n => silent + n,
                quiet => quiet,
            },
            _ if n > 0 => 0,
            _ => silent,
        };
        let latency = open.latency();
        // The last sound has left the device, and a wireless one has played it as well.
        if silent >= open.size().max((latency.as_secs_f64() * f64::from(open.rate())) as usize) {
            open.stop();
            tap.wait_for(Duration::ZERO);
            (running, silent) = (false, 0);
        } else {
            tap.wait_for(latency);
        }
    }
    tap.wait_for(Duration::ZERO);
}

fn pass(stream: &mut impl Stream, tap: &mut Tap, block: &mut Vec<f32>) -> Option<(usize, Fed)> {
    let n = stream.room()?;
    block.resize(n * 2, 0.0);
    let fed = if n > 0 { tap.take(block) } else { Fed::Sound };
    stream.give(block).then_some((n, fed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ring::{ring, Feeder, Knobs};
    use std::sync::mpsc::{channel, Receiver, Sender};
    use std::time::Instant;

    const SIZE: usize = 882;

    /// What the test sees and decides.
    #[derive(Default)]
    struct World {
        devices: Vec<(&'static str, u32, bool)>,
        usual: Option<&'static str>,
        /// Another program has this one.
        taken: Option<&'static str>,
        log: Vec<String>,
        heard: Vec<f32>,
        sleeps: usize,
        wakes: usize,
        broken: bool,
        latency: Duration,
        /// Frames the device asks for at a time, if not half of what it holds.
        period: Option<usize>,
        labels: Vec<Option<String>>,
    }

    type Room = Arc<Mutex<World>>;

    struct Fake(Room, Receiver<()>);

    struct Playing {
        world: Room,
        rate: u32,
        id: String,
        started: bool,
    }

    impl Stream for Playing {
        fn rate(&self) -> u32 {
            self.rate
        }
        fn size(&self) -> usize {
            SIZE
        }
        fn room(&mut self) -> Option<usize> {
            let w = self.world.lock().unwrap();
            (!w.broken && w.devices.iter().any(|d| d.0 == self.id && d.2)).then_some(w.period.unwrap_or(SIZE / 2))
        }
        fn give(&mut self, frames: &[f32]) -> bool {
            self.world.lock().unwrap().heard.extend(frames);
            true
        }
        fn start(&mut self) -> bool {
            self.started = true;
            self.world.lock().unwrap().log.push(format!("start {}", self.id));
            true
        }
        fn stop(&mut self) {
            assert!(std::mem::take(&mut self.started));
            self.world.lock().unwrap().log.push("stop".into());
        }
        fn wait(&mut self) -> Want {
            assert!(self.started);
            std::thread::sleep(Duration::from_millis(1));
            let mut w = self.world.lock().unwrap();
            w.wakes += 1;
            if w.broken {
                Want::Gone
            } else {
                Want::Sound
            }
        }
        fn latency(&mut self) -> Duration {
            self.world.lock().unwrap().latency
        }
        fn set_label(&mut self, title: Option<&str>) {
            self.world.lock().unwrap().labels.push(title.map(str::to_owned));
        }
    }

    impl Drop for Playing {
        fn drop(&mut self) {
            self.world.lock().unwrap().log.push(format!("close {}", self.id));
        }
    }

    impl System for Fake {
        type Stream = Playing;
        const LATENCY: bool = true;
        fn list(&mut self) -> Vec<Found> {
            let found =
                |d: &(&str, u32, bool)| Found { id: d.0.into(), name: d.0.into(), available: d.2, usual: false };
            self.0.lock().unwrap().devices.iter().map(found).collect()
        }
        fn usual(&mut self) -> Option<String> {
            self.0.lock().unwrap().usual.map(Into::into)
        }
        fn open(&mut self, id: &str, exclusive: bool) -> Option<Playing> {
            let mut w = self.0.lock().unwrap();
            w.broken = false;
            let rate = w.devices.iter().find(|d| d.0 == id && d.2 && w.taken != Some(d.0))?.1;
            w.log.push(format!("open {id}{}", if exclusive { " alone" } else { "" }));
            Some(Playing { world: self.0.clone(), rate, id: id.into(), started: false })
        }
        fn sleep(&mut self, longest: Option<Duration>) {
            self.0.lock().unwrap().sleeps += 1;
            match longest {
                // Nobody wants to wait for that in a test.
                Some(time) => drop(self.1.recv_timeout(time / 20)),
                None => drop(self.1.recv()),
            }
            self.0.lock().unwrap().wakes += 1;
        }
    }

    struct Stage {
        world: Room,
        feeder: Feeder,
        knobs: Knobs,
        device: Device,
        told: Receiver<Vec<Found>>,
    }

    fn stage(devices: &[(&'static str, u32, bool)]) -> Stage {
        let usual = devices.first().map(|d| d.0);
        let world = Arc::new(Mutex::new(World { devices: devices.to_vec(), usual, ..World::default() }));
        let (feeder, knobs, feed) = ring(1 << 16, 44100, 1.0);
        let (called, calls): (Sender<()>, _) = channel();
        let called = Mutex::new(called);
        let call: Call = Arc::new(move || {
            let _ = called.lock().unwrap().send(());
        });
        let shared = Arc::new(Shared::new(Choice::default()));
        let (tx, told) = channel();
        let (system, for_thread) = (Fake(world.clone(), calls), shared.clone());
        let thread = std::thread::spawn(move || play(feed, 44100, system, &for_thread, |list| drop(tx.send(list))));
        let device = Device { selector: Selector { shared, call }, thread: Some(thread) };
        Stage { world, feeder, knobs, device, told }
    }

    impl Stage {
        fn sound(&mut self, on: bool) {
            self.feeder.write(&[0.5; 40_000]);
            self.knobs.play(on);
            self.device.wake();
        }

        fn until(&self, what: &str, is: impl Fn(&World) -> bool) {
            let began = Instant::now();
            while !is(&self.world.lock().unwrap()) {
                assert!(began.elapsed() < Duration::from_secs(10), "{what}: {:?}", self.world.lock().unwrap().log);
                std::thread::sleep(Duration::from_millis(1));
            }
        }

        fn log(&self) -> Vec<String> {
            std::mem::take(&mut self.world.lock().unwrap().log)
        }

        fn change(&self, change: impl FnOnce(&mut World)) {
            change(&mut self.world.lock().unwrap());
            self.device.selector.shared.change();
            self.device.wake();
        }
    }

    fn chosen(id: &str, exclusive: bool) -> Choice {
        Choice { id: Some(id.into()), exclusive }
    }

    #[test]
    fn paused_means_no_open_device_and_no_wake() {
        let mut s = stage(&[("a", 44100, true)]);
        assert_eq!(s.told.recv_timeout(Duration::from_secs(5)).unwrap().len(), 1);
        s.sound(false);
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(s.log(), [""; 0], "nothing is opened before something plays");
        s.sound(true);
        s.until("it plays", |w| w.heard.len() > 5000);
        s.knobs.play(false);
        s.until("it stops", |w| w.log.last().is_some_and(|l| l == "stop"));
        assert_eq!(s.log(), ["open a", "start a", "stop"]);
        let tail = s.world.lock().unwrap().heard.iter().rev().take_while(|v| **v == 0.0).count();
        assert!(tail >= SIZE * 2, "the last sound was played before it stopped: {tail}");
        std::thread::sleep(Duration::from_millis(20));
        let wakes = s.world.lock().unwrap().wakes;
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(s.world.lock().unwrap().wakes, wakes);
        s.sound(true);
        s.until("it goes on", |w| w.log.len() == 1);
        assert_eq!(s.log(), ["start a"], "the same device goes on");
    }

    #[test]
    fn an_exclusive_device_is_given_back_in_a_pause() {
        let mut s = stage(&[("a", 44100, true), ("b", 44100, true)]);
        s.device.selector.choose(chosen("b", true));
        s.sound(true);
        s.until("it plays", |w| w.heard.len() > 5000);
        s.knobs.play(false);
        s.until("it is closed", |w| w.log.last().is_some_and(|l| l == "close b"));
        let log = s.log();
        assert_eq!(log[log.len() - 4..], ["open b alone", "start b", "stop", "close b"]);
        s.sound(true);
        s.until("it is back", |w| w.log.len() == 2);
        assert_eq!(s.log(), ["open b alone", "start b"]);
    }

    #[test]
    fn it_follows_the_default_device_unless_one_is_chosen() {
        let mut s = stage(&[("a", 44100, true), ("b", 44100, true)]);
        s.sound(true);
        s.until("a plays", |w| w.log.len() == 2);
        s.change(|w| w.usual = Some("b"));
        s.until("b plays", |w| w.log.len() == 5);
        assert_eq!(s.log(), ["open a", "start a", "close a", "open b", "start b"]);
        s.device.selector.choose(chosen("a", false));
        s.until("a plays", |w| w.log.len() == 3);
        assert_eq!(s.log(), ["close b", "open a", "start a"]);
        s.told.try_iter().for_each(drop);
        s.change(|w| w.usual = Some("a"));
        let told = s.told.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(told.iter().map(|d| d.usual).collect::<Vec<_>>(), [true, false]);
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(s.log(), [""; 0]);
    }

    #[test]
    fn a_device_that_is_pulled_out_and_put_back() {
        let mut s = stage(&[("a", 44100, true), ("usb", 44100, true)]);
        s.device.selector.choose(chosen("usb", true));
        s.sound(true);
        s.until("usb plays", |w| w.log.last().is_some_and(|l| l == "start usb"));
        s.log();
        s.told.try_iter().for_each(drop);
        // The stream breaks before Windows tells of it.
        s.world.lock().unwrap().devices[1].2 = false;
        s.until("a plays", |w| w.log.last().is_some_and(|l| l == "start a"));
        assert_eq!(s.log(), ["close usb", "open a", "start a"]);
        assert!(!s.told.recv_timeout(Duration::from_secs(5)).unwrap()[1].available);
        s.change(|w| w.devices[1].2 = true);
        s.until("usb plays again", |w| w.log.len() == 3);
        assert_eq!(s.log(), ["close a", "open usb alone", "start usb"]);
    }

    #[test]
    fn without_a_device_nothing_is_lost() {
        let mut s = stage(&[("a", 44100, true)]);
        s.world.lock().unwrap().taken = Some("a");
        s.sound(true);
        std::thread::sleep(Duration::from_millis(250));
        assert!(s.knobs.heard() <= FIRST as u64);
        // It can be paused all the same.
        s.knobs.play(false);
        s.device.wake();
        std::thread::sleep(Duration::from_millis(250));
        let sleeps = s.world.lock().unwrap().sleeps;
        std::thread::sleep(Duration::from_millis(250));
        assert_eq!(s.world.lock().unwrap().sleeps, sleeps, "no more tries in a pause");
        s.world.lock().unwrap().taken = None;
        s.sound(true);
        s.until("it plays", |w| w.log == ["open a", "start a"]);
    }

    #[test]
    fn another_rate_sounds_the_same() {
        let mut s = stage(&[("a", 48000, true)]);
        let wave = |i: usize| (std::f64::consts::TAU * 1000.0 * i as f64 / 44100.0).sin() as f32 * 0.5;
        s.feeder.write(&(0..60_000).flat_map(|i| [wave(i); 2]).collect::<Vec<_>>());
        s.knobs.play(true);
        s.device.wake();
        s.until("a second", |w| w.heard.len() > 96_000);
        let heard = s.world.lock().unwrap().heard.clone();
        // After the fade in.
        for i in 3000..40_000 {
            let want = (std::f64::consts::TAU * 1000.0 * i as f64 / 48000.0).sin() as f32 * 0.5;
            assert!((heard[i * 2] - want).abs() < 0.002, "{i}: {} {want}", heard[i * 2]);
        }
    }

    #[test]
    fn a_stream_that_breaks_is_opened_again() {
        let mut s = stage(&[("a", 44100, true)]);
        s.sound(true);
        s.until("it plays", |w| w.log.len() == 2);
        s.world.lock().unwrap().broken = true;
        s.until("it plays again", |w| w.log.len() == 5);
        assert_eq!(s.log(), ["open a", "start a", "close a", "open a", "start a"]);
    }

    #[test]
    fn with_a_wireless_device_the_position_never_goes_back_and_the_end_is_heard() {
        const LATE: u64 = 44100 / 5;
        let mut s = stage(&[("a", 44100, true)]);
        s.world.lock().unwrap().latency = Duration::from_millis(200);
        s.sound(true);
        let last = std::cell::Cell::new(0);
        let follow = |what: &str, is: &dyn Fn(&World, u64) -> bool| {
            s.until(what, |w| {
                let now = s.knobs.sounding();
                assert!(now >= last.replace(now) && now <= s.knobs.heard(), "{what}: {now}");
                is(w, now)
            });
        };
        follow("it is heard later", &|w, now| now > 2000 && w.heard.len() as u64 / 2 >= now + LATE);
        s.knobs.play(false);
        follow("it stops", &|w, _| w.log.last().is_some_and(|l| l == "stop"));
        std::thread::sleep(Duration::from_millis(20));
        let paused = s.knobs.heard();
        assert_eq!(s.knobs.sounding(), paused, "everything was heard");
        let given = s.world.lock().unwrap().heard.len();
        let tail = s.world.lock().unwrap().heard.iter().rev().take_while(|v| **v == 0.0).count() as u64 / 2;
        assert!(tail >= LATE, "the last sound was still on its way: {tail}");
        s.knobs.play(true);
        s.device.wake();
        follow("it goes on", &|w, now| {
            // Nothing new comes out before the latency is over.
            assert!((w.heard.len() - given) as u64 / 2 >= LATE || now == paused);
            now > paused + 1000
        });
    }

    #[test]
    fn a_pause_ends_whatever_the_rate_and_the_period() {
        for (rate, period) in [(44100, 300), (48000, 128), (96000, 256)] {
            let mut s = stage(&[("a", rate, true)]);
            s.world.lock().unwrap().period = Some(period);
            s.sound(true);
            s.until("it plays", |w| w.heard.len() > 5000);
            s.knobs.play(false);
            s.until("it stops", |w| w.log.last().is_some_and(|l| l == "stop"));
            let tail = s.world.lock().unwrap().heard.iter().rev().take_while(|v| **v == 0.0).count() / 2;
            assert!(tail >= SIZE, "{rate} {period}: the end of the fade was cut off, {tail}");
        }
    }

    #[test]
    fn labels_reach_the_open_stream_and_follow_device_switches() {
        let mut s = stage(&[("a", 44100, true), ("b", 44100, true)]);
        s.device.label(Some("First Song"));
        s.sound(true);
        s.until("first label", |w| w.labels == [Some("First Song".into())]);
        s.device.label(Some("Second Song"));
        s.until("second label", |w| w.labels == [Some("First Song".into()), Some("Second Song".into())]);
        s.change(|w| w.usual = Some("b"));
        s.until("reapplied on b", |w| w.labels.len() == 3);
        assert_eq!(s.world.lock().unwrap().labels[2].as_deref(), Some("Second Song"));
    }

    #[test]
    fn all_devices_disappearing_and_coming_back_recovers_cleanly() {
        let mut s = stage(&[("a", 44100, true)]);
        s.sound(true);
        s.until("a plays", |w| w.log == ["open a", "start a"]);
        s.log();
        s.change(|w| {
            w.devices.clear();
            w.usual = None;
        });
        s.until("a closed", |w| w.log == ["close a"]);
        s.log();
        s.change(|w| {
            w.devices.push(("b", 44100, true));
            w.usual = Some("b");
        });
        s.until("b plays", |w| w.log == ["open b", "start b"]);
    }

    /// Two songs of a mix lie over each other when the default device changes, and again when a stream breaks. The old
    /// one is silent and every sample of the new one tells its frame.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_device_that_changes_between_two_songs_leaves_nothing_out() {
        use crate::stream::{Later, Reader};
        use crate::transition::{Lane, Transition};
        use crate::{Handover, Player, Request};
        let song = |sample: fn(usize) -> i16| -> Request {
            let data: Vec<u8> = (0..44_100 * 9).flat_map(|i| [sample(i).to_le_bytes(); 2]).flatten().collect();
            let head = |n: u32| n.to_le_bytes();
            let size = data.len() as u32;
            let head: Vec<u8> = [&b"RIFF"[..], &head(36 + size), b"WAVEfmt ", &head(16), &[1, 0, 2, 0], &head(44_100)]
                .into_iter()
                .chain([&head(44_100 * 4)[..], &[4, 0, 16, 0], b"data", &head(size)])
                .flatten()
                .copied()
                .collect();
            let file: Arc<[u8]> = [head, data].concat().into();
            let open = Arc::new(move |_| -> Later<_> {
                let reader = Reader::memory(file.clone());
                Box::pin(async move { Ok(reader.into()) })
            });
            let id = format!("{}", sample(1)).into();
            Request { id, title: None, duration: None, spoken: false, costly: false, open }
        };
        let devices = vec![("a", 44_100, true), ("b", 44_100, true)];
        let world = Arc::new(Mutex::new(World { devices, usual: Some("a"), ..World::default() }));
        let shared = Arc::new(Shared::new(Choice::default()));
        let (called, calls): (Sender<()>, _) = channel();
        let called = Mutex::new(called);
        let call: Call = Arc::new(move || called.lock().unwrap().send(()).unwrap_or_default());
        let selector = Selector { shared: shared.clone(), call };
        let (system, all, chosen) = (Fake(world.clone(), calls), shared.clone(), selector.clone());
        let output = move |feed| -> Box<dyn Output> {
            let thread = std::thread::spawn(move || play(feed, 44_100, system, &all, |_| {}));
            Box::new(Device { selector: chosen, thread: Some(thread) })
        };
        let player = Player::start(tokio::runtime::Handle::current(), 44_100, 1.0, output, Arc::new(|| {})).unwrap();
        let flat = Transition {
            old: Lane::default(),
            new: Lane::default(),
            ..Transition::new(Duration::from_secs(4), Duration::from_secs(1), Duration::from_secs(4))
        };
        player.load(song(|_| 0), Duration::ZERO, false);
        player.follow_with(Some(song(|i| (i % 30_000) as i16 + 1)), Handover::Mixed(Arc::new(flat)));
        std::thread::sleep(Duration::from_millis(100));
        player.play();
        let until = |starts: u64, seconds: f64| {
            let began = Instant::now();
            while player.state().starts < starts || player.state().position.as_secs_f64() < seconds {
                assert!(
                    began.elapsed() < Duration::from_secs(20),
                    "{:?} {:?}",
                    player.state(),
                    world.lock().unwrap().log
                );
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        let change = |to: &dyn Fn(&mut World)| {
            to(&mut world.lock().unwrap());
            shared.change();
            (selector.call)();
        };
        until(2, 1.5);
        change(&|w| w.usual = Some("b"));
        until(2, 2.5);
        change(&|w| w.broken = true);
        until(2, 3.5);
        let log = world.lock().unwrap().log.clone();
        assert_eq!(log, ["open a", "start a", "close a", "open b", "start b", "close b", "open b", "start b"]);
        assert_eq!(player.state().starts, 2);
        drop(player);
        let heard = world.lock().unwrap().heard.clone();
        // An output that had to wait gives silence and comes back softly, but it goes on with the next frame.
        let sound = heard.iter().step_by(2).filter(|s| **s != 0.0);
        let places = sound.enumerate().map(|(i, s)| ((s * 32768.0).round() as i64 - i as i64).rem_euclid(30_000));
        let mut runs: Vec<(i64, usize)> = Vec::new();
        for place in places {
            match runs.last_mut().filter(|r| r.0 == place) {
                Some(run) => run.1 += 1,
                None => runs.push((place, 1)),
            }
        }
        runs.retain(|r| r.1 > 2000);
        let first = runs[0].0;
        assert!(runs.iter().map(|r| r.1).sum::<usize>() > 44_100 * 2);
        assert!(runs.iter().all(|r| (r.0 - first).abs() <= 2), "{runs:?}");
    }

    /// The log would be nothing but these lines.
    #[test]
    fn a_device_that_breaks_again_and_again_is_told_once() {
        let mut told = Told::default();
        let mut lines = 0;
        for _ in 0..100 {
            lines += u32::from(told.opens(48_000)) + u32::from(told.fails("broke off"));
            told.plays(441);
        }
        assert!(lines <= 3, "{lines} lines");
        // It played well for a while. That it breaks then is news.
        told.opens(48_000);
        (0..200).for_each(|_| told.plays(441));
        assert!(told.fails("broke off") && told.fails("cannot be opened") && told.opens(48_000));
    }
}
