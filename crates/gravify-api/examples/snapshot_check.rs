//! Offline snapshot verification tool for `gravify-api`.
//!
//! Reads a recorded snapshot directory (`manifest.jsonl` + `bodies/`) from argv[1],
//! invokes the corresponding `SpotifyClient` methods through `ReplayTransport`,
//! and prints strictly sanitized diagnostics: operation names, variable/query key names,
//! non-personal constant values, booleans, and counts only.
//!
//! NEVER prints names, titles, URIs, IDs, search terms, URLs, or raw error messages.

use async_trait::async_trait;
use gravify_api::client::SpotifyClient;
use gravify_api::transport::{
    ManifestEntry, ReplayTransport, SnapshotSource, Transport, TransportRequest, TransportResponse,
};
use gravify_api::ApiError;
use gravify_model::*;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

// ---------------------------------------------------------------------------
// Spy transport wrapping ReplayTransport to capture sent requests on miss

#[derive(Clone, Debug)]
struct CapturedCall {
    request: TransportRequest,
    hit: bool,
}

struct SpyTransport {
    inner: ReplayTransport,
    calls: Mutex<Vec<CapturedCall>>,
}

impl SpyTransport {
    fn new(inner: ReplayTransport) -> Self {
        Self { inner, calls: Mutex::new(Vec::new()) }
    }

    fn take_last(&self) -> Option<CapturedCall> {
        self.calls.lock().unwrap().pop()
    }

    fn clear(&self) {
        self.calls.lock().unwrap().clear();
    }
}

#[async_trait]
impl Transport for SpyTransport {
    async fn send(&self, request: TransportRequest) -> Result<TransportResponse, ApiError> {
        let recorded_req = request.clone();
        match self.inner.send(request).await {
            Ok(resp) => {
                self.calls.lock().unwrap().push(CapturedCall { request: recorded_req, hit: true });
                Ok(resp)
            }
            Err(ApiError::ReplayMiss { method, url, operation, variables }) => {
                self.calls.lock().unwrap().push(CapturedCall { request: recorded_req, hit: false });
                Err(ApiError::ReplayMiss { method, url, operation, variables })
            }
            Err(other) => {
                self.calls.lock().unwrap().push(CapturedCall { request: recorded_req, hit: true });
                Err(other)
            }
        }
    }

    fn language_code(&self) -> Option<String> {
        self.inner.language_code()
    }
}

// ---------------------------------------------------------------------------
// Strict sanitization helpers (never emit URIs, IDs, names, queries, or URLs)

fn sanitize_constant(_key: &str, val: &Value) -> String {
    match val {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Array(arr) => format!("<list:{}>", arr.len()),
        _ => "<val>".into(),
    }
}

fn diff_json_vars(sent: &Value, recorded: &Value) -> Vec<String> {
    let mut diffs = Vec::new();
    let empty = Map::new();
    let s_map = sent.as_object().unwrap_or(&empty);
    let r_map = recorded.as_object().unwrap_or(&empty);

    let mut all_keys: BTreeSet<&str> = BTreeSet::new();
    for k in s_map.keys() {
        all_keys.insert(k.as_str());
    }
    for k in r_map.keys() {
        all_keys.insert(k.as_str());
    }

    for k in all_keys {
        match (s_map.get(k), r_map.get(k)) {
            (Some(sv), None) => {
                diffs.push(format!("+{k}={}", sanitize_constant(k, sv)));
            }
            (None, Some(rv)) => {
                diffs.push(format!("-{k}={}", sanitize_constant(k, rv)));
            }
            (Some(sv), Some(rv)) if sv != rv => {
                if sv.is_object() && rv.is_object() {
                    for sub in diff_json_vars(sv, rv) {
                        diffs.push(format!("{k}.{sub}"));
                    }
                } else {
                    diffs.push(format!("~{k}(sent={},rec={})", sanitize_constant(k, sv), sanitize_constant(k, rv)));
                }
            }
            _ => {}
        }
    }
    diffs
}

fn diff_http_request(sent: &TransportRequest, recorded: &ManifestEntry) -> Vec<String> {
    let mut diffs = Vec::new();
    if !sent.method.as_str().eq_ignore_ascii_case(&recorded.method) {
        diffs.push(format!("method(sent={},rec={})", sent.method, recorded.method));
    }
    let Ok(su) = url::Url::parse(&sent.url) else {
        diffs.push("sent_url_invalid".into());
        return diffs;
    };
    let Ok(ru) = url::Url::parse(&recorded.url) else {
        diffs.push("rec_url_invalid".into());
        return diffs;
    };
    let s_segs: Vec<&str> = su.path().split('/').filter(|s| !s.is_empty()).collect();
    let r_segs: Vec<&str> = ru.path().split('/').filter(|s| !s.is_empty()).collect();
    if s_segs.len() != r_segs.len() {
        diffs.push(format!("path_segments(sent={},rec={})", s_segs.len(), r_segs.len()));
    } else if su.path() != ru.path() {
        diffs.push("path_mismatch".into());
    }

    let s_q: BTreeMap<String, String> = su.query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
    let r_q: BTreeMap<String, String> = ru.query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())).collect();

    let mut all_keys: BTreeSet<&str> = BTreeSet::new();
    for k in s_q.keys() {
        all_keys.insert(k.as_str());
    }
    for k in r_q.keys() {
        all_keys.insert(k.as_str());
    }
    for k in all_keys {
        let fmt_qval = |v: &str| -> String {
            if matches!(v, "true" | "false" | "json" | "from_token") {
                format!("\"{v}\"")
            } else {
                "<val>".to_string()
            }
        };
        match (s_q.get(k), r_q.get(k)) {
            (Some(sv), None) => diffs.push(format!("+q.{k}={}", fmt_qval(sv))),
            (None, Some(rv)) => diffs.push(format!("-q.{k}={}", fmt_qval(rv))),
            (Some(sv), Some(rv)) if sv != rv => {
                diffs.push(format!("~q.{k}(sent={},rec={})", fmt_qval(sv), fmt_qval(rv)));
            }
            _ => {}
        }
    }
    diffs
}

fn classify_error(err: &ApiError) -> &'static str {
    match err {
        ApiError::ReplayMiss { .. } => "replay_miss",
        ApiError::HttpStatus { status: 404, .. } => "http_404",
        ApiError::HttpStatus { .. } => "http_status",
        ApiError::GraphQl { .. } => "graphql_error",
        ApiError::Decode(_) => "decode_error",
        ApiError::InvalidInput(_) => "invalid_input",
        ApiError::ReplayCorrupt(_) => "replay_corrupt",
        _ => "other_error",
    }
}

// ---------------------------------------------------------------------------
// Per-operation statistics

#[derive(Default)]
struct ItemFlags {
    has_name: bool,
    has_uri: bool,
    has_image: bool,
    has_duration: bool,
}

#[derive(Default)]
struct ParsedCheck {
    raw_items: usize,
    parsed_items: usize,
    raw_sections: usize,
    parsed_sections: usize,
    raw_tracks: usize,
    parsed_tracks: usize,
    raw_cards: usize,
    parsed_cards: usize,
    raw_people: usize,
    parsed_people: usize,
    raw_lyrics: usize,
    parsed_lyrics: usize,
    raw_colors: usize,
    parsed_colors: usize,
    miss_name: usize,
    miss_uri: usize,
    miss_image: usize,
    miss_duration: usize,
}

impl ParsedCheck {
    fn compare_lists(&mut self, raw: &[ItemFlags], parsed: &[ItemFlags]) {
        for (r, p) in raw.iter().zip(parsed.iter()) {
            if r.has_name && !p.has_name {
                self.miss_name += 1;
            }
            if r.has_uri && !p.has_uri {
                self.miss_uri += 1;
            }
            if r.has_image && !p.has_image {
                self.miss_image += 1;
            }
            if r.has_duration && !p.has_duration {
                self.miss_duration += 1;
            }
        }
    }

    fn merge(&mut self, other: &ParsedCheck) {
        self.raw_items += other.raw_items;
        self.parsed_items += other.parsed_items;
        self.raw_sections += other.raw_sections;
        self.parsed_sections += other.parsed_sections;
        self.raw_tracks += other.raw_tracks;
        self.parsed_tracks += other.parsed_tracks;
        self.raw_cards += other.raw_cards;
        self.parsed_cards += other.parsed_cards;
        self.raw_people += other.raw_people;
        self.parsed_people += other.parsed_people;
        self.raw_lyrics += other.raw_lyrics;
        self.parsed_lyrics += other.parsed_lyrics;
        self.raw_colors += other.raw_colors;
        self.parsed_colors += other.parsed_colors;
        self.miss_name += other.miss_name;
        self.miss_uri += other.miss_uri;
        self.miss_image += other.miss_image;
        self.miss_duration += other.miss_duration;
    }
}

