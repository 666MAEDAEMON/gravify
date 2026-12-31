//! What a build is called, and which builds a copy follows.

use serde::{Deserialize, Serialize};
use std::fmt;

/// The version of this build. A nightly one gets its own from the release script.
pub const BUILD: &str = match option_env!("GRAVIFY_BUILD_VERSION") {
    Some(stamped) => stamped,
    None => env!("CARGO_PKG_VERSION"),
};

/// `1.2.3`, or `1.2.3-nightly.202612301845` with the minute of the build in UTC. A nightly build comes before the
/// release that it leads to.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Version {
    numbers: [u32; 3],
    kind: Kind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Nightly(u64),
    Release,
}

impl Version {
    /// Reads `1.2.3`, `v1.2.3` and nightly versions. Nothing else is published, so nothing else is read.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.strip_prefix('v').unwrap_or(text);
        let (numbers, kind) = match text.split_once("-nightly.") {
            Some((numbers, stamp)) => (numbers, Kind::Nightly(number(stamp)?)),
            None => (text, Kind::Release),
        };
        let mut parts = numbers.split('.').map(|p| number(p)?.try_into().ok());
        let numbers = [parts.next()??, parts.next()??, parts.next()??];
        parts.next().is_none().then_some(Self { numbers, kind })
    }

    pub fn is_nightly(&self) -> bool {
        self.kind != Kind::Release
    }
}

/// Digits only: `parse` alone would also take a sign.
fn number(text: &str) -> Option<u64> {
    text.bytes().all(|b| b.is_ascii_digit()).then(|| text.parse().ok())?
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [major, minor, patch] = self.numbers;
        write!(f, "{major}.{minor}.{patch}")?;
        match self.kind {
            Kind::Nightly(stamp) => write!(f, "-nightly.{stamp}"),
            Kind::Release => Ok(()),
        }
    }
}

impl TryFrom<String> for Version {
    type Error = &'static str;
    fn try_from(text: String) -> Result<Self, Self::Error> {
        Self::parse(&text).ok_or("not a version")
    }
}

impl From<Version> for String {
    fn from(version: Version) -> Self {
        version.to_string()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    /// The latest release.
    #[default]
    Stable,
    /// Every change: one release that is replaced each time.
    Nightly,
}

impl Channel {
    /// What a build follows until the user chooses.
    pub fn of(build: &Version) -> Self {
        if build.is_nightly() {
            Self::Nightly
        } else {
            Self::Stable
        }
    }

    /// Whether somebody who runs `current` and follows this channel gets `offered`. Only what is newer, except right
    /// after a switch: a nightly build is older than the release it leads to, and a release has other numbers than
    /// the nightly builds, so any other version is taken then.
    pub fn takes(self, current: &Version, offered: &Version) -> bool {
        if offered.is_nightly() != (self == Self::Nightly) {
            return false;
        }
        if Self::of(current) == self {
            offered > current
        } else {
            offered != current
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    #[test]
    fn versions_are_numbers() {
        assert!(v("v0.10.0") > v("0.9.9"));
        for bad in ["1.2", "1.2.3.4", "1.2.3-beta", "1.2.3-nightly.", "1.2.+3", "1.2.3-nightly.x", "x", ""] {
            assert_eq!(Version::parse(bad), None, "{bad}");
        }
        for text in ["1.2.3", "0.1.0-nightly.202612301845"] {
            assert_eq!(v(text).to_string(), text);
        }
    }

    #[test]
    fn a_nightly_build_lies_between_two_releases() {
        assert!(v("0.1.0") < v("0.1.1-nightly.1") && v("0.1.1-nightly.1") < v("0.1.1"));
        assert!(v("0.1.1-nightly.9") < v("0.1.1-nightly.10"));
        assert!(Version::parse(BUILD).is_some(), "the updater needs to know what it replaces");
    }

    #[test]
    fn a_channel_takes_what_is_newer_and_after_a_switch_what_is_different() {
        let (stable, nightly) = (Channel::Stable, Channel::Nightly);
        assert!(stable.takes(&v("0.1.0"), &v("0.2.0")));
        assert!(!stable.takes(&v("0.1.0"), &v("0.1.0")));
        assert!(!stable.takes(&v("0.2.0"), &v("0.1.0")), "no way back");
        assert!(nightly.takes(&v("0.2.0-nightly.1"), &v("0.2.0-nightly.2")));
        assert!(!nightly.takes(&v("0.2.0-nightly.2"), &v("0.2.0-nightly.1")));
        assert!(stable.takes(&v("0.2.0-nightly.2"), &v("0.1.0")), "from nightly to the release before it");
        assert!(nightly.takes(&v("0.2.0"), &v("0.2.0-nightly.2")), "from the release to the nightly before it");
        assert!(
            !stable.takes(&v("0.1.0"), &v("0.2.0-nightly.1")) && !nightly.takes(&v("0.1.0-nightly.1"), &v("0.2.0"))
        );
        assert_eq!([Channel::of(&v("0.1.0")), Channel::of(&v("0.1.0-nightly.1"))], [stable, nightly]);
    }
}
