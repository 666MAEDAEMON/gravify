//! The saved songs that lie on a PC. The server leaves them out of the list of Liked Songs, so they are put in
//! here at the place their date gives them. Which songs these are is read from the collection.

use futures_util::future::join_all;
use gravify_api::genres::SavedLocal;
use gravify_api::{ApiError, SpotifyClient};
use gravify_model::local::{described, respelled, same, Address};
use gravify_model::{Page, PageCursor, Track, Uri, UriKind};
use std::collections::BTreeMap;
use std::sync::{Mutex as Lock, MutexGuard, PoisonError};
use std::time::Duration;
use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;
use tokio::sync::Mutex;
use tokio::time::Instant;

/// Changes elsewhere arrive as news. This is for those that were missed.
const KEPT: Duration = Duration::from_secs(30 * 60);
/// What is saved here comes back as news.
const ECHO: Duration = Duration::from_secs(10);
/// How long the list is not asked for again after a failure.
const REST: Duration = Duration::from_secs(60);

/// To find the places of all of them so many pages are asked for at once, so many times, with so many rows each.
const AT_ONCE: usize = 6;
const ROUNDS: usize = 6;
const ROWS: usize = 100;

/// How many songs of the server are newer than a local one: at least and at most.
type Rank = (usize, usize);
const UNKNOWN: Rank = (0, usize::MAX);

#[derive(Default)]
struct Known {
    account: u64,
    songs: Vec<SavedLocal>,
    /// For each of `songs`, as far as the pages that were read tell.
    ranks: Vec<Rank>,
    read: Option<Instant>,
    failed: Option<(Instant, ApiError)>,
    /// The list of the server has them itself. That was never seen, but it would show each of them twice.
    listed: bool,
    /// How many songs that list has.
    total: Option<usize>,
}

#[derive(Default)]
struct Outside {
    accounts: u64,
    edits: Vec<Edit>,
    /// Counts all of them.
    edited: u64,
    last: Option<Instant>,
    /// Songs of the server came or went, so the places of the others are different.
    moved: bool,
    outdated: bool,
}

struct Edit {
    uris: Vec<Uri>,
    to: bool,
    /// Unix seconds.
    at: u64,
}

#[derive(Default)]
pub struct SavedLocals {
    /// Held while the list is on its way, so that questions share the request.
    known: Mutex<Known>,
    /// Held while the places of all of them are looked for, so that this goes on once, and when it failed last.
    places: Mutex<Option<Instant>>,
    /// Never held for long.
    outside: Lock<Outside>,
}

/// The songs with what is known about their places.
#[derive(Clone, Default)]
struct Places {
    account: u64,
    songs: Vec<SavedLocal>,
    ranks: Vec<Rank>,
    listed: bool,
    total: Option<usize>,
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs()
}

impl SavedLocals {
    fn outside(&self) -> MutexGuard<'_, Outside> {
        self.outside.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Another account signs in.
    pub fn clear(&self) {
        let mut outside = self.outside();
        *outside = Outside { accounts: outside.accounts + 1, ..Default::default() };
    }

    /// Something was saved or removed from here.
    pub fn change(&self, uris: &[Uri], to: bool) {
        let mut outside = self.outside();
        outside.moved |= uris.iter().any(|uri| uri.kind() == UriKind::Track);
        outside.last = Some(Instant::now());
        let uris: Vec<Uri> = uris.iter().filter(|uri| uri.kind() == UriKind::Local).cloned().collect();
        if !uris.is_empty() {
            outside.edited += 1;
            outside.edits.push(Edit { uris, to, at: now() });
        }
    }

    /// Something was saved or removed, maybe on another device.
    pub fn news(&self) {
        let mut outside = self.outside();
        outside.moved = true;
        if outside.last.is_none_or(|at| at.elapsed() >= ECHO) {
            outside.outdated = true;
        }
    }

    /// Some of a change may have worked before it failed.
    pub fn unsure(&self) {
        let mut outside = self.outside();
        (outside.outdated, outside.moved) = (true, true);
    }

    /// The number of the last change from here, for [`Self::put`].
    pub fn edited(&self) -> (u64, u64) {
        let outside = self.outside();
        (outside.accounts, outside.edited)
    }

    /// Somebody has read the whole collection. A change since then goes before it.
    pub async fn put(&self, songs: Vec<SavedLocal>, since: (u64, u64)) {
        let mut known = self.known.lock().await;
        self.catch_up(&mut known);
        if self.edited() == since {
            known.set(songs);
        }
    }

