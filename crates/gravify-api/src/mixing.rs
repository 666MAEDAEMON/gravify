//! Playlist mixing requests, lenses, signals, and protobuf codecs.
//! Behavior and wire formats: `docs/spec/playlist-mixing.md`.

use crate::client::{encode_segment, SpotifyClient};
use crate::error::ApiError;
use crate::personal::text_field;
use crate::transport::TransportRequest;
use crate::wire::{
    decode_fields, decode_fields_with_raw, first_bytes, first_string, first_varint, write_bytes_field,
    write_string_field, write_tag, write_varint_field, WireField,
};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use gravify_model::{
    ArtistFact, ArtistFactKind, EqStyle, FilterFxStyle, FxEffectStyle, LoopingStyle, MixAction, MusicalKey,
    NotMixableReason, PlaylistItemMix, PlaylistLens, PlaylistMix, RootlistPosition, ThreeBandWaveform, TrackAudioInfo,
    TransitionCurvePoint, TransitionOverlap, TransitionPreset, TransitionPresetData, TransitionRecipe, Uri, UriKind,
    VolumeStyle,
};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Header name used to request server-side playlist lenses (`18163`, `Spotify.dll`).
pub const LENS_HEADER: &str = "spotify-apply-lenses";
/// The mixing lens identifier (`67686`).
pub const MIX_LENS: &str = "mix";

/// So long after a change the small answer about the mixing of a playlist is not trusted: it lags behind.
const MIX_SETTLES: Duration = Duration::from_secs(60);

/// The changes to the mixing of playlists that the server took: when, and which revision they were based on. All clones
/// of a client share them, so the player knows what a menu has changed.
#[derive(Default)]
pub(crate) struct Sent(Mutex<HashMap<Uri, (Instant, String)>>);

impl Sent {
    fn of(&self, playlist: &Uri) -> Option<(Instant, String)> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).get(&playlist.canonical_playlist()).cloned()
    }
}

const SIGNAL_MIX_STATE: &str = "mix-state";
const SIGNAL_AUTO_ON: &str = "mix-auto-toggle-on";
const SIGNAL_AUTO_OFF: &str = "mix-auto-toggle-off";
const SIGNAL_OPT_OUT: &str = "mix-opt-out";
const SIGNAL_REMOVE_OPT_OUT: &str = "mix-remove-opt-out";
const SIGNAL_SET_TRANSITION: &str = "set-transition";

const EXT_AUTO_LENS: u64 = 170;
const EXT_AUDIO_ATTRIBUTES_V2: u64 = 222;
const EXT_MIX_STATE: u64 = 225;
const EXT_THREEBAND_WAVEFORMS: u64 = 237;
const EXT_ARTIST_FACTS: u64 = 255;

const LENS_DECORATE: &str = "revision%2Cattributes%2Clength%2Cowner%2Ccapabilities%2Cstatus_code%2Ctimestamp";

impl SpotifyClient {
    /// Sends a playlist mixing signal (`mix-state`, `mix-auto-toggle-on`/`off`, or `mix-opt-out`/`mix-remove-opt-out`).
    pub async fn set_playlist_mix(&self, playlist: &Uri, revision: &str, action: MixAction) -> Result<(), ApiError> {
        match action {
            MixAction::OwnerToggle(to) => self.set_playlist_mix_state(playlist, revision, to).await,
            MixAction::AutoMix(to) => self.set_playlist_auto_mix(playlist, revision, to).await,
            MixAction::OptOut(to) => self.set_playlist_mix_opt_out(playlist, revision, to).await,
        }
    }

    /// The mixing of this playlist was changed a moment ago. Only the playlist itself says how, see
    /// [`Self::playlist_mix_lens`].
    pub fn mixing_just_changed(&self, playlist: &Uri) -> bool {
        self.mixing_sent.of(playlist).is_some_and(|(at, _)| at.elapsed() < MIX_SETTLES)
    }

