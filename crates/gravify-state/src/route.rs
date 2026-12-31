//! Pages and their addresses. The addresses are the ones the official client uses, so history, scroll restoration and
//! copied places work the same way.

use gravify_model::{Uri, UriKind};
use std::fmt::Write;
use std::sync::Arc;

type Id = Arc<str>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SearchCategory {
    Tracks,
    Artists,
    Albums,
    Playlists,
    PodcastsAndEpisodes,
    Podcasts,
    Episodes,
    Audiobooks,
    Authors,
    Users,
    Genres,
    TopResults,
}

impl SearchCategory {
    const ALL: [(Self, &'static str); 12] = [
        (Self::Tracks, "tracks"),
        (Self::Artists, "artists"),
        (Self::Albums, "albums"),
        (Self::Playlists, "playlists"),
        (Self::PodcastsAndEpisodes, "podcastAndEpisodes"),
        (Self::Podcasts, "podcasts"),
        (Self::Episodes, "episodes"),
        (Self::Audiobooks, "audiobooks"),
        (Self::Authors, "authors"),
        (Self::Users, "users"),
        (Self::Genres, "genres"),
        (Self::TopResults, "topResults"),
    ];

    pub fn segment(self) -> &'static str {
        Self::ALL.iter().find(|(c, _)| *c == self).map_or("", |(_, s)| s)
    }

