//! Images and extracted colors.

use crate::uri::Uri;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// RGB color used for entity backdrops and extracted palettes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RgbColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl RgbColor {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    pub const fn from_u32(rgb: u32) -> Self {
        Self { r: ((rgb >> 16) & 0xff) as u8, g: ((rgb >> 8) & 0xff) as u8, b: (rgb & 0xff) as u8 }
    }

    pub const fn to_u32(self) -> u32 {
        ((self.r as u32) << 16) | ((self.g as u32) << 8) | (self.b as u32)
    }

    /// Parses `#RRGGBB`, `RRGGBB`, `#RGB`, or `RGB`.
    pub fn from_hex(input: &str) -> Option<Self> {
        let s = input.trim().trim_start_matches('#');
        if s.len() >= 6 && s.is_char_boundary(6) {
            let v = u32::from_str_radix(&s[..6], 16).ok()?;
            Some(Self::from_u32(v))
        } else if s.len() == 3 && s.is_ascii() {
            let bytes = s.as_bytes();
            let expanded = [bytes[0], bytes[0], bytes[1], bytes[1], bytes[2], bytes[2]];
            let hex = std::str::from_utf8(&expanded).ok()?;
            let v = u32::from_str_radix(hex, 16).ok()?;
            Some(Self::from_u32(v))
        } else {
            None
        }
    }

    pub fn to_hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }
}

/// Extracted color palette returned by Spotify's color extraction endpoints.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtractedColor {
    pub raw: Option<RgbColor>,
    pub dark: Option<RgbColor>,
    pub light: Option<RgbColor>,
}

impl ExtractedColor {
    /// Picks the most useful representative color (`raw`, then `dark`, then `light`).
    pub fn primary(self) -> Option<RgbColor> {
        self.raw.or(self.dark).or(self.light)
    }
}

const IMAGES: &str = "https://i.scdn.co/image/";
/// Four covers in one picture. The official client asks for this size unless a place names another one.
const MOSAICS: &str = "https://mosaic.scdn.co/300/";
const MOSAIC_SIDE: u32 = 300;

/// Where a picture can be loaded from. The server names some pictures by a Spotify URI: one of its own, or the four
/// covers of a playlist without one.
pub fn picture_address(raw: &str) -> Arc<str> {
    if let Some(id) = raw.strip_prefix("spotify:image:") {
        format!("{IMAGES}{id}").into()
    } else if let Some(ids) = raw.strip_prefix("spotify:mosaic:") {
        format!("{MOSAICS}{}", ids.replace(':', "")).into()
    } else {
        raw.into()
    }
}

/// Single image variant with optional dimensions.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Image {
    pub url: Arc<str>,
    #[serde(default)]
    pub width: Option<u32>,
    #[serde(default)]
    pub height: Option<u32>,
}

impl Image {
    pub fn new(url: impl Into<Arc<str>>, width: Option<u32>, height: Option<u32>) -> Self {
        Self { url: url.into(), width, height }
    }

    /// A picture that the server names by an address or by a Spotify URI. Four covers have a size of their own.
    pub fn named(raw: &str, width: Option<u32>, height: Option<u32>) -> Self {
        let side = raw.starts_with("spotify:mosaic:").then_some(MOSAIC_SIDE);
        Self { url: picture_address(raw), width: side.or(width), height: side.or(height) }
    }

    fn extent(&self) -> u32 {
        self.width.or(self.height).unwrap_or(0)
    }
}

/// Immutable, cheaply cloneable set of image variants for an entity.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageSet {
    pub sources: Arc<[Image]>,
}

impl Default for ImageSet {
    fn default() -> Self {
        Self { sources: Arc::from([]) }
    }
}

impl ImageSet {
    pub fn from_vec(sources: Vec<Image>) -> Self {
        Self { sources: Arc::from(sources) }
    }

    /// The one picture that the server names, or none for an empty name.
    pub fn named(raw: &str, side: Option<u32>) -> Self {
        if raw.is_empty() {
            return Self::default();
        }
        Self::from_vec(vec![Image::named(raw, side, side)])
    }

    pub fn is_empty(&self) -> bool {
        self.sources.is_empty()
    }

    pub fn len(&self) -> usize {
        self.sources.len()
    }

    /// Selects the smallest source at least `target_px` wide, or the largest available source.
    pub fn pick(&self, target_px: u32) -> Option<&str> {
        if self.sources.is_empty() {
            return None;
        }
        let mut smallest_covering: Option<&Image> = None;
        for img in self.sources.iter() {
            let ext = img.extent();
            if ext >= target_px && smallest_covering.is_none_or(|cur| ext < cur.extent()) {
                smallest_covering = Some(img);
            }
        }
        smallest_covering.or_else(|| self.sources.iter().max_by_key(|img| img.extent())).map(|img| img.url.as_ref())
    }

    pub fn largest(&self) -> Option<&str> {
        self.pick(u32::MAX)
    }

    /// Selects the smallest source with a known dimension, or the first source if none carry dimensions.
    pub fn smallest(&self) -> Option<&str> {
        self.sources
            .iter()
            .filter(|img| img.extent() > 0)
            .min_by_key(|img| img.extent())
            .or_else(|| self.sources.first())
            .map(|img| img.url.as_ref())
    }
}

/// RGBA color returned by Spotify's `getDynamicColorsByUris` operation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DynamicColorRgba {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl DynamicColorRgba {
    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub const fn rgb(self) -> RgbColor {
        RgbColor::new(self.r, self.g, self.b)
    }
}

/// Contrast tier color tokens inside a [`DynamicColorTheme`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DynamicColorSet {
    pub background_base: Option<DynamicColorRgba>,
    pub background_tinted_base: Option<DynamicColorRgba>,
    pub text_base: Option<DynamicColorRgba>,
    pub text_bright_accent: Option<DynamicColorRgba>,
    pub text_subdued: Option<DynamicColorRgba>,
}

/// Dark or light theme palette inside [`DynamicColors`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DynamicColorTheme {
    pub encore_base_set_text_color: Option<DynamicColorRgba>,
    pub min_contrast: Option<DynamicColorSet>,
    pub high_contrast: Option<DynamicColorSet>,
    pub higher_contrast: Option<DynamicColorSet>,
}

/// The two ends of the gradient behind a page header, and the text that stands on it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeaderColors {
    pub top: RgbColor,
    pub bottom: RgbColor,
    pub quiet: Option<RgbColor>,
}

impl DynamicColorTheme {
    /// A header runs from the set with the least contrast to the one with the most.
    pub fn header(&self) -> Option<HeaderColors> {
        let end = self.higher_contrast?;
        Some(HeaderColors {
            top: self.min_contrast?.background_base?.rgb(),
            bottom: end.background_base?.rgb(),
            quiet: end.text_subdued.map(DynamicColorRgba::rgb),
        })
    }
}

/// Full dynamic color palette returned by `getDynamicColorsByUris`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DynamicColors {
    pub best_fit: Option<Arc<str>>,
    pub dark: Option<DynamicColorTheme>,
    pub light: Option<DynamicColorTheme>,
}

/// Visual identity entry returned by `lookupChildEntities`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EntityVisualIdentity {
    pub uri: Uri,
    pub images: ImageSet,
}
