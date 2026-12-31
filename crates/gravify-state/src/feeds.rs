//! The release feed, listening history and author pages. Dates and relative times
//! arrive localized. Grouping happens once per response, outside the drawing path.
use gravify_model::{EntityCard, ImageSet, RgbColor, Uri};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Filter {
    #[default]
    All,
    Music,
    Podcasts,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Collection {
    Episodes,
    Local,
}

#[derive(Clone, Debug, Default)]
pub struct Release {
    pub card: EntityCard,
    /// Artists, or the podcast, with their pages.
    pub creators: Vec<(Arc<str>, Option<Uri>)>,
    /// Kind, date and, for an episode, its length.
    pub details: Vec<Arc<str>>,
    pub description: Arc<str>,
    /// Colors beside a square cover, from the top to the bottom.
    pub shades: Option<(RgbColor, RgbColor)>,
    /// The picture is 16:9 and fills the box.
    pub wide: bool,
    pub playable: bool,
    pub unread_id: Option<Arc<str>>,
    /// Time since the item was seen, if a timestamp was present.
    pub seen_seconds: Option<u64>,
}
impl Release {
    pub fn recent(&self) -> bool {
        self.seen_seconds.map_or(self.unread_id.is_some(), |age| age <= 3600)
    }
}

/// A book in the list on the page of its author.
#[derive(Clone, Debug, Default)]
pub struct Book {
    pub uri: Uri,
    pub title: Arc<str>,
    pub images: ImageSet,
    /// Name and page of everyone who wrote it. The page is not always known.
    pub authors: Vec<(Arc<str>, Option<Uri>)>,
    pub description: Arc<str>,
    pub rating: Option<f64>,
    pub topic: Option<(Arc<str>, Option<Uri>)>,
    pub release_date: Option<Arc<str>>,
    pub duration_ms: u64,
    pub explicit: bool,
    /// It has to be bought first, or the hours of the subscription are used up.
    pub locked: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Author {
    pub person: EntityCard,
    pub books: Vec<Book>,
    pub about: Arc<str>,
    pub following: bool,
}

/// Something that was played or saved, with everything of it that was played below it.
#[derive(Clone, Debug, Default)]
pub struct Entry {
    pub item: EntityCard,
    /// Parts of the second line. A part with an address leads to its page.
    pub line: Vec<(Arc<str>, Option<Uri>)>,
    /// It was added to the library, not played.
    pub saved: bool,
    /// It was saved or shared, not played: the covers of what is below it stand behind its own.
    pub stacked: bool,
    /// Its only title is the number of songs, so there is no page to open.
    pub unnamed: bool,
    pub children: Vec<Entry>,
}

impl From<EntityCard> for Entry {
    fn from(item: EntityCard) -> Self {
        Self { line: vec![(item.subtitle.clone(), None)], item, ..Self::default() }
    }
}

#[derive(Clone, Debug)]
pub enum Recent {
    Date(Arc<str>),
    Item(Arc<Entry>),
}
#[derive(Clone, Debug, Default)]
pub struct History {
    pub entries: Vec<Recent>,
    dates: Vec<usize>,
}
impl History {
    pub fn new(entries: Vec<Recent>) -> Self {
        let dates = entries.iter().enumerate().filter_map(|(i, e)| matches!(e, Recent::Date(_)).then_some(i)).collect();
        Self { entries, dates }
    }
    /// Where entry `i` begins. `open` has the extra height of the entries that show what is below them.
    pub fn top(&self, i: usize, open: &[(usize, f32)]) -> f32 {
        let headings = self.dates.partition_point(|d| *d < i);
        // Every day but the first keeps a distance from the one before.
        let days = self.dates.partition_point(|d| *d <= i).saturating_sub(1);
        let extra: f32 = open.iter().filter(|(at, _)| *at < i).map(|(_, height)| height).sum();
        headings as f32 * 45. + (i - headings) as f32 * 72. + days as f32 * 24. + extra
    }
    pub fn first(&self, offset: f32, open: &[(usize, f32)]) -> usize {
        let mut lo = 0;
        let mut hi = self.entries.len();
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if self.top(mid + 1, open) <= offset {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo
    }
}

#[derive(Clone, Debug, Default)]
pub struct Update {
    pub item: EntityCard,
    pub age: Arc<str>,
    pub unread: bool,
    pub avatars: Vec<gravify_model::ImageSet>,
}

#[derive(Clone, Debug, Default)]
pub struct Updates {
    pub cursor: Option<Arc<str>>,
    pub next: Option<Arc<str>>,
    pub latest: Option<Arc<str>>,
    pub items: Vec<Update>,
}

#[derive(Default)]
pub struct Inbox {
    pub items: Vec<Update>,
    pub unread: bool,
    pub open: bool,
    pub enabled: bool,
    pub loading: bool,
    next: Option<Arc<str>>,
    latest: Option<Arc<str>>,
    expires: f64,
}

impl Inbox {
    pub(crate) fn arrived(&mut self, page: Updates, now: f64) {
        if page.cursor.is_some() && page.cursor != self.next {
            return;
        }
        self.enabled = true;
        self.loading = false;
        if page.cursor.is_none() {
            self.items.clear();
            self.latest = page.latest;
            self.unread = false;
            self.expires = now + 600.;
        }
        self.unread |= page.items.iter().any(|item| item.unread);
        self.items.extend(page.items);
        self.next = page.next.filter(|cursor| Some(cursor) != page.cursor.as_ref());
    }
    pub(crate) fn failed(&mut self) {
        // The last visible row asks for more on every draw. Retry only on the next open.
        self.loading = false;
        self.next = None;
        self.expires = 0.;
    }
    /// The server says whether there is anything unread.
    pub(crate) fn told(&mut self, unread: bool) {
        self.enabled = true;
        self.unread |= unread;
        if unread {
            self.expires = 0.;
        }
    }
    pub(crate) fn open(&mut self, open: bool, now: f64, out: &mut Vec<crate::Effect>) {
        self.open = open;
        if open {
            if self.enabled && !self.loading && now >= self.expires {
                self.loading = true;
                out.push(crate::Effect::FetchUpdates(None));
            }
        } else if let Some(cursor) = self.latest.take() {
            self.unread = false;
            self.expires = 0.;
            out.push(crate::Effect::ResetUpdates(cursor));
        }
    }
    pub(crate) fn more(&mut self, out: &mut Vec<crate::Effect>) {
        if self.open && !self.loading && self.next.is_some() {
            self.loading = true;
            out.push(crate::Effect::FetchUpdates(self.next.clone()));
        }
    }
    pub fn has_more(&self) -> bool {
        self.next.is_some() && !self.loading
    }
    pub(crate) fn read(&mut self, index: usize) -> Option<Uri> {
        let update = self.items.get_mut(index)?;
        update.unread = false;
        Uri::parse(&update.item.uri.as_str().replace(":internal:podcast:", ":")).ok()
    }
}
