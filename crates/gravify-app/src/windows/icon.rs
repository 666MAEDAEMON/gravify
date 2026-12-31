//! The program's icon: the built-in ones, a file of the user, and everywhere Windows shows it.

use ::windows::core::{Interface, HSTRING, PWSTR};
use ::windows::Win32::Foundation::{HWND, LPARAM, PROPERTYKEY, WPARAM};
use ::windows::Win32::Storage::EnhancedStorage::{
    PKEY_AppUserModel_ID, PKEY_AppUserModel_RelaunchCommand, PKEY_AppUserModel_RelaunchDisplayNameResource,
    PKEY_AppUserModel_RelaunchIconResource,
};
use ::windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use ::windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER, STGM_READWRITE};
use ::windows::Win32::System::Variant::VT_LPWSTR;
use ::windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use ::windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use ::windows::Win32::UI::Shell::{
    IShellLinkW, SHChangeNotify, SHStrDupW, ShellLink, SHCNE_UPDATEITEM, SHCNF_PATHW, SLGP_RAWPATH,
};
use ::windows::Win32::UI::WindowsAndMessaging::{
    CreateIcon, CreateIconFromResourceEx, DestroyIcon, PostMessageW, HICON, ICON_BIG, ICON_SMALL, LR_DEFAULTCOLOR,
    SM_CXICON, SM_CXSMICON, SYSTEM_METRICS_INDEX, WM_SETICON,
};
use gravify_model::{Image, ImageSet};
use image::imageops::FilterType;
use image::{ImageFormat, RgbaImage};
use std::fmt;
use std::io::Cursor;
use std::path::{Path, PathBuf};

const GRAVIFY: &[u8] = include_bytes!("../../../../assets/icon/gravify.ico");
const SPOTIFY: &[u8] = include_bytes!("../../../../assets/icon/spotify/spotify.ico");
/// For `Face::ALL`, each on a dark and on a light taskbar.
const TRAY: [[&[u8]; 2]; 3] = [
    [include_bytes!("../../../../assets/icon/tray-dark.ico"), include_bytes!("../../../../assets/icon/tray-light.ico")],
    [
        include_bytes!("../../../../assets/icon/tray-dark-paused.ico"),
        include_bytes!("../../../../assets/icon/tray-light-paused.ico"),
    ],
    [
        include_bytes!("../../../../assets/icon/tray-dark-offline.ico"),
        include_bytes!("../../../../assets/icon/tray-light-offline.ico"),
    ],
];

/// Bigger files are not icons.
const LARGEST_FILE: u64 = 32 << 20;
const LARGEST_SIDE: u32 = 8192;
/// The settings show it 64 points wide. This is sharp up to a scale of 200 percent.
const PREVIEW: u32 = 128;
const SIZES: [u32; 9] = [16, 20, 24, 32, 40, 48, 64, 128, 256];

/// What the user chose. The settings keep it as text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Icon {
    #[default]
    Gravify,
    Spotify,
    /// An `.ico` or `.png` file.
    File(PathBuf),
}

/// What our own icon next to the clock tells.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Face {
    Plays,
    /// Paused, or there is no song.
    #[default]
    Rests,
    Offline,
}

impl Face {
    #[cfg(test)]
    pub const ALL: [Self; 3] = [Self::Plays, Self::Rests, Self::Offline];

    pub fn of(plays: bool, online: bool) -> Self {
        match (online, plays) {
            (false, _) => Self::Offline,
            (true, true) => Self::Plays,
            (true, false) => Self::Rests,
        }
    }
}

impl From<&str> for Icon {
    fn from(text: &str) -> Self {
        match text {
            "" | "gravify" => Self::Gravify,
            "spotify" => Self::Spotify,
            path => Self::File(path.into()),
        }
    }
}

impl fmt::Display for Icon {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Gravify => f.write_str("gravify"),
            Self::Spotify => f.write_str("spotify"),
            Self::File(path) => write!(f, "{}", path.display()),
        }
    }
}

impl Icon {
    /// Reads a file if it is one, so not on the thread that draws.
    pub fn load(&self) -> Result<Ico, String> {
        match self {
            Self::Gravify => Ico::new(GRAVIFY.into()),
            Self::Spotify => Ico::new(SPOTIFY.into()),
            Self::File(path) => {
                let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
                if size > LARGEST_FILE {
                    return Err("The file is too large for an icon".into());
                }
                let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
                if bytes.starts_with(b"\x89PNG") {
                    Ico::from_png(&bytes)
                } else {
                    Ico::new(bytes)
                }
            }
        }
    }

