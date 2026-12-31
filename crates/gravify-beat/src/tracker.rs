//! Finds the beat a person would nod to, in the time of the song and before it is heard.

use crate::hits::{Drum, Hit, Hits, LOOKS};
use std::collections::VecDeque;

/// One nod: when his head is lowest, in seconds from the start of the song, and how much of a nod it is, up to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Nod {
    pub at: f64,
    pub force: f32,
}

/// So many nods are told at once.
const NODS: usize = 24;

/// The nods around what is heard, and how it goes on behind them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Plan {
    nods: [Nod; NODS],
    count: usize,
    /// Seconds of the song from one to the next.
    pub period: f64,
    /// So many nods after the last one there are none any more.
    lasts: f32,
}

/// Seconds of the song from one nod to the next, at any speed.
const PERIODS: std::ops::Range<f64> = 0.3..1.9;
/// From one period that is tried to the next.
const FINER: f64 = 1.005;
/// The same as somebody hears it. Outside of this it gets less and less likely.
const EASY: std::ops::Range<f64> = 0.545..0.96;
const HARD: std::ops::Range<f64> = 0.42..1.35;
/// Phases are counted in steps of so many seconds, and a hit belongs to a nod that is up to so many of them away.
const STEP: f64 = 0.01;
const NEAR: usize = 3;
/// Seconds of the song that are looked at, and how fast they count less.
const MEMORY: f64 = 12.0;
const FADES: f64 = 5.0;
const LATELY: f64 = 3.0;
/// Seconds that are known before the first guess, and from one look to the next.
const FIRST: f64 = 1.25;
const EVERY: f64 = 0.25;
/// Nods closer to what is known than this may still move.
const OPEN: f64 = 1.0;
/// The least that is known of what comes after the nod that is due.
const DUE: f64 = 1.75;

/// After a jump many grids fit to the first hits. So much has to speak for one at first, and so much less with each
/// second that is known. After `HEARD` seconds nothing more is asked than of any other.
const CLEAR: f32 = 2.45;
const HEARD: std::ops::Range<f64> = 2.5..6.0;
/// So much is enough for any beat.
const SURE: f32 = 1.55;
/// How far from where the beat of this song was heard it is believed to go on.
const FAR: f64 = 60.0;
/// After so many seconds without drums, or so many nods, they may come back with another beat.
const REST: (f64, f64) = (2.5, 2.6);
/// The beat from before a rest stays when it has at least this much of the proof of the best one.
const STAYS: f32 = 0.7;
/// What speaks for a grid that goes on as before a jump.
const GOES_ON: f32 = 0.5;

/// What speaks for a grid.
const KICK_DOWN: f32 = 1.0;
const SNARE_DOWN: f32 = 0.6;
const SNARE_UP: f32 = 0.55;
const OTHER_DOWN: f32 = 0.25;
const ALL_KICKS: f32 = 1.2;
const ALL_SNARES: f32 = 0.5;
const EVEN: f32 = 0.6;
const BOTH: f32 = 0.7;

#[derive(Clone, Copy, Debug)]
struct Grid {
    /// The place of one nod.
    at: f64,
    period: f64,
}

impl Grid {
    /// The nod that is closest to a place.
    fn near(&self, place: f64) -> f64 {
        self.at + ((place - self.at) / self.period).round() * self.period
    }

    /// Whether both say nearly the same around a place.
    fn like(&self, other: &Grid, place: f64) -> bool {
        (self.period / other.period - 1.0).abs() < 0.03
            && (self.near(place) - other.near(place)).abs() < 0.12 * self.period
    }
}

#[derive(Clone, Copy, Debug)]
struct Guess {
    grid: Grid,
    /// What speaks for it, and what of that does not depend on the tempo.
    score: f32,
    proof: f32,
}

