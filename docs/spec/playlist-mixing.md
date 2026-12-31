# Playlist Mixing

Behavior specification for playlist mixing ("Mix" / Automix) in Spotify Desktop `1.3.14.3042`.

- **Evidence basis**: Decompiled webpack modules `58368`, `22316`, `59207`, `18163`, `26076`, `58519`, `58870`, `65805`, `68418`, `69249`, `73617`, `7677`, `79249`, `97471`, `67686`, `25081`, `63625`, `68984`, `71310`, `71860`, `77547`, `82736`, `64495`, `1066`, `36660`, `69707`, `6918`, `9032`, `47619`, `74141`, `79601`, `88100`, `44668`, `58463`, `69582`, `21850`, `69138`, `8378`, `35400`, `15250`, `80791`, `30717`, `11222`, `53882`, `74806`, `82378`, `51234`, `29700`, `1655`, `39057`, `70020`, `80282`, `40595`, `86264`, `65175`, `52016`, `33069`, `77093`; styles in `dwp-tuna.css`, `dwp-panel-section.css`, `xpui-snapshot.css`; strings in `xpui/i18n/en.json` (`web-player.playlist-mixing.*`).
- **Verification status**:
  - `code: verified` from the modules above.
  - `live HTTP: confirmed (29 December 2026)` on a throwaway playlist for: `mix-state` on and off (both require header `spotify-apply-lenses: mix`; off without it returns `304` and changes nothing), `set-transition` (save and clear), `GET /playlist/v2/playlist/{id}` with `spotify-apply-lenses: mix` (`SelectedListContent` protobuf field numbers), `POST /mix-list-lens/api/v0/duplicate`, and extended metadata extensions `222` (`AUDIO_ATTRIBUTES_V2`) and `237` (`THREEBAND_WAVEFORMS`).
  - `running client: unconfirmed` for non-owner AutoMix/opt-out signals (`mix-auto-toggle-on`/`off`, `mix-opt-out`/`remove-opt-out`) and live remote-config values for mixing-specific flags (`transitionRowInteractionVariant`, `enableAutoMixContextMenu`, `enableWaveformPreviewColumn`, `enableCorePlaylistAutoLens`, `playlistMixingAvailableStylesVersion`).

---

## 1. Policy, Eligibility, and Active State

Evidence: modules `1066`, `36660`, `69707`, `64495`, `63625`, `25081`, `77547`, `67686`, `52016`.

- **Account policy (`1066`)**: Reads the `"mixing-tools"` policy string:
  - `canEdit`: value is `"EDIT"`.
  - `canListen`: value is `"LISTEN"` or `"EDIT"`.
  - `canView`: value is `"VIEW"`, `"LISTEN"`, or `"EDIT"`.
  - The overall mixing feature gate (`36660`, re-exported by `69707`) is `canView`.
- **When a playlist is mixed (`64495`)**:
  - `isMixed(playlist)` is true when `formatListData.attributes["mix"] === "true"` OR `formatListData.attributes["mix-type"] === "only-auto"`.
  - `isOnlyAuto(playlist)` is true when `formatListData.attributes["mix-type"] === "only-auto"`.
- **Owner Mix button (`71860`, `63625`, `51234`)**:
  - **Shown** when `metadata.canMixPlaylist` is true, `metadata.hasSpotifyTracks` is true, and `policy.canEdit` is true.
  - Rendered in the playlist toolbar (pill style with `useToolbarButtonStyle: true`, icon `Icon::Mix` + `"Mix"`). In other placements, `TogglePlaylistMixingButton` also supports icon-only mode and standard pill mode.
  - **Enabled** when the client is online (`12664`); disabled while offline.
  - **Active (`aria-pressed="true"`)** when `isMixed(metadata)` is true.
    - Toolbar active styling (`dwp-tuna.css`, `71860`): an animated branded overlay (`0.6s ease-in`) fades in over the button with a dark pill background (`#1a1a1af2`), `1px` subdued border (`var(--essential-subdued, #818181)`), glowing gradient border (`linear-gradient(90deg, #5e5e5e 0%, #fff 40% 60%, #5e5e5e 100%)` + `box-shadow: 0 0 2px #fff9`), outer shimmer mask (`#ffffff26` -> `#ffffff80` -> `#ffffff26`), and hover/focus scale `1.04` with `brightness(1.1) saturate(1.2)`.
    - Icon-only active styling: `semanticColor="textBrightAccent"` (green) when active, `"textSubdued"` when inactive.
  - **Tooltip**: `"Turn off mixing"` when active, `"Turn on mixing"` when inactive. `aria-label`: `"Mix"`.
- **Non-owner AutoMix button in action bar (`68418`, `25081`, `77547`, `73617`)**:
  - Lazy-loaded in the playlist action bar after Shuffle when `policy.canView` is true (`73617`).
  - **Shown** (`isEligible` in `25081`, `77547`) when ALL hold:
    - Not owned by self (`!isOwnedBySelf`), `!canMixPlaylist`, no opt-out signals (`mix-opt-out` / `mix-remove-opt-out` absent from `availableSignals`), and `attributes["mix"] !== "true"`.
    - Not video-first (`attributes["is_video_first"] !== "true"`), OR an eligible Spotify video session signal is active.
    - `policy.canEdit` is true, flag `enableAutoMixContextMenu` (`52016`, `Hyn`, default `false`) is true, and extended-metadata `MIXABILITY_TRAIT` (ext `235`) returns `allowMixing !== false`.
  - **Enabled** when online; disabled when offline.
  - **Active (`aria-pressed="true"`)** when `availableSignals` contains `"mix-auto-toggle-off"` (`77547`). Drawn with `textBrightAccent` and a `4px × 4px` circular dot centered at the bottom (`dwp-tuna.css`, `.Zr1MhYWusl39K67ikuFo:after`).
  - **Tooltip**: `"Turn off mixing"` when active, `"Turn on mixing"` when inactive. `aria-label`: `"Mix"`.
- **Playlist context menu entry (`71310`, `1655`)**:
  - Placed after Add to queue / Start a Jam (`1655`), gated by `policy.canView`.
  - **Shown** when EITHER:
    - Non-owner AutoMix is eligible (`25081` with `allowDisablingVideoFirst: true`, which requires `!isOwnedBySelf && !canMixPlaylist`), OR
    - `policy.canView && policy.canListen && !isOwnedBySelf` and `availableSignals` contains `"mix-opt-out"` or `"mix-remove-opt-out"` (a foreign mixed playlist that the listener can opt out of or back into).
  - Own playlists (`isOwnedBySelf`) never show this context-menu entry; they use the toolbar/action-bar Mix button (`71860`).
  - **Label & icon**: Leading `Mix` icon (`xsmall`, `textSubdued`). Text is `"Turn off mix"` when active, `"Turn on mix"` when inactive.
- **Create menu entry (`58368`, `22316`, `59207`)**:
  - Title `"Mixed Playlist"`, badge `"Beta"`, subtitle `"Mix songs with smooth transitions"`.
  - Creates a regular playlist with default name (`"My Playlist #N"`), emits `mix-state` (`true`) on it, and opens the playlist (already documented in `docs/spec/api-requests.md`).

---

## 2. Click Behavior by Scenario

Evidence: modules `71860`, `68418`, `68984`, `71310`, `6918`, `39057`, `70020`, `80282`, `82736`, `33069`, `97471`.

### 2.1 Own playlist (Mix button in toolbar / action bar)

- **Turning ON when unsorted and Video filter is off (`71860`)**:
  1. Sends owner signal `mix-state` with `playlistMixed: true`, lens `["mix"]`, `force: true`.
  2. When that resolves, sets shuffle mode for this playlist to `OFF`.
  3. Expires `AUTO_LENS` and `MIX_STATE` caches and triggers a playlist update/reload with the `mix` lens.
