//! Manifest parsing, validation, and safe entry-file loading.

use std::fs::{self, File, OpenOptions};
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use semver::Version;
use serde::Deserialize;
use thiserror::Error;

use crate::permissions::{PermissionError, PermissionSet, CURRENT_API_VERSION};

/// Default file-size and field-length caps applied when loading an extension folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestLimits {
    /// Maximum allowed size of `manifest.json` in bytes (default 64 KiB).
    pub max_manifest_bytes: u64,
    /// Maximum allowed size of the entry JavaScript file in bytes (default 1 MiB).
    pub max_entry_bytes: u64,
    /// Maximum length of the extension `id`.
    pub max_id_len: usize,
    /// Maximum length of the extension `name`.
    pub max_name_len: usize,
}

impl Default for ManifestLimits {
    fn default() -> Self {
        Self { max_manifest_bytes: 64 * 1024, max_entry_bytes: 1024 * 1024, max_id_len: 64, max_name_len: 120 }
    }
}

/// Validated metadata for an extension.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtensionManifest {
    pub id: String,
    pub name: String,
    pub version: Version,
    /// Normalized forward-slash relative path inside the extension folder (e.g. `"main.js"`).
    pub main: String,
    pub permissions: PermissionSet,
    pub min_api_version: u32,
    pub description: Option<String>,
    pub author: Option<String>,
}

/// Validated extension manifest together with resolved entry file path and UTF-8 source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedExtension {
    pub manifest: ExtensionManifest,
    pub root_dir: PathBuf,
    pub entry_path: PathBuf,
    pub source: String,
}

#[derive(Debug, Deserialize)]
struct RawManifest {
    id: Option<String>,
    name: Option<String>,
    version: Option<String>,
    main: Option<String>,
    #[serde(default)]
    permissions: Option<Vec<String>>,
    #[serde(rename = "minApiVersion", alias = "min_api_version")]
    min_api_version: Option<u32>,
    description: Option<String>,
    author: Option<String>,
}

/// Errors produced when reading or validating an extension manifest and entry file.
#[derive(Debug, Error)]
pub enum ManifestError {
    #[error("extension folder '{}' does not exist or is not a directory", path.display())]
    InvalidExtensionDir { path: PathBuf },

    #[error("missing manifest.json in '{}'", dir.display())]
    MissingManifest { dir: PathBuf },

    #[error("could not read '{path}': {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("file '{path}' is {actual_bytes} bytes, exceeding the {max_bytes}-byte limit")]
    FileTooLarge { path: PathBuf, actual_bytes: u64, max_bytes: u64 },

    #[error("file '{path}' is not valid UTF-8: {source}")]
    InvalidUtf8 {
        path: PathBuf,
        #[source]
        source: std::string::FromUtf8Error,
    },

    #[error("manifest.json has invalid JSON at line {line}, column {column}: {message}")]
    InvalidJson { line: usize, column: usize, message: String },