/// Follows one song. It is given the decoded sound and tells where he nods.
pub struct Tracker {
    hits: Hits,
    /// Where the sound begins that was heard without a gap.
    start: f64,
    found: Vec<Hit>,
    all: VecDeque<Hit>,
    levels: Vec<f32>,
    /// How loud each tenth of a second was, and the loudest so far.
    loud: VecDeque<(f64, f32)>,
    loudest: f32,
    grid: Option<Grid>,
    /// How sure it is of that, 0 to 1, and for how many seconds it has been.
    faith: f32,
    since: f64,
    /// Whether the first hits after a jump leave no doubt, 0 to 1.
    clear: f32,
    /// How often a nod that was expected came true, 0 to 1, and up to where that was looked at.
    true_so_far: f32,
    looked: f64,
    /// What spoke for it in the last seconds: the proof and what came true.
    speaks: f32,
    /// Another one that looks better, and since when.
    rival: Option<(Grid, f64)>,
    /// The beat of the song, once it is known. It outlives a jump.
    known: Option<Grid>,
    /// The place of the last drum, and whether the drums have only just come back after a rest.
    drum: f64,
    back: bool,
    /// Whether that was the last thing that happened, and not a jump.
    rested: bool,
    next: f64,
    nods: VecDeque<Nod>,
    /// Beats in a minute, from somebody who says that they know.
    pub hint: Option<f64>,
    /// Seconds of the song in one that is heard.
    pub speed: f64,
    bins: [Vec<f32>; 4],
    /// The age, the drum and the weight of each hit.
    faded: Vec<(f64, usize, f32)>,
    /// Frames it has looked at.
    pub taken: u64,
}

impl Tracker {
    pub fn new(rate: u32) -> Self {
        Self {
            hits: Hits::new(rate),
            start: 0.0,
            found: Vec::new(),
            all: VecDeque::new(),
            levels: Vec::new(),
            loud: VecDeque::new(),
            loudest: 0.0,
            grid: None,
            faith: 0.0,
            since: 0.0,
            clear: 0.0,
            true_so_far: 0.0,
            looked: 0.0,
            speaks: 0.0,
            rival: None,
            known: None,
            drum: 0.0,
            back: false,
            rested: false,
            next: 0.0,
            nods: VecDeque::new(),
            hint: None,
            speed: 1.0,
            bins: Default::default(),
            faded: Vec::new(),
            taken: 0,
        }
    }

    pub fn rate(&self) -> u32 {
        self.hits.rate()
    }

    /// Takes sound that begins at a frame of the song. What it had already is passed over. `true` when the plan is new.
    pub fn push(&mut self, frame: u64, samples: &[f32], channels: usize) -> bool {
        let (channels, want) = (channels.max(1), self.hits.frame());
        let (frames, rate) = ((samples.len() / channels) as u64, u64::from(self.hits.rate()));
        let mut samples = samples;
        if frame + frames <= want && frame + 4 * rate > want {
            return false;
        }
        if frame <= want && frame + frames > want {
            samples = &samples[(want - frame) as usize * channels..];
        } else {
            self.jump(frame);
        }
        self.taken += (samples.len() / channels) as u64;
        self.found.clear();
        self.levels.clear();
        let look = self.hits.look();
        self.hits.push(samples, channels, &mut self.found, &mut self.levels);
        self.all.extend(self.found.iter());
        for (i, level) in self.levels.iter().enumerate() {
            let n = look + i as u64;
            if n.is_multiple_of(10) {
                self.loud.push_back((n as f64 / LOOKS, 0.0));
            }
            if let Some(last) = self.loud.back_mut() {
                last.1 += level / 10.0;
            }
        }
        self.look_for_a_rest();
        let now = self.hits.known();
        if now < self.next || now - self.start < FIRST {
            return false;
        }
        self.next = now + EVERY;
        self.all.retain(|h| h.at > now - MEMORY);
        while self.loud.front().is_some_and(|(at, _)| *at < now - 6.0) {
            self.loud.pop_front();
        }
        let lately = self.loud.iter().filter(|(at, _)| *at > now - 2.0);
        let (sum, count) = lately.fold((0.0, 1.0f32), |(s, n), (_, e)| (s + e, n + 1.0));
        self.loudest = (self.loudest * 0.998).max(sum / count);
        self.follow(now);
        self.plan_until(now);
        true
    }

