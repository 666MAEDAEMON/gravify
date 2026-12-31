//! Per-host concurrency limiting and HTTP 429 `Retry-After` pause with single-probe recovery.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::{Notify, OwnedSemaphorePermit, Semaphore};

struct HostPause {
    paused_until: Option<Instant>,
    probe_in_flight: bool,
}

struct HostState {
    semaphore: Arc<Semaphore>,
    pause: Mutex<HostPause>,
    notify: Notify,
}

impl HostState {
    fn new(max_per_host: usize) -> Self {
        Self {
            semaphore: Arc::new(Semaphore::new(max_per_host.max(1))),
            pause: Mutex::new(HostPause { paused_until: None, probe_in_flight: false }),
            notify: Notify::new(),
        }
    }
}

/// Limits parallel in-flight requests per host and pauses all traffic to a host after HTTP 429.
#[derive(Clone)]
pub struct HostGate {
    max_per_host: usize,
    hosts: Arc<Mutex<HashMap<String, Arc<HostState>>>>,
}

impl HostGate {
    pub fn new(max_per_host: usize) -> Self {
        Self { max_per_host: max_per_host.max(1), hosts: Arc::new(Mutex::new(HashMap::new())) }
    }

    fn state_for(&self, host: &str) -> Arc<HostState> {
        let mut map = self.hosts.lock().unwrap_or_else(|e| e.into_inner());
        map.entry(host.to_string()).or_insert_with(|| Arc::new(HostState::new(self.max_per_host))).clone()
    }

    /// Waits for any host-wide 429 pause (and probe slot) and acquires a per-host concurrency permit.
    pub async fn acquire(&self, host: &str) -> HostPermit {
        let state = self.state_for(host);
        // A request ahead of us in the queue can receive a 429 while we wait.
        let permit = state.semaphore.clone().acquire_owned().await.expect("host semaphore open");
        loop {
            let notified = state.notify.notified();
            let until = {
                let mut pause = state.pause.lock().unwrap_or_else(|e| e.into_inner());
                if pause.probe_in_flight {
                    None
                } else if let Some(until) = pause.paused_until.filter(|until| *until > Instant::now()) {
                    Some(until)
                } else {
                    let is_probe = pause.paused_until.take().is_some();
                    pause.probe_in_flight = is_probe;
                    return HostPermit { state: state.clone(), place: Some(permit), is_probe };
                }
            };
            match until {
                Some(at) => tokio::time::sleep_until(at.into()).await,
                None => notified.await,
            }
        }
    }
}

pub struct HostPermit {
    state: Arc<HostState>,
    place: Option<OwnedSemaphorePermit>,
    is_probe: bool,
}

impl HostPermit {
    /// Somebody else may go. This request is still on its way, and what comes of it still counts.
    pub fn give_back(&mut self) {
        self.place = None;
    }

    /// Records a 429 response for this host, pausing all new requests for `wait` and requiring a probe after.
    pub fn on_rate_limited(self, wait: Duration) {
        let now = Instant::now();
        let until = now.checked_add(wait).unwrap_or(now + Duration::from_secs(86400));
        let mut pause = self.state.pause.lock().unwrap_or_else(|e| e.into_inner());
        pause.paused_until = Some(pause.paused_until.map_or(until, |prev| prev.max(until)));
    }

    pub fn on_complete(mut self) {
        if self.is_probe {
            self.is_probe = false;
            self.state.pause.lock().unwrap_or_else(|e| e.into_inner()).probe_in_flight = false;
            self.state.notify.notify_waiters();
        }
    }
}

impl Drop for HostPermit {
    fn drop(&mut self) {
        if self.is_probe {
            let mut pause = self.state.pause.lock().unwrap_or_else(|e| e.into_inner());
            pause.probe_in_flight = false;
            // A cancelled probe must be replaced. Preserve any newer 429 deadline.
            pause.paused_until.get_or_insert_with(Instant::now);
            drop(pause);
            self.state.notify.notify_waiters();
        }
    }
}

/// Extracts a normalized `host[:port]` key from a URL.
pub fn host_key(raw_url: &str) -> String {
    let Ok(parsed) = url::Url::parse(raw_url) else {
        return "unknown".to_string();
    };
    let host = parsed.host_str().unwrap_or("unknown").to_ascii_lowercase();
    match parsed.port() {
        Some(port) => format!("{host}:{port}"),
        None => host,
    }
}

/// Parses HTTP `Retry-After` as seconds or an HTTP date.
pub fn parse_retry_after(value: &str) -> Option<Duration> {
    let trimmed = value.trim();
    if let Ok(secs) = trimmed.parse::<u64>() {
        return Some(Duration::from_secs(secs));
    }
    let at = httpdate::parse_http_date(trimmed).ok()?;
    Some(at.duration_since(std::time::SystemTime::now()).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn queued_permit_observes_a_new_pause() {
        let gate = HostGate::new(1);
        let first = gate.acquire("host").await;
        let queued = gate.acquire("host");
        tokio::pin!(queued);
        assert!(tokio::time::timeout(Duration::from_millis(5), &mut queued).await.is_err());
        first.on_rate_limited(Duration::from_secs(5));
        assert!(tokio::time::timeout(Duration::from_millis(20), queued).await.is_err());
    }

    #[tokio::test]
    async fn late_rate_limit_survives_an_earlier_successful_probe() {
        let gate = HostGate::new(2);
        let late = gate.acquire("host").await;
        gate.acquire("host").await.on_rate_limited(Duration::ZERO);
        let probe = gate.acquire("host").await;
        late.on_rate_limited(Duration::from_secs(5));
        probe.on_complete();
        assert!(tokio::time::timeout(Duration::from_millis(20), gate.acquire("host")).await.is_err());
    }
}

#[test]
fn retry_after_accepts_http_dates() {
    let future = std::time::SystemTime::now() + Duration::from_secs(60);
    let wait = parse_retry_after(&httpdate::fmt_http_date(future)).unwrap();
    assert!((55..=60).contains(&wait.as_secs()));
}
