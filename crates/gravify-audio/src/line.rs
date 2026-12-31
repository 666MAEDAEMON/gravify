//! The bytes of a file, whatever happens to the connection they come over.
//!
//! A connection can be up and dead: after sleep, a change of the network, or in a router that forgot it. Silence is no
//! proof of that, as the server may think or the line may be slow. So whoever is silent is not given up. The rest of
//! the file is asked for once more, over a new connection, and the one that brings the next byte first stays. The new
//! one has to come from another client: all requests of a client to one server share a connection (HTTP/2).
//!
//! Each time the silent one turns out to live, the next silence may last twice as long before somebody else is asked. A
//! line that pauses all the time teaches that after a few requests, and one that is lost costs 3 s again and again.
//!
//! Only the time in which somebody waits for bytes counts. While nobody wants any, nothing is asked.

use crate::download::Failure;
use reqwest::header::{ACCEPT_ENCODING, CONTENT_RANGE, RANGE, RETRY_AFTER};
use reqwest::{Client, Response, StatusCode};
use std::future::{poll_fn, Future};
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, PoisonError};
use std::task::Poll;
use std::time::Duration;
use tokio::time::{sleep_until, timeout, Instant};

/// Without a byte for so long the rest is asked for a second time.
const SILENCE: Duration = Duration::from_secs(3);
/// The same for a line that was silent for long before and lived. The players wait for 30 s at most.
const LONGEST_SILENCE: Duration = Duration::from_secs(12);
/// Between further requests in the same silence. The network may be back at any time.
const AGAIN: Duration = Duration::from_secs(6);
/// Between two tries that fail at once. Twice as long for each further one after the music has begun.
const PAUSE: Duration = Duration::from_millis(300);
const LONGEST_PAUSE: Duration = Duration::from_secs(5);
/// Tries after every address had its turn, for a server that is there and does not give the file.
const MORE: usize = 3;
/// So much waiting without anything new, and the file is given up.
const LIMIT: Duration = Duration::from_secs(90);
/// Bytes after which the troubles before them are forgotten. A server that gives a little each time is not asked for ever.
const FORGET: u64 = 512 * 1024;
/// So long nobody is asked after a 429 that names no time.
const REST: Duration = Duration::from_secs(60);

/// A client for files, and how another one with connections of its own is made. All copies change together.
#[derive(Clone)]
pub struct Http {
    now: Arc<Mutex<Client>>,
    make: Arc<dyn Fn() -> Option<Client> + Send + Sync>,
}

impl Http {
    pub fn new(now: Client, make: impl Fn() -> Option<Client> + Send + Sync + 'static) -> Self {
        Self { now: Arc::new(Mutex::new(now)), make: Arc::new(make) }
    }

    fn now(&self) -> Client {
        self.now.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn keep(&self, client: Client) {
        *self.now.lock().unwrap_or_else(PoisonError::into_inner) = client;
    }
}

/// There is no other one. Over HTTP/1.1 a new try gets a connection of its own from the same client.
impl From<Client> for Http {
    fn from(client: Client) -> Self {
        Self::new(client, || None)
    }
}

/// Where the files are.
pub(crate) trait Server {
    type Client: Clone + Send + 'static;
    type Answer: Answer;
    fn client(&self) -> Self::Client;
    /// One that shares no connection with the others.
    fn another(&self) -> Option<Self::Client>;
    /// This one was heard where others were silent.
    fn keep(&self, client: Self::Client);
    /// Asks for everything from `place` on. `address` counts all tries.
    fn ask(
        &self,
        client: Self::Client,
        address: usize,
        place: u64,
    ) -> impl Future<Output = Result<Self::Answer, Failure>> + Send + 'static;
    fn addresses(&self) -> usize;
}

pub(crate) trait Answer: Send + 'static {
    /// The next bytes, `None` after the last ones. Nothing is lost when the future is dropped.
    fn next(&mut self) -> impl Future<Output = Result<Option<Vec<u8>>, Failure>> + Send;
    /// The place of its first byte, and that behind the last one if it is known.
    fn part(&self) -> (u64, Option<u64>);
}

/// An answer, and how far it was read.
struct Open<A> {
    answer: A,
    at: u64,
    /// How many were asked before it.
    number: usize,
}

impl<A: Answer> Open<A> {
    /// The next bytes from `place` on. What is before it is known already, and maybe the length of the file.
    async fn next(&mut self, place: u64, len: Option<u64>, heard: &AtomicUsize) -> Result<Option<Vec<u8>>, Failure> {
        loop {
            let Some(mut bytes) = self.answer.next().await? else {
                // A server that names no length just hangs up, whether it is done or not.
                let short = self.at < self.answer.part().1.or(len).unwrap_or(place);
                return if short { Err(Failure::Broken("the file ended too early".into())) } else { Ok(None) };
            };
            heard.fetch_add(1, Relaxed);
            let known = place.saturating_sub(self.at).min(bytes.len() as u64) as usize;
            self.at += bytes.len() as u64;
            if known < bytes.len() {
                bytes.drain(..known);
                return Ok(Some(bytes));
            }
        }
    }
}