    fn jump(&mut self, frame: u64) {
        self.hits.go_to(frame);
        self.start = frame as f64 / f64::from(self.hits.rate());
        self.next = self.start;
        self.all.clear();
        self.loud.clear();
        self.nods.clear();
        (self.grid, self.rival, self.faith, self.since, self.clear) = (None, None, 0.0, 0.0, 0.0);
        (self.drum, self.back, self.rested) = (self.start, false, false);
    }

    /// When the drums come back after a rest, what was before says little about where they are now. It is like a jump, but
    /// until the first look he goes on as before.
    fn look_for_a_rest(&mut self) {
        for hit in self.found.iter().filter(|h| h.drum != Drum::Other && h.weight > 0.25) {
            let rest = REST.0.max(self.grid.map_or(0.0, |g| REST.1 * g.period));
            if hit.at - self.drum > rest && self.grid.is_some() {
                self.start = hit.at - 0.05;
                (self.back, self.rested) = (true, true);
            }
            self.drum = hit.at;
        }
        if self.back {
            self.all.retain(|h| h.at >= self.start);
        }
    }

    pub fn plan(&self) -> Plan {
        let mut plan = Plan { period: self.grid.map_or(0.0, |g| g.period), lasts: 12.0, ..Plan::default() };
        for nod in self.nods.iter().skip(self.nods.len().saturating_sub(NODS)) {
            plan.nods[plan.count] = *nod;
            plan.count += 1;
        }
        plan
    }

    /// Bytes it needs, for a test.
    pub fn holds(&self) -> usize {
        let hits = (self.all.capacity() + self.found.capacity()) * size_of::<Hit>();
        let small = self.levels.capacity() * 4 + self.loud.capacity() * 16 + self.nods.capacity() * size_of::<Nod>();
        let bins = self.bins.iter().map(|b| b.capacity() * 4).sum::<usize>();
        size_of::<Self>() + hits + self.faded.capacity() * 24 + small + bins + self.hits.holds()
    }