    fn catch_up(&self, known: &mut Known) {
        let mut outside = self.outside();
        if known.account != outside.accounts {
            *known = Known { account: outside.accounts, ..Default::default() };
        }
        if std::mem::take(&mut outside.outdated) {
            known.read = None;
        }
        if std::mem::take(&mut outside.moved) {
            known.ranks.fill(UNKNOWN);
            known.total = None;
        }
        for edit in outside.edits.drain(..) {
            known.edit(edit);
        }
    }

    /// The list, and why it could not be read when it is an old one.
    async fn read(&self, client: &SpotifyClient, me: &str) -> (Places, Option<ApiError>) {
        let mut known = self.known.lock().await;
        self.catch_up(&mut known);
        let mut failed = None;
        if known.read.is_none_or(|at| at.elapsed() >= KEPT) {
            let rest = known.failed.as_ref().filter(|(at, _)| at.elapsed() < REST);
            failed = rest.map(|(_, e)| e.clone());
            if failed.is_none() {
                match client.saved_local(me).await {
                    Ok(songs) => known.set(songs),
                    Err(e) => {
                        // The connection has its own way of coming back.
                        known.failed = (!matches!(e, ApiError::Offline(_))).then(|| (Instant::now(), e.clone()));
                        failed = Some(e);
                    }
                }
            }
            self.catch_up(&mut known);
        }
        let (songs, ranks) = (known.songs.clone(), known.ranks.clone());
        (Places { account: known.account, songs, ranks, listed: known.listed, total: known.total }, failed)
    }

    /// Whether songs are saved. Without the list nothing is said about them.
    pub async fn has(&self, client: &SpotifyClient, me: &str, uris: &[Uri]) -> Result<Vec<(Uri, bool)>, ApiError> {
        let (places, failed) = self.read(client, me).await;
        match failed {
            Some(e) => Err(e),
            None => Ok(uris.iter().map(|uri| (uri.clone(), places.songs.iter().any(|s| same(&s.uri, uri)))).collect()),
        }
    }

    /// How long they are together, by their addresses.
    pub async fn length_ms(&self, client: &SpotifyClient, me: &str) -> u64 {
        let songs = self.read(client, me).await.0.songs;
        songs.iter().filter_map(|s| Address::of(&s.uri)).map(|a| a.seconds * 1000).sum()
    }

    /// The addresses as they stand in the collection. Another spelling would not be found there.
    pub async fn spelled(&self, uris: &[Uri]) -> Vec<Uri> {
        let mut known = self.known.lock().await;
        self.catch_up(&mut known);
        let find = |uri: &Uri| known.songs.iter().find(|s| same(&s.uri, uri)).map(|s| s.uri.clone());
        uris.iter().map(|uri| find(uri).unwrap_or_else(|| respelled(uri).into_owned())).collect()
    }

