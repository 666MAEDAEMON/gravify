//! Podcasts and audiobooks: the episodes of a show under a filter, the transcript and chapters of an episode, and
//! where an audiobook goes on. The official client asks its own library for these.

use crate::change::resolve_username;
use gravify_api::spoken::TimedText;
use gravify_api::{ApiError, SpotifyClient};
use gravify_model::{Episode, Page, PageCursor, Uri};
use gravify_state::store::{BookDetails, EpisodeFilter, EpisodeSections, EpisodeView, Passage};
use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

/// Rows of a show or a book in one request.
const ROWS: u64 = 50;
/// A filter looks at this many of the newest episodes. More would be too many requests for one press.
const FILTERED: usize = 2000;
/// Chapters read to find out where a book goes on.
const CHAPTERS: usize = 500;
/// Another filter on the same show asks the server again only after this time.
const FRESH: Duration = Duration::from_secs(5 * 60);

struct Known {
    at: Instant,
    change: u64,
    show: Uri,
    episodes: Arc<[Episode]>,
}

/// The episodes of the show that was filtered last. Belongs to one account.
#[derive(Default)]
pub struct ShowCache {
    /// Held while the episodes are on their way, so that pages asked together share the requests.
    known: tokio::sync::Mutex<Option<Known>>,
    changes: AtomicU64,
}

/// Episodes marked as played by hand. The account keeps them in a set of its own, and the answers about episodes
/// do not know of them. Read once and then kept up to date.
#[derive(Default)]
pub struct Finished {
    /// With the number of sign-outs before it was read.
    known: tokio::sync::Mutex<Option<(u64, Arc<HashSet<Uri>>)>>,
    accounts: AtomicU64,
}

impl Finished {
    pub fn clear(&self) {
        self.accounts.fetch_add(1, Ordering::AcqRel);
    }

    pub async fn set(&self, episode: &Uri, to: bool) {
        if let Some((_, known)) = self.known.lock().await.as_mut() {
            if to {
                Arc::make_mut(known).insert(episode.clone());
            } else {
                Arc::make_mut(known).remove(episode);
            }
        }
    }
}

/// Whose episodes are looked at, and what was marked by hand.
#[derive(Clone, Copy)]
pub struct Reader<'a> {
    pub client: &'a SpotifyClient,
    pub account: &'a RwLock<Option<Arc<str>>>,
    pub finished: &'a Finished,
}

impl Reader<'_> {
    /// Without an answer nothing counts as marked, and the next look asks again.
    pub async fn marked(&self) -> Arc<HashSet<Uri>> {
        let mut known = self.finished.known.lock().await;
        let accounts = self.finished.accounts.load(Ordering::Acquire);
        if let Some((at, marked)) = known.as_ref() {
            if *at == accounts {
                return marked.clone();
            }
        }
        *known = None;
        let Ok(me) = resolve_username(self.client, self.account).await else { return Default::default() };
        let Ok(found) = self.client.finished(&me).await else { return Default::default() };
        let marked: Arc<HashSet<Uri>> = Arc::new(found.into_iter().collect());
        *known = Some((accounts, marked.clone()));
        marked
    }
}

pub fn mark<'a>(marked: &Arc<HashSet<Uri>>, episodes: impl IntoIterator<Item = &'a mut Episode>) {
    episodes.into_iter().filter(|e| marked.contains(&e.uri)).for_each(|e| e.finished = true);
}

impl ShowCache {
    /// An episode was marked as played, or the account signed out.
    pub fn outdate(&self) {
        self.changes.fetch_add(1, Ordering::AcqRel);
    }

    async fn all(&self, reader: Reader<'_>, show: &Uri) -> Result<Arc<[Episode]>, ApiError> {
        let mut known = self.known.lock().await;
        let change = self.changes.load(Ordering::Acquire);
        if let Some(k) = known.as_ref().filter(|k| k.show == *show && k.change == change && k.at.elapsed() < FRESH) {
            return Ok(k.episodes.clone());
        }
        let mut episodes = read_all(reader.client, show, false, FILTERED).await?;
        mark(&reader.marked().await, &mut episodes);
        let episodes: Arc<[Episode]> = episodes.into();
        *known = Some(Known { at: Instant::now(), change, show: show.clone(), episodes: episodes.clone() });
        Ok(episodes)
    }

