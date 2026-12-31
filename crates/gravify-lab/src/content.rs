//! Songs, albums and covers from a folder: `content.json` and the pictures that it names. For pictures of the program
//! with a real catalogue, which is not part of the repository.

use gravify_model::*;
use gravify_state::player::{Allowed, Context, Playing};
use gravify_state::{
    Answer, Failure, Picture, PictureAnswer, PictureRequest, PlayingKind, Query, Queue, QueueRow, QueueSource, Report,
};
use image::imageops::FilterType;
use serde::Deserialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Song {
    name: String,
    ms: u64,
    #[serde(default)]
    explicit: bool,
    /// Everybody on it, where that is not only the artist of the album.
    #[serde(default)]
    artists: Vec<String>,
    /// How often it was played, where that is known.
    #[serde(default)]
    plays: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    id: String,
    name: String,
    artist: String,
    /// `2012-11-07`
    date: String,
    #[serde(default)]
    copyright: Option<String>,
    cover: String,
    color: [u8; 3],
    songs: Vec<Song>,
}

/// An album and the place of a song in it, from 0.
type Place = (String, usize);

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct List {
    id: String,
    name: String,
    #[serde(default)]
    description: String,
    cover: String,
    color: [u8; 3],
    songs: Vec<Place>,
}

/// The lines of a song: from when, in milliseconds, the words, and what they mean in `other`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Words {
    song: Place,
    language: String,
    other: String,
    lines: Vec<(u64, String, String)>,
}

