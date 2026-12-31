//! Invented music catalogue for README screenshots and demo captures.
//! Every artist, album, playlist, track, listener, lyric line, and cover is fictional.

use crate::covers;
use gravify_model::*;
use gravify_state::player::{Allowed, Context, Playing};
use gravify_state::{Answer, PlayingKind, Query, Report};
use std::sync::Arc;

struct ArtistSpec {
    id: &'static str,
    name: &'static str,
    palette: usize,
    listeners: u64,
    followers: u64,
    bio: &'static str,
}

struct AlbumSpec {
    id: &'static str,
    title: &'static str,
    artist_idx: usize,
    year: u32,
    palette: usize,
    motif: &'static str,
    label: &'static str,
    tracks: &'static [&'static str],
}

struct PlaylistSpec {
    id: &'static str,
    title: &'static str,
    description: &'static str,
    owner: &'static str,
    palette: usize,
    motif: &'static str,
    followers: u64,
    track_count: usize,
}

const ARTISTS: &[ArtistSpec] = &[
    ArtistSpec {
        id: "glassharbor",
        name: "The Glass Harbor",
        palette: 0,
        listeners: 1_842_310,
        followers: 428_900,
        bio: "Four-piece coastal indie band recording tape demos in a converted boathouse.",
    },
    ArtistSpec {
        id: "soravance",
        name: "Sora Vance",
        palette: 1,
        listeners: 964_500,
        followers: 215_400,
        bio: "Producer and vocalist pairing warm analog synths with stripped-back acoustic sketches.",
    },
    ArtistSpec {
        id: "marensol",
        name: "Maren Sol",
        palette: 2,
        listeners: 1_215_800,
        followers: 312_040,
        bio: "Songwriter and cellist writing quiet arrangements for rainy afternoons.",
    },
    ArtistSpec {
        id: "northboundtrio",
        name: "Northbound Trio",
        palette: 3,
        listeners: 618_220,
        followers: 144_710,
        bio: "Upright bass, brushed drums, and Fender Rhodes recorded live in one room.",
    },
    ArtistSpec {
        id: "lindenrow",
        name: "Linden Row",
        palette: 4,
        listeners: 2_310_400,
        followers: 589_200,
        bio: "Guitar-driven dream pop shaped by late-night train rides and cassette loops.",
    },
    ArtistSpec {
        id: "borealecho",
        name: "Boreal Echo",
        palette: 5,
        listeners: 785_190,
        followers: 198_300,
        bio: "Ambient electronic duo blending field recordings with modular percussion.",
    },
    ArtistSpec {
        id: "hanamori",
        name: "Hana Mori",
        palette: 6,
        listeners: 1_490_600,
        followers: 376_500,
        bio: "Pianist and composer writing nocturnal miniatures and film cues.",
    },
    ArtistSpec {
        id: "kaitotides",
        name: "Kaito & The Tides",
        palette: 7,
        listeners: 892_040,
        followers: 204_880,
        bio: "Surf-inflected folk outfit known for bright twin-guitar harmonies.",
    },
    ArtistSpec {
        id: "velvetrelay",
        name: "Velvet Relay",
        palette: 8,
        listeners: 1_128_900,
        followers: 267_100,
        bio: "Mid-tempo synth pop trio built around vintage drum machines and basslines.",
    },
    ArtistSpec {
        id: "staticmeadow",
        name: "Static Meadow",
        palette: 9,
        listeners: 534_770,
        followers: 118_950,
        bio: "Shoegaze quartet layering chime guitars over patient rhythmic grooves.",
    },
];

