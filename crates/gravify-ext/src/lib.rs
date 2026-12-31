//! Sandboxed user extension runtime for gravify.
//!
//! `gravify-ext` runs JavaScript extensions on isolated background worker threads powered by
//! QuickJS-NG (`rquickjs`), with zero dependency on any UI library or network stack.

pub mod host;
pub mod manifest;
pub mod net;
pub mod permissions;
pub mod signal;
pub mod storage;
pub mod types;
pub mod watcher;
pub mod worker;

pub use host::{ExtensionHost, ExtensionRegistry, HostConfig, HostError};
pub use manifest::{
    load_extension_dir, normalize_relative_entry_path, parse_manifest_str, validate_extension_id,
    ExtensionManifest, LoadedExtension, ManifestError, ManifestLimits,
};
pub use net::{
    is_forbidden_ip, is_forbidden_local_host, is_spotify_host, validate_declared_host,
    validate_fetch_url, DisabledFetcher, DnsResolver, FetchCancelToken, HttpFetchError,
    HttpFetcher, HttpMethod, HttpRequest, HttpResponse, NetError, SafeFetcher, StaticDnsResolver,
    SystemDnsResolver, ValidatedUrl, VerifiedIp, VerifiedSocketAddr,
};
pub use permissions::{
    Permission, PermissionDenied, PermissionError, PermissionSet, CURRENT_API_VERSION,
    STATIC_PERMISSION_NAMES,
};
pub use signal::{Said, Signal};
#[doc(hidden)]
pub use storage::DISK;
pub use storage::{wait_for_stores, ExtensionStorage, StorageError, StorageLimits};
pub use types::{
    Align, AppEvent, ButtonLocation, ButtonVariant, MenuCondition, CommandSpec, ExtensionStatus, FaultReason, HostEvent,
    ListItem, LogLevel, MenuContext, MenuItemSpec, MenuTarget, PageAction, PageSpec,
    PlaybackCommand, PlaybackState, PositionSync, PositionSyncReason, QueueSummary, RepeatMode,
    SpotifyImageId, TextStyle, ThemeSpec, ThemeTokenValue, ToastLevel, ToastMessage, TrackInfo,
    UiNode, UiTreeLimits, ValidationError,
};
pub use watcher::{ExtensionWatcher, WatchError, DEFAULT_DEBOUNCE};
pub use worker::RuntimeLimits;