#[derive(Default)]
struct OpStats {
    total: usize,
    answers_200: usize,
    non_200: usize,
    hits: usize,
    misses: usize,
    parsed: usize,
    errors: usize,
    error_kinds: BTreeMap<&'static str, usize>,
    miss_diffs: BTreeSet<String>,
    check: ParsedCheck,
}

// ---------------------------------------------------------------------------
// Raw JSON / Protobuf item inspection helpers

fn has_non_empty_str(v: Option<&Value>) -> bool {
    v.and_then(Value::as_str).is_some_and(|s| !s.is_empty())
}

fn has_image_sources(v: &Value) -> bool {
    for ptr in [
        "/coverArt/sources",
        "/albumOfTrack/coverArt/sources",
        "/images/items/0/sources",
        "/images/sources",
        "/visuals/avatarImage/sources",
        "/visualIdentity/squareCoverImage/image/data/sources",
        "/visualIdentityTrait/squareCoverImage/image/data/sources",
        "/avatar/sources",
        "/image/sources",
        "/artwork/sources",
        "/headerImage/data/sources",
        "/visuals/headerImage/sources",
        "/album/cover_group/image",
    ] {
        if v.pointer(ptr).and_then(Value::as_array).is_some_and(|a| !a.is_empty()) {
            return true;
        }
    }
    false
}

fn unwrap_raw_entity(wrapper: &Value) -> (&Value, &Value) {
    let w = wrapper.get("content").or_else(|| wrapper.get("item")).unwrap_or(wrapper);
    let mut e = w.get("data").filter(|d| d.get("__typename").is_some()).unwrap_or(w);
    for _ in 0..2 {
        let tn = e.get("__typename").and_then(Value::as_str).unwrap_or("");
        if tn.ends_with("ResponseWrapper") {
            if let Some(inner) = e.get("data").filter(|d| d.get("__typename").is_some()) {
                e = inner;
                continue;
            }
        }
        break;
    }
    (w, e)
}

fn raw_card_flags(wrapper: &Value) -> Option<ItemFlags> {
    let (outer, e) = unwrap_raw_entity(wrapper);
    let tn = e.get("__typename").and_then(Value::as_str).unwrap_or("");
    if matches!(tn, "NotFound" | "RestrictedContent" | "BrowseClientFeature" | "GenericError") {
        return None;
    }
    if tn == "BrowseSectionContainer" {
        let rep = e.pointer("/data/cardRepresentation")?;
        return Some(ItemFlags {
            has_name: has_non_empty_str(rep.pointer("/title/transformedLabel")),
            has_uri: has_non_empty_str(wrapper.get("uri").or_else(|| e.get("uri"))),
            has_image: rep.pointer("/artwork/sources").and_then(Value::as_array).is_some_and(|a| !a.is_empty()),
            has_duration: false,
        });
    }
    let uri_opt = e
        .get("uri")
        .or_else(|| outer.get("uri"))
        .or_else(|| outer.get("_uri"))
        .or_else(|| wrapper.get("uri"))
        .and_then(Value::as_str);
    if tn.is_empty() && uri_opt.is_none() {
        return None;
    }
    if tn == "UnknownType" && !uri_opt.is_some_and(|u| u.ends_with(":collection")) {
        return None;
    }
    let has_uri = uri_opt.is_some_and(|s| !s.is_empty());
    let has_name = has_non_empty_str(
        e.get("name")
            .or_else(|| e.pointer("/profile/name"))
            .or_else(|| e.pointer("/identityTrait/name"))
            .or_else(|| e.get("displayName"))
            .or_else(|| e.get("username"))
            .or_else(|| e.pointer("/title/transformedLabel")),
    );
    let has_image = has_image_sources(e);
    let has_duration = e
        .pointer("/duration/totalMilliseconds")
        .or_else(|| e.pointer("/trackDuration/totalMilliseconds"))
        .or_else(|| e.pointer("/audiobookDuration/totalMilliseconds"))
        .and_then(|d| d.as_u64().or_else(|| d.as_str()?.parse().ok()))
        .is_some_and(|ms| ms > 0);
    Some(ItemFlags { has_name, has_uri, has_image, has_duration })
}

fn raw_track_flags(t: &Value, parent_has_img: bool) -> ItemFlags {
    let inner = t.pointer("/item/data").or_else(|| t.get("track")).or_else(|| t.get("data")).unwrap_or(t);
    let has_name = has_non_empty_str(inner.get("name"));
    let has_uri =
        has_non_empty_str(inner.get("uri").or_else(|| inner.get("_uri")).or_else(|| inner.get("canonical_uri")));
    let has_image = parent_has_img || has_image_sources(inner);
    let has_duration = inner
        .pointer("/duration/totalMilliseconds")
        .or_else(|| inner.pointer("/trackDuration/totalMilliseconds"))
        .or_else(|| inner.get("duration"))
        .and_then(|d| d.as_u64().or_else(|| d.as_str()?.parse().ok()))
        .is_some_and(|ms| ms > 0);
    ItemFlags { has_name, has_uri, has_image, has_duration }
}

fn parsed_track_flags(t: &Track) -> ItemFlags {
    ItemFlags {
        has_name: !t.name.is_empty(),
        has_uri: !t.uri.as_str().is_empty(),
        has_image: !t.images.is_empty(),
        has_duration: t.duration_ms > 0,
    }
}

fn parsed_card_flags(c: &EntityCard) -> ItemFlags {
    ItemFlags {
        has_name: !c.title.is_empty(),
        has_uri: !c.uri.as_str().is_empty(),
        has_image: !c.images.is_empty(),
        has_duration: c.duration_ms.is_some_and(|ms| ms > 0) || c.track.as_ref().is_some_and(|t| t.duration_ms > 0),
    }
}

fn parsed_album_summary_flags(a: &AlbumSummary) -> ItemFlags {
    ItemFlags {
        has_name: !a.name.is_empty(),
        has_uri: !a.uri.as_str().is_empty(),
        has_image: !a.images.is_empty(),
        has_duration: false,
    }
}

fn parsed_person_flags(p: &ProfilePerson) -> ItemFlags {
    ItemFlags {
        has_name: !p.name.is_empty(),
        has_uri: !p.uri.as_str().is_empty(),
        has_image: !p.images.is_empty(),
        has_duration: false,
    }
}

// Minimal protobuf tag reader for raw counts in user-profile-view responses
fn read_proto_varint(buf: &[u8], pos: &mut usize) -> Option<u64> {
    let mut val = 0u64;
    let mut shift = 0u32;
    while *pos < buf.len() {
        let b = buf[*pos];
        *pos += 1;
        if shift == 63 && b > 1 {
            return None;
        }
        val |= ((b & 0x7f) as u64).checked_shl(shift)?;
        if (b & 0x80) == 0 {
            return Some(val);
        }
        shift += 7;
        if shift >= 64 {
            return None;
        }
    }
    None
}

fn proto_repeated_submsgs(buf: &[u8], field_num: u32) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < buf.len() {
        let Some(tag) = read_proto_varint(buf, &mut pos) else {
            break;
        };
        let fn_num = (tag >> 3) as u32;
        let wt = (tag & 7) as u8;
        match wt {
            0 => {
                if read_proto_varint(buf, &mut pos).is_none() {
                    break;
                }
            }
            1 => {
                if pos + 8 > buf.len() {
                    break;
                }
                pos += 8;
            }
            2 => {
                let Some(len) = read_proto_varint(buf, &mut pos) else {
                    break;
                };
                let Ok(len) = usize::try_from(len) else { break };
                if len > buf.len() - pos {
                    break;
                }
                if fn_num == field_num {
                    out.push(&buf[pos..pos + len]);
                }
                pos += len;
            }
            5 => {
                if pos + 4 > buf.len() {
                    break;
                }
                pos += 4;
            }
            _ => break,
        }
    }
    out
}

fn proto_item_flags(sub: &[u8]) -> ItemFlags {
    let mut flags = ItemFlags::default();
    let mut pos = 0;
    while pos < sub.len() {
        let Some(tag) = read_proto_varint(sub, &mut pos) else {
            break;
        };
        let fn_num = (tag >> 3) as u32;
        let wt = (tag & 7) as u8;
        match wt {
            0 => {
                if read_proto_varint(sub, &mut pos).is_none() {
                    break;
                }
            }
            1 => pos = pos.saturating_add(8),
            2 => {
                let Some(len) = read_proto_varint(sub, &mut pos) else {
                    break;
                };
                let Ok(len) = usize::try_from(len) else { break };
                if len > sub.len() - pos {
                    break;
                }
                if len > 0 {
                    match fn_num {
                        1 => flags.has_uri = true,
                        2 => flags.has_name = true,
                        3 => flags.has_image = true,
                        _ => {}
                    }
                }
                pos += len;
            }
            5 => pos = pos.saturating_add(4),
            _ => break,
        }
    }
    flags
}

// ---------------------------------------------------------------------------
// Endpoint classification & body loading

