//! UI-library-independent and network-independent domain types for gravify Extension API v1.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Limits applied to declarative UI trees returned by extensions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UiTreeLimits {
    pub max_depth: usize,
    pub max_nodes: usize,
    pub max_text_len: usize,
    /// Aggregate UTF-8 byte cap across all strings in a single rendered UI tree.
    pub max_total_text_bytes: usize,
    /// Maximum allowed flex gap in logical pixels.
    pub max_gap: u16,
    /// Maximum allowed image width or height in logical pixels.
    pub max_image_dim: u16,
}

impl Default for UiTreeLimits {
    fn default() -> Self {
        Self {
            max_depth: 32,
            max_nodes: 1_000,
            max_text_len: 4_096,
            max_total_text_bytes: 64 * 1024,
            max_gap: 64,
            max_image_dim: 1_024,
        }
    }
}

/// Validation errors for declarative UI trees, themes, commands, menus, and playback commands.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ValidationError {
    #[error("field '{field}' must not be empty")]
    EmptyField { field: &'static str },

    #[error("field '{field}' exceeds maximum length of {max_len} characters")]
    FieldTooLong { field: &'static str, max_len: usize },

    #[error("field '{field}' contains disallowed control or bidirectional override characters")]
    DisallowedCharacters { field: &'static str },

    #[error("field '{field}' has invalid identifier '{value}'")]
    InvalidIdentifier { field: &'static str, value: String },

    #[error("UI tree exceeds maximum nesting depth of {max_depth}")]
    UiDepthExceeded { max_depth: usize },

    #[error("UI tree exceeds maximum node count of {max_nodes}")]
    UiNodeCountExceeded { max_nodes: usize },

    #[error("UI tree total text size exceeds maximum of {max_bytes} bytes")]
    UiTextBudgetExceeded { max_bytes: usize },

    #[error("UI dimension '{field}' value {value} is outside allowed range {min}..={max}")]
    InvalidUiDimension {
        field: &'static str,
        value: u16,
        min: u16,
        max: u16,
    },

    #[error("invalid Spotify image id '{0}': expected a Spotify image hash or 'spotify:image:<id>' (URLs and file paths are forbidden)")]
    InvalidSpotifyImageId(String),

    #[error("invalid Spotify URI '{0}': expected 'spotify:<type>:<id>'")]
    InvalidSpotifyUri(String),

    #[error("invalid menu target '{0}': expected one of track, album, artist, playlist, player")]
    InvalidMenuTarget(String),

    #[error("invalid theme token key '{0}': use dotted lowercase identifiers like 'bg.base' or 'radius.md'")]
    InvalidThemeTokenKey(String),

    #[error("invalid theme color value '{0}': expected '#RGB', '#RRGGBB', or '#RRGGBBAA' (opaque primary tokens require alpha >= 0xCC)")]
    InvalidThemeColor(String),

    #[error("invalid theme numeric value {0}: expected a finite number within token bounds")]
    InvalidThemeNumber(String),

    #[error("invalid volume {0}: expected a finite number in 0.0..=1.0")]
    InvalidVolume(String),

    #[error("invalid repeat mode '{0}': expected 'off', 'track', or 'context'")]
    InvalidRepeatMode(String),
}

/// Registered command specification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandSpec {
    pub id: String,
    pub title: String,
    pub shortcut: Option<String>,
    #[serde(default)]
    pub button: Option<ButtonLocation>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ButtonLocation {
    Navigation,
    Player,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MenuCondition {
    Single,
    Multiple,
    Saved,
    Unsaved,
    Playing,
    Paused,
}

/// Supported context menu targets in API v1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MenuTarget {
    Track,
    Album,
    Artist,
    Playlist,
    Player,
}

impl MenuTarget {
    pub fn parse(raw: &str) -> Result<Self, ValidationError> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "track" => Ok(Self::Track),
            "album" => Ok(Self::Album),
            "artist" => Ok(Self::Artist),
            "playlist" => Ok(Self::Playlist),
            "player" => Ok(Self::Player),
            other => Err(ValidationError::InvalidMenuTarget(other.to_owned())),
        }
    }
}

/// Registered context menu item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MenuItemSpec {
    pub id: String,
    pub target: MenuTarget,
    pub label: String,
    #[serde(default)]
    pub when: Option<MenuCondition>,
}