- **Turning ON while a custom column sort is active (`sortState !== null`) and Video filter is off (`71860`)**:
  - Opens the **Custom sort order** confirmation dialog (Section 8.1).
  - Confirm (`"Continue"`): clears sort order (`sortState = null`), then runs the turn-on sequence above.
  - Cancel (`"Cancel"`, Esc, overlay click): closes dialog; nothing changes.
- **Turning ON while Video filter is active (`71860`)**:
  - If unsorted: opens the **Video** confirmation dialog (Section 8.2).
  - If sorted AND Video filter is active: opens the **Video and sort** confirmation dialog (Section 8.3).
  - Confirm (`"Turn on Mix"`): clears sort order (`sortState = null`), disables video filter (cleared automatically when mixed, `51234`), and runs turn-on.
- **Turning OFF (`71860`, `33069`)**:
  - If the Edit Transition panel is open with unsaved edits, opens the **Unsaved changes** dialog with the turn-off-mix body (Section 8.8); only after `"Discard"` does Mix turn off (`unconfirmed` whether the guard sits in the panel manager or the button itself).
  - Sends owner signal `mix-state` with `playlistMixed: false` (no `lenses`/`force`), removes the `"mix"` lens (`requestLenses(uri, "mix", false, 2000)`), and expires caches.
  - Transition rows stay mounted for `1000 ms` while animating out (`29700`).
- **Optimistic UI & failure**:
  - In the official client, `setMixState` awaits the bridge RPC before invalidating caches; no optimistic mutation or failure snackbar is coded in `71860` (`unconfirmed` whether the native core updates the stream optimistically or shows a toast on failure). In gravify, applying the state optimistically and rolling back with an error toast on failure keeps the control responsive while handling HTTP failures explicitly.

### 2.2 Other people's playlists (AutoMix, Opt-out, and Duplicate dialog)

- **AutoMix toggle (action bar button `68418` or context menu `71310`, via `68984`)**:
  - **Turn ON**: if `sortState !== null`, clears sort immediately; sends `mix-auto-toggle-on` signal with `lenses: ["mix"], force: true`; requests smart-reorder lens `"harmonize"` (`true`, ignoring failure). Shows snackbar:
    - If a non-custom sort had been active: `"This Mix is set to Custom order."`
    - Otherwise (when eligible): `"Playlist has been mixed and reordered for smooth transitions"`.
  - **Turn OFF**: sends `mix-auto-toggle-off` signal with `lenses: [], force: false`, removes `"mix"` lens and `"harmonize"` lens. If eligible and `owner.username !== "spotify"`, shows snackbar `"Mix turned off for you"`.
- **Opt-out toggle (context menu `71310` on foreign already-mixed playlist)**:
  - **Turn OFF**: sends `mix-opt-out` signal (no lens payload) and invalidates caches.
  - **Turn ON**: sends `mix-remove-opt-out` signal and invalidates caches.
- **Trying to edit / save transitions on another person's mixed playlist (`33069`, `82736`)**:
  - When `transitionRowInteractionVariant === "UPSELL"`: clicking a transition row opens the viewer dialog `"Only the playlist creator can edit transitions"` (Section 8.7) on non-owned playlists, or `"Editing transitions is coming to desktop soon"` (Section 8.6) on owned playlists.
  - When `transitionRowInteractionVariant === "EDIT"`: the Edit Transition panel opens, allowing previewing/adjusting, and clicking **Save** when `!canEditItems` (or `set-transition` is absent from `availableSignals`) opens the **Duplicate Mix** modal (`"You can't edit the transitions in this playlist"`, Section 8.5).
  - Confirming `"Duplicate Mix"` calls `POST /mix-list-lens/api/v0/duplicate` with the playlist URI and the edited transition override, adds the duplicated playlist to the rootlist at the top (`before: "start"`), calls `setMixState(newUri, true)`, navigates to the new playlist, and reopens the transition editor on the same transition. On error, shows snackbar `"Couldn't duplicate this mix. Please try again."`.

### 2.3 Unsupported device

- **Connect capability field (`29963`, `82736`, `97471`)**:
  - `supportsPlaylistMixing` (field `42`, `bool`) on `Device`, the message with which the desktop's native part tells the interface about devices.
  - On the wire of Connect it is `supports_playlist_mixing`, field `36` of `Capabilities` inside `DeviceInfo`. `DeviceInfo` itself has no field with this name (message descriptors in `Spotify.dll`; `unconfirmed` live).
  - Only remote devices where `!isLocal && !supportsPlaylistMixing` count as unsupported; remote devices advertising `supportsPlaylistMixing = true` allow mixing and transition editing.
- **Playing a mixed playlist on an unsupported Connect device (`97471`)**:
  - When the active playback context has `context.metadata.mix` truthy and the active Connect device has `!supportsPlaylistMixing`: shows snackbar `"Heads up, transitions won't play on this device."` once per `contextUri:deviceId` (persisted in local storage key `"mixing-not-available-for-device-notifications"`).
- **Clicking a transition row while connected to an unsupported remote device (`82736`)**:
  - Checked when `!device.isLocal && device.supportsPlaylistMixing === false`.
  - Transition play button is hidden/disabled.
  - Clicking the transition chip opens the **Unsupported device** modal (`"Not available while connected to this device"`, body `"Disconnect from {deviceName} if you would like to edit this transition."`, Section 8.4).

### 2.4 Shuffle interaction

- **Turning Mix ON on an owned playlist (`71860`)**: automatically sets shuffle mode to `OFF` after `setMixState(uri, true)` resolves.
- **Starting playback on a foreign mixed playlist while Shuffle is on (`6918`, `73617`, `29700`)**:
  - Triggered by the Play button (`referrer: "actionBar"`) or clicking a track row (`referrer: "tracklistRow"`).
  - Conditions: `policy.canView`, `isMixed`, `!isOwnerOrCanDelete`, `shuffleMode !== OFF`, `formatListAttributes["has-custom-transitions"] === "true"`, and not already shown for `(playlistUri, referrer)` (stored in `"mixing-shuffle-confirmation-notification"`).
  - Opens the **Shuffle confirmation** dialog (`"Mixed playlists sound better in order"`, Section 8.9).
  - Confirm (`"Turn off shuffle"`, also triggered on outside click): sets shuffle mode to `OFF` and closes.
  - Cancel (`"Shuffle anyway"`): closes and keeps shuffle on.
- What the official client plays between two songs in another order is `unconfirmed`. gravify mixes them too (9.1).

### 2.5 Video filter interaction (`39057`, `71860`)

- While a playlist is mixed, the Video filter button is rendered with `aria-disabled="true"` and `aria-label="Video mode unavailable"`. Clicking it does not toggle Video and shows snackbar `"Video can’t be enabled when playlist is Mixed"`.
- Turning Mix ON while Video filter is active triggers the Video or Video-and-sort dialog (Sections 8.2–8.3) and clears the Video filter on confirm.

### 2.6 Sort interaction (`29700`, `70020`, `80282`, `71860`)

- While a playlist is mixed:
  - Column header sorting is disabled (`isSortingEnabled = canSort && !isMixed`, `29700`).
  - In the Sort dropdown (`70020`, `80282`), `"Custom order"` remains selectable, while all other sort fields (`Title`, `Artist`, `Album`, `Date added`, `Duration`, etc.) are disabled and carry the tooltip `"Turn off mix to change your sort order"`.
  - Drag-reordering a contiguous selection onto its own existing position is a no-op (`29700`).

