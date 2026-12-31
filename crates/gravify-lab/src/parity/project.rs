//! Models of a page from what the recorded window shows, completed with the private facts. Text that the capture shows
//! but does not carry gets a filler of the same height, and its box is excluded on both sides.
use super::{
    compare::Layout,
    facts,
    fixture::{Fixture, Item},
};
use gravify_model::*;
use gravify_state::{
    feeds::{Author, Book, Entry, History, Recent, Release},
    music::Tag,
    store::{BookDetails, EpisodeSections, Passage},
    Answer,
};
use serde_json::Value;
use std::sync::Arc;

pub fn text<'a>(e: &'a Value, key: &str) -> &'a str {
    e[key].as_str().unwrap_or_default()
}

fn at(e: &Value) -> [f64; 2] {
    [e["x"].as_f64().unwrap_or_default(), e["y"].as_f64().unwrap_or_default()]
}

/// `4 min 23 sec`, `5 hr 35 min`, `2 hr 19 min 4 sec` in milliseconds.
pub fn length(s: &str) -> Option<u64> {
    let mut total = 0;
    let mut words = s.split_whitespace();
    while let Some(n) = words.next() {
        let n: u64 = n.replace(',', "").parse().ok()?;
        total += n * match words.next()?.trim_end_matches(|c: char| !c.is_alphabetic()) {
            "hr" => 3600,
            "min" => 60,
            "sec" => 1,
            _ => return None,
        };
    }
    (total > 0).then_some(total * 1000)
}

fn near(y: f64, top: f64) -> bool {
    (top..top + 56.).contains(&y)
}

fn leading(s: &str) -> Option<u64> {
    s.split_whitespace().next()?.replace(',', "").parse().ok()
}

/// The recorded cell of the Date added column as a point in time. Relative values count back from `now`.
pub fn added(cell: &str, now: time::OffsetDateTime) -> Option<String> {
    let words: Vec<_> = cell.split_whitespace().collect();
    let day = |d: time::Date| format!("{d}T12:00:00Z");
    if let [n, unit, "ago"] = words[..] {
        let n: i64 = n.parse().ok()?;
        let hours = match unit.trim_end_matches('s') {
            "minute" => return Some(stamp(now - time::Duration::minutes(n))),
            "hour" => n,
            "day" => n * 24,
            "week" => n * 24 * 7,
            _ => return None,
        };
        return Some(stamp(now - time::Duration::hours(hours) - time::Duration::minutes(10)));
    }
    if let [month, number, year] = words[..] {
        const NAMES: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
        let month = NAMES.iter().position(|m| month.starts_with(m))? as u8 + 1;
        let date = time::Date::from_calendar_date(
            year.parse().ok()?,
            month.try_into().ok()?,
            number.trim_end_matches(',').parse().ok()?,
        );
        return date.ok().map(day);
    }
    None
}

/// `Dec 22` or `Mar 2025` below a card.
fn month(label: &str, now: time::OffsetDateTime) -> Option<String> {
    let (month, number) = label.split_once(' ')?;
    if number.len() == 4 {
        return added(&format!("{month} 1, {number}"), now);
    }
    added(&format!("{label}, {}", now.year()), now)
}

/// `Monday` or `Dec 22` beside an episode.
fn released(label: &str, now: time::OffsetDateTime) -> Option<String> {
    let back = (1..7).map(|d| now - time::Duration::days(d)).find(|t| t.weekday().to_string() == label);
    back.map(stamp).or_else(|| added(&format!("{label}, {}", now.year()), now)).or_else(|| added(label, now))
}

fn stamp(t: time::OffsetDateTime) -> String {
    format!("{}T{:02}:{:02}:{:02}Z", t.date(), t.hour(), t.minute(), t.second())
}

/// Four lines and a rest, so the page offers to expand it.
fn filler() -> Arc<str> {
    "Recorded description. ".repeat(60).into()
}

impl Fixture {
    fn main_label(&self, key: &str) -> &str {
        self.main_content().into_iter().find(|e| e["name"] == key).map_or("", |e| text(e, "text"))
    }

    fn main_text(&self, test: impl Fn(&str) -> bool) -> Option<&str> {
        self.main_content().into_iter().map(|e| text(e, "text")).find(|s| test(s))
    }