/// Target metadata passed into a context menu callback when the user clicks the item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MenuContext {
    pub target: MenuTarget,
    pub uri: Option<String>,
    pub id: Option<String>,
    pub name: Option<String>,
}

/// Validated Spotify image identifier (never an arbitrary URL or filesystem path).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SpotifyImageId(String);

impl SpotifyImageId {
    /// Validates and constructs a `SpotifyImageId`.
    ///
    /// Accepts either `"spotify:image:<id>"` or a raw Spotify image/media ID
    /// (16..=64 ASCII alphanumeric characters, e.g. 40-char mosaic hash or 22-char base62 ID).
    pub fn parse(raw: &str) -> Result<Self, ValidationError> {
        if raw != raw.trim() || raw.is_empty() {
            return Err(ValidationError::InvalidSpotifyImageId(raw.to_owned()));
        }
        let body = raw.strip_prefix("spotify:image:").unwrap_or(raw);
        if body.len() < 16 || body.len() > 64 {
            return Err(ValidationError::InvalidSpotifyImageId(raw.to_owned()));
        }
        if !body.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err(ValidationError::InvalidSpotifyImageId(raw.to_owned()));
        }
        Ok(Self(raw.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Cross-axis alignment hint for declarative `Row` and `Column` containers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Align {
    #[default]
    Start,
    Center,
    End,
    Stretch,
}

/// Semantic text style for declarative `Text` nodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextStyle {
    Heading,
    Subheading,
    #[default]
    Body,
    Muted,
    Monospace,
}

/// Visual emphasis for declarative `Button` nodes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ButtonVariant {
    Primary,
    #[default]
    Secondary,
    Ghost,
}

/// Single row item inside a declarative `List` node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListItem {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub subtitle: Option<String>,
    #[serde(default)]
    pub image: Option<SpotifyImageId>,
    #[serde(default)]
    pub trailing: Option<String>,
}

/// Declarative, UI-toolkit-independent widget tree node returned by extension pages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum UiNode {
    Row {
        #[serde(default)]
        gap: Option<u16>,
        #[serde(default)]
        align: Option<Align>,
        #[serde(default)]
        children: Vec<UiNode>,
    },
    Column {
        #[serde(default)]
        gap: Option<u16>,
        #[serde(default)]
        align: Option<Align>,
        #[serde(default)]
        children: Vec<UiNode>,
    },
    Text {
        text: String,
        #[serde(default)]
        style: TextStyle,
    },
    Image {
        #[serde(rename = "spotifyId")]
        spotify_id: SpotifyImageId,
        #[serde(default)]
        alt: Option<String>,
        #[serde(default)]
        width: Option<u16>,
        #[serde(default)]
        height: Option<u16>,
    },
    Button {
        id: String,
        label: String,
        #[serde(default)]
        variant: ButtonVariant,
        #[serde(default)]
        disabled: bool,
    },
    List {
        #[serde(default)]
        items: Vec<ListItem>,
    },
    Input {
        id: String,
        #[serde(default)]
        value: String,
        #[serde(default)]
        placeholder: Option<String>,
        #[serde(default)]
        label: Option<String>,
        #[serde(default)]
        disabled: bool,
    },
}

impl UiNode {
    /// Validates tree depth, node count, aggregate text bytes, layout bounds, string bounds,
    /// and Spotify image IDs.
    pub fn validate(&self, limits: &UiTreeLimits) -> Result<(), ValidationError> {
        let mut count = 0usize;
        let mut total_bytes = 0usize;
        self.validate_rec(1, &mut count, &mut total_bytes, limits)
    }

