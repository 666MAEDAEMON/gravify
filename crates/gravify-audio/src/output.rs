//! Where the frames go. For now there are two outputs without a device: one with a clock and one for tests.

use crate::ring::{Fed, Feed};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub trait Output: Send {
    /// There is something to do again after [`Fed::Resting`].
    fn wake(&self);
    /// What is heard right now, for system mixers that show it.
    fn label(&self, _title: Option<&str>) {}
}

const RATE: u32 = 44100;
const TICK: Duration = Duration::from_millis(10);

/// Takes frames as fast as a device would and throws them away. Opens no device.
pub struct Silent {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Silent {
    pub const RATE: u32 = RATE;

    pub fn start(feed: Feed) -> Box<dyn Output> {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let thread = thread::Builder::new().name("silent output".into()).spawn(move || run(feed, &stopped));
        Box::new(Self { stop, thread: thread.ok() })
    }
}

fn run(mut feed: Feed, stop: &AtomicBool) {
    let mut block = [0.0; 1024];
    let (mut began, mut taken) = (Instant::now(), 0);
    while !stop.load(Ordering::Relaxed) {
        let due = (began.elapsed().as_secs_f64() * f64::from(RATE)) as u64;
        // After a long sleep of the PC there is nothing to catch up on.
        if due - taken > u64::from(RATE) {
            (began, taken) = (Instant::now(), 0);
            continue;
        }
        let mut fed = Fed::Sound;
        while taken < due && fed != Fed::Resting {
            let n = ((due - taken) as usize).min(block.len() / 2);
            fed = feed.fill(&mut block[..n * 2]);
            taken += n as u64;
        }
        if fed == Fed::Resting {
            thread::park();
            // One block at once, so that a skip is not left undone while it stays paused.
            (began, taken) = (Instant::now() - TICK, 0);
        } else {
            thread::park_timeout(TICK);
        }
    }
}

impl Output for Silent {
    fn wake(&self) {
        if let Some(thread) = &self.thread {
            thread.thread().unpark();
        }
    }
}

impl Drop for Silent {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.wake();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Gives the frames to whoever asks, as fast as they are asked for.
#[derive(Clone)]
pub struct Manual(Arc<Mutex<(Feed, Duration)>>);

impl Manual {
    pub fn start(feed: Feed) -> (Self, Box<dyn Output>) {
        let manual = Self(Arc::new(Mutex::new((feed, Duration::ZERO))));
        (manual.clone(), Box::new(manual))
    }

    /// Frames that can be taken. What fades out before a jump is thrown away.
    pub fn waiting(&self) -> usize {
        let feed = &mut self.0.lock().unwrap_or_else(|e| e.into_inner()).0;
        feed.pass();
        feed.waiting()
    }

    pub fn take(&self, out: &mut [f32]) -> Fed {
        let (feed, latency) = &mut *self.0.lock().unwrap_or_else(|e| e.into_inner());
        let fed = feed.fill(out);
        feed.set_latency(*latency);
        fed
    }

    /// From now on it is as if every frame were heard so much later.
    pub fn set_latency(&self, latency: Duration) {
        let (feed, held) = &mut *self.0.lock().unwrap_or_else(|e| e.into_inner());
        if held.is_zero() && !latency.is_zero() {
            feed.follow_latency();
        }
        *held = latency;
        feed.set_latency(latency);
    }
}

impl Output for Manual {
    fn wake(&self) {}
}
