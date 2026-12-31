//! Songs on this PC, from the folder of the settings to the picture that is drawn. The files are made up.

use async_trait::async_trait;
use gravify_api::{ApiError, Transport, TransportRequest, TransportResponse};
use gravify_model::{LocalSongs, Uri};
use gravify_runtime::{Runtime, RuntimeConfig};
use gravify_state::{Effect, Event, PictureRequest};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Nobody;

#[async_trait]
impl Transport for Nobody {
    async fn send(&self, _: TransportRequest) -> Result<TransportResponse, ApiError> {
        panic!("nothing about a song on this PC is asked for on the network")
    }
}

fn png(color: [u8; 3]) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(64, 64, image::Rgb(color)).write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

/// A second of silence as MP3 with the tags as many programs write them: ID3v2.3, the title in Latin-1, the artist in
/// UTF-16, and a picture.
fn mp3(cover: &[u8]) -> Vec<u8> {
    let frame = |id: &str, body: &[u8]| [id.as_bytes(), &(body.len() as u32).to_be_bytes(), &[0, 0], body].concat();
    let artist: Vec<u8> = "\u{feff}£$, Fern".encode_utf16().flat_map(u16::to_le_bytes).collect();
    let tags = [
        frame("TIT2", b"\0GR\xdcN"),
        frame("TALB", b"\0Moss 1"),
        frame("TPE1", &[&[1][..], &artist].concat()),
        frame("APIC", &[b"\0image/png\0\x03\0", cover].concat()),
    ]
    .concat();
    let size = [21, 14, 7, 0].map(|shift| (tags.len() >> shift & 0x7f) as u8);
    let sound = [&[0xff, 0xfb, 0x90, 0][..], &[0; 413]].concat().repeat(39);
    [b"ID3\x03\0\0", &size[..], &tags, &sound].concat()
}

struct Lab {
    runtime: Runtime,
    song: Uri,
}

impl Lab {
    fn new(home: &Path, music: &Path) -> Self {
        let mut config = RuntimeConfig::custom(Arc::new(Nobody), false);
        config.settings_path = home.join("settings.json");
        config.pictures.cache_dir = home.join("cache");
        let runtime = Runtime::start(config, || {}).unwrap();
        runtime.update_settings(|s| {
            s.show_local_files = true;
            s.local_file_sources = vec![music.to_string_lossy().into()];
        });
        let song = Uri::parse("spotify:local:%C2%A3%24%2C+Fern:Moss+1:GR%C3%9CN:1").unwrap();
        Self { runtime, song }
    }

    /// Waits until the songs are as they should be. A copy that is not finished may be seen before.
    fn until(&self, what: &str, is: impl Fn(&LocalSongs) -> bool) -> Arc<LocalSongs> {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            match self.runtime.events.recv_timeout(end.saturating_duration_since(Instant::now())) {
                Ok(Event::LocalFiles(songs)) if is(&songs) => return songs,
                Ok(_) => {}
                Err(_) => panic!("never: {what}"),
            }
        }
    }

    fn cover(&self, songs: &LocalSongs) -> Arc<str> {
        let mut track = gravify_model::local::described(self.song.clone(), "");
        assert!(songs.fill(&mut track) && track.playable);
        track.images.pick(64).expect("a cover").into()
    }

    /// The color in the middle.
    fn drawn(&self, url: &Arc<str>) -> Option<[u8; 3]> {
        let request = PictureRequest { url: url.clone(), px: (48, 48), high: false };
        self.runtime.request_picture(request);
        let picture = self.runtime.pictures.recv_timeout(Duration::from_secs(10)).unwrap().picture?;
        assert_eq!((picture.width, picture.height), (48, 48), "no larger than it is shown");
        let middle = (24 * 48 + 24) * 4;
        Some(picture.rgba[middle..middle + 3].try_into().unwrap())
    }
}

#[test]
fn a_song_on_this_pc_and_its_cover_come_and_go_while_gravify_runs() {
    let (home, music) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let file = music.path().join("a.mp3");
    let lab = Lab::new(home.path(), music.path());
    let there = |songs: &LocalSongs| songs.find(&lab.song).len() == 1;
    lab.runtime.send(Effect::LookForLocalFiles);
    lab.until("the first look", LocalSongs::is_empty);

    std::fs::write(&file, mp3(&png([200, 0, 0]))).unwrap();
    let red = lab.cover(&lab.until("the new file", there));
    assert!(!red.contains("a.mp3") && !red.contains("://"), "{red}");
    assert_eq!(lab.drawn(&red), Some([200, 0, 0]));

    std::fs::write(&file, mp3(&png([0, 0, 200]))).unwrap();
    let blue = lab.cover(&lab.until("another cover", |songs| there(songs) && lab.cover(songs) != red));
    assert_eq!((lab.drawn(&blue), lab.drawn(&red)), (Some([0, 0, 200]), None));

    lab.runtime.update_settings(|s| s.show_local_files = false);
    lab.until("switched off", LocalSongs::is_empty);
    assert_eq!(lab.drawn(&blue), None);
    lab.runtime.update_settings(|s| s.show_local_files = true);
    lab.until("switched on", there);
    std::fs::remove_file(&file).unwrap();
    lab.until("deleted", LocalSongs::is_empty);
    // Nothing of the covers was written to the disk.
    let kept = std::fs::read_dir(home.path().join("cache"))
        .map_or(0, |d| d.flatten().filter(|f| f.path().extension().is_some_and(|e| e == "img")).count());
    assert_eq!(kept, 0);
    lab.runtime.shutdown();
}
