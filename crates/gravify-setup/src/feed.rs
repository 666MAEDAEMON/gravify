//! Where releases are found, and what an answer has to look like. The list comes from GitHub, which asks nobody to
//! sign in for it.

use crate::package::{hex, is_file_for, FEED, LARGEST};
use crate::version::{Channel, Version};
use reqwest::Url;
use serde::{Deserialize, Serialize};

const API: &str = "https://api.github.com/repos/LoreanXavier/gravify/releases/";
const FILES: &str = "https://github.com/LoreanXavier/gravify/releases/";
/// Notes and a list of files take some kilobytes.
pub(crate) const LONGEST_ANSWER: usize = 1 << 20;

/// The one place updates come from. A redirect may only lead to where GitHub keeps files.
#[derive(Clone, Debug)]
pub struct Source {
    api: String,
    files: String,
    local: bool,
}

impl Default for Source {
    fn default() -> Self {
        Self { api: API.into(), files: FILES.into(), local: false }
    }
}

impl Source {
    /// A server on this computer, for tests.
    #[cfg(any(test, feature = "lab"))]
    pub fn local(address: &str) -> Option<Self> {
        let url = Url::parse(address).ok()?;
        let here = url.scheme() == "http" && url.host_str() == Some("127.0.0.1") && address.ends_with('/');
        here.then(|| Self { api: address.into(), files: address.into(), local: true })
    }

    pub fn is_local(&self) -> bool {
        self.local
    }

    pub fn feed(&self, channel: Channel) -> String {
        // The latest one is never a nightly: those are marked as not finished.
        let name = match channel {
            Channel::Stable => "latest",
            Channel::Nightly => "tags/nightly",
        };
        format!("{}{name}", self.api)
    }

    /// Whether something in a release may be fetched or opened.
    fn has(&self, address: &str) -> bool {
        // Read as an address first: `..` and other ways out are gone then.
        Url::parse(address).is_ok_and(|url| url.as_str().starts_with(&self.files) && url.username().is_empty())
    }

    pub fn may_redirect(&self, to: &Url) -> bool {
        let github = |host: &str| host == "github.com" || host.ends_with(".githubusercontent.com");
        if self.local {
            return to.as_str().starts_with(&self.files);
        }
        to.scheme() == "https" && to.port().is_none() && to.username().is_empty() && to.host_str().is_some_and(github)
    }
}

/// What a channel offers right now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    pub version: Version,
    /// The page that describes it.
    pub page: String,
    /// What the program for this computer is taken from. Without it there is only the page.
    pub file: Option<File>,
    /// The signed list. There whenever `file` is.
    pub feed: Option<File>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct File {
    pub url: String,
    pub size: u64,
    /// SHA-256, as GitHub computed it when it was uploaded. In hexadecimal digits.
    pub sha256: String,
}

#[derive(Deserialize)]
struct Answer {
    tag_name: String,
    name: Option<String>,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    size: u64,
    digest: Option<String>,
}

/// What stands before the version in the title of a release.
const TITLE: &str = "gravify ";

impl File {
    /// Whether it is ours and can be checked.
    fn is_sound(&self, source: &Source) -> bool {
        self.size > 0 && self.size <= LARGEST && source.has(&self.url) && hex::read::<32>(&self.sha256).is_some()
    }
}

impl Release {
    /// Asked again for what was kept on the disk: others can write there.
    pub(crate) fn is_sound(&self, source: &Source) -> bool {
        source.has(&self.page) && [&self.file, &self.feed].into_iter().flatten().all(|f| f.is_sound(source))
    }

    /// Reads GitHub's answer. `None` for everything that is not a release of ours on `channel`.
    pub fn read(answer: &[u8], source: &Source, channel: Channel, platform: Option<&str>) -> Option<Self> {
        let answer: Answer = serde_json::from_slice(answer).ok()?;
        // The tag of the nightly release never changes, so its name says which build it is.
        let version = Version::parse(&answer.tag_name)
            .or_else(|| Version::parse(answer.name.as_deref()?.strip_prefix(TITLE)?))?;
        let nightly = channel == Channel::Nightly;
        if answer.draft || version.is_nightly() != nightly || answer.prerelease != nightly {
            return None;
        }
        let page = source.has(&answer.html_url).then(|| answer.html_url.clone())?;
        let find = |is: &dyn Fn(&str) -> bool| {
            let asset = answer.assets.iter().find(|a| is(&a.name))?;
            let sha256 = asset.digest.as_deref()?.strip_prefix("sha256:")?.to_owned();
            let file = File { url: asset.browser_download_url.clone(), size: asset.size, sha256 };
            file.is_sound(source).then_some(file)
        };
        let file = platform.and_then(|p| find(&|name| is_file_for(p, name)));
        let feed = find(&|name| name == FEED);
        let (file, feed) = file.zip(feed).unzip();
        Some(Self { version, page, file, feed })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ABC: &str = "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    fn answer(change: impl Fn(&mut serde_json::Value)) -> Vec<u8> {
        let mut answer = serde_json::json!({
            "tag_name": "v0.3.0", "name": "gravify 0.3.0", "html_url": format!("{FILES}tag/v0.3.0"),
            "draft": false, "prerelease": false,
            "assets": [
                {"name": "gravify-setup.exe", "browser_download_url": "x", "size": 1, "digest": null},
                {"name": "gravify-portable.zip", "size": 3, "digest": ABC,
                 "browser_download_url": format!("{FILES}download/v0.3.0/gravify-portable.zip")},
                {"name": "feed.json", "size": 2, "digest": ABC,
                 "browser_download_url": format!("{FILES}download/v0.3.0/feed.json")},
            ]
        });
        change(&mut answer);
        answer.to_string().into_bytes()
    }