    fn validate_rec(
        &self,
        depth: usize,
        count: &mut usize,
        total_bytes: &mut usize,
        limits: &UiTreeLimits,
    ) -> Result<(), ValidationError> {
        if depth > limits.max_depth {
            return Err(ValidationError::UiDepthExceeded {
                max_depth: limits.max_depth,
            });
        }
        *count += 1;
        if *count > limits.max_nodes {
            return Err(ValidationError::UiNodeCountExceeded {
                max_nodes: limits.max_nodes,
            });
        }

        let mut charge_bytes = |s: &str| -> Result<(), ValidationError> {
            *total_bytes = total_bytes.saturating_add(s.len());
            if *total_bytes > limits.max_total_text_bytes {
                return Err(ValidationError::UiTextBudgetExceeded {
                    max_bytes: limits.max_total_text_bytes,
                });
            }
            Ok(())
        };

        match self {
            UiNode::Row { gap, children, .. } | UiNode::Column { gap, children, .. } => {
                if let Some(g) = *gap {
                    if g > limits.max_gap {
                        return Err(ValidationError::InvalidUiDimension {
                            field: "gap",
                            value: g,
                            min: 0,
                            max: limits.max_gap,
                        });
                    }
                }
                for child in children {
                    child.validate_rec(depth + 1, count, total_bytes, limits)?;
                }
            }
            UiNode::Text { text, .. } => {
                check_multiline("text", text, limits.max_text_len)?;
                charge_bytes(text)?;
            }
            UiNode::Image {
                spotify_id,
                alt,
                width,
                height,
            } => {
                SpotifyImageId::parse(spotify_id.as_str())?;
                if let Some(w) = *width {
                    if w == 0 || w > limits.max_image_dim {
                        return Err(ValidationError::InvalidUiDimension {
                            field: "width",
                            value: w,
                            min: 1,
                            max: limits.max_image_dim,
                        });
                    }
                }
                if let Some(h) = *height {
                    if h == 0 || h > limits.max_image_dim {
                        return Err(ValidationError::InvalidUiDimension {
                            field: "height",
                            value: h,
                            min: 1,
                            max: limits.max_image_dim,
                        });
                    }
                }
                if let Some(alt_text) = alt {
                    check_single_line_len("alt", alt_text, 256)?;
                    charge_bytes(alt_text)?;
                }
            }
            UiNode::Button { id, label, .. } => {
                check_non_empty("id", id, 128)?;
                check_non_empty("label", label, 256)?;
                charge_bytes(id)?;
                charge_bytes(label)?;
            }
            UiNode::List { items } => {
                for item in items {
                    *count += 1;
                    if *count > limits.max_nodes {
                        return Err(ValidationError::UiNodeCountExceeded {
                            max_nodes: limits.max_nodes,
                        });
                    }
                    check_non_empty("item.id", &item.id, 128)?;
                    check_non_empty("item.title", &item.title, 256)?;
                    charge_bytes(&item.id)?;
                    charge_bytes(&item.title)?;
                    if let Some(ref sub) = item.subtitle {
                        check_single_line_len("item.subtitle", sub, 512)?;
                        charge_bytes(sub)?;
                    }
                    if let Some(ref img) = item.image {
                        SpotifyImageId::parse(img.as_str())?;
                    }
                    if let Some(ref trailing) = item.trailing {
                        check_single_line_len("item.trailing", trailing, 128)?;
                        charge_bytes(trailing)?;
                    }
                }
            }
            UiNode::Input {
                id,
                value,
                placeholder,
                label,
                ..
            } => {
                check_non_empty("id", id, 128)?;
                check_multiline("value", value, limits.max_text_len)?;
                charge_bytes(id)?;
                charge_bytes(value)?;
                if let Some(ref ph) = placeholder {
                    check_single_line_len("placeholder", ph, 256)?;
                    charge_bytes(ph)?;
                }
                if let Some(ref lbl) = label {
                    check_single_line_len("label", lbl, 256)?;
                    charge_bytes(lbl)?;
                }
            }
        }

        Ok(())
    }
}

