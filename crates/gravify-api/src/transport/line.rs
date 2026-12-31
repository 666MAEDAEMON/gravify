//! Which connection a request goes out on, and what happens once nothing is heard on it any more.
//!
//! After sleep, a change of the network or in a router that forgot it, a connection can be up and dead. All requests to
//! a server share one (HTTP/2), so all of them wait, and a new try on the same connection waits again.
//!
//! Silence is no proof: the server may think, or the line may be slow. So the first try goes on. One request of those
//! that wait goes out a second time on a new connection, and the try that hears something first stays. The other ends
//! there, because on a slow line two answers would share the little there is. The rest of the requests wait to see
//! whether the new connection answers, and only then follow. As long as nothing is heard, one goes out after each pause,
//! and the pauses grow. What failed is tried again as if there were one connection.
//!
//! Pings would show the server something new, and hyper gives a connection up when the answer to one is late, even while
//! other bytes arrive. On a slow line it waits behind those bytes, and a living connection with all its requests ends.

use crate::error::ApiError;
use std::collections::HashMap;
use std::future::{poll_fn, Future};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::sync::watch;
use tokio::time::Instant;

/// `C` is an HTTP client with its connections.
pub(super) struct Lines<C> {
    first: C,
    make: Box<dyn Fn() -> Option<C> + Send + Sync>,
    /// How long a line may be silent.
    silence: Duration,
    /// The longest pause between two requests to a server that says nothing.
    longest: Duration,
    hosts: Mutex<HashMap<String, Arc<Host<C>>>>,
}

struct Host<C> {
    now: Mutex<Now<C>>,
    /// The server was heard again, or the line is another one.
    news: watch::Sender<()>,
}

struct Now<C> {
    line: Arc<Line<C>>,
    /// Lines in a row that were given up, with nothing heard since.
    silences: u32,
    /// The server asked to be left alone until then.
    rest: Option<Instant>,
}

struct Line<C> {
    client: C,
    marks: Mutex<Marks>,
}

#[derive(Default)]
struct Marks {
    /// Tries without an end.
    waiting: usize,
    /// Since when somebody waits and nothing is heard, and how long that was before.
    since: Option<Instant>,
    quiet: Duration,
    /// One connection for all (HTTP/2): what one try hears shows that the others are not lost either.
    shared: bool,
    first_try: Option<Instant>,
    heard_at: Option<Instant>,
}

impl Marks {
    fn quiet(&self, now: Instant) -> Duration {
        self.quiet + self.since.map_or(Duration::ZERO, |since| now.saturating_duration_since(since))
    }
}

/// One request on its way.
pub(super) struct Try<C> {
    host: Arc<Host<C>>,
    line: Arc<Line<C>>,
    sent_at: Instant,
    heard_at: Mutex<Instant>,
    /// Its answer has begun, since the last time that the request was sent.
    begun: AtomicBool,
    /// The server lives and refuses. That is no reason to end another try.
    turned_away: AtomicBool,
    /// It was not dropped on its way.
    ended: AtomicBool,
}

enum Next<C> {
    Send(Arc<Try<C>>),
    At(Instant),
    /// There is nothing to do before there are news.
    Wait,
    /// This try will hardly be answered any more, and there is no other. Somebody else may go instead.
    Lost,
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

impl<C: Clone> Lines<C> {
    pub fn new(
        first: C,
        make: impl Fn() -> Option<C> + Send + Sync + 'static,
        silence: Duration,
        longest: Duration,
    ) -> Self {
        Self { first, make: Box::new(make), silence, longest: longest.max(silence), hosts: Mutex::default() }
    }

    fn host(&self, name: &str) -> Arc<Host<C>> {
        let mut hosts = lock(&self.hosts);
        if let Some(host) = hosts.get(name) {
            return host.clone();
        }
        let line = Line { client: self.first.clone(), marks: Mutex::default() };
        let now = Now { line: Arc::new(line), silences: 0, rest: None };
        let host = Arc::new(Host { now: Mutex::new(now), news: watch::Sender::new(()) });
        hosts.insert(name.into(), host.clone());
        host
    }

    fn pause(&self, silences: u32) -> Duration {
        self.silence.saturating_mul(1 << silences.min(8)).min(self.longest)
    }

    fn replace(&self, host: &Host<C>, now: &mut Now<C>) {
        let client = (self.make)().unwrap_or_else(|| now.line.client.clone());
        now.line = Arc::new(Line { client, marks: Mutex::default() });
        now.silences = now.silences.saturating_add(1);
        host.news.send_replace(());
    }

