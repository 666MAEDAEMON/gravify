//! Extension permissions and default-deny enforcement.

use std::collections::BTreeSet;
use std::fmt;

use thiserror::Error;

use crate::net::{validate_declared_host, NetError};

/// Current gravify extension API version supported by this host.
pub const CURRENT_API_VERSION: u32 = 1;

/// All static (non-parameterized) permission names accepted in `manifest.json`.
pub const STATIC_PERMISSION_NAMES: &[&str] = &[
    "playback.read",
    "playback.control",
    "ui.commands",
    "ui.menus",
    "ui.pages",
    "ui.toasts",
    "theme.write",
    "storage.local",
];

/// A single validated capability grant for an extension.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Permission {
    /// Read track metadata, playback state, queue summary, and seek/change position syncs.
    PlaybackRead,
    /// Control playback (play, pause, next, prev, seek, volume, shuffle, repeat, add to queue).
    PlaybackControl,
    /// Register commands in the command palette / shortcut table.
    UiCommands,
    /// Register items in track, album, artist, playlist, and player context menus.
    UiMenus,
    /// Register declarative UI pages.
    UiPages,
    /// Display toast notifications.
    UiToasts,
    /// Register validated theme token sets.
    ThemeWrite,
    /// Read and write per-extension local key-value storage.
    StorageLocal,
    /// Issue HTTPS requests to a single declared hostname (lowercase DNS name).
    NetFetch(String),
}

/// Errors encountered while parsing or validating permission declarations.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum PermissionError {
    #[error(
        "unknown permission '{permission}'. Valid permissions are: {}, or 'net.fetch:<hostname>'",
        STATIC_PERMISSION_NAMES.join(", ")
    )]
    Unknown { permission: String },

    #[error("invalid host in permission '{permission}': {source}")]
    InvalidNetHost {
        permission: String,
        #[source]
        source: NetError,
    },
}

/// Runtime permission refusal returned to an extension or caller.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
#[error("permission denied: '{required}' is not granted to this extension")]
pub struct PermissionDenied {
    pub required: String,
}

impl Permission {
    /// Parses a permission string from a manifest or runtime check.
    ///
    /// Unknown permissions and forbidden `net.fetch` targets are rejected.
    pub fn parse(raw: &str) -> Result<Self, PermissionError> {
        let trimmed = raw.trim();
        match trimmed {
            "playback.read" => Ok(Self::PlaybackRead),
            "playback.control" => Ok(Self::PlaybackControl),
            "ui.commands" => Ok(Self::UiCommands),
            "ui.menus" => Ok(Self::UiMenus),
            "ui.pages" => Ok(Self::UiPages),
            "ui.toasts" => Ok(Self::UiToasts),
            "theme.write" => Ok(Self::ThemeWrite),
            "storage.local" => Ok(Self::StorageLocal),
            other => {
                if let Some(host) = other.strip_prefix("net.fetch:") {
                    let normalized = validate_declared_host(host).map_err(|source| {
                        PermissionError::InvalidNetHost {
                            permission: raw.to_owned(),
                            source,
                        }
                    })?;
                    Ok(Self::NetFetch(normalized))
                } else {
                    Err(PermissionError::Unknown {
                        permission: raw.to_owned(),
                    })
                }
            }
        }
    }

    /// Canonical string form of this permission.
    pub fn as_canonical(&self) -> String {
        match self {
            Self::PlaybackRead => "playback.read".to_owned(),
            Self::PlaybackControl => "playback.control".to_owned(),
            Self::UiCommands => "ui.commands".to_owned(),
            Self::UiMenus => "ui.menus".to_owned(),
            Self::UiPages => "ui.pages".to_owned(),
            Self::UiToasts => "ui.toasts".to_owned(),
            Self::ThemeWrite => "theme.write".to_owned(),
            Self::StorageLocal => "storage.local".to_owned(),
            Self::NetFetch(host) => format!("net.fetch:{host}"),
        }
    }
}

impl fmt::Display for Permission {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.as_canonical())
    }
}

/// Set of permissions granted to a loaded extension.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PermissionSet {
    grants: BTreeSet<Permission>,
}

impl PermissionSet {
    /// Creates an empty (deny-all) permission set.
    pub fn empty() -> Self {
        Self::default()
    }

    /// Parses and validates a list of raw permission strings.
    pub fn parse_list<S: AsRef<str>>(raw: &[S]) -> Result<Self, PermissionError> {
        let mut grants = BTreeSet::new();
        for item in raw {
            grants.insert(Permission::parse(item.as_ref())?);
        }
        Ok(Self { grants })
    }

    /// Returns `true` if `perm` is granted.
    pub fn has(&self, perm: &Permission) -> bool {
        self.grants.contains(perm)
    }

    /// Checks a typed permission, returning `PermissionDenied` if absent.
    pub fn check(&self, perm: &Permission) -> Result<(), PermissionDenied> {
        if self.has(perm) {
            Ok(())
        } else {
            Err(PermissionDenied {
                required: perm.as_canonical(),
            })
        }
    }

    /// Checks a raw permission name. Any unknown permission is always refused.
    pub fn check_raw(&self, raw: &str) -> Result<(), PermissionDenied> {
        match Permission::parse(raw) {
            Ok(perm) => self.check(&perm),
            Err(_) => Err(PermissionDenied {
                required: raw.to_owned(),
            }),
        }
    }

    /// Returns all hostnames allowed by `net.fetch:<host>` grants.
    pub fn allowed_fetch_hosts(&self) -> Vec<String> {
        self.grants
            .iter()
            .filter_map(|p| match p {
                Permission::NetFetch(host) => Some(host.clone()),
                _ => None,
            })
            .collect()
    }

    /// Returns `true` if `host` (case-insensitive) is explicitly granted via `net.fetch:<host>`.
    pub fn allows_fetch_host(&self, host: &str) -> bool {
        let lower = host.to_ascii_lowercase();
        self.grants.contains(&Permission::NetFetch(lower))
    }

    /// Iterates over all granted permissions in canonical order.
    pub fn iter(&self) -> impl Iterator<Item = &Permission> {
        self.grants.iter()
    }

    /// Returns the number of granted permissions.
    pub fn len(&self) -> usize {
        self.grants.len()
    }

    /// Returns `true` if no permissions are granted.
    pub fn is_empty(&self) -> bool {
        self.grants.is_empty()
    }
}

impl FromIterator<Permission> for PermissionSet {
    fn from_iter<T: IntoIterator<Item = Permission>>(iter: T) -> Self {
        Self {
            grants: iter.into_iter().collect(),
        }
    }
}