    /// One page of the episodes of a show as they are filtered and sorted.
    pub async fn page(
        &self,
        reader: Reader<'_>,
        show: &Uri,
        view: &EpisodeView,
        offset: usize,
        limit: usize,
    ) -> Result<Page<Episode>, ApiError> {
        let text = view.text.trim().to_lowercase();
        if view.filter == EpisodeFilter::All && text.is_empty() {
            let mut page = if view.oldest {
                from_the_end(reader.client, show, offset as u64, limit as u64).await?
            } else {
                reader.client.show_episodes(show, false, PageCursor::new(offset as u64, limit as u64)).await?
            };
            mark(&reader.marked().await, &mut page.items);
            return Ok(page);
        }
        let all = self.all(reader, show).await?;
        let mut kept: Vec<&Episode> = all
            .iter()
            .filter(|e| match view.filter {
                EpisodeFilter::All => true,
                EpisodeFilter::Unplayed => !e.finished,
                EpisodeFilter::InProgress => !e.finished && e.played_ms > 0,
            })
            .filter(|e| {
                text.is_empty() || e.name.to_lowercase().contains(&text) || e.description.to_lowercase().contains(&text)
            })
            .collect();
        if view.oldest {
            kept.reverse();
        }
        let total = Some(kept.len() as u64);
        let items = kept.into_iter().skip(offset).take(limit).cloned().collect();
        Ok(Page { items, offset: offset as u64, limit: limit as u64, total, next: None })
    }
}

async fn read_all(client: &SpotifyClient, show: &Uri, book: bool, most: usize) -> Result<Vec<Episode>, ApiError> {
    let mut all: Vec<Episode> = Vec::new();
    let mut next = Some(PageCursor::first(ROWS));
    while let Some(cursor) = next.filter(|_| all.len() < most) {
        let page = client.show_episodes(show, book, cursor).await?;
        next = page.next.filter(|_| !page.items.is_empty());
        all.extend(page.items);
    }
    all.truncate(most);
    // Rows the account may not see arrive without an address.
    all.retain(|e| !e.uri.id().is_empty());
    Ok(all)
}

/// The server lists the newest first, so the oldest come from the end of the list.
async fn from_the_end(client: &SpotifyClient, show: &Uri, offset: u64, limit: u64) -> Result<Page<Episode>, ApiError> {
    let total = client.show_episodes(show, false, PageCursor::first(1)).await?.total;
    let total = total.ok_or_else(|| ApiError::Decode("the show does not say how many episodes it has".into()))?;
    let end = total.saturating_sub(offset);
    let start = end.saturating_sub(limit);
    let mut items = Vec::new();
    if start < end {
        items = client.show_episodes(show, false, PageCursor::new(start, end - start)).await?.items;
        items.reverse();
    }
    Ok(Page { items, offset, limit, total: Some(total), next: None })
}

fn passages(texts: Vec<TimedText>) -> Vec<Passage> {
    texts.into_iter().map(|t| Passage { start_ms: t.start_ms, text: t.text }).collect()
}

pub async fn sections(client: &SpotifyClient, uri: &Uri) -> Result<EpisodeSections, ApiError> {
    let transcript = async {
        let episode = client.episode(uri).await?;
        match episode.transcript_url.filter(|_| episode.playable) {
            Some(url) => client.transcript(uri, &url).await,
            None => Ok(Default::default()),
        }
    };
    let (transcript, chapters) = tokio::join!(transcript, client.episode_chapters(uri));
    // One of them is still worth showing without the other.
    if let (Err(_), Err(e)) = (&transcript, &chapters) {
        return Err(e.clone());
    }
    let transcript = transcript.unwrap_or_default();
    Ok(EpisodeSections {
        creator_provided: transcript.by_creator,
        transcript: passages(transcript.parts),
        chapters: passages(chapters.unwrap_or_default()),
    })
}

pub async fn book(reader: Reader<'_>, uri: &Uri) -> Result<BookDetails, ApiError> {
    let client = reader.client;
    let show_uri = Uri::show(uri.id());
    let (facts, about, chapters) = tokio::join!(
        client.book_facts(&show_uri),
        client.show(&show_uri, PageCursor::first(0)),
        read_all(client, &show_uri, true, CHAPTERS)
    );
    let (facts, about, mut chapters) = (facts?, about?, chapters?);
    let marked = reader.marked().await;
    mark(&marked, &mut chapters);
    let sample = about.trailer.map(|sample| *sample);
    let chapters: Vec<_> =
        chapters.iter().filter(|c| sample.as_ref().is_none_or(|sample| sample.uri != c.uri)).collect();
    let started = chapters.iter().rposition(|c| c.finished || c.played_ms > 0);
    let resume = started.and_then(|i| if chapters[i].finished { chapters.get(i + 1) } else { chapters.get(i) });
    let length = chapters.iter().map(|c| c.duration_ms).sum();
    Ok(BookDetails {
        author_uris: facts.authors.into_iter().map_while(|(_, uri)| uri).collect(),
        resume: resume.map(|c| c.uri.clone()),
        duration_ms: if facts.duration_ms > 0 { facts.duration_ms } else { length },
        position_ms: chapters.iter().map(|c| if c.finished { c.duration_ms } else { c.played_ms }).sum(),
        finished: (!chapters.is_empty() && chapters.iter().all(|c| c.finished))
            || marked.contains(uri)
            || marked.contains(&show_uri),
        release_date: facts.published,
        signifier: facts.signifier,
        capped: facts.capped,
        sample,
    })
}