    /// A small picture for the settings. Reads a file if it is one.
    pub fn preview(&self) -> Result<ImageSet, String> {
        let image =
            image::load_from_memory_with_format(&self.load()?.0, ImageFormat::Ico).map_err(|e| e.to_string())?;
        let small = image::imageops::resize(&image.to_rgba8(), PREVIEW, PREVIEW, FilterType::Lanczos3);
        let url = crate::cover::data_url(small.into()).ok_or("The preview could not be written")?;
        Ok(ImageSet::from_vec(vec![Image::new(url, Some(PREVIEW), Some(PREVIEW))]))
    }
}

/// The bytes of an `.ico` file with at least one picture in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ico(Vec<u8>);

impl Ico {
    fn new(bytes: Vec<u8>) -> Result<Self, String> {
        let ico = Self(bytes);
        if ico.pictures().is_empty() {
            return Err("This is not an icon file".into());
        }
        Ok(ico)
    }

    fn from_png(png: &[u8]) -> Result<Self, String> {
        let mut reader = image::ImageReader::with_format(Cursor::new(png), ImageFormat::Png);
        let mut limits = image::Limits::default();
        (limits.max_image_width, limits.max_image_height) = (Some(LARGEST_SIDE), Some(LARGEST_SIDE));
        reader.limits(limits);
        let image = reader.decode().map_err(|e| e.to_string())?.to_rgba8();
        let side = image.width().max(image.height());
        let mut square = RgbaImage::new(side, side);
        let (x, y) = ((side - image.width()) / 2, (side - image.height()) / 2);
        image::imageops::replace(&mut square, &image, x.into(), y.into());

        let mut pictures = Vec::new();
        for size in SIZES {
            let mut png = Vec::new();
            image::imageops::resize(&square, size, size, FilterType::Lanczos3)
                .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
                .map_err(|e| e.to_string())?;
            pictures.push((size, png));
        }
        let mut file = vec![0, 0, 1, 0, SIZES.len() as u8, 0];
        let mut at = 6 + 16 * pictures.len();
        for (size, png) in &pictures {
            // 0 stands for 256.
            file.extend([*size as u8, *size as u8, 0, 0, 1, 0, 32, 0]);
            file.extend((png.len() as u32).to_le_bytes());
            file.extend((at as u32).to_le_bytes());
            at += png.len();
        }
        file.extend(pictures.into_iter().flat_map(|(_, png)| png));
        Self::new(file)
    }

    /// Side, bits per pixel and data of every picture that is really in the file.
    fn pictures(&self) -> Vec<(u32, u16, &[u8])> {
        let b = &self.0;
        let short = |at: usize| Some(u16::from_le_bytes([*b.get(at)?, *b.get(at + 1)?]));
        let long = |at: usize| Some(u32::from(short(at)?) | u32::from(short(at + 2)?) << 16);
        let count = if (short(0), short(2)) == (Some(0), Some(1)) { short(4).unwrap_or(0) } else { 0 };
        let picture = |i: usize| {
            let at = 6 + 16 * i;
            let (size, from) = (long(at + 8)? as usize, long(at + 12)? as usize);
            let data = b.get(from..from.checked_add(size)?).filter(|d| !d.is_empty())?;
            Some((if b[at] == 0 { 256 } else { u32::from(b[at]) }, short(at + 6)?, data))
        };
        (0..usize::from(count)).filter_map(picture).collect()
    }

    /// The smallest picture that needs no enlarging, otherwise the largest.
    fn best(&self, size: u32) -> Option<&[u8]> {
        let all = self.pictures().into_iter();
        let best = all.min_by_key(|(side, bits, _)| (*side < size, side.abs_diff(size), u16::MAX - bits));
        best.map(|(.., data)| data)
    }

    pub fn handle(&self, size: u32) -> Option<Handle> {
        let version = 0x0003_0000;
        let made = unsafe {
            CreateIconFromResourceEx(self.best(size)?, true, version, size as i32, size as i32, LR_DEFAULTCOLOR)
        };
        made.ok().map(Handle)
    }

    pub fn tray(face: Face, light_taskbar: bool) -> Self {
        Self(TRAY[face as usize][usize::from(light_taskbar)].into())
    }