    /// Decides which grid holds now.
    fn follow(&mut self, now: f64) {
        // Most of the work is to try all the others. While he is sure of his, every second time will do.
        let sure = self.grid.is_some() && !self.back && self.since > 4.0 && self.faith > 0.5;
        let looks = !sure || ((now / EVERY).round() as u64).is_multiple_of(2);
        let best = if looks { self.search(now, None, MEMORY) } else { None };
        let rested = std::mem::take(&mut self.back);
        let Some(grid) = self.grid.filter(|_| !rested) else {
            (self.true_so_far, self.looked) = (0.5, now);
            // The beat that the song had before a jump, if the first hits can be on it. Others may seem better.
            let known = self.known.filter(|k| (k.at - now).abs() < FAR);
            let before = known.and_then(|k| self.search(now, Some(k), MEMORY));
            // After a rest it may as well be another one, and then the best of all has far more proof.
            let least = best.filter(|_| rested).map_or(0.3, |b| (STAYS * b.proof).max(0.3));
            if let Some(before) = before.filter(|b| b.proof > least && self.goes_on(&b.grid)) {
                self.grid = Some(self.tight(before.grid, now));
                (self.speaks, self.faith, self.clear) = (SURE, 0.8, 1.0);
            } else if let Some(best) = best.filter(|b| b.proof > 0.45) {
                self.grid = Some(self.tight(best.grid, now));
                self.speaks = best.proof.min(1.5) + 0.5;
                self.faith = 0.6 * trust(self.speaks);
                self.clear = self.clear(best.grid, best.proof, now);
            }
            return;
        };
        self.since += EVERY;
        self.compare(grid, now);
        let mine = self.search(now, Some(grid), MEMORY);
        let (score, proof) = mine.map_or((f32::MIN, 0.0), |m| (m.score, m.proof));
        if let Some(mine) = mine.filter(|m| m.proof > 0.3) {
            self.grid = Some(self.tight(mine.grid, now));
        }
        self.clear = self.clear.max(self.clear(grid, proof, now));
        let mut speaks = proof.min(1.5) + self.true_so_far;
        // When the drums of this song come back after a break, only what was heard since then counts.
        let knows = self.known.is_some_and(|k| (grid.period / k.period - 1.0).abs() < 0.02);
        if knows && speaks < 1.6 {
            let lately = self.search(now, Some(grid), LATELY).map_or(0.0, |l| l.proof);
            speaks = speaks.max(lately.min(1.5) + self.true_so_far);
        }
        // Quickly when there is no doubt, and when he only comes back to a beat that he knows.
        let quickly = speaks > 1.9 || knows && speaks > self.speaks;
        self.speaks += (speaks - self.speaks) * if quickly { 0.25 } else { 0.08 };
        let sure = trust(self.speaks);
        // Without drums he goes on for a while. Where they fall anywhere he soon gives up.
        let pace = match sure > self.faith {
            true => 1.0,
            false if self.true_so_far > 0.55 => 12.0,
            false => 2.5,
        };
        self.faith += (sure - self.faith) * (1.0 - (-EVERY / pace).exp()) as f32;
        if self.faith > 0.8 && self.since > 6.0 {
            self.known = Some(grid);
        }
        if !looks {
            return;
        }
        let Some(best) = best.filter(|b| b.proof > 0.45 && !b.grid.like(&grid, now) && b.score > score) else {
            self.rival = None;
            return;
        };
        let related =
            [0.5, 2.0 / 3.0, 1.0, 1.5, 2.0].iter().any(|by| (best.grid.period / grid.period / by - 1.0).abs() < 0.04);
        let ahead = best.score - score;
        // Of a tempo that is better anyway it does not matter on which of two equal beats it begins.
        let close = |a: f64, b: f64| (a / b - 1.0).abs() < 0.03;
        let same = |g: &Grid| {
            g.like(&best.grid, now) || close(g.period, best.grid.period) && !close(best.grid.period, grid.period)
        };
        let since = self.rival.filter(|(g, _)| same(g)).map_or(now, |(_, at)| at);
        self.rival = Some((best.grid, since));
        // He does not change his mind in the middle of a part, but where nothing came true yet he has none.
        let (more, wait) = match self.since * f64::from(self.faith) {
            settled if settled < 2.0 => (0.08, 0.3),
            _ if self.faith < 0.5 => (0.12, 1.0),
            settled if related && settled > 4.0 => (0.3, 6.0),
            _ => (0.12, 2.0),
        };
        if ahead > more && now - since >= wait {
            self.grid = Some(self.tight(best.grid, now));
            (self.rival, self.since) = (None, 0.0);
            self.faith = self.faith.min(0.6 * trust(best.proof + 0.5));
            self.clear = self.clear(best.grid, best.proof, now);
        }
    }

    /// Whether there is no doubt about a grid with so much proof. A wrong nod is worse than none.
    fn clear(&self, grid: Grid, proof: f32, now: f64) -> f32 {
        let heard = ((now - self.start - HEARD.start) / (HEARD.end - HEARD.start)).clamp(0.0, 1.0) as f32;
        if self.goes_on(&grid) {
            return 1.0;
        }
        trust(proof + self.true_so_far - (CLEAR - SURE) * (1.0 - heard)).max(smooth(5.0 * heard - 4.0))
    }

    /// Whether it is the beat that the song had before a jump.
    fn goes_on(&self, grid: &Grid) -> bool {
        self.known.is_some_and(|k| {
            (grid.period / k.period - 1.0).abs() < 0.03
                && (grid.at - k.at).abs() < FAR
                && (k.near(grid.at) - grid.at).abs() < 0.05 * k.period
        })
    }

