//! The same requests twice, in the same made-up network: with `Lines`, and with the retry loop alone on one connection
//! for all, as it was before. On a paused clock, so that an hour takes no time.

use super::*;
use futures_util::future::join_all;
use std::sync::atomic::AtomicUsize;
use tokio::sync::Semaphore;

const HOST: &str = "https://a.test";
const LIMIT: f64 = 30.;
/// Places at the gate for one server.
const PLACES: usize = 6;
const NEVER: f64 = f64::INFINITY;

fn secs(s: f64) -> Duration {
    Duration::from_secs_f64(s)
}

/// What happens to the network and the server, in seconds.
#[derive(Clone, Debug, Default)]
struct World {
    /// The connections there are stay up, but nothing arrives on them any more.
    forgets: Vec<f64>,
    /// Nothing arrives from .. to. Afterwards it arrives late, or never.
    silent: Vec<(f64, f64, bool)>,
    /// The network is gone from .. to: connections break, and new ones fail at once.
    gone: Vec<(f64, f64)>,
    /// From .. to there are no new connections, but those there are work.
    full: Option<(f64, f64)>,
    /// From .. to the server refuses, after so many seconds.
    busy: Vec<(f64, f64, u16, f64)>,
    /// The PC sleeps at .. for.
    sleep: Option<(f64, f64)>,
    asks: Vec<Ask>,
}

#[derive(Clone, Debug)]
struct Ask {
    at: f64,
    /// How long the server thinks about it.
    think: f64,
    /// 1 for a write.
    most: usize,
    /// Nobody wants it any more after so long.
    left: Option<f64>,
}

fn read(at: f64, think: f64) -> Ask {
    Ask { at, think, most: 3, left: None }
}

#[derive(Clone, Debug, PartialEq)]
struct End {
    at: f64,
    /// The status, 0 for no answer.
    status: u16,
    sent: Vec<f64>,
}

struct Net<'a> {
    world: &'a World,
    start: Instant,
    /// Since when each client has its connection.
    made: Mutex<HashMap<usize, f64>>,
}

impl Net<'_> {
    fn now(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }

    /// When something that sets out at `at` arrives.
    fn arrives(&self, at: f64) -> f64 {
        match self.world.silent.iter().find(|(from, to, _)| (*from..*to).contains(&at)) {
            Some((_, to, late)) => {
                if *late {
                    *to
                } else {
                    NEVER
                }
            }
            None => at,
        }
    }

    async fn send(&self, client: usize, think: f64) -> Result<u16, ApiError> {
        let at = self.now();
        let known = lock(&self.made).get(&client).copied();
        let breaks =
            |since: f64| self.world.gone.iter().map(|g| g.0).filter(|from| *from > since).fold(NEVER, f64::min);
        let made = match known.filter(|made| breaks(*made) > at) {
            Some(made) => made,
            None if self.world.gone.iter().chain(&self.world.full).any(|(from, to)| (*from..*to).contains(&at)) => {
                tokio::time::sleep(secs(0.05)).await;
                return Err(ApiError::Offline("no network".into()));
            }
            None => {
                lock(&self.made).insert(client, at);
                at
            }
        };
        let there = self.arrives(at);
        let (status, think) =
            self.world.busy.iter().find(|b| (b.0..b.1).contains(&there)).map_or((200, think), |b| (b.2, b.3));
        let mut back = self.arrives(there + think);
        if self.world.forgets.iter().any(|f| *f > made && *f < back) {
            back = NEVER;
        }
        let end = back.min(at + LIMIT).min(breaks(made));
        tokio::time::sleep_until(self.start + secs(end)).await;
        if back > end || self.now() > at + LIMIT + 0.01 {
            return Err(ApiError::Network("no answer".into()));
        }
        Ok(status)
    }
}

/// One request as `LiveTransport` sends it behind the gate. Without `lines` everything goes to one client.
async fn one(net: &Net<'_>, lines: Option<&Lines<usize>>, gate: &Semaphore, ask: &Ask, sent: &Mutex<Vec<f64>>) -> u16 {
    let place = Mutex::new(Some(gate.acquire().await.unwrap()));
    let mut used = 0;
    loop {
        let end = match lines {
            None => {
                lock(sent).push(net.now());
                net.send(0, ask.think).await
            }
            Some(lines) => {
                let send = |client: usize, one: Arc<Try<usize>>| async move {
                    lock(sent).push(net.now());
                    let status = net.send(client, ask.think).await?;
                    if status != 200 {
                        one.turned_away(secs(10.));
                        one.heard(true);
                        // Some come at once and some in two parts.
                        if status < 500 {
                            tokio::time::sleep(secs(0.02)).await;
                        }
                    }
                    one.heard(true);
                    Ok(status)
                };
                let (end, sent) = lines.ask(HOST, ask.most - used, send, || *lock(&place) = None).await;
                used += sent.saturating_sub(1);
                end
            }
        };
        match end {
            Ok(status @ (200 | 429)) => return status,
            end if used + 1 >= ask.most => return end.unwrap_or(0),
            _ => {}
        }
        tokio::time::sleep(secs(0.2 * (1 << used) as f64)).await;
        used += 1;
    }
}