    fn start(host: &Arc<Host<C>>, now: &Now<C>) -> Next<C> {
        let at = Instant::now();
        let mut marks = lock(&now.line.marks);
        marks.waiting += 1;
        marks.since.get_or_insert(at);
        marks.first_try.get_or_insert(at);
        drop(marks);
        let (host, line) = (host.clone(), now.line.clone());
        Next::Send(Arc::new(Try {
            host,
            line,
            sent_at: at,
            heard_at: Mutex::new(at),
            begun: AtomicBool::default(),
            turned_away: AtomicBool::default(),
            ended: AtomicBool::default(),
        }))
    }

    fn next(&self, host: &Arc<Host<C>>, on_its_way: Option<&Try<C>>, most: usize, sent: usize) -> Next<C> {
        let mut now = lock(&host.now);
        let at = Instant::now();
        let pause = self.pause(now.silences);
        let Some(one) = on_its_way else {
            // Something new, or again after an error. Not on a line that was silent for everybody before.
            if lock(&now.line.marks).quiet(at) >= pause {
                self.replace(host, &mut now);
            }
            return Self::start(host, &now);
        };
        let current = Arc::ptr_eq(&one.line, &now.line);
        let silent_at = one.silent_at(at, if current { pause } else { self.silence });
        if at < silent_at {
            return Next::At(silent_at);
        }
        if current {
            self.replace(host, &mut now);
        }
        if sent >= most {
            // It cannot look at the new line itself. The first place for somebody who can, the others once it is well.
            return if current || now.silences == 0 { Next::Lost } else { Next::Wait };
        }
        let first_try = lock(&now.line.marks).first_try;
        let turn = match first_try {
            Some(first) if now.silences > 0 => first + self.pause(now.silences),
            _ => at,
        };
        let turn = now.rest.map_or(turn, |rest| rest.max(turn));
        if at < turn {
            return Next::At(turn);
        }
        if now.silences > 0 && first_try.is_some() {
            self.replace(host, &mut now);
        }
        Self::start(host, &now)
    }

    /// Sends a request, and again on a new connection when nothing is heard. At most `most` times: 1 for everything that
    /// must not arrive twice. Another try after an error is up to the caller, who does not wait here for a turn.
    /// `send` tells its try about everything that arrives. `lost` is called, once or more, when no answer is likely any
    /// more and others may go. The second value is how often it was sent.
    pub async fn ask<T, F: Future<Output = Result<T, ApiError>>>(
        &self,
        host: &str,
        most: usize,
        send: impl Fn(C, Arc<Try<C>>) -> F,
        mut lost: impl FnMut(),
    ) -> (Result<T, ApiError>, usize) {
        let host = self.host(host);
        let mut news = host.news.subscribe();
        let mut running = Running(Vec::new());
        let mut sent = 0;
        let mut refusal = None;
        loop {
            running.drop_needless();
            let at = match self.next(&host, running.last(), most, sent) {
                Next::Send(one) => {
                    sent += 1;
                    for sent in &running.0 {
                        sent.one.begun.store(false, Relaxed);
                    }
                    let answer = Box::pin(send(one.line.client.clone(), one.clone()));
                    running.0.push(Sent { one: one.clone(), answer, _end: End(one) });
                    continue;
                }
                Next::At(at) => Some(at),
                Next::Wait => None,
                Next::Lost => {
                    lost();
                    None
                }
            };
            tokio::select! {
                biased;
                (one, end) = poll_fn(|cx| running.poll(cx)) => match end {
                    // Another try may still be answered.
                    Err(_) if !running.0.is_empty() => {}
                    // The older one may get a better answer. When it is the older one that is turned away, that is how
                    // it would have ended alone.
                    Ok(answer)
                        if one.turned_away.load(Relaxed)
                            && running.0.first().is_some_and(|older| older.one.sent_at < one.sent_at) =>
                    {
                        refusal = Some(answer);
                    }
                    Ok(answer) => return (Ok(answer), sent),
                    Err(e) => return (refusal.ok_or(e), sent),
                },
                _ = news.changed() => {}
                () = tokio::time::sleep_until(at.unwrap_or_else(Instant::now)), if at.is_some() => {}
            }
        }
    }
}

impl<C> Try<C> {
    /// Something arrived. `shared`: on a connection that carries the other requests to this server too.
    pub fn heard(&self, shared: bool) {
        let at = Instant::now();
        *lock(&self.heard_at) = at;
        self.begun.store(!self.turned_away.load(Relaxed), Relaxed);
        let mut now = lock(&self.host.now);
        let mut marks = lock(&self.line.marks);
        marks.shared = shared;
        marks.quiet = Duration::ZERO;
        marks.since = Some(at);
        marks.heard_at = Some(at);
        drop(marks);
        if std::mem::take(&mut now.silences) > 0 {
            // The old line was only slow, and perhaps there is no way to a new one.
            if lock(&now.line.marks).heard_at.is_none() {
                now.line = self.line.clone();
            }
            self.host.news.send_replace(());
        }
    }