/// The one that brought the next byte, and its client if that is a new one.
struct Heard<A, C> {
    open: Open<A>,
    bytes: Option<Vec<u8>>,
    client: Option<C>,
}

struct Lost {
    why: Failure,
    /// The server answered, and did not give the file.
    there: bool,
}

type End<S> = Result<Heard<<S as Server>::Answer, <S as Server>::Client>, Lost>;
type Try<S> = Pin<Box<dyn Future<Output = End<S>> + Send>>;

/// A file that comes in order, from the first byte to the last.
pub(crate) struct Line<S: Server> {
    server: S,
    /// So much was handed over.
    place: u64,
    len: Option<u64>,
    open: Option<Open<S::Answer>>,
    /// Those that did not bring the next byte yet, the oldest first.
    tries: Vec<Try<S>>,
    /// Parts that arrived on any of them, wanted or not.
    heard: Arc<AtomicUsize>,
    asked: usize,
    /// What went wrong since `since`: all of it, what the server did, and the time that was lost.
    failed: usize,
    refused: usize,
    waited: Duration,
    since: u64,
    /// How long a silence lasts before somebody else is asked.
    patience: Duration,
    /// Until when the server wants to be left alone, and how it said so.
    rest: Option<(Instant, Failure)>,
}

impl<S: Server> Line<S> {
    pub fn new(server: S) -> Self {
        let (place, asked, failed, refused, since) = Default::default();
        let (len, open, tries, heard, waited, rest) = Default::default();
        let patience = SILENCE;
        Self { server, place, len, open, tries, heard, asked, failed, refused, waited, since, patience, rest }
    }

    /// The next bytes, `None` after the last ones. Every wait ends with the future, and nothing is left behind.
    pub async fn next(&mut self) -> Result<Option<Vec<u8>>, Failure> {
        let Some(mut open) = self.open.take() else { return self.search(false, Duration::ZERO).await };
        match timeout(self.patience, open.next(self.place, self.len, &self.heard)).await {
            // This is how it goes nearly always.
            Ok(Ok(bytes)) => {
                self.open = Some(open);
                Ok(self.took(bytes))
            }
            Ok(Err(why)) => {
                let pause = self.fail(Lost { why, there: true })?;
                self.search(false, pause).await
            }
            Err(_) => {
                self.waited += self.patience;
                self.tries.push(Box::pin(read(open, self.place, self.len, self.heard.clone(), None)));
                self.search(true, Duration::ZERO).await
            }
        }
    }

    fn took(&mut self, bytes: Option<Vec<u8>>) -> Option<Vec<u8>> {
        self.place += bytes.as_ref().map_or(0, |b| b.len() as u64);
        if self.place - self.since >= FORGET {
            (self.failed, self.refused, self.waited, self.since) = (0, 0, Duration::ZERO, self.place);
        }
        bytes
    }

    /// Whether it is an answer about the same file. One that starts from the beginning has to show it.
    fn fits(&self, answer: &S::Answer) -> bool {
        match (self.len, answer.part()) {
            (Some(len), (_, Some(end))) => len == end,
            (_, (from, _)) => from == self.place,
        }
    }

    /// What the server said when it still wants to be left alone.
    fn resting(&self) -> Option<Failure> {
        self.rest.as_ref().filter(|(until, _)| Instant::now() < *until).map(|(_, why)| why.clone())
    }

    /// Whether it was refused too often, or waited for too long.
    fn enough(&self) -> bool {
        self.refused >= self.server.addresses() + MORE || self.waited >= LIMIT
    }

    /// How long to wait before the next try, if there is one.
    fn fail(&mut self, lost: Lost) -> Result<Duration, Failure> {
        let addresses = self.server.addresses();
        // Whoever has heard something of a song wants the rest of it, also when the network is away for a while.
        let there = lost.there || self.place == 0;
        self.failed += 1;
        self.refused += usize::from(there);
        if let Failure::Busy(wish) = &lost.why {
            let until = Instant::now() + rest(wish.as_deref());
            let until = self.rest.as_ref().map_or(until, |(before, _)| until.max(*before));
            self.rest = Some((until, lost.why.clone()));
            return Err(lost.why);
        }
        if let Some(why) = self.resting() {
            return Err(why);
        }
        if self.enough() {
            return Err(lost.why);
        }
        // The other addresses may be fine, so only a second round is worth a pause.
        let Some(round) = self.failed.checked_sub(addresses) else { return Ok(Duration::ZERO) };
        Ok(if there { PAUSE } else { LONGEST_PAUSE.min(PAUSE * (1 << round.min(8))) })
    }