/// How loud a song is.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Loud {
    song: Place,
    /// Nods in a minute.
    beat: f64,
    wave: ThreeBandWaveform,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Now {
    song: Place,
    list: String,
    at_ms: u64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Shelf {
    title: String,
    items: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalogue {
    /// The name of the account.
    person: String,
    now: Now,
    /// The other songs have a plain line and no beat.
    #[serde(default)]
    loud: Vec<Loud>,
    #[serde(default)]
    lyrics: Vec<Words>,
    albums: Vec<Record>,
    playlists: Vec<List>,
    /// The library from the top, by id.
    library: Vec<String>,
    tiles: Vec<String>,
    shelves: Vec<Shelf>,
    queue: Vec<Place>,
}

/// What the lab shows instead of its own data.
#[derive(Debug)]
pub struct Content {
    of: Catalogue,
    folder: PathBuf,
}

fn color([r, g, b]: [u8; 3]) -> Option<RgbColor> {
    Some(RgbColor::new(r, g, b))
}

fn images(file: &str) -> ImageSet {
    ImageSet::from_vec(
        [64, 300, 640].map(|px| Image::new(format!("content://{file}/{px}"), Some(px), Some(px))).to_vec(),
    )
}

impl Content {
    pub fn read(folder: &Path) -> Result<Self, String> {
        let path = folder.join("content.json");
        let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let of: Catalogue = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        let it = Self { of, folder: folder.into() };
        it.check()?;
        Ok(it)
    }

    /// Everything that is named is there, so that no picture shows a hole.
    fn check(&self) -> Result<(), String> {
        let of = &self.of;
        let lists = of.playlists.iter().flat_map(|l| &l.songs);
        let extra = of.loud.iter().map(|l| &l.song).chain(of.lyrics.iter().map(|l| &l.song));
        for (album, at) in lists.chain(&of.queue).chain(extra).chain([&of.now.song]) {
            let found = self.album(album).is_some_and(|a| a.songs.len() > *at);
            found.then_some(()).ok_or_else(|| format!("no song {at} in an album {album}"))?;
        }
        for id in
            of.library.iter().chain(&of.tiles).chain(of.shelves.iter().flat_map(|s| &s.items)).chain([&of.now.list])
        {
            self.card(id).ok_or_else(|| format!("nothing has the id {id}"))?;
        }
        for file in of.albums.iter().map(|a| &a.cover).chain(of.playlists.iter().map(|l| &l.cover)) {
            self.folder.join(file).is_file().then_some(()).ok_or_else(|| format!("no picture {file}"))?;
        }
        Ok(())
    }

    /// Another song plays: `album/3@21000`, the third after the first, from 21 seconds on.
    pub fn play(&mut self, text: &str) -> Result<(), String> {
        let parts = text.split_once('@').and_then(|(song, ms)| Some((song.rsplit_once('/')?, ms.parse().ok()?)));
        let ((album, at), ms) = parts.ok_or("--play is written album/3@21000")?;
        self.of.now.song = (album.into(), at.parse().map_err(|_| "--play is written album/3@21000")?);
        self.of.now.at_ms = ms;
        self.check()
    }

    fn uri((album, at): &Place) -> Uri {
        Uri::track(&format!("{album}-{at}"))
    }

    fn row(at: usize) -> Arc<str> {
        format!("row-{at}").into()
    }

    fn album(&self, id: &str) -> Option<&Record> {
        self.of.albums.iter().find(|a| a.id == id)
    }

    fn list(&self, id: &str) -> Option<&List> {
        self.of.playlists.iter().find(|l| l.id == id)
    }

    fn artist(name: &str) -> ArtistRef {
        ArtistRef { uri: Uri::artist(&name.to_lowercase().replace(' ', "")), name: name.into() }
    }

    fn song(&self, album: &Record, at: usize) -> Track {
        let song = &album.songs[at];
        let artists = if song.artists.is_empty() { std::slice::from_ref(&album.artist) } else { &song.artists[..] };
        Track {
            uri: Self::uri(&(album.id.clone(), at)),
            name: song.name.as_str().into(),
            artists: artists.iter().map(|a| Self::artist(a)).collect(),
            album: Some(AlbumRef { uri: Uri::album(&album.id), name: album.name.as_str().into() }),
            duration_ms: song.ms,
            images: images(&album.cover),
            color: color(album.color),
            playable: true,
            explicit: song.explicit,
            playcount: song.plays,
            track_number: at as u32 + 1,
            disc_number: 1,
            ..Track::default()
        }
    }

    fn at(&self, (album, at): &Place) -> Track {
        self.song(self.album(album).expect("checked before"), *at)
    }

    fn card(&self, id: &str) -> Option<EntityCard> {
        if let Some(a) = self.album(id) {
            return Some(EntityCard {
                uri: Uri::album(&a.id),
                kind: UriKind::Album,
                title: a.name.as_str().into(),
                subtitle: a.artist.as_str().into(),
                images: images(&a.cover),
                color: color(a.color),
                ..Default::default()
            });
        }
        self.list(id).map(|l| EntityCard {
            uri: Uri::playlist(&l.id),
            kind: UriKind::Playlist,
            title: l.name.as_str().into(),
            subtitle: self.of.person.as_str().into(),
            images: images(&l.cover),
            color: color(l.color),
            ..Default::default()
        })
    }

    fn cards(&self, ids: &[String]) -> Vec<EntityCard> {
        ids.iter().filter_map(|id| self.card(id)).collect()
    }

    fn owner(&self) -> PlaylistMember {
        PlaylistMember {
            username: "person".into(),
            display_name: self.of.person.as_str().into(),
            uri: Some(Uri::user("person")),
            ..Default::default()
        }
    }

    fn library(&self) -> Vec<LibraryItem> {
        let day = |i: usize| Some(Arc::from(format!("2026-12-{:02}T19:00:00Z", 28 - i.min(27))));
        let of = |(i, id): (usize, &String)| {
            let card = self.card(id)?;
            let album = self.album(id);
            Some(LibraryItem {
                uri: card.uri,
                kind: if album.is_some() { LibraryItemKind::Album } else { LibraryItemKind::Playlist },
                name: card.title,
                subtitle: album.map_or(self.of.person.as_str(), |a| &a.artist).into(),
                images: card.images,
                color: card.color,
                count: Some(album.map_or_else(|| self.list(id).map_or(0, |l| l.songs.len()), |a| a.songs.len()) as u64),
                added_at: day(i),
                played_at: day(i),
                year: album.and_then(|a| date(&a.date).year),
                release_kind: album.map(|_| ReleaseKind::Album),
                ..Default::default()
            })
        };
        self.of.library.iter().enumerate().filter_map(of).collect()
    }

    fn loud(&self, song: &Uri) -> Option<&Loud> {
        self.of.loud.iter().find(|l| Self::uri(&l.song) == *song)
    }

    /// The nods in a minute of the song that plays.
    pub fn beat(&self) -> Option<f64> {
        self.loud(&Self::uri(&self.of.now.song)).map(|l| l.beat)
    }

    pub fn position(&self) -> u64 {
        self.of.now.at_ms
    }

    pub fn shape(&self, song: &Uri) -> Option<Arc<[u8]>> {
        self.loud(song).map(|l| l.wave.shape().into())
    }

    pub fn playing(&self) -> Report {
        let song = self.at(&self.of.now.song);
        let list = self.card(&self.of.now.list).expect("checked before");
        let songs = self.list(&self.of.now.list).map_or(&[][..], |l| &l.songs);
        Report {
            duration_ms: song.duration_ms,
            playing: Some(Arc::new(Playing {
                item: PlaylistItemContent::Track(Box::new(song)),
                // The row of the list that plays, so that the list marks it.
                uid: Self::row(songs.iter().position(|s| *s == self.of.now.song).unwrap_or(usize::MAX)),
                kind: PlayingKind::Audio,
            })),
            context: Some(Context { uri: list.uri, name: list.title }),
            is_playing: true,
            position_ms: self.of.now.at_ms,
            speed: 1.0,
            volume: Some(0.74),
            allowed: Allowed {
                resume: true,
                pause: true,
                previous: true,
                next: true,
                seek: true,
                shuffle: true,
                smart_shuffle: true,
                repeat_context: true,
                repeat_track: true,
                speed: false,
                queue: true,
            },
            ..Report::default()
        }
    }

    pub fn queue(&self) -> Queue {
        let row = |(i, at)| QueueRow {
            queued_by: None,
            uid: format!("queue-{i}").into(),
            item: PlaylistItemContent::Track(Box::new(self.at(at))),
            source: QueueSource::Context,
        };
        Queue { upcoming: self.of.queue.iter().enumerate().map(row).collect(), ..Default::default() }
    }

    fn home(&self) -> HomePage {
        let section = |kind: &str, title: &str, ids: &[String]| {
            let items = self.cards(ids);
            HomeSection {
                section_type: kind.into(),
                uri: Uri::from_api(&format!("spotify:section:{}", title.to_lowercase().replace(' ', "-"))),
                title: title.into(),
                total_count: Some(items.len() as u64),
                items,
                ..Default::default()
            }
        };
        let chip = |id: &str, label: &str| HomeChip { id: id.into(), label: label.into(), children: Vec::new() };
        HomePage {
            greeting: "Good evening".into(),
            chips: vec![
                chip("music-chip", "Music"),
                chip("podcasts-chip", "Podcasts"),
                chip("audiobooks-chip", "Audiobooks"),
            ],
            sections: std::iter::once(section("HomeShortsSectionData", "", &self.of.tiles))
                .chain(self.of.shelves.iter().map(|s| section("HomeGenericSectionData", &s.title, &s.items)))
                .collect(),
        }
    }

    /// A question about something that the folder does not have fails, so that nothing made up gets into the picture.
    pub fn answer(&self, query: &Query) -> Result<Answer, Failure> {
        let rows = query.page();
        Ok(match query {
            Query::Account => Answer::Account(AccountProfile {
                uri: Uri::user("person"),
                username: "person".into(),
                display_name: self.of.person.as_str().into(),
                account_id: None,
                product: Some("premium".into()),
                country: Some("SE".into()),
                images: ImageSet::default(),
                color: None,
            }),
            Query::Home(_) => Answer::Home(self.home()),
            Query::Playlist(uri, from) => {
                let list = self.list(uri.id()).ok_or(Failure::NotFound)?;
                let songs: Vec<Track> = list.songs.iter().map(|at| self.at(at)).collect();
                let item = |(i, song): (usize, &Track)| PlaylistItem {
                    uid: Self::row(i),
                    added_at: Some(format!("2026-{:02}-{:02}T18:30:00Z", 11 - i % 3, 28 - i % 28).into()),
                    added_by: Some(self.owner()),
                    content: PlaylistItemContent::Track(Box::new(song.clone())),
                    mix: Default::default(),
                };
                Answer::Playlist(Box::new(Playlist {
                    uri: uri.clone(),
                    name: list.name.as_str().into(),
                    description: list.description.as_str().into(),
                    owner: self.owner(),
                    images: images(&list.cover),
                    color: color(list.color),
                    items: songs.iter().enumerate().skip(*from).take(rows).map(item).collect(),
                    total_count: songs.len() as u64,
                    total_duration_ms: songs.iter().map(|s| s.duration_ms).sum(),
                    public: Some(false),
                    ..Default::default()
                }))
            }
            Query::Album(uri, from) => {
                let a = self.album(uri.id()).ok_or(Failure::NotFound)?;
                let songs: Vec<Track> = (0..a.songs.len()).map(|i| self.song(a, i)).collect();
                let album = Album {
                    uri: uri.clone(),
                    name: a.name.as_str().into(),
                    artists: vec![Self::artist(&a.artist)].into(),
                    release_kind: ReleaseKind::Album,
                    release_date: date(&a.date),
                    images: images(&a.cover),
                    color: color(a.color),
                    total_tracks: songs.len() as u64,
                    total_duration_ms: songs.iter().map(|s| s.duration_ms).sum(),
                    tracks: songs.into_iter().skip(*from).take(rows).collect(),
                    copyrights: a.copyright.iter().map(|c| Arc::from(c.as_str())).collect(),
                    saved: Some(true),
                    ..Default::default()
                };
                // An artist without a picture of their own has the cover of an album.
                let artist_image = images(&a.cover);
                Answer::AlbumPage(Box::new(gravify_state::music::AlbumPage {
                    album,
                    artist_image,
                    ..Default::default()
                }))
            }
            Query::Library(_, from) => {
                let all = self.library();
                Answer::Library(LibraryPage {
                    total_count: all.len() as u64,
                    items: all.into_iter().skip(*from).take(rows).collect(),
                    available_filters: ["Playlists", "Albums"].map(Arc::from).to_vec(),
                    next_cursor: None,
                })
            }
            Query::Track(uri) => {
                let (album, at) = uri.id().rsplit_once('-').ok_or(Failure::NotFound)?;
                let (album, at) = (self.album(album), at.parse::<usize>().unwrap_or(usize::MAX));
                let album = album.filter(|a| at < a.songs.len()).ok_or(Failure::NotFound)?;
                Answer::Track(Box::new(self.song(album, at)))
            }
            Query::NowPlaying(_) => Answer::NowPlaying(Box::default()),
            Query::Canvas(_) => Answer::Canvas(None),
            Query::Shape(song) => Answer::Shape(self.shape(song)),
            Query::Lyrics(song) => {
                let found = self.of.lyrics.iter().find(|l| Self::uri(&l.song) == *song).ok_or(Failure::NotFound)?;
                Answer::Lyrics(Lyrics {
                    alternatives: vec![LyricsAlternative {
                        language: found.other.as_str().into(),
                        lines: found.lines.iter().map(|(_, _, other)| Arc::from(other.as_str())).collect(),
                    }],
                    sync_type: LyricsSyncType::LineSynced,
                    lines: found
                        .lines
                        .iter()
                        .map(|(start_ms, words, _)| LyricLine {
                            start_ms: *start_ms,
                            end_ms: None,
                            words: words.as_str().into(),
                            transliterated_words: None,
                            syllables: Vec::new(),
                        })
                        .collect(),
                    language: Some(found.language.as_str().into()),
                    ..Default::default()
                })
            }
            Query::Shades(_) => Answer::Shades(None),
            Query::Saved(uris) => Answer::Saved(uris.iter().map(|u| (u.clone(), true)).collect()),
            Query::Tint(url) => {
                let file = url.strip_prefix("content://").and_then(|u| u.rsplit_once('/')).map_or("", |(file, _)| file);
                let albums = self.of.albums.iter().map(|a| (&a.cover, a.color));
                let mut all = albums.chain(self.of.playlists.iter().map(|l| (&l.cover, l.color)));
                Answer::Tint(all.find(|(cover, _)| *cover == file).and_then(|(_, c)| color(c)))
            }
            _ => return Err(Failure::NotFound),
        })
    }

    /// The covers of the folder in the sizes that are asked for. `read` keeps the ones it has opened.
    pub fn picture(&self, read: &mut HashMap<String, image::RgbaImage>, request: PictureRequest) -> PictureAnswer {
        let file =
            request.url.strip_prefix("content://").and_then(|u| u.rsplit_once('/')).map(|(file, _)| file.to_owned());
        let (width, height) = request.px;
        let picture = file.filter(|_| width > 0 && height > 0).and_then(|file| {
            if !read.contains_key(&file) {
                let opened = image::open(self.folder.join(&file)).ok()?;
                read.insert(file.clone(), opened.to_rgba8());
            }
            let whole = &read[&file];
            // The middle of it, in the form that is asked for.
            let by = (whole.width() as f32 / width as f32).min(whole.height() as f32 / height as f32);
            let (w, h) = ((width as f32 * by) as u32, (height as f32 * by) as u32);
            let part = image::imageops::crop_imm(whole, (whole.width() - w) / 2, (whole.height() - h) / 2, w, h);
            let small = image::imageops::resize(&*part, width, height, FilterType::Lanczos3);
            Some(Picture::new(width, height, small.into_raw()))
        });
        PictureAnswer { request, picture }
    }
}

fn date(iso: &str) -> ReleaseDate {
    let mut parts = iso.split('-');
    let (year, mut part) = (parts.next().and_then(|p| p.parse().ok()), || parts.next().and_then(|p| p.parse().ok()));
    let (month, day) = (part(), part());
    ReleaseDate { year, month, day, iso: Some(iso.into()) }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const SMALL: &str = r#"{"person":"Guest","now":{"song":["a",1],"list":"l","at_ms":5000},"loud":[{"song":["a",1],"beat":125,
        "wave":{"sample_rate":44100,"sample_window_ms":100,"lows":[1,9],"mids":[1,9],"highs":[1,9]}}],
        "albums":[{"id":"a","name":"Album","artist":"Artist","date":"2012-11-07","cover":"a.png","color":[1,2,3],
        "songs":[{"name":"One","ms":1000},{"name":"Two","ms":200000}]}],
        "playlists":[{"id":"l","name":"List","cover":"a.png","color":[1,2,3],"songs":[["a",0]]}],
        "library":["l","a"],"tiles":["a"],"shelves":[{"title":"Albums","items":["a"]}],"queue":[["a",0]]}"#;

    pub(crate) fn write(folder: &Path) {
        std::fs::write(folder.join("content.json"), SMALL).unwrap();
        image::RgbaImage::from_pixel(8, 8, image::Rgba([10, 20, 30, 255])).save(folder.join("a.png")).unwrap();
    }

    #[test]
    fn a_folder_gives_its_songs_and_covers_and_nothing_else() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("content.json"), SMALL).unwrap();
        assert!(Content::read(folder.path()).unwrap_err().contains("a.png"), "a cover that is missing is said");
        write(folder.path());
        let mut it = Content::read(folder.path()).unwrap();
        assert_eq!((it.playing().duration_ms, it.beat()), (200_000, Some(125.)));
        let Ok(Answer::AlbumPage(page)) = it.answer(&Query::Album(Uri::album("a"), 0)) else { panic!() };
        assert_eq!((page.album.release_date.month, page.album.tracks.len()), (Some(11), 2));
        let Ok(Answer::Playlist(list)) = it.answer(&Query::Playlist(Uri::playlist("l"), 0)) else { panic!() };
        it.play("a/0@400").unwrap();
        assert_eq!(it.playing().playing.unwrap().uid, list.items[0].uid, "the row of the song that plays is marked");
        it.play("a/1@5000").unwrap();
        assert!(it.answer(&Query::Album(Uri::album("b"), 0)).is_err());
        assert!(it.answer(&Query::Lyrics(Uri::track("a-1"))).is_err());
        let url = it.at(&("a".into(), 1)).images.sources[0].url.clone();
        let answer = it.picture(&mut HashMap::new(), PictureRequest { url, px: (4, 2), high: false });
        assert_eq!(answer.picture.unwrap().rgba[..4], [10, 20, 30, 255]);
        assert!(it.play("a/2@0").is_err());
        it.play("a/0@400").unwrap();
        assert_eq!((it.playing().duration_ms, it.playing().position_ms, it.beat()), (1000, 400, None));
    }
}
