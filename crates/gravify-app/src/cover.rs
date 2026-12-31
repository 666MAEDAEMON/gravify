//! Choosing a cover for a playlist: a thread of its own, the checks, a small preview, and the files behind the handles
//! the interface knows them by.

use base64::{engine::general_purpose::STANDARD, Engine};
use gravify_model::{Image, ImageSet};
use gravify_state::dialogs::{Cover, CoverError};
use gravify_state::Event;
use image::codecs::jpeg::JpegEncoder;
use image::{imageops::FilterType, DynamicImage, ImageDecoder, ImageError, ImageFormat, ImageReader};
use std::collections::VecDeque;
use std::fs::File;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

/// The preview is 180 points wide. This is sharp up to a scale of 200 percent.
const PREVIEW: u32 = 360;
/// Files that can still be asked for. An upload may be on its way while the next cover is chosen.
const REMEMBERED: usize = 4;

/// Only where the file is and what it looked like, not its content.
struct Chosen {
    handle: u64,
    path: PathBuf,
    size: u64,
    changed: Option<SystemTime>,
}

struct Store {
    last: u64,
    chosen: VecDeque<Chosen>,
}

static STORE: Mutex<Store> = Mutex::new(Store { last: 0, chosen: VecDeque::new() });

/// Lets `pick` ask the user and returns at once. `reply` gets one [`Event::CoverChosen`], on another thread.
pub fn choose(
    request: u64,
    pick: impl FnOnce() -> Option<PathBuf> + Send + 'static,
    reply: impl FnOnce(Event) + Send + 'static,
) {
    std::thread::spawn(move || {
        // The interface waits for the answer, so a file that breaks a decoder is just not a picture.
        let look = || pick().map(|path| look_at(&path)).transpose();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(look)).unwrap_or(Err(CoverError::Format));
        reply(Event::CoverChosen { request, result });
    });
}

/// The content of a chosen file. `None` when it is gone or not the same any more. Reads the disk.
pub fn take(handle: u64) -> Option<Vec<u8>> {
    let (path, size, changed) = {
        let store = STORE.lock().unwrap_or_else(PoisonError::into_inner);
        let chosen = store.chosen.iter().find(|c| c.handle == handle)?;
        (chosen.path.clone(), chosen.size, chosen.changed)
    };
    let mut file = File::open(path).ok()?;
    let now = file.metadata().ok()?;
    if now.len() != size || now.modified().ok() != changed {
        return None;
    }
    let mut data = Vec::with_capacity(size as usize);
    file.by_ref().take(size + 1).read_to_end(&mut data).ok()?;
    (data.len() as u64 == size).then_some(data)
}

fn remember(path: &Path, size: u64, changed: Option<SystemTime>) -> u64 {
    let mut store = STORE.lock().unwrap_or_else(PoisonError::into_inner);
    store.last += 1;
    let handle = store.last;
    store.chosen.push_back(Chosen { handle, path: path.to_owned(), size, changed });
    if store.chosen.len() > REMEMBERED {
        store.chosen.pop_front();
    }
    handle
}

/// The checks of the official client, in its order: type, size of the file, size of the picture.
fn look_at(path: &Path) -> Result<Cover, CoverError> {
    let unreadable = |_| CoverError::Format;
    let mut file = File::open(path).map_err(unreadable)?;
    let about = file.metadata().map_err(unreadable)?;
    let mut data = Vec::new();
    file.by_ref().take(32).read_to_end(&mut data).map_err(unreadable)?;
    let format = image::guess_format(&data).map_err(|_| CoverError::Format)?;
    let mut cover = Cover {
        preview: ImageSet::default(),
        handle: 0,
        mime: format.to_mime_type().into(),
        bytes: about.len(),
        width: 0,
        height: 0,
    };
    // A file of the wrong type or size is not read any further.
    if let Err(e @ (CoverError::Format | CoverError::FileSize)) = cover.validate() {
        return Err(e);
    }
    file.take(about.len()).read_to_end(&mut data).map_err(unreadable)?;

    let decoder = ImageReader::with_format(Cursor::new(&data), format).into_decoder();
    let mut decoder = decoder.map_err(|_| CoverError::Format)?;
    (cover.width, cover.height) = decoder.dimensions();
    cover.validate()?;
    // Photos of phones lie on their side and say so.
    let turn = decoder.orientation();
    match DynamicImage::from_decoder(decoder) {
        Ok(mut picture) => {
            let side = PREVIEW.min(cover.width).min(cover.height);
            picture = picture.resize_to_fill(side, side, FilterType::Triangle);
            if let Ok(turn) = turn {
                picture.apply_orientation(turn);
            }
            let url = data_url(picture).ok_or(CoverError::Format)?;
            cover.preview = ImageSet::from_vec(vec![Image::new(url, Some(side), Some(side))]);
        }
        // Too much memory for a preview. The server may still like it.
        Err(ImageError::Limits(_)) => {}
        Err(_) => return Err(CoverError::Format),
    }
    cover.handle = remember(path, about.len(), about.modified().ok());
    Ok(cover)
}

