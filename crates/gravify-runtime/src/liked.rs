//! All saved songs and albums, and what is known about them. The official client's core has them at hand. Here they are
//! read when Liked Songs or the page of an artist needs them.
//!
//! The list comes in pages of 300, so a large collection takes many requests. An artist page therefore lives with a list
//! that is up to [`KEPT`] old: what is saved here changes it in place, and only news from another device makes it read
//! again earlier. What describes a song or an album stays the same and is asked for once.

use crate::saved_local::SavedLocals;
use futures_util::{stream, StreamExt};
use gravify_api::genres::{SavedLocal, TrackFacts, BATCH as SONGS};
use gravify_api::traits::{Identity, AT_ONCE, BATCH as ALBUMS};
use gravify_api::{ApiError, SpotifyClient};
use gravify_model::{Uri, UriKind};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex as Lock, PoisonError};
use std::time::Duration;
use tokio::sync::{Mutex, MutexGuard};
use tokio::time::Instant;

/// Liked Songs asks for the genres and for the length one after the other, and for both again after a song was saved.
const FRESH: Duration = Duration::from_secs(10);
/// After this time songs may have been saved on other devices, so that one more song does not make the length right.
const RECENT: Duration = Duration::from_secs(5 * 60);
/// How long the pages of artists use the same list.
const KEPT: Duration = Duration::from_secs(30 * 60);
/// News may come one after the other. The list is not read more often than this for the pages of artists.
const NEWS_APART: Duration = Duration::from_secs(5 * 60);
/// What is saved here comes back as news.
const ECHO: Duration = Duration::from_secs(10);
/// How long nothing is asked for after a refusal, unless the server names a longer time. It doubles each time.
const REST: Duration = Duration::from_secs(60);
const LONGEST_REST: Duration = Duration::from_secs(30 * 60);

/// Who asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum For {
    /// The chips and the length of Liked Songs.
    LikedSongs,
    /// "You liked" on the page of an artist.
    Artist,
}

#[derive(Default)]
pub struct Known {
    account: u64,
    /// In the order of the server.
    pub songs: Vec<Uri>,
    pub albums: Vec<Uri>,
    /// When the list was read.
    listed: Option<Instant>,
    /// Until when it is right for Liked Songs.
    fresh: Option<Instant>,
    news: bool,
    facts: HashMap<Uri, TrackFacts>,
    singers: HashMap<Uri, Arc<[Uri]>>,
    releases: HashMap<Uri, Option<Identity>>,
    rest: Option<Rest>,
}

/// A pause after a refusal.
#[derive(Clone, Copy)]
struct Rest {
    until: Instant,
    long: Duration,
    /// The server asked for it, so it holds for everyone.
    asked: bool,
}

#[derive(Default)]
struct Outside {
    accounts: u64,
    /// What was saved or removed from here, in this order.
    edits: Vec<(Vec<Uri>, bool)>,
    edited: Option<Instant>,
    news: bool,
    unsure: bool,
}

#[derive(Default)]
pub struct Liked {
    /// Held while the collection is on its way, so that questions share the requests.
    known: Mutex<Known>,
    /// Never held for long, so that a change does not wait for the requests of a page.
    outside: Lock<Outside>,
    /// The songs of this PC and others among them. Nobody describes those, their addresses say all there is.
    pub local: SavedLocals,
}

impl Liked {
    fn outside(&self) -> std::sync::MutexGuard<'_, Outside> {
        self.outside.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Another account signs in.
    pub fn clear(&self) {
        let mut outside = self.outside();
        *outside = Outside { accounts: outside.accounts + 1, ..Default::default() };
        self.local.clear();
    }

    /// Songs or albums were saved or removed from here. The list is right again without reading all of it.
    pub fn change(&self, uris: &[Uri], to: bool) {
        self.local.change(uris, to);
        let uris: Vec<Uri> =
            uris.iter().filter(|u| matches!(u.kind(), UriKind::Track | UriKind::Album)).cloned().collect();
        if !uris.is_empty() {
            let mut outside = self.outside();
            outside.edits.push((uris, to));
            outside.edited = Some(Instant::now());
        }
    }