    /// A page of Liked Songs with the local ones at their places.
    pub async fn page(
        &self,
        client: &SpotifyClient,
        me: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Page<Track>, ApiError> {
        let mut rows = Rows::default();
        if offset == 0 {
            // The top of the list is needed in any case. Its first question means that all of it is read again.
            self.outside().moved = true;
        }
        let (places, first) = tokio::join!(self.read(client, me), async {
            if offset == 0 {
                Some(client.liked_songs(PageCursor::first(limit as u64)).await)
            } else {
                None
            }
        });
        // Without them the list is still a good one.
        let (mut places, _) = places;
        if let Some(page) = first {
            rows.take(page?, &mut places);
        }
        while let Some(at) = rows.missing(&places, offset, limit) {
            let page = client.liked_songs(PageCursor::new(at as u64, limit as u64)).await?;
            rows.take(page, &mut places);
        }
        places.total = rows.total.or(places.total);
        self.learn(&places).await;
        Ok(rows.merged(&places, offset, limit))
    }

    /// The songs, and how many of the server's stand before each in the whole list. The player gets that list without them.
    /// The music waits for it, so it asks for several pages at once. When they do not come, only those songs are in it
    /// whose place is known.
    pub async fn places(&self, client: &SpotifyClient, me: &str) -> Vec<(Uri, usize)> {
        let mut last = self.places.lock().await;
        let (mut places, _) = self.read(client, me).await;
        let mut rows = Rows { total: places.total, ..Default::default() };
        let mut failed = last.is_some_and(|at| at.elapsed() < REST);
        for _ in 0..if failed { 0 } else { ROUNDS } {
            let asked = rows.next(&places).into_iter();
            let pages = asked.map(|at| client.liked_songs(PageCursor::new(at as u64, ROWS as u64)));
            let pages = join_all(pages).await;
            if pages.is_empty() {
                break;
            }
            for page in pages {
                match page {
                    Ok(page) => rows.take(page, &mut places),
                    Err(e) => {
                        failed = true;
                        // The connection has its own way of coming back.
                        *last = (!matches!(e, ApiError::Offline(_))).then(Instant::now).or(*last);
                    }
                }
            }
            if failed {
                break;
            }
        }
        places.total = rows.total.or(places.total);
        self.learn(&places).await;
        if places.listed {
            return Vec::new();
        }
        let most = places.total.unwrap_or(usize::MAX);
        let all = places.songs.into_iter().zip(places.ranks).map(|(song, (low, high))| (song.uri, low, high.min(most)));
        // Of a place that is not known exactly the middle is nearest to it.
        let near = |low: usize, high: usize| low.min(high) + high.saturating_sub(low) / 2;
        all.filter(|(_, low, high)| !failed || low >= high).map(|(uri, low, high)| (uri, near(low, high))).collect()
    }

    /// Keeps what the pages told, so that the next ones need one request each.
    async fn learn(&self, places: &Places) {
        let mut known = self.known.lock().await;
        if self.outside().accounts != places.account {
            return;
        }
        known.listed |= places.listed;
        // The pages are from before the last change.
        if std::mem::take(&mut self.outside().moved) {
            known.ranks.fill(UNKNOWN);
            known.total = None;
            return;
        }
        self.catch_up(&mut known);
        known.total = places.total;
        if known.songs == places.songs {
            for (known, new) in known.ranks.iter_mut().zip(&places.ranks) {
                *known = (known.0.max(new.0), known.1.min(new.1));
                if known.0 > known.1 {
                    *known = UNKNOWN;
                }
            }
        }
    }
}

impl Known {
    fn set(&mut self, songs: Vec<SavedLocal>) {
        if self.songs != songs {
            self.ranks = vec![UNKNOWN; songs.len()];
            self.songs = songs;
        }
        self.read = Some(Instant::now());
        self.failed = None;
    }

    fn edit(&mut self, Edit { uris, to, at }: Edit) {
        self.songs.retain(|song| !uris.iter().any(|uri| same(uri, &song.uri)));
        if to {
            self.songs.splice(0..0, uris.into_iter().map(|uri| SavedLocal { uri, added: at }));
        }
        self.ranks = vec![UNKNOWN; self.songs.len()];
    }
}

/// Rows of the server by their number, with the second they were saved in.
#[derive(Default)]
struct Rows {
    rows: BTreeMap<usize, (Track, u64)>,
    total: Option<usize>,
}

fn seconds(date: Option<&str>) -> Option<u64> {
    let at = OffsetDateTime::parse(date?, &Rfc3339).ok()?;
    at.unix_timestamp().try_into().ok()
}

fn date(seconds: u64) -> Option<String> {
    let at = OffsetDateTime::from_unix_timestamp(seconds.try_into().ok()?).ok()?;
    let (day, time) = (at.date(), at.time());
    let (hour, minute, second) = time.as_hms();
    Some(format!("{day}T{hour:02}:{minute:02}:{second:02}Z"))
}

impl Places {
    /// How many local songs come before the merged row `at`, at least and at most.
    fn before(&self, at: usize) -> (usize, usize) {
        let count = |rank: fn(&Rank) -> usize| {
            self.ranks.iter().enumerate().filter(|(i, r)| rank(r).saturating_add(*i) < at).count()
        };
        (count(|r| r.1), count(|r| r.0))
    }

    /// The local songs before a song of the server. One of the same second comes first.
    fn newer(&self, added: u64) -> usize {
        self.songs.iter().take_while(|s| s.added >= added).count()
    }
}

impl Rows {
    fn take(&mut self, page: Page<Track>, places: &mut Places) {
        let from = page.offset as usize;
        // A list without its length ends where nothing comes any more.
        let end = from + page.items.len();
        let short = page.next.is_none() || page.items.is_empty();
        self.total = page.total.map(|n| n as usize).or(self.total).or(short.then_some(end));
        places.listed |= page.items.iter().any(|t| t.uri.kind() == UriKind::Local);
        if page.items.is_empty() {
            self.total = Some(self.total.map_or(from, |total| total.min(from)));
        }
        let mut last = u64::MAX;
        for (i, track) in page.items.into_iter().enumerate() {
            last = seconds(track.added_at.as_deref()).unwrap_or(last);
            for (song, rank) in places.songs.iter().zip(&mut places.ranks) {
                if song.added >= last {
                    rank.1 = rank.1.min(from + i);
                } else {
                    rank.0 = rank.0.max(from + i + 1);
                }
            }
            self.rows.insert(from + i, (track, last));
        }
    }