    fn read(answer: &[u8], channel: Channel) -> Option<Release> {
        Release::read(answer, &Source::default(), channel, Some("windows-x86_64"))
    }

    #[test]
    fn a_release_of_ours_is_read() {
        let release = read(&answer(|_| {}), Channel::Stable).unwrap();
        assert_eq!(release.version.to_string(), "0.3.0");
        assert_eq!((release.file.unwrap().size, release.feed.unwrap().size), (3, 2));
        let other = Release::read(&answer(|_| {}), &Source::default(), Channel::Stable, None).unwrap();
        assert_eq!(other.file, None, "a computer without a program of ours still learns of the page");
    }

    #[test]
    fn files_that_cannot_be_checked_or_lie_elsewhere_are_not_used() {
        type Change = fn(&mut serde_json::Value);
        let bad: [Change; 6] = [
            |a| a["assets"][1]["digest"] = serde_json::Value::Null,
            |a| a["assets"][1]["digest"] = "md5:abc".into(),
            |a| a["assets"][1]["size"] = (LARGEST + 1).into(),
            |a| a["assets"][1]["browser_download_url"] = "https://example.com/a.zip".into(),
            |a| a["assets"][1]["browser_download_url"] = format!("{FILES}../../../other/a.zip").into(),
            |a| a["assets"][1]["browser_download_url"] = FILES.replace("https", "http").into(),
        ];
        for change in bad {
            assert_eq!(read(&answer(change), Channel::Stable).unwrap().file, None);
            // The same with the list.
            let list = answer(|a| {
                a["assets"].as_array_mut().unwrap().swap(1, 2);
                change(a);
            });
            let release = read(&list, Channel::Stable).unwrap();
            assert_eq!((release.file, release.feed), (None, None), "neither is of use alone");
        }
        for change in [
            |a: &mut serde_json::Value| a["draft"] = true.into(),
            |a: &mut serde_json::Value| a["html_url"] = "file:///c".into(),
        ] {
            assert_eq!(read(&answer(change), Channel::Stable), None);
        }
        assert_eq!(read(b"rate limited", Channel::Stable), None);
    }

    #[test]
    fn each_channel_reads_only_its_own_builds() {
        let nightly = answer(|a| {
            a["tag_name"] = "nightly".into();
            a["name"] = "gravify 0.3.0-nightly.202612301845".into();
            a["prerelease"] = true.into();
        });
        assert!(read(&nightly, Channel::Nightly).unwrap().version.is_nightly());
        assert_eq!(read(&nightly, Channel::Stable), None);
        assert_eq!(read(&answer(|_| {}), Channel::Nightly), None);
        assert_eq!(read(&answer(|a| a["prerelease"] = true.into()), Channel::Stable), None);
    }

    #[test]
    fn the_release_script_writes_the_title_that_is_read_here() {
        let script = include_str!("../../../tools/publish.ps1");
        assert_eq!(script.matches(&format!("--title '{TITLE}$Version'")).count(), 2);
    }

    #[test]
    fn redirects_stay_at_github_and_on_https() {
        let source = Source::default();
        let may = |to: &str| source.may_redirect(&Url::parse(to).unwrap());
        assert!(may("https://release-assets.githubusercontent.com/a?b") && may("https://github.com/a"));
        for bad in [
            "http://github.com/a",
            "https://github.com.example.com/a",
            "https://evilgithubusercontent.com/a",
            "https://github.com:8443/a",
            "https://user@github.com/a",
            "http://127.0.0.1/a",
        ] {
            assert!(!may(bad), "{bad}");
        }
        for channel in [Channel::Stable, Channel::Nightly] {
            assert!(source.feed(channel).starts_with("https://api.github.com/repos/LoreanXavier/gravify/"));
        }
        for bad in ["http://example.com/", "https://127.0.0.1/", "http://127.0.0.1/a"] {
            assert!(Source::local(bad).is_none(), "{bad}");
        }
    }
}