---

## 3. Lenses, Signals, and HTTP Requests

Evidence: modules `18163`, `67686`, `33069`, `47619`, `51234`, `86264`, `65175`; `docs/spec/api-requests.md` ("Mixed Playlist").

### 3.1 Signal constants (`67686`)

| Constant | Value | Meaning |
| --- | --- | --- |
| Mix lens identifier | `"mix"` | Applied via `spotify-apply-lenses: mix` |
| Smart reorder lens | `"harmonize"` | Applied alongside AutoMix on foreign playlists |
| Owner mix toggle signal | `"mix-state"` | Sets playlist mixed state on/off (owner) |
| AutoMix on signal | `"mix-auto-toggle-on"` | Turns AutoMix on for listener |
| AutoMix off signal | `"mix-auto-toggle-off"` | Turns AutoMix off for listener |
| Listener opt-out signal | `"mix-opt-out"` | Listener opts out of a mixed playlist |
| Listener remove opt-out | `"mix-remove-opt-out"` | Listener opts back in |
| Save/clear transition signal | `"set-transition"` | Per-item transition override on track A |

### 3.2 Emitting playlist signals (HTTP equivalent of `PlaylistService.EmitSignals`)

- **Request**: `POST https://spclient.wg.spotify.com/playlist/v2/playlist/{id}/signals`
  - Headers: `Content-Type: application/json`, `Accept: application/json`, `Authorization`, `client-token`, global desktop headers, and **`spotify-apply-lenses: mix`**.
  - Confirmed live (29 Dec 2026): `mix-state` requires `spotify-apply-lenses: mix` when turning mixing **both ON and OFF**; sending `mix-state` off without the lens header returns `304` and leaves the playlist unchanged.
- **JSON body (`ListSignals`)**:
  ```json
  {
    "baseRevision": "<playlist revision>",
    "emittedSignals": [
      {
        "identifier": "<signal identifier>",
        "data": "<base64 protobuf MixLensSignalData>",
        "clientPayload": "<base64 protobuf payload, if any>"
      }
    ]
  }
  ```
- **Protobuf wire formats (`18163`)**:
  - `MixLensSignalData` (sent in `data` for `mix-state`, `mix-auto-toggle-on`, `mix-auto-toggle-off`):
    - field `1` (string): `lensIdentifier = "mix"`
    - field `2` (string, optional): `uri`
    - field `3` (bytes, optional): `itemId`
    - field `4` (bytes, optional): `additionalData`
  - `OwnerMixStatePayload` (sent in `clientPayload` for `mix-state`):
    - field `1` (bool/varint): `playlistMixed` (`true` = `0x08 0x01`, `false` = empty bytes `""` in proto3 default encoding).
  - `mix-auto-toggle-on`, `mix-auto-toggle-off`: `data` has `MixLensSignalData("mix")`; `clientPayload` omitted.
  - `mix-opt-out`, `mix-remove-opt-out`: both `data` and `clientPayload` omitted (`unconfirmed` live).
- **Live confirmation status**: `mix-state` ON and OFF (both with `spotify-apply-lenses: mix`) are confirmed live (29 Dec 2026). `mix-auto-toggle-on`, `mix-auto-toggle-off`, `mix-opt-out`, and `mix-remove-opt-out` are `unconfirmed` live.

### 3.3 Emitting per-item transition signal (`set-transition`)

- Confirmed live (29 Dec 2026): `POST https://spclient.wg.spotify.com/playlist/v2/playlist/{id}/signals` with header `spotify-apply-lenses: mix` and one entry in `emittedSignals`:
  - `identifier`: `"set-transition"`
  - `data`: base64-encoded `MixLensSignalData` with field `1 = "mix"`, field `2 = <song URI>`, field `3 = <raw row id bytes>` (no separate `itemId` JSON field).
  - `clientPayload`: base64-encoded `SetTransitionPayload` (`oc` in `18163`) when setting a transition, or omitted when clearing a custom override back to `"Auto"`.
  - After setting a transition, the row carries `automix.auto_transition_recipe` and the playlist carries `has-custom-transitions=true`.
- `SetTransitionPayload` (`oc` in `18163`):
  - field `1` (string): `transition` — base64-encoded `AutoTransitionRecipe` protobuf (`47619`).
  - field `2` (bool): `completed`.
  - field `3` (string, optional): `auto` — base64-encoded previous auto transition recipe.
  - field `4` (string, optional): `userDefined` — base64-encoded previous user-defined transition recipe.
  - field `5` (string, optional): `userDefinedUri`.

### 3.4 Duplicating a mixed playlist (`33069`)

- **Request**: `POST https://spclient.wg.spotify.com/mix-list-lens/api/v0/duplicate` (no `market` query, JSON content type).
- **Body**:
  ```json
  {
    "playlist_uri": "spotify:playlist:...",
    "transition_overrides": [
      {
        "item_id": "<base64 of hex-decoded row uid bytes>",
        "transition": "<base64 AutoTransitionRecipe protobuf>"
      }
    ]
  }
  ```
- **Response**: JSON `{ "playlist_uri": "spotify:playlist:..." }`.
- Follow-up: add returned URI to rootlist (`before: "start"`), then emit `mix-state` (`true`).
- **Status**: Confirmed live (29 Dec 2026) on a throwaway playlist.

### 3.5 Reading a playlist with the `mix` lens

- On desktop (`51234`, `18163`), opening a playlist checks `AUTO_LENS` extended metadata (ext `170`, field `1`: repeated string `lensesToApply`) unless `enableCorePlaylistAutoLens` is true. If `"mix"` is in `lensesToApply`, it requests the `"mix"` lens (`requestLenses(uri, "mix", true, 2000)`).
- Over HTTP (confirmed live 29 Dec 2026):
  - `GET https://spclient.wg.spotify.com/playlist/v2/playlist/{id}?decorate=revision%2Cattributes%2Clength%2Cowner%2Ccapabilities%2Cstatus_code%2Ctimestamp` with header `spotify-apply-lenses: mix` and `Accept: application/x-protobuf`.
  - Returns `SelectedListContent` protobuf (`playlist4_content.proto`):
    - field `1` (bytes): playlist revision.
    - field `3` (`ListAttributes`): field `12` = repeated `{ 1: key, 2: value }` format attributes (`mix`, `mix-type`, `has-custom-transitions`, etc.).
    - field `5` (`ListItems`):
      - field `3` = repeated item `{ 1: uri, 2: ItemAttributes }` where `ItemAttributes` has field `11` = repeated `{ 1: key, 2: value }` item format attributes (`custom_reporting_attribution`, `not-mixable`, `not-mixable.reason`, `item.speed`, `automix.auto_transition_recipe`, `automix.backend_auto_transition`) and field `12` = raw `itemId` bytes.
      - field `5` = repeated available signals `{ 1: identifier }` (presence of `"mix-auto-toggle-off"` / `"mix-remove-opt-out"` indicates active AutoMix / listener opt-out).

---

## 4. Playlist & Track Mixing Data

Evidence: modules `64495`, `82736`, `47619`, `44668`, `40595`, `27456`, `65175`, `86264`, `58463`.

### 4.1 Playlist-level `formatListData.attributes`

| Attribute key | Values / meaning | Module |
| --- | --- | --- |
| `mix` | `"true"` when the playlist is mixed | `64495` |
| `mix-type` | `"only-auto"` (auto-mixed only) or `"allow-custom"` (editorial custom transitions allowed) | `64495`, `51234`, `67686` |
| `has-custom-transitions` | `"true"` when the playlist contains custom transitions (gates shuffle warning modal) | `73617`, `29700`, `6918` |
| `is_video_first` | `"true"` for video-first playlists | `77547` |
| `speed-altered-track-count` | integer string; `> 0` indicates speed-altered tracks | `35400` |