    pub fn now(&self) -> time::OffsetDateTime {
        let taken = time::OffsetDateTime::parse(&self.taken, &time::format_description::well_known::Rfc3339);
        taken.unwrap_or(time::OffsetDateTime::UNIX_EPOCH)
    }

    /// Links of the recorded rows by height, so a cell finds its album.
    fn link_near(&self, y: f64, kind: &str) -> Option<Uri> {
        let prefix = format!("spotify:{kind}:");
        let test = |e: &&Value| near(at(e)[1], y) && text(e, "link").starts_with(&prefix);
        self.main_content().into_iter().find(test).and_then(|e| Uri::from_api(text(e, "link")))
    }

    pub fn track(&self, item: &Item, i: usize) -> Track {
        let PlaylistItemContent::Track(mut t) = item.content(&self.facts, i) else { unreachable!() };
        if let Some(cell) = item.cells.len().checked_sub(2).and_then(|n| item.cells.get(n)) {
            t.added_at = added(cell, self.now()).map(Into::into);
        }
        // The badge is a letter on a line of its own.
        t.explicit |= item.cells.get(1).is_some_and(|title| title.lines().any(|l| l == "E"));
        *t
    }

    /// Height of the row with this number.
    fn line(&self, index: &str) -> Option<f64> {
        let main = self.main_content();
        let row = |e: &&&Value| {
            let [x, y] = at(e);
            text(e, "text") == index
                && main.iter().any(|r| r["name"] == "row" && at(r)[0] + 60. > x && near(y, at(r)[1]))
        };
        main.iter().find(row).map(|e| at(e)[1])
    }

    /// Rows of the list itself. Recommended songs below it are rows of the same kind and start again at one.
    fn rows(&self, total: u64) -> Vec<Track> {
        let tracks: Vec<Item> = serde_json::from_value(self.page["tracks"].clone()).unwrap_or_default();
        let known = self.playlist.as_ref().map(|p| p.tracks.as_slice()).unwrap_or_default();
        let source = if tracks.is_empty() { known } else { &tracks };
        source
            .iter()
            .take(total as usize)
            .enumerate()
            .map(|(i, item)| {
                let mut t = self.track(item, i);
                let line = item.cells.first().and_then(|n| self.line(n));
                let link = line.and_then(|y| self.link_near(y - 16., "album"));
                t.has_video = line.is_some_and(|y| self.list.videos.iter().any(|v| (-6. ..22.).contains(&(v - y))));
                if let (Some(album), Some(link)) = (&mut t.album, link) {
                    album.uri = link;
                }
                t
            })
            .collect()
    }

    /// Songs of the visible rows with the top edge of their number.
    fn lines(&self) -> Vec<(f64, Uri)> {
        let tracks: Vec<Item> = serde_json::from_value(self.page["tracks"].clone()).unwrap_or_default();
        tracks.iter().filter_map(|t| Some((self.line(t.cells.first()?)?, t.uri()))).collect()
    }

    fn total(&self) -> Option<u64> {
        self.main_text(|s| s.ends_with(" songs") || s == "1 song").and_then(leading)
    }

    /// How many liked songs and releases the page of the artist counts. They come from the player, not from an answer.
    pub fn liked_by_artist(&self) -> [usize; 2] {
        let line = self.main_content().into_iter().find(|e| e["name"] == "saved-tracks-link");
        let line = line.map_or("", |e| text(e, "text"));
        ["song", "release"].map(|what| {
            let part = line.split(" • ").find(|part| part.trim_end_matches('s').ends_with(what));
            part.and_then(leading).unwrap_or(0) as usize
        })
    }

    /// The small round picture in front of the name in the header.
    fn portrait(&self) -> ImageSet {
        let main = self.main_content();
        let Some(name) = main.iter().find(|e| e["name"] == "creator-link").map(|e| at(e)) else {
            return ImageSet::default();
        };
        let beside = |e: &&&Value| {
            let [x, y] = at(e);
            !text(e, "image").is_empty() && (y - name[1]).abs() < 5. && (0. ..120.).contains(&(name[0] - x))
        };
        main.iter().find(beside).map(|e| self.facts.images("", text(e, "image"))).unwrap_or_default()
    }

