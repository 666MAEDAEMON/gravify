//! What's New, Recents, authors and "Your Updates": the answers of the server in the form the pages draw. The dates are
//! put into words here, because the pages take them as they are.

use gravify_api::notifications::{Notification, NotificationPage};
use gravify_api::recents::{RecentContent, RecentEntry, RecentReason};
use gravify_api::traits::{self, Identity};
use gravify_api::{ApiError, SpotifyClient};
use gravify_model::{EntityCard, Episode, ImageSet, NewsContent, NewsItem, NewsKind, Uri, UriKind};
use gravify_state::feeds::{Author, Book, Entry, Filter, History, Recent, Release, Update, Updates};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use time::{format_description::well_known::Rfc3339, OffsetDateTime};

const DAY: i64 = 24 * 60 * 60 * 1000;
/// The list that holds the saved episodes, the same address for everybody.
pub(crate) const YOUR_EPISODES: &str = "spotify:playlist:37i9dQZF1FgnTBfUlzkeKt";
/// The page has no way to ask for more of them.
const BOOKS: usize = 50;

pub(crate) fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

fn counted(n: i64, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

/// `with_weekday` as in "Mon, Dec 28".
fn day(at: OffsetDateTime, with_weekday: bool, with_year: bool) -> String {
    let (month, weekday) = (at.month().to_string(), at.weekday().to_string());
    let mut out = String::new();
    if with_weekday {
        out = format!("{}, ", &weekday[..3]);
    }
    out += &format!("{} {}", &month[..3], at.day());
    if with_year {
        out += &format!(", {}", at.year());
    }
    out
}

fn moment(ms: i64) -> Option<OffsetDateTime> {
    OffsetDateTime::from_unix_timestamp(ms.div_euclid(1000)).ok()
}

/// "2 days ago", and the date itself from a month on.
fn ago(then: i64, now: i64) -> String {
    let past = now - then;
    if past.abs() >= 30 * DAY {
        return moment(then).map_or(String::new(), |at| day(at, false, true));
    }
    let rounded = |unit: i64| (past.abs() + unit / 2) / unit;
    let (seconds, minutes, hours) = (rounded(1000), rounded(60_000), rounded(3_600_000));
    let (days, weeks) = (rounded(DAY), rounded(7 * DAY));
    let words = if days >= 7 {
        counted(weeks, "week")
    } else if hours >= 24 {
        counted(days, "day")
    } else if minutes >= 60 {
        counted(hours, "hour")
    } else if seconds >= 60 {
        counted(minutes, "minute")
    } else {
        counted(seconds, "second")
    };
    if past < 0 {
        format!("in {words}")
    } else {
        format!("{words} ago")
    }
}

/// The short form next to an update.
fn age(then: i64, now: i64) -> String {
    let past = (now - then).max(0);
    let rounded = |unit: i64| (past + unit / 2) / unit;
    let (minutes, hours, days) = (rounded(60_000), rounded(3_600_000), rounded(DAY));
    match () {
        _ if days >= 7 => format!("{} w", rounded(7 * DAY)),
        _ if hours >= 24 => format!("{days} d"),
        _ if minutes >= 60 => format!("{hours} hr"),
        _ if minutes > 0 => format!("{minutes} min"),
        _ => "now".into(),
    }
}

/// The heading of a day. Days are the ones of UTC, as in the official client.
fn heading(ms: i64, now: i64) -> String {
    match now.div_euclid(DAY) - ms.div_euclid(DAY) {
        0 => "Today".into(),
        1 => "Yesterday".into(),
        _ => match (moment(ms), moment(now)) {
            (Some(at), Some(now)) => day(at, true, at.year() != now.year()),
            _ => String::new(),
        },
    }
}

/// Seconds only show below an hour.
fn length(ms: u64) -> String {
    let s = ms / 1000;
    let parts = [(s / 3600, "hr"), (s / 60 % 60, "min"), (if s < 3600 { s % 60 } else { 0 }, "sec")];
    let parts: Vec<_> = parts.iter().filter(|(n, _)| *n > 0).map(|(n, unit)| format!("{n} {unit}")).collect();
    parts.join(" ")
}

fn date_ms(text: &str) -> Option<i64> {
    if let Ok(at) = OffsetDateTime::parse(text, &Rfc3339) {
        return Some(at.unix_timestamp() * 1000);
    }
    let at = OffsetDateTime::parse(&format!("{}T00:00:00Z", text.get(..10)?), &Rfc3339).ok()?;
    Some(at.unix_timestamp() * 1000)
}

fn parts(parts: impl IntoIterator<Item = String>) -> Vec<Arc<str>> {
    parts.into_iter().filter(|p| !p.is_empty()).map(Into::into).collect()
}

fn progress(e: &Episode) -> String {
    match e.duration_ms {
        0 => String::new(),
        _ if e.finished => "Finished".into(),
        all if e.played_ms > 0 => format!("{} left", length(all.saturating_sub(e.played_ms))),
        all => length(all),
    }
}

fn release(item: NewsItem, now: i64) -> Release {
    let when = |date: Option<&str>| date.and_then(date_ms).map_or(String::new(), |then| ago(then, now));
    let mut out = match item.content {
        NewsContent::Release(album) => Release {
            details: parts([album.release_kind.label().into(), when(album.release_date.iso.as_deref())]),
            creators: album.artists.iter().map(|a| (a.name.clone(), Some(a.uri.clone()))).collect(),
            card: EntityCard {
                subtitle: album.artists.iter().map(|a| &*a.name).collect::<Vec<_>>().join(", ").into(),
                kind: UriKind::Album,
                title: album.name,
                images: album.images,
                color: album.color,
                uri: album.uri,
                ..EntityCard::default()
            },
            playable: true,
            ..Release::default()
        },
        NewsContent::Episode(e) => Release {
            details: parts(["Episode".into(), when(e.release_date.as_deref()), progress(&e)]),
            creators: vec![(e.show_name.clone(), e.show_uri.clone())],
            description: e.description.clone(),
            playable: e.playable,
            shades: e.shades.map(|s| (s.top, s.bottom)),
            wide: e.is_video && !e.wide_images.is_empty(),
            card: EntityCard {
                uri: e.uri.clone(),
                kind: UriKind::Episode,
                title: e.name.clone(),
                subtitle: e.show_name.clone(),
                images: if e.is_video && !e.wide_images.is_empty() { &e.wide_images } else { &e.images }.clone(),
                color: e.color,
                explicit: e.explicit,
                duration_ms: Some(e.duration_ms),
                episode: Some(e),
                ..EntityCard::default()
            },
            ..Release::default()
        },
    };
    out.unread_id = item.unseen.then_some(item.id);
    out.seen_seconds = item.seen_at_ms.map(|at| (now as u64).saturating_sub(at) / 1000);
    out
}

pub(crate) async fn releases(client: &SpotifyClient, filter: Filter) -> Result<Vec<Release>, ApiError> {
    let kind = match filter {
        Filter::All => NewsKind::All,
        Filter::Music => NewsKind::Music,
        Filter::Podcasts => NewsKind::Episodes,
    };
    let now = now_ms();
    Ok(client.whats_new(kind).await?.into_iter().map(|item| release(item, now)).collect())
}

fn is_your_episodes(uri: &str) -> bool {
    uri == YOUR_EPISODES || uri.ends_with(":your-episodes")
}

/// "3 songs played". Nothing when the server does not say how many or of what.
fn amount(e: &RecentEntry) -> String {
    if e.count == 0 {
        return String::new();
    }
    let n = e.count as i64;
    let how = match e.reason {
        Some(RecentReason::Shared) => return counted(n, "share"),
        Some(RecentReason::Saved) => "added",
        _ => "played",
    };
    let kinds = [RecentContent::Music, RecentContent::Podcasts, RecentContent::Audiobooks];
    let episodes = is_your_episodes(&e.uri);
    let holds = |k: &RecentContent| if episodes { *k == RecentContent::Podcasts } else { e.content.contains(k) };
    let mut kinds = kinds.into_iter().filter(holds);
    let what = match (kinds.next(), kinds.next()) {
        (None, _) => return String::new(),
        (Some(_), Some(_)) => "item",
        (Some(RecentContent::Music), None) => "song",
        (Some(RecentContent::Podcasts), None) => "episode",
        (Some(RecentContent::Audiobooks), None) => "audiobook",
    };
    format!("{} {how}", counted(n, what))
}

type Line = Vec<(Arc<str>, Option<Uri>)>;

/// The line under the title, which depends on what it is and on whether it was played or saved. People are links.
fn about(e: &RecentEntry, uri: &Uri, who: &Identity) -> Line {
    let played = e.reason == Some(RecentReason::Played);
    let kind = who.kind.unwrap_or(uri.kind());
    let word = |text: &str| (Arc::from(text), None);
    let songs = if e.count > 0 { format!("{} played", counted(e.count as i64, "song")) } else { String::new() };
    let people = || who.people.iter().cloned();
    let with_people = |text: &str| std::iter::once(word(text)).chain(people()).collect();
    let mut line: Line = match kind {
        UriKind::Album if played => std::iter::once(word("Album")).chain(people()).chain([word(&songs)]).collect(),
        UriKind::Album => vec![word("Album added")],
        UriKind::Artist => vec![word("Artist"), word(&songs)],
        UriKind::Audiobook if played => with_people("Audiobook"),
        UriKind::Audiobook => vec![word("Audiobook added")],
        UriKind::Episode => who.parent.iter().cloned().chain([word("Episode")]).collect(),
        UriKind::Playlist | UriKind::Collection if played => match () {
            _ if is_your_episodes(uri.as_str()) => vec![word(&amount(e))],
            _ if uri.is_liked_songs() => vec![word(&amount(e)), word("Playlist")],
            _ => [word(&amount(e)), word("Playlist")].into_iter().chain(people()).collect(),
        },
        UriKind::Playlist | UriKind::Collection => match amount(e) {
            none if none.is_empty() => vec![word("Playlist added")],
            some => vec![word(&some)],
        },
        UriKind::Show => with_people("Podcast"),
        UriKind::Author => with_people("Author"),
        UriKind::User => with_people("Profile"),
        _ => people().collect(),
    };
    line.retain(|(text, _)| !text.is_empty());
    line
}

/// One line of the page: an entry, and the thing whose picture stands for it.
struct Row<'a> {
    entry: &'a RecentEntry,
    uri: Uri,
    /// The entry is a group without a name of its own.
    nameless: bool,
    /// What was played of the group on that day.
    inside: Vec<(&'a RecentEntry, Uri)>,
}

/// The lines outside of groups. A group closes over its songs, as it does when the official page opens.
fn rows(entries: &[RecentEntry], filter: Filter) -> Vec<Row<'_>> {
    let wanted = |e: &&RecentEntry| match filter {
        Filter::All => true,
        Filter::Music => e.content.contains(&RecentContent::Music),
        Filter::Podcasts => e.content.contains(&RecentContent::Podcasts),
    };
    let shown: Vec<&RecentEntry> = entries.iter().filter(wanted).collect();
    let mut groups: HashSet<(&str, i64)> = HashSet::new();
    let mut inside: HashMap<(&str, i64), Vec<(&RecentEntry, Uri)>> = HashMap::new();
    for e in &shown {
        if let (Some(group), Some(uri)) = (&e.inside, e.thing()) {
            inside.entry((group, e.at_ms as i64 / DAY)).or_default().push((e, uri));
        }
        if let Some(group) = &e.opens {
            groups.insert((group, e.at_ms as i64 / DAY));
        }
    }
    let day = |e: &RecentEntry| e.at_ms as i64 / DAY;
    let mut out = Vec::new();
    for entry in shown {
        if entry.inside.as_ref().is_some_and(|g| groups.contains(&(&**g, day(entry)))) {
            continue;
        }
        let inside = entry.opens.as_deref().and_then(|g| inside.get(&(g, day(entry)))).cloned().unwrap_or_default();
        let own = entry.thing();
        let nameless = own.is_none();
        if let Some(uri) = own.or_else(|| Some(inside.first()?.1.clone())) {
            out.push(Row { entry, uri, nameless, inside });
        }
    }
    out
}