    /// Another account begins.
    pub fn forget_mixing_changes(&self) {
        self.mixing_sent.0.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    /// Owner toggle: emits `mix-state` with `data = MixLensSignalData("mix")` and `clientPayload = OwnerMixStatePayload(to)`.
    /// The lens header goes along both ways: without it the server answers "off" with 304 and changes nothing (live).
    pub async fn set_playlist_mix_state(&self, playlist: &Uri, revision: &str, to: bool) -> Result<(), ApiError> {
        let mut about = Vec::new();
        write_string_field(&mut about, 1, MIX_LENS);
        let mut state = Vec::new();
        if to {
            write_varint_field(&mut state, 1, 1);
        }
        let signal = json!({
            "identifier": SIGNAL_MIX_STATE,
            "data": BASE64.encode(about),
            "clientPayload": BASE64.encode(state),
        });
        self.emit_playlist_signal(playlist, revision, signal, true).await
    }

    /// Non-owner AutoMix toggle: emits `mix-auto-toggle-on` or `mix-auto-toggle-off` (`18163`, `67686`).
    pub async fn set_playlist_auto_mix(&self, playlist: &Uri, revision: &str, to: bool) -> Result<(), ApiError> {
        let mut about = Vec::new();
        write_string_field(&mut about, 1, MIX_LENS);
        let signal = json!({
            "identifier": if to { SIGNAL_AUTO_ON } else { SIGNAL_AUTO_OFF },
            "data": BASE64.encode(about),
        });
        self.emit_playlist_signal(playlist, revision, signal, true).await
    }

    /// Listener opt-out toggle on another person's mixed playlist (`18163`, `67686`).
    pub async fn set_playlist_mix_opt_out(
        &self,
        playlist: &Uri,
        revision: &str,
        opt_out: bool,
    ) -> Result<(), ApiError> {
        let signal = json!({
            "identifier": if opt_out { SIGNAL_OPT_OUT } else { SIGNAL_REMOVE_OPT_OUT },
        });
        self.emit_playlist_signal(playlist, revision, signal, false).await
    }

    /// Saves or clears (`recipe = None`) the transition behind a row. The signal names the lens, the song and the id of
    /// the row in `data`, as the server offers it for each row of a mixed playlist (confirmed live).
    pub async fn set_playlist_transition(
        &self,
        playlist: &Uri,
        revision: &str,
        (item_uid, song): (&str, &Uri),
        recipe: Option<&TransitionRecipe>,
        previous: Option<(bool, &TransitionRecipe)>,
    ) -> Result<(), ApiError> {
        let row = hex::decode(item_uid).ok().filter(|id| !id.is_empty());
        let row = row.ok_or_else(|| ApiError::Decode("the row has no id".into()))?;
        let mut about = Vec::new();
        write_string_field(&mut about, 1, MIX_LENS);
        write_string_field(&mut about, 2, song.as_str());
        write_bytes_field(&mut about, 3, &row);
        let mut entry = serde_json::Map::new();
        entry.insert("identifier".into(), Value::String(SIGNAL_SET_TRANSITION.into()));
        entry.insert("data".into(), Value::String(BASE64.encode(about)));
        if let Some(recipe) = recipe {
            let mut payload = Vec::new();
            let encoded = BASE64.encode(encode_transition_recipe(recipe));
            write_string_field(&mut payload, 1, &encoded);
            if let Some((is_user_defined, prev)) = previous {
                let prev_b64 = BASE64.encode(encode_transition_recipe(prev));
                write_string_field(&mut payload, if is_user_defined { 4 } else { 3 }, &prev_b64);
            }
            entry.insert("clientPayload".into(), Value::String(BASE64.encode(payload)));
        }
        self.emit_playlist_signal(playlist, revision, Value::Object(entry), true).await
    }

    /// Reads the current revision of a playlist. Asked for as in the live check: without parameters, as JSON.
    pub async fn playlist_revision(&self, playlist: &Uri) -> Result<String, ApiError> {
        let id = playlist.canonical_playlist();
        let path = format!("/playlist/v2/playlist/{}", encode_segment(id.id()));
        let resp = self.spclient_get_json(&path).await?;
        resp.get("revision")
            .and_then(Value::as_str)
            .filter(|r| !r.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| ApiError::Decode("playlist response missing revision".into()))
    }

    /// Creates a duplicated copy of a mixed playlist (`POST /mix-list-lens/api/v0/duplicate`),
    /// returning the new playlist URI and its revision if included in the response.
    pub async fn duplicate_playlist_copy(
        &self,
        playlist: &Uri,
        overrides: &[(&str, &TransitionRecipe)],
    ) -> Result<(Uri, Option<String>), ApiError> {
        let transition_overrides: Vec<Value> = overrides
            .iter()
            .map(|(item_id, recipe)| {
                let raw_id = hex::decode(item_id).unwrap_or_else(|_| item_id.as_bytes().to_vec());
                json!({
                    "item_id": BASE64.encode(raw_id),
                    "transition": BASE64.encode(encode_transition_recipe(recipe)),
                })
            })
            .collect();
        let body = json!({
            "playlist_uri": playlist.canonical_playlist().as_str(),
            "transition_overrides": transition_overrides,
        });
        let resp = self.spclient_post_json("/mix-list-lens/api/v0/duplicate", &body).await?;
        let uri_str = text_field(&resp, "playlist_uri")?;
        let uri = Uri::from_api(&uri_str)
            .ok_or_else(|| ApiError::Decode("duplicate mixed playlist returned invalid uri".into()))?;
        let revision = resp.get("revision").and_then(Value::as_str).filter(|r| !r.is_empty()).map(str::to_owned);
        Ok((uri, revision))
    }

    /// Duplicates a mixed playlist with optional transition overrides (`33069`):
    /// `POST /mix-list-lens/api/v0/duplicate`, adds to rootlist top, fetches revision if omitted,
    /// and turns on `mix-state` (failing if the server refuses `mix-state`).
    pub async fn duplicate_mixed_playlist(
        &self,
        username: &str,
        playlist: &Uri,
        overrides: &[(&str, &TransitionRecipe)],
    ) -> Result<Uri, ApiError> {
        let (uri, revision) = self.duplicate_playlist_copy(playlist, overrides).await?;
        self.add_to_rootlist(username, std::slice::from_ref(&uri), RootlistPosition::Top).await?;
        let revision = match revision {
            Some(rev) => rev,
            None => self.playlist_revision(&uri).await?,
        };
        self.set_playlist_mix_state(&uri, &revision, true).await?;
        Ok(uri)
    }

    /// Reads playlist lens attributes and per-item transition recipes with `spotify-apply-lenses: mix`.
    /// Confirmed live on a playlist made for it (29 December 2026).
    pub async fn playlist_mix_lens(&self, playlist: &Uri) -> Result<PlaylistLens, ApiError> {
        let id = playlist.canonical_playlist();
        let base = self.endpoints().spclient_base.trim_end_matches('/');
        let url = format!("{base}/playlist/v2/playlist/{}?decorate={LENS_DECORATE}", encode_segment(id.id()));
        let req = TransportRequest::get(url)
            .with_header("Accept", "application/x-protobuf")
            .with_header(LENS_HEADER, MIX_LENS)
            .with_coalesce(true)
            .with_client_token(true);
        let resp = self.transport().send(req).await?;
        crate::client::ensure_http_ok(&resp.status, &resp.body)?;
        parse_lens_proto(&resp.body)
    }

    /// Queries `AUTO_LENS` (170) and `MIX_STATE` (225) extended metadata for a playlist (`18163`, `65175`).
    pub async fn playlist_mix_metadata(&self, playlist: &Uri) -> Result<(Vec<String>, bool), ApiError> {
        let canonical = playlist.canonical_playlist();
        let body = build_ext_request(&[(&canonical, &[EXT_AUTO_LENS, EXT_MIX_STATE])]);
        let bytes = self.spclient_post_proto("/extended-metadata/v0/extended-metadata", body).await?;
        let mut lenses = Vec::new();
        let mut is_mixed = false;
        visit_ext_response(&bytes, |kind, uri, payload| {
            if uri != canonical {
                return Ok(());
            }
            let fields = decode_fields(payload)?;
            match kind {
                EXT_AUTO_LENS => {
                    for f in fields.iter().filter(|f| f.number == 1 && f.wire_type == 2) {
                        lenses.push(String::from_utf8_lossy(f.bytes).into_owned());
                    }
                }
                EXT_MIX_STATE => {
                    is_mixed = first_varint(&fields, 1).unwrap_or(0) != 0;
                }
                _ => {}
            }
            Ok(())
        })?;
        Ok((lenses, is_mixed))
    }

    /// Fetches BPM and musical key (standard + Camelot + color) via `AUDIO_ATTRIBUTES_V2` (222) only (`40595`, `58463`).
    pub async fn track_audio_attributes(&self, tracks: &[Uri]) -> Result<HashMap<Uri, TrackAudioInfo>, ApiError> {
        let mut out: HashMap<Uri, TrackAudioInfo> = HashMap::new();
        let track_uris: Vec<&Uri> = tracks.iter().filter(|u| u.kind() == UriKind::Track).collect();
        for chunk in track_uris.chunks(100) {
            let queries: Vec<(&Uri, &[u64])> = chunk.iter().map(|&u| (u, &[EXT_AUDIO_ATTRIBUTES_V2][..])).collect();
            let body = build_ext_request(&queries);
            let bytes = self.spclient_post_proto("/extended-metadata/v0/extended-metadata", body).await?;
            visit_ext_response(&bytes, |kind, uri, payload| {
                if kind == EXT_AUDIO_ATTRIBUTES_V2 {
                    let entry = out.entry(uri).or_default();
                    let (bpm, key) = decode_audio_attributes_v2(payload)?;
                    if bpm.is_some() {
                        entry.bpm = bpm;
                    }
                    if key.is_some() {
                        entry.key = key;
                    }
                }
                Ok(())
            })?;
        }
        Ok(out)
    }

    /// Fetches 3-band waveforms via `THREEBAND_WAVEFORMS` (237) only (`65175`, `15250`).
    pub async fn track_waveforms(&self, tracks: &[Uri]) -> Result<HashMap<Uri, ThreeBandWaveform>, ApiError> {
        let mut out: HashMap<Uri, ThreeBandWaveform> = HashMap::new();
        let track_uris: Vec<&Uri> = tracks.iter().filter(|u| u.kind() == UriKind::Track).collect();
        for chunk in track_uris.chunks(100) {
            let queries: Vec<(&Uri, &[u64])> = chunk.iter().map(|&u| (u, &[EXT_THREEBAND_WAVEFORMS][..])).collect();
            let body = build_ext_request(&queries);
            let bytes = self.spclient_post_proto("/extended-metadata/v0/extended-metadata", body).await?;
            visit_ext_response(&bytes, |kind, uri, payload| {
                if kind == EXT_THREEBAND_WAVEFORMS {
                    let wf = decode_three_band_waveform(payload)?;
                    if wf.is_valid() {
                        out.insert(uri, wf);
                    }
                }
                Ok(())
            })?;
        }
        Ok(out)
    }

    /// What the service says about an artist in the window about them, in the language of the user. Those about a
    /// voice made by a machine are left out, as in the official client. docs/spec/windows.md, 2.1.
    pub async fn artist_facts(&self, artist: &Uri) -> Result<Vec<ArtistFact>, ApiError> {
        let body = build_ext_request(&[(artist, &[EXT_ARTIST_FACTS])]);
        let bytes = self.spclient_post_proto("/extended-metadata/v0/extended-metadata", body).await?;
        let mut out = Vec::new();
        visit_ext_response(&bytes, |kind, _, payload| {
            if kind == EXT_ARTIST_FACTS {
                for field in decode_fields(payload)?.iter().filter(|f| f.number == 2) {
                    out.extend(decode_artist_fact(field.bytes)?);
                }
            }
            Ok(())
        })?;
        Ok(out)
    }

    /// Fetches BPM, musical key (standard + Camelot + color), and 3-band waveforms for tracks
    /// via `AUDIO_ATTRIBUTES_V2` (222) and `THREEBAND_WAVEFORMS` (237) (`40595`, `65175`, `58463`).
    pub async fn track_mix_audio(&self, tracks: &[Uri]) -> Result<HashMap<Uri, TrackAudioInfo>, ApiError> {
        let mut out: HashMap<Uri, TrackAudioInfo> = HashMap::new();
        let track_uris: Vec<&Uri> = tracks.iter().filter(|u| u.kind() == UriKind::Track).collect();
        for chunk in track_uris.chunks(100) {
            let queries: Vec<(&Uri, &[u64])> =
                chunk.iter().map(|&u| (u, &[EXT_AUDIO_ATTRIBUTES_V2, EXT_THREEBAND_WAVEFORMS][..])).collect();
            let body = build_ext_request(&queries);
            let bytes = self.spclient_post_proto("/extended-metadata/v0/extended-metadata", body).await?;
            visit_ext_response(&bytes, |kind, uri, payload| {
                let entry = out.entry(uri).or_default();
                match kind {
                    EXT_AUDIO_ATTRIBUTES_V2 => {
                        let (bpm, key) = decode_audio_attributes_v2(payload)?;
                        if bpm.is_some() {
                            entry.bpm = bpm;
                        }
                        if key.is_some() {
                            entry.key = key;
                        }
                    }
                    EXT_THREEBAND_WAVEFORMS => {
                        let wf = decode_three_band_waveform(payload)?;
                        if wf.is_valid() {
                            entry.waveform = Some(wf);
                        }
                    }
                    _ => {}
                }
                Ok(())
            })?;
        }
        Ok(out)
    }

    async fn emit_playlist_signal(
        &self,
        playlist: &Uri,
        revision: &str,
        signal: Value,
        apply_mix_lens: bool,
    ) -> Result<(), ApiError> {
        // The change before this one made another revision, and the page may not have it yet.
        let revision = match self.mixing_sent.of(playlist) {
            Some((_, used)) if used == revision => self.playlist_revision(playlist).await?,
            _ => revision.to_owned(),
        };
        let body = json!({
            "baseRevision": revision,
            "emittedSignals": [signal],
        });
        let base = self.endpoints().spclient_base.trim_end_matches('/');
        let url = format!("{base}/playlist/v2/playlist/{}/signals", encode_segment(playlist.canonical_playlist().id()));
        let mut request = TransportRequest::post_json(url, &body)?.with_coalesce(false).with_client_token(true);
        if apply_mix_lens {
            request = request.with_header(LENS_HEADER, MIX_LENS);
        }
        self.send_write(request).await?;
        let mut sent = self.mixing_sent.0.lock().unwrap_or_else(|e| e.into_inner());
        sent.insert(playlist.canonical_playlist(), (Instant::now(), revision));
        Ok(())
    }
}

/// Parses playlist-level mixing attributes from a `(key, value)` iterator (`64495`, `73617`).
pub(crate) fn parse_playlist_mix_attrs<'a>(attrs: impl Iterator<Item = (&'a str, &'a str)>) -> PlaylistMix {
    let mut mix = PlaylistMix::default();
    for (k, v) in attrs {
        match k {
            "mix" => mix.mixed |= v == "true",
            "mix-type" => {
                if v == "only-auto" {
                    mix.only_auto = true;
                    mix.mixed = true;
                }
            }
            "has-custom-transitions" => mix.has_custom_transitions = v == "true",
            _ => {}
        }
    }
    mix
}

/// Parses item-level mixing attributes (`custom_reporting_attribution`, `not-mixable`, `item.speed`,
/// `automix.auto_transition_recipe`, `automix.backend_auto_transition`) (`82736`, `18163`).
pub(crate) fn parse_item_mix_attrs<'a>(attrs: impl Iterator<Item = (&'a str, &'a str)>) -> PlaylistItemMix {
    let mut out = PlaylistItemMix::default();
    let mut not_mixable_flag = false;
    let mut not_mixable_reason: Option<&str> = None;
    for (k, v) in attrs {
        match k {
            "custom_reporting_attribution" if v == "MixedPlaylist" => out.decorated = true,
            "not-mixable" => {
                out.decorated = true;
                not_mixable_flag = v == "true";
            }
            "not-mixable.reason" => not_mixable_reason = Some(v),
            "item.speed" => out.set_speed(v.parse::<f64>().ok()),
            "automix.auto_transition_recipe" => {
                if let Ok(bytes) = BASE64.decode(v) {
                    out.transition = decode_transition_recipe(&bytes).ok();
                }
            }
            "automix.backend_auto_transition" => {
                if let Ok(bytes) = BASE64.decode(v) {
                    out.backend_auto_transition = decode_transition_recipe(&bytes).ok();
                }
            }
            _ => {}
        }
    }
    if not_mixable_flag {
        out.not_mixable = Some(NotMixableReason::from_attr(not_mixable_reason));
    }
    out
}