    pub fn list(&self, uri: &Uri) -> Option<Playlist> {
        let list = self.playlist.as_ref()?;
        let empty = facts::List::default();
        let known = self.facts.playlists.get(uri.as_str()).unwrap_or(&empty);
        let link =
            self.main_content().into_iter().find(|e| e["name"] == "creator-link").map_or("", |e| text(e, "link"));
        let shown = Uri::from_api(link);
        let portrait = self.portrait();
        let person = |p: &facts::Person| PlaylistMember {
            username: p.username.as_str().into(),
            display_name: p.name.as_str().into(),
            uri: Uri::from_api(&p.uri),
            images: portrait.clone(),
        };
        let named = PlaylistMember {
            username: shown.as_ref().map_or("", |u| u.id()).into(),
            display_name: list.owner.as_str().into(),
            uri: shown,
            images: portrait.clone(),
        };
        // A list made for someone names them where others name the owner.
        let made = self.main_text(|s| s == "Made for").is_some();
        let owner = match &known.owner {
            Some(p) => person(p),
            None if made => PlaylistMember {
                username: "spotify".into(),
                display_name: "Spotify".into(),
                uri: Some(Uri::user("spotify")),
                images: portrait.clone(),
            },
            None => named.clone(),
        };
        let total = self.total().unwrap_or(list.total);
        let seconds = self.main_text(|s| length(s).is_some() && !s.ends_with("left")).and_then(length);
        let followers = self.main_text(|s| s.ends_with(" saves") || s.ends_with(" save")).and_then(leading);
        let header = facts_image(&known.header);
        let cover = if header.is_empty() { &list.cover } else { &known.header };
        let mut rows = self.rows(total);
        if self.list.sort != gravify_state::music::Sort::Custom {
            // Only a complete list can be sorted. The rows the capture does not have go to the end.
            let last = Track { name: "\u{10ffff}".into(), added_at: Some("9999".into()), ..Default::default() };
            rows.resize(total as usize, last);
        }
        let items = rows
            .into_iter()
            .enumerate()
            .map(|(i, t)| PlaylistItem {
                uid: i.to_string().into(),
                added_at: t.added_at.clone(),
                added_by: None,
                content: PlaylistItemContent::Track(Box::new(t)),
                mix: Default::default(),
            })
            .collect();
        let mut images = self.facts.images(uri.as_str(), &list.cover);
        if images.sources.is_empty() && self.shades.is_some() {
            // The capture knows no address of this cover. Without one the page has no picture to ask the colors of.
            images = facts_image("lab://mosaic");
        }
        Some(Playlist {
            uri: uri.clone(),
            name: list.name.as_str().into(),
            description: gravify_api::parsers::strip_html_tags(&known.description).into(),
            collaborators: vec![],
            color: self.color.or_else(|| self.facts.color(cover)).or_else(|| self.facts.color(&list.cover)),
            images,
            header_image: header,
            owner,
            made_for: made.then_some(named),
            total_count: total,
            total_duration_ms: seconds.or(known.seconds.map(|s| s * 1000)).unwrap_or_default(),
            followers: followers.or(known.followers),
            public: list.public.or_else(|| self.visibility()),
            items,
            ..Default::default()
        })
    }

    /// What the window itself shows wins over the recorded answers. Without either the state stays unknown.
    pub fn saved(&self, uris: &[Uri]) -> Answer {
        let state = |e: &Value| match text(e, "title") {
            "Add to Liked Songs" | "Save to Your Library" => Some(false),
            "Add to playlist" if !e["checked"].is_null() => Some(true),
            _ => None,
        };
        let mut shown = std::collections::HashMap::new();
        let menu = self.case.starts_with("menus/").then(|| self.subject()).filter(|_| self.offers("Share"));
        let label = |s: &str| self.offers(s);
        let on = ["Remove from Liked Songs", "Remove from Your Library", "Remove from Your Episodes", "Unfollow"];
        let off = ["Add to Liked Songs", "Add to Your Library", "Add to Your Episodes", "Follow"];
        if let Some(uri) = menu.and_then(|s| s.uris.first().cloned()) {
            if let Some(v) =
                on.iter().any(|s| label(s)).then_some(true).or(off.iter().any(|s| label(s)).then_some(false))
            {
                shown.insert(uri, v);
            }
        }
        let page = self.route.trim_matches('/').split_once('/').map(|(kind, id)| format!("spotify:{kind}:{id}"));
        if let Some(item) = page.and_then(|u| Uri::from_api(&u)) {
            if let Some(e) = self.main_content().into_iter().find(|e| e["name"] == "add-button") {
                shown.entry(item).or_insert(e["checked"] == "true");
            }
        }
        // The buttons of the rows name the state of each song.
        let main = self.main_content();
        for (y, track) in self.lines() {
            if let Some(on) = main.iter().filter(|e| near(at(e)[1], y - 16.)).find_map(|e| state(e)) {
                shown.entry(track).or_insert(on);
            }
        }
        let bar = |e: &&Value| at(e)[1] > self.height as f64 - 88. && state(e).is_some();
        if let Some((t, e)) = self.current.as_ref().zip(self.content().find(bar)) {
            shown.entry(t.uri()).or_insert(state(e) == Some(true));
        }
        let known = |u: &Uri| shown.get(u).or_else(|| self.facts.saved.get(u.as_str())).copied();
        Answer::Saved(uris.iter().filter_map(|u| Some((u.clone(), known(u)?))).collect())
    }