    /// Where the next pages begin that tell most about the places which are still open.
    fn next(&self, places: &Places) -> Vec<usize> {
        let mut next: Vec<usize> = Vec::new();
        if places.listed {
            return next;
        }
        // Where least is known comes first, and of the songs that lie between the same two rows some of each part.
        let mut from = 0;
        let gaps = places.ranks.chunk_by(|a, b| a == b).map(|same| {
            let songs = &places.songs[from..from + same.len()];
            from += same.len();
            (same[0].0, same[0].1.min(self.total.unwrap_or(usize::MAX)), songs)
        });
        let mut gaps: Vec<_> = gaps.filter(|(low, high, _)| low < high).collect();
        gaps.sort_by_key(|(low, high, _)| std::cmp::Reverse(high - low));
        let some = gaps.into_iter().flat_map(|(low, high, songs)| {
            let step = songs.len().div_ceil(AT_ONCE);
            songs.iter().skip(step / 2).step_by(step).map(move |song| (low, high, song))
        });
        for (low, high, song) in some {
            let last = high.saturating_sub(ROWS).max(low);
            let around = |row: usize| row.saturating_sub(ROWS / 2).clamp(low, last);
            let newer = low.checked_sub(1).and_then(|row| self.rows.get(&row));
            let asked = match (newer, self.rows.get(&high)) {
                // The date gives a good guess, and where the dates are uneven the middle does.
                (Some((_, newer)), Some((_, older))) => {
                    let part = newer.saturating_sub(song.added) as f64 / newer.saturating_sub(*older).max(1) as f64;
                    [around(low + ((high - low) as f64 * part) as usize), around(low + (high - low) / 2)]
                }
                // Both ends have to be read for that. How far down the last one is says the first answer.
                _ if self.total.is_none() => [low, low],
                _ => [low, last],
            };
            for at in asked {
                if next.len() < AT_ONCE && next.iter().all(|other| at.abs_diff(*other) >= ROWS / 2) {
                    next.push(at);
                }
            }
        }
        next
    }

    /// The rows of the server that a merged page can need.
    fn window(&self, places: &Places, offset: usize, limit: usize) -> (usize, usize) {
        let end = offset + limit;
        let window = match places.listed {
            true => (offset, end),
            false => (offset - places.before(offset).1, end - places.before(end).0),
        };
        let total = self.total.unwrap_or(usize::MAX);
        (window.0.min(total), window.1.min(total))
    }

    /// Where the next request begins, while something is missing.
    fn missing(&self, places: &Places, offset: usize, limit: usize) -> Option<usize> {
        let (from, to) = self.window(places, offset, limit);
        // A page of nothing but local songs still has to say how many there are in all.
        let uncounted = self.total.or(places.total).is_none().then_some(from);
        let first = (from..to).find(|at| !self.rows.contains_key(at)).or(uncounted)?;
        // With many local songs the middle tells more than the beginning.
        let middle = from + (to - from).saturating_sub(limit) / 2;
        Some(if to - from > 2 * limit && !self.rows.contains_key(&middle) { middle } else { first })
    }