### 4.2 Item-level `formatListAttributes`

| Attribute key | Values / meaning | Module |
| --- | --- | --- |
| `custom_reporting_attribution` | `"MixedPlaylist"` — marks rows that have been decorated by the mix lens (required on both adjacent rows to render the transition row, unless `not-mixable` is set) | `82736` |
| `not-mixable` | `"true"` when the item cannot be mixed | `82736` |
| `not-mixable.reason` | `"free"`, `"opt-out"`, `"entity-kind"`, or unknown | `82736` |
| `item.speed` | float string (e.g. `"1.05"`); adjusts displayed BPM (`round(bpm * speed)`) and transition validity | `35400`, `44668`, `8378` |
| `automix.auto_transition_recipe` | Base64-encoded `AutoTransitionRecipe` protobuf (`47619`) for the transition from this item (A) to the next item (B) | `82736`, `58463`, `18163` |
| `automix.backend_auto_transition` | Base64-encoded `AutoTransitionRecipe` protobuf for backend-computed auto transition (used when backend auto-transition flag is enabled) | `18163` |

### 4.3 `AutoTransitionRecipe` protobuf (`47619`)

Top-level message (`ey` / `eB`):
- `1`: `overlap` (`Overlap` message)
- `2`: `preset` (`Preset` message)
- `3`: `isOverlapOverride` (bool)
- `4`: `isPresetIdOverride` (bool)
- `5`: `beatmatchPreference` (enum: `0 = AUTO`, `1 = OFF`, `2 = ON`)

`Overlap` message (`eS`):
- `1`: `trackARowId` (string)
- `2`: `trackBRowId` (string)
- `3`: `startAMs` (int32) — start of overlap in track A (ms)
- `4`: `startBMs` (int32) — start of overlap in track B (ms)
- `5`: `durationMs` (int32) — overlap duration (ms)
- `6`: `speedA` (float, optional)
- `7`: `speedB` (float, optional) — playback speed of incoming track B during beatmatch
- `8`: `durationBars` (int32, optional) — overlap length in bars
- `9`: `isBeatmatched` (bool)
- `10`: `trackAUri` (string)
- `11`: `trackBUri` (string)
- `12`: `trackAPlayableUri` (string)
- `13`: `trackBPlayableUri` (string)
- `14`: `trackAPlayableBeatsHash` (string)
- `15`: `trackBPlayableBeatsHash` (string)
- `16`: `bpmA` (float)
- `17`: `bpmB` (float)
- `18`: `itemSpeedA` (double)
- `19`: `itemSpeedB` (double)

Validation (`82736`, `88100`, `44668`): a recipe on track A applies to pair `(A, B)` only if `overlap.trackAUri` matches `A.uri`, `overlap.trackBUri` matches `B.uri`, and either `overlap.isBeatmatched === false` or `overlap.itemSpeedA`/`itemSpeedB` match (within `0.001`, or `0`/absent).

`Preset` message (`eg`):
- `1`: `id` (int32, `PresetId` enum in `9032`: `0=None`, `1=SimpleFade`, `2=EqSwap`, `3=BassSwap`, `4=BassSwapFilterIn`, `5=BassSwapFilterOut`, `6=BassSwapEcho`, `7=BassAndMidSwap`, `8=FilterFadeOut`, `9=FilterFadeIn`, `10=FilterFadeInOut`, `11=SimpleCut`, `12=ReverbCut`, `13=RiserCut`, `14=ReverbRiserCut`, `15=EchoCut`, `16=BassSwapAtEnd`, `17=BassSwapLowPassFilterIn`, `18=BassSwapLowPassFilterOut`, `19=LowPassFilterFadeInOut`, `20=Dissolve`, `21=Surge`, `22=Afterglow`)
- `2`: `type` (int32: `0=UNSPECIFIED`, `1=FADE`, `2=CUT`, `3=BEATMATCHED_FADE`, `4=BEATMATCHED_CUT`)
- `3`: `volumeStyleOverride` (`{ 1: id }`, `VolumeStyleId` in `9032`: `0=None`, `1=Cut`, `2=Crossfade`, `3=SlowInFastOut`, `4=FastInSlowOut`, `5=SlowInSlowOut`, `6=CrossShape`, `7=FullOverlap`, `8=Switcheroo`, `9=SlowInFastOutAtEnd`, `10=FastInAtStartSlowOut`, `11=SlowInSemiFastOutAtEnd`)
- `4`: `eqStyleOverride` (`{ 1: id }`, `EqStyleId` in `9032`: `0=None`, `1=EqSwap`, `2=BassFadeIn`, `3=BassCrossfade`, `4=BassSwap`, `7=BassAndMidSwap`, `8=MidSwap`, `9=HiSwap`, `10=BassSwapAtEnd`, `11=BassSwapAtStart`, `12=BassCuts`, `13=NoBass`, `14=StartFadeOut`, `15=BassFadeOut`)
- `5`: `filterFxStyleOverride` (`{ 1: id }`, `FilterFxStyleId` in `9032`: `0=None`, `1=Echo`, `2=Reverb`, `3=Riser`, `4=ReverbRiser`, `5=FilterIn`, `6=FilterOut`, `7=FilterInFilterOut`, `8=EchoAtEnd`, `9=LowPassFilterIn`, `10=LowPassFilterOut`, `11=LowPassFilterInLowPassFilterOut`, `12=FilterInLowPassFilterOut`, `13=LowPassFilterInFilterOut`, `14=HighPassFilterHalfOut`, `15=NoiseOutEnd`)
- `6` / `7`: `volumeOutCurveOverride` / `volumeInCurveOverride`
- `8` / `9`: `eqOutCurveOverrides` / `eqInCurveOverrides`
- `10` / `11`: `filterOutCurveOverrides` / `filterInCurveOverrides`
- `12`: `fxStyleOverride` (`{ 1: id }`, `FxEffectStyleId` in `9032`: `0=None`, `1=ReverbOutCentre`, `2=ReverbCutEnd`, `3=ReverbOutEnd`, `4=EchoHalfCutEnd`, `5=EchoHalfOutEnd`, `6=Echo3QCutEnd`, `7=Echo3QOutEnd`, `8=DelayHalfCutEnd`, `9=Delay3QCutEnd`, `10=Echo1CutEnd`, `11=Echo1OutEnd`)
- `13` / `14`: `fxOutCurveOverrides` / `fxInCurveOverrides`
- `15`: `jogwheelStyleOverride`
- `16`: `loopingStyleOverride` (`{ 1: id }`, `LoopingStyleId` in `9032`: `0=None`, `1=TwoBeat`, `2=FourBeat`, `3=EightBeat`, `4=SixteenBeat`, `5=HalvingEnd`, `8=OneBeat`)
- `17`: `loopingOutBlocksOverride`

### 4.3.1 Curves on the wire (`33069`, `47619`)

Field numbers and names: read in `47619` and again in the descriptor of `transition.proto` (package `spotify.automix.proto`) inside
`Spotify.dll`. How a curve is evaluated: read in `33069`. None of it was seen in a running client, so what is heard is `unconfirmed`.

- `6` / `7` of a preset are one `AutomationCurves` each. `8` to `11` and `13` / `14` hold up to three of them: `1` / `2` / `3` are low,
  middle and high for the equalizer; cutoff, resonance and noise colour for the filter; echo, reverb and delay (how much of each is
  mixed in) for the effects.