#[derive(Clone, Debug)]
enum EndpointKind {
    GraphQl(String),
    ColorLyrics,
    MetadataTrack,
    ProfileView,
    ProfileFollowers,
    ProfileFollowing,
    ProfilePlaylists,
    ProfilePrivacyReadSettings,
}

impl EndpointKind {
    fn label(&self) -> String {
        match self {
            Self::GraphQl(op) => op.clone(),
            Self::ColorLyrics => "GET /color-lyrics/v2".into(),
            Self::MetadataTrack => "GET /metadata/4/track".into(),
            Self::ProfileView => "GET /user-profile-view/v3/profile".into(),
            Self::ProfileFollowers => "GET /user-profile-view/v3/followers".into(),
            Self::ProfileFollowing => "GET /user-profile-view/v3/following".into(),
            Self::ProfilePlaylists => "GET /user-profile-view/v3/playlists".into(),
            Self::ProfilePrivacyReadSettings => "POST /profile-privacy/v2/read-settings".into(),
        }
    }
}

fn classify_entry(entry: &ManifestEntry) -> Option<EndpointKind> {
    if entry.source != SnapshotSource::Http {
        return None;
    }
    if let Some(op) = entry.operation.as_deref().filter(|s| !s.is_empty()) {
        return Some(EndpointKind::GraphQl(op.to_string()));
    }
    let parsed = url::Url::parse(&entry.url).ok()?;
    let path = parsed.path();
    if path.starts_with("/color-lyrics/v2/track/") {
        return Some(EndpointKind::ColorLyrics);
    }
    if path.starts_with("/metadata/4/track/") {
        return Some(EndpointKind::MetadataTrack);
    }
    if path.starts_with("/user-profile-view/v3/profile/") {
        if path.ends_with("/followers") {
            return Some(EndpointKind::ProfileFollowers);
        }
        if path.ends_with("/following") {
            return Some(EndpointKind::ProfileFollowing);
        }
        if path.ends_with("/playlists") {
            return Some(EndpointKind::ProfilePlaylists);
        }
        return Some(EndpointKind::ProfileView);
    }
    if path == "/profile-privacy/v2/read-settings" {
        return Some(EndpointKind::ProfilePrivacyReadSettings);
    }
    None
}

fn load_body(snap_dir: &Path, entry: &ManifestEntry) -> Option<Vec<u8>> {
    let name = entry.body_file.as_deref().filter(|s| !s.is_empty())?;
    let p = snap_dir.join("bodies").join(name);
    fs::read(p).ok()
}

fn load_request_body(snap_dir: &Path, entry: &ManifestEntry) -> Option<Vec<u8>> {
    let name = entry.request_body_file.as_deref().filter(|s| !s.is_empty())?;
    let p = snap_dir.join("bodies").join(name);
    fs::read(p).ok()
}

fn percent_decode_str(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex_str) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(v) = u8::from_str_radix(hex_str, 16) {
                    out.push(v);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn str_var<'a>(vars: &'a Value, key: &str) -> &'a str {
    vars.get(key).and_then(Value::as_str).unwrap_or("")
}

fn u64_var(vars: &Value, key: &str, default: u64) -> u64 {
    vars.get(key).and_then(Value::as_u64).unwrap_or(default)
}

fn str_vec_var(vars: &Value, key: &str) -> Vec<String> {
    vars.get(key)
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(ToString::to_string).collect())
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------
// Execute one entry against SpotifyClient and compute raw-vs-parsed checks