const ALBUMS: &[AlbumSpec] = &[
    AlbumSpec {
        id: "showcase",
        title: "Harbor at Dusk",
        artist_idx: 0,
        year: 2025,
        palette: 0,
        motif: "horizon",
        label: "North Pier Records",
        tracks: &[
            "Lanterns Low",
            "Salt Air & Sodium Light",
            "Last Ferry North",
            "Glass Overpass",
            "Low Tide Almanac",
            "Silver Canal",
            "Harbor Fog (Interlude)",
            "Night Watch",
            "Paper Boat Signals",
            "Window Seat Home",
            "Quiet Anchorage",
        ],
    },
    AlbumSpec {
        id: "satellites",
        title: "Paper Satellites",
        artist_idx: 1,
        year: 2024,
        palette: 1,
        motif: "orbit",
        label: "Amberline Audio",
        tracks: &[
            "Paper Satellites",
            "Amber Courtyard",
            "Warm Tape Loop",
            "Shortwave Drift",
            "Distant Crossing",
            "Signal at 2 AM",
            "Copper Skylight",
            "Folded Maps",
            "Static & Gold",
            "Last Broadcast",
        ],
    },
    AlbumSpec {
        id: "cedar",
        title: "Rain on Cedar",
        artist_idx: 2,
        year: 2026,
        palette: 2,
        motif: "aurora",
        label: "Pine & Wire",
        tracks: &[
            "Rain on Cedar",
            "Cedar Smoke",
            "Greenhouse Steps",
            "October Postcard",
            "Moss & Wire",
            "Quiet Clearing",
            "Woodstove Ember",
            "Pinecone Waltz",
            "First Frost",
        ],
    },
    AlbumSpec {
        id: "lasttram",
        title: "After the Last Tram",
        artist_idx: 3,
        year: 2023,
        palette: 3,
        motif: "crescent",
        label: "Cornerstone Trio",
        tracks: &[
            "Midnight Platform",
            "Yellow Streetlamp",
            "Half-Lit Corridor",
            "Brushed Snare",
            "Turnstile Echo",
            "Empty Carriage",
            "Rain on Cobblestone",
            "Third Stop South",
            "Velvet Booth",
            "Closing Time",
        ],
    },
    AlbumSpec {
        id: "copperlight",
        title: "Copper Light",
        artist_idx: 4,
        year: 2025,
        palette: 4,
        motif: "bauhaus",
        label: "Redbrick Sound",
        tracks: &[
            "Copper Window",
            "Brickyard Dusk",
            "Slow Train to Harbor",
            "Sunlit Alley",
            "Wire Fence Haze",
            "Red Signal",
            "Long Shadow",
            "Rooftop Aerial",
            "Warm Asphalt",
            "Daybreak Return",
        ],
    },
    AlbumSpec {
        id: "wintersignal",
        title: "Winter Signal",
        artist_idx: 5,
        year: 2024,
        palette: 5,
        motif: "waves",
        label: "Subzero Tapes",
        tracks: &[
            "Boreal Drift",
            "Static in the Pines",
            "Frostline",
            "Glass Compass",
            "North Wind Relay",
            "Clear Horizon",
            "Pale Meridian",
            "Snowfall Loop",
        ],
    },
    AlbumSpec {
        id: "sunlitglass",
        title: "Sunlit Glass",
        artist_idx: 6,
        year: 2026,
        palette: 6,
        motif: "prism",
        label: "Koto House",
        tracks: &[
            "Sunlit Glass",
            "Morning Kettle",
            "Garden Bell",
            "Paper Screen",
            "Tide Pool Study",
            "Blue Porcelain",
            "Afternoon Rain",
            "Wind Chime No. 4",
            "Still Water",
            "Evening Lamp",
        ],
    },
    AlbumSpec {
        id: "lowtidetape",
        title: "Low Tide Tape",
        artist_idx: 7,
        year: 2022,
        palette: 7,
        motif: "vinyl",
        label: "Driftwood Press",
        tracks: &[
            "Boardwalk Hum",
            "Saltwater Radio",
            "Seawall Steps",
            "Harbor Breeze",
            "Sunbleached Reel",
            "Cove Lantern",
            "Pelican Point",
            "Late August",
            "Tide Chart",
            "Lighthouse Fade",
        ],
    },
];

