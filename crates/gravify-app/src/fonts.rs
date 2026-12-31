//! Spotify's typeface is not ours to pass on. It is read from the Spotify that is installed on this computer; without
//! one the interface uses Figtree, which comes with the program.

use std::io::Read;
use std::path::{Path, PathBuf};

fn is_wanted(name: &str) -> bool {
    let file = name.rsplit(['/', '\\']).next().unwrap_or(name);
    file.starts_with("SpotifyMix") && file.ends_with(".woff2")
}

fn from_folder(dir: &Path) -> Vec<Vec<u8>> {
    let files = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|f| f.path());
    let mut files: Vec<PathBuf> = files.filter(|p| is_wanted(&p.to_string_lossy())).collect();
    files.sort();
    files.iter().filter_map(|p| wuff::decompress_woff2(&std::fs::read(p).ok()?).ok()).collect()
}

/// `xpui.spa` is a zip file. It is only read.
fn from_archive(path: &Path) -> Option<Vec<Vec<u8>>> {
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(std::fs::File::open(path).ok()?)).ok()?;
    let mut names: Vec<String> = zip.file_names().filter(|n| is_wanted(n)).map(str::to_owned).collect();
    names.sort();
    let mut fonts = Vec::new();
    for name in names {
        let mut bytes = Vec::new();
        zip.by_name(&name).ok()?.take(4 << 20).read_to_end(&mut bytes).ok()?;
        fonts.extend(wuff::decompress_woff2(&bytes).ok());
    }
    Some(fonts)
}

fn installed() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("Spotify/Apps"))
    }
    #[cfg(target_os = "macos")]
    {
        let mut candidates = vec![PathBuf::from("/Applications/Spotify.app/Contents/Resources/Apps")];
        if let Some(home) = std::env::var_os("HOME") {
            candidates.push(PathBuf::from(home).join("Applications/Spotify.app/Contents/Resources/Apps"));
        }
        candidates.into_iter().find(|p| p.exists())
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let mut candidates = vec![
            PathBuf::from("/usr/share/spotify/Apps"),
            PathBuf::from("/opt/spotify/Apps"),
            PathBuf::from("/var/lib/flatpak/app/com.spotify.Client/current/active/files/extra/share/spotify/Apps"),
            PathBuf::from("/snap/spotify/current/usr/share/spotify/Apps"),
        ];
        if let Some(home) = std::env::var_os("HOME") {
            candidates.push(
                PathBuf::from(home)
                    .join(".local/share/flatpak/app/com.spotify.Client/current/active/files/extra/share/spotify/Apps"),
            );
        }
        candidates.into_iter().find(|p| p.exists())
    }
}

fn read(apps: &Path) -> Vec<Vec<u8>> {
    let found = from_archive(&apps.join("xpui.spa")).filter(|f| !f.is_empty());
    // Spicetify unpacks the archive.
    found.unwrap_or_else(|| from_folder(&apps.join("xpui/fonts")))
}

/// Tells one version of the source from another.
fn stamp(apps: &Path) -> Option<String> {
    let about = ["xpui.spa", "xpui/fonts"].iter().find_map(|n| std::fs::metadata(apps.join(n)).ok())?;
    let time = about.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    Some(format!("{}-{time}", about.len()))
}

fn unpacked(dir: &Path) -> Vec<PathBuf> {
    let files = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|f| f.path());
    let mut files: Vec<PathBuf> = files.filter(|p| p.extension().is_some_and(|e| e == "ttf")).collect();
    files.sort();
    files
}

/// Files that can be mapped into memory. They are unpacked once per version of the source into `cache`.
fn unpack(apps: &Path, cache: &Path) -> std::io::Result<Vec<PathBuf>> {
    let Some(stamp) = stamp(apps) else { return Ok(Vec::new()) };
    let dir = cache.join("fonts").join(stamp);
    let found = unpacked(&dir);
    if !found.is_empty() {
        return Ok(found);
    }
    let fonts = read(apps);
    if fonts.is_empty() {
        return Ok(Vec::new());
    }
    // A name that is there only when everything in it is.
    let half = dir.with_extension("part");
    std::fs::create_dir_all(&half)?;
    for (i, font) in fonts.iter().enumerate() {
        std::fs::write(half.join(format!("{i:02}.ttf")), font)?;
    }
    std::fs::rename(&half, &dir)?;
    Ok(unpacked(&dir))
}

pub fn load(cache: &Path) -> Vec<PathBuf> {
    let apps = std::env::var_os("GRAVIFY_FONTS").map(PathBuf::from).or_else(installed);
    let Some(apps) = apps else { return Vec::new() };
    unpack(&apps, cache).unwrap_or_else(|e| {
        gravify_log::trouble!("app", "The fonts could not be unpacked: {e}");
        Vec::new()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_typeface_is_read() {
        assert!(is_wanted("fonts/SpotifyMixUI-Bold.woff2") && is_wanted("SpotifyMixUITitle.woff2"));
        assert!(!is_wanted("fonts/CircularSp-Cyrl.woff2") && !is_wanted("SpotifyMix/other.js"));
        assert!(from_folder(Path::new("nowhere")).is_empty() && from_archive(Path::new("nowhere")).is_none());
    }

    #[test]
    fn fonts_are_unpacked_once_and_a_missing_source_is_no_error() {
        let dir = std::env::temp_dir().join(format!("gravify-fonts-{}", std::process::id()));
        let (apps, cache) = (dir.join("apps"), dir.join("cache"));
        assert_eq!(unpack(&apps, &cache).unwrap(), Vec::<PathBuf>::new());
        std::fs::create_dir_all(apps.join("xpui/fonts")).unwrap();
        assert!(unpack(&apps, &cache).unwrap().is_empty() && !cache.exists());
        let ready = cache.join("fonts").join(stamp(&apps).unwrap());
        std::fs::create_dir_all(&ready).unwrap();
        std::fs::write(ready.join("00.ttf"), b"x").unwrap();
        assert_eq!(unpack(&apps, &cache).unwrap(), [ready.join("00.ttf")], "taken from the cache");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