    /// Asks after `pause`, and again as often as it helps, until somebody brings the next byte. `silent`: the client
    /// that was used last may have a dead connection.
    async fn search(&mut self, mut silent: bool, mut pause: Duration) -> Result<Option<Vec<u8>>, Failure> {
        let (first, counted) = (self.asked, (self.failed, self.refused));
        let (mut again, mut heard, mut last, mut client) = (false, self.heard.load(Relaxed), None, None);
        // Why nobody is asked any more. Those that are on their way may still bring the rest.
        let mut over = self.resting();
        loop {
            let began = Instant::now();
            if over.is_some() {
                pause = LIMIT.saturating_sub(self.waited);
            }
            if let (Some(Failure::Busy(_)), Some((until, _))) = (&over, &self.rest) {
                pause = if self.enough() { pause } else { pause.min(until.duration_since(began)) };
            }
            let end = tokio::select! {
                biased;
                end = any::<S>(&mut self.tries), if !self.tries.is_empty() => Some(end),
                () = sleep_until(began + pause) => None,
            };
            self.waited += pause.min(began.elapsed());
            match end {
                Some(Ok(one)) if self.fits(&one.open.answer) => {
                    self.tries.clear();
                    self.len = self.len.or(one.open.answer.part().1);
                    if one.open.number + 1 < self.asked {
                        // Somebody was asked after it for nothing. Whatever became of that is one failure.
                        self.failed = self.failed.min(counted.0 + 1);
                        self.refused = self.refused.min(counted.1 + 1);
                    }
                    if one.open.number < first {
                        self.waited = Duration::ZERO;
                        if first < self.asked {
                            self.patience = LONGEST_SILENCE.min(self.patience * 2);
                        }
                    }
                    self.open = Some(one.open);
                    if let Some(client) = one.client {
                        self.server.keep(client);
                    }
                    return Ok(self.took(one.bytes));
                }
                Some(end) => {
                    // The other answer is about another file.
                    let lost = end.err().unwrap_or(Lost { why: Failure::WrongPart, there: true });
                    last = Some(lost.why.clone());
                    match self.fail(lost) {
                        Ok(wait) => (silent, pause) = (false, wait),
                        Err(why) => {
                            let why = over.get_or_insert(why);
                            if self.tries.is_empty() {
                                return Err(why.clone());
                            }
                        }
                    }
                    continue;
                }
                None => {}
            }
            match over.take() {
                // The rest that the server wanted is over.
                Some(Failure::Busy(_)) if !self.enough() => {}
                Some(why) => return Err(why),
                None => {}
            }
            let known = std::mem::replace(&mut heard, self.heard.load(Relaxed));
            if known == heard || self.tries.is_empty() {
                if self.waited >= LIMIT {
                    return Err(last.unwrap_or_else(nobody));
                }
                self.ask(silent, &mut client);
                again |= silent;
            }
            // Otherwise a server that knows no parts is on its way to the place.
            (silent, pause) = (true, if again { self.patience.max(AGAIN) } else { self.patience });
        }
    }

    /// One more try, with the next address. Whoever was asked before is still waited for: a server that thinks for long
    /// answers the oldest first.
    fn ask(&mut self, silent: bool, client: &mut Option<S::Client>) {
        let another = silent.then(|| self.server.another()).flatten();
        let fresh = another.is_some() || client.is_some();
        let chosen = another.or(client.take()).unwrap_or_else(|| self.server.client());
        *client = fresh.then(|| chosen.clone());
        let number = self.asked;
        let asking = self.server.ask(chosen.clone(), number, self.place);
        self.asked += 1;
        let (place, len, heard) = (self.place, self.len, self.heard.clone());
        self.tries.push(Box::pin(async move {
            let there = |why: &Failure| !matches!(why, Failure::Broken(_));
            let answer = asking.await.map_err(|why| Lost { there: there(&why), why })?;
            let at = answer.part().0;
            read(Open { answer, at, number }, place, len, heard, fresh.then_some(chosen)).await
        }));
    }
}

/// How long a 429 lasts, at least a second. A date is not read: the song does without another request then.
fn rest(wish: Option<&str>) -> Duration {
    const DAY: u64 = 24 * 60 * 60;
    wish.map_or(REST, |text| Duration::from_secs(text.trim().parse().unwrap_or(DAY).clamp(1, DAY)))
}

fn nobody() -> Failure {
    Failure::Broken("the server does not answer".into())
}

async fn read<A: Answer, C>(
    mut open: Open<A>,
    place: u64,
    len: Option<u64>,
    heard: Arc<AtomicUsize>,
    client: Option<C>,
) -> Result<Heard<A, C>, Lost> {
    match open.next(place, len, &heard).await {
        Ok(bytes) => Ok(Heard { open, bytes, client }),
        Err(why) => Err(Lost { why, there: true }),
    }
}