const PLAYLISTS: &[PlaylistSpec] = &[
    PlaylistSpec {
        id: "showcase",
        title: "Late Night Commute",
        description: "Rain on the glass, warm synths, and quiet guitars for the ride home.",
        owner: "Nora Lind",
        palette: 8,
        motif: "orbit",
        followers: 12_480,
        track_count: 38,
    },
    PlaylistSpec {
        id: "focus",
        title: "Quiet Focus",
        description: "Steady instrumentals and soft piano for long work sessions.",
        owner: "Nora Lind",
        palette: 2,
        motif: "aurora",
        followers: 8_910,
        track_count: 26,
    },
    PlaylistSpec {
        id: "sunday",
        title: "Sunday Morning Coffee",
        description: "Acoustic sketches, brushed drums, and slow tempos.",
        owner: "Nora Lind",
        palette: 7,
        motif: "bauhaus",
        followers: 6_340,
        track_count: 30,
    },
    PlaylistSpec {
        id: "analog",
        title: "Analog Drift",
        description: "Tape loops, modular pads, and late-hour electronic sets.",
        owner: "Nora Lind",
        palette: 3,
        motif: "prism",
        followers: 14_220,
        track_count: 42,
    },
    PlaylistSpec {
        id: "rainy",
        title: "Rainy Window",
        description: "Muted strings, cello, and warm lo-fi acoustics.",
        owner: "Nora Lind",
        palette: 5,
        motif: "vinyl",
        followers: 9_850,
        track_count: 24,
    },
    PlaylistSpec {
        id: "trails",
        title: "Northern Trails",
        description: "Open-road folk and coastal indie for weekend drives.",
        owner: "Nora Lind",
        palette: 10,
        motif: "waves",
        followers: 5_190,
        track_count: 34,
    },
    PlaylistSpec {
        id: "evening",
        title: "Evening Instruments",
        description: "Upright bass, acoustic guitar, and unhurried jazz.",
        owner: "Nora Lind",
        palette: 4,
        motif: "crescent",
        followers: 4_720,
        track_count: 22,
    },
    PlaylistSpec {
        id: "drive",
        title: "Weekend Drive",
        description: "Bright guitars and steady rhythms for clear highways.",
        owner: "Nora Lind",
        palette: 1,
        motif: "horizon",
        followers: 11_050,
        track_count: 40,
    },
];

/// Invented synced lyrics for "Lanterns Low" (no real song lyrics).
const LYRIC_LINES: &[(u64, &str, &str)] = &[
    (4_000, "Harbor lights along the wooden pier", "Lichter am Hafen entlang dem Holzsteg"),
    (9_200, "Rain drops steady on the ferry glass", "Regen fällt ruhig auf das Fährglas"),
    (14_600, "Every window holds a quiet glow", "Jedes Fenster hält ein stilles Leuchten"),
    (20_100, "Watching silver ripples drift and pass", "Silberne Wellen ziehen langsam vorbei"),
    (25_800, "Paper tickets folded in my coat", "Papiertickets gefaltet in meinem Mantel"),
    (31_200, "Distant bells across the evening bay", "Ferne Glocken über der Abendbucht"),
    (36_500, "Keep the lantern burning by the shore", "Lass die Laterne am Ufer weiter brennen"),
    (42_100, "Guiding every late train on its way", "Sie führt jeden späten Zug auf seinem Weg"),
    (47_800, "Sodium reflections on the stone", "Natriumlicht spiegelt sich auf dem Stein"),
    (53_400, "Footsteps echo down the empty quay", "Schritte hallen über den leeren Kai"),
    (59_000, "All the noise has settled for the night", "All der Lärm hat sich zur Nacht gelegt"),
    (64_600, "Nothing left between the sky and sea", "Nichts mehr zwischen Himmel und Meer"),
    (70_200, "Keep the lantern burning by the shore", "Lass die Laterne am Ufer weiter brennen"),
    (75_900, "Until the morning ferry clears the fog", "Bis die Morgenfähre den Nebel teilt"),
];

pub fn lyrics_translations() -> Vec<Arc<str>> {
    LYRIC_LINES.iter().map(|(_, _, tr)| Arc::from(*tr)).collect()
}

fn cover_set(kind: &str, palette: usize, seed: &str, wide: bool) -> ImageSet {
    let source = |px: u32| {
        Image::new(
            format!("showcase://{kind}/{palette}/{seed}/{px}"),
            Some(if wide { px * 16 / 9 } else { px }),
            Some(px),
        )
    };
    ImageSet::from_vec([64, 300, 640].map(source).to_vec())
}