- `AutomationCurves`: `1` repeated `AutomationCurve`, `3` `minimum` (double), `4` `maximum` (double). There is no field 2.
- `AutomationCurve`, one piece: `1` repeated point (`1` x, `2` y, both double, 0 to 1), `2` `start`, `3` `end` (double, places in the
  overlap from 0 to 1). The x of a point counts within its piece. Its height is scaled to `minimum` and `maximum`. The editor writes 0 and 1
  for those two.
- A piece with two points is straight. One with four is bent: a cubic curve whose inner points stand at one and two thirds of the way, so
  only their heights matter. A straight piece whose `start` is its `end` is an edge from one height to the other.
- In the editor a point can be smooth, which makes the piece an S (level at both ends), and a piece can be bent by a number from
  -1 to 1. That moves both inner points up or down by two thirds of it, and never out of 0 to 1. New points give straight pieces. The wire
  has only the four points of the result.
- A drawn lane takes the place of the same lane of the style. The other lanes of the style stay: somebody who draws the low band keeps
  the middle and the high one.
- Every lane has a kind (`47619`): linear gain, gain of the equalizer, cutoff of a filter, dry to wet, noise colour. For the labels at the
  points of the editor `33069` turns a height into dB, Hz or per cent, either by a logarithm against a reference or piece by piece, with
  names for some heights (bypass, off, silent). The numbers for that come at run time and are not in the module. A volume of the kind
  "linear gain" that is shown in dB speaks for a height that is the gain itself, which is how our player takes it. What a height means for
  the equalizer and the filters is `unconfirmed`.
- The shapes that the editor offers: Sine is 0.5, 1, 0.5, 0, 0.5 at the quarters with bends of 0.2; Triangle and the ramps are straight; Square
  has its edge at 0.5. The shapes in gravify's editor are not quite those yet.

**The catalog.** The curves of the presets and styles are not in the JavaScript. The native client hands them over at run time as a
`MixingBundle` (`mixing_bundle.proto`, descriptor in `Spotify.dll`): presets, and styles for volume, equalizer, filter and effects, each with
curves for the old and the new song and a length in bars. Neither its numbers nor a recording of it was found, so what the presets
sound like stays our own (`audio.md`, section 11). What can be read are the names in the editor (section 7) and the numbers of the types;
they agree with the table there. A recording of one bundle in the isolated client would settle it.

**Looping** (`17`): a list of blocks with a type (`1` loop, `2` spinback, `3` vinyl stop), a number of beats, and start and end as places in
the overlap from 0 to 1. A phrase of the style is one block over all of the overlap. The blocks of `HalvingEnd` come with the catalog.

**gravify** reads both forms: this one, and the one that its own older versions wrote (points as two floats, without pieces). A bent
piece becomes twelve straight lines. It writes the official form with straight pieces, `minimum` 0 and `maximum` 1. Lanes that it has no
name for are kept as they came, also when the low band or the cutoff beside them is drawn anew. A lane that nobody touched goes
back byte for byte, so one from an older version of gravify stays in its old form until it is edited. Points that are no numbers are left out.

### 4.4 Extended metadata for BPM, Key, Waveform, and Mixability (`86264`, `65175`, `40595`)

Fetched via `POST /extended-metadata/v0/extended-metadata` (same batch protobuf transport already used by `gravify-api`):
- `AUTO_LENS` (`170`, on playlist URI): `{ 1: repeated string lensesToApply }`.
- `MIX_STATE` (`225`, on playlist URI): `{ 1: bool isMixed }`.
- `MIXABILITY_TRAIT` (`235`, on playlist URI): `{ 1: optional bool allowMixing }`.
- `AUDIO_ATTRIBUTES_V2` (`222`, on track URI):
  - `1`: `bpm` (double)
  - `2`: `key` (`{ 1: string key, 2: int32 mode (1=minor, 2=major), 3: CamelotKey { 1: string value, 2: string color } }`)
- `THREEBAND_WAVEFORMS` (`237`, on track URI):
  - `1`: `sampleRate` (int32)
  - `2`: `sampleWindowSizeMs` (int32)
  - `3`: `lows` (packed/repeated int32)
  - `4`: `mids` (packed/repeated int32)
  - `5`: `highs` (packed/repeated int32)

Neither of them says where the beats are, in recorded answers of 29 Dec 2026: `222` has the tempo and the key, `237` the bands
in windows of 20 ms. So Grave listens for himself ([motion.md](motion.md)). What the fields with "beats" in their name in a
transition hold is `unconfirmed`: no recording had one.

The official client asks for `237` where it draws waveforms. gravify also asks for the song that plays and the next one,
once each, for the shape of its progress line (our own, see [themes.md](../themes.md)), and in a mixed playlist for `222` and
`237` of the same two, whether the page of the list is open or not (9.1). Of the waveforms that only the player wanted the last four are
kept, of the others an outline of about 10 KB.

Songs from files on this PC have neither. For them gravify asks nobody and listens to the file instead (our own,
[key-and-tempo.md](key-and-tempo.md)). They fill the same columns, and gravify's own transitions (9.1) take them like other
songs. If the row of such a song says `entity-kind`, that does not count for those. Whether the service says so for them is
`unconfirmed`, and so is what it answers when a transition with such a song is saved.

Extensions `222` (`AUDIO_ATTRIBUTES_V2`) and `237` (`THREEBAND_WAVEFORMS`) are confirmed live (29 Dec 2026) for normal songs. `170` (`AUTO_LENS`), `225` (`MIX_STATE`), and `235` (`MIXABILITY_TRAIT`) were read from modules `86264`, `65175`, `40595`, `58463`, `18163` (`170` and `225` also exercised by `Query::Mix`).

---

## 5. Tracklist Columns: BPM, Key, and Waveform

Evidence: modules `51234`, `29700`, `26076`, `82378`, `74806`, `58463`, `8378`, `69582`, `21850`, `69138`, `15250`, `80791`, `30717`, `11222`, `53882`; CSS `xpui-snapshot.css`.

### 5.1 Column ordering and defaults (`51234`, `29700`, `82378`)

- **Mixed playlist (List mode)**: `#`, `Title`, `BPM`, `Key`, `Waveform`, `Album`, (`Added by` if collaborative), `Date added`, `Duration`.
- **Mixed playlist (Compact mode)**: `#`, `Title`, `Artist`, `BPM`, `Key`, `Album`, (`Added by` if collaborative), `Date added`, `Duration` (`Waveform` is omitted in compact mode).
- **Standard playlist (when mixing feature is enabled)**: `#`, `Title`, `Album`, `Date added`, `BPM`, `Key`, `Waveform`, `Duration` — where `BPM`, `Key`, `Waveform` are hidden by default (`columnsHiddenByDefault`).
- When `isMixed` is true, `BPM` and `Key` are removed from `columnsHiddenByDefault` (visible by default), while `Waveform` starts hidden unless enabled by column preference (and `columnPersistenceKey` is separate: `"mixed-playlist-tracklist"` vs `"playlist-tracklist"`).
- Column sizes in mixed playlists (`29700`): `BPM` and `Key` use `size: "small"`, `defaultWidth: "1fr"`; `Waveform` uses `size: "large"`, `defaultWidth: "1fr"`.

### 5.2 BPM column (`58463`, `8378`, `35400`, `xpui-snapshot.css`)

- Header: `"BPM"`, `bodySmall` (`14px`), `textSubdued`.
- Cell: `bodySmall` (`14px`), `textSubdued`, `display: inline-flex; align-items: center; gap: 4px` (`.Lr1dQs9mQ2tDyDs82B1M`).
- Value: rounded integer BPM (`Math.round(bpm * speed)` if `item.speed` is present and `!= 1`, otherwise `Math.round(bpm)`). Empty when BPM is unknown.