/// Registered declarative page metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageSpec {
    pub id: String,
    pub title: String,
    pub icon: Option<String>,
}

/// User interaction dispatched from the UI back to an extension page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum PageAction {
    ButtonClick { id: String },
    InputChange { id: String, value: String },
    ListSelect { id: String },
}

/// Validated value for a theme token.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ThemeTokenValue {
    /// Hex color (`#RGB`, `#RRGGBB`, or `#RRGGBBAA`).
    Color(String),
    /// Bounded numeric scale (e.g. radius or spacing in logical px, `0.0..=128.0`).
    Number(f32),
}

/// Registered extension theme containing validated tokens.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThemeSpec {
    pub id: String,
    pub name: String,
    pub tokens: BTreeMap<String, ThemeTokenValue>,
}

/// Primary theme tokens that must remain largely opaque so themes cannot hide controls or text.
const OPAQUE_PRIMARY_COLOR_TOKENS: &[&str] = &[
    "bg.base",
    "bg.elevated",
    "text.primary",
    "accent.primary",
];

impl ThemeSpec {
    /// Validates theme metadata, token keys, hex colors, and numeric ranges.
    pub fn validate(&self) -> Result<(), ValidationError> {
        check_safe_identifier("theme.id", &self.id, 64)?;
        check_non_empty("theme.name", &self.name, 120)?;
        if self.tokens.len() > 256 {
            return Err(ValidationError::FieldTooLong {
                field: "theme.tokens",
                max_len: 256,
            });
        }
        for (key, value) in &self.tokens {
            validate_theme_token_key(key)?;
            match value {
                ThemeTokenValue::Color(hex) => {
                    let require_opaque = OPAQUE_PRIMARY_COLOR_TOKENS.contains(&key.as_str());
                    validate_hex_color(hex, require_opaque)?;
                }
                ThemeTokenValue::Number(n) => {
                    let max_val = if key.starts_with("radius.") || key.starts_with("spacing.") {
                        32.0
                    } else {
                        64.0
                    };
                    if !n.is_finite() || *n < 0.0 || *n > max_val {
                        return Err(ValidationError::InvalidThemeNumber(n.to_string()));
                    }
                }
            }
        }
        Ok(())
    }
}

fn validate_theme_token_key(key: &str) -> Result<(), ValidationError> {
    if key.is_empty()
        || key.len() > 64
        || key.starts_with('.')
        || key.ends_with('.')
        || key.contains("..")
    {
        return Err(ValidationError::InvalidThemeTokenKey(key.to_owned()));
    }
    if !key
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-')
    {
        return Err(ValidationError::InvalidThemeTokenKey(key.to_owned()));
    }
    Ok(())
}

fn validate_hex_color(hex: &str, require_opaque: bool) -> Result<(), ValidationError> {
    let Some(digits) = hex.strip_prefix('#') else {
        return Err(ValidationError::InvalidThemeColor(hex.to_owned()));
    };
    if !matches!(digits.len(), 3 | 6 | 8) || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(ValidationError::InvalidThemeColor(hex.to_owned()));
    }
    if require_opaque && digits.len() == 8 {
        let alpha = u8::from_str_radix(&digits[6..8], 16)
            .map_err(|_| ValidationError::InvalidThemeColor(hex.to_owned()))?;
        if alpha < 0xCC {
            return Err(ValidationError::InvalidThemeColor(hex.to_owned()));
        }
    }
    Ok(())
}

/// Severity level for toast notifications.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ToastLevel {
    #[default]
    Info,
    Success,
    Warning,
    Error,
}