/// The first one that has an end. The others go on.
async fn any<S: Server>(tries: &mut Vec<Try<S>>) -> End<S> {
    poll_fn(|cx| {
        for at in 0..tries.len() {
            if let Poll::Ready(end) = tries[at].as_mut().poll(cx) {
                drop(tries.remove(at));
                return Poll::Ready(end);
            }
        }
        Poll::Pending
    })
    .await
}

/// All addresses lead to the same file.
pub(crate) struct Addresses<'a> {
    pub http: &'a Http,
    pub urls: &'a [String],
}

impl Server for Addresses<'_> {
    type Client = Client;
    type Answer = Part;

    fn client(&self) -> Client {
        self.http.now()
    }

    fn another(&self) -> Option<Client> {
        (self.http.make)()
    }

    fn keep(&self, client: Client) {
        self.http.keep(client);
    }

    fn addresses(&self) -> usize {
        self.urls.len()
    }

    fn ask(
        &self,
        client: Client,
        address: usize,
        place: u64,
    ) -> impl Future<Output = Result<Part, Failure>> + Send + 'static {
        let request = client.get(&self.urls[address % self.urls.len()]);
        let request = request.header(RANGE, format!("bytes={place}-")).header(ACCEPT_ENCODING, "identity");
        async move {
            let answer = request.send().await.map_err(broken)?;
            let (from, end) = part(&answer, place)?;
            Ok(Part { answer, from, end })
        }
    }
}

pub(crate) struct Part {
    answer: Response,
    from: u64,
    end: Option<u64>,
}

impl Answer for Part {
    async fn next(&mut self) -> Result<Option<Vec<u8>>, Failure> {
        Ok(self.answer.chunk().await.map_err(broken)?.map(Into::into))
    }

    fn part(&self) -> (u64, Option<u64>) {
        (self.from, self.end)
    }
}

/// Where the answer starts, and the length of the file if the server names it.
fn part(answer: &Response, place: u64) -> Result<(u64, Option<u64>), Failure> {
    let header = |name| answer.headers().get(name)?.to_str().ok();
    match answer.status() {
        StatusCode::PARTIAL_CONTENT => {
            // As in "bytes 5-9/10". The length may be a "*".
            let range = header(CONTENT_RANGE).and_then(|text| text.strip_prefix("bytes "));
            let (part, whole) = range.and_then(|text| text.split_once('/')).unwrap_or((range.unwrap_or_default(), ""));
            let from = part.split('-').next().unwrap_or_default();
            if from.parse() != Ok(place) {
                return Err(Failure::WrongPart);
            }
            Ok((place, whole.parse().ok()))
        }
        StatusCode::TOO_MANY_REQUESTS => Err(Failure::Busy(header(RETRY_AFTER).map(str::to_owned))),
        other if !other.is_success() => Err(Failure::Status(other.as_u16())),
        // It knows no parts and starts from the beginning.
        _ => Ok((0, answer.content_length())),
    }
}