    fn merged(mut self, places: &Places, offset: usize, limit: usize) -> Page<Track> {
        let (from, to) = self.window(places, offset, limit);
        let none = Vec::new();
        let songs = if places.listed { &none } else { &places.songs };
        let total = places.total.unwrap_or(to);
        let before = |added: u64| if places.listed { 0 } else { places.newer(added) };
        // The local songs before the first of these rows that are not on an earlier page.
        let mut next = match self.rows.get(&from) {
            Some((_, added)) => {
                let all = before(*added);
                all - (from + all).saturating_sub(offset).min(all)
            }
            None => (offset - from).min(songs.len()),
        };
        let mut at = from + next;
        let mut items = Vec::with_capacity(limit);
        let end = offset + limit;
        let mut push = |track: Track| {
            if (offset..end).contains(&at) {
                items.push(track);
            }
            at += 1;
        };
        let local =
            |song: &SavedLocal| Track { added_at: date(song.added).map(Into::into), ..described(song.uri.clone(), "") };
        for row in from..to {
            let Some((track, added)) = self.rows.remove(&row) else { break };
            let upto = before(added);
            songs[next.min(upto)..upto].iter().for_each(|song| push(local(song)));
            next = next.max(upto);
            push(track);
        }
        // The next song of the server is on a later page, so what is left of this one is local.
        songs[next..].iter().take(limit).for_each(|song| push(local(song)));
        let all = total + songs.len();
        Page {
            next: (offset + items.len() < all && !items.is_empty()).then(|| PageCursor::new(end as u64, limit as u64)),
            offset: offset as u64,
            limit: limit as u64,
            total: Some(all as u64),
            items,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use gravify_api::{Transport, TransportRequest, TransportResponse};
    use gravify_model::local::address;
    use serde_json::json;
    use std::sync::Arc;

    /// Liked Songs as the server knows them, the newest first.
    #[derive(Default)]
    struct Server {
        /// Address and second.
        listed: Lock<Vec<(String, u64)>>,
        local: Lock<Vec<(String, u64)>>,
        /// The requests for the list, and for the collection.
        asked: Lock<(usize, usize)>,
        refused: Lock<bool>,
        /// The list answers 429 from this row on.
        busy: Lock<Option<u64>>,
    }

    fn part(field: u8, data: &[u8]) -> Vec<u8> {
        assert!(data.len() < 1 << 14);
        let mut out = vec![field << 3 | 2];
        if data.len() > 127 {
            out.push(data.len() as u8 | 128);
            out.push((data.len() >> 7) as u8);
        } else {
            out.push(data.len() as u8);
        }
        out.extend(data);
        out
    }

    #[async_trait]
    impl Transport for Server {
        async fn send(&self, request: TransportRequest) -> Result<TransportResponse, ApiError> {
            // An answer takes time, so others get their turn.
            tokio::task::yield_now().await;
            let mut asked = self.asked.lock().unwrap();
            let (status, body) = if request.url.contains("/collection/v2/paging") {
                asked.1 += 1;
                let mut out = Vec::new();
                for (uri, added) in self.local.lock().unwrap().iter() {
                    let mut item = part(1, uri.as_bytes());
                    item.push(0x10);
                    let mut n = *added;
                    while n > 127 {
                        item.push(n as u8 | 128);
                        n >>= 7;
                    }
                    item.push(n as u8);
                    out.extend(part(1, &item));
                }
                out.extend(part(1, &part(1, b"spotify:track:last")));
                (if *self.refused.lock().unwrap() { 403 } else { 200 }, out)
            } else {
                asked.0 += 1;
                let asked = request.variables.unwrap();
                let (offset, limit) = (asked["offset"].as_u64().unwrap(), asked["limit"].as_u64().unwrap());
                if self.busy.lock().unwrap().is_some_and(|from| offset >= from) {
                    return Err(ApiError::RateLimited { retry_after: None });
                }
                let all = self.listed.lock().unwrap();
                let rows = all.iter().skip(offset as usize).take(limit as usize).map(|(uri, added)| {
                    json!({ "addedAt": { "isoString": date(*added) },
                        "track": { "_uri": uri, "data": { "__typename": "Track", "uri": uri, "name": uri } } })
                });
                let rows: Vec<_> = rows.collect();
                let tracks = json!({ "totalCount": all.len(), "items": rows });
                (200, json!({ "data": { "me": { "library": { "tracks": tracks } } } }).to_string().into())
            };
            Ok(TransportResponse { status, body, content_type: None, headers: Vec::new() })
        }
    }

    struct Test {
        server: Arc<Server>,
        client: SpotifyClient,
        saved: SavedLocals,
    }

    fn song(n: usize) -> Uri {
        address("Fern", "", &format!("L{n}"), 61)
    }

    impl Test {
        /// The seconds in which songs were saved: those of Spotify and those of a PC.
        fn new(listed: &[u64], local: &[u64]) -> Self {
            let server = Arc::new(Server::default());
            let named = |all: &[u64], name: &dyn Fn(usize) -> String| {
                let mut all: Vec<_> = all.iter().enumerate().map(|(n, at)| (name(n), *at)).collect();
                all.sort_by_key(|(_, at)| std::cmp::Reverse(*at));
                all
            };
            *server.listed.lock().unwrap() = named(listed, &|n| format!("spotify:track:{n}"));
            *server.local.lock().unwrap() = named(local, &|n| song(n).as_str().into());
            Self { client: SpotifyClient::new(server.clone()), server, saved: SavedLocals::default() }
        }

        async fn page(&self, offset: usize, limit: usize) -> Page<Track> {
            let page = self.saved.page(&self.client, "me", offset, limit).await.unwrap();
            assert_eq!((page.offset, page.limit), (offset as u64, limit as u64));
            page
        }

        /// All of the list, a local song before one of Spotify that was saved in the same second.
        fn whole(&self) -> Vec<String> {
            let local =
                self.server.local.lock().unwrap().iter().map(|(uri, at)| (uri.clone(), *at)).collect::<Vec<_>>();
            let listed = self.server.listed.lock().unwrap();
            let mut all: Vec<_> = local.into_iter().chain(listed.iter().cloned()).collect();
            all.sort_by_key(|(_, at)| std::cmp::Reverse(*at));
            all.into_iter().map(|(uri, _)| uri).collect()
        }

        fn asked(&self) -> (usize, usize) {
            std::mem::take(&mut *self.server.asked.lock().unwrap())
        }
    }

    fn uris(page: &Page<Track>) -> Vec<String> {
        page.items.iter().map(|t| t.uri.as_str().to_owned()).collect()
    }

    #[tokio::test]
    async fn local_songs_stand_in_liked_songs_where_their_date_puts_them() {
        let t = Test::new(&[1_700_000_300, 1_700_000_100], &[1_700_000_200]);
        let page = t.page(0, 100).await;
        assert_eq!(uris(&page), ["spotify:track:0", song(0).as_str(), "spotify:track:1"]);
        assert_eq!((page.total, page.next), (Some(3), None));
        let row = &page.items[1];
        assert_eq!((&*row.name, &*row.artists[0].name, row.duration_ms), ("L0", "Fern", 61_000));
        assert_eq!(row.added_at.as_deref(), Some("2023-11-14T22:16:40Z"));
        assert_eq!(t.asked(), (1, 1));
    }

    #[tokio::test]
    async fn the_pages_together_are_the_whole_list_in_every_order() {
        // Numbers that look accidental but are the same each time.
        let mut seed = 7_u64;
        let mut some = |most: u64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) % most
        };
        for round in 0..400 {
            let (n, k, limit) = (some(60) as usize, some(24) as usize, 1 + some(9) as usize);
            // Few seconds, so that many are the same.
            let spread = 1 + some(80);
            let listed: Vec<u64> = (0..n).map(|_| 1000 + some(spread)).collect();
            let local: Vec<u64> = (0..k).map(|_| 990 + some(spread + 20)).collect();
            let t = Test::new(&listed, &local);
            let whole = t.whole();
            let mut offsets: Vec<usize> = (0..=(n + k) / limit).map(|p| p * limit).collect();
            for i in (1..offsets.len()).rev() {
                offsets.swap(i, some(i as u64 + 1) as usize);
            }
            for offset in offsets {
                let page = t.page(offset, limit).await;
                let wanted: Vec<_> = whole.iter().skip(offset).take(limit).cloned().collect();
                assert_eq!(uris(&page), wanted, "round {round}: {n} + {k}, {limit} from {offset}");
                assert_eq!(page.total, Some((n + k) as u64), "round {round}");
                assert_eq!(page.next.is_some(), offset + limit < n + k, "round {round}");
            }
        }
    }