async fn run_entry(
    client: &SpotifyClient,
    spy: &SpyTransport,
    snap_dir: &Path,
    entry: &ManifestEntry,
    kind: &EndpointKind,
    stats: &mut OpStats,
) {
    stats.total += 1;
    if entry.status == 200 {
        stats.answers_200 += 1;
    } else {
        stats.non_200 += 1;
    }

    let raw_bytes = load_body(snap_dir, entry);
    let raw_json: Option<Value> = raw_bytes.as_deref().and_then(|b| serde_json::from_slice(b).ok());

    spy.clear();
    let vars = entry.variables.as_ref().unwrap_or(&Value::Null);

    let outcome: Result<ParsedCheck, Option<ApiError>> = match kind {
        EndpointKind::GraphQl(op) => match op.as_str() {
            "home" => {
                let facet = str_var(vars, "facet");
                let facet_opt = if facet.is_empty() { None } else { Some(facet) };
                let tz = str_var(vars, "timeZone");
                match client.home(facet_opt, tz).await {
                    Ok(page) => {
                        let mut chk = ParsedCheck::default();
                        if let Some(rj) = &raw_json {
                            let raw_secs = rj
                                .pointer("/data/home/sectionContainer/sections/items")
                                .and_then(Value::as_array)
                                .map(Vec::as_slice)
                                .unwrap_or(&[]);
                            chk.raw_sections = raw_secs.len();
                            chk.parsed_sections = page.sections.len();
                            let mut rf = Vec::new();
                            for sec in raw_secs {
                                for it in sec
                                    .pointer("/sectionItems/items")
                                    .and_then(Value::as_array)
                                    .map(Vec::as_slice)
                                    .unwrap_or(&[])
                                {
                                    if it.pointer("/content/data/__typename").and_then(Value::as_str) == Some("List") {
                                        for li in it
                                            .pointer("/content/data/items/items")
                                            .and_then(Value::as_array)
                                            .map(Vec::as_slice)
                                            .unwrap_or(&[])
                                        {
                                            if let Some(ent) = li.get("entity") {
                                                if let Some(f) = raw_card_flags(ent) {
                                                    rf.push(f);
                                                }
                                            }
                                        }
                                    } else if let Some(f) = raw_card_flags(it) {
                                        rf.push(f);
                                    }
                                }
                            }
                            let mut pf = Vec::new();
                            for sec in &page.sections {
                                for c in &sec.items {
                                    pf.push(parsed_card_flags(c));
                                }
                            }
                            chk.raw_cards = rf.len();
                            chk.parsed_cards = pf.len();
                            chk.raw_items = rf.len();
                            chk.parsed_items = pf.len();
                            chk.compare_lists(&rf, &pf);
                        }
                        Ok(chk)
                    }
                    Err(e) => Err(Some(e)),
                }
            }
            "browseAll" => match client.browse_categories().await {
                Ok(cats) => {
                    let mut chk = ParsedCheck::default();
                    if let Some(rj) = &raw_json {
                        let mut rf = Vec::new();
                        for sec in rj
                            .pointer("/data/browseStart/sections/items")
                            .and_then(Value::as_array)
                            .map(Vec::as_slice)
                            .unwrap_or(&[])
                        {
                            for it in sec
                                .pointer("/sectionItems/items")
                                .and_then(Value::as_array)
                                .map(Vec::as_slice)
                                .unwrap_or(&[])
                            {
                                if it.pointer("/content/data/data/cardRepresentation").is_some() {
                                    let rep = it.pointer("/content/data/data/cardRepresentation").unwrap();
                                    rf.push(ItemFlags {
                                        has_name: has_non_empty_str(rep.pointer("/title/transformedLabel")),
                                        has_uri: has_non_empty_str(
                                            it.get("uri").or_else(|| it.pointer("/content/data/uri")),
                                        ),
                                        has_image: rep
                                            .pointer("/artwork/sources")
                                            .and_then(Value::as_array)
                                            .is_some_and(|a| !a.is_empty()),
                                        has_duration: false,
                                    });
                                }
                            }
                        }
                        let pf: Vec<ItemFlags> = cats
                            .iter()
                            .map(|c| ItemFlags {
                                has_name: !c.title.is_empty(),
                                has_uri: !c.uri.as_str().is_empty(),
                                has_image: !c.images.is_empty(),
                                has_duration: false,
                            })
                            .collect();
                        chk.raw_cards = rf.len();
                        chk.parsed_cards = pf.len();
                        chk.raw_items = rf.len();
                        chk.parsed_items = pf.len();
                        chk.compare_lists(&rf, &pf);
                    }
                    Ok(chk)
                }
                Err(e) => Err(Some(e)),
            },
            "browsePage" => {
                let uri = Uri::from_api(str_var(vars, "uri")).unwrap_or_default();
                let off = vars.pointer("/pagePagination/offset").and_then(Value::as_u64).unwrap_or(0);
                let lim = vars.pointer("/pagePagination/limit").and_then(Value::as_u64).unwrap_or(10);
                match client.browse_page(&uri, PageCursor::new(off, lim)).await {
                    Ok(page) => {
                        let mut chk = ParsedCheck::default();
                        if let Some(rj) = &raw_json {
                            let raw_secs = rj
                                .pointer("/data/browse/sections/items")
                                .and_then(Value::as_array)
                                .map(Vec::as_slice)
                                .unwrap_or(&[]);
                            chk.raw_sections = raw_secs.len();
                            chk.parsed_sections = page.sections.len();
                            let mut rf = Vec::new();
                            for sec in raw_secs {
                                for it in sec
                                    .pointer("/sectionItems/items")
                                    .and_then(Value::as_array)
                                    .map(Vec::as_slice)
                                    .unwrap_or(&[])
                                {
                                    if it.pointer("/content/data/__typename").and_then(Value::as_str) == Some("List") {
                                        for li in it
                                            .pointer("/content/data/items/items")
                                            .and_then(Value::as_array)
                                            .map(Vec::as_slice)
                                            .unwrap_or(&[])
                                        {
                                            if let Some(ent) = li.get("entity") {
                                                if let Some(f) = raw_card_flags(ent) {
                                                    rf.push(f);
                                                }
                                            }
                                        }
                                    } else if let Some(f) = raw_card_flags(it) {
                                        rf.push(f);
                                    }
                                }
                            }
                            let mut pf = Vec::new();
                            for sec in &page.sections {
                                for c in &sec.items {
                                    pf.push(parsed_card_flags(c));
                                }
                                for sub in &sec.subcategories {
                                    pf.push(ItemFlags {
                                        has_name: !sub.title.is_empty(),
                                        has_uri: !sub.uri.as_str().is_empty(),
                                        has_image: !sub.images.is_empty(),
                                        has_duration: false,
                                    });
                                }
                            }
                            chk.raw_cards = rf.len();
                            chk.parsed_cards = pf.len();
                            chk.raw_items = rf.len();
                            chk.parsed_items = pf.len();
                            chk.compare_lists(&rf, &pf);
                        }
                        Ok(chk)
                    }
                    Err(e) => Err(Some(e)),
                }
            }
            "getAlbum" => {
                let uri = Uri::from_api(str_var(vars, "uri")).unwrap_or_default();
                let cursor = PageCursor::new(u64_var(vars, "offset", 0), u64_var(vars, "limit", 50));
                match client.album(&uri, cursor).await {
                    Ok(album) => {
                        let mut chk = ParsedCheck::default();
                        if let Some(rj) = &raw_json {
                            let alb_has_img = rj
                                .pointer("/data/albumUnion/coverArt/sources")
                                .and_then(Value::as_array)
                                .is_some_and(|a| !a.is_empty());
                            let raw_tracks = rj
                                .pointer("/data/albumUnion/tracksV2/items")
                                .and_then(Value::as_array)
                                .map(Vec::as_slice)
                                .unwrap_or(&[]);
                            let rf: Vec<ItemFlags> =
                                raw_tracks.iter().map(|t| raw_track_flags(t, alb_has_img)).collect();
                            let pf: Vec<ItemFlags> = album.tracks.iter().map(parsed_track_flags).collect();
                            chk.raw_tracks = rf.len();
                            chk.parsed_tracks = pf.len();
                            chk.raw_items = rf.len();
                            chk.parsed_items = pf.len();
                            chk.compare_lists(&rf, &pf);
                        }
                        Ok(chk)
                    }
                    Err(e) => Err(Some(e)),
                }
            }
            "queryArtistOverview" => {
                let uri = Uri::from_api(str_var(vars, "uri")).unwrap_or_default();
                match client.artist(&uri).await {
                    Ok(artist) => {
                        let mut chk = ParsedCheck::default();
                        if let Some(rj) = &raw_json {
                            let raw_top = rj
                                .pointer("/data/artistUnion/discography/topTracks/items")
                                .and_then(Value::as_array)
                                .map(Vec::as_slice)
                                .unwrap_or(&[]);
                            let rf_t: Vec<ItemFlags> = raw_top.iter().map(|t| raw_track_flags(t, false)).collect();
                            let pf_t: Vec<ItemFlags> = artist.top_tracks.iter().map(parsed_track_flags).collect();
                            chk.raw_tracks = rf_t.len();
                            chk.parsed_tracks = pf_t.len();
                            chk.compare_lists(&rf_t, &pf_t);

                            // Count related cards + albums/singles/compilations/popular
                            let count_releases = |ptr: &str| -> usize {
                                rj.pointer(ptr)
                                    .and_then(Value::as_array)
                                    .map(|arr| {
                                        arr.iter()
                                            .map(|it| {
                                                it.pointer("/releases/items")
                                                    .and_then(Value::as_array)
                                                    .map(Vec::len)
                                                    .unwrap_or(1)
                                            })
                                            .sum()
                                    })
                                    .unwrap_or(0)
                            };
                            let raw_rel_cards =
                                count_releases("/data/artistUnion/discography/popularReleasesAlbums/items")
                                    + count_releases("/data/artistUnion/discography/albums/items")
                                    + count_releases("/data/artistUnion/discography/singles/items")
                                    + count_releases("/data/artistUnion/discography/compilations/items")
                                    + count_releases("/data/artistUnion/relatedContent/appearsOn/items")
                                    + rj.pointer("/data/artistUnion/relatedContent/featuringV2/items")
                                        .and_then(Value::as_array)
                                        .map(Vec::len)
                                        .unwrap_or(0)
                                    + rj.pointer("/data/artistUnion/relatedContent/relatedArtists/items")
                                        .and_then(Value::as_array)
                                        .map(Vec::len)
                                        .unwrap_or(0);
                            let parsed_rel_cards = artist.popular_releases.len()
                                + artist.albums.len()
                                + artist.singles.len()
                                + artist.compilations.len()
                                + artist.appears_on.len()
                                + artist.featuring.len()
                                + artist.related_artists.len();
                            chk.raw_cards = raw_rel_cards;
                            chk.parsed_cards = parsed_rel_cards;
                            chk.raw_items = chk.raw_tracks + chk.raw_cards;
                            chk.parsed_items = chk.parsed_tracks + chk.parsed_cards;

                            // Also check header image presence
                            let raw_has_hdr = rj
                                .pointer("/data/artistUnion/headerImage/data/sources")
                                .or_else(|| rj.pointer("/data/artistUnion/visuals/headerImage/sources"))
                                .and_then(Value::as_array)
                                .is_some_and(|a| !a.is_empty());
                            if raw_has_hdr && artist.header_image.is_empty() {
                                chk.miss_image += 1;
                            }
                        }
                        Ok(chk)
                    }
                    Err(e) => Err(Some(e)),
                }
            }
            "queryArtistDiscographyAll" => {
                let uri = Uri::from_api(str_var(vars, "uri")).unwrap_or_default();
                let cursor = PageCursor::new(u64_var(vars, "offset", 0), u64_var(vars, "limit", 20));
                match client.artist_discography(&uri, DiscographyKind::All, cursor).await {
                    Ok(page) => {
                        let mut chk = ParsedCheck::default();
                        if let Some(rj) = &raw_json {
                            let mut rf = Vec::new();
                            for it in rj
                                .pointer("/data/artistUnion/discography/all/items")
                                .and_then(Value::as_array)
                                .map(Vec::as_slice)
                                .unwrap_or(&[])
                            {
                                let editions =
                                    it.pointer("/releases/items").and_then(Value::as_array).map(Vec::as_slice);
                                for rel in editions.unwrap_or(std::slice::from_ref(it)) {
                                    rf.push(ItemFlags {
                                        has_name: has_non_empty_str(rel.get("name")),
                                        has_uri: has_non_empty_str(rel.get("uri")),
                                        has_image: has_image_sources(rel),
                                        has_duration: false,
                                    });
                                }
                            }
                            let pf: Vec<ItemFlags> = page.items.iter().map(parsed_album_summary_flags).collect();
                            chk.raw_cards = rf.len();
                            chk.parsed_cards = pf.len();
                            chk.raw_items = rf.len();
                            chk.parsed_items = pf.len();
                            chk.compare_lists(&rf, &pf);
                        }
                        Ok(chk)
                    }
                    Err(e) => Err(Some(e)),
                }
            }
            "fetchExtractedColors" => {
                let uris = str_vec_var(vars, "imageUris");
                let refs: Vec<&str> = uris.iter().map(String::as_str).collect();
                match client.extracted_colors(&refs).await {
                    Ok(colors) => {
                        let mut chk = ParsedCheck::default();
                        if let Some(rj) = &raw_json {
                            let raw_arr = rj
                                .pointer("/data/extractedColors")
                                .and_then(Value::as_array)
                                .map(Vec::as_slice)
                                .unwrap_or(&[]);
                            let raw_non_null = raw_arr.iter().filter(|x| !x.is_null()).count();
                            let parsed_some = colors.iter().filter(|c| c.is_some()).count();
                            chk.raw_colors = raw_non_null;
                            chk.parsed_colors = parsed_some;
                            chk.raw_items = raw_non_null;
                            chk.parsed_items = parsed_some;
                        }
                        Ok(chk)
                    }
                    Err(e) => Err(Some(e)),
                }
            }
            "isFollowingUsers" => {
                let uris: Vec<Uri> = str_vec_var(vars, "uris").into_iter().filter_map(|s| Uri::from_api(&s)).collect();
                match client.is_following_users(&uris).await {
                    Ok(people) => {
                        let mut chk = ParsedCheck::default();
                        if let Some(rj) = &raw_json {
                            let raw_arr =
                                rj.pointer("/data/users").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
                            chk.raw_people = raw_arr.len();
                            chk.parsed_people = people.len();
                            chk.raw_items = raw_arr.len();
                            chk.parsed_items = people.len();
                        }
                        Ok(chk)
                    }
                    Err(e) => Err(Some(e)),
                }
            }
            "recentSearches" => {
                let lim = u64_var(vars, "limit", 50);
                match client.recent_searches(lim).await {
                    Ok(items) => {
                        let mut chk = ParsedCheck::default();
                        if let Some(rj) = &raw_json {
                            let rf: Vec<ItemFlags> = rj
                                .pointer("/data/recentSearches/recentSearchesItems/items")
                                .and_then(Value::as_array)
                                .map(Vec::as_slice)
                                .unwrap_or(&[])
                                .iter()
                                .filter_map(raw_card_flags)
                                .collect();
                            let pf: Vec<ItemFlags> = items
                                .iter()
                                .map(|i| ItemFlags {
                                    has_name: !i.title.is_empty(),
                                    has_uri: !i.uri.as_str().is_empty(),
                                    has_image: !i.images.is_empty(),
                                    has_duration: i.duration_ms.is_some_and(|ms| ms > 0),
                                })
                                .collect();
                            chk.raw_cards = rf.len();
                            chk.parsed_cards = pf.len();
                            chk.raw_items = rf.len();
                            chk.parsed_items = pf.len();
                            chk.compare_lists(&rf, &pf);
                        }
                        Ok(chk)
                    }
                    Err(e) => Err(Some(e)),
                }
            }
            "userTopContent" => {
                let inc_a = vars.get("includeTopArtists").and_then(Value::as_bool).unwrap_or(false);
                let inc_t = vars.get("includeTopTracks").and_then(Value::as_bool).unwrap_or(false);
                let a_cur = PageCursor::new(
                    vars.pointer("/topArtistsInput/offset").and_then(Value::as_u64).unwrap_or(0),
                    vars.pointer("/topArtistsInput/limit").and_then(Value::as_u64).unwrap_or(0),
                );
                let t_cur = PageCursor::new(
                    vars.pointer("/topTracksInput/offset").and_then(Value::as_u64).unwrap_or(0),
                    vars.pointer("/topTracksInput/limit").and_then(Value::as_u64).unwrap_or(0),
                );
                let range = match vars
                    .pointer("/topArtistsInput/timeRange")
                    .or_else(|| vars.pointer("/topTracksInput/timeRange"))
                    .and_then(Value::as_str)
                    .unwrap_or("SHORT_TERM")
                {
                    "MEDIUM_TERM" => TimeRange::MediumTerm,
                    "LONG_TERM" => TimeRange::LongTerm,
                    _ => TimeRange::ShortTerm,
                };
                match client.user_top_content(inc_a, a_cur, inc_t, t_cur, range).await {
                    Ok(top) => {
                        let mut chk = ParsedCheck::default();
                        if let Some(rj) = &raw_json {
                            let rf_a: Vec<ItemFlags> = rj
                                .pointer("/data/me/profile/topArtists/items")
                                .and_then(Value::as_array)
                                .map(Vec::as_slice)
                                .unwrap_or(&[])
                                .iter()
                                .filter_map(raw_card_flags)
                                .collect();
                            let pf_a: Vec<ItemFlags> = top.artists.items.iter().map(parsed_card_flags).collect();
                            let rf_t: Vec<ItemFlags> = rj
                                .pointer("/data/me/profile/topTracks/items")
                                .and_then(Value::as_array)
                                .map(Vec::as_slice)
                                .unwrap_or(&[])
                                .iter()
                                .map(|t| raw_track_flags(t, false))
                                .collect();
                            let pf_t: Vec<ItemFlags> = top.tracks.items.iter().map(parsed_track_flags).collect();
                            chk.raw_cards = rf_a.len();
                            chk.parsed_cards = pf_a.len();
                            chk.raw_tracks = rf_t.len();
                            chk.parsed_tracks = pf_t.len();
                            chk.raw_items = rf_a.len() + rf_t.len();
                            chk.parsed_items = pf_a.len() + pf_t.len();
                            chk.compare_lists(&rf_a, &pf_a);
                            chk.compare_lists(&rf_t, &pf_t);
                        }
                        Ok(chk)
                    }
                    Err(e) => Err(Some(e)),
                }
            }
            "searchTopResultsList"
            | "searchTracks"
            | "searchAlbums"
            | "searchArtists"
            | "searchPlaylists"
            | "searchUsers"
            | "searchPodcasts"
            | "searchAudiobooks"
            | "searchFullEpisodes"
            | "searchAuthors"
            | "searchGenres" => {
                let (tab, q_key, json_field) = match op.as_str() {
                    "searchTopResultsList" => (SearchTab::All, "query", "topResultsV2"),
                    "searchTracks" => (SearchTab::Tracks, "searchTerm", "tracksV2"),
                    "searchAlbums" => (SearchTab::Albums, "searchTerm", "albumsV2"),
                    "searchArtists" => (SearchTab::Artists, "searchTerm", "artists"),
                    "searchPlaylists" => (SearchTab::Playlists, "searchTerm", "playlists"),
                    "searchUsers" => (SearchTab::Profiles, "searchTerm", "users"),
                    "searchPodcasts" => (SearchTab::Podcasts, "searchTerm", "podcasts"),
                    "searchAudiobooks" => (SearchTab::Audiobooks, "searchTerm", "audiobooks"),
                    "searchFullEpisodes" => (SearchTab::Episodes, "searchTerm", "episodes"),
                    "searchAuthors" => (SearchTab::Authors, "searchTerm", "authors"),
                    "searchGenres" => (SearchTab::Genres, "searchTerm", "genres"),
                    _ => unreachable!(),
                };
                let q = str_var(vars, q_key);
                let cursor = PageCursor::new(u64_var(vars, "offset", 0), u64_var(vars, "limit", 30));
                match client.search(q, tab, cursor).await {
                    Ok(res) => {
                        let mut chk = ParsedCheck::default();
                        if let Some(rj) = &raw_json {
                            if tab == SearchTab::Tracks {
                                let raw_arr = rj
                                    .pointer("/data/searchV2/tracksV2/items")
                                    .and_then(Value::as_array)
                                    .map(Vec::as_slice)
                                    .unwrap_or(&[]);
                                let rf: Vec<ItemFlags> = raw_arr.iter().map(|t| raw_track_flags(t, false)).collect();
                                let pf: Vec<ItemFlags> = res.tracks.items.iter().map(parsed_track_flags).collect();
                                chk.raw_tracks = rf.len();
                                chk.parsed_tracks = pf.len();
                                chk.raw_items = rf.len();
                                chk.parsed_items = pf.len();
                                chk.compare_lists(&rf, &pf);
                            } else if tab == SearchTab::All {
                                let raw_arr = rj
                                    .pointer("/data/searchV2/topResultsV2/itemsV2")
                                    .and_then(Value::as_array)
                                    .map(Vec::as_slice)
                                    .unwrap_or(&[]);
                                let mut rf_top = Vec::new();
                                let mut rf_sec = Vec::new();
                                let mut raw_sec_count = 0usize;
                                for entry in raw_arr {
                                    let item = entry.get("item").unwrap_or(entry);
                                    if item.get("__typename").and_then(Value::as_str) == Some("SearchSectionEntity") {
                                        raw_sec_count += 1;
                                        for sub in item
                                            .pointer("/data/items")
                                            .and_then(Value::as_array)
                                            .map(Vec::as_slice)
                                            .unwrap_or(&[])
                                        {
                                            if let Some(f) = raw_card_flags(sub) {
                                                rf_sec.push(f);
                                            }
                                        }
                                    } else if let Some(f) = raw_card_flags(entry) {
                                        rf_top.push(f);
                                    }
                                }
                                let pf_top: Vec<ItemFlags> = res.top_results.iter().map(parsed_card_flags).collect();
                                let mut pf_sec = Vec::new();
                                for sec in &res.sections {
                                    for c in &sec.items {
                                        pf_sec.push(parsed_card_flags(c));
                                    }
                                }
                                chk.raw_sections = raw_sec_count;
                                chk.parsed_sections = res.sections.len();
                                chk.raw_cards = rf_top.len() + rf_sec.len();
                                chk.parsed_cards = pf_top.len() + pf_sec.len();
                                chk.raw_items = chk.raw_cards;
                                chk.parsed_items = chk.parsed_cards;
                                chk.compare_lists(&rf_top, &pf_top);
                                chk.compare_lists(&rf_sec, &pf_sec);
                            } else {
                                let ptr = format!("/data/searchV2/{json_field}/items");
                                let raw_arr =
                                    rj.pointer(&ptr).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
                                let rf: Vec<ItemFlags> = raw_arr.iter().filter_map(raw_card_flags).collect();
                                let cards: &[EntityCard] = match tab {
                                    SearchTab::Albums => &res.albums.items,
                                    SearchTab::Artists => &res.artists.items,
                                    SearchTab::Playlists => &res.playlists.items,
                                    SearchTab::Profiles => &res.profiles.items,
                                    SearchTab::Podcasts => &res.podcasts.items,
                                    SearchTab::Audiobooks => &res.audiobooks.items,
                                    SearchTab::Episodes => &res.episodes.items,
                                    SearchTab::Authors => &res.authors.items,
                                    SearchTab::Genres => &res.genres.items,
                                    _ => &[],
                                };
                                let pf: Vec<ItemFlags> = cards.iter().map(parsed_card_flags).collect();
                                chk.raw_cards = rf.len();
                                chk.parsed_cards = pf.len();
                                chk.raw_items = rf.len();
                                chk.parsed_items = pf.len();
                                chk.compare_lists(&rf, &pf);
                            }
                        }
                        Ok(chk)
                    }
                    Err(e) => Err(Some(e)),
                }
            }
            "queryAlbumTracks" => {
                let uri = Uri::from_api(str_var(vars, "uri")).unwrap_or_default();
                let cursor = PageCursor::new(u64_var(vars, "offset", 0), u64_var(vars, "limit", 300));
                match client.album_tracks(&uri, cursor).await {
                    Ok(page) => {
                        let mut chk = ParsedCheck::default();
                        if let Some(rj) = &raw_json {
                            let raw_tracks = rj
                                .pointer("/data/albumUnion/tracksV2/items")
                                .and_then(Value::as_array)
                                .map(Vec::as_slice)
                                .unwrap_or(&[]);
                            let rf: Vec<ItemFlags> = raw_tracks.iter().map(|t| raw_track_flags(t, false)).collect();
                            let pf: Vec<ItemFlags> = page.items.iter().map(parsed_track_flags).collect();
                            chk.raw_tracks = rf.len();
                            chk.parsed_tracks = pf.len();
                            chk.raw_items = rf.len();
                            chk.parsed_items = pf.len();
                            chk.compare_lists(&rf, &pf);
                        }
                        Ok(chk)
                    }
                    Err(e) => Err(Some(e)),
                }
            }
            "queryAlbumMerch" => {
                let uri = Uri::from_api(str_var(vars, "uri")).unwrap_or_default();
                match client.album_merch(&uri).await {
                    Ok(merch) => {
                        let mut chk = ParsedCheck::default();
                        if let Some(rj) = &raw_json {
                            let raw_n = rj
                                .pointer("/data/albumUnion/merch/items")
                                .and_then(Value::as_array)
                                .map(Vec::len)
                                .unwrap_or(0);
                            chk.raw_cards = raw_n;
                            chk.parsed_cards = merch.items.len();
                            chk.raw_items = raw_n;
                            chk.parsed_items = merch.items.len();
                        }
                        Ok(chk)
                    }
                    Err(e) => Err(Some(e)),
                }
            }
            "queryArtistDiscographyOverview" => {
                let uri = Uri::from_api(str_var(vars, "uri")).unwrap_or_default();
                match client.artist_discography_overview(&uri).await {
                    Ok(ov) => {
                        let mut chk = ParsedCheck::default();
                        if let Some(rj) = &raw_json {
                            let raw_has_name = has_non_empty_str(rj.pointer("/data/artistUnion/profile/name"));
                            let raw_has_uri = has_non_empty_str(rj.pointer("/data/artistUnion/uri"));
                            chk.raw_items = 1;
                            chk.parsed_items = 1;
                            if raw_has_name && ov.name.is_empty() {
                                chk.miss_name += 1;
                            }
                            if raw_has_uri && ov.uri.as_str().is_empty() {
                                chk.miss_uri += 1;
                            }
                        }
                        Ok(chk)
                    }
                    Err(e) => Err(Some(e)),
                }
            }
            "npvV2TrackSupplementalSections" => {
                let uri = Uri::from_api(str_var(vars, "trackUri")).unwrap_or_default();
                match client.npv_track_supplemental_sections(&uri).await {
                    Ok(supp) => {
                        let mut chk = ParsedCheck::default();
                        if let Some(rj) = &raw_json {
                            let raw_vids = rj
                                .pointer("/data/trackUnion/relatedVideos/items")
                                .and_then(Value::as_array)
                                .map(|a| {
                                    a.iter()
                                        .filter(|it| has_non_empty_str(it.pointer("/trackOfVideo/data/uri")))
                                        .count()
                                })
                                .unwrap_or(0);
                            let raw_concerts: usize = rj
                                .pointer("/data/trackUnion/artists/items")
                                .and_then(Value::as_array)
                                .map(|arts| {
                                    arts.iter()
                                        .map(|a| {
                                            a.pointer("/goods/concerts/items")
                                                .and_then(Value::as_array)
                                                .map(Vec::len)
                                                .unwrap_or(0)
                                        })
                                        .sum()
                                })
                                .unwrap_or(0);
                            let raw_merch = rj
                                .pointer("/data/trackUnion/merch/items")
                                .and_then(Value::as_array)
                                .map(Vec::len)
                                .unwrap_or(0);
                            chk.raw_cards = raw_vids + raw_concerts + raw_merch;
                            chk.parsed_cards = supp.related_video_uris.len() + supp.tour.as_ref().map_or(0, |t| t.concerts.len()) + supp.merch.len();
                            chk.raw_items = chk.raw_cards;
                            chk.parsed_items = chk.parsed_cards;
                        }
                        Ok(chk)
                    }
                    Err(e) => Err(Some(e)),
                }
            }
            "getDynamicColorsByUris" => {
                let uris = str_vec_var(vars, "imageUris");
                let refs: Vec<&str> = uris.iter().map(String::as_str).collect();
                match client.dynamic_colors(&refs).await {
                    Ok(colors) => {
                        let mut chk = ParsedCheck::default();
                        if let Some(rj) = &raw_json {
                            let raw_non_null = rj
                                .pointer("/data/dynamicColors")
                                .and_then(Value::as_array)
                                .map(|a| {
                                    a.iter()
                                        .filter(|x| {
                                            !x.is_null()
                                                && x.get("__typename").and_then(Value::as_str) == Some("DynamicColors")
                                        })
                                        .count()
                                })
                                .unwrap_or(0);
                            let parsed_some = colors.iter().filter(|c| c.is_some()).count();
                            chk.raw_colors = raw_non_null;
                            chk.parsed_colors = parsed_some;
                            chk.raw_items = raw_non_null;
                            chk.parsed_items = parsed_some;
                        }
                        Ok(chk)
                    }
                    Err(e) => Err(Some(e)),
                }
            }
            "feedBaselineLookup" => {
                let uris: Vec<Uri> = str_vec_var(vars, "uris").into_iter().filter_map(|s| Uri::from_api(&s)).collect();
                match client.feed_baseline_lookup(&uris).await {
                    Ok(entries) => {
                        let mut chk = ParsedCheck::default();
                        if let Some(rj) = &raw_json {
                            let mut rf = Vec::new();
                            for row in
                                rj.pointer("/data/lookup").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])
                            {
                                for pi in row
                                    .pointer("/data/previewItems/items")
                                    .and_then(Value::as_array)
                                    .map(Vec::as_slice)
                                    .unwrap_or(&[])
                                {
                                    let d = pi.get("data").unwrap_or(pi);
                                    if has_non_empty_str(d.get("uri")) {
                                        rf.push(ItemFlags {
                                            has_name: has_non_empty_str(d.get("name")),
                                            has_uri: true,
                                            has_image: has_image_sources(d),
                                            has_duration: false,
                                        });
                                    }
                                }
                            }
                            let mut pf = Vec::new();
                            for e in &entries {
                                for pi in &e.preview_items {
                                    pf.push(ItemFlags {
                                        has_name: !pi.name.is_empty(),
                                        has_uri: !pi.uri.as_str().is_empty(),
                                        has_image: !pi.images.is_empty(),
                                        has_duration: false,
                                    });
                                }
                            }
                            chk.raw_cards = rf.len();
                            chk.parsed_cards = pf.len();
                            chk.raw_items = rf.len();
                            chk.parsed_items = pf.len();
                            chk.compare_lists(&rf, &pf);
                        }
                        Ok(chk)
                    }
                    Err(e) => Err(Some(e)),
                }
            }
            "lookupChildEntities" => {
                let uris: Vec<Uri> = str_vec_var(vars, "uris").into_iter().filter_map(|s| Uri::from_api(&s)).collect();
                match client.lookup_child_entities(&uris).await {
                    Ok(items) => {
                        let mut chk = ParsedCheck::default();
                        if let Some(rj) = &raw_json {
                            let rf: Vec<ItemFlags> = rj
                                .pointer("/data/lookupEntities")
                                .and_then(Value::as_array)
                                .map(Vec::as_slice)
                                .unwrap_or(&[])
                                .iter()
                                .filter(|e| has_non_empty_str(e.get("uri")))
                                .map(|e| ItemFlags {
                                    has_name: false,
                                    has_uri: true,
                                    has_image: has_image_sources(e),
                                    has_duration: false,
                                })
                                .collect();
                            let pf: Vec<ItemFlags> = items
                                .iter()
                                .map(|it| ItemFlags {
                                    has_name: false,
                                    has_uri: !it.uri.as_str().is_empty(),
                                    has_image: !it.images.is_empty(),
                                    has_duration: false,
                                })
                                .collect();
                            chk.raw_cards = rf.len();
                            chk.parsed_cards = pf.len();
                            chk.raw_items = rf.len();
                            chk.parsed_items = pf.len();
                            chk.compare_lists(&rf, &pf);
                        }
                        Ok(chk)
                    }
                    Err(e) => Err(Some(e)),
                }
            }
            _ => Err(None),
        },
        EndpointKind::ColorLyrics => {
            let parsed_url = url::Url::parse(&entry.url).ok();
            let rest = parsed_url.as_ref().and_then(|u| u.path().strip_prefix("/color-lyrics/v2/track/")).unwrap_or("");
            let (track_id, image_url) = match rest.split_once("/image/") {
                Some((tid, img_enc)) => (tid, percent_decode_str(img_enc)),
                None => (rest, String::new()),
            };
            let uri = Uri::track(track_id);
            match client.lyrics(&uri, &image_url).await {
                Ok(lyrics) => {
                    let mut chk = ParsedCheck::default();
                    if let Some(rj) = &raw_json {
                        let raw_n = rj.pointer("/lyrics/lines").and_then(Value::as_array).map(Vec::len).unwrap_or(0);
                        chk.raw_lyrics = raw_n;
                        chk.parsed_lyrics = lyrics.lines.len();
                        chk.raw_items = raw_n;
                        chk.parsed_items = lyrics.lines.len();
                    }
                    Ok(chk)
                }
                Err(e) => Err(Some(e)),
            }
        }
        EndpointKind::MetadataTrack => {
            let parsed_url = url::Url::parse(&entry.url).unwrap();
            let hex_gid = parsed_url.path().strip_prefix("/metadata/4/track/").unwrap_or("");
            let track_id = gravify_api::parsers::hex_gid_to_base62(hex_gid).unwrap_or_else(|| hex_gid.to_string());
            let uri = Uri::track(&track_id);
            match client.track_metadata(&uri).await {
                Ok(meta) => {
                    let mut chk = ParsedCheck::default();
                    if let Some(rj) = &raw_json {
                        let rf = vec![raw_track_flags(rj, false)];
                        let pf = vec![parsed_track_flags(&meta.track)];
                        chk.raw_tracks = 1;
                        chk.parsed_tracks = 1;
                        chk.raw_items = 1;
                        chk.parsed_items = 1;
                        chk.compare_lists(&rf, &pf);
                    }
                    Ok(chk)
                }
                Err(e) => Err(Some(e)),
            }
        }
        EndpointKind::ProfileView => {
            let parsed_url = url::Url::parse(&entry.url).unwrap();
            let username =
                percent_decode_str(parsed_url.path().strip_prefix("/user-profile-view/v3/profile/").unwrap_or(""));
            let mut pl_lim = 10u32;
            let mut art_lim = 10u32;
            let mut ep_lim = 10u32;
            for (k, v) in parsed_url.query_pairs() {
                if k == "playlist_limit" {
                    pl_lim = v.parse().unwrap_or(10);
                } else if k == "artist_limit" {
                    art_lim = v.parse().unwrap_or(10);
                } else if k == "episode_limit" {
                    ep_lim = v.parse().unwrap_or(10);
                }
            }
            match client.profile_with_limits(&username, pl_lim, art_lim, ep_lim).await {
                Ok(prof) => {
                    let mut chk = ParsedCheck::default();
                    if let Some(rb) = &raw_bytes {
                        let raw_people = proto_repeated_submsgs(rb, 7);
                        let raw_pls = proto_repeated_submsgs(rb, 8);
                        let rf_p: Vec<ItemFlags> = raw_people.iter().map(|s| proto_item_flags(s)).collect();
                        let pf_p: Vec<ItemFlags> = prof.recent_artists.iter().map(parsed_person_flags).collect();
                        let rf_pl: Vec<ItemFlags> = raw_pls.iter().map(|s| proto_item_flags(s)).collect();
                        let pf_pl: Vec<ItemFlags> = prof
                            .public_playlists
                            .items
                            .iter()
                            .map(|pl| ItemFlags {
                                has_name: !pl.name.is_empty(),
                                has_uri: !pl.uri.as_str().is_empty(),
                                has_image: !pl.images.is_empty(),
                                has_duration: false,
                            })
                            .collect();
                        chk.raw_people = rf_p.len();
                        chk.parsed_people = pf_p.len();
                        chk.raw_cards = rf_pl.len();
                        chk.parsed_cards = pf_pl.len();
                        chk.raw_items = rf_p.len() + rf_pl.len();
                        chk.parsed_items = pf_p.len() + pf_pl.len();
                        chk.compare_lists(&rf_p, &pf_p);
                        chk.compare_lists(&rf_pl, &pf_pl);
                    }
                    Ok(chk)
                }
                Err(e) => Err(Some(e)),
            }
        }
        EndpointKind::ProfileFollowers => {
            let parsed_url = url::Url::parse(&entry.url).unwrap();
            let username = percent_decode_str(
                parsed_url
                    .path()
                    .strip_prefix("/user-profile-view/v3/profile/")
                    .and_then(|s| s.strip_suffix("/followers"))
                    .unwrap_or(""),
            );
            match client.profile_followers(&username, PageCursor::first(5000)).await {
                Ok(page) => {
                    let mut chk = ParsedCheck::default();
                    if let Some(rb) = &raw_bytes {
                        let raw_people = proto_repeated_submsgs(rb, 1);
                        let rf: Vec<ItemFlags> = raw_people.iter().map(|s| proto_item_flags(s)).collect();
                        let pf: Vec<ItemFlags> = page.items.iter().map(parsed_person_flags).collect();
                        chk.raw_people = rf.len();
                        chk.parsed_people = pf.len();
                        chk.raw_items = rf.len();
                        chk.parsed_items = pf.len();
                        chk.compare_lists(&rf, &pf);
                    }
                    Ok(chk)
                }
                Err(e) => Err(Some(e)),
            }
        }
        EndpointKind::ProfileFollowing => {
            let parsed_url = url::Url::parse(&entry.url).unwrap();
            let username = percent_decode_str(
                parsed_url
                    .path()
                    .strip_prefix("/user-profile-view/v3/profile/")
                    .and_then(|s| s.strip_suffix("/following"))
                    .unwrap_or(""),
            );
            match client.profile_following(&username, PageCursor::first(5000)).await {
                Ok(page) => {
                    let mut chk = ParsedCheck::default();
                    if let Some(rb) = &raw_bytes {
                        let raw_people = proto_repeated_submsgs(rb, 1);
                        let rf: Vec<ItemFlags> = raw_people.iter().map(|s| proto_item_flags(s)).collect();
                        let pf: Vec<ItemFlags> = page.items.iter().map(parsed_person_flags).collect();
                        chk.raw_people = rf.len();
                        chk.parsed_people = pf.len();
                        chk.raw_items = rf.len();
                        chk.parsed_items = pf.len();
                        chk.compare_lists(&rf, &pf);
                    }
                    Ok(chk)
                }
                Err(e) => Err(Some(e)),
            }
        }
        EndpointKind::ProfilePlaylists => {
            let parsed_url = url::Url::parse(&entry.url).unwrap();
            let username = percent_decode_str(
                parsed_url
                    .path()
                    .strip_prefix("/user-profile-view/v3/profile/")
                    .and_then(|s| s.strip_suffix("/playlists"))
                    .unwrap_or(""),
            );
            let mut off = 0u64;
            let mut lim = 200u64;
            for (k, v) in parsed_url.query_pairs() {
                if k == "offset" {
                    off = v.parse().unwrap_or(0);
                } else if k == "limit" {
                    lim = v.parse().unwrap_or(200);
                }
            }
            match client.profile_public_playlists(&username, PageCursor::new(off, lim)).await {
                Ok(page) => {
                    let mut chk = ParsedCheck::default();
                    if let Some(rb) = &raw_bytes {
                        let raw_pls = proto_repeated_submsgs(rb, 1);
                        let rf: Vec<ItemFlags> = raw_pls.iter().map(|s| proto_item_flags(s)).collect();
                        let pf: Vec<ItemFlags> = page
                            .items
                            .iter()
                            .map(|pl| ItemFlags {
                                has_name: !pl.name.is_empty(),
                                has_uri: !pl.uri.as_str().is_empty(),
                                has_image: !pl.images.is_empty(),
                                has_duration: false,
                            })
                            .collect();
                        chk.raw_cards = rf.len();
                        chk.parsed_cards = pf.len();
                        chk.raw_items = rf.len();
                        chk.parsed_items = pf.len();
                        chk.compare_lists(&rf, &pf);
                    }
                    Ok(chk)
                }
                Err(e) => Err(Some(e)),
            }
        }
        EndpointKind::ProfilePrivacyReadSettings => {
            let username = load_request_body(snap_dir, entry)
                .and_then(|b| {
                    proto_repeated_submsgs(&b, 1).into_iter().next().map(|s| String::from_utf8_lossy(s).into_owned())
                })
                .unwrap_or_default();
            match client.profile_privacy_settings(&username).await {
                Ok(_settings) => {
                    let chk = ParsedCheck { raw_items: 1, parsed_items: 1, ..Default::default() };
                    Ok(chk)
                }
                Err(e) => Err(Some(e)),
            }
        }
    };

    let last = spy.take_last();
    match outcome {
        Ok(chk) => {
            stats.hits += 1;
            stats.parsed += 1;
            stats.check.merge(&chk);
        }
        Err(None) => {
            stats.misses += 1;
            stats.miss_diffs.insert("unimplemented".into());
        }
        Err(Some(err)) => {
            let err_tag = classify_error(&err);
            let is_miss = matches!(err, ApiError::ReplayMiss { .. }) || last.as_ref().is_some_and(|c| !c.hit);
            if is_miss {
                stats.misses += 1;
                if let Some(call) = last {
                    if let Some(rec_op) = entry.operation.as_deref() {
                        let sent_op = call.request.operation.as_deref().unwrap_or("<none>");
                        let mut parts = Vec::new();
                        if sent_op != rec_op {
                            parts.push(format!("op(sent={sent_op},rec={rec_op})"));
                        }
                        if let (Some(sv), Some(rv)) = (&call.request.variables, &entry.variables) {
                            parts.extend(diff_json_vars(sv, rv));
                        }
                        if parts.is_empty() {
                            parts.push("unknown_diff".into());
                        }
                        stats.miss_diffs.insert(parts.join("; "));
                    } else {
                        let parts = diff_http_request(&call.request, entry);
                        if parts.is_empty() {
                            stats.miss_diffs.insert("http_diff".into());
                        } else {
                            stats.miss_diffs.insert(parts.join("; "));
                        }
                    }
                } else {
                    stats.miss_diffs.insert(err_tag.into());
                }
            } else {
                stats.hits += 1;
                if entry.status == 200 {
                    stats.errors += 1;
                    *stats.error_kinds.entry(err_tag).or_insert(0) += 1;
                } else {
                    // Expected non-200 (e.g., 404 lyrics) hit in replay
                    *stats.error_kinds.entry(err_tag).or_insert(0) += 1;
                }
            }
        }
    }
}