    /// Some of a change may have worked before it failed.
    pub fn unsure(&self) {
        self.outside().unsure = true;
        self.local.unsure();
    }

    /// Something in the library changed, here or on another device.
    pub fn news(&self) {
        let mut outside = self.outside();
        if outside.edited.is_none_or(|at| at.elapsed() >= ECHO) {
            outside.news = true;
        }
        self.local.news();
    }

    /// The list, with everything about it that `purpose` needs.
    pub async fn read(
        &self,
        client: &SpotifyClient,
        me: &str,
        purpose: For,
    ) -> Result<MutexGuard<'_, Known>, ApiError> {
        let mut known = self.known.lock().await;
        self.catch_up(&mut known);
        let rest = known.rest.filter(|r| r.until > Instant::now() && (r.asked || purpose == For::Artist));
        let since = self.local.edited();
        let result = match rest {
            Some(rest) => Err(ApiError::RateLimited { retry_after: Some(rest.until - Instant::now()) }),
            None => match known.refresh(client, me, purpose, async |songs| self.local.put(songs, since).await).await {
                Ok(()) => {
                    known.rest = None;
                    Ok(())
                }
                Err(e) => Err(known.pause(e, purpose)),
            },
        };
        self.catch_up(&mut known);
        match result {
            // An older list is better than none.
            Err(e) if purpose != For::Artist || !known.complete() => Err(e),
            _ => Ok(known),
        }
    }

    /// Takes over what happened while nobody held the list.
    fn catch_up(&self, known: &mut Known) {
        let mut outside = self.outside();
        if known.account != outside.accounts {
            *known = Known { account: outside.accounts, ..Default::default() };
        }
        known.news |= std::mem::take(&mut outside.news);
        if std::mem::take(&mut outside.unsure) {
            (known.listed, known.fresh) = (None, None);
        }
        for (uris, to) in outside.edits.drain(..) {
            known.edit(&uris, to);
        }
    }
}

/// Asks about those of `all` that `known` does not have, a few batches at a time. What came before a failure stays.
macro_rules! complete {
    ($all:expr, $known:expr, $most:expr, |$group:ident| $ask:expr, $or:expr) => {{
        let missing: Vec<Uri> = $all.iter().filter(|u| !$known.contains_key(u)).cloned().collect();
        let asked: Vec<_> = missing.chunks($most).map(|$group| async move { ($group, $ask.await) }).collect();
        let mut answers = stream::iter(asked).buffer_unordered(AT_ONCE);
        while let Some(($group, found)) = answers.next().await {
            let mut found = found?;
            // What the server does not know is not asked for again.
            $known.extend($group.iter().map(|uri| (uri.clone(), found.remove(uri).map_or($or, Into::into))));
        }
    }};
}

impl Known {
    async fn refresh(
        &mut self,
        client: &SpotifyClient,
        me: &str,
        purpose: For,
        local: impl AsyncFnOnce(Vec<SavedLocal>),
    ) -> Result<(), ApiError> {
        let age = self.listed.map(|at| at.elapsed());
        let good = match purpose {
            For::LikedSongs => self.fresh.is_some_and(|until| until > Instant::now()),
            For::Artist => age.is_some_and(|age| age < if self.news { NEWS_APART } else { KEPT }),
        };
        if !good {
            let saved = client.saved_collection(me).await?;
            (self.songs, self.albums) = (saved.tracks, saved.albums);
            local(saved.local).await;
            self.listed = Some(Instant::now());
            self.fresh = Some(Instant::now() + FRESH);
            self.news = false;
            self.forget_removed();
        }
        match purpose {
            For::LikedSongs => {
                complete!(self.songs, self.facts, SONGS, |group| client.track_facts(group), Default::default());
            }
            For::Artist => {
                complete!(self.songs, self.singers, SONGS, |group| client.singers(group), Arc::from([]));
                complete!(self.albums, self.releases, ALBUMS, |group| client.identities(group), None);
            }
        }
        Ok(())
    }