    /// The server refuses for now (408, 429, 5xx). Nothing goes out a second time before `wait` is over.
    pub fn turned_away(&self, wait: Duration) {
        self.turned_away.store(true, Relaxed);
        let until = Instant::now().checked_add(wait);
        let mut now = lock(&self.host.now);
        now.rest = now.rest.max(until);
    }

    fn silent_at(&self, now: Instant, pause: Duration) -> Instant {
        let marks = lock(&self.line.marks);
        if marks.shared {
            now + pause.saturating_sub(marks.quiet(now))
        } else {
            *lock(&self.heard_at) + pause
        }
    }
}

struct Sent<C, F> {
    one: Arc<Try<C>>,
    answer: Pin<Box<F>>,
    _end: End<C>,
}

/// The tries of one request, the oldest first.
struct Running<C, F>(Vec<Sent<C, F>>);

impl<C, F: Future> Running<C, F> {
    fn last(&self) -> Option<&Try<C>> {
        self.0.last().map(|sent| &*sent.one)
    }

    /// The old connection was only slow: others heard something on it after this request went out again.
    fn drop_needless(&mut self) {
        let Some(last) = self.last().map(|one| one.sent_at) else { return };
        let lives = |sent: &Sent<C, F>| {
            let marks = lock(&sent.one.line.marks);
            marks.shared && marks.heard_at.is_some_and(|at| at > last)
        };
        if let Some(at) = self.0[..self.0.len() - 1].iter().position(lives) {
            // Older ones may still be answered too, and sooner.
            self.0.truncate(at + 1);
        }
    }

    fn poll(&mut self, cx: &mut Context<'_>) -> Poll<(Arc<Try<C>>, F::Output)> {
        for at in 0..self.0.len() {
            if let Poll::Ready(end) = self.0[at].answer.as_mut().poll(cx) {
                self.0[at].one.ended.store(true, Relaxed);
                let one = self.0.remove(at).one;
                return Poll::Ready((one, end));
            }
            if self.0[at].one.begun.load(Relaxed) {
                self.0.swap(0, at);
                self.0.truncate(1);
                break;
            }
        }
        Poll::Pending
    }
}

struct End<C>(Arc<Try<C>>);

impl<C> Drop for End<C> {
    fn drop(&mut self) {
        let Try { host, line, ended, .. } = &*self.0;
        let now = lock(&host.now);
        let mut marks = lock(&line.marks);
        marks.waiting -= 1;
        if marks.waiting > 0 {
            return;
        }
        marks.quiet = marks.quiet(Instant::now());
        marks.since = None;
        // Nobody wants it any more, and nobody else is there to find out whether this line is well.
        let open = now.silences > 0 && marks.heard_at.is_none() && Arc::ptr_eq(line, &now.line);
        if open && !ended.load(Relaxed) {
            marks.first_try = None;
            host.news.send_replace(());
        }
    }
}

#[cfg(test)]
mod compare;
#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::future::join_all;
    use std::sync::atomic::AtomicUsize;

    const HOST: &str = "https://a.test";

    fn secs(s: f64) -> Duration {
        Duration::from_secs_f64(s)
    }

    /// The clients are numbers: 0 is the first line. When and on which line something was sent.
    struct Bench {
        lines: Lines<usize>,
        start: Instant,
        sent: Mutex<Vec<(f64, usize)>>,
    }

    impl Bench {
        fn new() -> Self {
            let made = AtomicUsize::new(0);
            let make = move || Some(made.fetch_add(1, Relaxed) + 1);
            Self { lines: Lines::new(0, make, secs(10.), secs(30.)), start: Instant::now(), sent: Mutex::default() }
        }

        fn now(&self) -> f64 {
            (self.start.elapsed().as_secs_f64() * 10.).round() / 10.
        }