#[tokio::main]
async fn main() {
    let Some(arg) = std::env::args().nth(1) else {
        eprintln!("usage: snapshot_check <snapshot_dir>");
        std::process::exit(2);
    };
    let snap_dir = PathBuf::from(&arg);
    let replay = match ReplayTransport::open(&snap_dir) {
        Ok(r) => r,
        Err(_) => {
            eprintln!("error: failed_to_open_snapshot");
            std::process::exit(1);
        }
    };
    let entries: Vec<ManifestEntry> = replay.entries().to_vec();
    let spy = Arc::new(SpyTransport::new(replay));
    let client = SpotifyClient::new(spy.clone());

    let mut by_op: BTreeMap<String, OpStats> = BTreeMap::new();
    let mut skipped_non_api = 0usize;
    let mut bridge_entries = 0usize;

    for entry in &entries {
        if entry.source == SnapshotSource::Bridge {
            bridge_entries += 1;
            continue;
        }
        let Some(kind) = classify_entry(entry) else {
            skipped_non_api += 1;
            continue;
        };
        let label = kind.label();
        let stats = by_op.entry(label).or_default();
        run_entry(&client, &spy, &snap_dir, entry, &kind, stats).await;
    }

    println!("summary: api_ops={} bridge_entries={} non_api_http={}", by_op.len(), bridge_entries, skipped_non_api);
    println!(
        "{:<38} {:>5} {:>5} {:>5} {:>5} {:>5} {:>5} {:>7} {:>7} {:>5} {:>5} {:>5} {:>5}  miss_diff / err_kind",
        "operation",
        "ans",
        "ok200",
        "hit",
        "miss",
        "pars",
        "err",
        "raw_it",
        "prs_it",
        "m_nam",
        "m_uri",
        "m_img",
        "m_dur"
    );
    println!("{}", "-".repeat(136));

    let mut tot_ans = 0usize;
    let mut tot_200 = 0usize;
    let mut tot_hit = 0usize;
    let mut tot_miss = 0usize;
    let mut tot_pars = 0usize;
    let mut tot_err = 0usize;
    let mut tot_raw = 0usize;
    let mut tot_prs = 0usize;
    let mut tot_mn = 0usize;
    let mut tot_mu = 0usize;
    let mut tot_mi = 0usize;
    let mut tot_md = 0usize;

    for (op, s) in &by_op {
        tot_ans += s.total;
        tot_200 += s.answers_200;
        tot_hit += s.hits;
        tot_miss += s.misses;
        tot_pars += s.parsed;
        tot_err += s.errors;
        tot_raw += s.check.raw_items;
        tot_prs += s.check.parsed_items;
        tot_mn += s.check.miss_name;
        tot_mu += s.check.miss_uri;
        tot_mi += s.check.miss_image;
        tot_md += s.check.miss_duration;

        let mut notes: Vec<String> = Vec::new();
        for d in &s.miss_diffs {
            notes.push(format!("MISS[{d}]"));
        }
        for (ek, c) in &s.error_kinds {
            notes.push(format!("ERR[{ek}:{c}]"));
        }
        let breakdown = format_breakdown(&s.check);
        if !breakdown.is_empty() {
            notes.push(breakdown);
        }

        println!(
            "{:<38} {:>5} {:>5} {:>5} {:>5} {:>5} {:>5} {:>7} {:>7} {:>5} {:>5} {:>5} {:>5}  {}",
            op,
            s.total,
            s.answers_200,
            s.hits,
            s.misses,
            s.parsed,
            s.errors,
            s.check.raw_items,
            s.check.parsed_items,
            s.check.miss_name,
            s.check.miss_uri,
            s.check.miss_image,
            s.check.miss_duration,
            notes.join(" | ")
        );
    }

    println!("{}", "-".repeat(136));
    println!(
        "{:<38} {:>5} {:>5} {:>5} {:>5} {:>5} {:>5} {:>7} {:>7} {:>5} {:>5} {:>5} {:>5}",
        "TOTAL",
        tot_ans,
        tot_200,
        tot_hit,
        tot_miss,
        tot_pars,
        tot_err,
        tot_raw,
        tot_prs,
        tot_mn,
        tot_mu,
        tot_mi,
        tot_md
    );
}