    fn visibility(&self) -> Option<bool> {
        let shown = |label: &str| self.content().any(|e| text(e, "text") == label);
        (shown("Public Playlist") || shown("Private Playlist")).then(|| shown("Public Playlist"))
    }

    pub fn liked(&self) -> Option<Answer> {
        let total = self.total()?;
        Some(Answer::Tracks(Page { items: self.rows(total), total: Some(total), ..Default::default() }))
    }

    pub fn liked_genres(&self) -> Answer {
        let tags = self
            .main_content()
            .into_iter()
            .filter(|e| e["name"] == "checkbox" && !text(e, "text").is_empty())
            .chain(self.main_content().into_iter().filter(|e| e["name"] == "span" && self.is_chip(e)))
            .map(|e| Arc::new(Tag { name: text(e, "text").into(), tracks: Default::default() }))
            .collect();
        Answer::LikedGenres(tags)
    }

    fn is_chip(&self, e: &Value) -> bool {
        self.main_content().iter().any(|c| c["name"] == "checkbox" && at(c) == at(e) && c["text"] == "")
    }

    fn main_image(&self) -> ImageSet {
        let cover = self.main_content().into_iter().find(|e| e["name"] == "img").map_or("", |e| text(e, "image"));
        self.facts.images("", cover)
    }

    fn trailer(&self, kind: UriKind) -> Option<Episode> {
        let main = self.main_content();
        let start = main.iter().position(|e| e["name"] == "trailer-play-button")?;
        let art = main[..start].iter().rev().find(|e| e["name"] == "entity-image").map_or("", |e| text(e, "image"));
        let mut words = main[start + 1..].iter().map(|e| text(e, "text")).filter(|s| !s.is_empty());
        let name = words.next()?.into();
        Some(Episode {
            uri: Uri::from_api(&format!("spotify:{}:trailer", kind.as_str()))?,
            name,
            duration_ms: words.find_map(length).unwrap_or_default(),
            images: self.facts.images("", art),
            playable: true,
            ..Default::default()
        })
    }

    fn rating(&self) -> Option<ShowRating> {
        let label = self.main_content().into_iter().map(|e| text(e, "title")).find(|s| s.contains(" stars, "))?;
        let (average, rest) = label.split_once(" stars, ")?;
        let count = rest.split_whitespace().next()?;
        let scale = if count.ends_with('K') {
            1e3
        } else if count.ends_with('M') {
            1e6
        } else {
            1.
        };
        let count: f64 = count.trim_end_matches(['K', 'M']).parse().ok()?;
        Some(ShowRating { average: average.parse().ok()?, total_ratings: (count * scale) as u64 })
    }

    pub fn show(&self, uri: &Uri) -> Show {
        let images = self.main_image();
        let cover = images.largest().unwrap_or_default().to_string();
        let topics = self
            .main_content()
            .into_iter()
            .filter_map(|e| Uri::from_api(text(e, "link")).map(|u| (at(e), u)))
            .filter(|(_, u)| u.kind() == UriKind::Genre)
            .filter_map(|(place, uri)| {
                let label = self.main_content().into_iter().find(|e| at(e) == place && !text(e, "text").is_empty())?;
                Some(TopicTag { title: text(label, "text").into(), uri })
            })
            .collect();
        Show {
            uri: uri.clone(),
            name: self.main_label("show-title").into(),
            publisher: self.main_label("entityAuthor").into(),
            description: filler(),
            color: self.color.or_else(|| self.facts.color(&cover)),
            images,
            topics,
            trailer: self.trailer(UriKind::Episode).map(Box::new),
            total_episodes: self.show_episodes().len() as u64,
            episodes: self.show_episodes(),
            playable: true,
            ..Default::default()
        }
    }