    /// Everything that the page of an artist needs is there.
    fn complete(&self) -> bool {
        self.listed.is_some()
            && self.songs.iter().all(|uri| self.singers.contains_key(uri))
            && self.albums.iter().all(|uri| self.releases.contains_key(uri))
    }

    fn forget_removed(&mut self) {
        let songs: HashSet<&Uri> = self.songs.iter().collect();
        self.facts.retain(|uri, _| songs.contains(uri));
        self.singers.retain(|uri, _| songs.contains(uri));
        let albums: HashSet<&Uri> = self.albums.iter().collect();
        self.releases.retain(|uri, _| albums.contains(uri));
    }

    fn edit(&mut self, uris: &[Uri], to: bool) {
        let Some(listed) = self.listed else { return };
        self.fresh = (listed.elapsed() < RECENT).then(|| Instant::now() + FRESH);
        for uri in uris {
            let list = if uri.kind() == UriKind::Album { &mut self.albums } else { &mut self.songs };
            list.retain(|known| known != uri);
            if to {
                list.insert(0, uri.clone());
            }
        }
    }

    /// Nothing is asked for a while, so that the next page does not begin from the start again.
    fn pause(&mut self, e: ApiError, purpose: For) -> ApiError {
        let asked = match &e {
            // The connection has its own way of coming back.
            ApiError::Offline(_) => return e,
            ApiError::RateLimited { retry_after } => retry_after.unwrap_or_default(),
            // Liked Songs has a button to try again.
            _ if purpose == For::LikedSongs => return e,
            _ => Duration::ZERO,
        };
        let long = self.rest.map_or(REST, |before| (before.long * 2).min(LONGEST_REST)).max(asked);
        self.rest = Some(Rest { until: Instant::now() + long, long, asked: matches!(e, ApiError::RateLimited { .. }) });
        ApiError::RateLimited { retry_after: Some(long) }
    }

    pub fn facts(&self) -> impl Iterator<Item = (&Uri, &TrackFacts)> {
        self.songs.iter().filter_map(|uri| self.facts.get_key_value(uri))
    }