    /// Whether what was expected of the last nods came true. Speech has a rhythm only when one looks back at it.
    fn compare(&mut self, grid: Grid, now: f64) {
        let (quarter, fine) = (grid.period / 4.0, grid.period / if grid.period > 0.7 { 8.0 } else { 4.0 });
        loop {
            let mut nod = grid.near(self.looked);
            if nod <= self.looked {
                nod += grid.period;
            }
            if nod + 2.0 * quarter > now {
                return;
            }
            self.looked = nod;
            let (mut on, mut off) = (0.0f32, 0.0f32);
            for hit in self.all.iter().filter(|h| h.drum != Drum::Other && (h.at - nod).abs() < 2.0 * quarter) {
                let away = (hit.at - nod) / fine;
                if (hit.at - nod).abs() < 0.035 {
                    on = on.max(hit.weight);
                } else if (away - away.round()).abs() * fine > 0.035 {
                    off = off.max(hit.weight);
                }
            }
            if on.max(off) > 0.0 {
                self.true_so_far += (on / (on + off) - self.true_so_far) * 0.2 * on.max(off);
            }
        }
    }

    /// The grid that fits best to the hits so far. With `around` only one that is close to it.
    fn search(&mut self, now: f64, around: Option<Grid>, memory: f64) -> Option<Guess> {
        let length = (now - self.start).min(memory);
        let mut sums = [0.0f32; 3];
        self.faded.clear();
        for hit in self.all.iter().filter(|h| h.at > now - length) {
            let (age, drum) = (now - hit.at, hit.drum as usize);
            let weight = hit.weight * (-age / FADES).exp() as f32;
            sums[drum] += weight;
            self.faded.push((age, drum, weight));
        }
        if sums.iter().sum::<f32>() < 0.2 {
            return None;
        }
        let easy = |period: f64| {
            let heard = period / self.speed.max(0.1);
            let off = (EASY.start / heard).max(heard / EASY.end).max(1.0).log2();
            (if heard < EASY.start { 5.5 * off * off } else { 1.9 * off + 5.0 * off * off }) as f32
        };
        let (low, high) = around.map_or((PERIODS.start, PERIODS.end), |g| (g.period * 0.98, g.period * 1.02));
        let mut best: Option<Guess> = None;
        let mut period = low;
        let hint = self.hint.map(|bpm| 60.0 / bpm);
        let by = if around.is_some() { 1.002 } else { FINER };
        while period <= high {
            let (this, heard) = (period, period / self.speed.max(0.1));
            period *= by;
            if around.is_none() && !HARD.contains(&heard) {
                continue;
            }
            let steps = (this / STEP).round() as usize;
            let bin = this / steps as f64;
            self.bins.iter_mut().for_each(|b| {
                b.clear();
                b.resize(steps, 0.0);
            });
            for (age, drum, weight) in &self.faded {
                let place = (age / this).fract() * steps as f64;
                let first = place.floor() as usize + steps;
                for i in 0..2 * NEAR {
                    let to = first + i + 1 - NEAR;
                    let off = (to as f64 - steps as f64 - place).abs() / NEAR as f64;
                    let part = weight * (1.0 - off).max(0.0) as f32;
                    self.bins[*drum][to % steps] += part;
                    self.bins[3][to % steps] += part;
                }
            }
            let decay = (-this / FADES).exp();
            let times = (length / this).max(1.0);
            let total = (1.0 - decay.powf(times)) / (1.0 - decay);
            let least = (times / (times + 0.6)) as f32;
            let mut like = -easy(this);
            if let Some(hint) = hint {
                let off = [0.5, 1.0, 2.0, 3.0].iter().map(|m| (this / hint / m).ln().abs()).fold(f64::MAX, f64::min);
                like += if off < 0.02 { 0.25 } else { -0.15 };
            }
            let known = self.known.filter(|k| now - self.start < 5.0 && (this / k.period - 1.0).abs() < 0.02);
            like += if known.is_some() { 0.5 } else { 0.0 };
            let whole: f32 = sums.iter().sum();
            let [half, third, thirds, quarter, quarters] =
                [0.5, 1.0 / 3.0, 2.0 / 3.0, 0.25, 0.75].map(|part| (part * steps as f64).round() as usize);
            let fades = (-bin / FADES).exp() as f32;
            let mut nods = total as f32 / fades;
            for phase in 0..steps {
                nods *= fades;
                let grid = Grid { at: now - phase as f64 * bin, period: this };
                if around.is_some_and(|g| (g.near(grid.at) - grid.at).abs() >= 0.12 * g.period) {
                    continue;
                }
                let at = |bins: &[f32], behind: usize| {
                    bins[if phase + behind < steps { phase + behind } else { phase + behind - steps }]
                };
                let [kicks, snares, others, any] = &self.bins;
                let down = [kicks, snares, others].map(|b| (b[phase] / nods).min(1.0));
                // Snares are on beats. One here and there between two nods says that he is off.
                let up = ((at(snares, half) / nods - 0.5) * 2.0).clamp(0.0, 1.0);
                let pure = kicks[phase] / sums[0].max(0.3);
                let two = any[phase] + at(any, half);
                let four = two + at(any, quarter) + at(any, quarters);
                let three = any[phase] + at(any, third) + at(any, thirds);
                // How much more lies on the parts of a beat than if the hits were anywhere.
                let chance = |parts: f32| (parts * NEAR as f32 / steps as f32).min(0.9);
                let even = |sum: f32, parts: f32| (sum / whole - chance(parts)) / (1.0 - chance(parts));
                let even = even(four, 4.0).max(even(three, 3.0));
                let full = KICK_DOWN * down[0] + SNARE_DOWN * down[1] + OTHER_DOWN * down[2] + SNARE_UP * up;
                // Few hits lie on some grid by chance.
                let claps = snares[phase].max(at(snares, half)).max(at(snares, third) + at(snares, thirds));
                let claps = claps / sums[1].max(0.3);
                let order = ALL_KICKS * pure + ALL_SNARES * claps + EVEN * even;
                // Some kicks on his nods and some between them: he counts past the bar. With all of them it is
                // the pulse itself, and half of it is fine.
                let both = down[0].min(at(kicks, half) / nods);
                let all = down[0].min(at(kicks, third) / nods).min(at(kicks, thirds) / nods);
                let past = BOTH * (both * (1.0 - both)).max(all);
                let proof = least * (full + full.min(1.0) * order);
                let on = known.is_some() && !self.rested && self.goes_on(&grid);
                let score = proof + like - past + if on { GOES_ON } else { 0.0 };
                if best.is_none_or(|b| score > b.score) {
                    best = Some(Guess { grid, score, proof });
                }
            }
        }
        best
    }