    #[tokio::test]
    async fn once_the_places_are_known_each_page_takes_one_request() {
        let listed: Vec<u64> = (0..5000).map(|n| 1_000_000 - n * 10).collect();
        let t = Test::new(&listed, &[999_995, 999_000, 990_005, 990_004]);
        t.page(0, 100).await;
        assert_eq!(t.asked(), (1, 1));
        t.page(100, 100).await;
        assert!(t.asked().0 <= 2);
        // Far below, where nothing is known of the two others yet.
        t.page(3000, 100).await;
        assert!(t.asked().0 <= 2);
        for offset in (3100..5000).step_by(100) {
            assert_eq!(t.page(offset, 100).await.items.len(), 100);
        }
        assert_eq!(t.asked(), (19, 0));
    }

    #[tokio::test]
    async fn the_player_is_told_the_same_places_with_few_requests() {
        let listed: Vec<u64> = (0..5000).map(|n| 1_000_000 - n * 10).collect();
        // Before the first, in the second of another one, two together in the middle, and behind the last.
        let t = Test::new(&listed, &[1_000_005, 999_000, 970_005, 970_003, 5]);
        let places = t.saved.places(&t.client, "me").await;
        assert_eq!(places.iter().map(|p| p.1).collect::<Vec<_>>(), [0, 100, 3000, 3000, 5000]);
        let mut whole: Vec<_> = t.server.listed.lock().unwrap().iter().map(|(uri, _)| uri.clone()).collect();
        for (i, (uri, before)) in places.iter().enumerate() {
            whole.insert(before + i, uri.as_str().into());
        }
        assert_eq!(whole, t.whole());
        let asked = t.asked().0;
        assert!(asked <= 12, "{asked}");
        assert_eq!(t.saved.places(&t.client, "me").await, places);
        assert_eq!(t.asked(), (0, 0), "they are known now");
        // An empty list, and one that has them itself.
        let empty = Test::new(&[], &[7]);
        assert_eq!(empty.saved.places(&empty.client, "me").await, [(song(0), 0)]);
        let own = Test::new(&[50, 40], &[45]);
        own.server.listed.lock().unwrap().insert(1, (song(0).as_str().into(), 45));
        assert!(own.saved.places(&own.client, "me").await.is_empty());
    }