    /// The saved songs of an artist, and the saved releases with what is said about them.
    pub fn of(&self, artist: &Uri) -> (Vec<Uri>, Vec<(&Uri, &Identity)>) {
        let sings = |uri: &&Uri| self.singers.get(*uri).is_some_and(|all| all.contains(artist));
        let made = |id: &Identity| id.people.iter().any(|(_, uri)| uri.as_ref() == Some(artist));
        let release = |uri| self.releases.get(uri)?.as_ref().filter(|id| made(id)).map(|id| (uri, id));
        (self.songs.iter().filter(sings).cloned().collect(), self.albums.iter().filter_map(release).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use gravify_api::{Transport, TransportRequest, TransportResponse};

    /// Three songs of "a", one of them with "b", and an album of "b". Everything else is unknown.
    #[derive(Default)]
    struct Server {
        /// The number of requests for the list, and for what describes things.
        asked: Lock<(usize, usize)>,
        /// This request for a description is refused, and all after it.
        refuse_from: Lock<Option<usize>>,
        refuse_list: Lock<bool>,
        songs: Lock<Vec<String>>,
    }

    fn part(field: u8, data: &[u8]) -> Vec<u8> {
        let mut out = vec![field << 3 | 2];
        let mut n = data.len();
        while n > 127 {
            out.push(n as u8 | 128);
            n >>= 7;
        }
        out.push(n as u8);
        out.extend(data);
        out
    }

    #[async_trait]
    impl Transport for Server {
        async fn send(&self, request: TransportRequest) -> Result<TransportResponse, ApiError> {
            let mut asked = self.asked.lock().unwrap();
            let body = request.body.unwrap_or_default();
            let refused;
            let mut answer = Vec::new();
            if request.url.contains("/collection/v2/paging") {
                asked.0 += 1;
                refused = *self.refuse_list.lock().unwrap();
                let songs = self.songs.lock().unwrap();
                for uri in songs.iter().map(String::as_str).chain(["spotify:album:x"]) {
                    answer.extend(part(1, &part(1, uri.as_bytes())));
                }
            } else {
                asked.1 += 1;
                refused = self.refuse_from.lock().unwrap().is_some_and(|from| asked.1 >= from);
                let text = String::from_utf8_lossy(&body).into_owned();
                let mut group = vec![0x10, 0xb2, 1];
                for uri in self.songs.lock().unwrap().iter().map(String::as_str).chain(["spotify:album:x"]) {
                    if !text.contains(uri) || uri.ends_with("unknown") {
                        continue;
                    }
                    let people: &[&str] = match uri {
                        "spotify:album:x" => &["spotify:artist:b"],
                        "spotify:track:2" => &["spotify:artist:a", "spotify:artist:b"],
                        _ => &["spotify:artist:a"],
                    };
                    let mut who = part(2, b"name");
                    people.iter().for_each(|p| who.extend(part(5, &[part(1, b"N"), part(2, p.as_bytes())].concat())));
                    group.extend(part(3, &[part(2, uri.as_bytes()), part(3, &part(2, &who))].concat()));
                }
                answer = part(2, &group);
            }
            let (status, body) = if refused { (429, Vec::new()) } else { (200, answer) };
            Ok(TransportResponse { status, body, content_type: None, headers: Vec::new() })
        }
    }

    struct Test {
        server: Arc<Server>,
        client: SpotifyClient,
        liked: Liked,
    }

    impl Test {
        fn new(songs: usize) -> Self {
            let server = Arc::new(Server::default());
            *server.songs.lock().unwrap() = (1..=songs).map(|n| format!("spotify:track:{n}")).collect();
            Self { client: SpotifyClient::new(server.clone()), server, liked: Liked::default() }
        }

        async fn of(&self, artist: &str) -> Result<(Vec<String>, usize), ApiError> {
            let known = self.liked.read(&self.client, "me", For::Artist).await?;
            let (songs, releases) = known.of(&Uri::artist(artist));
            Ok((songs.iter().map(|u| u.id().to_owned()).collect(), releases.len()))
        }

        /// The requests since the last look.
        fn asked(&self) -> (usize, usize) {
            std::mem::take(&mut *self.server.asked.lock().unwrap())
        }
    }

    async fn later(seconds: u64) {
        tokio::time::advance(Duration::from_secs(seconds)).await;
    }

    #[tokio::test(start_paused = true)]
    async fn the_pages_of_artists_share_one_list_for_half_an_hour() {
        let t = Test::new(3);
        assert_eq!(t.of("a").await.unwrap(), (vec!["1".into(), "2".into(), "3".into()], 0));
        assert_eq!(t.asked(), (1, 2));
        later(20 * 60).await;
        assert_eq!(t.of("b").await.unwrap(), (vec!["2".into()], 1));
        assert_eq!(t.asked(), (0, 0));
        later(11 * 60).await;
        t.of("b").await.unwrap();
        // The list again, but not what describes the songs in it.
        assert_eq!(t.asked(), (1, 0));
    }

    #[tokio::test(start_paused = true)]
    async fn news_from_another_device_makes_the_list_read_again_but_not_each_time() {
        let t = Test::new(3);
        t.of("a").await.unwrap();
        t.asked();
        later(60).await;
        t.liked.news();
        t.of("a").await.unwrap();
        assert_eq!(t.asked(), (0, 0));
        later(5 * 60).await;
        t.of("a").await.unwrap();
        assert_eq!(t.asked(), (1, 0));
        // The echo of an own change is no news.
        t.liked.change(&[Uri::track("4")], true);
        t.liked.news();
        later(6 * 60).await;
        t.server.songs.lock().unwrap().insert(0, "spotify:track:4".into());
        assert_eq!(t.of("a").await.unwrap().0, ["4", "1", "2", "3"]);
        assert_eq!(t.asked(), (0, 1));
        t.liked.change(&[Uri::track("4"), Uri::track("2")], false);
        assert_eq!(t.of("a").await.unwrap().0, ["1", "3"]);
        assert_eq!(t.asked(), (0, 0));
    }

    #[tokio::test(start_paused = true)]
    async fn a_refusal_rests_and_goes_on_where_it_stopped() {
        let t = Test::new(1100);
        *t.server.refuse_from.lock().unwrap() = Some(2);
        let wait = |e| match e {
            Err(ApiError::RateLimited { retry_after: Some(wait) }) => wait.as_secs(),
            other => panic!("{other:?}"),
        };
        assert_eq!(wait(t.of("a").await), 60);
        assert_eq!(t.asked(), (1, 2));
        later(30).await;
        assert_eq!(wait(t.of("b").await), 30);
        assert_eq!(t.asked(), (0, 0), "another artist does not ask either");
        later(31).await;
        *t.server.refuse_from.lock().unwrap() = Some(1);
        assert_eq!(wait(t.of("a").await), 120);
        assert_eq!(t.asked(), (0, 1));
        later(121).await;
        *t.server.refuse_from.lock().unwrap() = None;
        assert_eq!(t.of("a").await.unwrap().0.len(), 1100);
        // The list and the first 500 songs were there.
        assert_eq!(t.asked(), (0, 3));
    }

    #[tokio::test(start_paused = true)]
    async fn the_list_is_read_again_after_a_removal_that_may_have_worked_in_part() {
        let t = Test::new(3);
        t.of("a").await.unwrap();
        t.asked();
        let memory = crate::fetch::Memory { liked: t.liked, ..Default::default() };
        let gone = gravify_state::Change::Save { uris: [Uri::track("1"), Uri::track("2")].into(), to: false };
        t.server.songs.lock().unwrap().remove(0);
        let failed = Err(crate::change::ChangeError::Api(ApiError::Unauthorized));
        crate::change::follow_up(&t.client, &gone, &failed, &Default::default(), &memory).await;
        let known = memory.liked.read(&t.client, "me", For::Artist).await.unwrap();
        assert_eq!(known.songs, [Uri::track("2"), Uri::track("3")]);
        // What describes the songs stays the same.
        assert_eq!(std::mem::take(&mut *t.server.asked.lock().unwrap()), (1, 0));
    }

    #[tokio::test(start_paused = true)]
    async fn an_older_list_stays_when_a_new_one_is_refused() {
        let t = Test::new(3);
        t.of("a").await.unwrap();
        *t.server.refuse_list.lock().unwrap() = true;
        later(31 * 60).await;
        assert_eq!(t.of("a").await.unwrap().0.len(), 3);
        assert_eq!(t.of("b").await.unwrap().0.len(), 1);
        assert_eq!(t.asked().0, 2);
    }

    #[tokio::test(start_paused = true)]
    async fn what_the_server_does_not_know_is_asked_for_once() {
        let t = Test::new(1);
        t.server.songs.lock().unwrap().push("spotify:track:unknown".into());
        t.of("a").await.unwrap();
        t.asked();
        assert_eq!(t.of("a").await.unwrap().0, ["1"]);
        assert_eq!(t.asked(), (0, 0));
    }

    #[tokio::test(start_paused = true)]
    async fn another_account_begins_with_nothing() {
        let t = Test::new(3);
        t.of("a").await.unwrap();
        t.liked.clear();
        *t.server.songs.lock().unwrap() = vec!["spotify:track:9".into()];
        assert_eq!(t.of("a").await.unwrap().0, ["9"]);
    }
}