fn artist_ref(idx: usize) -> ArtistRef {
    let a = &ARTISTS[idx % ARTISTS.len()];
    ArtistRef { uri: Uri::artist(a.id), name: a.name.into() }
}

pub fn album_track(album_idx: usize, track_idx: usize) -> Track {
    let alb = &ALBUMS[album_idx % ALBUMS.len()];
    let name = alb.tracks[track_idx % alb.tracks.len()];
    let mut artists = vec![artist_ref(alb.artist_idx)];
    if (album_idx + track_idx).is_multiple_of(5) {
        artists.push(artist_ref((alb.artist_idx + 2) % ARTISTS.len()));
    }
    let duration_ms = 178_000 + ((album_idx * 29 + track_idx * 17) % 115) as u64 * 1_000;
    Track {
        uri: Uri::track(&format!("sc_{}_{}", alb.id, track_idx)),
        name: name.into(),
        artists: artists.into(),
        album: Some(AlbumRef { uri: Uri::album(alb.id), name: alb.title.into() }),
        duration_ms,
        images: cover_set(alb.motif, alb.palette, alb.id, false),
        color: Some(covers::palette_for(alb.palette).dominant()),
        incomplete: false,
        playable: true,
        explicit_disabled: false,
        explicit: false,
        has_video: false,
        is_video: false,
        track_number: track_idx as u32 + 1,
        disc_number: 1,
        playcount: Some(1_240_000 + ((album_idx * 13 + track_idx * 7) as u64 * 319_421) % 24_000_000),
        added_at: Some(
            format!("2026-{:02}-{:02}T18:30:00Z", 1 + (track_idx % 11), 1 + ((album_idx * 3 + track_idx) % 27)).into(),
        ),
    }
}

fn playlist_tracks(pl: &PlaylistSpec, offset: usize, count: usize) -> Vec<Track> {
    let total = pl.track_count;
    (offset..total.min(offset + count))
        .map(|i| {
            let alb_idx = (pl.palette + i) % ALBUMS.len();
            let trk_idx = (i / ALBUMS.len() + pl.palette) % ALBUMS[alb_idx].tracks.len();
            let mut t = album_track(alb_idx, trk_idx);
            t.track_number = i as u32 + 1;
            t
        })
        .collect()
}

fn playlist_card(pl: &PlaylistSpec) -> EntityCard {
    EntityCard {
        uri: Uri::playlist(pl.id),
        kind: UriKind::Playlist,
        title: pl.title.into(),
        subtitle: pl.description.into(),
        images: cover_set(pl.motif, pl.palette, pl.id, false),
        color: Some(covers::palette_for(pl.palette).dominant()),
        round: false,
        ..Default::default()
    }
}

fn album_card(alb: &AlbumSpec) -> EntityCard {
    let artist = &ARTISTS[alb.artist_idx];
    EntityCard {
        uri: Uri::album(alb.id),
        kind: UriKind::Album,
        title: alb.title.into(),
        subtitle: artist.name.into(),
        images: cover_set(alb.motif, alb.palette, alb.id, false),
        color: Some(covers::palette_for(alb.palette).dominant()),
        round: false,
        ..Default::default()
    }
}

fn artist_card(a: &ArtistSpec) -> EntityCard {
    EntityCard {
        uri: Uri::artist(a.id),
        kind: UriKind::Artist,
        title: a.name.into(),
        subtitle: "Artist".into(),
        images: cover_set("portrait", a.palette, a.id, false),
        color: Some(covers::palette_for(a.palette).dominant()),
        round: true,
        ..Default::default()
    }
}

fn album_summary(alb: &AlbumSpec) -> AlbumSummary {
    AlbumSummary {
        uri: Uri::album(alb.id),
        name: alb.title.into(),
        artists: vec![artist_ref(alb.artist_idx)].into(),
        release_kind: ReleaseKind::Album,
        release_date: ReleaseDate {
            year: Some(alb.year),
            month: Some(4),
            day: Some(18),
            iso: Some(format!("{}-04-18", alb.year).into()),
        },
        images: cover_set(alb.motif, alb.palette, alb.id, false),
        color: Some(covers::palette_for(alb.palette).dominant()),
        track_count: Some(alb.tracks.len() as u64),
    }
}