    /// The rows of the list of a show that the capture reaches. It has neither their pictures nor their dates.
    fn show_episodes(&self) -> Vec<Episode> {
        let main = self.main_content();
        let titles = main.iter().filter_map(|e| {
            let uri = Uri::from_api(text(e, "link")).filter(|u| u.kind() == UriKind::Episode)?;
            (!text(e, "text").is_empty()).then(|| (at(e), uri, text(e, "text")))
        });
        titles
            .map(|([x, y], uri, name)| {
                let below = |e: &&&Value| at(e)[0] >= x && (y + 1. ..y + 140.).contains(&at(e)[1]);
                let words = || main.iter().filter(below).map(|e| text(e, "text"));
                let time = words().find_map(|s| Some((length(s.trim_end_matches(" left"))?, s.ends_with(" left"))));
                let (shown, started) = time.unwrap_or_default();
                Episode {
                    uri,
                    name: name.into(),
                    show_name: self.main_label("show-title").into(),
                    description: words().max_by_key(|s| s.len()).unwrap_or_default().into(),
                    duration_ms: shown + if started { 60_000 } else { 0 },
                    played_ms: if started { 60_000 } else { 0 },
                    is_video: true,
                    playable: true,
                    ..Default::default()
                }
            })
            .collect()
    }

    pub fn episode(&self, uri: &Uri) -> Episode {
        let images = self.main_image();
        let cover = images.largest().unwrap_or_default().to_string();
        let show = self
            .main_content()
            .into_iter()
            .find_map(|e| Uri::from_api(text(e, "link")).filter(|u| u.kind() == UriKind::Show));
        let left = self.main_text(|s| s.ends_with(" left")).and_then(|s| length(s.trim_end_matches(" left")));
        // The bar beside the remaining time tells which part was played.
        let part = self.played;
        let duration = left.map_or(0, |ms| (ms as f64 / (1. - part).max(0.01)) as u64);
        Episode {
            uri: uri.clone(),
            name: self.main_label("episodeTitle").into(),
            show_name: self.main_label("showTitle").into(),
            show_uri: show,
            description: filler(),
            release_date: self
                .main_text(|s| released(s, self.now()).is_some())
                .and_then(|s| released(s, self.now()))
                .map(Into::into),
            color: self.color.or_else(|| self.facts.color(&cover)),
            images,
            is_video: self.main_text(|s| s == "Video").is_some(),
            playable: true,
            duration_ms: duration,
            played_ms: duration - left.unwrap_or(duration),
            ..Default::default()
        }
    }

    pub fn episode_sections(&self) -> EpisodeSections {
        let has = |name: &str| self.main_content().iter().any(|e| e["name"] == name);
        let one = |on: bool| if on { vec![Passage { start_ms: Some(0), text: "…".into() }] } else { vec![] };
        EpisodeSections {
            transcript: one(has("transcript-tab")),
            chapters: one(has("chapters-tab")),
            ..Default::default()
        }
    }

    pub fn book_model(&self, uri: &Uri) -> Audiobook {
        let images = self.main_image();
        let cover = images.largest().unwrap_or_default().to_string();
        Audiobook {
            uri: uri.clone(),
            name: self.main_label("h1").into(),
            authors: vec![self.main_label("a").into()],
            narrators: vec!["Recorded name".into()],
            description: filler(),
            color: self.color.or_else(|| self.facts.color(&cover)),
            images,
            rating: self.rating(),
            playable: !self.locked(),
            chapters: self.chapters(),
            total_chapters: self.chapters().len() as u64,
            ..Default::default()
        }
    }

    /// The capture has the length of a chapter and its button, but not the name.
    fn chapters(&self) -> Vec<Episode> {
        let main = self.main_content();
        let button = |y: f64| main.iter().any(|e| e["name"] == "play-button" && (at(e)[1] - y - 28.).abs() < 2.);
        let lengths = main.iter().filter(|e| button(at(e)[1])).filter_map(|e| length(text(e, "text")));
        let chapter = |(i, duration_ms)| Episode {
            uri: Uri::episode(&format!("chapter{i}")),
            name: "Recorded name".into(),
            duration_ms,
            is_chapter: true,
            ..Default::default()
        };
        lengths.enumerate().map(chapter).collect()
    }