    /// Keeps the icon as a file, because shortcuts and the taskbar want one. Windows remembers icons by name, so another
    /// picture gets another name.
    pub fn write_to(&self, dir: &Path) -> std::io::Result<PathBuf> {
        let path = dir.join(format!("icon-{:016x}.ico", name_of(&self.0)));
        if std::fs::read(&path).ok().as_ref() != Some(&self.0) {
            std::fs::create_dir_all(dir)?;
            std::fs::write(&path, &self.0)?;
        }
        Ok(path)
    }
}

/// FNV-1a. The names have to stay the same from one version of the program to the next.
fn name_of(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3))
}

/// An icon that Windows made for us.
pub struct Handle(HICON);

impl Handle {
    /// `bgra` is row by row from the top.
    pub fn from_bgra(size: u32, bgra: &[u8]) -> Option<Self> {
        if bgra.len() != (size * size * 4) as usize {
            return None;
        }
        // Unused when the picture has alpha, but it has to be there.
        let mask = vec![0u8; (size.div_ceil(16) * 2 * size) as usize];
        let side = size as i32;
        unsafe { CreateIcon(None, side, side, 1, 32, mask.as_ptr(), bgra.as_ptr()) }.ok().map(Self)
    }

    pub fn raw(&self) -> HICON {
        self.0
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { DestroyIcon(self.0) };
    }
}

/// The icon as it is in use.
pub struct Worn {
    pub ico: Ico,
    /// Empty when the file could not be written.
    pub file: PathBuf,
    /// The window uses the last two.
    handles: Vec<Handle>,
}

impl Worn {
    pub fn new(ico: Ico, dir: &Path) -> Self {
        let file = ico.write_to(dir).unwrap_or_default();
        Self { ico, file, handles: Vec::new() }
    }

    pub fn change(&mut self, ico: Ico, dir: &Path) {
        self.file = ico.write_to(dir).unwrap_or_default();
        self.ico = ico;
    }

    /// In the sizes for the screen the window is on.
    pub fn put_on(&mut self, window: HWND) {
        let dpi = unsafe { GetDpiForWindow(window) }.max(96);
        let make = |metric: SYSTEM_METRICS_INDEX| {
            self.ico.handle(unsafe { GetSystemMetricsForDpi(metric, dpi) }.max(16) as u32)
        };
        let (Some(small), Some(big)) = (make(SM_CXSMICON), make(SM_CXICON)) else { return };
        for (which, icon) in [(ICON_SMALL, &small), (ICON_BIG, &big)] {
            let icon = LPARAM(icon.raw().0 as isize);
            // Sent, it would wait for a frame to finish.
            let _ = unsafe { PostMessageW(Some(window), WM_SETICON, WPARAM(which as usize), icon) };
        }
        // The message is still on its way, so the pair before stays until the next change.
        self.handles.drain(..self.handles.len().saturating_sub(2));
        self.handles.extend([small, big]);
    }
}

/// Text that the property owns. `PROPVARIANT::from` makes another kind of text, which the taskbar refuses.
pub fn text_property(text: &str) -> ::windows::core::Result<PROPVARIANT> {
    let copy: PWSTR = unsafe { SHStrDupW(&HSTRING::from(text))? };
    let mut value = PROPVARIANT::default();
    unsafe {
        let inner = &mut *value.Anonymous.Anonymous;
        inner.vt = VT_LPWSTR;
        inner.Anonymous.pwszVal = copy;
    }
    Ok(value)
}

fn set(store: &IPropertyStore, key: &PROPERTYKEY, text: &str) -> ::windows::core::Result<()> {
    unsafe { store.SetValue(key, &text_property(text)?) }
}

/// Tells the taskbar whose button this is, and what a button that the user pins from it starts and looks like.
pub fn identify(window: HWND, app: &str, exe: &str, icon: &Path) -> ::windows::core::Result<()> {
    let store: IPropertyStore = unsafe { SHGetPropertyStoreForWindow(window)? };
    set(&store, &PKEY_AppUserModel_RelaunchCommand, &format!("\"{exe}\""))?;
    set(&store, &PKEY_AppUserModel_RelaunchDisplayNameResource, "gravify")?;
    if !icon.as_os_str().is_empty() {
        set(&store, &PKEY_AppUserModel_RelaunchIconResource, &format!("{},0", icon.display()))?;
    }
    // Last, because the taskbar reads the others when this one changes.
    set(&store, &PKEY_AppUserModel_ID, app)?;
    unsafe { store.Commit() }
}