### 5.3 Key column — Standard & Camelot (`69582`, `21850`, `69138`, `74806`, `xpui-snapshot.css`)

- **Header**: `"Key"` (`bodySmall`, `textSubdued`) with an inline notation-settings button positioned `inset-inline-end: 8px` (`.o3bIAo_n9UULIZq485S6`), hidden at `opacity: 0` until the column header is hovered or focused (`opacity: 1`).
- **Key notation menu (`74806`, `21850`)**:
  - Persisted under `"key-notation-preference"`, default `{ camelot: true, standard: false }`.
  - Heading `"Key"`, two `menuitemcheckbox` rows that keep the menu open (`autoClose: false`):
    1. `"Camelot key"`
    2. `"Standard key notation"`
  - Checked rows use `textBrightAccent` (green) with a checkbox on the right.
  - At least one notation is always on: unchecking the only checked option automatically turns the other one on (`21850`).
- **Cell formatting (`69582`, `69138`)**:
  - Standard key replaces `#` with `♯` and `b` with `♭`, appending `m` when `mode === "minor"` (e.g., `F♯m`, `B♭`).
  - **Camelot only**: colored pill badge (`Psc6sReKFsPXwnz1kvAR`) with text color `var(--background-base)` (`#121212`) and background `trackKey.color` (from `AUDIO_ATTRIBUTES_V2`), displaying `camelotKey` (e.g. `8A`).
  - **Standard only**: same colored pill badge displaying the formatted standard key (e.g. `Am`).
  - **Both Camelot and Standard**: flex row (`gap: 4px`, `.xzySwCSI046NcENnUcq7`), colored pill for `camelotKey` followed by ` • ` and the standard key in `bodySmall` `textSubdued`.

### 5.4 Waveform column (`15250`, `80791`, `30717`, `11222`, `xpui-snapshot.css`)

- **Container (`.D1DCvyrCQxV5hAmfTJlX`)**: height `var(--row-height)` (`56px`), `padding-block: 8px` (so `40px` inner waveform height), `width: 100%`, `cursor: pointer` when playable.
- **Three-band rendering (`80791`)**:
  - Normalizes each band by its maximum amplitude and applies power curves: lows `^0.55`, mids `^0.8`, highs `^1.8`, scaled to `amplitudeRatio = 0.8` of height, drawn from bottom up.
  - Computes 7 layered polygons (`lows`, `mids`, `highs`, `min(lows, mids)`, `min(lows, highs)`, `min(mids, highs)`, `min(lows, mids, highs)`).
  - Exact band colors from `xpui-snapshot.css`:
    - Lows: `#1737b1`
    - Mids: `#c98335`
    - Highs: `#f0e6d2`
    - Lows + Mids: `#844b1f`
    - Lows + Highs: `#edffff`
    - Mids + Highs: `#ffedd0`
    - All three bands: `#f3e6d0`
- **Transition zones (`11222`, `15250`)**:
  - Incoming overlap `[startBMs, startBMs + durationMs]` and outgoing overlap `[startAMs, startAMs + durationMs]` split the track into `"silent"` (before incoming start or after outgoing end, drawn at `opacity: 0.3`), `"overlap"`, and `"normal"` (`opacity: 1.0`).
  - Overlap intervals have a backdrop rectangle (`.nayOJUzyubCE52iwIDmJ`): `background-color: var(--background-tinted-base)` (hover: `var(--background-tinted-highlight)`), `border-radius: 4px`, `top: 8px`, `bottom: 4px`.
- **Hover scrubbing & tooltip (`15250`)**:
  - Moving pointer across the waveform dims the portion after the cursor to `0.5×` opacity, draws a `1px` vertical line `#ffffffb3`, and after `1000 ms` shows a timestamp tooltip (`#282828` background, `#fff` text, `14px`, `4px 8px` padding, `4px` radius, `m:ss` or `h:mm:ss`).
  - Clicking seeks if the track is active, or starts playing the track at that timestamp (`seekTo`).
- **Active playhead (`.bDsTaOwSyWbWHjqN_tlP`, `.z5GU147Bv8NFZBON80rN`)**:
  - Shown when the row is the active playing track: `2px`-wide vertical bar in `var(--text-bright-accent)` (`#1ed760`) with an `8×6px` rounded downward triangle cap at the top, positioned at `position / duration`.

---

## 6. The 40 px Transition Row

Evidence: modules `82736`, `29700`, `79601`, `74141`, `9032`; CSS `dwp-tuna.css`.

- **Placement & height (`29700`, `dwp-tuna.css`)**:
  - Rendered between track `i` and track `i + 1` when mixing is enabled, the playlist is mixed, and the inline search filter is empty.
  - Only rendered when both adjacent items have mix decoration (`custom_reporting_attribution === "MixedPlaylist"` OR `not-mixable` attribute present, `82736`).
  - Height: **`40px`** (`padding: 4px 0`, `.qe6y0cB9jiuSo5D2FJQg.xizBMDu3Z47ApmcsWrYd`), adding `extraRowHeight: 40` to tracklist geometry.
  - Exit animation: stays mounted for `1000 ms` when mixing turns off (`29700`).
  - When both adjacent rows `i` and `i + 1` are selected, background is `#ffffff4d` (`[data-selected=true]`).
- **Two layout variants (`82736`, `52016`)**:
  - **`EDIT` variant** (`transitionRowInteractionVariant === "EDIT"`):
    - Container (`.oi7qafRW4VXgo5RZ0lWj`): flex row, `align-items: center`, `gap: 8px`, `margin-inline-start: 8px`.
    - Leading **Play transition** icon button (`.QBaSLrd3UolnwL2B265W`): `small` icon button, `visibility: hidden` until the transition row is hovered or focused; permanently hidden when transition cannot be played or preset is `None`. Clicking seeks to `overlap.startAMs - 3000 ms` on track A and plays the playlist (`18163`).
    - **Transition chip** (`.H2O2Tw1x9d3OSDwJ3yU6`): `height: 28px`, `border-radius: 8px`, `background-color: var(--background-tinted-base)`.
      - Selected state (when open in Edit panel): `invertedLight` color set (white pill, dark text).
      - Vertical `2px × 6px` connector stubs (`:before` at `top: -6px`, `:after` at `bottom: -6px`, `inset-inline-start: 20px`, `background-color: var(--background-tinted-base)`).
      - Leading `xsmall` icon (omitted when unmixable or preset is `None`): edit/pencil icon when selected or hovered; custom/sliders icon when a transition recipe is present; green sparkle/auto icon (`textBrightAccent`) when auto.
  - **Non-`EDIT` variants** (`NOOP`, `UPSELL`, `PLAY_TRANSITION`):
    - Full-width bordered pill (`.DN5cNFR_7nzn2j2qLnXT`): `height: 32px`, `margin-inline-start: 48px`, `2px × 4px` connector stubs at `inset-inline-start: 19px`, `marginal` (`12px`) text (`textSubdued` when unresolved/unmixable).
- **Transition label resolution (`82736`, `79601`, `74141`)**:
  - Unmixable (either track has `not-mixable === "true"` and not view-only free tier): `"No transition"`.
  - No recipe or `!isPresetIdOverride && !hasStyleOrCurveOverrides && !isOverlapOverride`: `"Auto"`.
  - Any style/curve override, or `isOverlapOverride` without explicit preset override: `"Custom"`.
  - Explicit preset override (`isPresetIdOverride` with no style/curve override): preset display name (`74141`):
    - `None` (`0`) -> `"No transition"`
    - `SimpleFade` (`1`) -> `"Fade"`
    - `EqSwap` (`2`) -> `"Blend"`
    - `BassSwap` (`3`) -> `"Rise"`
    - `BassSwapFilterIn` (`4`) -> `"Melt"`
    - `SimpleCut` (`11`) -> `"Slam"`
    - `BassSwapLowPassFilterIn` (`17`) -> `"Wave"`
    - `Dissolve` (`20`) -> `"Dissolve"`
    - `Surge` (`21`) -> `"Surge"`
    - `Afterglow` (`22`) -> `"Afterglow"`