fn owner_member(name: &str) -> PlaylistMember {
    PlaylistMember {
        username: "nora".into(),
        display_name: name.into(),
        uri: Some(Uri::user("nora")),
        images: cover_set("portrait", 6, "nora", false),
    }
}

fn library_items() -> Vec<LibraryItem> {
    let mut items = Vec::new();
    items.push(LibraryItem {
        uri: Uri::liked_songs(),
        kind: LibraryItemKind::LikedSongs,
        name: "Liked Songs".into(),
        subtitle: "Playlist".into(),
        pinned: true,
        folder_depth: 0,
        count: Some(148),
        added_at: Some("2026-11-12T10:00:00Z".into()),
        played_at: Some("2026-12-28T20:15:00Z".into()),
        ..Default::default()
    });
    for (i, pl) in PLAYLISTS.iter().enumerate() {
        items.push(LibraryItem {
            uri: Uri::playlist(pl.id),
            kind: LibraryItemKind::Playlist,
            name: pl.title.into(),
            subtitle: pl.owner.into(),
            images: cover_set(pl.motif, pl.palette, pl.id, false),
            color: Some(covers::palette_for(pl.palette).dominant()),
            pinned: i == 0,
            folder_depth: 0,
            count: Some(pl.track_count as u64),
            added_at: Some(format!("2026-{:02}-05T10:00:00Z", 12 - (i % 10)).into()),
            played_at: Some(format!("2026-12-{:02}T19:00:00Z", 28 - i).into()),
            ..Default::default()
        });
    }
    for (i, alb) in ALBUMS.iter().take(5).enumerate() {
        items.push(LibraryItem {
            uri: Uri::album(alb.id),
            kind: LibraryItemKind::Album,
            name: alb.title.into(),
            subtitle: ARTISTS[alb.artist_idx].name.into(),
            images: cover_set(alb.motif, alb.palette, alb.id, false),
            color: Some(covers::palette_for(alb.palette).dominant()),
            pinned: false,
            folder_depth: 0,
            count: Some(alb.tracks.len() as u64),
            added_at: Some(format!("2026-{:02}-14T12:00:00Z", 10 - i).into()),
            played_at: Some(format!("2026-12-{:02}T14:00:00Z", 20 - i).into()),
            year: Some(alb.year),
            release_kind: Some(ReleaseKind::Album),
            owner: Default::default(),
            incomplete: false,
        });
    }
    for (i, art) in ARTISTS.iter().take(4).enumerate() {
        items.push(LibraryItem {
            uri: Uri::artist(art.id),
            kind: LibraryItemKind::Artist,
            name: art.name.into(),
            subtitle: "".into(),
            images: cover_set("portrait", art.palette, art.id, false),
            color: Some(covers::palette_for(art.palette).dominant()),
            count: None,
            added_at: Some(format!("2025-{:02}-08T10:00:00Z", 11 - i).into()),
            played_at: Some(format!("2026-12-{:02}T11:00:00Z", 15 - i).into()),
            ..Default::default()
        });
    }
    // Liked Songs and the first playlist are pinned. Below them the kinds take turns.
    let rest = items.split_off(2);
    let of = |kind| rest.iter().filter(move |i| i.kind == kind).cloned();
    let (mut playlists, mut albums) = (of(LibraryItemKind::Playlist), of(LibraryItemKind::Album));
    let mut artists = of(LibraryItemKind::Artist).skip(1);
    for _ in 0..rest.len() {
        items.extend(playlists.next());
        items.extend(albums.next());
        items.extend(playlists.next());
        items.extend(artists.next());
    }
    items
}