async fn run(world: &World, new: bool) -> Vec<Option<End>> {
    let net = Net { world, start: Instant::now(), made: Mutex::default() };
    let made = AtomicUsize::new(0);
    let lines = Lines::new(0, move || Some(made.fetch_add(1, Relaxed) + 1), secs(10.), secs(LIMIT));
    let gate = Semaphore::new(PLACES);
    // The connection that everybody shares is there.
    net.send(0, 0.).await.unwrap();
    let asks = join_all(world.asks.iter().map(|ask| {
        let (net, gate, lines) = (&net, &gate, new.then_some(&lines));
        async move {
            tokio::time::sleep(secs(ask.at)).await;
            let sent = Mutex::default();
            let end = tokio::time::timeout(secs(ask.left.unwrap_or(1e6)), one(net, lines, gate, ask, &sent)).await;
            let sent = lock(&sent).clone();
            assert!(sent.len() <= ask.most, "{ask:?} went out at {sent:?}");
            end.ok().map(|status| End { at: net.now(), status, sent })
        }
    }));
    let sleep = async {
        if let Some((at, long)) = world.sleep {
            tokio::time::sleep(secs(at)).await;
            tokio::time::advance(secs(long)).await;
        }
    };
    let (ends, ()) = tokio::join!(asks, sleep);
    assert_eq!(gate.available_permits(), PLACES);
    ends
}

fn random(seed: u64) -> World {
    let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut to = |most: f64| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x >> 11) as f64 / (1_u64 << 53) as f64 * most
    };
    let mut world = World::default();
    if to(1.) < 0.5 {
        world.forgets = (0..1 + to(2.) as usize).map(|_| to(60.)).collect();
    }
    if to(1.) < 0.4 {
        let from = to(50.);
        world.silent.push((from, from + to(80.), to(1.) < 0.5));
    }
    if to(1.) < 0.4 {
        let from = to(50.);
        world.gone.push((from, from + to(40.)));
    }
    if to(1.) < 0.4 {
        let from = to(40.);
        let status = [429, 503][to(2.) as usize];
        world.busy.push((from, from + to(40.), status, [0.05, 12.][to(2.) as usize]));
    }
    if to(1.) < 0.2 {
        let from = to(40.);
        world.full = Some((from, from + to(40.)));
    }
    if to(1.) < 0.2 {
        world.sleep = Some((to(40.), 20. + to(3600.)));
    }
    world.asks = (0..1 + to(14.) as usize)
        .map(|_| {
            let think = [0.3, 29.][to(2.) as usize];
            let (at, think) = (to(60.), to(think));
            let most = if to(1.) < 0.2 { 1 } else { 3 };
            Ask { at, think, most, left: (to(1.) < 0.2).then(|| to(30.)) }
        })
        .collect();
    world
}

/// The ends of all, without lines and with them.
async fn both(world: World) -> [Vec<End>; 2] {
    let end = |all: Vec<Option<End>>| all.into_iter().flatten().collect();
    [end(run(&world, false).await), end(run(&world, true).await)]
}

/// A connection says nothing, then the network is gone. The page that is opened now is told so at once.
#[tokio::test(start_paused = true)]
async fn an_instant_error_is_tried_again_at_once() {
    let world = World { silent: vec![(0.5, 12., false)], gone: vec![(12., 1e4)], ..World::default() };
    let [old, new] = both(World { asks: vec![read(1., 0.3), read(15., 0.3)], ..world }).await;
    assert!((15.7..16.).contains(&old[1].at), "{old:?}");
    assert!(new[1].at < 16., "{new:?}");
}

/// The network comes back at 17 s. Those that failed before do not keep the places from the page.
#[tokio::test(start_paused = true)]
async fn nobody_keeps_a_place_between_two_tries_that_fail_at_once() {
    let world = World { silent: vec![(0.5, 12., false)], gone: vec![(12., 17.)], ..World::default() };
    let mut asks = vec![read(1., 0.3)];
    asks.extend((0..6).map(|_| read(14., 0.3)));
    asks.push(read(20., 0.3));
    let [old, new] = both(World { asks, ..world }).await;
    assert!(old[7].at < 20.5, "{old:?}");
    assert_eq!(new[7].status, 200);
    assert!(new[7].at < 20.5, "{new:?}");
}

#[tokio::test(start_paused = true)]
async fn a_read_on_its_way_when_the_pc_sleeps_is_sent_again() {
    for long in [70., 100., 3600.] {
        let world = World { sleep: Some((5., long)), asks: vec![read(4.9, 0.3)], ..World::default() };
        let [old, new] = both(world).await;
        assert!(old[0].status == 200 && old[0].at < 5.6 + long, "{old:?}");
        assert!(new[0].status == 200 && new[0].at < 5.6 + long, "{new:?}");
    }
}