- **Blocked states & feedback on chip click (`82736`)** (checked in priority order):
  1. `not-mixable` (`entity-kind` / `opt-out` / `unknown`): `aria-disabled`, snackbar `"Episodes, audiobooks and certain tracks on Spotify can't be mixed. Try replacing with something else."`.
  2. `not-mixable` (`free`): opens Premium upsell popover (`79249`, Section 8.10).
  3. `artist-banned`: unban-artist snackbar.
  4. `not-playable-offline`: snackbar `"We're having trouble playing this transition. Please check your connection and try again."`.
  5. `item-banned-in-context` / unplayable: disabled, no snackbar.
  6. Plan restricted (`!canEdit`): disabled (`"Editing not available on your plan"` / `"Not available on your plan"`).
  7. Unsupported remote device: opens Unsupported device modal (Section 8.4).
  8. Otherwise: opens the Edit Transition panel for `(playlistUri, trackA, trackB)`.

---

## 7. Edit Transition Panel

Evidence: modules `33069`, `9032`, `74141`, `79601`, `77093`, `52016`; CSS `dwp-panel-section.css`.

- **Host & header**: Opens in the right panel slot (expandable to fullscreen). Header shows `"Edit transition"`, `"Undo"` / `"Redo"` buttons, `"Expand to fullscreen"` / `"Exit fullscreen"`, `"Save"` (or `"Saving…"` while in flight), and close.
- **Prev / Next transition**: Floating top/bottom handles (`48 × 20px`) step to the previous or next adjacent track pair in the playlist.
- **Waveform overlap editor**:
  - Two stacked three-band waveforms (outgoing track A and incoming track B) with draggable overlap sliders (`outgoing-track-position`, `incoming-track-position`) and keyboard nudging:
    - Beatmatched: Left/Right = 1 beat, Shift+Arrow / PageUp / PageDown = 1 bar, Alt+Arrow = 10 ms, Home/End = boundaries.
    - Not beatmatched: Left/Right = 1 s, Shift+Arrow / PageUp / PageDown = 10 s, Alt+Arrow = 10 ms, Home/End = boundaries.
  - Preview play/pause button plays the transition starting 3 seconds before `startAMs` (via player signal `AUTOMIX_PREVIEW` in `18163`, `unconfirmed` over HTTP).
  - Duration bounds (`52016` defaults): max `16` bars (`2..32`), max `35,000 ms`, max `20%` of track duration.
- **Beatmatching toggle**: Row (`min-height: 51px`, `border-radius: larger`, `var(--background-elevated-base)`) with label `"Beatmatching"` (or `"Beatmatch unavailable"` + warning when beatmatching is not possible between the two tracks) and switch.
- **Bar length selector**: `"None"` or `"{0} bar"` / `"{0} bars"` (1, 2, 4, 8, 16 bars, `unconfirmed` exact step set in UI).
- **Presets strip (`33069`)**: Horizontal scrollable pill row (`height: 40px`, `gap: 8px`, selected uses `invertedLight`):
  - `"Auto"` (clears override), `"Fade"`, `"Rise"`, `"Blend"`, `"Wave"`, `"Melt"`, `"Slam"`, plus `"Dissolve"`, `"Surge"`, `"Afterglow"` (at newer style versions), and `"No transition"`.
- **Ingredients grid (`33069`, `dwp-panel-section.css`)**: 1 column `< 420px`, 2 columns `>= 420px`, 3 columns `>= 856px`; each tile `height: 51px`, `gap: 8px`:
  1. **Volume**: None, Crossfade, Smooth crossfade, Overlap, Center cut, Fade in fade out, Cut in fade out, Fade in cut out, Fade in fast out, Fast in slow out (`9032`, `33069`).
  2. **EQ**: None, Center bass swap, Start bass swap, End bass swap, 3-band fade, Quick bass cut, Long bass cut, Start fade out, Bass fade out.
  3. **Filter** (ours says "Filters", in Turkish "Filter" is the verb of the shortcuts): None, Low pass filter out, Low pass filter in, Low pass filter in low pass filter out, Low pass filter in high pass filter out, High pass filter out, High pass filter in, High pass filter in high pass filter out, High pass filter in low pass filter out, High-pass filter half out, Noise out end.
  4. **Effects**: None, Reverb out center, Reverb cut end, Reverb out end, Echo ½ cut end, Echo ½ out end, Echo ¾ cut end, Echo ¾ out end, Echo 1 cut end, Echo 1 out end, Delay ½ cut end, Delay ¾ cut end.
  5. **Looping**: None, 1 beat loop, 2 beat loop, 4 beat loop, 8 beat loop, 16 beat loop, Loop halving (gated by `enablePlaylistMixingLoopHalving`).
- **Curve editing (`33069`)**: `"Customise"` opens per-lane automation curves (outgoing and incoming) with draggable/keyboard-editable control points (`Add` point, arrow keys + Shift + Alt-duplicate) and shape presets (`Sine`, `Triangle`, `Ramp up`, `Ramp down`, `Square`, gated by `enablePlaylistMixingCurveShapePresets`). What is saved: 4.3.1.
- **Saving & Unsaved changes (`33069`, `77093`)**:
  - Save is enabled only when `hasChanges && !isSaving && !isLoading`.
  - Saving `"Auto"` emits `set-transition` with empty payload; saving a preset/custom recipe emits `set-transition` with encoded `AutoTransitionRecipe` and previous transition metadata.
  - On non-editable playlists, Save opens the Duplicate Mix dialog (Section 8.5).
  - Failure snackbar: `"We're having trouble saving this transition. Please check your connection and try again."`.
  - Closing the panel, switching transitions, navigating away, or turning Mix off with unsaved edits opens the **Discard changes?** dialog (Section 8.8).

---

## 8. Dialogs and Popovers (Exact Texts)

All strings verified in `xpui/i18n/en.json` and referenced by the named modules.

### 8.1 Custom sort order modal (`71860`)
- **Title**: `"Mixing will change your current sort order"`
- **Body**: `"If you continue and mix this playlist, your sort order will be changed to custom order."`
- **Confirm**: `"Continue"`
- **Cancel**: `"Cancel"`

### 8.2 Video modal (`71860`)
- **Title**: `"Mixing this playlist will turn off video"`
- **Body**: `"This playlist won’t play videos while Mix is on"`
- **Confirm**: `"Turn on Mix"`
- **Cancel**: `"Cancel"`

### 8.3 Video and sort modal (`71860`)
- **Title**: `"Mixing this playlist will change the track order and turn off video"`
- **Body**: `"This playlist will switch to a custom track order and videos won’t play while Mix is on"`
- **Confirm**: `"Turn on Mix"`
- **Cancel**: `"Cancel"`

### 8.4 Unsupported device modal (`82736`)
- **Title**: `"Not available while connected to this device"`
- **Body**: `"Disconnect from {0} if you would like to edit this transition."`
- **Confirm**: `"Close"` (accent button; closes on Esc / overlay click)