    fn parse(segment: &str) -> Option<Self> {
        Self::ALL.iter().find(|(_, s)| *s == segment).map(|(c, _)| *c)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DiscographyFilter {
    #[default]
    All,
    Albums,
    Singles,
    Compilations,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ArtistPage {
    #[default]
    Overview,
    Discography(DiscographyFilter),
    Related,
    AppearsOn,
    Featuring,
    DiscoveredOn,
    Playlists,
    Concerts,
    Saved,
    SavedReleases,
    RelatedVideos,
    RelatedOtherVideos,
}

impl ArtistPage {
    const ALL: [(Self, &'static str); 15] = [
        (Self::Overview, ""),
        (Self::Discography(DiscographyFilter::All), "/discography/all"),
        (Self::Discography(DiscographyFilter::All), "/discography"),
        (Self::Discography(DiscographyFilter::Albums), "/discography/album"),
        (Self::Discography(DiscographyFilter::Singles), "/discography/single"),
        (Self::Discography(DiscographyFilter::Compilations), "/discography/compilation"),
        (Self::Related, "/related"),
        (Self::AppearsOn, "/appears-on"),
        (Self::Featuring, "/featuring"),
        (Self::DiscoveredOn, "/discovered-on"),
        (Self::Playlists, "/playlists"),
        (Self::Concerts, "/concerts"),
        (Self::Saved, "/saved"),
        (Self::SavedReleases, "/saved-releases"),
        (Self::RelatedVideos, "/related-videos"),
    ];

    fn suffix(self) -> &'static str {
        if self == Self::RelatedOtherVideos {
            return "/related-other-videos";
        }
        Self::ALL.iter().find(|(p, _)| *p == self).map_or("", |(_, s)| s)
    }

    fn parse(suffix: &str) -> Option<Self> {
        if suffix == "/related-other-videos" {
            return Some(Self::RelatedOtherVideos);
        }
        Self::ALL.iter().find(|(_, s)| *s == suffix).map(|(p, _)| *p)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum UserPage {
    #[default]
    Overview,
    Playlists,
    Followers,
    Following,
    RecentlyPlayedArtists,
}

impl UserPage {
    const ALL: [(Self, &'static str); 5] = [
        (Self::Overview, ""),
        (Self::Playlists, "/playlists"),
        (Self::Followers, "/followers"),
        (Self::Following, "/following"),
        (Self::RecentlyPlayedArtists, "/recently-played-artists"),
    ];
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Route {
    Home,
    /// Browse all, `/search` without a query.
    Browse,
    RecentSearches,
    Search {
        query: Id,
        category: Option<SearchCategory>,
    },
    Section(Id),
    Genre(Id),
    Track(Id),
    Album(Id),
    Prerelease(Id),
    Artist(Id, ArtistPage),
    Playlist(Id),
    Show(Id),
    Episode(Id),
    Author(Id),
    /// All books of an author.
    Bibliography(Id),
    User(Id, UserPage),
    TopTracks,
    TopArtists,
    LikedSongs,
    YourEpisodes,
    LocalFiles,
    Recents,
    Lyrics,
    WhatsNew,
    Concerts,
    /// Live events near a place, of a genre, or both. Each is an id and, after a dash, a name.
    Events {
        place: Option<Id>,
        genre: Option<Id>,
    },
    Concert(Id),
    Settings,
    Themes,
    Extensions,
    /// What was heard on this PC, see [`crate::builtin::Numbers`].
    Numbers,
    Extension(Id, Id),
    /// An address without a page. It stays in the history and says that the page was not found.
    Unknown(Id),
}

impl Route {
    pub fn path(&self) -> String {
        let one = |kind: &str, id: &str| format!("/{kind}/{}", encode(id));
        match self {
            Self::Home => "/".into(),
            Self::Browse => "/search".into(),
            Self::RecentSearches => "/search/recent".into(),
            Self::Search { query, category } => {
                let mut path = one("search", query);
                if let Some(c) = category {
                    let _ = write!(path, "/{}", c.segment());
                }
                path
            }
            Self::Section(id) => one("section", id),
            Self::Genre(id) => one("genre", id),
            Self::Track(id) => one("track", id),
            Self::Album(id) => one("album", id),
            Self::Prerelease(id) => one("prerelease", id),
            Self::Artist(id, page) => one("artist", id) + page.suffix(),
            Self::Playlist(id) => one("playlist", id),
            Self::Show(id) => one("show", id),
            Self::Episode(id) => one("episode", id),
            Self::Author(id) => one("author", id),
            Self::Bibliography(id) => one("author", id) + "/bibliography",
            Self::User(id, page) => {
                one("user", id) + UserPage::ALL.iter().find(|(p, _)| p == page).map_or("", |(_, s)| s)
            }
            Self::TopTracks => "/top/tracks".into(),
            Self::TopArtists => "/top/artists".into(),
            Self::LikedSongs => "/collection/tracks".into(),
            Self::YourEpisodes => "/collection/your-episodes".into(),
            Self::LocalFiles => "/collection/local-files".into(),
            Self::Recents => "/recents".into(),
            Self::Lyrics => "/lyrics".into(),
            Self::WhatsNew => "/content-feed".into(),
            Self::Concerts => "/concerts".into(),
            Self::Events { place, genre } => {
                let mut path = String::from("/concerts");
                for (kind, at) in [("location", place), ("genre", genre)] {
                    if let Some(at) = at {
                        let _ = write!(path, "/{kind}/{}", encode(at));
                    }
                }
                path
            }
            Self::Concert(id) => one("concert", id),
            Self::Settings => "/preferences".into(),
            Self::Themes => "/themes".into(),
            Self::Extensions => "/extensions".into(),
            Self::Numbers => "/listening-numbers".into(),
            Self::Extension(id, key) => format!("{}/{}", one("extensions", id), encode(key)),
            Self::Unknown(path) => path.to_string(),
        }
    }

    /// The page of an item. `None` for things that have no page, such as folders and stations.
    pub fn of(uri: &Uri) -> Option<Self> {
        let id: Id = uri.id().into();
        if uri.is_liked_songs() {
            return Some(Self::LikedSongs);
        }
        if uri.is_your_episodes() {
            return Some(Self::YourEpisodes);
        }
        if id.is_empty() {
            return None;
        }
        Some(match uri.kind() {
            UriKind::Track => Self::Track(id),
            UriKind::Album => Self::Album(id),
            UriKind::Other if uri.as_str().starts_with("spotify:prerelease:") => Self::Prerelease(id),
            UriKind::Other if uri.as_str().starts_with("spotify:concert:") => Self::Concert(id),
            UriKind::Artist => Self::Artist(id, ArtistPage::Overview),
            UriKind::Playlist => Self::Playlist(id),
            UriKind::Show | UriKind::Audiobook => Self::Show(id),
            UriKind::Episode | UriKind::Chapter => Self::Episode(id),
            UriKind::User => Self::User(id, UserPage::Overview),
            UriKind::Genre => Self::Genre(id),
            UriKind::Section => Self::Section(id),
            UriKind::Author => Self::Author(id),
            _ => return None,
        })
    }

    /// Live events near a place and of a genre. Without either it is the page the search leads to.
    pub fn events(place: Option<&str>, genre: Option<&str>) -> Self {
        if place.is_none() && genre.is_none() {
            return Self::Concerts;
        }
        Self::Events { place: place.map(Into::into), genre: genre.map(Into::into) }
    }

    fn parse(path: &str) -> Option<Self> {
        let path = path.trim_end_matches('/');
        if let Some(chosen) = path.strip_prefix("/concerts/") {
            let parts: Vec<_> = chosen.split('/').map(decode).collect();
            let parts: Vec<_> = parts.iter().map(String::as_str).collect();
            return match parts[..] {
                _ if parts.contains(&"") => None,
                ["location", place] => Some(Self::events(Some(place), None)),
                ["genre", genre] => Some(Self::events(None, Some(genre))),
                ["location", place, "genre", genre] => Some(Self::events(Some(place), Some(genre))),
                _ => None,
            };
        }
        let mut parts = path.trim_start_matches('/').splitn(3, '/');
        let kind = parts.next()?;
        let id = parts.next().map(decode);
        let rest = parts.next();
        let page = rest.map_or(String::new(), |r| format!("/{r}"));
        let Some(id) = id.filter(|i| !i.is_empty()) else {
            return Some(match kind {
                "" | "home" => Self::Home,
                "search" => Self::Browse,
                "recents" => Self::Recents,
                "lyrics" => Self::Lyrics,
                "content-feed" => Self::WhatsNew,
                "concerts" => Self::Concerts,
                "preferences" => Self::Settings,
                "themes" => Self::Themes,
                "extensions" => Self::Extensions,
                "listening-numbers" => Self::Numbers,
                _ => return None,
            });
        };
        let id: Id = id.into();
        match (kind, rest) {
            ("extensions", Some(key)) if !key.contains('/') => return Some(Self::Extension(id, decode(key).into())),
            ("search", Some("videos")) => return Some(Self::Search { query: id, category: None }),
            ("search", None) => return Some(Self::Search { query: id, category: None }),
            ("search", Some(c)) => {
                return SearchCategory::parse(c).map(|c| Self::Search { query: id, category: Some(c) })
            }
            ("artist", _) => return ArtistPage::parse(&page).map(|p| Self::Artist(id, p)),
            ("user", _) => return UserPage::ALL.iter().find(|(_, s)| *s == page).map(|(p, _)| Self::User(id, *p)),
            ("author", Some("bibliography")) => return Some(Self::Bibliography(id)),
            (_, Some(_)) => return None,
            _ => {}
        }
        Some(match (kind, &*id) {
            ("top", "tracks") => Self::TopTracks,
            ("top", "artists") => Self::TopArtists,
            ("collection", "tracks") => Self::LikedSongs,
            ("collection", "your-episodes") => Self::YourEpisodes,
            ("collection", "local-files") => Self::LocalFiles,
            ("section", _) => Self::Section(id),
            ("genre", _) => Self::Genre(id),
            ("track", _) => Self::Track(id),
            ("album", _) => Self::Album(id),
            ("prerelease", _) => Self::Prerelease(id),
            ("playlist", _) => Self::Playlist(id),
            ("show", _) => Self::Show(id),
            ("episode", _) => Self::Episode(id),
            ("author", _) => Self::Author(id),
            ("concert", _) => Self::Concert(id),
            _ => return None,
        })
    }

    /// Pages that share a remembered scroll position: every search result page counts as one.
    pub fn scroll_key(&self) -> String {
        match self {
            Self::Search { .. } | Self::RecentSearches => "search-result".into(),
            _ => self.path(),
        }
    }
}

/// A page with its parameters, such as the filter of Home or the row to point at.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Location {
    pub route: Route,
    pub params: Vec<(Id, Id)>,
}

impl Location {
    pub fn with(mut self, key: &str, value: &str) -> Self {
        self.params.push((key.into(), value.into()));
        self
    }

    pub fn param(&self, key: &str) -> Option<&str> {
        self.params.iter().find(|(k, _)| &**k == key).map(|(_, v)| &**v)
    }

    pub fn parse(address: &str) -> Option<Self> {
        let address = address.split('#').next()?;
        let (path, query) = address.split_once('?').unwrap_or((address, ""));
        let params = query
            .split('&')
            .filter(|p| !p.is_empty())
            .map(|p| p.split_once('=').unwrap_or((p, "")))
            .map(|(k, v)| (decode(k).into(), decode(v).into()))
            .collect();
        let route = Route::parse(path).unwrap_or_else(|| Route::Unknown(path.into()));
        Some(Self { route, params })
    }
}

impl From<Route> for Location {
    fn from(route: Route) -> Self {
        Self { route, params: Vec::new() }
    }
}

impl std::fmt::Display for Location {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.route == Route::Home && self.param("facet").is_some() {
            f.write_str("/home")?;
        } else {
            f.write_str(&self.route.path())?;
        }
        for (i, (k, v)) in self.params.iter().enumerate() {
            write!(f, "{}{}={}", if i == 0 { '?' } else { '&' }, encode(k), encode(v))?;
        }
        Ok(())
    }
}

fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: Option<&u8>| b.and_then(|b| (*b as char).to_digit(16));
        match (bytes[i], hex(bytes.get(i + 1)), hex(bytes.get(i + 2))) {
            (b'%', Some(hi), Some(lo)) => {
                out.push((hi * 16 + lo) as u8);
                i += 3;
            }
            (b, ..) => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prereleases_are_distinct_from_albums() {
        let uri = Uri::prerelease("test");
        assert_eq!(Route::of(&uri), Some(Route::Prerelease("test".into())));
        assert_ne!(uri, Uri::album("test"));
    }

    #[test]
    fn every_address_leads_back_to_its_page() {
        let mut routes = vec![
            Route::Home,
            Route::Browse,
            Route::Search { query: "recent".into(), category: None },
            Route::Search { query: "50% off / ünlü?".into(), category: None },
            Route::Section("abc".into()),
            Route::Genre("abc".into()),
            Route::Track("abc".into()),
            Route::Album("abc".into()),
            Route::Prerelease("abc".into()),
            Route::Playlist("abc".into()),
            Route::Show("abc".into()),
            Route::Episode("abc".into()),
            Route::Author("abc".into()),
            Route::Bibliography("abc".into()),
            Route::Artist("abc".into(), ArtistPage::RelatedOtherVideos),
            Route::TopTracks,
            Route::TopArtists,
            Route::LikedSongs,
            Route::YourEpisodes,
            Route::LocalFiles,
            Route::Recents,
            Route::Lyrics,
            Route::WhatsNew,
            Route::Concerts,
            Route::Concert("evening".into()),
            Route::events(Some("123-North-Shore"), None),
            Route::events(None, Some("abc-Quiet Folk")),
            Route::events(Some("123"), Some("abc-R&B")),
            Route::Settings,
            Route::Themes,
            Route::Extensions,
            Route::Numbers,
            Route::Extension("lab.tools".into(), "test".into()),
        ];
        routes.extend(ArtistPage::ALL.map(|(p, _)| Route::Artist("abc".into(), p)));
        routes.extend(UserPage::ALL.map(|(p, _)| Route::User("a.b c".into(), p)));
        routes.extend(SearchCategory::ALL.map(|(c, _)| Route::Search { query: "x".into(), category: Some(c) }));
        for route in routes {
            assert_eq!(Route::parse(&route.path()), Some(route.clone()), "{}", route.path());
        }
    }

    #[test]
    fn parameters_survive_and_an_unknown_address_is_kept() {
        assert_eq!(Location::parse("/search/x/videos"), Location::parse("/search/x"));
        let at = Location::parse("/home?facet=music-chip").unwrap();
        assert_eq!(at.to_string(), "/home?facet=music-chip");
        assert_eq!((at.route.clone(), at.param("facet")), (Route::Home, Some("music-chip")));
        let row = Location::from(Route::Album("a".into())).with("highlight", "spotify:track:b");
        assert_eq!(row.to_string(), "/album/a?highlight=spotify%3Atrack%3Ab");
        assert_eq!(Location::parse(&row.to_string()), Some(row));
        for bad in [
            "/nope",
            "/album",
            "/album/a/b",
            "/search/x/nope",
            "/artist/a/nope",
            "/user/",
            "/concerts/location",
            "/concerts/x/y",
        ] {
            assert_eq!(Location::parse(bad).unwrap().route, Route::Unknown(bad.into()));
        }
        assert_eq!(decode("100%"), "100%");
        assert_eq!(decode("%é1"), "%é1");
    }

    #[test]
    fn items_open_their_page() {
        let page = |uri: &str| Route::of(&Uri::parse(uri).unwrap()).map(|r| r.path());
        assert_eq!(page("spotify:collection:tracks").as_deref(), Some("/collection/tracks"));
        assert_eq!(page("spotify:show:x").as_deref(), Some("/show/x"));
        assert_eq!(page("spotify:concert:x").as_deref(), Some("/concert/x"));
        assert_eq!(page("spotify:user:someone").as_deref(), Some("/user/someone"));
    }

    #[test]
    fn user_scoped_collection_uris_open_liked_and_episodes() {
        let page = |uri: &str| Route::of(&Uri::parse(uri).unwrap());
        assert_eq!(page("spotify:user:@:collection"), Some(Route::LikedSongs));
        assert_eq!(page("spotify:user:alice:collection"), Some(Route::LikedSongs));
        assert_eq!(page("spotify:user:alice:collection:your-episodes"), Some(Route::YourEpisodes));
    }
}