/// The picture itself as an address.
pub fn data_url(picture: DynamicImage) -> Option<String> {
    let mut out = Cursor::new(Vec::new());
    let mime = if picture.color().has_alpha() {
        picture.to_rgba8().write_to(&mut out, ImageFormat::Png).ok()?;
        "image/png"
    } else {
        picture.to_rgb8().write_with_encoder(JpegEncoder::new_with_quality(&mut out, 88)).ok()?;
        "image/jpeg"
    };
    Some(format!("data:{mime};base64,{}", STANDARD.encode(out.into_inner())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage, RgbaImage};
    use std::sync::mpsc;

    fn file(dir: &tempfile::TempDir, name: &str, picture: impl Into<DynamicImage>) -> PathBuf {
        let path = dir.path().join(name);
        picture.into().save(&path).unwrap();
        path
    }

    fn ask(path: Option<PathBuf>) -> Result<Option<Cover>, CoverError> {
        let (tx, rx) = mpsc::channel();
        choose(7, move || path, move |event| tx.send(event).unwrap());
        match rx.recv().unwrap() {
            Event::CoverChosen { request: 7, result } => result,
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn a_good_file_gets_a_preview_and_a_handle_that_leads_back_to_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = file(&dir, "a.jpg", RgbImage::from_pixel(640, 400, Rgb([200, 30, 30])));
        let cover = ask(Some(path.clone())).unwrap().unwrap();
        assert_eq!((cover.width, cover.height, cover.mime.as_str()), (640, 400, "image/jpeg"));
        assert_eq!(cover.validate(), Ok(()));
        let preview = cover.preview.pick(180).unwrap();
        assert!(preview.starts_with("data:image/jpeg;base64,"));
        assert!(!preview.contains("a.jpg"));
        let small = STANDARD.decode(preview.split_once(',').unwrap().1).unwrap();
        let small = image::load_from_memory(&small).unwrap();
        assert_eq!((small.width(), small.height()), (PREVIEW, PREVIEW));

        // Saving again after a failure asks for the same handle.
        let content = std::fs::read(&path).unwrap();
        assert_eq!(take(cover.handle).as_ref(), Some(&content));
        assert_eq!(take(cover.handle).as_ref(), Some(&content));
        // The user would upload something else than the preview shows.
        std::fs::write(&path, b"changed").unwrap();
        assert_eq!(take(cover.handle), None);
        std::fs::remove_file(&path).unwrap();
        assert_eq!(take(cover.handle), None);
        assert_eq!(take(u64::MAX), None);
    }

    #[test]
    fn transparent_pictures_stay_transparent() {
        let dir = tempfile::tempdir().unwrap();
        let cover = ask(Some(file(&dir, "a.png", RgbaImage::new(300, 300)))).unwrap().unwrap();
        assert_eq!(cover.mime, "image/png");
        assert!(cover.preview.pick(180).unwrap().starts_with("data:image/png;base64,"));
    }

    #[test]
    fn a_closed_dialog_and_each_wrong_file_say_so() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(ask(None), Ok(None));
        assert_eq!(ask(Some(dir.path().join("missing.png"))), Err(CoverError::Format));
        assert_eq!(ask(Some(file(&dir, "small.png", RgbImage::new(299, 900)))), Err(CoverError::Small));
        assert_eq!(ask(Some(file(&dir, "wide.png", RgbImage::new(10_001, 300)))), Err(CoverError::Big));

        let gif = dir.path().join("renamed.png");
        std::fs::write(&gif, b"GIF89a and the rest of it, long enough to be looked at").unwrap();
        assert_eq!(ask(Some(gif)), Err(CoverError::Format));
        let text = dir.path().join("text.jpg");
        std::fs::write(&text, b"not a picture").unwrap();
        assert_eq!(ask(Some(text)), Err(CoverError::Format));

        let good = std::fs::read(file(&dir, "good.png", RgbImage::new(400, 400))).unwrap();
        let cut = dir.path().join("cut.png");
        std::fs::write(&cut, &good[..good.len() / 2]).unwrap();
        assert_eq!(ask(Some(cut)), Err(CoverError::Format));

        let large = dir.path().join("large.png");
        std::fs::write(&large, &good).unwrap();
        File::options().write(true).open(&large).unwrap().set_len(10 * 1024 * 1024 + 1).unwrap();
        assert_eq!(ask(Some(large)), Err(CoverError::FileSize));
    }

    #[test]
    fn a_broken_dialog_still_answers() {
        let (tx, rx) = mpsc::channel();
        choose(1, || panic!("on purpose"), move |event| tx.send(event).unwrap());
        assert!(matches!(rx.recv().unwrap(), Event::CoverChosen { request: 1, result: Err(CoverError::Format) }));
    }
}