    #[error("manifest.json is missing required field '{field}'")]
    MissingField { field: &'static str },

    #[error("invalid manifest field 'id' ('{value}'): {reason}")]
    InvalidId { value: String, reason: &'static str },

    #[error("invalid manifest field 'name': {reason}")]
    InvalidName { reason: &'static str },

    #[error("invalid manifest field 'version' ('{value}'): must be valid SemVer like '1.0.0' ({reason})")]
    InvalidVersion { value: String, reason: String },

    #[error("unsupported minApiVersion {requested}: must be between 1 and {supported}")]
    UnsupportedApiVersion { requested: u32, supported: u32 },

    #[error("invalid permission in manifest.json: {0}")]
    InvalidPermission(#[from] PermissionError),

    #[error("invalid entry path '{path}': {reason}")]
    InvalidEntryPath { path: String, reason: &'static str },

    #[error("path '{path}' escapes the extension folder (symlinks or junctions outside the folder are forbidden)")]
    PathEscapesDirectory { path: String },

    #[error("entry file '{path}' does not exist or is not a regular file")]
    EntryNotFound { path: String },
}

/// Windows reserved device basenames (case-insensitive) rejected as extension IDs.
const RESERVED_WIN_NAMES: &[&str] = &[
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8", "com9", "lpt1", "lpt2",
    "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// Validates an extension identifier (`id`).
pub fn validate_extension_id(id: &str, max_len: usize) -> Result<(), ManifestError> {
    if id.len() < 2 {
        return Err(ManifestError::InvalidId { value: id.to_owned(), reason: "must be at least 2 characters long" });
    }
    if id.len() > max_len {
        return Err(ManifestError::InvalidId { value: id.to_owned(), reason: "exceeds maximum length" });
    }
    let bytes = id.as_bytes();
    if !bytes[0].is_ascii_lowercase() && !bytes[0].is_ascii_digit() {
        return Err(ManifestError::InvalidId {
            value: id.to_owned(),
            reason: "must start with a lowercase ASCII letter or digit",
        });
    }
    if !bytes[bytes.len() - 1].is_ascii_lowercase() && !bytes[bytes.len() - 1].is_ascii_digit() {
        return Err(ManifestError::InvalidId {
            value: id.to_owned(),
            reason: "must end with a lowercase ASCII letter or digit",
        });
    }
    if !bytes.iter().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(*b, b'.' | b'-' | b'_')) {
        return Err(ManifestError::InvalidId {
            value: id.to_owned(),
            reason: "may only contain lowercase ASCII letters, digits, '.', '-', and '_'",
        });
    }
    if id.contains("..") {
        return Err(ManifestError::InvalidId {
            value: id.to_owned(),
            reason: "cannot contain consecutive dots ('..')",
        });
    }
    let stem = id.split('.').next().unwrap_or(id);
    if RESERVED_WIN_NAMES.contains(&stem) {
        return Err(ManifestError::InvalidId { value: id.to_owned(), reason: "uses a reserved Windows device name" });
    }
    Ok(())
}

/// Parses and validates `manifest.json` content without touching the filesystem.
pub fn parse_manifest_str(json: &str, limits: &ManifestLimits) -> Result<ExtensionManifest, ManifestError> {
    let raw: RawManifest = serde_json::from_str(json).map_err(|e| ManifestError::InvalidJson {
        line: e.line(),
        column: e.column(),
        message: e.to_string(),
    })?;

    let id = raw.id.ok_or(ManifestError::MissingField { field: "id" })?;
    validate_extension_id(&id, limits.max_id_len)?;

    let name = raw.name.ok_or(ManifestError::MissingField { field: "name" })?;
    let trimmed_name = name.trim();
    if trimmed_name.is_empty() {
        return Err(ManifestError::InvalidName { reason: "must not be empty" });
    }
    if trimmed_name.chars().count() > limits.max_name_len {
        return Err(ManifestError::InvalidName { reason: "exceeds maximum length" });
    }
    if trimmed_name.chars().any(is_disallowed_single_line_char) {
        return Err(ManifestError::InvalidName {
            reason: "must not contain control or bidirectional override characters",
        });
    }

    let version_str = raw.version.ok_or(ManifestError::MissingField { field: "version" })?;
    let version = Version::parse(&version_str)
        .map_err(|e| ManifestError::InvalidVersion { value: version_str, reason: e.to_string() })?;

    let min_api_version = raw.min_api_version.ok_or(ManifestError::MissingField { field: "minApiVersion" })?;
    if min_api_version == 0 || min_api_version > CURRENT_API_VERSION {
        return Err(ManifestError::UnsupportedApiVersion {
            requested: min_api_version,
            supported: CURRENT_API_VERSION,
        });
    }

    let raw_permissions = raw.permissions.ok_or(ManifestError::MissingField { field: "permissions" })?;
    let permissions = PermissionSet::parse_list(&raw_permissions)?;

    let main_raw = raw.main.ok_or(ManifestError::MissingField { field: "main" })?;
    let main = normalize_relative_entry_path(&main_raw)?;

    let description = match raw.description {
        Some(desc) => {
            if desc.chars().count() > 512 {
                return Err(ManifestError::InvalidName {
                    reason: "description exceeds maximum length of 512 characters",
                });
            }
            if desc.chars().any(is_disallowed_multiline_char) {
                return Err(ManifestError::InvalidName {
                    reason: "description must not contain control or bidirectional override characters",
                });
            }
            Some(desc)
        }
        None => None,
    };

    let author = match raw.author {
        Some(a) => {
            let trimmed = a.trim();
            if trimmed.chars().count() > 120 {
                return Err(ManifestError::InvalidName { reason: "author exceeds maximum length of 120 characters" });
            }
            if trimmed.chars().any(is_disallowed_single_line_char) {
                return Err(ManifestError::InvalidName {
                    reason: "author must not contain control or bidirectional override characters",
                });
            }
            Some(trimmed.to_owned())
        }
        None => None,
    };

    Ok(ExtensionManifest {
        id,
        name: trimmed_name.to_owned(),
        version,
        main,
        permissions,
        min_api_version,
        description,
        author,
    })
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

/// Validates a manifest `main` path string syntactically and returns its normalized
/// forward-slash relative path.
pub fn normalize_relative_entry_path(raw: &str) -> Result<String, ManifestError> {
    if raw.is_empty() {
        return Err(ManifestError::InvalidEntryPath {
            path: raw.to_owned(),
            reason: "entry file path must not be empty",
        });
    }
    if raw.bytes().any(|b| b == 0 || b < 0x20 || b == 0x7f) {
        return Err(ManifestError::InvalidEntryPath {
            path: raw.to_owned(),
            reason: "entry file path contains control or NUL characters",
        });
    }
    if raw.starts_with('/') || raw.starts_with('\\') {
        return Err(ManifestError::InvalidEntryPath {
            path: raw.to_owned(),
            reason: "absolute paths are not allowed; use a path relative to the extension folder",
        });
    }
    if raw.ends_with('/') || raw.ends_with('\\') {
        return Err(ManifestError::InvalidEntryPath {
            path: raw.to_owned(),
            reason: "entry file path must name a file, not a directory",
        });
    }
    // Reject colons anywhere (blocks Windows drive letters AND NTFS Alternate Data Streams).
    if raw.contains(':') {
        return Err(ManifestError::InvalidEntryPath {
            path: raw.to_owned(),
            reason: "colons (drive letters and NTFS alternate data streams) are not allowed",
        });
    }
    if raw.bytes().any(|b| matches!(b, b'<' | b'>' | b'"' | b'|' | b'?' | b'*')) {
        return Err(ManifestError::InvalidEntryPath {
            path: raw.to_owned(),
            reason: "entry file path contains characters forbidden on Windows",
        });
    }
    if Path::new(raw).is_absolute() {
        return Err(ManifestError::InvalidEntryPath { path: raw.to_owned(), reason: "absolute paths are not allowed" });
    }

    let mut normalized_parts = Vec::new();
    for segment in raw.split(['/', '\\']) {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." {
            return Err(ManifestError::InvalidEntryPath {
                path: raw.to_owned(),
                reason: "path traversal ('..') is not allowed",
            });
        }
        if segment.ends_with('.') || segment.ends_with(' ') {
            return Err(ManifestError::InvalidEntryPath {
                path: raw.to_owned(),
                reason: "path segments must not end with a dot or space",
            });
        }
        let stem_lower = segment.split('.').next().unwrap_or(segment).to_ascii_lowercase();
        if RESERVED_WIN_NAMES.contains(&stem_lower.as_str()) {
            return Err(ManifestError::InvalidEntryPath {
                path: raw.to_owned(),
                reason: "path segment uses a reserved Windows device name",
            });
        }
        normalized_parts.push(segment);
    }

    if normalized_parts.is_empty() {
        return Err(ManifestError::InvalidEntryPath {
            path: raw.to_owned(),
            reason: "entry file path must name a file inside the extension folder",
        });
    }

    // Secondary check using `std::path::Path::components`.
    let candidate = Path::new(raw);
    for comp in candidate.components() {
        match comp {
            Component::Normal(_) | Component::CurDir => {}
            Component::ParentDir => {
                return Err(ManifestError::InvalidEntryPath {
                    path: raw.to_owned(),
                    reason: "path traversal ('..') is not allowed",
                });
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(ManifestError::InvalidEntryPath {
                    path: raw.to_owned(),
                    reason: "absolute paths are not allowed",
                });
            }
        }
    }

    Ok(normalized_parts.join("/"))
}

/// Loads and validates `manifest.json` and the entry JS file from `extension_dir`.
///
/// Rejects path traversal, absolute paths, symlinks, Windows junctions, hard links,
/// TOCTOU file swaps, and files exceeding `limits`.
pub fn load_extension_dir(extension_dir: &Path, limits: &ManifestLimits) -> Result<LoadedExtension, ManifestError> {
    let dir_sym_meta = fs::symlink_metadata(extension_dir)
        .map_err(|_| ManifestError::InvalidExtensionDir { path: extension_dir.to_path_buf() })?;
    if is_symlink_or_reparse_point(&dir_sym_meta) {
        return Err(ManifestError::PathEscapesDirectory { path: extension_dir.display().to_string() });
    }
    if !dir_sym_meta.is_dir() {
        return Err(ManifestError::InvalidExtensionDir { path: extension_dir.to_path_buf() });
    }

    let canonical_root = fs::canonicalize(extension_dir)
        .map_err(|source| ManifestError::Io { path: extension_dir.to_path_buf(), source })?;

    let manifest_rel = "manifest.json";
    let (_manifest_path, manifest_text) = open_and_read_contained_utf8(
        &canonical_root,
        manifest_rel,
        limits.max_manifest_bytes,
    )
    .map_err(|err| match err {
        ManifestError::EntryNotFound { .. } => ManifestError::MissingManifest { dir: extension_dir.to_path_buf() },
        other => other,
    })?;

    let manifest = parse_manifest_str(&manifest_text, limits)?;

    let (entry_path, source) = open_and_read_contained_utf8(&canonical_root, &manifest.main, limits.max_entry_bytes)?;

    Ok(LoadedExtension { manifest, root_dir: canonical_root, entry_path, source })
}

/// Opens and reads `rel_path` (normalized forward-slash path) inside `canonical_root`
/// without TOCTOU between containment checks and reading:
///
/// 1. Rejects symlinks/reparse points on intermediate components that escape `canonical_root`.
/// 2. Opens the target file with `FILE_FLAG_OPEN_REPARSE_POINT` (Windows) / `O_NOFOLLOW` (Unix).
/// 3. Verifies on the open handle that it is a regular non-reparse file, has link count == 1
///    (rejects hard links), and its final OS path is strictly contained inside `canonical_root`.
/// 4. Reads at most `max_bytes` UTF-8 bytes from that exact open handle.
fn open_and_read_contained_utf8(
    canonical_root: &Path,
    rel_path: &str,
    max_bytes: u64,
) -> Result<(PathBuf, String), ManifestError> {
    let mut current = canonical_root.to_path_buf();

    for part in rel_path.split('/') {
        current.push(part);

        let sym_meta = match fs::symlink_metadata(&current) {
            Ok(meta) => meta,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(ManifestError::EntryNotFound { path: rel_path.to_owned() });
            }
            Err(source) => {
                return Err(ManifestError::Io { path: current, source });
            }
        };

        // Check symlinks and Windows reparse points (directory junctions / mount points).
        if is_symlink_or_reparse_point(&sym_meta) {
            let resolved = fs::canonicalize(&current)
                .map_err(|_| ManifestError::PathEscapesDirectory { path: rel_path.to_owned() })?;
            if !resolved.starts_with(canonical_root) {
                return Err(ManifestError::PathEscapesDirectory { path: rel_path.to_owned() });
            }
        }
    }

    let file = open_regular_nofollow(&current).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            ManifestError::EntryNotFound { path: rel_path.to_owned() }
        } else if is_nofollow_symlink_error(&e) {
            ManifestError::PathEscapesDirectory { path: rel_path.to_owned() }
        } else {
            ManifestError::Io { path: current.clone(), source: e }
        }
    })?;

    // All security checks below operate on the already-open file handle to eliminate TOCTOU.
    let handle_meta = file.metadata().map_err(|source| ManifestError::Io { path: current.clone(), source })?;
    if is_symlink_or_reparse_point(&handle_meta) {
        return Err(ManifestError::PathEscapesDirectory { path: rel_path.to_owned() });
    }
    if !handle_meta.is_file() {
        return Err(ManifestError::EntryNotFound { path: rel_path.to_owned() });
    }

    // Reject hard links (link count > 1) which can alias files outside the extension folder.
    let link_count =
        file_link_count(&file, &handle_meta).map_err(|source| ManifestError::Io { path: current.clone(), source })?;
    if link_count > 1 {
        return Err(ManifestError::PathEscapesDirectory { path: rel_path.to_owned() });
    }

    // Verify the open handle's final resolved OS path is strictly inside `canonical_root`.
    let verified_path = final_path_for_open_file(&file, &current)
        .map_err(|_| ManifestError::PathEscapesDirectory { path: rel_path.to_owned() })?;
    if !verified_path.starts_with(canonical_root) || verified_path == canonical_root {
        return Err(ManifestError::PathEscapesDirectory { path: rel_path.to_owned() });
    }

    if handle_meta.len() > max_bytes {
        return Err(ManifestError::FileTooLarge { path: verified_path, actual_bytes: handle_meta.len(), max_bytes });
    }

    let mut buf = Vec::with_capacity(handle_meta.len().min(max_bytes) as usize);
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|source| ManifestError::Io { path: verified_path.clone(), source })?;