    /// The same grid in the middle of the hits that lie on it.
    fn tight(&self, grid: Grid, now: f64) -> Grid {
        let mut grid = Grid { at: grid.near(now), ..grid };
        for _ in 0..2 {
            // A line through how far each hit is from its nod, over the time.
            let mut s = [0.0f64; 5];
            for hit in &self.all {
                let part = match hit.drum {
                    Drum::Kick => 1.0,
                    Drum::Snare => 0.6,
                    Drum::Other => 0.15,
                };
                let half = grid.period / 2.0;
                let nod = grid.at + ((hit.at - grid.at) / half).round() * half;
                let (off, age) = (hit.at - nod, hit.at - now);
                let near = (1.0 - (off / 0.045).powi(2)).max(0.0);
                let w = part * f64::from(hit.weight) * near * (age / (0.7 * FADES)).exp();
                for (s, x) in s.iter_mut().zip([1.0, age, off, age * age, age * off]) {
                    *s += w * x;
                }
            }
            let [w, x, y, xx, xy] = s;
            if w < 0.3 {
                break;
            }
            // It takes a while until the slope can be trusted.
            let spread = xx - x * x / w + 6.0;
            let slope = (xy - x * y / w) / spread;
            grid.at += y / w - slope * x / w;
            grid.period *= 1.0 + slope.clamp(-0.01, 0.01);
        }
        grid
    }