/// The server needs 12 s and turns the second try away at once.
#[tokio::test(start_paused = true)]
async fn a_second_try_that_is_turned_away_does_not_end_the_first() {
    for status in [408, 429, 500, 503] {
        let world = World { busy: vec![(9., 11., status, 0.05)], asks: vec![read(0., 12.)], ..World::default() };
        let [_, new] = both(world).await;
        assert_eq!((new[0].status, new[0].at.round(), new[0].sent.len()), (200, 12., 2), "{new:?}");
    }
}

/// It is the first one that is turned away, after a long time. The second one does not hold that back.
#[tokio::test(start_paused = true)]
async fn a_first_try_that_is_turned_away_ends_as_it_would_alone() {
    for status in [429, 503] {
        let world = World { busy: vec![(0.5, 12.5, status, 12.)], asks: vec![read(1., 0.3)], ..World::default() };
        let [old, new] = both(world).await;
        // The pause before the next try is that of a third one already.
        assert!(new[0].status == old[0].status && new[0].at < old[0].at + 0.25, "{new:?}");
    }
}

/// The page of the read that looks at the new connection is left.
#[tokio::test(start_paused = true)]
async fn another_one_tries_when_the_first_is_not_wanted_any_more() {
    let left = Ask { left: Some(10.2), ..read(1., 0.5) };
    let asks = [vec![left], vec![read(1., 0.5); 5]].concat();
    let [_, new] = both(World { forgets: vec![0.5], asks, ..World::default() }).await;
    assert_eq!(new.len(), 5);
    assert!(new.iter().all(|end| end.status == 200 && end.at < 12.5), "{new:?}");
}
/// The old line was only slow, and there is no way to a new one: whoever comes later goes where the answer came from.
#[tokio::test(start_paused = true)]
async fn a_line_that_is_heard_again_is_used_again() {
    let world = World { full: Some((5., 100.)), asks: vec![read(0., 12.), read(20., 0.3)], ..World::default() };
    let [old, new] = both(world).await;
    assert_eq!((new[1].status, &new[1]), (200, &old[1]));
}

/// Nobody waits for the turn of a page that was opened after the PC woke.
#[tokio::test(start_paused = true)]
async fn after_sleep_nobody_waits_for_the_answer_of_another() {
    let world = World { sleep: Some((10., 3600.)), asks: vec![read(1., 11.), read(15., 11.)], ..World::default() };
    let [old, new] = both(world).await;
    assert!(new.iter().zip(&old).all(|(new, old)| new.status == 200 && new.at < old.at + 0.25), "{new:?}\n{old:?}");
}

/// Whether it ends worse or later than it did. Better but later is no fault.
fn worse(old: &End, new: &End) -> bool {
    new.status != 200 && old.status == 200 || new.at > old.at + 0.25 && (new.status != 200 || old.status == 200)
}

/// Whatever a living server does, no answer comes later than it did, and none is lost. The same when the network breaks, and
/// when the PC sleeps, unless all three tries were on their way by then.
#[tokio::test(start_paused = true)]
async fn no_answer_of_a_living_server_comes_later() {
    for seed in 1..=2000 {
        let World { asks, gone, sleep, mut busy, .. } = random(seed);
        busy.retain(|b| b.3 < 1.);
        let breaks = World { asks: asks.clone(), busy: busy.clone(), gone, ..World::default() };
        for world in [breaks, World { asks, busy, sleep, ..World::default() }] {
            let (old, new) = (run(&world, false).await, run(&world, true).await);
            for (old, new) in old.iter().flatten().zip(new.iter().flatten()) {
                let used_up = world.sleep.is_some_and(|(at, _)| new.sent.len() == 3 && new.sent[2] < at);
                assert!(!worse(old, new) || used_up, "{seed}: {old:?} became {new:?} in {world:?}");
            }
        }
    }
}

/// Everything at once. Three tries that start sooner are used up sooner, and some wait for the try of another. So a few
/// end worse, and far more end better.
#[tokio::test(start_paused = true)]
async fn far_more_requests_end_better_than_worse() {
    let (mut all, mut answered, mut lost, mut late, mut sooner, mut sent) = (0, [0; 2], 0, 0, 0, [0; 2]);
    for seed in 1..=2000 {
        let world = random(seed);
        let (old, new) = (run(&world, false).await, run(&world, true).await);
        for (old, new) in old.iter().zip(&new).filter_map(|(old, new)| Some((old.as_ref()?, new.as_ref()?))) {
            all += 1;
            for (n, end) in [old, new].into_iter().enumerate() {
                answered[n] += usize::from(end.status == 200);
                sent[n] += end.sent.len();
            }
            lost += usize::from(old.status == 200 && new.status != 200);
            late += usize::from(old.status == 200 && new.status == 200 && new.at > old.at + 0.25);
            sooner += usize::from(old.status == 200 && new.status == 200 && new.at < old.at - 0.25);
            // As long as three tries may take, and the wait for a place.
            assert!(new.at < old.at + 90., "{seed}: {old:?} became {new:?} in {world:?}");
        }
    }
    println!("{all} requests, answered {answered:?}, {lost} no more, {late} later, {sooner} sooner, sent {sent:?}");
    assert!(answered[1] > answered[0] + 5 * lost && sooner > 5 * late && sent[1] < sent[0]);
}