    /// The books of an author. Their addresses are not recorded, and the description is a filler.
    pub fn author(&self, uri: &Uri) -> Author {
        let main = self.main_content();
        let mut starts: Vec<_> =
            main.iter().enumerate().filter_map(|(i, e)| (e["name"] == "entity-image").then_some(i)).collect();
        starts.push(main.len());
        let books = starts.windows(2).enumerate().map(|(n, w)| {
            let part = &main[w[0]..w[1]];
            let y = at(part[0])[1];
            let mut words = part.iter().map(|e| (text(e, "text"), e)).filter(|(s, _)| !s.is_empty());
            let title = words.next().map_or("", |(s, _)| s);
            let author = words.next().map_or("", |(s, _)| s);
            let mut book = Book {
                uri: Uri::audiobook(&format!("recorded{n}")),
                title: title.into(),
                images: self.facts.images("", text(part[0], "image")),
                authors: vec![(author.into(), Some(uri.clone()))],
                description: filler(),
                locked: part.iter().any(|e| e["name"] == "play-button" && text(e, "title").contains("unavailable")),
                ..Default::default()
            };
            for (s, e) in words.filter(|(_, e)| at(e)[1] > y) {
                if let Some(ms) = length(s) {
                    book.duration_ms = ms;
                } else if let Ok(rating) = s.parse() {
                    book.rating = Some(rating);
                } else if e["name"] == "a" {
                    book.topic = Some((s.into(), None));
                } else {
                    book.release_date = Some(s.into());
                }
            }
            book
        });
        let images = self.main_image();
        Author {
            person: EntityCard {
                uri: uri.clone(),
                kind: UriKind::Author,
                title: self.main_label("h1").into(),
                color: self.color,
                images,
                round: true,
                ..Default::default()
            },
            books: books.collect(),
            ..Default::default()
        }
    }

    /// The list was still loading when the window was recorded.
    pub fn loading(&self) -> bool {
        self.main_content().iter().any(|e| text(e, "text") == "Loading")
    }

    pub fn releases(&self) -> Vec<Release> {
        let main = self.main_content();
        let earlier = main.iter().position(|e| e["name"] == "h2" && text(e, "text") == "Earlier");
        let mut starts: Vec<_> =
            main.iter().enumerate().filter_map(|(i, e)| (e["name"] == "entity-image").then_some(i)).collect();
        starts.push(main.len());
        starts
            .windows(2)
            .filter_map(|w| {
                let part = &main[w[0]..w[1]];
                let links = || part.iter().filter(|e| e["name"] == "a" && !text(e, "text").is_empty());
                let title = links().next()?;
                let uri = Uri::from_api(text(title, "link"))?;
                let details = part.iter().filter(|e| e["name"] == "span" && at(e)[1] > at(title)[1] + 30.);
                Some(Release {
                    card: EntityCard {
                        kind: uri.kind(),
                        images: self.facts.images(uri.as_str(), text(part[0], "image")),
                        title: text(title, "text").into(),
                        uri,
                        ..Default::default()
                    },
                    creators: links()
                        .skip(1)
                        .map(|e| (text(e, "text").into(), Uri::from_api(text(e, "link"))))
                        .collect(),
                    details: details
                        .map(|e| text(e, "text"))
                        .filter(|s| s.chars().any(char::is_alphanumeric))
                        .map(Into::into)
                        .collect(),
                    playable: true,
                    unread_id: earlier.is_none_or(|i| w[0] < i).then(|| "recorded".into()),
                    ..Default::default()
                })
            })
            .collect()
    }