        /// As `LiveTransport` asks: a try ends after 30 s, `most` tries in all. Gives the time of the end.
        async fn ask(
            &self,
            most: usize,
            answers: impl Fn(usize) -> Option<f64>,
            lost: impl FnMut() + Clone,
        ) -> (f64, bool) {
            let answers = &answers;
            let mut used = 0;
            loop {
                let send = |line: usize, one: Arc<Try<usize>>| async move {
                    lock(&self.sent).push((self.now(), line));
                    let think = answers(line).unwrap_or(f64::INFINITY);
                    tokio::time::sleep(secs(think.min(30.))).await;
                    if think > 30. {
                        return Err(ApiError::Network("too late".into()));
                    }
                    one.heard(true);
                    Ok(())
                };
                let (end, sent) = self.lines.ask(HOST, most - used, send, lost.clone()).await;
                used += sent;
                if end.is_ok() || used >= most {
                    return (self.now(), end.is_ok());
                }
                tokio::time::sleep(secs(0.2)).await;
            }
        }

        async fn reads(&self, n: usize, answers: impl Fn(usize) -> Option<f64> + Copy) -> Vec<(f64, bool)> {
            join_all((0..n).map(|_| self.ask(3, answers, || ()))).await
        }

        fn sent(&self) -> Vec<(f64, usize)> {
            lock(&self.sent).clone()
        }
    }

    #[tokio::test(start_paused = true)]
    async fn one_tries_a_new_line_and_the_others_follow() {
        let bench = Bench::new();
        bench.reads(1, |_| Some(0.1)).await;
        lock(&bench.sent).clear();
        let dead = |line| (line > 0).then_some(0.5);
        let late = async {
            tokio::time::sleep(secs(9.)).await;
            bench.ask(3, dead, || ()).await
        };
        let (six, late) = tokio::join!(bench.reads(6, dead), late);
        // The first hears after 10.1 + 0.5 s, the others half a second after it. So does the one that came late.
        for (at, ok) in six.into_iter().chain([late]) {
            assert!(ok && (10.6..=11.2).contains(&at), "{at}");
        }
        let sent = bench.sent();
        assert_eq!(sent.len(), 14);
        assert_eq!(sent.iter().filter(|(at, line)| *line == 1 && *at < 10.5).count(), 1, "{sent:?}");
        // Whoever comes now has no old line to wait for.
        assert!(bench.ask(3, dead, || ()).await.0 <= 11.8);
    }

    #[tokio::test(start_paused = true)]
    async fn a_server_that_thinks_gets_its_answer_through() {
        for (think, more) in [(8., 0), (9.9, 0), (12., 1), (25., 1)] {
            let bench = Bench::new();
            let all = bench.reads(6, |_| Some(think)).await;
            assert_eq!(all, vec![(think, true); 6]);
            assert_eq!(bench.sent().len(), 6 + more, "{think} s: {:?}", bench.sent());
        }
    }

    /// Six answers come one behind the other over a slow line. The one that went out twice is the last of them.
    #[tokio::test(start_paused = true)]
    async fn a_line_that_is_heard_again_needs_no_second_try() {
        let bench = Bench::new();
        bench.reads(1, |_| Some(0.1)).await;
        lock(&bench.sent).clear();
        // They wake in the order in which they began, so the first one is the one that tries.
        let all = (0..6).map(|n| bench.ask(3, move |_| Some(27. - 3. * n as f64), || ()));
        for (n, (at, ok)) in join_all(all).await.into_iter().enumerate() {
            assert!(ok && at <= 27.2 - 3. * n as f64, "{n}: {at}");
        }
        assert_eq!(bench.sent().len(), 7, "{:?}", bench.sent());
    }

    /// Two answers at once would each get half of a slow line.
    #[tokio::test(start_paused = true)]
    async fn the_try_that_hears_first_is_the_only_one_left() {
        for first in [true, false] {
            let bench = Bench::new();
            let ended = Mutex::new(Vec::new());
            let send = |line: usize, one: Arc<Try<usize>>| {
                let ended = &ended;
                async move {
                    struct Note<'a>(&'a Mutex<Vec<(usize, Instant)>>, usize);
                    impl Drop for Note<'_> {
                        fn drop(&mut self) {
                            lock(self.0).push((self.1, Instant::now()));
                        }
                    }
                    let _note = Note(ended, line);
                    // The first try hears after 12 s, the second one never. Or the other way round.
                    if first != (line == 0) {
                        tokio::time::sleep(secs(29.)).await;
                        return Err(ApiError::Network("too late".into()));
                    }
                    tokio::time::sleep(secs(if first { 12. } else { 2. })).await;
                    for _ in 0..3 {
                        one.heard(true);
                        tokio::time::sleep(secs(5.)).await;
                    }
                    Ok(line)
                }
            };
            let (end, sent) = bench.lines.ask(HOST, 3, send, || ()).await;
            assert_eq!((end.unwrap(), sent), (usize::from(!first), 2));
            let ended = lock(&ended);
            assert_eq!(ended[0].0, usize::from(first));
            assert!((12.0..12.1).contains(&(ended[0].1 - bench.start).as_secs_f64()), "{ended:?}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_slow_answer_is_no_silence() {
        let bench = Bench::new();
        let slow = |_, one: Arc<Try<usize>>| async move {
            for _ in 0..3 {
                tokio::time::sleep(secs(9.)).await;
                one.heard(true);
            }
            Ok(())
        };
        // Another one is on the same connection and has not heard anything itself.
        let mute = |_, _| async {
            tokio::time::sleep(secs(28.)).await;
            Ok(())
        };
        let other = bench.lines.ask(HOST, 3, mute, || ());
        let (slow, (_, other)) = tokio::join!(bench.lines.ask(HOST, 3, slow, || ()), other);
        assert!(slow.0.is_ok());
        assert_eq!((slow.1, other), (1, 1));
    }