/// Decodes a `TransitionRecipe` (`AutoTransitionRecipe`, module `47619`).
/// Preserves unknown fields, overlap fields 12–15, preset fields 13/14/15/17, and multi-band curve lanes as raw bytes.
pub fn decode_transition_recipe(bytes: &[u8]) -> Result<TransitionRecipe, ApiError> {
    let fields = decode_fields_with_raw(bytes)?;
    let mut recipe = TransitionRecipe::default();
    for (f, raw) in fields {
        match (f.number, f.wire_type) {
            (1, 2) => recipe.overlap = Some(decode_overlap(f.bytes)?),
            (2, 2) => recipe.preset = Some(decode_preset(f.bytes)?),
            (3, 0) => recipe.is_overlap_override = f.varint != 0,
            (4, 0) => recipe.is_preset_id_override = f.varint != 0,
            (5, 0) => recipe.beatmatch_preference = f.varint as i32,
            _ => recipe.raw_extra.push((f.number, raw.to_vec())),
        }
    }
    Ok(recipe)
}

/// Encodes a `TransitionRecipe` into protobuf wire bytes (`47619`), preserving any untouched raw fields byte for byte.
pub fn encode_transition_recipe(recipe: &TransitionRecipe) -> Vec<u8> {
    let mut out = Vec::new();
    if let Some(overlap) = &recipe.overlap {
        write_bytes_field(&mut out, 1, &encode_overlap(overlap));
    }
    if let Some(preset) = &recipe.preset {
        write_bytes_field(&mut out, 2, &encode_preset(preset));
    }
    if recipe.is_overlap_override {
        write_varint_field(&mut out, 3, 1);
    }
    if recipe.is_preset_id_override {
        write_varint_field(&mut out, 4, 1);
    }
    if recipe.beatmatch_preference != 0 {
        write_varint_field(&mut out, 5, recipe.beatmatch_preference as i64 as u64);
    }
    for (_, raw) in &recipe.raw_extra {
        out.extend_from_slice(raw);
    }
    out
}

fn decode_overlap(bytes: &[u8]) -> Result<TransitionOverlap, ApiError> {
    let fields = decode_fields_with_raw(bytes)?;
    let mut o = TransitionOverlap::default();
    for (f, raw) in fields {
        match (f.number, f.wire_type) {
            (1, 2) => o.track_a_row_id = String::from_utf8_lossy(f.bytes).into(),
            (2, 2) => o.track_b_row_id = String::from_utf8_lossy(f.bytes).into(),
            (3, 0) => o.start_a_ms = f.varint as i32,
            (4, 0) => o.start_b_ms = f.varint as i32,
            (5, 0) => o.duration_ms = f.varint as i32,
            (6, 5) => o.speed_a = Some(f32_le(f.bytes)),
            (7, 5) => o.speed_b = Some(f32_le(f.bytes)),
            (8, 0) => o.duration_bars = Some(f.varint as i32),
            (9, 0) => o.is_beatmatched = f.varint != 0,
            (10, 2) => o.track_a_uri = String::from_utf8_lossy(f.bytes).into(),
            (11, 2) => o.track_b_uri = String::from_utf8_lossy(f.bytes).into(),
            (16, 5) => o.bpm_a = f32_le(f.bytes),
            (17, 5) => o.bpm_b = f32_le(f.bytes),
            (18, 1) => o.item_speed_a = f64_le(f.bytes),
            (19, 1) => o.item_speed_b = f64_le(f.bytes),
            _ => o.raw_extra.push((f.number, raw.to_vec())),
        }
    }
    Ok(o)
}

fn encode_overlap(o: &TransitionOverlap) -> Vec<u8> {
    let mut out = Vec::new();
    if !o.track_a_row_id.is_empty() {
        write_string_field(&mut out, 1, &o.track_a_row_id);
    }
    if !o.track_b_row_id.is_empty() {
        write_string_field(&mut out, 2, &o.track_b_row_id);
    }
    if o.start_a_ms != 0 {
        write_varint_field(&mut out, 3, o.start_a_ms as i64 as u64);
    }
    if o.start_b_ms != 0 {
        write_varint_field(&mut out, 4, o.start_b_ms as i64 as u64);
    }
    if o.duration_ms != 0 {
        write_varint_field(&mut out, 5, o.duration_ms as i64 as u64);
    }
    if let Some(s) = o.speed_a {
        write_f32_field(&mut out, 6, s);
    }
    if let Some(s) = o.speed_b {
        write_f32_field(&mut out, 7, s);
    }
    if let Some(bars) = o.duration_bars {
        write_varint_field(&mut out, 8, bars as i64 as u64);
    }
    if o.is_beatmatched {
        write_varint_field(&mut out, 9, 1);
    }
    if !o.track_a_uri.is_empty() {
        write_string_field(&mut out, 10, &o.track_a_uri);
    }
    if !o.track_b_uri.is_empty() {
        write_string_field(&mut out, 11, &o.track_b_uri);
    }
    for (num, raw) in &o.raw_extra {
        if *num <= 15 {
            out.extend_from_slice(raw);
        }
    }
    if o.bpm_a != 0.0 {
        write_f32_field(&mut out, 16, o.bpm_a);
    }
    if o.bpm_b != 0.0 {
        write_f32_field(&mut out, 17, o.bpm_b);
    }
    if o.item_speed_a != 0.0 {
        write_f64_field(&mut out, 18, o.item_speed_a);
    }
    if o.item_speed_b != 0.0 {
        write_f64_field(&mut out, 19, o.item_speed_b);
    }
    for (num, raw) in &o.raw_extra {
        if *num > 15 {
            out.extend_from_slice(raw);
        }
    }
    out
}

fn decode_preset(bytes: &[u8]) -> Result<TransitionPresetData, ApiError> {
    let fields = decode_fields_with_raw(bytes)?;
    let mut p = TransitionPresetData::default();
    let style_id = |b: &[u8]| -> Result<i32, ApiError> {
        let sub = decode_fields(b)?;
        Ok(first_varint(&sub, 1).unwrap_or(0) as i32)
    };
    for (f, raw) in fields {
        match (f.number, f.wire_type) {
            (1, 0) => p.id = TransitionPreset::from_i32(f.varint as i32),
            (2, 0) => p.preset_type = f.varint as i32,
            (3, 2) => p.volume_style_override = Some(VolumeStyle::from_i32(style_id(f.bytes)?)),
            (4, 2) => p.eq_style_override = Some(EqStyle::from_i32(style_id(f.bytes)?)),
            (5, 2) => p.filter_fx_style_override = Some(FilterFxStyle::from_i32(style_id(f.bytes)?)),
            (6, 2) => {
                p.has_curve_overrides = true;
                p.volume_out_curve = decode_curve_points(f.bytes)?;
                p.raw_curve_lanes.push((6, raw.to_vec()));
            }
            (7, 2) => {
                p.has_curve_overrides = true;
                p.volume_in_curve = decode_curve_points(f.bytes)?;
                p.raw_curve_lanes.push((7, raw.to_vec()));
            }
            (8, 2) => {
                p.has_curve_overrides = true;
                p.eq_out_curve = decode_first_curve_override(f.bytes)?;
                p.other_bands.extend(other_bands(8, f.bytes)?);
                p.raw_curve_lanes.push((8, raw.to_vec()));
            }
            (9, 2) => {
                p.has_curve_overrides = true;
                p.eq_in_curve = decode_first_curve_override(f.bytes)?;
                p.other_bands.extend(other_bands(9, f.bytes)?);
                p.raw_curve_lanes.push((9, raw.to_vec()));
            }
            (10, 2) => {
                p.has_curve_overrides = true;
                p.filter_out_curve = decode_first_curve_override(f.bytes)?;
                p.other_bands.extend(other_bands(10, f.bytes)?);
                p.raw_curve_lanes.push((10, raw.to_vec()));
            }
            (11, 2) => {
                p.has_curve_overrides = true;
                p.filter_in_curve = decode_first_curve_override(f.bytes)?;
                p.other_bands.extend(other_bands(11, f.bytes)?);
                p.raw_curve_lanes.push((11, raw.to_vec()));
            }
            (12, 2) => p.fx_style_override = Some(FxEffectStyle::from_i32(style_id(f.bytes)?)),
            (13 | 14 | 17, 2) => {
                p.has_curve_overrides = true;
                p.raw_extra.push((f.number, raw.to_vec()));
            }
            (16, 2) => p.looping_style_override = Some(LoopingStyle::from_i32(style_id(f.bytes)?)),
            _ => p.raw_extra.push((f.number, raw.to_vec())),
        }
        let unknown = match f.number {
            1 => p.id == TransitionPreset::Unknown,
            3 => p.volume_style_override == Some(VolumeStyle::Unknown),
            4 => p.eq_style_override == Some(EqStyle::Unknown),
            5 => p.filter_fx_style_override == Some(FilterFxStyle::Unknown),
            12 => p.fx_style_override == Some(FxEffectStyle::Unknown),
            16 => p.looping_style_override == Some(LoopingStyle::Unknown),
            _ => false,
        };
        if unknown {
            p.raw_extra.push((f.number, raw.to_vec()));
        }
    }
    Ok(p)
}

fn encode_preset(p: &TransitionPresetData) -> Vec<u8> {
    let mut out = Vec::new();
    // A number from a newer client goes back as it came. Once the user has chosen something else, it is gone.
    let as_it_came = |buf: &mut Vec<u8>, field: u32| {
        p.raw_extra.iter().filter(|(n, _)| *n == field).for_each(|(_, raw)| buf.extend_from_slice(raw));
    };
    match p.id {
        TransitionPreset::Unknown => as_it_came(&mut out, 1),
        TransitionPreset::None => {}
        id => write_varint_field(&mut out, 1, id.as_i32() as u64),
    }
    if p.preset_type != 0 {
        write_varint_field(&mut out, 2, p.preset_type as i64 as u64);
    }
    let write_style = |buf: &mut Vec<u8>, field: u32, v: i32| {
        if v < 0 {
            return as_it_came(buf, field);
        }
        let mut inner = Vec::new();
        if v != 0 {
            write_varint_field(&mut inner, 1, v as i64 as u64);
        }
        write_bytes_field(buf, field, &inner);
    };
    if let Some(s) = p.volume_style_override {
        write_style(&mut out, 3, s.as_i32());
    }
    if let Some(s) = p.eq_style_override {
        write_style(&mut out, 4, s.as_i32());
    }
    if let Some(s) = p.filter_fx_style_override {
        write_style(&mut out, 5, s.as_i32());
    }
    let write_curve = |buf: &mut Vec<u8>, field: u32, pts: &[TransitionCurvePoint], wrapped: bool| {
        let mut had_raw = false;
        for (num, raw) in &p.raw_curve_lanes {
            if *num == field {
                buf.extend_from_slice(raw);
                had_raw = true;
            }
        }
        if !had_raw && !pts.is_empty() {
            if wrapped {
                let mut wrap = Vec::new();
                write_bytes_field(&mut wrap, 1, &encode_curve_points(pts));
                // The other bands of a lane that was drawn anew here.
                for (_, raw) in p.other_bands.iter().filter(|(n, _)| *n == field) {
                    wrap.extend_from_slice(raw);
                }
                write_bytes_field(buf, field, &wrap);
            } else {
                write_bytes_field(buf, field, &encode_curve_points(pts));
            }
        }
    };
    write_curve(&mut out, 6, &p.volume_out_curve, false);
    write_curve(&mut out, 7, &p.volume_in_curve, false);
    write_curve(&mut out, 8, &p.eq_out_curve, true);
    write_curve(&mut out, 9, &p.eq_in_curve, true);
    write_curve(&mut out, 10, &p.filter_out_curve, true);
    write_curve(&mut out, 11, &p.filter_in_curve, true);
    if let Some(s) = p.fx_style_override {
        write_style(&mut out, 12, s.as_i32());
    }
    for (num, raw) in &p.raw_extra {
        if matches!(num, 2 | 6..=11 | 13..=15) {
            out.extend_from_slice(raw);
        }
    }
    if let Some(s) = p.looping_style_override {
        write_style(&mut out, 16, s.as_i32());
    }
    for (num, raw) in &p.raw_extra {
        if *num > 16 {
            out.extend_from_slice(raw);
        }
    }
    out
}