fn format_breakdown(c: &ParsedCheck) -> String {
    let mut parts = Vec::new();
    if c.raw_sections > 0 || c.parsed_sections > 0 {
        parts.push(format!("sec={}/{}", c.parsed_sections, c.raw_sections));
    }
    if c.raw_tracks > 0 || c.parsed_tracks > 0 {
        parts.push(format!("trk={}/{}", c.parsed_tracks, c.raw_tracks));
    }
    if c.raw_cards > 0 || c.parsed_cards > 0 {
        parts.push(format!("crd={}/{}", c.parsed_cards, c.raw_cards));
    }
    if c.raw_people > 0 || c.parsed_people > 0 {
        parts.push(format!("ppl={}/{}", c.parsed_people, c.raw_people));
    }
    if c.raw_lyrics > 0 || c.parsed_lyrics > 0 {
        parts.push(format!("lyr={}/{}", c.parsed_lyrics, c.raw_lyrics));
    }
    if c.raw_colors > 0 || c.parsed_colors > 0 {
        parts.push(format!("clr={}/{}", c.parsed_colors, c.raw_colors));
    }
    parts.join(",")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corrupt_lengths_do_not_overflow() {
        let bad = [10, 255, 255, 255, 255, 255, 255, 255, 255, 255, 1];
        assert!(proto_repeated_submsgs(&bad, 1).is_empty());
        assert!(!proto_item_flags(&bad).has_uri);
    }

    #[test]
    fn snapshot_diffs_never_show_search_text_or_usernames() {
        let sent = serde_json::json!({"query":"PRIVATE_FIXTURE","usernames":["PRIVATE_FIXTURE"]});
        let diffs = diff_json_vars(&sent, &Value::Null);
        assert!(!diffs.join(" ").contains("PRIVATE_FIXTURE"));
    }
}