    /// The old way: a try every 30 s and a bit, three in all, for each request.
    fn before(n: usize, at: f64) -> usize {
        n * [0., 30.2, 60.4].iter().filter(|t| **t <= at).count()
    }

    #[tokio::test(start_paused = true)]
    async fn a_server_that_says_nothing_gets_one_request_more() {
        for n in [1, 2, 6, 12] {
            let bench = Bench::new();
            let all = bench.reads(n, |_| None).await;
            assert!(all.iter().all(|(at, ok)| !ok && *at <= 91.), "{all:?}");
            let sent = bench.sent();
            for at in [0., 15., 29., 45., 75., 90.] {
                let now = sent.iter().filter(|(t, _)| *t <= at).count();
                // The first look at a new connection comes early. It is the only one more.
                assert!(now <= before(n, at) + 1, "{n} at {at}: {sent:?}");
            }
            // One more early, but no read is sent more than three times.
            assert!(sent.len() <= before(n, 90.), "{n}: {sent:?}");
        }
    }

    /// The network is gone: a new connection fails at once. That is no reason to try without a pause.
    #[tokio::test(start_paused = true)]
    async fn new_connections_that_fail_at_once_are_not_made_in_a_row() {
        let bench = Bench::new();
        let sent = Mutex::new(Vec::new());
        let ask = || {
            let send = |line: usize, _| {
                lock(&sent).push((bench.now(), line));
                async move {
                    if line == 0 {
                        tokio::time::sleep(secs(29.)).await;
                    }
                    Err::<(), _>(ApiError::Network("refused".into()))
                }
            };
            bench.lines.ask(HOST, 3, send, || ())
        };
        let ends = join_all((0..6).map(|_| ask())).await;
        assert!(ends.iter().all(|(end, _)| end.is_err()));
        let sent = lock(&sent).clone();
        assert_eq!(sent.len(), 7, "{sent:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn writes_go_out_once_and_give_their_places_away() {
        let bench = Bench::new();
        bench.reads(1, |_| Some(0.1)).await;
        lock(&bench.sent).clear();
        let dead = |line| (line > 0).then_some(0.5);
        let lost_at = Mutex::new([None; 3]);
        let write = |n: usize| {
            let (bench, lost_at) = (&bench, &lost_at);
            let lost = move || {
                lock(lost_at)[n].get_or_insert(bench.now());
            };
            async move { bench.ask(1, dead, lost).await }
        };
        let later = async {
            tokio::time::sleep(secs(20.)).await;
            // One place for somebody who can find out whether the server is well.
            assert_eq!(lock(&lost_at).iter().flatten().count(), 1);
            bench.ask(3, dead, || ()).await
        };
        let (first, second, third, (read, _)) = tokio::join!(write(0), write(1), write(2), later);
        assert!([first, second, third].iter().all(|(end, ok)| !ok && *end >= 30.));
        assert!(read < 21., "a read does not go where the writes are stuck: {read}");
        assert!(lock(&lost_at).iter().all(|at| at.is_some_and(|at| at < 21.)), "{:?}", lock(&lost_at));
        assert_eq!(bench.sent().len(), 4);
    }

    #[tokio::test(start_paused = true)]
    async fn nothing_goes_out_again_while_the_server_wants_rest() {
        let bench = Bench::new();
        let send = |_, one: Arc<Try<usize>>| async move {
            one.turned_away(secs(25.));
            one.heard(true);
            Ok(())
        };
        bench.lines.ask(HOST, 1, send, || ()).await.0.unwrap();
        let (at, ok) = bench.ask(3, |line| (line > 0).then_some(0.5), || ()).await;
        assert!(ok && at >= 25.5, "{at}");
        assert_eq!(bench.sent().len(), 2);
    }
}