/// The taskbar keeps what is not taken back.
pub fn forget(window: HWND) {
    let Ok(store) = (unsafe { SHGetPropertyStoreForWindow::<IPropertyStore>(window) }) else { return };
    for key in [
        PKEY_AppUserModel_RelaunchCommand,
        PKEY_AppUserModel_RelaunchDisplayNameResource,
        PKEY_AppUserModel_RelaunchIconResource,
        PKEY_AppUserModel_ID,
    ] {
        let _ = unsafe { store.SetValue(&key, &PROPVARIANT::default()) };
    }
}

/// Where Windows keeps shortcuts of the user: the Start menu and what is pinned.
pub fn shortcut_dirs() -> Vec<PathBuf> {
    let Some(roaming) = std::env::var_os("APPDATA").map(PathBuf::from) else { return Vec::new() };
    let start = roaming.join(r"Microsoft\Windows\Start Menu\Programs");
    let pinned = roaming.join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned");
    vec![start.join("gravify"), start, pinned.join("TaskBar"), pinned.join("StartMenu")]
}

/// Gives every shortcut to `exe` in `dirs` the icon. Returns how many there were.
pub fn update_shortcuts(dirs: &[PathBuf], exe: &str, icon: &Path) -> usize {
    if icon.as_os_str().is_empty() {
        return 0;
    }
    let links = dirs.iter().filter_map(|d| std::fs::read_dir(d).ok()).flatten().flatten().map(|e| e.path());
    let links = links.filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk")));
    links.filter(|link| update_shortcut(link, exe, icon).unwrap_or(false)).count()
}