    /// Many saved in one minute and then none for weeks, and the list was just opened, which shows only its beginning.
    #[tokio::test]
    async fn the_places_are_found_where_the_dates_are_uneven() {
        let mut at = 1_700_000_000;
        let listed: Vec<u64> = (0..10_000_u64)
            .map(|n| {
                at -= if n % 40 == 0 { n * 7919 % 3_000_000 } else { n * 31 % 60 };
                at
            })
            .collect();
        let local = [900, 2345, 4711, 7003, 9120].map(|n| listed[n] + 1);
        let t = Test::new(&listed, &local);
        t.page(0, 100).await;
        t.asked();
        let places = t.saved.places(&t.client, "me").await;
        let right = local.map(|at| listed.iter().filter(|other| **other > at).count());
        assert_eq!(places.iter().map(|p| p.1).collect::<Vec<_>>(), right);
        let asked = t.asked().0;
        assert!(asked <= 25, "{asked}");
    }

    /// They cannot all be found with so few pages. What is left is not far from its place.
    #[tokio::test]
    async fn many_local_songs_are_all_near_their_places() {
        let mut at = 1_700_000_000;
        let dates = (0..10_000_u64).map(|n| {
            at -= if n % 40 == 0 { n * 7919 % 3_000_000 } else { n * 31 % 60 };
            at
        });
        let listed: Vec<u64> = dates.collect();
        for many in [100, 900] {
            let mut right: Vec<usize> = (0..many).map(|n| n * 7919 % 10_000).collect();
            right.sort_unstable();
            let t = Test::new(&listed, &right.iter().map(|n| listed[*n] + 1).collect::<Vec<_>>());
            t.page(0, 100).await;
            t.asked();
            let places = t.saved.places(&t.client, "me").await;
            let newer = |n: &usize| listed.partition_point(|at| *at > listed[*n] + 1);
            let off = places.iter().zip(&right).map(|(place, n)| place.1.abs_diff(newer(n))).max();
            assert!(places.len() == many && off < Some(500), "{many}: {off:?}");
            let asked = t.asked().0;
            assert!(asked <= AT_ONCE * ROUNDS, "{asked}");
        }
    }

    /// Who presses play again and again starts one search.
    #[tokio::test]
    async fn the_places_are_looked_for_once_at_a_time() {
        let listed: Vec<u64> = (0..5000).map(|n| 1_000_000 - n * 10).collect();
        let t = Test::new(&listed, &[999_995, 970_005]);
        let one = t.saved.places(&t.client, "me").await;
        let alone = t.asked();
        t.saved.unsure();
        let ask = || t.saved.places(&t.client, "me");
        let (a, b, c) = tokio::join!(ask(), ask(), ask());
        assert!(a == one && b == one && c == one);
        assert_eq!(t.asked(), alone, "as many as for one");
    }