fn line(entry: &RecentEntry, uri: &Uri, who: &Identity) -> Entry {
    let kind = who.kind.unwrap_or(uri.kind());
    Entry {
        line: about(entry, uri, who),
        saved: entry.reason == Some(RecentReason::Saved),
        stacked: entry.reason != Some(RecentReason::Played),
        item: EntityCard {
            uri: uri.clone(),
            kind,
            title: who.name.clone(),
            images: who.images.clone(),
            color: who.color,
            round: matches!(kind, UriKind::Artist | UriKind::User),
            ..EntityCard::default()
        },
        ..Entry::default()
    }
}

fn history(rows: &[Row<'_>], known: &HashMap<Uri, Identity>, now: i64) -> History {
    // The list is nearly in order, but not quite. Inside a day it stays as it is.
    let mut order: Vec<&Row> = rows.iter().collect();
    order.sort_by_key(|r| std::cmp::Reverse(r.entry.at_ms as i64 / DAY));
    let (mut out, mut today) = (Vec::new(), None);
    for row in order {
        // Without a name it is gone.
        let Some(who) = known.get(&row.uri) else { continue };
        let at = row.entry.at_ms as i64;
        if today.replace(at / DAY) != Some(at / DAY) {
            out.push(Recent::Date(heading(at, now).into()));
        }
        let mut shown = line(row.entry, &row.uri, who);
        if row.nameless {
            shown.item.title = amount(row.entry).into();
            shown.line.clear();
            shown.unnamed = true;
        }
        let inside = row.inside.iter().filter_map(|(entry, uri)| Some(line(entry, uri, known.get(uri)?)));
        shown.children = inside.collect();
        out.push(Recent::Item(Arc::new(shown)));
    }
    History::new(out)
}

pub(crate) async fn recents(client: &SpotifyClient, filter: Filter) -> Result<History, ApiError> {
    let entries = client.recents().await?;
    let rows = rows(&entries, filter);
    let inside = rows.iter().flat_map(|r| r.inside.iter().map(|(_, uri)| uri));
    let things: Vec<Uri> = rows.iter().map(|r| &r.uri).chain(inside).cloned().collect();
    let (here, things): (Vec<Uri>, Vec<Uri>) = things.into_iter().partition(|uri| uri.kind() == UriKind::Local);
    let mut known = client.identities(&things).await?;
    known.extend(here.into_iter().map(from_address));
    Ok(history(&rows, &known, now_ms()))
}

/// The service knows nothing about a song that lies on somebody's PC. Its address does.
fn from_address(uri: Uri) -> (Uri, Identity) {
    let song = gravify_model::local::described(uri.clone(), "");
    let people = song.artists.iter().map(|a| (a.name.clone(), None)).collect();
    let parent = song.album.map(|a| (a.name, None));
    (uri, Identity { name: song.name, kind: Some(UriKind::Local), parent, people, ..Identity::default() })
}

fn book(b: traits::Book) -> Book {
    Book {
        uri: b.uri,
        title: b.identity.name,
        images: b.identity.images,
        authors: b.identity.people,
        description: b.description,
        duration_ms: b.duration_ms,
        locked: !b.playable,
        explicit: b.explicit,
        rating: b.rating,
        topic: b.topic,
        release_date: b.published,
    }
}

/// Whether the account follows the author is asked for separately, together with the other hearts on the page.
pub(crate) async fn author(client: &SpotifyClient, uri: &Uri) -> Result<Author, ApiError> {
    let page = client.author(uri, BOOKS).await?;
    Ok(Author {
        person: EntityCard {
            uri: uri.clone(),
            kind: UriKind::Author,
            title: page.identity.name,
            images: page.identity.images,
            color: page.identity.color,
            round: true,
            ..EntityCard::default()
        },
        books: page.books.into_iter().map(book).collect(),
        about: page.identity.description,
        following: false,
    })
}

fn update(n: Notification, now: i64) -> Update {
    let image = |url: &Arc<str>| ImageSet::named(url, None);
    let mut avatars: Vec<ImageSet> = n.people.iter().map(image).collect();
    let (kind, images) = match &n.cover {
        Some(cover) => (UriKind::Playlist, image(cover)),
        // One person alone is the picture, not a small one in its corner.
        None if avatars.len() == 1 => (UriKind::User, avatars.remove(0)),
        None => (UriKind::User, ImageSet::default()),
    };
    Update {
        item: EntityCard {
            uri: n.target.as_deref().and_then(|t| Uri::parse(t).ok()).unwrap_or_default(),
            kind,
            title: n.title,
            images,
            round: kind == UriKind::User,
            ..EntityCard::default()
        },
        age: n.created_ms.map_or("".into(), |then| age(then as i64, now).into()),
        unread: n.unread,
        avatars,
    }
}

pub(crate) fn updates(cursor: Option<Arc<str>>, page: NotificationPage) -> Updates {
    let now = now_ms();
    Updates {
        cursor,
        next: page.next,
        latest: page.latest,
        items: page.items.into_iter().map(|n| update(n, now)).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-03-10 12:00 UTC, a Tuesday.
    const NOW: i64 = 1_773_144_000_000;
    const HOUR: i64 = 3_600_000;

    #[test]
    fn the_past_is_put_into_words() {
        let words = [20_000, 90_000, 5 * HOUR, 24 * HOUR, 6 * DAY, 8 * DAY, 29 * DAY, 30 * DAY, 400 * DAY];
        assert_eq!(
            words.map(|past| ago(NOW - past, NOW)),
            [
                "20 seconds ago",
                "2 minutes ago",
                "5 hours ago",
                "1 day ago",
                "6 days ago",
                "1 week ago",
                "4 weeks ago",
                "Feb 8, 2026",
                "Feb 3, 2025"
            ]
        );
        assert_eq!(ago(NOW + 2 * DAY, NOW), "in 2 days");
        let short = [10_000, 5 * 60_000, 3 * HOUR, 2 * DAY, 15 * DAY].map(|past| age(NOW - past, NOW));
        assert_eq!(short, ["now", "5 min", "3 hr", "2 d", "2 w"]);
    }

    #[test]
    fn days_begin_at_midnight_in_greenwich() {
        let days = [11 * HOUR, 13 * HOUR, 37 * HOUR, 100 * DAY].map(|past| heading(NOW - past, NOW));
        assert_eq!(days, ["Today", "Yesterday", "Sun, Mar 8", "Sun, Nov 30, 2025"]);
    }

    #[test]
    fn lengths_leave_out_what_is_nothing() {
        assert_eq!(
            [0, 59_000, 600_000, 754_000, 3_600_000, 26_190_000].map(length),
            ["", "59 sec", "10 min", "12 min 34 sec", "1 hr", "7 hr 16 min"]
        );
        let e = Episode { duration_ms: 600_000, played_ms: 120_000, ..Episode::default() };
        assert_eq!(progress(&e), "8 min left");
        assert_eq!(progress(&Episode { finished: true, ..e }), "Finished");
    }

    #[test]
    fn dates_come_with_and_without_a_time() {
        assert_eq!(date_ms("2026-03-10T12:00:00Z"), Some(NOW));
        assert_eq!(date_ms("2026-03-10"), Some(NOW - 12 * HOUR));
        assert_eq!((date_ms("2026"), date_ms("no date at all")), (None, None));
    }

    fn entry(uri: &str, at: i64) -> RecentEntry {
        RecentEntry {
            uri: uri.into(),
            at_ms: at as u64,
            content: vec![RecentContent::Music],
            reason: Some(RecentReason::Played),
            ..RecentEntry::default()
        }
    }

    fn words(line: &Line) -> String {
        line.iter().map(|(text, _)| &**text).collect::<Vec<_>>().join(" • ")
    }

    #[test]
    fn a_song_on_this_pc_has_its_names_from_its_address() {
        let list = [entry("spotify:local:Fern+%26+Elm:Moss:Green+Year:61", NOW)];
        let rows = rows(&list, Filter::All);
        let known = rows.iter().map(|r| from_address(r.uri.clone())).collect();
        let page = history(&rows, &known, NOW);
        let Some(Recent::Item(shown)) = page.entries.last() else { panic!("the song is missing") };
        assert_eq!((&*shown.item.title, &*words(&shown.line)), ("Green Year", "Fern & Elm"));
    }

    #[test]
    fn groups_are_closed_and_days_are_in_order() {
        let list = [
            RecentEntry { opens: Some("7".into()), count: 2, ..entry("spotify:album:a", NOW) },
            RecentEntry { inside: Some("7".into()), ..entry("spotify:track:x", NOW) },
            RecentEntry { inside: Some("7".into()), ..entry("spotify:track:y", NOW) },
            entry("spotify:track:old", NOW - 3 * DAY),
            // A line that arrives out of order.
            RecentEntry { opens: Some("8".into()), count: 1, ..entry("", NOW - DAY) },
            RecentEntry { inside: Some("8".into()), ..entry("spotify:track:z", NOW - DAY) },
            // Its group is somewhere else, so it stands alone.
            RecentEntry { inside: Some("9".into()), ..entry("spotify:track:w", NOW - DAY) },
            RecentEntry { content: vec![RecentContent::Podcasts], ..entry("spotify:episode:e", NOW) },
            entry("spotify:playlist:gone", NOW),
        ];
        let known = ["album:a", "track:x", "track:y", "track:old", "track:z", "track:w", "episode:e"].map(|id| {
            let uri = Uri::parse(&format!("spotify:{id}")).unwrap();
            let people = vec![("Somebody".into(), None)];
            (uri.clone(), Identity { name: id.into(), kind: Some(uri.kind()), people, ..Identity::default() })
        });
        let known = HashMap::from(known);
        let lines = |filter| -> Vec<String> {
            let page = history(&rows(&list, filter), &known, NOW);
            page.entries
                .iter()
                .map(|e| match e {
                    Recent::Date(d) => format!("# {d}"),
                    Recent::Item(i) => format!("{} | {} | {}", i.item.title, words(&i.line), i.item.uri.as_str()),
                })
                .collect()
        };
        assert_eq!(
            lines(Filter::All),
            [
                "# Today",
                "album:a | Album • Somebody • 2 songs played | spotify:album:a",
                "episode:e | Episode | spotify:episode:e",
                "# Yesterday",
                "1 song played |  | spotify:track:z",
                "track:w | Somebody | spotify:track:w",
                "# Sat, Mar 7",
                "track:old | Somebody | spotify:track:old",
            ]
        );
        assert_eq!(lines(Filter::Podcasts), ["# Today", "episode:e | Episode | spotify:episode:e"]);
        // The groups keep their songs of that day, the one without a name is known as such.
        let page = history(&rows(&list, Filter::All), &known, NOW);
        let groups: Vec<_> = page
            .entries
            .iter()
            .filter_map(|e| match e {
                Recent::Item(e) if !e.children.is_empty() => {
                    Some((e.unnamed, e.children.iter().map(|c| c.item.uri.as_str()).collect::<Vec<_>>()))
                }
                _ => None,
            })
            .collect();
        assert_eq!(groups, [(false, vec!["spotify:track:x", "spotify:track:y"]), (true, vec!["spotify:track:z"])]);
    }

    #[test]
    fn a_list_says_how_much_was_played_or_added() {
        let who = Identity { name: "List".into(), people: vec![("Owner".into(), None)], ..Identity::default() };
        let of = |uri: &str, count, reason, content: &[RecentContent]| {
            let e = RecentEntry { count, reason, content: content.into(), ..entry(uri, NOW) };
            words(&about(&e, &Uri::parse(uri).unwrap(), &who))
        };
        use RecentContent::{Music, Podcasts};
        let (played, saved) = (Some(RecentReason::Played), Some(RecentReason::Saved));
        assert_eq!(of("spotify:playlist:p", 3, played, &[Music]), "3 songs played • Playlist • Owner");
        assert_eq!(of("spotify:playlist:p", 3, played, &[Music, Podcasts]), "3 items played • Playlist • Owner");
        assert_eq!(of("spotify:playlist:p", 1, saved, &[Podcasts]), "1 episode added");
        assert_eq!(of("spotify:playlist:p", 0, saved, &[Music]), "Playlist added");
        assert_eq!(of("spotify:album:a", 0, saved, &[Music]), "Album added");
        assert_eq!(of("spotify:artist:a", 12, played, &[Music]), "Artist • 12 songs played");
        assert_eq!(of("spotify:collection:tracks", 4, saved, &[Music]), "4 songs added");
        assert_eq!(of("spotify:collection:tracks", 4, played, &[Music]), "4 songs played • Playlist");
        assert_eq!(of(YOUR_EPISODES, 2, played, &[Music]), "2 episodes played");
    }

    #[test]
    fn an_update_shows_one_person_large_and_two_small() {
        let n = |cover: Option<&str>, people: &[&str]| {
            let n = Notification {
                title: "News".into(),
                target: Some("spotify:user:somebody".into()),
                created_ms: Some((NOW - HOUR) as u64),
                unread: true,
                cover: cover.map(Into::into),
                people: people.iter().map(|&p| p.into()).collect(),
            };
            let u = update(n, NOW);
            (u.item.kind, u.item.images.sources.len(), u.avatars.len(), u.age.to_string(), u.unread)
        };
        let hour = || "1 hr".to_string();
        assert_eq!(n(None, &["https://i/1"]), (UriKind::User, 1, 0, hour(), true));
        assert_eq!(n(None, &["https://i/1", "https://i/2"]), (UriKind::User, 0, 2, hour(), true));
        assert_eq!(n(Some("https://i/c"), &["https://i/1"]), (UriKind::Playlist, 1, 1, hour(), true));
        assert_eq!(n(None, &[""]), (UriKind::User, 0, 0, hour(), true));
    }
}