fn broken(e: reqwest::Error) -> Failure {
    // The address may hold a signature.
    Failure::Broken(e.without_url().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEN: usize = 40_000;

    fn secs(s: f64) -> Duration {
        Duration::from_secs_f64(s)
    }

    fn body() -> Vec<u8> {
        song(LEN)
    }

    fn song(len: usize) -> Vec<u8> {
        (0..=250).cycle().take(len).collect()
    }

    #[derive(Clone, Copy)]
    enum No {
        Network,
        /// With the seconds to wait, if they are named.
        Busy(Option<u32>),
        Status(u16),
    }

    impl From<No> for Failure {
        fn from(no: No) -> Self {
            match no {
                No::Network => Failure::Broken("no network".into()),
                No::Busy(seconds) => Failure::Busy(seconds.map(|s| s.to_string())),
                No::Status(status) => Failure::Status(status),
            }
        }
    }

    /// What becomes of one request.
    #[derive(Clone, Copy)]
    struct Way {
        thinks: f64,
        /// Nothing comes after so many bytes of its own.
        dead_after: usize,
        /// Nor after this time, whoever began when.
        until: f64,
        /// Then the end can be heard.
        cut: bool,
        fails: Option<No>,
        whole: bool,
    }

    const FINE: Way = Way { thinks: 0.1, dead_after: usize::MAX, until: 1e6, cut: false, fails: None, whole: false };
    const DEAD: Way = Way { dead_after: 0, ..FINE };
    const GONE: Way = Way { fails: Some(No::Network), ..FINE };
    const BUSY: Way = Way { fails: Some(No::Busy(Some(90))), ..FINE };
    const REFUSED: Way = Way { fails: Some(No::Status(403)), ..FINE };

    #[derive(Default)]
    struct Log {
        /// When, with which client, from where.
        asked: Vec<(f64, usize, u64)>,
        clients: usize,
        kept: usize,
    }

    /// A made-up server. The client is a number: 0 is the first one.
    #[derive(Clone)]
    struct World {
        way: Arc<dyn Fn(usize) -> Way + Send + Sync>,
        /// Nothing gets through between these times, on any connection.
        holes: Arc<Vec<(f64, f64)>>,
        /// Bytes for each second.
        rate: f64,
        start: Instant,
        log: Arc<Mutex<Log>>,
        addresses: usize,
        len: usize,
    }

    struct Reply {
        world: World,
        way: Way,
        at: usize,
        from: usize,
        ready: Instant,
    }

    impl World {
        fn new(way: impl Fn(usize) -> Way + Send + Sync + 'static) -> Self {
            let (holes, log) = Default::default();
            Self { way: Arc::new(way), holes, rate: 10_000.0, start: Instant::now(), log, addresses: 2, len: LEN }
        }

        fn now(&self) -> f64 {
            self.start.elapsed().as_secs_f64()
        }

        /// The end of the hole that `at` is in.
        fn free(&self, at: Instant) -> Instant {
            let time = (at - self.start).as_secs_f64();
            let hole = self.holes.iter().find(|(from, to)| (*from..*to).contains(&time));
            hole.map_or(at, |(_, to)| self.start + secs(*to))
        }

        /// `due` is when the next thing would come over a connection.
        async fn wait(&self, way: Way, due: Instant) -> Result<(), Failure> {
            let end = self.start + secs(way.until);
            sleep_until(due.min(end)).await;
            if due <= end {
                return Ok(());
            }
            if !way.cut {
                std::future::pending::<()>().await;
            }
            Err(Failure::Broken("cut".into()))
        }

        async fn load(&self) -> (Vec<u8>, Result<(), Failure>) {
            let (mut line, mut got) = (Line::new(self.clone()), Vec::new());
            loop {
                match line.next().await {
                    Ok(Some(bytes)) => got.extend(bytes),
                    Ok(None) => return (got, Ok(())),
                    Err(why) => return (got, Err(why)),
                }
            }
        }

        fn times(&self) -> Vec<f64> {
            self.log.lock().unwrap().asked.iter().map(|a| (a.0 * 10.0).round() / 10.0).collect()
        }
    }

    impl Server for World {
        type Client = usize;
        type Answer = Reply;
        fn client(&self) -> usize {
            self.log.lock().unwrap().kept
        }
        fn another(&self) -> Option<usize> {
            let mut log = self.log.lock().unwrap();
            log.clients += 1;
            Some(log.clients)
        }
        fn keep(&self, client: usize) {
            self.log.lock().unwrap().kept = client;
        }
        fn addresses(&self) -> usize {
            self.addresses
        }
        fn ask(
            &self,
            client: usize,
            address: usize,
            place: u64,
        ) -> impl Future<Output = Result<Reply, Failure>> + Send + 'static {
            let (world, way) = (self.clone(), (self.way)(address));
            self.log.lock().unwrap().asked.push((self.now(), client, place));
            async move {
                if let Some(why) = way.fails {
                    return Err(why.into());
                }
                if way.dead_after == 0 {
                    std::future::pending::<()>().await;
                }
                world.wait(way, world.free(Instant::now() + secs(way.thinks))).await?;
                let from = if way.whole { 0 } else { place as usize };
                Ok(Reply { at: from, from, way, ready: Instant::now(), world })
            }
        }
    }

    impl Answer for Reply {
        async fn next(&mut self) -> Result<Option<Vec<u8>>, Failure> {
            let len = self.world.len;
            if self.at == len {
                return Ok(None);
            }
            if self.at - self.from >= self.way.dead_after {
                std::future::pending::<()>().await;
            }
            let n = 1000.min(len - self.at);
            let due = self.world.free(self.ready + secs(n as f64 / self.world.rate));
            self.world.wait(self.way, due).await?;
            (self.ready, self.at) = (due, self.at + n);
            Ok(Some((self.at - n..self.at).map(|at| (at % 251) as u8).collect()))
        }
        fn part(&self) -> (u64, Option<u64>) {
            (self.from as u64, Some(self.world.len as u64))
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_dead_connection_costs_three_seconds_and_one_request() {
        let world = World::new(|n| if n == 0 { Way { dead_after: 20_000, ..FINE } } else { FINE });
        assert_eq!(world.load().await, (body(), Ok(())));
        assert!((world.now() - 7.2).abs() < 0.1, "{}", world.now());
        let log = world.log.lock().unwrap();
        assert_eq!(log.asked.iter().map(|a| (a.1, a.2)).collect::<Vec<_>>(), [(0, 0), (1, 20_000)]);
        assert_eq!(log.kept, 1, "the next song does not go to the dead one");
    }

    #[tokio::test(start_paused = true)]
    async fn a_server_that_never_answers_is_asked_less_and_less_and_then_no_more() {
        for place in [0, 5000] {
            let world = World::new(move |n| if n == 0 { Way { dead_after: place, ..FINE } } else { DEAD });
            let (got, end) = world.load().await;
            assert_eq!((got.len(), end), (place, Err(nobody())));
            assert!((90.0..97.0).contains(&world.now()), "{}", world.now());
            assert_eq!(world.times().len(), 16, "{:?}", world.times());
        }
    }

    /// A network that is away tells so at once, or it swallows everything.
    #[tokio::test(start_paused = true)]
    async fn it_goes_on_soon_after_the_network_is_back() {
        for away in [5.0, 20.0, 60.0] {
            for how in [GONE, DEAD] {
                let start = Instant::now();
                let world = World::new(move |n| match n {
                    0 => Way { dead_after: 5000, ..FINE },
                    _ if start.elapsed() < secs(away) => how,
                    _ => FINE,
                });
                assert_eq!(world.load().await, (body(), Ok(())));
                // It takes 4 s when nothing goes wrong.
                assert!(world.now() < away + 3.6 + AGAIN.as_secs_f64(), "{away}: {}", world.now());
                assert!(world.times().len() <= 6 + away as usize / 5, "{away}: {:?}", world.times());
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn before_the_first_byte_a_missing_network_is_told_at_once() {
        let world = World::new(|_| GONE);
        assert_eq!(world.load().await.1, Err(No::Network.into()));
        assert_eq!(world.times(), [0.0, 0.0, 0.3, 0.6, 0.9]);
    }

    #[tokio::test(start_paused = true)]
    async fn whoever_wants_a_rest_gets_it() {
        // Beside a line that may still live as well.
        for first in [BUSY, Way { dead_after: 5000, ..FINE }, DEAD] {
            let world = World::new(move |n| if n == 0 { first } else { BUSY });
            assert_eq!(world.load().await.1, Err(No::Busy(Some(90)).into()));
            assert!(world.times().len() <= 2 && world.now() < 95.0, "{:?}", world.times());
        }
        let world = World::new(|_| Way { fails: Some(No::Busy(Some(0))), ..FINE });
        assert_eq!((world.load().await.1, world.times().len()), (Err(No::Busy(Some(0)).into()), 1));
    }

    /// The first connection is dead, so waiting for it alone would end the song.
    #[tokio::test(start_paused = true)]
    async fn after_the_rest_that_a_server_wants_it_is_asked_again() {
        let start = Instant::now();
        let world = World::new(move |n| match n {
            0 => Way { dead_after: 5000, ..FINE },
            _ if start.elapsed() < secs(5.5) => Way { fails: Some(No::Busy(Some(2))), ..FINE },
            _ => FINE,
        });
        let (got, end) = world.load().await;
        assert_eq!((got == body(), end), (true, Ok(())), "{:?}", world.times());
        assert_eq!(world.times(), [0.0, 3.6, 5.6]);
        // It says so again and again.
        let ways = |n| if n == 0 { DEAD } else { Way { fails: Some(No::Busy(Some(0))), ..FINE } };
        let world = World::new(ways);
        assert_eq!(world.load().await.1, Err(No::Busy(Some(0)).into()));
        assert_eq!(world.times(), [0.0, 3.0, 4.0, 5.0, 6.0, 7.0]);
    }

    /// It is sent from the start again, which takes longer than a silence may last, and nobody asks a third time.
    #[tokio::test(start_paused = true)]
    async fn a_server_that_knows_no_parts_sends_what_is_known_once_more() {
        let ways = |n| match n {
            0 => Way { dead_after: 38_000, ..FINE },
            _ => Way { whole: true, ..FINE },
        };
        let world = World { rate: 4000.0, ..World::new(ways) };
        assert_eq!(world.load().await, (body(), Ok(())));
        assert_eq!(world.times().len(), 2);
    }

    /// The first connection lives, and it is the only one that is served.
    #[tokio::test(start_paused = true)]
    async fn a_refusal_does_not_end_a_line_that_is_only_slow() {
        for others in [BUSY, REFUSED] {
            // It thinks for long.
            let world = World::new(move |n| if n == 0 { Way { thinks: 12.0, ..FINE } } else { others });
            assert_eq!(world.load().await, (body(), Ok(())));
            assert!((world.now() - 16.0).abs() < 0.1, "{}", world.now());
            // It stops again and again, for more than the limit in total.
            let holes: Vec<_> = (0..12).map(|n| f64::from(n) * 10.0).map(|at| (at + 0.35, at + 9.95)).collect();
            let world = World::new(move |n| if n == 0 { FINE } else { others });
            let world = World { holes: Arc::new(holes), rate: 9000.0, ..world };
            assert_eq!(world.load().await, (body(), Ok(())));
            assert!(world.now() > 95.0 && world.times().len() <= 20, "{}: {:?}", world.now(), world.times());
        }
    }

    /// Lines with holes and servers that think: nothing comes later than over the first connection alone.
    #[tokio::test(start_paused = true)]
    async fn a_living_line_is_never_slower_and_hardly_asked_again() {
        let mut next = dice(1);
        let (mut again, mut worst) = ([0; 5], 0);
        for round in 0..500 {
            let (thinks, rate) = (next(14.0), 1000.0 + next(20_000.0));
            let (mut holes, mut at) = (Vec::new(), next(5.0));
            for _ in 0..4 {
                let to = at + next(9.0);
                holes.push((at, to));
                at = to + next(8.0);
            }
            // What the second and all further requests meet.
            let others = [FINE, DEAD, GONE, BUSY, REFUSED][round % 5];
            let world = World::new(move |n| if n == 0 { Way { thinks, ..FINE } } else { Way { thinks, ..others } });
            let world = World { holes: Arc::new(holes), rate, ..world };
            // Alone.
            let mut open = world.ask(0, 0, 0).await.unwrap();
            while open.next().await.unwrap().is_some() {}
            let alone = world.now();
            let world = World { start: Instant::now(), log: Arc::default(), ..world };
            assert_eq!(world.load().await, (body(), Ok(())));
            assert!(world.now() <= alone + 0.01, "{} instead of {alone}: {:?}", world.now(), world.times());
            // Each of the four holes and the thought before them is a silence, and five refusals are enough for one.
            let most = if others.fails.is_some() { 1.0 + 5.0 * 4.0 } else { 1.0 + (thinks + 36.0) / 3.0 };
            worst = worst.max(world.times().len());
            assert!((world.times().len() as f64) < most, "{:?}", world.times());
            again[round % 5] += world.times().len() - 1;
        }
        println!("500 lines, further requests {again:?}, at most {worst} for one line");
    }

    /// Numbers from 0 to the wanted one.
    fn dice(mut random: u32) -> impl FnMut(f64) -> f64 {
        move |to| {
            random = random.wrapping_mul(1664525).wrapping_add(1013904223);
            f64::from(random >> 8) / f64::from(1 << 24) * to
        }
    }

    /// The first connection pauses for 8 s, meanwhile the others are refused, and much later it breaks.
    #[tokio::test(start_paused = true)]
    async fn what_a_needless_request_was_told_does_not_end_the_song_later() {
        let busy = |seconds| No::Busy(seconds);
        for (refused, cut, whole) in [
            (No::Status(503), 11.0, true),
            (No::Status(503), 60.0, true),
            (busy(Some(30)), 60.0, true),
            (busy(Some(90)), 60.0, false),
            (busy(Some(90)), 97.0, true),
            // Nobody knows for how long: a minute.
            (busy(None), 60.0, false),
            (busy(None), 70.0, true),
        ] {
            let start = Instant::now();
            let world = World::new(move |n| match n {
                0 => Way { until: cut, cut: true, ..FINE },
                _ if start.elapsed() < secs(10.5) => Way { fails: Some(refused), ..FINE },
                _ => FINE,
            });
            let world = World { holes: Arc::new(vec![(2.05, 10.05)]), rate: 20_000.0, len: 2_000_000, ..world };
            let (got, end) = world.load().await;
            let times = world.times();
            if whole {
                assert_eq!((got == song(2_000_000), end), (true, Ok(())), "{cut}: {times:?}");
                assert!(times.len() <= 7, "{cut}: {times:?}");
            } else {
                assert_eq!((end, times.len()), (Err(refused.into()), 2), "asked although it was told to wait");
            }
        }
    }

    /// Each of these requests has a connection of its own.
    #[tokio::test(start_paused = true)]
    async fn a_line_that_pauses_a_hundred_times_is_hardly_asked_again() {
        // Beyond 12 s there is one for each 12 s of silence.
        for (pause, most, refused) in [(3.5, 3, 11), (7.0, 5, 15), (13.0, 105, 120), (25.0, 210, 120)] {
            for others in [FINE, DEAD, GONE, REFUSED] {
                let holes = (0..100).map(|n| f64::from(n) * (pause + 1.0) + 0.5).map(|at| (at, at + pause)).collect();
                let world = World::new(move |n| if n == 0 { FINE } else { others });
                let world = World { holes: Arc::new(holes), rate: 1000.0, len: 105_000, ..world };
                let (got, end) = world.load().await;
                assert_eq!((got == song(105_000), end), (true, Ok(())), "{pause}");
                println!("pauses of {pause} s: {} requests", world.times().len());
                let most = match others.fails {
                    // No server hears of these.
                    Some(No::Network) => 400,
                    Some(_) => refused,
                    None => most,
                };
                assert!(world.times().len() <= most, "{pause}: {}", world.times().len());
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_line_that_is_really_lost_costs_three_seconds_each_time() {
        let world = World::new(|n| if n < 6 { Way { dead_after: 5000, ..FINE } } else { FINE });
        assert_eq!(world.load().await, (body(), Ok(())));
        assert!((world.now() - (4.0 + 6.0 * 3.0 + 0.7)).abs() < 0.1, "{}", world.now());
        assert_eq!(world.times().len(), 7);
    }

    /// It has paused for long three times and lived. Whoever listens then waits for 12 s, not for ever.
    #[tokio::test(start_paused = true)]
    async fn a_line_that_lived_through_pauses_is_still_replaced_when_it_dies() {
        let world = World::new(|n| if n == 0 { Way { until: 60.0, ..FINE } } else { FINE });
        let holes = vec![(1.05, 6.05), (7.05, 15.05), (16.05, 30.05), (31.05, 58.05)];
        let world = World { holes: Arc::new(holes), len: 60_000, ..world };
        let (got, end) = world.load().await;
        assert_eq!((got == song(60_000), end), (true, Ok(())));
        let last = world.times().pop().unwrap();
        assert!((72.0..72.1).contains(&last), "{:?}", world.times());
    }

    /// Whoever was asked is waited for, however long it takes until the first byte.
    #[tokio::test(start_paused = true)]
    async fn a_server_that_thinks_for_long_is_heard_after_the_first_connections_died() {
        for dead in [1, 2, 4] {
            for thinks in [5.0, 11.0, 13.0, 25.0, 60.0] {
                let world = World::new(move |n| if n < dead { DEAD } else { Way { thinks, ..FINE } });
                let (got, end) = world.load().await;
                assert_eq!((got == body(), end), (true, Ok(())), "{dead} dead, {thinks} s: {:?}", world.times());
                let first = [3.0, 9.0, 15.0, 21.0][dead - 1];
                assert!((world.now() - (first + thinks + 4.0)).abs() < 0.1, "{dead} {thinks}: {}", world.now());
            }
        }
    }

    /// Everything at once: a network that changes, that is away, lines that pause, servers that think or refuse.
    #[tokio::test(start_paused = true)]
    async fn the_bytes_are_right_whatever_happens() {
        let mut sums = (0, 0, 0);
        for seed in 0..1000 {
            let mut next = dice(seed * 7919 + 1);
            next(1.0);
            let len = if next(1.0) < 0.5 { LEN } else { 1_300_000 };
            let rate = len as f64 / (3.0 + next(60.0));
            let thinks = if next(1.0) < 0.3 { next(20.0) } else { next(1.0) };
            let mut holes = Vec::new();
            if next(1.0) < 0.4 {
                let (mut at, longest) = (next(5.0), 2.0 + next(10.0));
                for _ in 0..next(40.0) as usize {
                    let to = at + next(longest);
                    holes.push((at, to));
                    at = to + next(6.0);
                }
            }
            let mut deaths: Vec<f64> = (0..next(4.0) as usize).map(|_| next(60.0)).collect();
            deaths.sort_by(f64::total_cmp);
            let cut = next(1.0) < 0.5;
            // From when to when, for all new requests.
            let mut span = |most: f64| {
                let from = if next(1.0) < 0.35 { next(40.0) } else { 1e6 };
                (from, from + next(most))
            };
            let (away, refusing) = (span(40.0), span(60.0));
            let gone = next(1.0) < 0.5;
            let which = next(4.0) as usize;
            let (start, log) = (Instant::now(), Arc::new(Mutex::new(None)));
            let told = log.clone();
            let world = World::new(move |_| {
                let now = start.elapsed().as_secs_f64();
                if (away.0..away.1).contains(&now) {
                    return if gone { GONE } else { DEAD };
                }
                if (refusing.0..refusing.1).contains(&now) {
                    let left = (refusing.1 - now).ceil() as u32;
                    let no = [No::Status(503), No::Status(403), No::Busy(Some(left)), No::Busy(Some(left))][which];
                    if matches!(no, No::Busy(_)) {
                        let before = told.lock().unwrap().replace(now + f64::from(left));
                        assert!(before.is_none_or(|until| until <= now), "{seed}: asked again while it had to wait");
                    }
                    return Way { fails: Some(no), ..FINE };
                }
                let until = deaths.iter().copied().find(|at| *at > now).unwrap_or(1e6);
                Way { thinks, until, cut, ..FINE }
            });
            let world = World { holes: Arc::new(holes), rate, len, ..world };
            let (mut line, mut got, mut longest, mut last) = (Line::new(world.clone()), Vec::new(), 0.0f64, 0.0);
            let end = loop {
                let part = line.next().await;
                longest = longest.max(world.now() - last);
                last = world.now();
                match part {
                    Ok(Some(bytes)) => got.extend(bytes),
                    Ok(None) => break Ok(()),
                    Err(why) => break Err(why),
                }
            };
            let asked = world.times().len();
            assert!(song(len).starts_with(&got) && (end.is_err() || got.len() == len), "{seed}");
            let name = match &end {
                Ok(()) => "whole".to_owned(),
                Err(why) => format!("{why:?}").replace(' ', "-"),
            };
            println!("run {seed} {name} {:.1} {longest:.1} {asked} {}", world.now(), got.len());
            sums = (sums.0 + usize::from(end.is_ok()), sums.1 + asked, sums.2 + 1);
        }
        println!("{} of {} whole, {} requests", sums.0, sums.2, sums.1);
    }
}