fn update_shortcut(path: &Path, exe: &str, icon: &Path) -> ::windows::core::Result<bool> {
    let name = HSTRING::from(path);
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let file: IPersistFile = link.cast()?;
        file.Load(&name, STGM_READWRITE)?;
        let mut target = [0u16; 1024];
        link.GetPath(&mut target, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)?;
        let end = target.iter().position(|c| *c == 0).unwrap_or(0);
        if !String::from_utf16_lossy(&target[..end]).eq_ignore_ascii_case(exe) {
            return Ok(false);
        }
        link.SetIconLocation(&HSTRING::from(icon), 0)?;
        file.Save(&name, true)?;
        SHChangeNotify(SHCNE_UPDATEITEM, SHCNF_PATHW, Some(name.as_ptr().cast()), None);
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};

    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("gravify-icon-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn png(width: u32, height: u32) -> Vec<u8> {
        let image = RgbaImage::from_pixel(width, height, image::Rgba([10, 20, 30, 255]));
        let mut out = Vec::new();
        image.write_to(&mut Cursor::new(&mut out), ImageFormat::Png).unwrap();
        out
    }

    #[test]
    fn the_choice_survives_the_settings() {
        for icon in [Icon::Gravify, Icon::Spotify, Icon::File(r"C:\a b\c.png".into())] {
            assert_eq!(Icon::from(icon.to_string().as_str()), icon);
        }
        assert_eq!(Icon::from(""), Icon::Gravify);
    }

    fn preview(icon: &Icon) -> RgbaImage {
        use base64::Engine;
        let set = icon.preview().unwrap();
        let data = set.sources[0].url.strip_prefix("data:image/png;base64,").unwrap();
        let png = base64::engine::general_purpose::STANDARD.decode(data).unwrap();
        let picture = image::load_from_memory(&png).unwrap().to_rgba8();
        assert_eq!(picture.dimensions(), (PREVIEW, PREVIEW));
        picture
    }

    #[test]
    fn every_built_in_icon_can_be_shown_in_every_size() {
        let tray = Face::ALL.into_iter().flat_map(|f| [Ico::tray(f, true), Ico::tray(f, false)]);
        for ico in [Icon::Gravify.load().unwrap(), Icon::Spotify.load().unwrap()].into_iter().chain(tray) {
            for size in [16, 20, 24, 32, 48, 64, 256] {
                assert!(ico.handle(size).is_some(), "{size}");
            }
        }
        assert!(preview(&Icon::Gravify).pixels().any(|p| p[3] == 255));
    }

    #[test]
    fn the_icon_next_to_the_clock_tells_what_happens() {
        assert_eq!(Face::of(true, true), Face::Plays);
        assert_eq!(Face::of(false, true), Face::Rests);
        assert_eq!((Face::of(true, false), Face::of(false, false)), (Face::Offline, Face::Offline));
        assert_eq!(Face::default(), Face::of(false, true), "nothing plays yet");

        let icons: Vec<Ico> = Face::ALL.iter().flat_map(|f| [Ico::tray(*f, false), Ico::tray(*f, true)]).collect();
        for (i, ico) in icons.iter().enumerate() {
            let sides: Vec<u32> = ico.pictures().iter().map(|p| p.0).collect();
            assert!([16, 20, 24, 32].iter().all(|s| sides.contains(s)), "{i} has only {sides:?}");
            assert!(icons[..i].iter().all(|other| other != ico), "{i} looks like another one");
        }
    }

    /// The part of the taskbar that is seen most is dark or light grey. Signs need 3:1 there.
    #[test]
    fn every_face_can_be_seen_on_its_taskbar() {
        let light = |c: [u8; 3]| {
            let one = |v: u8| {
                let v = f64::from(v) / 255.;
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * one(c[0]) + 0.7152 * one(c[1]) + 0.0722 * one(c[2])
        };
        for face in Face::ALL {
            for (light_taskbar, ground) in [(false, [0x20; 3]), (true, [0xee; 3])] {
                let ico = Ico::tray(face, light_taskbar);
                let picture = image::load_from_memory_with_format(&ico.0, ImageFormat::Ico).unwrap().to_rgba8();
                let full = picture.pixels().filter(|p| p[3] == 255).map(|p| light([p[0], p[1], p[2]]));
                let ink =
                    full.fold(None, |a: Option<(f64, f64)>, l| Some(a.map_or((l, l), |a| (a.0.min(l), a.1.max(l)))));
                let ((low, high), ground) = (ink.unwrap(), light(ground));
                let nearest = if light_taskbar { high } else { low };
                let ratio = (nearest.max(ground) + 0.05) / (nearest.min(ground) + 0.05);
                assert!(ratio >= 3., "{face:?} on light: {light_taskbar} has {ratio:.2}:1");
            }
        }
    }

    #[test]
    fn the_nearest_larger_picture_is_taken() {
        let ico = Icon::Gravify.load().unwrap();
        let side = |size| ico.pictures().iter().find(|p| Some(p.2) == ico.best(size)).unwrap().0;
        assert_eq!((side(16), side(17), side(48), side(200), side(999)), (16, 20, 48, 256, 256));
    }

    #[test]
    fn a_png_becomes_a_square_icon() {
        let dir = dir("png");
        let path = dir.join("wide.png");
        std::fs::write(&path, png(300, 100)).unwrap();
        let icon = Icon::File(path);
        let ico = icon.load().unwrap();
        assert_eq!(ico.pictures().iter().map(|p| p.0).collect::<Vec<_>>(), SIZES);
        assert!(SIZES.iter().all(|s| ico.handle(*s).is_some()));
        let preview = preview(&icon);
        let middle = PREVIEW / 2;
        assert_eq!((preview[(middle, 0)][3], preview[(middle, middle)][3]), (0, 255), "only the middle is filled");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_broken_file_is_refused() {
        assert!(Ico::new(b"MZ not an icon".to_vec()).is_err());
        assert!(Ico::new(Vec::new()).is_err());
        // Says that its pictures are behind the end of the file.
        assert!(Ico::new(GRAVIFY[..100].to_vec()).is_err());
        assert!(Ico::from_png(b"\x89PNG broken").is_err());
        assert!(Icon::File("Z:\\nothing\\here.ico".into()).load().is_err());
    }

    #[test]
    fn shortcuts_to_us_change_and_others_do_not() {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let dir = dir("links");
        let make = |name: &str, target: &str| unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            link.SetPath(&HSTRING::from(target)).unwrap();
            link.cast::<IPersistFile>().unwrap().Save(&HSTRING::from(dir.join(name).as_path()), true).unwrap();
        };
        make("ours.lnk", r"C:\Windows\explorer.exe");
        make("theirs.lnk", r"C:\Windows\notepad.exe");
        std::fs::write(dir.join("broken.lnk"), "x").unwrap();
        let icon = Icon::Spotify.load().unwrap().write_to(&dir).unwrap();
        assert_eq!(update_shortcuts(&[dir.clone(), dir.join("missing")], r"c:\windows\EXPLORER.exe", &icon), 1);

        let icon_of = |name: &str| unsafe {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            let file: IPersistFile = link.cast().unwrap();
            file.Load(&HSTRING::from(dir.join(name).as_path()), STGM_READWRITE).unwrap();
            let (mut path, mut index) = ([0u16; 1024], 0);
            link.GetIconLocation(&mut path, &mut index).unwrap();
            String::from_utf16_lossy(&path[..path.iter().position(|c| *c == 0).unwrap()])
        };
        assert_eq!(icon_of("ours.lnk"), icon.display().to_string());
        assert_eq!(icon_of("theirs.lnk"), "");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