    /// Writes the nods down up to what is known, and those of the last second anew.
    fn plan_until(&mut self, now: f64) {
        let Some(grid) = self.grid else { return };
        while self.nods.back().is_some_and(|n| n.at > now - OPEN) {
            self.nods.pop_back();
        }
        while self.nods.len() > NODS {
            self.nods.pop_front();
        }
        let from = self.nods.back().map_or(self.start, |n| n.at + 0.6 * grid.period);
        let mut at = grid.near(from);
        if at < from {
            at += grid.period;
        }
        while at < now {
            let near = self.all.iter().filter(|h| h.drum != Drum::Other && (h.at - at).abs() < 0.03);
            let (sum, off) =
                near.fold((0.4, 0.0), |(s, o), h| (s + f64::from(h.weight), o + f64::from(h.weight) * (h.at - at)));
            self.nods.push_back(Nod { at: at + off / sum, force: 0.0 });
            at += grid.period;
        }
        for i in 0..self.nods.len() {
            let Nod { at, force } = self.nods[i];
            // It may be heard already. One that was left out until then would begin in the middle.
            if at > now - if force > 0.0 { 2.0 * OPEN } else { DUE } {
                self.nods[i].force = self.force(at, grid.period, now);
            }
        }
    }

    fn force(&self, at: f64, period: f64, now: f64) -> f32 {
        // Whether there are drums around it.
        let (mut there, mut of) = (0.0f32, 0.0f32);
        for n in -4i32..=4 {
            let half = at + f64::from(n) * period / 2.0;
            if half < self.start || half > now {
                continue;
            }
            let hits = self.all.iter().filter(|h| h.drum != Drum::Other && (h.at - half).abs() < 0.045);
            let far = 1.0 / (1.0 + n.unsigned_abs() as f32);
            there += far * hits.map(|h| h.weight).fold(0.0, f32::max);
            of += far * if n % 2 == 0 { 1.0 } else { 0.3 };
        }
        let drums = (there / of.max(0.1) * 1.4).min(1.0);
        let around = self.loud.iter().filter(|(t, _)| (t - at).abs() < 1.0);
        let (sum, count) = around.fold((0.0, 0.0f32), |(s, n), (_, e)| (s + e, n + 1.0));
        let loudest = self.loudest.max(sum / count.max(1.0));
        let part = 1.0 + (sum / count.max(1.0) / loudest.max(1e-9)).max(1e-4).log10() * 10.0 / 18.0;
        self.faith * self.clear * (0.3 + 0.7 * drums) * (0.55 + 0.45 * part.clamp(0.0, 1.0))
    }
}

/// How sure one can be with so much proof and so much that came true.
fn trust(speaks: f32) -> f32 {
    smooth((speaks - SURE) / 0.35 + 1.0)
}

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

impl Plan {
    /// Always the same rhythm, for when nobody can listen. `at` is the place of one nod.
    pub fn steady(at: f64, period: f64, force: f32) -> Self {
        let mut plan = Self { period, count: 1, lasts: f32::INFINITY, ..Self::default() };
        plan.nods[0] = Nod { at, force };
        plan
    }

    pub fn nods(&self) -> &[Nod] {
        &self.nods[..self.count]
    }

    /// The nod before a place and the one after it. Behind the last one it goes on as it was, for a while.
    pub fn around(&self, place: f64) -> (Option<Nod>, Option<Nod>) {
        let nods = self.nods();
        let next = nods.partition_point(|n| n.at <= place);
        if next < nods.len() {
            return (next.checked_sub(1).map(|i| nods[i]), Some(nods[next]));
        }
        let Some(last) = nods.last().filter(|_| self.period > 0.0) else { return (None, None) };
        let gone = ((place - last.at) / self.period).floor();
        let nod =
            |n: f64| Nod { at: last.at + n * self.period, force: last.force * (1.0 - n as f32 / self.lasts).max(0.0) };
        (Some(nod(gone)), Some(nod(gone + 1.0)))
    }
}