pub fn playing() -> Report {
    let song = album_track(0, 0);
    Report {
        duration_ms: song.duration_ms,
        playing: Some(Arc::new(Playing {
            item: PlaylistItemContent::Track(Box::new(song)),
            uid: "sc-now".into(),
            kind: PlayingKind::Audio,
        })),
        context: Some(Context { uri: Uri::playlist("showcase"), name: "Late Night Commute".into() }),
        is_playing: true,
        position_ms: 38_000,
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

pub fn queue() -> gravify_state::Queue {
    use gravify_state::{Queue, QueueRow, QueueSource};
    let upcoming = (1..14)
        .map(|i| QueueRow {
            queued_by: None,
            uid: format!("sc-q-{i}").into(),
            item: PlaylistItemContent::Track(Box::new(album_track(i % ALBUMS.len(), i % 6))),
            source: if i <= 2 { QueueSource::User } else { QueueSource::Context },
        })
        .collect();
    let history = (0..6)
        .map(|i| QueueRow {
            queued_by: None,
            uid: format!("sc-h-{i}").into(),
            item: PlaylistItemContent::Track(Box::new(album_track((i + 3) % ALBUMS.len(), i % 5))),
            source: QueueSource::Context,
        })
        .collect();
    Queue { upcoming, history: Some(history), ..Default::default() }
}

fn section(kind: &str, title: &str, items: Vec<EntityCard>) -> HomeSection {
    HomeSection {
        section_type: kind.into(),
        uri: Uri::from_api(&format!("spotify:section:{}", title.to_lowercase().replace(' ', "-"))),
        title: title.into(),
        total_count: Some(items.len() as u64),
        items,
        ..Default::default()
    }
}

fn home() -> HomePage {
    let chip = |id: &str, label: &str| HomeChip { id: id.into(), label: label.into(), children: Vec::new() };
    let tiles = [0, 3, 7, 5].map(|i| playlist_card(&PLAYLISTS[i])).into_iter();
    let tiles = tiles.zip([0, 5, 6, 1].map(|i| album_card(&ALBUMS[i]))).flat_map(|(a, b)| [a, b]).collect();
    HomePage {
        greeting: "Good evening".into(),
        chips: vec![
            chip("music-chip", "Music"),
            chip("podcasts-chip", "Podcasts"),
            chip("audiobooks-chip", "Audiobooks"),
        ],
        sections: vec![
            section("HomeShortsSectionData", "", tiles),
            section(
                "HomeGenericSectionData",
                "Albums for you",
                [2, 4, 7, 3, 0, 6, 1, 5].map(|i| album_card(&ALBUMS[i])).to_vec(),
            ),
            section(
                "HomeGenericSectionData",
                "Your playlists",
                [1, 2, 4, 6, 0, 3, 5, 7].map(|i| playlist_card(&PLAYLISTS[i])).to_vec(),
            ),
            section("HomeGenericSectionData", "Artists you may like", ARTISTS.iter().map(artist_card).collect()),
        ],
    }
}

pub fn answer(query: &Query) -> Answer {
    let rows = query.page();
    match query {
        Query::Account => Answer::Account(AccountProfile {
            uri: Uri::user("nora"),
            username: "nora".into(),
            display_name: "Nora Lind".into(),
            account_id: None,
            product: Some("premium".into()),
            country: Some("SE".into()),
            images: cover_set("portrait", 6, "nora", false),
            color: Some(covers::palette_for(6).dominant()),
        }),
        Query::Home(_) => Answer::Home(home()),
        Query::Playlist(uri, at) => {
            let pl = PLAYLISTS.iter().find(|p| p.id == uri.id()).unwrap_or(&PLAYLISTS[0]);
            let tracks = playlist_tracks(pl, *at, rows);
            let items = tracks
                .into_iter()
                .enumerate()
                .map(|(i, t)| PlaylistItem {
                    uid: format!("sc-pl-{:04}", at + i).into(),
                    added_at: t.added_at.clone(),
                    added_by: Some(owner_member(pl.owner)),
                    content: PlaylistItemContent::Track(Box::new(t)),
                    mix: Default::default(),
                })
                .collect();
            Answer::Playlist(Box::new(Playlist {
                uri: uri.clone(),
                name: pl.title.into(),
                description: pl.description.into(),
                owner: owner_member(pl.owner),
                images: cover_set(pl.motif, pl.palette, pl.id, false),
                color: Some(covers::palette_for(pl.palette).dominant()),
                items,
                total_count: pl.track_count as u64,
                total_duration_ms: pl.track_count as u64 * 224_000,
                followers: Some(pl.followers),
                public: Some(true),
                ..Default::default()
            }))
        }
        Query::Album(uri, at) => {
            let idx = ALBUMS.iter().position(|a| a.id == uri.id()).unwrap_or(0);
            let alb = &ALBUMS[idx];
            let total = alb.tracks.len();
            let songs: Vec<Track> = (*at..total.min(at + rows)).map(|i| album_track(idx, i)).collect();
            let total_duration_ms: u64 = (0..total).map(|i| album_track(idx, i).duration_ms).sum();
            let album = Album {
                uri: uri.clone(),
                name: alb.title.into(),
                artists: vec![artist_ref(alb.artist_idx)].into(),
                release_kind: ReleaseKind::Album,
                release_date: ReleaseDate {
                    year: Some(alb.year),
                    month: Some(4),
                    day: Some(18),
                    iso: Some(format!("{}-04-18", alb.year).into()),
                },
                images: cover_set(alb.motif, alb.palette, alb.id, false),
                color: Some(covers::palette_for(alb.palette).dominant()),
                tracks: songs,
                total_tracks: total as u64,
                total_duration_ms,
                label: Some(alb.label.into()),
                copyrights: vec![
                    format!("© {} {}", alb.year, alb.label).into(),
                    format!("℗ {} {}", alb.year, alb.label).into(),
                ],
                saved: Some(true),
                ..Default::default()
            };
            let artist = &ARTISTS[alb.artist_idx];
            let artist_image = cover_set("portrait", artist.palette, artist.id, false);
            let more = ALBUMS.iter().enumerate().filter(|(i, _)| *i != idx).map(|(_, a)| album_card(a)).collect();
            Answer::AlbumPage(Box::new(gravify_state::music::AlbumPage {
                album,
                more,
                artist_image,
                ..Default::default()
            }))
        }
        Query::Artist(uri) => {
            let idx = ARTISTS.iter().position(|a| a.id == uri.id()).unwrap_or(0);
            let spec = &ARTISTS[idx];
            let own_album = ALBUMS.iter().position(|a| a.artist_idx == idx).unwrap_or(0);
            let top_tracks: Vec<Track> =
                (0..5).map(|i| album_track(own_album, i % ALBUMS[own_album].tracks.len())).collect();
            let artist = Artist {
                uri: uri.clone(),
                name: spec.name.into(),
                verified: true,
                monthly_listeners: spec.listeners,
                followers: spec.followers,
                bio: spec.bio.into(),
                bio_links: Vec::new(),
                avatar: cover_set("portrait", spec.palette, spec.id, false),
                header_image: cover_set("banner", spec.palette, spec.id, true),
                gallery: vec![cover_set("banner", spec.palette, spec.id, true)],
                color: Some(covers::palette_for(spec.palette).dominant()),
                top_cities: vec![
                    ArtistCity { city: "Gothenburg".into(), country: "SE".into(), listeners: 84_200 },
                    ArtistCity { city: "Portland".into(), country: "US".into(), listeners: 61_500 },
                    ArtistCity { city: "Hamburg".into(), country: "DE".into(), listeners: 48_900 },
                ],
                top_tracks,
                latest_release: Some(album_summary(&ALBUMS[own_album])),
                popular_releases: ALBUMS.iter().take(6).map(album_summary).collect(),
                albums: ALBUMS.iter().take(4).map(album_summary).collect(),
                singles: ALBUMS.iter().skip(4).take(4).map(album_summary).collect(),
                appears_on: ALBUMS.iter().skip(2).take(4).map(album_card).collect(),
                featuring: PLAYLISTS.iter().take(4).map(playlist_card).collect(),
                related_artists: ARTISTS
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| *i != idx)
                    .map(|(_, a)| artist_card(a))
                    .collect(),
                saved: Some(true),
                ..Default::default()
            };
            Answer::ArtistDetails(Box::new(gravify_state::music::ArtistDetails { artist, ..Default::default() }))
        }
        Query::Library(_view, at) => {
            let all = library_items();
            Answer::Library(LibraryPage {
                total_count: all.len() as u64,
                items: all.into_iter().skip(*at).take(rows).collect(),
                available_filters: ["Playlists", "Albums", "Artists"].map(Arc::from).to_vec(),
                next_cursor: None,
            })
        }
        Query::Lyrics(_) => Answer::Lyrics(Lyrics {
            alternatives: vec![LyricsAlternative { language: "de".into(), lines: lyrics_translations() }],
            sync_type: LyricsSyncType::LineSynced,
            lines: LYRIC_LINES
                .iter()
                .map(|(start_ms, words, _)| LyricLine {
                    start_ms: *start_ms,
                    end_ms: None,
                    words: (*words).into(),
                    transliterated_words: None,
                    syllables: Vec::new(),
                })
                .collect(),
            provider: Some("North Pier Records".into()),
            provider_display_name: Some("North Pier Records".into()),
            language: Some("en".into()),
            ..Default::default()
        }),
        Query::Credits(_) => Answer::Credits(TrackCredits {
            groups: vec![
                CreditGroup {
                    name: "Performers".into(),
                    contributors: vec![CreditContributor {
                        name: "The Glass Harbor".into(),
                        role: "Main Artist".into(),
                        uri: Some(Uri::artist("glassharbor")),
                    }],
                },
                CreditGroup {
                    name: "Writing & Arrangement".into(),
                    contributors: vec![
                        CreditContributor { name: "Elin Holm".into(), role: "Composer, Lyricist".into(), uri: None },
                        CreditContributor { name: "Tomasz Krol".into(), role: "Arrangement".into(), uri: None },
                    ],
                },
                CreditGroup {
                    name: "Production".into(),
                    contributors: vec![CreditContributor {
                        name: "Sora Vance".into(),
                        role: "Producer".into(),
                        uri: Some(Uri::artist("soravance")),
                    }],
                },
            ],
            sources: vec!["North Pier Records".into()],
        }),
        Query::NowPlaying(_) => Answer::NowPlaying(Box::default()),
        Query::Canvas(_) => Answer::Canvas(None),
        Query::Shape(_) => Answer::Shape(None),
        Query::ArtistFacts(_) => Answer::ArtistFacts(crate::fake::artist_facts()),
        Query::Saved(uris) => Answer::Saved(
            uris.iter().enumerate().map(|(i, u)| (u.clone(), i % 2 == 0 || u.id() == "sc_showcase_0")).collect(),
        ),
        Query::Recommendations(..) => Answer::Tracks(Page {
            items: (0..5).map(|i| album_track((i + 2) % ALBUMS.len(), i % 4)).collect(),
            offset: 0,
            limit: 5,
            total: Some(5),
            next: None,
        }),
        Query::LikedSongs(at) => {
            let total = 48;
            let items = (*at..total.min(at + rows)).map(|i| album_track(i % ALBUMS.len(), i / ALBUMS.len())).collect();
            Answer::Tracks(Page {
                items,
                offset: *at as u64,
                limit: rows as u64,
                total: Some(total as u64),
                next: None,
            })
        }
        Query::Track(uri) => {
            let of = |i: usize| (0..ALBUMS[i].tracks.len()).map(move |n| album_track(i, n));
            let song = (0..ALBUMS.len()).flat_map(of).find(|t| t.uri == *uri);
            Answer::Track(Box::new(song.unwrap_or_else(|| album_track(0, 0))))
        }
        Query::Tint(url) => {
            let palette = url.split('/').nth(3).and_then(|n| n.parse().ok());
            Answer::Tint(palette.map(|n| covers::palette_for(n).dominant()))
        }
        // Nothing of this is on a page that is shown.
        other => crate::fake::answer(other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn showcase_catalogue_has_only_showcase_covers_and_invented_data() {
        let Answer::Home(home) = answer(&Query::Home(None)) else { panic!("expected home") };
        assert!(!home.sections.is_empty());
        for section in &home.sections {
            assert!(!section.items.is_empty());
            for item in &section.items {
                for img in item.images.sources.iter() {
                    assert!(img.url.starts_with("showcase://"), "unexpected cover url: {}", img.url);
                }
            }
        }
        let Answer::Lyrics(lyrics) = answer(&Query::Lyrics(Uri::track("sc_showcase_0"))) else {
            panic!("expected lyrics")
        };
        assert_eq!(lyrics.lines.len(), lyrics_translations().len());
        assert!(lyrics.lines.len() >= 10);
    }
}