    if (buf.len() as u64) > max_bytes {
        return Err(ManifestError::FileTooLarge { path: verified_path, actual_bytes: buf.len() as u64, max_bytes });
    }

    let text =
        String::from_utf8(buf).map_err(|source| ManifestError::InvalidUtf8 { path: verified_path.clone(), source })?;

    Ok((verified_path, text))
}

pub(crate) fn open_regular_nofollow(path: &Path) -> std::io::Result<File> {
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        opts.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc_o_nofollow());
    }
    opts.open(path)
}

#[cfg(unix)]
fn libc_o_nofollow() -> i32 {
    #[cfg(any(target_os = "macos", target_os = "ios", target_os = "freebsd"))]
    {
        0x0100
    }
    #[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "freebsd")))]
    {
        0x20000
    }
}

fn is_nofollow_symlink_error(err: &std::io::Error) -> bool {
    #[cfg(unix)]
    {
        // ELOOP (40 on Linux, 62 on macOS) when O_NOFOLLOW hits a symlink.
        matches!(err.raw_os_error(), Some(40 | 62))
    }
    #[cfg(not(unix))]
    {
        let _ = err;
        false
    }
}

pub(crate) fn is_symlink_or_reparse_point(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    let reparse_point = {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    };
    #[cfg(not(windows))]
    let reparse_point = false;
    reparse_point || meta.file_type().is_symlink()
}