/// Straight lines that take the place of a bent piece of a curve.
const BENT: usize = 12;

/// Two numbers with these field numbers. What is 0 is not on the wire.
fn pair(fields: &[WireField<'_>], numbers: [u32; 2]) -> (f64, f64) {
    let [a, b] = numbers.map(|n| {
        let of = |f: &&WireField<'_>| f.number == n && matches!(f.wire_type, 1 | 5);
        fields.iter().find(of).map_or(0.0, |f| if f.wire_type == 1 { f64_le(f.bytes) } else { f32_le(f.bytes).into() })
    });
    (a, b)
}

/// The curve of a lane (`docs/spec/playlist-mixing.md`, "Curves on the wire"), with bent pieces as short straight lines.
fn decode_curve_points(bytes: &[u8]) -> Result<Vec<TransitionCurvePoint>, ApiError> {
    let fields = decode_fields(bytes)?;
    let lane = fields.iter().filter(|f| f.number == 1 && f.wire_type == 2);
    let pieces = lane.map(|f| decode_fields(f.bytes)).collect::<Result<Vec<_>, _>>()?;
    let point = |(position, value): (f64, f64)| TransitionCurvePoint { position: position as f32, value: value as f32 };
    // Somebody else's list may say anything. What is no number would go through the volume to the output.
    let makes_sense = |p: &TransitionCurvePoint| p.position.is_finite() && p.value.is_finite();
    // gravify wrote single points up to 0.9, in numbers of four bytes.
    if pieces.iter().flatten().any(|f| f.wire_type == 5) {
        return Ok(pieces.iter().map(|p| point(pair(p, [1, 2]))).filter(makes_sense).collect());
    }
    let (low, high) = pair(&fields, [3, 4]);
    let scale = |y: f64| if high > low { (y - low) / (high - low) } else { y };
    let mut points: Vec<TransitionCurvePoint> = Vec::new();
    for piece in &pieces {
        let (start, end) = pair(piece, [2, 3]);
        let inner = piece.iter().filter(|f| f.number == 1 && f.wire_type == 2);
        let inner = inner.map(|f| Ok(pair(&decode_fields(f.bytes)?, [1, 2]))).collect::<Result<Vec<_>, ApiError>>()?;
        let steps = |n: usize| (0..=n).map(move |i| i as f64 / n as f64);
        let all: Vec<(f64, f64)> = match inner[..] {
            // The points in the middle pull the line towards them.
            [(_, a), (_, b), (_, c), (_, d)] => {
                let height = |t: f64| {
                    let s = 1.0 - t;
                    s * s * s * a + 3.0 * s * s * t * b + 3.0 * s * t * t * c + t * t * t * d
                };
                steps(BENT).map(|t| (t, height(t))).collect()
            }
            _ => inner,
        };
        for (x, y) in all {
            let next = point((start + x * (end - start), scale(y)));
            if makes_sense(&next) && points.last() != Some(&next) {
                points.push(next);
            }
        }
    }
    Ok(points)
}

fn decode_first_curve_override(bytes: &[u8]) -> Result<Vec<TransitionCurvePoint>, ApiError> {
    let fields = decode_fields(bytes)?;
    if let Some(first) = first_bytes(&fields, 1) {
        decode_curve_points(first)
    } else {
        Ok(Vec::new())
    }
}

/// Everything beside the first curve of an equalizer or filter lane, as it came.
fn other_bands(lane: u32, bytes: &[u8]) -> Result<Vec<(u32, Vec<u8>)>, ApiError> {
    let fields = decode_fields_with_raw(bytes)?;
    Ok(fields.into_iter().filter(|(f, _)| f.number != 1).map(|(_, raw)| (lane, raw.to_vec())).collect())
}

/// Straight pieces from point to point, from 0 to 1 in height.
fn encode_curve_points(points: &[TransitionCurvePoint]) -> Vec<u8> {
    let number = |to: &mut Vec<u8>, field, value: f64| {
        if value != 0.0 {
            write_f64_field(to, field, value);
        }
    };
    // One point is the same height all along.
    let flat = points
        .first()
        .filter(|_| points.len() == 1)
        .map(|p| [0.0, 1.0].map(|position| TransitionCurvePoint { position, value: p.value }));
    let mut out = Vec::new();
    for ends in flat.as_ref().map_or(points, |f| &f[..]).windows(2) {
        let mut piece = Vec::new();
        for (x, end) in [0.0, 1.0].into_iter().zip(ends) {
            let mut point = Vec::new();
            number(&mut point, 1, x);
            number(&mut point, 2, end.value.into());
            write_bytes_field(&mut piece, 1, &point);
        }
        number(&mut piece, 2, ends[0].position.into());
        number(&mut piece, 3, ends[1].position.into());
        write_bytes_field(&mut out, 1, &piece);
    }
    if !out.is_empty() {
        write_f64_field(&mut out, 4, 1.0);
    }
    out
}

/// Decodes `AUDIO_ATTRIBUTES_V2` (`40595`).
pub fn decode_audio_attributes_v2(bytes: &[u8]) -> Result<(Option<f64>, Option<MusicalKey>), ApiError> {
    let fields = decode_fields(bytes)?;
    let mut bpm = None;
    let mut key = None;
    for f in fields {
        match (f.number, f.wire_type) {
            (1, 1) => {
                let v = f64_le(f.bytes);
                if v.is_finite() && v > 0.0 {
                    bpm = Some(v);
                }
            }
            (2, 2) => {
                let kf = decode_fields(f.bytes)?;
                let standard_key: Arc<str> = first_string(&kf, 1).into();
                let minor = first_varint(&kf, 2) == Some(1);
                let (camelot, color): (Arc<str>, Arc<str>) = if let Some(cf_bytes) = first_bytes(&kf, 3) {
                    let cf = decode_fields(cf_bytes)?;
                    (first_string(&cf, 1).into(), first_string(&cf, 2).into())
                } else {
                    (Arc::from(""), Arc::from(""))
                };
                if !standard_key.is_empty() || !camelot.is_empty() {
                    key = Some(MusicalKey { standard_key, minor, camelot, color });
                }
            }
            _ => {}
        }
    }
    Ok((bpm, key))
}

/// Decodes `THREEBAND_WAVEFORMS` (`65175`, `t5`).
pub fn decode_three_band_waveform(bytes: &[u8]) -> Result<ThreeBandWaveform, ApiError> {
    let fields = decode_fields(bytes)?;
    let mut wf = ThreeBandWaveform::default();
    for f in fields {
        match (f.number, f.wire_type) {
            (1, 0) => wf.sample_rate = f.varint as i32,
            (2, 0) => wf.sample_window_ms = f.varint as i32,
            (3, 0) => wf.lows.push(f.varint as i32),
            (3, 2) => decode_packed_i32(f.bytes, &mut wf.lows)?,
            (4, 0) => wf.mids.push(f.varint as i32),
            (4, 2) => decode_packed_i32(f.bytes, &mut wf.mids)?,
            (5, 0) => wf.highs.push(f.varint as i32),
            (5, 2) => decode_packed_i32(f.bytes, &mut wf.highs)?,
            _ => {}
        }
    }
    wf.compute_maxima();
    Ok(wf)
}

fn parse_lens_proto(bytes: &[u8]) -> Result<PlaylistLens, ApiError> {
    let list = decode_fields(bytes)?;
    let mut out = PlaylistLens::default();
    // The attributes of the list are field 3, their pairs of a key and a value field 12 (read from a live answer).
    if let Some(attrs_bytes) = first_bytes(&list, 3) {
        let attrs = decode_fields(attrs_bytes)?;
        let mut pairs = Vec::new();
        for f in attrs.iter().filter(|f| f.number == 12 && f.wire_type == 2) {
            let kv = decode_fields(f.bytes)?;
            let k = first_string(&kv, 1);
            let v = first_string(&kv, 2);
            if !k.is_empty() {
                pairs.push((k, v));
            }
        }
        out.mix = parse_playlist_mix_attrs(pairs.iter().map(|(k, v)| (k.as_str(), v.as_str())));
    }
    // Contents (`5` in SelectedListContent): items (`3`) each with uri (`1`) and ItemAttributes (`2`).
    if let Some(contents_bytes) = first_bytes(&list, 5) {
        let contents = decode_fields(contents_bytes)?;
        // The signals that the list takes now. "Turn off" is offered only while it is on.
        for signal in contents.iter().filter(|f| f.number == 5 && f.wire_type == 2) {
            match first_string(&decode_fields(signal.bytes)?, 1).as_str() {
                SIGNAL_AUTO_OFF => out.mix.auto_mix_on = true,
                SIGNAL_REMOVE_OPT_OUT => out.mix.opted_out = true,
                _ => {}
            }
        }
        for item_f in contents.iter().filter(|f| f.number == 3 && f.wire_type == 2) {
            let item = decode_fields(item_f.bytes)?;
            let uri = Uri::from_api(&first_string(&item, 1));
            let mut uid: Option<Arc<str>> = None;
            let mut pairs = Vec::new();
            if let Some(attr_bytes) = first_bytes(&item, 2) {
                let attr = decode_fields(attr_bytes)?;
                if let Some(id_bytes) = first_bytes(&attr, 12).filter(|b| !b.is_empty()) {
                    uid = Some(hex::encode(id_bytes).into());
                }
                for fa in attr.iter().filter(|f| f.number == 11 && f.wire_type == 2) {
                    let kv = decode_fields(fa.bytes)?;
                    let k = first_string(&kv, 1);
                    let v = first_string(&kv, 2);
                    if !k.is_empty() {
                        pairs.push((k, v));
                    }
                }
            }
            let item_mix = parse_item_mix_attrs(pairs.iter().map(|(k, v)| (k.as_str(), v.as_str())));
            out.items.push((uid, uri, item_mix));
        }
    }
    Ok(out)
}

fn decode_artist_fact(bytes: &[u8]) -> Result<Option<ArtistFact>, ApiError> {
    let fields = decode_fields(bytes)?;
    if first_varint(&fields, 5) == Some(1) {
        return Ok(Some(ArtistFact { kind: ArtistFactKind::Verified, text: "".into() }));
    }
    let text = first_string(&fields, 6);
    let has = |number: u64| fields.iter().any(|f| u64::from(f.number) == number);
    let kind = match () {
        _ if text.is_empty() => return Ok(None),
        _ if first_varint(&fields, 2) == Some(1) => ArtistFactKind::Registered,
        _ if has(3) => ArtistFactKind::Releases,
        _ if has(1) => ArtistFactKind::EditorialPlaylists,
        _ if has(4) => ArtistFactKind::Tours,
        _ if has(8) => ArtistFactKind::FreshFinds,
        _ => return Ok(None),
    };
    Ok(Some(ArtistFact { kind, text: text.into() }))
}

fn build_ext_request(entities: &[(&Uri, &[u64])]) -> Vec<u8> {
    let mut body = Vec::new();
    for (uri, kinds) in entities {
        let mut req = Vec::new();
        write_string_field(&mut req, 1, uri.as_str());
        for &kind in *kinds {
            let mut ext = Vec::new();
            write_varint_field(&mut ext, 1, kind);
            write_bytes_field(&mut req, 2, &ext);
        }
        write_bytes_field(&mut body, 2, &req);
    }
    body
}

fn visit_ext_response(
    bytes: &[u8],
    mut f: impl FnMut(u64, Uri, &[u8]) -> Result<(), ApiError>,
) -> Result<(), ApiError> {
    let batch = decode_fields(bytes)?;
    for group in batch.iter().filter(|f| f.number == 2 && f.wire_type == 2) {
        let group = decode_fields(group.bytes)?;
        let Some(kind) = first_varint(&group, 2) else { continue };
        for entry in group.iter().filter(|f| f.number == 3 && f.wire_type == 2) {
            let row = decode_fields(entry.bytes)?;
            let header = first_bytes(&row, 1).map(decode_fields).transpose()?.unwrap_or_default();
            if !matches!(first_varint(&header, 1), None | Some(0 | 200)) {
                continue;
            }
            let Some(uri) = Uri::from_api(&first_string(&row, 2)) else { continue };
            let Some(any_bytes) = first_bytes(&row, 3) else { continue };
            let any = decode_fields(any_bytes)?;
            if let Some(payload) = first_bytes(&any, 2) {
                f(kind, uri, payload)?;
            }
        }
    }
    Ok(())
}

fn decode_packed_i32(input: &[u8], out: &mut Vec<i32>) -> Result<(), ApiError> {
    let mut pos = 0;
    while pos < input.len() {
        let mut value = 0u64;
        let mut shift = 0u32;
        loop {
            if pos >= input.len() {
                return Err(ApiError::Decode("truncated packed varint".into()));
            }
            let byte = input[pos];
            pos += 1;
            value |= ((byte & 0x7f) as u64) << shift;
            if (byte & 0x80) == 0 {
                break;
            }
            shift += 7;
            if shift >= 64 {
                return Err(ApiError::Decode("packed varint overflow".into()));
            }
        }
        out.push(value as i32);
    }
    Ok(())
}

fn f32_le(bytes: &[u8]) -> f32 {
    bytes.try_into().map(f32::from_le_bytes).unwrap_or(0.0)
}

fn f64_le(bytes: &[u8]) -> f64 {
    bytes.try_into().map(f64::from_le_bytes).unwrap_or(0.0)
}

fn write_f32_field(buf: &mut Vec<u8>, field_number: u32, value: f32) {
    write_tag(buf, field_number, 5);
    buf.extend_from_slice(&value.to_le_bytes());
}

fn write_f64_field(buf: &mut Vec<u8>, field_number: u32, value: f64) {
    write_tag(buf, field_number, 1);
    buf.extend_from_slice(&value.to_le_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::{HttpMethod, Transport, TransportResponse};
    use crate::wire::write_varint;
    use async_trait::async_trait;
    use std::sync::Mutex;

    struct RecordingTransport {
        requests: Mutex<Vec<TransportRequest>>,
        replies: Mutex<Vec<TransportResponse>>,
    }

    impl RecordingTransport {
        fn with_replies(replies: Vec<TransportResponse>) -> Arc<Self> {
            Arc::new(Self { requests: Mutex::new(Vec::new()), replies: Mutex::new(replies) })
        }
    }

    #[async_trait]
    impl Transport for RecordingTransport {
        async fn send(&self, request: TransportRequest) -> Result<TransportResponse, ApiError> {
            self.requests.lock().unwrap().push(request);
            let mut replies = self.replies.lock().unwrap();
            if replies.is_empty() {
                Ok(TransportResponse {
                    status: 200,
                    headers: vec![],
                    body: b"{}".to_vec(),
                    content_type: Some("application/json".into()),
                })
            } else {
                Ok(replies.remove(0))
            }
        }
    }

    fn header<'a>(req: &'a TransportRequest, name: &str) -> Option<&'a str> {
        req.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }

    #[tokio::test]
    async fn facts_about_an_artist_keep_their_order_and_skip_what_is_not_shown() {
        let fact = |number: u32, flag: bool, text: &str| {
            let mut fact = Vec::new();
            if flag {
                write_varint_field(&mut fact, number, 1);
            } else {
                write_bytes_field(&mut fact, number, b"");
            }
            if !text.is_empty() {
                write_string_field(&mut fact, 6, text);
            }
            fact
        };
        let mut facts = Vec::new();
        write_string_field(&mut facts, 1, "a1");
        for one in [
            fact(5, true, ""),
            fact(3, false, "Since 2018"),
            fact(7, false, "A machine"),
            fact(1, false, "On playlists"),
            fact(2, true, "Claimed"),
            fact(4, false, ""),
        ] {
            write_bytes_field(&mut facts, 2, &one);
        }
        let (mut any, mut row, mut group, mut batch) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        write_bytes_field(&mut any, 2, &facts);
        write_string_field(&mut row, 2, "spotify:artist:a1");
        write_bytes_field(&mut row, 3, &any);
        write_varint_field(&mut group, 2, EXT_ARTIST_FACTS);
        write_bytes_field(&mut group, 3, &row);
        write_bytes_field(&mut batch, 2, &group);
        let transport = RecordingTransport::with_replies(vec![TransportResponse {
            status: 200,
            headers: vec![],
            body: batch,
            content_type: Some("application/x-protobuf".into()),
        }]);
        let found = SpotifyClient::new(transport).artist_facts(&Uri::artist("a1")).await.unwrap();
        use ArtistFactKind::*;
        let found: Vec<_> = found.iter().map(|f| (f.kind, &*f.text)).collect();
        assert_eq!(
            found,
            [(Verified, ""), (Releases, "Since 2018"), (EditorialPlaylists, "On playlists"), (Registered, "Claimed")]
        );
    }

    #[tokio::test]
    async fn owner_mix_on_and_off_send_exact_signal_path_headers_and_body() {
        let transport = RecordingTransport::with_replies(vec![]);
        let client = SpotifyClient::new(transport.clone());
        let playlist = Uri::playlist("pl123");

        client.set_playlist_mix_state(&playlist, "rev-1", true).await.unwrap();
        client.set_playlist_mix_state(&playlist, "rev-2", false).await.unwrap();

        let reqs = transport.requests.lock().unwrap();
        assert_eq!(reqs.len(), 2);

        // Turn ON
        assert_eq!(reqs[0].method, HttpMethod::Post);
        assert!(reqs[0].url.ends_with("/playlist/v2/playlist/pl123/signals"));
        assert_eq!(header(&reqs[0], LENS_HEADER), Some("mix"));
        let body_on: Value = serde_json::from_slice(reqs[0].body.as_deref().unwrap()).unwrap();
        assert_eq!(body_on["baseRevision"], "rev-1");
        let sig_on = &body_on["emittedSignals"][0];
        assert_eq!(sig_on["identifier"], "mix-state");
        let about_raw = BASE64.decode(sig_on["data"].as_str().unwrap()).unwrap();
        let about = decode_fields(&about_raw).unwrap();
        assert_eq!(first_string(&about, 1), "mix");
        let payload_raw = BASE64.decode(sig_on["clientPayload"].as_str().unwrap()).unwrap();
        let payload = decode_fields(&payload_raw).unwrap();
        assert_eq!(first_varint(&payload, 1), Some(1));

        // Off is the empty message. Without the header the server answers 304 and the playlist stays mixed (live).
        assert_eq!(reqs[1].method, HttpMethod::Post);
        assert_eq!(header(&reqs[1], LENS_HEADER), Some("mix"));
        let body_off: Value = serde_json::from_slice(reqs[1].body.as_deref().unwrap()).unwrap();
        assert_eq!(body_off["baseRevision"], "rev-2");
        assert_eq!(body_off["emittedSignals"][0]["identifier"], "mix-state");
        assert_eq!(body_off["emittedSignals"][0]["clientPayload"], "");
    }

    /// The server offers the signal with these three things in `data` for each row, and takes nothing else (live).
    #[tokio::test]
    async fn a_transition_names_the_lens_the_song_and_the_row() {
        let transport = RecordingTransport::with_replies(vec![]);
        let client = SpotifyClient::new(transport.clone());
        let (playlist, song) = (Uri::playlist("pl123"), Uri::track("t1"));
        let recipe = TransitionRecipe { is_overlap_override: true, ..Default::default() };
        client.set_playlist_transition(&playlist, "r", ("0a0b", &song), Some(&recipe), None).await.unwrap();
        client.set_playlist_transition(&playlist, "r2", ("0a0b", &song), None, None).await.unwrap();
        // Without the row the server could not know what is meant.
        assert!(client.set_playlist_transition(&playlist, "r", ("", &song), None, None).await.is_err());
        let sent = transport.requests.lock().unwrap();
        let signal = |n: usize| {
            assert_eq!(header(&sent[n], LENS_HEADER), Some("mix"));
            serde_json::from_slice::<Value>(sent[n].body.as_deref().unwrap()).unwrap()["emittedSignals"][0].clone()
        };
        let about = BASE64.decode(signal(0)["data"].as_str().unwrap()).unwrap();
        let about = decode_fields(&about).unwrap();
        assert_eq!((first_string(&about, 1), first_string(&about, 2)), ("mix".into(), "spotify:track:t1".into()));
        assert_eq!(first_bytes(&about, 3), Some(&[0x0a, 0x0b][..]));
        assert!(signal(0).get("itemId").is_none());
        assert!(signal(0).get("clientPayload").is_some() && signal(1).get("clientPayload").is_none());
    }

    /// Two quick presses: the page has not read the playlist again, so the second one comes with the old revision.
    #[tokio::test]
    async fn a_second_change_does_not_send_the_revision_of_the_first() {
        let answer = |status, body: &str| TransportResponse {
            status,
            headers: vec![],
            body: body.as_bytes().to_vec(),
            content_type: Some("application/json".into()),
        };
        let replies =
            vec![answer(200, "{}"), answer(200, r#"{"revision":"r2"}"#), answer(200, "{}"), answer(409, "{}")];
        let transport = RecordingTransport::with_replies(replies);
        let client = SpotifyClient::new(transport.clone());
        let list = Uri::playlist("p");
        client.set_playlist_mix_state(&list, "r1", true).await.unwrap();
        assert!(client.clone().mixing_just_changed(&list) && !client.mixing_just_changed(&Uri::playlist("q")));
        client.set_playlist_mix_state(&list, "r1", false).await.unwrap();
        // A known new revision is sent as it is, and what the server refuses is not remembered.
        assert!(client.set_playlist_transition(&list, "r3", ("0a", &Uri::track("t")), None, None).await.is_err());
        client.set_playlist_mix_state(&list, "r3", true).await.unwrap();

        let base = |r: &TransportRequest| {
            let body: Option<Value> = r.body.as_deref().map(|b| serde_json::from_slice(b).unwrap());
            body.map(|b| b["baseRevision"].as_str().unwrap().to_owned())
        };
        let bases: Vec<_> = transport.requests.lock().unwrap().iter().map(base).collect();
        assert_eq!(bases, [Some("r1"), None, Some("r2"), Some("r3"), Some("r3")].map(|r| r.map(str::to_owned)));
        client.forget_mixing_changes();
        assert!(!client.mixing_just_changed(&list));
    }

    #[tokio::test]
    async fn automix_and_opt_out_signals_match_spec() {
        let transport = RecordingTransport::with_replies(vec![]);
        let client = SpotifyClient::new(transport.clone());
        let playlist = Uri::playlist("other99");

        client.set_playlist_auto_mix(&playlist, "r1", true).await.unwrap();
        client.set_playlist_auto_mix(&playlist, "r2", false).await.unwrap();
        client.set_playlist_mix_opt_out(&playlist, "r3", true).await.unwrap();
        client.set_playlist_mix_opt_out(&playlist, "r4", false).await.unwrap();

        let reqs = transport.requests.lock().unwrap();
        assert_eq!(reqs.len(), 4);
        assert_eq!(header(&reqs[0], LENS_HEADER), Some("mix"));
        assert_eq!(
            serde_json::from_slice::<Value>(reqs[0].body.as_deref().unwrap()).unwrap()["emittedSignals"][0]
                ["identifier"],
            "mix-auto-toggle-on"
        );
        assert_eq!(header(&reqs[1], LENS_HEADER), Some("mix"));
        assert_eq!(
            serde_json::from_slice::<Value>(reqs[1].body.as_deref().unwrap()).unwrap()["emittedSignals"][0]
                ["identifier"],
            "mix-auto-toggle-off"
        );
        assert_eq!(
            serde_json::from_slice::<Value>(reqs[2].body.as_deref().unwrap()).unwrap()["emittedSignals"][0]
                ["identifier"],
            "mix-opt-out"
        );
        assert_eq!(
            serde_json::from_slice::<Value>(reqs[3].body.as_deref().unwrap()).unwrap()["emittedSignals"][0]
                ["identifier"],
            "mix-remove-opt-out"
        );
    }

    #[tokio::test]
    async fn duplicate_mixed_playlist_posts_override_adds_to_rootlist_and_enables_mix() {
        let transport = RecordingTransport::with_replies(vec![
            TransportResponse {
                status: 200,
                headers: vec![],
                body: br#"{"playlist_uri":"spotify:playlist:dup777","revision":"rev-dup"}"#.to_vec(),
                content_type: Some("application/json".into()),
            },
            TransportResponse {
                status: 200,
                headers: vec![],
                body: b"{}".to_vec(),
                content_type: Some("application/json".into()),
            },
            TransportResponse {
                status: 200,
                headers: vec![],
                body: b"{}".to_vec(),
                content_type: Some("application/json".into()),
            },
        ]);
        let client = SpotifyClient::new(transport.clone());
        let recipe = TransitionRecipe {
            overlap: Some(TransitionOverlap {
                start_a_ms: 170_000,
                start_b_ms: 10_000,
                duration_ms: 12_000,
                duration_bars: Some(8),
                is_beatmatched: true,
                track_a_uri: "spotify:track:a".into(),
                track_b_uri: "spotify:track:b".into(),
                ..Default::default()
            }),
            preset: Some(TransitionPresetData { id: TransitionPreset::EqSwap, ..Default::default() }),
            is_preset_id_override: true,
            ..Default::default()
        };

        let dup = client.duplicate_mixed_playlist("alice", &Uri::playlist("src1"), &[("0a0b", &recipe)]).await.unwrap();
        assert_eq!(dup, Uri::playlist("dup777"));

        let reqs = transport.requests.lock().unwrap();
        assert_eq!(reqs.len(), 3);
        assert!(reqs[0].url.ends_with("/mix-list-lens/api/v0/duplicate"));
        let dup_body: Value = serde_json::from_slice(reqs[0].body.as_deref().unwrap()).unwrap();
        assert_eq!(dup_body["playlist_uri"], "spotify:playlist:src1");
        assert_eq!(dup_body["transition_overrides"][0]["item_id"], BASE64.encode([0x0a, 0x0b]));
        assert!(reqs[1].url.ends_with("/playlist/v2/user/alice/rootlist/changes"));
        assert!(reqs[2].url.ends_with("/playlist/v2/playlist/dup777/signals"));
        assert_eq!(header(&reqs[2], LENS_HEADER), Some("mix"));
    }

    #[tokio::test]
    async fn duplicate_mixed_playlist_fetches_revision_when_omitted_and_propagates_mix_state_failure() {
        let transport = RecordingTransport::with_replies(vec![
            TransportResponse {
                status: 200,
                headers: vec![],
                body: br#"{"playlist_uri":"spotify:playlist:dup888"}"#.to_vec(),
                content_type: Some("application/json".into()),
            },
            TransportResponse {
                status: 200,
                headers: vec![],
                body: b"{}".to_vec(),
                content_type: Some("application/json".into()),
            },
            TransportResponse {
                status: 200,
                headers: vec![],
                body: br#"{"revision":"fetched-rev-888"}"#.to_vec(),
                content_type: Some("application/json".into()),
            },
            TransportResponse {
                status: 500,
                headers: vec![],
                body: b"err".to_vec(),
                content_type: Some("text/plain".into()),
            },
        ]);
        let client = SpotifyClient::new(transport.clone());
        let err = client.duplicate_mixed_playlist("alice", &Uri::playlist("src2"), &[]).await;
        assert!(err.is_err(), "duplicate must fail when mix-state is refused");

        let reqs = transport.requests.lock().unwrap();
        assert_eq!(reqs.len(), 4);
        assert!(reqs[2].url.ends_with("/playlist/v2/playlist/dup888"));
        let sig_body: Value = serde_json::from_slice(reqs[3].body.as_deref().unwrap()).unwrap();
        assert_eq!(sig_body["baseRevision"], "fetched-rev-888");
    }

    #[test]
    fn transition_recipe_proto_round_trips_all_fields() {
        let recipe = TransitionRecipe {
            overlap: Some(TransitionOverlap {
                track_a_row_id: "uid-a".into(),
                track_b_row_id: "uid-b".into(),
                start_a_ms: 180_500,
                start_b_ms: 4_000,
                duration_ms: 16_000,
                speed_a: Some(1.0),
                speed_b: Some(1.03),
                duration_bars: Some(8),
                is_beatmatched: true,
                track_a_uri: "spotify:track:a".into(),
                track_b_uri: "spotify:track:b".into(),
                bpm_a: 124.0,
                bpm_b: 120.0,
                item_speed_a: 1.0,
                item_speed_b: 1.0,
                ..Default::default()
            }),
            preset: Some(TransitionPresetData {
                id: TransitionPreset::BassSwapLowPassFilterIn,
                preset_type: 3,
                volume_style_override: Some(VolumeStyle::CrossShape),
                eq_style_override: Some(EqStyle::BassSwap),
                filter_fx_style_override: Some(FilterFxStyle::LowPassFilterIn),
                fx_style_override: Some(FxEffectStyle::ReverbOutEnd),
                looping_style_override: Some(LoopingStyle::FourBeat),
                has_curve_overrides: true,
                volume_out_curve: vec![
                    TransitionCurvePoint { position: 0.0, value: 1.0 },
                    TransitionCurvePoint { position: 1.0, value: 0.0 },
                ],
                ..Default::default()
            }),
            is_overlap_override: true,
            is_preset_id_override: true,
            beatmatch_preference: 2,
            ..Default::default()
        };
        let wire = encode_transition_recipe(&recipe);
        let decoded = decode_transition_recipe(&wire).unwrap();
        assert_eq!(encode_transition_recipe(&decoded), wire);
        assert_eq!(decoded.overlap, recipe.overlap);
        assert_eq!(decoded.preset.as_ref().unwrap().volume_out_curve, recipe.preset.as_ref().unwrap().volume_out_curve);
    }

    /// A curve as the official client writes it: pieces with a start, an end and two or four points.
    fn official_lane(pieces: &[(f64, f64, &[f64])], range: Option<(f64, f64)>) -> Vec<u8> {
        let mut lane = Vec::new();
        for (start, end, heights) in pieces {
            let mut piece = Vec::new();
            for (i, y) in heights.iter().enumerate() {
                let mut point = Vec::new();
                let x = i as f64 / (heights.len() - 1) as f64;
                [(1, x), (2, *y)].iter().filter(|f| f.1 != 0.0).for_each(|f| write_f64_field(&mut point, f.0, f.1));
                write_bytes_field(&mut piece, 1, &point);
            }
            [(2, *start), (3, *end)].iter().filter(|f| f.1 != 0.0).for_each(|f| write_f64_field(&mut piece, f.0, f.1));
            write_bytes_field(&mut lane, 1, &piece);
        }
        if let Some((low, high)) = range {
            [(3, low), (4, high)].iter().filter(|f| f.1 != 0.0).for_each(|f| write_f64_field(&mut lane, f.0, f.1));
        }
        lane
    }

    fn height(points: &[TransitionCurvePoint], at: f32) -> f32 {
        let next = points.iter().position(|p| p.position > at).unwrap_or(points.len());
        match (next.checked_sub(1).map(|i| points[i]), points.get(next)) {
            (Some(a), Some(b)) => a.value + (b.value - a.value) * (at - a.position) / (b.position - a.position),
            (Some(a), None) => a.value,
            (None, b) => b.unwrap().value,
        }
    }

    #[test]
    fn curves_drawn_in_the_official_client_are_read() {
        let read = |lane: &[u8], field: u32| {
            let (mut preset, mut wire) = (Vec::new(), Vec::new());
            write_bytes_field(&mut preset, field, lane);
            write_bytes_field(&mut wire, 2, &preset);
            let recipe = decode_transition_recipe(&wire).unwrap();
            assert_eq!(encode_transition_recipe(&recipe), wire, "untouched it goes back as it came");
            recipe.preset.unwrap()
        };
        // Straight down, half as far up again, and an edge at the end.
        let lane = official_lane(&[(0.0, 0.5, &[1.0, 0.0]), (0.5, 0.9, &[0.0, 0.5]), (0.9, 0.9, &[0.5, 1.0])], None);
        let got = read(&lane, 6).volume_out_curve;
        for (at, want) in [(0.0, 1.0), (0.25, 0.5), (0.5, 0.0), (0.7, 0.25), (0.89, 0.4875), (0.95, 1.0)] {
            assert!((height(&got, at) - want).abs() < 1e-4, "{at}: {} in {got:?}", height(&got, at));
        }
        // Bent like an S, in the range from -10 to 30.
        let lane = official_lane(&[(0.2, 1.0, &[30.0, 30.0, -10.0, -10.0])], Some((-10.0, 30.0)));
        let mut bands = Vec::new();
        write_bytes_field(&mut bands, 1, &lane);
        let got = read(&bands, 9).eq_in_curve;
        for n in 0..=20 {
            let n = n as f32 / 20.0;
            let (want, got) = (1.0 - n * n * (3.0 - 2.0 * n), height(&got, 0.2 + 0.8 * n));
            assert!((got - want).abs() < 0.015, "{n}: {got}, not {want}");
        }
    }

    /// The middle and the high band have no curve in our editor. Drawing the low one must not take them away.
    #[test]
    fn a_band_that_is_drawn_leaves_the_others_as_they_were() {
        let band = |heights: &[f64]| official_lane(&[(0.0, 1.0, heights)], Some((0.0, 1.0)));
        let bands = |low: &[f64]| {
            let mut lane = Vec::new();
            write_bytes_field(&mut lane, 1, &band(low));
            write_bytes_field(&mut lane, 2, &band(&[1.0, 0.5]));
            write_bytes_field(&mut lane, 3, &band(&[0.25, 0.25, 1.0, 1.0]));
            lane
        };
        for field in 8..=11 {
            let wire = |low: &[f64]| {
                let (mut preset, mut wire) = (Vec::new(), Vec::new());
                write_bytes_field(&mut preset, field, &bands(low));
                write_bytes_field(&mut wire, 2, &preset);
                wire
            };
            let mut recipe = decode_transition_recipe(&wire(&[1.0, 0.0])).unwrap();
            let p = recipe.preset.as_mut().unwrap();
            p.clear_raw_curve(field);
            let lanes = [&mut p.eq_out_curve, &mut p.eq_in_curve, &mut p.filter_out_curve, &mut p.filter_in_curve];
            lanes.into_iter().find(|l| !l.is_empty()).unwrap()[1].value = 0.5;
            assert_eq!(encode_transition_recipe(&recipe), wire(&[1.0, 0.5]), "{field}");
        }
    }

    #[test]
    fn a_curve_without_sense_brings_no_height_that_is_no_number() {
        let odd: &[(f64, f64, &[f64])] =
            &[(0.0, 0.5, &[1.0, f64::NAN]), (0.5, f64::INFINITY, &[0.5, 0.0]), (0.5, 1.0, &[1e300, 0.0])];
        let points = decode_curve_points(&official_lane(odd, None)).unwrap();
        assert!(points.iter().all(|p| p.position.is_finite() && p.value.is_finite()), "{points:?}");
        assert_eq!(points.last().map(|p| (p.position, p.value)), Some((1.0, 0.0)));
    }

    /// What gravify writes is read by the official client: pieces, and not single points.
    #[test]
    fn a_curve_drawn_here_is_written_as_the_official_client_expects_it() {
        let point = |position, value| TransitionCurvePoint { position, value };
        let drawn = vec![point(0.0, 1.0), point(0.5, 0.25), point(0.5, 1.0), point(1.0, 0.0)];
        let lane = encode_curve_points(&drawn);
        let pieces: &[(f64, f64, &[f64])] =
            &[(0.0, 0.5, &[1.0, 0.25]), (0.5, 0.5, &[0.25, 1.0]), (0.5, 1.0, &[1.0, 0.0])];
        assert_eq!(lane, official_lane(pieces, Some((0.0, 1.0))));
        assert_eq!(decode_curve_points(&lane).unwrap(), drawn);
    }

    /// Up to 0.9 gravify wrote every point by itself. Those are still there in playlists.
    #[test]
    fn curves_of_older_versions_are_still_read() {
        let mut lane = Vec::new();
        for (at, value) in [(0.0, 0.0), (0.5, 1.0), (1.0, 0.25)] {
            let mut point = Vec::new();
            [(1, at), (2, value)].iter().filter(|f| f.1 != 0.0).for_each(|f| write_f32_field(&mut point, f.0, f.1));
            write_bytes_field(&mut lane, 1, &point);
        }
        let got: Vec<_> = decode_curve_points(&lane).unwrap().iter().map(|p| (p.position, p.value)).collect();
        assert_eq!(got, [(0.0, 0.0), (0.5, 1.0), (1.0, 0.25)]);
    }

    #[test]
    fn phone_transition_unknown_fields_and_extra_curve_lanes_round_trip_byte_for_byte() {
        // Build a realistic mobile-authored AutoTransitionRecipe wire message containing:
        // - overlap fields 12..=15 (playable URIs & beats hashes) + unknown field 22
        // - preset multi-band EQ curve override (field 8 with 3 sub-curves: fields 1, 2, 3)
        // - preset fields 13 (fxOutCurve), 14 (fxInCurve), 15 (jogwheelStyle), 17 (loopingOutBlocks)
        // - unknown top-level field 9
        let mut overlap = Vec::new();
        write_string_field(&mut overlap, 1, "uid-a");
        write_string_field(&mut overlap, 2, "uid-b");
        write_varint_field(&mut overlap, 3, 165_000);
        write_varint_field(&mut overlap, 4, 8_000);
        write_varint_field(&mut overlap, 5, 16_000);
        write_f32_field(&mut overlap, 7, 1.02);
        write_varint_field(&mut overlap, 8, 8);
        write_varint_field(&mut overlap, 9, 1);
        write_string_field(&mut overlap, 10, "spotify:track:a");
        write_string_field(&mut overlap, 11, "spotify:track:b");
        write_string_field(&mut overlap, 12, "spotify:track:playableA");
        write_string_field(&mut overlap, 13, "spotify:track:playableB");
        write_string_field(&mut overlap, 14, "beats-hash-a");
        write_string_field(&mut overlap, 15, "beats-hash-b");
        write_f32_field(&mut overlap, 16, 124.0);
        write_f32_field(&mut overlap, 17, 122.0);
        write_f64_field(&mut overlap, 18, 1.0);
        write_f64_field(&mut overlap, 19, 1.0);
        write_varint_field(&mut overlap, 22, 42);

        let curve1 = encode_curve_points(&[
            TransitionCurvePoint { position: 0.0, value: 1.0 },
            TransitionCurvePoint { position: 1.0, value: 0.0 },
        ]);
        let curve2 = encode_curve_points(&[
            TransitionCurvePoint { position: 0.0, value: 0.5 },
            TransitionCurvePoint { position: 1.0, value: 0.25 },
        ]);
        let mut multi_band_eq = Vec::new();
        write_bytes_field(&mut multi_band_eq, 1, &curve1);
        write_bytes_field(&mut multi_band_eq, 2, &curve2);
        write_bytes_field(&mut multi_band_eq, 3, &curve1);

        let mut preset = Vec::new();
        write_varint_field(&mut preset, 1, 2); // EqSwap
        write_varint_field(&mut preset, 2, 3);
        write_bytes_field(&mut preset, 8, &multi_band_eq);
        write_bytes_field(&mut preset, 13, b"raw-fx-out-curve");
        write_bytes_field(&mut preset, 14, b"raw-fx-in-curve");
        write_bytes_field(&mut preset, 15, b"raw-jogwheel");
        write_bytes_field(&mut preset, 17, b"raw-loop-blocks");

        let mut wire = Vec::new();
        write_bytes_field(&mut wire, 1, &overlap);
        write_bytes_field(&mut wire, 2, &preset);
        write_varint_field(&mut wire, 3, 1);
        write_varint_field(&mut wire, 4, 1);
        write_varint_field(&mut wire, 5, 2);
        write_string_field(&mut wire, 9, "future-top-level");

        // Exact byte-for-byte round trip when untouched.
        let mut decoded = decode_transition_recipe(&wire).unwrap();
        assert_eq!(encode_transition_recipe(&decoded), wire);

        // Editing overlap timing preserves fields 12..=15, preset 13/14/15/17, and all 3 EQ bands.
        decoded.overlap.as_mut().unwrap().start_a_ms = 160_000;
        let edited = encode_transition_recipe(&decoded);
        let redecoded = decode_transition_recipe(&edited).unwrap();
        assert_eq!(redecoded.overlap.as_ref().unwrap().start_a_ms, 160_000);
        assert_eq!(redecoded.overlap.as_ref().unwrap().raw_extra.len(), 5);
        assert_eq!(redecoded.preset.as_ref().unwrap().raw_extra.len(), 4);
        assert_eq!(redecoded.preset.as_ref().unwrap().raw_curve_lanes.len(), 1);
        // Verify multi-band EQ still contains sub-field 2 & 3 on the wire.
        let preset_fields = decode_fields(first_bytes(&decode_fields(&edited).unwrap(), 2).unwrap()).unwrap();
        let eq_fields = decode_fields(first_bytes(&preset_fields, 8).unwrap()).unwrap();
        assert_eq!(eq_fields.len(), 3);

        // Replacing only the EQ out lane drops raw field 8 while keeping fields 13/14/15/17.
        let p = decoded.preset.as_mut().unwrap();
        p.clear_raw_curve(8);
        p.eq_out_curve = vec![TransitionCurvePoint { position: 0.0, value: 0.8 }];
        p.clear_fx_raw();
        let after_fx_and_eq = encode_transition_recipe(&decoded);
        let p_fields = decode_fields(first_bytes(&decode_fields(&after_fx_and_eq).unwrap(), 2).unwrap()).unwrap();
        assert!(first_bytes(&p_fields, 13).is_none());
        assert!(first_bytes(&p_fields, 14).is_none());
        assert_eq!(first_bytes(&p_fields, 15), Some(&b"raw-jogwheel"[..]));
        assert_eq!(first_bytes(&p_fields, 17), Some(&b"raw-loop-blocks"[..]));
    }

    #[tokio::test]
    async fn playlist_mix_lens_requests_with_mix_header_and_decodes_transitions() {
        let recipe = TransitionRecipe {
            overlap: Some(TransitionOverlap {
                start_a_ms: 150_000,
                start_b_ms: 2_000,
                duration_ms: 8_000,
                is_beatmatched: false,
                track_a_uri: "spotify:track:t1".into(),
                track_b_uri: "spotify:track:t2".into(),
                ..Default::default()
            }),
            preset: Some(TransitionPresetData { id: TransitionPreset::SimpleFade, ..Default::default() }),
            is_preset_id_override: true,
            ..Default::default()
        };
        let recipe_b64 = BASE64.encode(encode_transition_recipe(&recipe));
        // The numbers of the fields are those of an answer from the server.
        let part = |fields: &[(u32, &[u8])]| {
            let mut out = Vec::new();
            for (number, bytes) in fields {
                write_bytes_field(&mut out, *number, bytes);
            }
            out
        };
        let pair = |key: &str, value: &str| part(&[(1, key.as_bytes()), (2, value.as_bytes())]);
        let row = part(&[
            (1, b"someone"),
            (11, &pair("custom_reporting_attribution", "MixedPlaylist")),
            (11, &pair("automix.auto_transition_recipe", &recipe_b64)),
            (12, &[0x0a, 0x0b]),
        ]);
        let body = part(&[
            (1, &[0, 0, 0, 7]),
            (3, &part(&[(1, b"Name"), (12, &pair("mix", "true")), (12, &pair("has-custom-transitions", "true"))])),
            (5, &part(&[(3, &part(&[(1, b"spotify:track:t1"), (2, &row)]))])),
        ]);
        let transport = RecordingTransport::with_replies(vec![TransportResponse {
            status: 200,
            headers: vec![],
            body,
            content_type: Some("application/x-protobuf".into()),
        }]);
        let client = SpotifyClient::new(transport.clone());

        let lens = client.playlist_mix_lens(&Uri::playlist("mix1")).await.unwrap();
        let reqs = transport.requests.lock().unwrap();
        assert_eq!(reqs[0].method, HttpMethod::Get);
        assert!(reqs[0].url.contains("/playlist/v2/playlist/mix1?decorate="));
        assert_eq!(header(&reqs[0], LENS_HEADER), Some("mix"));
        assert!(lens.mix.mixed);
        assert!(lens.mix.has_custom_transitions);
        assert_eq!(lens.items.len(), 1);
        assert_eq!(lens.items[0].0.as_deref(), Some("0a0b"));
        assert!(lens.items[0].2.decorated);
        assert_eq!(lens.items[0].2.transition.as_ref(), Some(&recipe));
    }

    #[test]
    fn audio_attributes_v2_and_threeband_waveforms_decode_correctly() {
        let mut camelot = Vec::new();
        write_string_field(&mut camelot, 1, "8A");
        write_string_field(&mut camelot, 2, "#80d8ff");
        let mut key_msg = Vec::new();
        write_string_field(&mut key_msg, 1, "F#");
        write_varint_field(&mut key_msg, 2, 1);
        write_bytes_field(&mut key_msg, 3, &camelot);
        let mut attr = Vec::new();
        write_f64_field(&mut attr, 1, 128.4);
        write_bytes_field(&mut attr, 2, &key_msg);

        let (bpm, key) = decode_audio_attributes_v2(&attr).unwrap();
        assert_eq!(bpm, Some(128.4));
        let key = key.unwrap();
        assert_eq!(key.camelot.as_ref(), "8A");
        assert_eq!(key.color.as_ref(), "#80d8ff");
        assert_eq!(key.format_standard(), "F♯m");

        let mut wf_wire = Vec::new();
        write_varint_field(&mut wf_wire, 1, 44100);
        write_varint_field(&mut wf_wire, 2, 100);
        let mut packed = Vec::new();
        for v in [10u64, 40, 90] {
            write_varint(&mut packed, v);
        }
        write_bytes_field(&mut wf_wire, 3, &packed);
        write_bytes_field(&mut wf_wire, 4, &packed);
        write_bytes_field(&mut wf_wire, 5, &packed);
        let wf = decode_three_band_waveform(&wf_wire).unwrap();
        assert!(wf.is_valid());
        assert_eq!(wf.lows, vec![10, 40, 90]);
        assert_eq!(wf.maxima(), (90.0, 90.0, 90.0));
        assert_eq!(wf.sample_window_ms, 100);
    }

    #[test]
    fn styles_of_a_newer_client_come_back_as_they_came() {
        let style = |buf: &mut Vec<u8>, field: u32, id: u64| {
            let mut inner = Vec::new();
            write_varint_field(&mut inner, 1, id);
            write_bytes_field(buf, field, &inner);
        };
        let mut preset = Vec::new();
        write_varint_field(&mut preset, 1, 900);
        for field in [3, 4, 5, 12, 16] {
            style(&mut preset, field, 900 + u64::from(field));
        }
        let mut wire = Vec::new();
        write_bytes_field(&mut wire, 2, &preset);
        write_varint_field(&mut wire, 4, 1);
        let mut recipe = decode_transition_recipe(&wire).unwrap();
        assert_eq!(encode_transition_recipe(&recipe), wire);

        // The user chooses another equalizer. The rest stays.
        recipe.preset.as_mut().unwrap().eq_style_override = Some(EqStyle::BassSwap);
        let changed = encode_transition_recipe(&recipe);
        let fields = decode_fields(first_bytes(&decode_fields(&changed).unwrap(), 2).unwrap()).unwrap();
        let id = |n| first_varint(&decode_fields(first_bytes(&fields, n).unwrap()).unwrap(), 1);
        assert_eq!([id(3), id(4), id(5)], [Some(903), Some(EqStyle::BassSwap.as_i32() as u64), Some(905)]);
        assert_eq!(fields.iter().filter(|f| f.number == 4).count(), 1);
    }

    #[tokio::test]
    async fn track_audio_attributes_and_waveforms_request_only_their_own_extension() {
        let mut audio_attr = Vec::new();
        write_f64_field(&mut audio_attr, 1, 128.0);
        let mut wf_proto = Vec::new();
        write_varint_field(&mut wf_proto, 1, 44_100);
        write_varint_field(&mut wf_proto, 2, 1000);
        write_varint_field(&mut wf_proto, 3, 55);
        write_varint_field(&mut wf_proto, 4, 33);
        write_varint_field(&mut wf_proto, 5, 11);

        let wrap = |ext: u64, payload: &[u8]| {
            let mut any = Vec::new();
            write_bytes_field(&mut any, 2, payload);
            let mut row = Vec::new();
            write_string_field(&mut row, 2, "spotify:track:split1");
            write_bytes_field(&mut row, 3, &any);
            let mut group = Vec::new();
            write_varint_field(&mut group, 2, ext);
            write_bytes_field(&mut group, 3, &row);
            let mut batch = Vec::new();
            write_bytes_field(&mut batch, 2, &group);
            batch
        };

        let transport = RecordingTransport::with_replies(vec![
            TransportResponse {
                status: 200,
                headers: vec![],
                body: wrap(EXT_AUDIO_ATTRIBUTES_V2, &audio_attr),
                content_type: Some("application/x-protobuf".into()),
            },
            TransportResponse {
                status: 200,
                headers: vec![],
                body: wrap(EXT_THREEBAND_WAVEFORMS, &wf_proto),
                content_type: Some("application/x-protobuf".into()),
            },
        ]);
        let client = SpotifyClient::new(transport.clone());
        let uri = Uri::track("split1");

        let attrs = client.track_audio_attributes(std::slice::from_ref(&uri)).await.unwrap();
        assert_eq!(attrs[&uri].bpm, Some(128.0));
        assert!(attrs[&uri].waveform.is_none());

        let wfs = client.track_waveforms(std::slice::from_ref(&uri)).await.unwrap();
        assert_eq!(wfs[&uri].maxima(), (55.0, 33.0, 11.0));

        let reqs = transport.requests.lock().unwrap();
        let kinds = |body: &[u8]| -> Vec<u64> {
            decode_fields(body)
                .unwrap()
                .into_iter()
                .filter(|f| f.number == 2)
                .flat_map(|f| decode_fields(f.bytes).unwrap())
                .filter(|f| f.number == 2)
                .filter_map(|f| first_varint(&decode_fields(f.bytes).unwrap(), 1))
                .collect()
        };
        assert_eq!(kinds(reqs[0].body.as_deref().unwrap()), vec![EXT_AUDIO_ATTRIBUTES_V2]);
        assert_eq!(kinds(reqs[1].body.as_deref().unwrap()), vec![EXT_THREEBAND_WAVEFORMS]);
    }
}