    pub fn history(&self) -> History {
        let main = self.main_content();
        let mut starts: Vec<_> = main
            .iter()
            .enumerate()
            .filter_map(|(i, e)| (e["name"] == "h2" || e["name"] == "status").then_some(i))
            .collect();
        starts.push(main.len());
        let entries = starts.windows(2).enumerate().map(|(n, w)| {
            let part = &main[w[0]..w[1]];
            if part[0]["name"] == "h2" {
                return Recent::Date(text(part[0], "text").into());
            }
            let words: Vec<_> = part[1..].iter().filter(|e| !text(e, "text").trim().is_empty()).collect();
            let title = words.first().map_or("", |e| text(e, "text"));
            let line: Vec<(Arc<str>, Option<Uri>)> = words
                .iter()
                .skip(1)
                .filter(|e| text(e, "text").chars().any(char::is_alphanumeric))
                .map(|e| (text(e, "text").into(), Uri::from_api(text(e, "link"))))
                .collect();
            let image = part.iter().find(|e| e["name"] == "entity-image").map_or("", |e| text(e, "image"));
            let group = part.iter().any(|e| e["name"] == "button" && text(e, "title").starts_with("Expand"));
            let item = EntityCard {
                uri: Uri::playlist(&format!("recorded{n}")),
                kind: UriKind::Playlist,
                title: title.into(),
                images: self.facts.images("", image),
                ..Default::default()
            };
            let saved = line.iter().any(|(s, _)| s.contains("added") || s.contains("saved"));
            let children = if group { vec![Entry::from(item.clone())] } else { Vec::new() };
            Recent::Item(Arc::new(Entry { item, line, saved, children, ..Default::default() }))
        });
        History::new(entries.collect())
    }

    fn locked(&self) -> bool {
        self.main_content().iter().any(|e| e["name"] == "play-button" && text(e, "title").contains("unavailable"))
    }

    pub fn book_details(&self) -> BookDetails {
        BookDetails {
            author_uris: self
                .main_content()
                .into_iter()
                .filter(|e| e["name"] == "a")
                .filter_map(|e| Uri::from_api(text(e, "link")))
                .collect(),
            sample: self.trailer(UriKind::Chapter),
            duration_ms: self.main_text(|s| length(s).is_some()).and_then(length).unwrap_or_default(),
            release_date: self.main_text(|s| s.contains(", 20")).map(Into::into),
            capped: self.locked(),
            ..Default::default()
        }
    }

    /// Cards with everything that is written under them.
    pub fn cards(&self, content: &[&Value]) -> Vec<EntityCard> {
        // Some shelves draw the cover as a background, their cards begin with the button.
        let first = if content.iter().any(|e| e["name"] == "card-image") { "card-image" } else { "play-button" };
        let starts: Vec<_> =
            content.iter().enumerate().filter_map(|(i, e)| (e["name"] == first).then_some(i)).collect();
        let ends = starts.iter().skip(1).copied().chain([content.len()]);
        starts
            .iter()
            .zip(ends)
            .filter_map(|(&from, to)| {
                let part = &content[from..to];
                let link = part.iter().position(|e| e["name"] == "a" && !text(e, "link").is_empty())?;
                let uri = Uri::from_api(text(part[link], "link"))?;
                let mut words = part[link..].iter().filter(|e| !text(e, "text").is_empty());
                let title = words.next().map_or("", |e| text(e, "text"));
                let line = words.map(|e| text(e, "text")).filter(|s| *s != title).collect::<Vec<_>>();
                let explicit = part[link..].iter().any(|e| e["name"] == "img" && text(e, "text") == "E");
                let line = line.into_iter().filter(|s| *s != "E").collect::<Vec<_>>();
                let episode = match line[..] {
                    [date, lasts] if uri.kind() == UriKind::Episode => month(date, self.now()).zip(length(lasts)),
                    _ => None,
                };
                let line = line.join(" • ");
                Some(EntityCard {
                    episode: episode.map(|(date, ms)| {
                        Box::new(gravify_model::Episode {
                            release_date: Some(date.into()),
                            duration_ms: ms,
                            explicit,
                            ..Default::default()
                        })
                    }),
                    kind: uri.kind(),
                    images: self.facts.images(uri.as_str(), text(part[0], "image")),
                    title: title.into(),
                    subtitle: line.into(),
                    explicit,
                    uri,
                    ..Default::default()
                })
            })
            .collect()
    }

