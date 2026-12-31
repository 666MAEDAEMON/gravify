//! What a screenshot cannot show, read from the private `inputs` folder. A private script writes it.
use gravify_model::{AccountProfile, Image, ImageSet, RgbColor, Uri};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::path::Path;

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Person {
    pub username: String,
    pub name: String,
    pub uri: String,
    pub product: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Row {
    pub added: Option<String>,
    pub album: String,
    pub playable: Option<bool>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct List {
    pub owner: Option<Person>,
    pub description: String,
    pub format: String,
    pub header: String,
    pub followers: Option<u64>,
    pub seconds: Option<u64>,
    /// Names of the granted capabilities.
    pub may: Vec<String>,
    pub tracks: HashMap<String, Row>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Facts {
    pub account: Person,
    pub saved: HashMap<String, bool>,
    pub lyrics: HashSet<String>,
    pub playlists: HashMap<String, List>,
    pub colors: HashMap<String, String>,
    pub pictures: HashMap<String, Vec<String>>,
    #[serde(skip)]
    pub settings: serde_json::Value,
}

/// The part of an address that names the picture, without the part that names its size.
pub fn motif(url: &str) -> Option<&str> {
    if let Some(mosaic) = url.strip_prefix("https://mosaic.scdn.co/") {
        return mosaic.split_once('/').map(|(_, tiles)| tiles);
    }
    let id = url.strip_prefix("https://i.scdn.co/image/")?;
    (id.len() == 40 && id.starts_with("ab67")).then(|| &id[16..])
}

/// Side of a recorded variant in pixels.
pub fn side(url: &str) -> Option<u32> {
    if let Some(mosaic) = url.strip_prefix("https://mosaic.scdn.co/") {
        return mosaic.split('/').next()?.parse().ok();
    }
    let id = url.strip_prefix("https://i.scdn.co/image/")?.get(..16)?;
    Some(match id {
        "ab67616d00004851" | "ab67616d000011eb" => 64,
        "ab6765630000955f" | "ab6765630000f68d" | "ab67666300000c35" | "ab6775700000b8a8" => 64,
        "ab6761610000f178" | "ab6761610000101f" => 160,
        "ab6765630000bdcf" => 256,
        "ab67616d0000e1a3" | "ab6766630000db5b" | "ab6775700000ee85" | "ab67fb8200005caf" => 300,
        "ab67616d00001e02" | "ab67706c0000da84" | "ab67656300005f1f" => 300,
        "ab67616100005174" | "ab6761610000939b" | "ab67757000003b82" => 320,
        "ab67616d0000b273" | "ab67616d0000aa54" | "ab6765630000eeee" | "ab6761610000e5eb" | "ab67706c0000d72c"
        | "ab6765630000ba8a" => 640,
        _ => return None,
    })
}

impl Facts {
    pub fn load(root: &Path, day: &str) -> Self {
        let read = |name: &str| std::fs::read(root.join("inputs").join(name)).ok();
        let mut facts: Self =
            read(&format!("{day}.json")).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        facts.settings = read("settings.json").and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        facts
    }

    /// The picture named by the capture, otherwise the one recorded for the entity.
    pub fn images(&self, uri: &str, url: &str) -> ImageSet {
        let known = self.pictures.get(uri).map_or(&[][..], Vec::as_slice);
        if !url.is_empty() {
            return ImageSet::from_vec(vec![Image::new(url, None, None)]);
        }
        ImageSet::from_vec(known.iter().map(|u| Image::new(u.as_str(), side(u), side(u))).collect())
    }

    pub fn color(&self, url: &str) -> Option<RgbColor> {
        let same = |u: &&String| motif(u).is_some_and(|m| Some(m) == motif(url));
        let hex = self.colors.get(url).or_else(|| self.colors.iter().find(|(u, _)| same(u)).map(|(_, c)| c))?;
        RgbColor::from_hex(hex)
    }

    pub fn account(&self, portrait: &str) -> Option<AccountProfile> {
        let p = &self.account;
        Some(AccountProfile {
            uri: Uri::from_api(&p.uri)?,
            username: p.username.as_str().into(),
            display_name: p.name.as_str().into(),
            product: p.product.as_deref().map(Into::into),
            images: self.images(&p.uri, portrait),
            ..Default::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_picture_in_two_sizes_is_the_same_motif() {
        let small = "https://i.scdn.co/image/ab67616d00004851aaaaaaaaaaaaaaaaaaaaaaaa";
        let large = "https://i.scdn.co/image/ab67616d0000b273aaaaaaaaaaaaaaaaaaaaaaaa";
        assert_eq!(motif(small), motif(large));
        assert!(motif(small).is_some());
        assert_eq!((side(small), side(large)), (Some(64), Some(640)));
        assert_eq!(motif("https://mosaic.scdn.co/60/abc"), motif("https://mosaic.scdn.co/640/abc"));
        assert_eq!(side("https://mosaic.scdn.co/300/abc"), Some(300));
        assert_eq!(motif("https://i.scdn.co/image/0123456789012345678901234567890123456789"), None);
        let facts = Facts { colors: [(small.to_string(), "#010203".to_string())].into(), ..Default::default() };
        assert_eq!(facts.color(large), Some(RgbColor::new(1, 2, 3)));
    }
}