/// Toast notification requested by an extension.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToastMessage {
    pub message: String,
    pub level: ToastLevel,
    pub duration_ms: u32,
}

/// Repeat mode exposed in playback state and control APIs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RepeatMode {
    #[default]
    Off,
    Track,
    Context,
}

impl RepeatMode {
    pub fn parse(raw: &str) -> Result<Self, ValidationError> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "off" => Ok(Self::Off),
            "track" => Ok(Self::Track),
            "context" => Ok(Self::Context),
            other => Err(ValidationError::InvalidRepeatMode(other.to_owned())),
        }
    }
}

/// Public track metadata shared with extensions holding `playback.read`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackInfo {
    pub uri: String,
    pub id: String,
    pub name: String,
    pub artists: Vec<String>,
    pub album: String,
    pub album_id: Option<String>,
    pub image_id: Option<SpotifyImageId>,
    pub duration_ms: u64,
    pub explicit: bool,
}

/// Playback transport state snapshot shared with extensions holding `playback.read`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackState {
    pub is_playing: bool,
    pub volume: f32,
    pub shuffle: bool,
    pub repeat: RepeatMode,
    pub position_ms: u64,
}

/// Queue summary shared with extensions holding `playback.read`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueSummary {
    pub current: Option<TrackInfo>,
    pub upcoming: Vec<TrackInfo>,
}

/// Reason a position sync event was emitted.
///
/// Continuous frame/timer ticks are intentionally absent so extensions cannot wake up every frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PositionSyncReason {
    Seek,
    TrackChange,
    PlayStateChange,
}

/// Position synchronization payload sent only on seek, track change, or play-state change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PositionSync {
    pub position_ms: u64,
    pub duration_ms: u64,
    pub reason: PositionSyncReason,
}

/// Playback control command emitted by an extension holding `playback.control`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum PlaybackCommand {
    Play,
    Pause,
    TogglePlay,
    Next,
    Previous,
    Seek { position_ms: u64 },
    SetVolume { volume: f32 },
    SetShuffle { enabled: bool },
    SetRepeat { mode: RepeatMode },
    AddToQueue { uri: String },
}

/// Events sent from the host application into enabled extensions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum AppEvent {
    TrackChanged(Option<TrackInfo>),
    PlaybackChanged(PlaybackState),
    QueueChanged(QueueSummary),
    PositionSynced(PositionSync),
}

/// Severity of an extension log message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Debug,
    Info,
    Warn,
    Error,
}

/// Fatal reason an extension runtime was stopped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum FaultReason {
    LoadFailed(String),
    SyntaxError(String),
    Timeout { phase: String, limit_ms: u64 },
    MemoryLimitExceeded { phase: String },
    MessageFlood { limit: usize },
    PermissionsEscalated { added: Vec<String> },
    RuntimePanicked(String),
}

/// Lifecycle status of a registered extension.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExtensionStatus {
    Disabled,
    Running,
    Faulted(FaultReason),
}

/// Non-blocking events drained by the host application from [`crate::ExtensionHost`].
#[derive(Debug, Clone, PartialEq)]
pub enum HostEvent {
    ExtensionLoaded {
        id: String,
        name: String,
        version: String,
    },
    ExtensionReloaded {
        id: String,
        name: String,
        version: String,
    },
    ExtensionDisabled {
        id: String,
    },
    ExtensionFaulted {
        id: String,
        reason: FaultReason,
    },
    /// All commands, menus, pages, and themes belonging to `extension_id` must be removed.
    ExtensionStateCleared {
        extension_id: String,
    },
    /// Non-fatal exception inside a handler callback or stack overflow.
    RuntimeError {
        extension_id: String,
        phase: String,
        message: String,
    },
    CommandRegistered {
        extension_id: String,
        command: CommandSpec,
    },
    CommandUnregistered {
        extension_id: String,
        command_id: String,
    },
    MenuItemRegistered {
        extension_id: String,
        item: MenuItemSpec,
    },
    MenuItemUnregistered {
        extension_id: String,
        menu_id: String,
    },
    PageRegistered {
        extension_id: String,
        page: PageSpec,
    },
    PageUnregistered {
        extension_id: String,
        page_id: String,
    },
    PageRendered {
        extension_id: String,
        page_id: String,
        root: UiNode,
    },
    ThemeRegistered {
        extension_id: String,
        theme: ThemeSpec,
    },
    ThemeUnregistered {
        extension_id: String,
        theme_id: String,
    },
    ToastShown {
        extension_id: String,
        toast: ToastMessage,
    },
    PlaybackCommand {
        extension_id: String,
        command: PlaybackCommand,
    },
    Log {
        extension_id: String,
        level: LogLevel,
        message: String,
    },
}