    /// Boxes with a filler instead of the recorded text.
    pub fn filled(&self, layout: &Layout) -> Vec<[u32; 4]> {
        if self.case.starts_with("author/") {
            // Two lines of description in every row.
            let lines = layout.elements.iter().map(|e| &e.rect).filter(|r| r.h == 40. && r.w > 300.);
            return lines.map(|r| [r.x as u32, r.y as u32, r.w as u32, r.h as u32]).collect();
        }
        if !matches!(self.case.split('/').next(), Some("show" | "episode" | "audiobook")) {
            return vec![];
        }
        let button = layout
            .elements
            .iter()
            .find(|e| e.tag.as_deref() == Some("button") && e.test_id.is_none() && e.rect.h == 22. && e.rect.y > 400.);
        let start = layout.elements.iter().filter(|e| e.test_id.as_deref() == Some("action-bar"));
        let from = start.map(|e| e.rect.y + e.rect.h).fold(0., f32::max);
        button
            .map(|b| {
                let top = if self.case.contains("audiobook") { from } else { b.rect.y - 88. };
                [b.rect.x as u32, top as u32, 680, (b.rect.y - top) as u32]
            })
            .into_iter()
            .collect()
    }
}

fn facts_image(url: &str) -> ImageSet {
    if url.is_empty() {
        ImageSet::default()
    } else {
        ImageSet::from_vec(vec![Image::new(url, None, None)])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recorded_words_become_numbers_again() {
        assert_eq!(length("4 min 23 sec"), Some(263_000));
        assert_eq!(length("123 hr 45 min"), Some((123 * 3600 + 45 * 60) * 1000));
        assert_eq!(length("6 songs"), None);
        let now = time::OffsetDateTime::from_unix_timestamp(1_798_000_000).unwrap();
        assert!(month("Dec 11", now).unwrap().starts_with("2026-12-11"));
        assert!(month("Jul 2025", now).unwrap().starts_with("2025-07-01"));
        assert_eq!(month("Anything else", now), None);
        assert_eq!(length(""), None);
        let now = time::OffsetDateTime::from_unix_timestamp(1_798_520_000).unwrap();
        assert_eq!(added("1 day ago", now).unwrap()[..10], (now.date() - time::Duration::days(1)).to_string());
        assert_eq!(added("Nov 5, 2026", now).unwrap(), "2026-11-05T12:00:00Z");
        assert_eq!(added("Album", now), None);
        let monday = released("Monday", now).unwrap();
        assert!(monday[..10] < *now.date().to_string());
        assert_eq!(released("Dec 1", now).unwrap()[5..10], *"12-01");
        assert_eq!(released("Video", now), None);
    }
    #[test]
    fn a_list_keeps_its_own_rows_and_states() {
        let row = |n: u32| {
            serde_json::json!({"uri":format!("spotify:track:t{n}"),"name":"Song","album":"Album","duration":1000,
                "cells":[n.to_string(),"Song\nE\nSomeone","Album","1 day ago","0:01"]})
        };
        let mut f: Fixture = serde_json::from_value(serde_json::json!({
            "snapshot":"2000-01-01","route":"/playlist/p","left":420,"right":280,"panel":"peek","position":0,
            "volume":0,"shuffle":false,"repeat":0,"queue":[],"library":[],
            "playlist":{"name":"List","cover":"","owner":"Someone","total":3,"public":null,"tracks":[row(1),row(2),row(3)]}
        }))
        .unwrap();
        f.height = 900;
        f.taken = "2026-12-29T10:00:00Z".into();
        let at = |name: &str, y: u32| serde_json::json!({"name":name,"x":460,"y":y});
        let mut link = at("a", 548);
        link["link"] = "spotify:album:b".into();
        let mut number = at("span", 546);
        number["text"] = "1".into();
        let mut count = at("span", 300);
        count["text"] = "2 songs".into();
        let mut kind = at("span", 200);
        kind["text"] = "Private Playlist".into();
        let mut save = at("add-button", 350);
        save["checked"] = "true".into();
        f.page = serde_json::json!({"content":[kind, count, save, at("row", 530), number, link]});
        let list = f.list(&Uri::playlist("p")).unwrap();
        assert_eq!((list.total_count, list.items.len(), list.public), (2, 2, Some(false)));
        let first = list.items[0].content.as_track().unwrap();
        assert!(first.explicit);
        assert_eq!(first.album.as_ref().unwrap().uri, Uri::album("b"));
        assert_eq!(&list.items[1].added_at.as_ref().unwrap()[..10], "2026-12-28");
        let Answer::Saved(known) = f.saved(&[Uri::playlist("p"), Uri::track("t1")]) else { panic!() };
        assert_eq!(known, [(Uri::playlist("p"), true)]);
    }
}