pub(crate) fn file_link_count(file: &File, meta: &fs::Metadata) -> std::io::Result<u64> {
    #[cfg(windows)]
    {
        let _ = meta;
        use std::os::windows::io::AsRawHandle;

        #[repr(C)]
        #[derive(Default)]
        struct FileTime {
            dw_low_date_time: u32,
            dw_high_date_time: u32,
        }

        #[repr(C)]
        #[derive(Default)]
        struct ByHandleFileInformation {
            dw_file_attributes: u32,
            ft_creation_time: FileTime,
            ft_last_access_time: FileTime,
            ft_last_write_time: FileTime,
            dw_volume_serial_number: u32,
            n_file_size_high: u32,
            n_file_size_low: u32,
            n_number_of_links: u32,
            n_file_index_high: u32,
            n_file_index_low: u32,
        }

        extern "system" {
            fn GetFileInformationByHandle(
                h_file: *mut core::ffi::c_void,
                lp_file_information: *mut ByHandleFileInformation,
            ) -> i32;
        }

        let mut info = ByHandleFileInformation::default();
        // SAFETY: `file.as_raw_handle()` is a valid open Win32 file handle for the duration
        // of this call, and `&mut info` points to an initialized `BY_HANDLE_FILE_INFORMATION`.
        let ok = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) };
        if ok == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(u64::from(info.n_number_of_links))
    }
    #[cfg(unix)]
    {
        let _ = file;
        use std::os::unix::fs::MetadataExt;
        Ok(meta.nlink())
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = (file, meta);
        Ok(1)
    }
}