/// Validates a Spotify track or episode URI (`spotify:track:<22-char>` or `spotify:episode:<22-char>`).
pub fn validate_playable_spotify_uri(uri: &str) -> Result<(), ValidationError> {
    if uri != uri.trim() {
        return Err(ValidationError::InvalidSpotifyUri(uri.to_owned()));
    }
    let mut parts = uri.split(':');
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some("spotify"), Some("track" | "episode"), Some(id), None)
            if (16..=32).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric()) =>
        {
            Ok(())
        }
        _ => Err(ValidationError::InvalidSpotifyUri(uri.to_owned())),
    }
}

fn is_bidi_control(c: char) -> bool {
    matches!(
        c,
        '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}' | '\u{061C}'
    )
}

fn is_disallowed_single_line_char(c: char) -> bool {
    c.is_control() || is_bidi_control(c)
}

fn is_disallowed_multiline_char(c: char) -> bool {
    (c.is_control() && !matches!(c, '\n' | '\r' | '\t')) || is_bidi_control(c)
}

pub(crate) fn check_non_empty(
    field: &'static str,
    value: &str,
    max_len: usize,
) -> Result<(), ValidationError> {
    if value.trim().is_empty() {
        return Err(ValidationError::EmptyField { field });
    }
    check_single_line_len(field, value, max_len)
}

pub(crate) fn check_single_line_len(
    field: &'static str,
    value: &str,
    max_len: usize,
) -> Result<(), ValidationError> {
    if value.chars().count() > max_len {
        return Err(ValidationError::FieldTooLong { field, max_len });
    }
    if value.chars().any(is_disallowed_single_line_char) {
        return Err(ValidationError::DisallowedCharacters { field });
    }
    Ok(())
}

pub(crate) fn check_multiline(
    field: &'static str,
    value: &str,
    max_len: usize,
) -> Result<(), ValidationError> {
    if value.chars().count() > max_len {
        return Err(ValidationError::FieldTooLong { field, max_len });
    }
    if value.chars().any(is_disallowed_multiline_char) {
        return Err(ValidationError::DisallowedCharacters { field });
    }
    Ok(())
}

pub(crate) fn check_safe_identifier(
    field: &'static str,
    value: &str,
    max_len: usize,
) -> Result<(), ValidationError> {
    if value.is_empty() || value.len() > max_len {
        return Err(ValidationError::InvalidIdentifier {
            field,
            value: value.to_owned(),
        });
    }
    if !value
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    {
        return Err(ValidationError::InvalidIdentifier {
            field,
            value: value.to_owned(),
        });
    }
    Ok(())
}

pub(crate) fn check_icon_name(icon: &str) -> Result<(), ValidationError> {
    if icon.is_empty() || icon.len() > 64 {
        return Err(ValidationError::InvalidIdentifier {
            field: "page.icon",
            value: icon.to_owned(),
        });
    }
    if !icon
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'))
    {
        return Err(ValidationError::InvalidIdentifier {
            field: "page.icon",
            value: icon.to_owned(),
        });
    }
    Ok(())
}