    #[tokio::test(start_paused = true)]
    async fn the_places_are_not_looked_for_again_right_after_a_failure() {
        let listed: Vec<u64> = (0..5000).map(|n| 1_000_000 - n * 10).collect();
        let t = Test::new(&listed, &[999_995, 970_005]);
        let ask = || t.saved.places(&t.client, "me");
        let one = ask().await;
        t.saved.unsure();
        *t.server.busy.lock().unwrap() = Some(100);
        assert_eq!(ask().await, [one[0].clone()], "the place of the other one is not known");
        t.asked();
        assert_eq!(ask().await, [one[0].clone()]);
        assert_eq!(t.asked(), (0, 0));
        *t.server.busy.lock().unwrap() = None;
        tokio::time::advance(REST).await;
        assert_eq!(ask().await, one);
    }

    #[tokio::test]
    async fn many_local_songs_do_not_need_many_requests() {
        let listed: Vec<u64> = (0..5000).map(|n| 1_000_000 - n * 10).collect();
        let local: Vec<u64> = (0..900).map(|n| 999_999 - n * 40).collect();
        let t = Test::new(&listed, &local);
        let whole = t.whole();
        let page = t.page(3000, 100).await;
        assert_eq!(uris(&page), whole[3000..3100]);
        assert!(t.asked().0 <= 8);
    }

    #[tokio::test]
    async fn a_list_that_has_them_itself_stays_as_it_is() {
        let t = Test::new(&[50, 40, 30, 20, 10], &[35]);
        t.server.listed.lock().unwrap().insert(2, (song(0).as_str().into(), 35));
        for _ in 0..2 {
            let page = t.page(0, 4).await;
            assert_eq!(uris(&page), ["spotify:track:0", "spotify:track:1", song(0).as_str(), "spotify:track:2"]);
            assert_eq!(page.total, Some(6));
            assert_eq!(uris(&t.page(4, 4).await), ["spotify:track:3", "spotify:track:4"]);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn what_is_saved_here_is_known_at_once_and_what_is_saved_elsewhere_after_the_news() {
        let t = Test::new(&[50, 40], &[45]);
        let has = async |n| t.saved.has(&t.client, "me", &[song(n)]).await.unwrap()[0].1;
        assert!(has(0).await && !has(1).await);
        t.saved.change(&[song(1)], true);
        t.saved.change(&[song(0)], false);
        // The echo of it is no news.
        t.saved.news();
        assert!(!has(0).await && has(1).await);
        assert_eq!(uris(&t.page(0, 9).await)[0], song(1).as_str());
        assert_eq!(t.asked(), (1, 1));
        tokio::time::advance(Duration::from_secs(11)).await;
        t.saved.news();
        assert!(has(0).await && !has(1).await);
        assert_eq!(t.asked(), (0, 1));
        t.saved.clear();
        t.server.local.lock().unwrap().clear();
        assert!(!has(0).await);
    }

    #[tokio::test(start_paused = true)]
    async fn without_the_collection_nothing_is_said_about_them_and_the_list_stays() {
        let t = Test::new(&[50, 40], &[45]);
        *t.server.refused.lock().unwrap() = true;
        assert!(t.saved.has(&t.client, "me", &[song(0)]).await.is_err(), "it is not known to be unsaved");
        assert_eq!(t.page(0, 9).await.total, Some(2));
        assert_eq!(t.asked(), (1, 1), "a refusal is not tried again at once");
        *t.server.refused.lock().unwrap() = false;
        tokio::time::advance(Duration::from_secs(61)).await;
        assert_eq!(t.page(0, 9).await.total, Some(3));
        // A song in another spelling is the same one.
        let old = Uri::parse("spotify:local:Fern::L%30:61").unwrap();
        assert!(t.saved.has(&t.client, "me", std::slice::from_ref(&old)).await.unwrap()[0].1);
        assert_eq!(t.saved.spelled(&[old]).await, [song(0)]);
    }

    #[tokio::test]
    async fn a_list_from_before_a_change_does_not_undo_it() {
        let t = Test::new(&[50], &[45]);
        let since = t.saved.edited();
        t.saved.change(&[song(1)], true);
        t.saved.put(vec![SavedLocal { uri: song(0), added: 45 }], since).await;
        t.saved.put(Vec::new(), t.saved.edited()).await;
        assert!(!t.saved.has(&t.client, "me", &[song(1)]).await.unwrap()[0].1);
        t.saved.change(&[song(1)], true);
        assert!(t.saved.has(&t.client, "me", &[song(1)]).await.unwrap()[0].1);
    }
}