fn final_path_for_open_file(file: &File, fallback_path: &Path) -> std::io::Result<PathBuf> {
    #[cfg(windows)]
    {
        let _ = fallback_path;
        use std::ffi::OsString;
        use std::os::windows::ffi::OsStringExt;
        use std::os::windows::io::AsRawHandle;

        const FILE_NAME_NORMALIZED: u32 = 0;

        extern "system" {
            fn GetFinalPathNameByHandleW(
                h_file: *mut core::ffi::c_void,
                lpsz_file_path: *mut u16,
                cch_file_path: u32,
                dw_flags: u32,
            ) -> u32;
        }

        let handle = file.as_raw_handle();
        // SAFETY: Querying required buffer length with null/0 is documented Win32 behavior.
        let required = unsafe { GetFinalPathNameByHandleW(handle, core::ptr::null_mut(), 0, FILE_NAME_NORMALIZED) };
        if required == 0 {
            return Err(std::io::Error::last_os_error());
        }
        let mut buf = vec![0u16; required as usize];
        // SAFETY: `buf` has capacity `required` UTF-16 code units.
        let written = unsafe { GetFinalPathNameByHandleW(handle, buf.as_mut_ptr(), required, FILE_NAME_NORMALIZED) };
        if written == 0 || written >= required {
            return Err(std::io::Error::last_os_error());
        }
        buf.truncate(written as usize);
        Ok(PathBuf::from(OsString::from_wide(&buf)))
    }
    #[cfg(not(windows))]
    {
        let _ = file;
        fs::canonicalize(fallback_path)
    }
}