### 8.5 Duplicate Mix modal (`33069`)
- **Title**: `"You can't edit the transitions in this playlist"`
- **Body**: `"Duplicate this Mix or tap Mix on your own playlists to play with transitions for yourself"`
- **Confirm**: `"Duplicate Mix"`
- **Cancel**: `"Close"`

### 8.6 Edit on mobile dialog (`82736`, `UPSELL` variant, own playlist)
- **Title**: `"Editing transitions is coming to desktop soon"`
- **Body**: `"To make changes, you can use the Spotify mobile app."`
- **Confirm**: `"Got it"`

### 8.7 Playlist viewer dialog (`82736`, `UPSELL` variant, other people's playlist)
- **Title**: `"Only the playlist creator can edit transitions"`
- **Body**: `"Use the mobile app and tap Mix on your own playlist to try transitions for yourself."`
- **Confirm**: `"Got it"`

### 8.8 Unsaved changes dialog (`33069`, `77093`)
- **Title**: `"Discard changes?"`
- **Body (navigate away / close)**: `"If you go back now, you'll lose your changes."`
- **Body (turn off Mix)**: `"If you turn Mix off now, you'll lose your changes."`
- **Confirm (negative color set)**: `"Discard"`
- **Cancel**: `"Keep editing"`

### 8.9 Turn on shuffle modal (`6918`)
- **Title**: `"Mixed playlists sound better in order"`
- **Body**: `"Some transitions may not play while in Shuffle."`
- **Confirm**: `"Turn off shuffle"`
- **Cancel**: `"Shuffle anyway"`

### 8.10 Free-user upsell popover (`79249`)
- **Max width**: `336px`
- **Title**: `"Play and create mixed playlists with Premium"`
- **Body**: `"Listen to mixed playlists with transitions or mix your very own, only on Premium."`
- **CTA**: `"Explore Premium"`

---

## 9. Unconfirmed Items Requiring Live Verification

1. `POST /playlist/v2/playlist/{id}/signals` with `mix-auto-toggle-on`, `mix-auto-toggle-off`, `mix-opt-out`, `mix-remove-opt-out` — live acceptance and whether `"harmonize"` lens can be requested via HTTP.
2. Live values of mixing feature flags in `52016` (`transitionRowInteractionVariant`, `enableAutoMixContextMenu`, `enableWaveformPreviewColumn`, `enableCorePlaylistAutoLens`, `playlistMixingAvailableStylesVersion`) and the `"mixing-tools"` account policy value.
3. How the native `automixClient` computes a transition for a pair without a recipe. gravify has rules of its own for it: 9.1. That a transition takes at most a fifth of a song is its bound for the editor (`52016`, section 7); that it holds for these pairs too is our choice.
4. Waiting times of gravify, not read anywhere: the music waits at most 0.8 s for the answer whether a playlist is mixed and 2 s more for its transitions, then it starts without them. An unfinished copy of "Duplicate Mix" is gone on with for 120 s, or until it is deleted or the source changes. After that the next press makes a new copy and the old one stays in the library. The menu of a playlist that was not opened shows the row for mixing at once, but it can be pressed only when the lens has answered. For 60 s after a change only the lens is believed, not the extended metadata.
5. The strengths of reverb and echo in gravify (`recipe_to_blend`; for our own player `own_mix.rs` and `audio.md`, section 11) are its own too. Exact internal DSP parameters (wet/feedback gains and catalog preset curves for `Dissolve`, `Surge`, `Afterglow`, etc.) from Spotify's native `automixClient`: they come at run time as a `MixingBundle` (4.3.1), which was not recorded.
6. What the volume style "None" of a recipe sounds like. gravify plays it like a smooth crossfade, in both players.
7. The playback speed of a mixed song in its list: gravify plays it at its own speed outside of a transition, and has no sign for it at the song.

The editor of gravify:

- A transition is never longer than a fifth of the shorter of the two songs, nor than 35 s. A number of bars that would be longer is not offered, unless the recipe already has it.
- A style that only the phone has stands at the top of its list with its own name and the check, so that saving does not turn it into another.
- What was not saved stays when an advertisement or a video begins. After an advertisement the editor comes back by itself.

### 9.1 "Auto" in gravify

**All of this is ours and nothing of it comes from the official client.** One function makes it, `gravify_model::auto_mix`. The row with
its label and its marks on the waveform, the editor and the player all ask it through `App::transition` or, for the pair that really
comes next, `mix_next.rs`. A recipe of the service (`automix.auto_transition_recipe`, then `automix.backend_auto_transition`) goes before
it and is never changed, also if it is short.

**What is known of a song.** Out of the waveform (`Outline`): the first and the last sound; where it *opens*, that is the first place
from which it is no more than 8 dB below its own loud parts for 2 s, and where it *closes*, the same from the end. If that is further in than a fifth
of the song at the beginning or an eighth at the end, 14 and then 20 dB count instead. Out of waveform and tempo (`TrackAudioInfo::beats`): where the bars
begin, over the 30 s after it opens and before it closes. All sudden rises are laid over each other at the tempo of the service, half a
per cent up or down; less than 26 % of them in one place is no beat. The first beat of a bar is the deep one without a snare, and
most of all the one where the song opens or closes. It can be wrong by two beats. **`TrackAudioInfo::beats` is the one place to put
beats that are known more exactly.**

**Where.** The overlap ends where the old song closes, on a bar if there is one. Without a waveform it ends 5 s before the end. Nothing
before the last fifth of the old song is touched. The new song comes in where it opens. If the seconds before that are no more than 15 dB
below its loud parts, half of the overlap is that intro, so that it opens in the middle.

**How long and how:**

| The two songs | Length | Way |
| --- | --- | --- |
| beats meet within 3 %, keys fit | 8, 4 or 2 bars, at most 20 s | bass swap |
| beats meet within 8 %, or keys clash or are unknown | 4 or 2 bars, at most 10.5 s | bass swap |
| one of them has no beat, keys do not clash | whole bars, at most 10.5 s | bass swap |
| beats do not meet, keys fit or are unknown | whole bars, at most 10 s | bass swap, low pass on the old song |
| beats do not meet, keys clash | whole bars, at most 7 s | bass swap, echo ½ out on the old song |
| next number of the same album, both loud to the edge or unknown | 0 | no transition: gapless |

Half and double tempo count as the same. The new song is bent (`speedB`), with the beats and not with the rounded tempo, and glides
back afterwards. Keys fit if they share six of their seven notes: the same number of the Camelot wheel or the one beside it, `A` or `B`.
Key & tempo of the listener is counted in. Never more than a fifth of either song, nothing under 8 s, only songs, and nothing that is
`not-mixable`.

The volumes are drawn: the old song stays at 1 until 0.5, is at 0.9 at 0.7 and gone at 1; the new one reaches 0.9 at 0.3 and 1 at 0.5. With one
bass between them that is about as loud as each song alone. Such a recipe is marked as ours (`TransitionRecipe::ours`), so that it is called
"Auto" in spite of its curves, until somebody changes something of it. The mark is not stored. "Auto" stores no transition, and a copy
of a list gets it without the curves, because no way is known to say that a pair of the copy has none.

**When.** For the song that plays and the one that comes next: in order, shuffled, or out of the queue, but not with what is played
after the end of the list. The lens is asked for when a playlist starts, tempo, key and waveform once per song, and nothing of it while "Automix" is off. That is
one question for the list and two for each song that comes next, however long the list is. A song that is repeated is not mixed with itself. When the
whole list begins again, the last song goes over into the first as the settings say. What is not there yet is
left out of the rules above, and the transition is made anew when it comes, until 10 s before it starts. One that was chosen by hand or by the
service counts at any time, also when only the page of the list is there or the player has the songs under other ids. After a jump behind that
place it uses what is left of the song.
