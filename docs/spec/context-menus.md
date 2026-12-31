# Context Menus

Behavior specification for the context menu system and every entity/shell menu (exact item order, dividers, conditions, submenus, keyboard navigation, and focus behavior) in Spotify Desktop `1.3.14.3042`.

- Evidence basis: `xpui-snapshot.css`, master routers `12676` and `64741`, core menu chrome `15412`, `99309`, `46711`, `23757`, `80897`, `65101`, `52953`, `95428`, `31466`, `58441`, `94375`, `48429`, `49552`, `52016`, and entity menus `35083` (Track), `49230` (Music Video Track), `11826` (Local Track), `31638` (Album), `1655` (Playlist), `884` (Artist), `28568` (Show), `24639` (Episode), `42096` (Podcast Chapter), `936` (Audiobook), `82730` (Audiobook Chapter), `52001` (Author), `20434` (Concert/Event/Venue), `7773` (Folder / Library Multi-Select / Empty Space), `58870` (User Widget).
- Verification status: `code: verified`, `running client: confirmed` (rows 17, 56–63 of the checklist under live `enableContextMenuLayoutV2 = true`; folder/podcast/audiobook menus unconfirmed on this account; live flags in `docs/spec/live-flags.md`).

---

## 1. Shared Menu Mechanics

Evidence: `xpui-snapshot.css`, modules `15412`, `99309`, `46711`, `23757`, `80897`, `65101`, `94375`, `48429`, `49552`, `52016`.

- **Opening**: right-click (`contextmenu`), keyboard shortcut `Alt+J` (`OPEN_CONTEXT_MENU`, dispatches a synthetic `contextmenu` event at the bottom-center of `document.activeElement`), or clicking any `...` (More) button (`aria-haspopup="menu"`). While a menu is open, its trigger link receives `[data-context-menu-open=true]` and renders underlined.
- **Layout mode & surface sizing**:
  - Switches between legacy menu layout and Context Menu 2.0 via remote-config flag `enableContextMenuLayoutV2` (default `false`); callers requesting legacy layout or custom vertical-focus handlers force the legacy layout.
  - Scrollable surface bounds: `min-width: 160px`, `max-width: 350px`, `max-height: calc(100vh - 24px)`, `scroll-padding-block: 24px`, `overflow-y: auto`.
- **Focus & Keyboard Navigation**:
  - On open, legacy menus move focus (`preventScroll: true`) to `getInitialFocusElement` or the first enabled `menuitem`. Under live Context Menu 2.0 (`enableContextMenuLayoutV2 = true`), opening via `Alt+J` initially focuses the `[role="menu"]` container itself, and pressing `ArrowDown` moves focus to the first enabled `menuitem`.
  - `ArrowUp` / `ArrowDown`: move vertically across enabled menu items (wrapping at ends) and remove `.no-focus-outline` so keyboard focus rings become visible.
  - `ArrowRight` (or `Enter` on a submenu trigger): opens the submenu and focuses its header search input (if present) or first enabled item on the next animation frame.
  - `ArrowLeft` / `Escape`: closes the active submenu (returning focus to its parent trigger) or closes the root menu. `Tab` also closes the root menu.
  - Inside a submenu header `<input>` (e.g., `"Find a playlist"`): `ArrowLeft` (or `ArrowRight` in RTL) stays inside the text input for cursor movement; `ArrowDown` moves focus into the first menu item; `Escape` closes the submenu.
- **Submenu Positioning & Safe-Triangle Hover**:
  - Submenus open `right-start` in LTR (`left-start` in RTL) and clamp vertically within **`12 px`** of the viewport top and bottom edges via `translateY`.
  - Legacy menus protect diagonal hover with a `500 ms` safe-triangle polygon; under live Context Menu 2.0 (`enableContextMenuLayoutV2 = true`), moving diagonally across sibling items below `Add to playlist` closed the submenu after crossing onto the second sibling (`~60 ms`), rather than holding open for `500 ms`.
- **Alt-Key Modifier Swap**:
  - Holding `Alt` while a context menu is open switches every **Copy link** item to **"Copy Spotify URI"** (changing its displayed shortcut from `COPY_TO_CLIPBOARD` to `COPY_URI`). Clicking copies the `spotify:...` URI and shows snackbar `"URI copied to clipboard"`.
- **Add to Playlist Submenu**:
  - Depth-1 submenu (`width: 250px` in v2 layout) with pinned `"Find a playlist"` searchbox (`focusTransferKey: "ADD_TO_PLAYLIST_SUBMENU"`, cleared on unmount).
  - Item 1: **New playlist** (creates a playlist from track(s)/album/playlist at the top of the library or inside the hovered folder; hidden for playlist sources when `canFetchAllTracks` is false).
  - Divider (when editable playlists/folders exist), followed by recursive folders and writable playlists (`canAdd = true`; collaborative non-owned playlists show a collaborator trailing icon).
  - Disabled when target is empty (`isEmpty`) or non-curatable.
- **Share Submenu vs Unified Share Dialog**:
  - When `enableShareDialog` (default `"Control"`) is not `"Control"`, renders a single **Share** action that opens the unified share dialog modal.
  - Otherwise renders a **Share** submenu containing **Copy `<type>` link** (swaps to **Copy Spotify URI** with `Alt`) and **Embed `<type>`** (where supported).
- **Open in Desktop App**:
  - Appended at the bottom of entity menus (with a leading divider except on Concert menus) **only** when `preferredAppToInstall === "desktop"` (Web Player only; never rendered in the native Desktop client).

---

## 2. Track Context Menu

Evidence: module `35083`, `52016`.

Rendered in order (`leadingActions` first if supplied by caller, `trailing` last):

1. **Add recommendation** — *if* smart recommendation with `entityContextUri` and `canAddRecommendation`.
2. **Remove recommendation** *(divider after)* — *if* smart recommendation with `entityContextUri` and `canRemoveRecommendation`.
3. **Add to playlist** submenu — label becomes `"Add to another playlist"` for smart recommendations.
4. **Remove from this playlist** — *if* `uid` is present AND provider is not `"autoplay"` AND not a smart recommendation AND context is not Liked Songs AND `canBeRemovedFromPlaylist`.
5. **Add to / Remove from Liked Songs** (live label `"Add to Liked Songs"` / `"Remove from Liked Songs"`; multi-track menu uses `"Save to your Liked Songs"`) — *if* `canSaveToLibrary` (default `true`). Uses unified curation trait action when `enableCurationTraitForAllEntities` is true; otherwise uses standard track like action, or Kallax track action when URI is a Kallax track and `canCurateKallax` capability is true.
6. **Add / Manage contribution note** — always mounted; internally shows only when playlist contribution note context applies.
7. **Add to queue** — *if* `canAddToQueue` (default `true`).
8. **Remove from queue** — *if* `uid` is present and item is in queue context.
9. **Hide / Don't play this** — *if* `contextUri` is present and banning is supported for the context.
10. **Exclude from / Include in your taste profile** — *if* `enableExcludeTrackFromTasteProfile` (default `false`) is true and user is eligible.
11. **Listening activity** — *if* listening-activity callback is provided.
12. **Start a Jam** — *if* Jam eligible and not already in a front Jam session.
13. **Sleep timer** submenu — *if* `enableSleepTimer` (default `false`) is true and `canUseSleepTimer`; lists `5m, 10m, 15m, 30m, 45m, 60m, End of track` (plus `Turn off timer` when active).
14. *(Divider before)* **Go to song radio**.
15. **Go to artist** (single item for 1 artist; multi-artist submenu when `artists.length > 1`).
16. **Go to Kallax / parent** — *if* Kallax track URI.
17. **Go to album** — *if* `albumUri` is present (highlights `uri` on album page).
18. **View credits** (live label `"View credits"`, previously noted as `"Show credits"`).
19. **Show / Hide Canvas (looping visuals)** — *if* `canToggleCanvas` is true (e.g., Now Playing View).
20. *(Divider before)* **Share** (`Copy link to Song` + `Embed track`, or unified Share action).
21. **Report** — *if* `enableReportTrack` (default `false`) is true.
22. *(Divider before)* **Open in Desktop app** (Web only).

---

## 3. Music Video Track Context Menu

Evidence: modules `49230`, `64741`, `52016`.

Used instead of the standard track menu when `isSongVideo` is true. Uses the associated audio track URI (`saveTrackUri`) for curation, radio, credits, and album lookup (querying `getVideoTrackAssociatedAlbum` if `albumUri` is omitted):

1. **Add to playlist** (targets `saveTrackUri`, *if* present).
2. **Remove from this playlist** (*if* `saveTrackUri && uid && canBeRemovedFromPlaylist`).
3. **Save to / Remove from Liked Songs** (targets `saveTrackUri`, *if* present).
4. **Playlist contribution note** (*if* `playlistItemContext` is provided).
5. **Add to queue** (targets video `uri`).
6. **Remove from queue** (*if* `uid` is present).
7. **Hide / Ban track** (*if* `contextUri && saveTrackUri`).
8. **Start a Jam**.
9. **Sleep timer** submenu.
10. *(Divider before)* **Go to song radio** (*if* `saveTrackUri` is present).
11. **Go to artist** (single or multi-artist submenu).
12. **Go to album** (*if* `saveTrackUri`; uses explicit `albumUri` or associated audio track album).
13. **Show credits** (*if* `saveTrackUri` is present).
14. **Show / Hide Canvas** (*if* `canToggleCanvas` is true).
15. *(Divider before)* **Share** (`Copy Song Link` + `Embed track`, or unified Share action).
16. **Report** (*if* `enableReportMusicVideo` is true).
17. *(Divider before)* **Open in Desktop app** (Web only).

---

## 4. Local Track Context Menu

Evidence: modules `11826`, `58441`, `52016`.

Minimal menu for `spotify:local:...` items:

1. `leadingActions` (if any).
2. **Synced library customization action** (conditional on customization feature).
3. **Add to playlist** submenu.
4. **Remove from this playlist** (*if* `uid && canBeRemovedFromPlaylist`).
5. **Save to / Remove from Liked Songs** (uses curation trait when `enableCurationTraitForAllEntities` is true).
6. **Add to queue**.
7. **Remove from queue** (*if* `uid`).

*(No radio, Go to artist/album, credits, share, or report.)*

Several rows, some of them local (module `64047`): songs and local songs count as one kind there. Saving, "Add to playlist" and
the queue take all of them. Dropping local songs on a playlist or on Liked Songs in the library is accepted too (`7773`, `37089`).

---

## 5. Album Context Menu

Evidence: modules `31638`, `52016`.

1. **Add to / Remove from Your Library** (uses confirmation dialog when `useDialogForUnfollow` is true, e.g., from Library sidebar).
2. **Add to queue**.
3. **Go to artist radio** *(divider after)* — *if* `artistUri` is provided.
4. **Pin / Unpin album** — *if* `canPin !== NO`.
5. **Add to playlist** submenu.
6. **Download / Remove download**.
7. *(Divider before)* **Share** (`Copy Album Link` + `Embed album`, or unified Share action).
8. **Report** — *if* `enableReportAlbum` (default `false`) is true.
9. *(Divider before)* **Open in Desktop app** (Web only).

---

## 6. Playlist Context Menu

Evidence: modules `1655`, `52016`.

Special cases evaluated first:
- **Local Files**: returns `null` (no context menu).
- **Liked Songs**: renders only **Add to queue** and **Download**.
- **Private / Unviewable playlist still in library** (`!permissions.canView && isInLibrary`): renders only **Remove from Your Library**.

Standard playlist item order:
1. **Add to / Remove from Your Library** — *if* `!isOwnedBySelf && isRootlistable && !permissions.canDelete`.
2. **Add to queue** (disabled when `totalLength === 0`) — *if* `!hasSpotifyAudiobooks`.
3. **Start a Jam** (disabled when `totalLength === 0`) — *if* `!hasSpotifyAudiobooks`.
4. **Mix / Unmix playlist** — *if* playlist mixing feature is enabled.
5. *(Divider before and after)* **Add to / Remove from profile** — *if* `isInLibrary && !isPrivate`.
6. **Edit details** — *if* `isOwnedBySelf`.
7. **Report** — *if* `!isOwnedBySelf` (`1555`, `12930`). Enabled online when the playlist has `abuseReportingEnabled` and `format !== "chart"`, disabled otherwise. The client reads `canReportAnnotationAbuse` of the list from its core (`12930`, `18163`), not the capability `canAbuseReport`. That `abuseReportingEnabled` is the same field is inferred from its name and value. HTTP answers were recorded for own playlists only, so for those of other people it is `unconfirmed`. Opens `https://support.spotify.com/abuse/?uri={encoded}&platform=desktop&version=1.3.14.3042`. In gravify the menu asks for a list that was not open yet, and the row is gray until the answer is there.
8. **Delete** — *if* `isOwnedBySelf || permissions.canDelete`.
9. **Download** — *if* `!hasSpotifyAudiobooks` and playlist is download-eligible.
10. *(Divider before)* **Make private / Make public** — *if* `permissions.canAdministratePermissions`.
11. **Invite collaborators** — *if* `permissions.canAdministratePermissions && !hasSpotifyAudiobooks` and invite-eligible.
12. *(Divider before)* **Leave playlist** — *if* `permissions.canCancelMembership` (confirmed present in `fetchPlaylist` under `currentUserCapabilities.canCancelMembership`). Confirming calls Esperanto `PlaylistService.SetMemberPermission` (`UNKNOWN`); no HTTP endpoint is exposed in JS or recorded (`unconfirmed`), so gravify leaves the entry out, see "Requests that are still missing".
13. **Exclude from / Include in your taste profile**.
14. **Move to folder** submenu (rendered whenever playlist is in library).
15. **Add to other playlist** submenu (disabled when `totalLength === 0`) — *if* `!hasSpotifyAudiobooks`.
16. **Pin / Unpin playlist** — *if* `canPin !== NO`.
17. *(Divider before)* **Share** (`Copy link to playlist` + `Embed playlist`, or unified Share action) — *if* `isOwnedBySelf || permissions.canDelete || !isPrivate`.
18. *(Divider before)* **Open in Desktop app** (Web only).
19. *(Reserved Easter-egg slot)*: checks `enableSnake` (default `false`) on track-only playlists, currently a no-op stub in this build.

---

## 7. Artist Context Menu

Evidence: module `884`.

1. **Follow / Unfollow** (confirmation dialog when `useDialogForUnfollow` is true).
2. **Don't play this artist / Allow to play this artist** (disabled while ban status is loading).
3. **Pin / Unpin artist** — *if* `canPin !== NO`.
4. **Go to artist radio**.
5. **Report** — present in the captures of 29 December 2026 (an earlier reading of the live menu did not have it).
6. **Share** (`Copy link to artist` + `Embed artist`, or unified Share action).
7. *(Divider before)* **Open in Desktop app** (Web only).

---

## 8. Podcast Show, Episode, and Chapter Menus

### 8.1 Show Context Menu
Evidence: modules `28568`, `52016`.

If show metadata classifies the show as an audiobook, delegates directly to the Audiobook menu with `useDialogForUnfollow: true` (omitting `canPin` and `trailing`). Otherwise:
1. **Follow / Unfollow** — *if* `isCurateable !== false`.
2. **Rate show** — *if* rating-eligible.
3. **Pin / Unpin show** — *if* `canPin !== NO`.
4. **Share** (`Copy Show Link` + `Embed show`, or unified Share action) — *if* `isShareable !== false`.
5. **Report** — *if* `enableReportPodcastShows` (default `false`) is true.
6. *(Divider before)* **Open in Desktop app** (Web only).

### 8.2 Episode Context Menu
Evidence: modules `24639`, `52016`.

Wrapped in a Synced Library User Customization menu override when enabled. Returns `null` while episode metadata is still loading. If metadata classifies the item as an audiobook chapter, delegates to the Audiobook Chapter menu. Otherwise:
1. `leadingActions` (if any).
2. **Add to playlist** submenu.
3. **Remove from this playlist** — *if* `uid && canBeRemovedFromPlaylist`.
4. **Save to / Remove from Your Episodes** (uses curation trait when `enableCurationTraitForAllEntities` is true).
5. **Add to queue**.
6. **Remove from queue** — *if* `uid && provider !== "autoplay"`.
7. **Download / Remove download** — *if* user has download permission and episode is not an unsubscribed paywalled episode.
8. **See Episode Description** — opens the episode; missing on the page of that episode (`75188` hides every link to the current page).
9. **Mark as finished / Mark as not started** — *if* the caller knows whether it was played (`22937`). The player and the queue do not.
10. *(Divider before)* **Share** (`Copy Episode Link` + `Embed episode`, invite variant when `menuVariant === "invitation"`, or unified Share action) — *if* share visibility check passes.
11. **Report** — *if* `enableReportPodcastEpisodes` (default `false`) is true.
12. *(Divider before)* **Open in Desktop app** (Web only).

### 8.3 Podcast Chapter Context Menu
Evidence: modules `42096`, `52016`.

1. `leadingActions` (if any).
2. **Add to playlist** — *if* `!isCurationBlocked`.
3. **Remove from this playlist** — *if* `uid && contextUri !== LIKED_SONGS && canBeRemovedFromPlaylist`.
4. **Save / Remove** — *if* `!isCurationBlocked` AND (not a podcast chapter URI OR `enableCurationTraitForAllEntities` is true).
5. **Go to episode** (parent episode URI).
6. **Share** (`Copy link`, or unified Share action) — *if* shareable.
7. **Report** (targeting parent episode) — *if* `enableReportPodcastEpisodes` is true and parent episode URI is valid.

---

## 9. Audiobook, Audiobook Chapter, and Author Menus

### 9.1 Audiobook Context Menu
Evidence: modules `936`, `12664`.

1. `leadingActions` (if any).
2. **Add to playlist** — *if* `!isPreRelease`.
3. **Remove from this playlist** — *if* `uid && canBeRemovedFromPlaylist`.
4. **Save to / Remove from Your Library**.
5. **Mark as finished / Mark as not started** *(divider after)* — *if* `audiobookApi.capabilities.canMarkAsFinished` (`936`, `49233`). Writes to `POST /collection/v2/write` set `markedasfinished` under the audiobook's `spotify:show:` URI (confirmed live).
6. **Go to audiobook** *(divider after)* — *if* `includeGoToAudiobook`.
7. **Rate this audiobook** — *if* `!isPreRelease`.
8. **Download**.
9. **Pin / Unpin audiobook** — *if* `canPin !== NO`.
10. **Share** (`Copy link to audiobook` + `Embed audiobook`, or unified Share action).
11. **Report**.
12. **Buy / Unlock audiobook** (`role="link"`, external icon, **disabled when offline**) — *if* user is authenticated and direct-sales metadata includes a buy/free-unlock option.
13. *(Divider before)* **Open in Desktop app** (Web only).

### 9.2 Audiobook Chapter Context Menu
Evidence: module `82730`.

1. `leadingActions` (if any).
2. **Add to queue**.
3. **Remove from queue** — *if* `removeFromQueueData` is provided.

### 9.3 Author Context Menu
Evidence: modules `52001`, `52016`.

1. **Follow / Unfollow**.
2. **Pin / Unpin author** — *if* `canPin !== NO`.
3. **Report** — *if* `enableReportAudiobookAuthors` (default `false`; live `true` in `docs/spec/live-flags.md`). Opens the abuse report URL with the `spotify:author:` URI.
4. **Share** (`Copy link to author`, or unified Share action).

---

## 10. Library Folder, Multi-Select, Concert, and User Widget Menus

### 10.1 Folder Context Menu
Evidence: modules `7773`, `52016`.

1. **Rename** (opens rename dialog).
2. **Delete** *(divider after, shortcut `DELETE`, opens delete confirmation dialog)*.
3. **Pin / Unpin folder** — *if* `canPin !== NO || isPinned`.
4. **Create playlist** (inserts inside/after folder).
5. **Create folder** (inserts inside/after folder).
6. **Move to folder** submenu.
7. **Play / Pause** — *if* `isPlayable && enableFolderPlayback` (default `true`).

### 10.2 Library Empty-Space & Multi-Select Menus
Evidence: module `7773`.

- **Empty sidebar background**: **Create playlist**, **Create folder**.
- **Multi-select (> 1 items selected)**: **Remove from Your Library** (shortcut `ADD_TO_LIBRARY`), plus **Move to folder** (*if* every selected URI is a playlist).

### 10.3 Concert / Event / Venue Context Menu
Evidence: module `20434`. Texts, conditions and messages are in [Concerts](concerts.md#one-concert).

1. **Pin / Unpin** — *if* `canPin !== NO`.
2. **Share** (`Copy link`, or unified Share action).
3. **Not interested in event** — *if* callback provided.
4. **Not interested in artist** — *if* callback provided.
5. **Report / Flag issue** — *if* callback provided.
6. **Open in Desktop app** (Web only; **no** leading divider).

### 10.4 User Widget Profile Menu (`data-testid="user-widget-menu"`)
Evidence: modules `58870`, `52016`.

Disables global nav window dragging while open (adds `app-region: no-drag` class to `#global-nav-bar`). Verified live order (standard authenticated desktop account with `enableNotificationCenter = true`):
1. **Switch account** submenu (*if* multi-account props provided).
2. **Account** (opens external account page, *if* `showAccountInProfileContextMenu`).
3. **Plan management** (*if* plan attributes present).
4. **Profile** (navigates to user profile).
5. **Recents** (navigates to listening history / recents; confirmed live between `Profile` and `Support`).
6. **Upgrade / Plan** (*if* multi-account switcher is absent and eligible).
7. **Support** (*if* `showSupportInProfileContextMenu`; confirmed live before `Private session` and `Settings`).
8. **Private session** toggle (`role="menuitemcheckbox"`).
9. **Settings** (navigates to `/preferences`).
10. **Download** (*if* `preferredAppToInstall !== "none"`).
11. **Update Spotify now** (`data-testid="user-widget-update-available"`, *if* desktop and update available).
12. **Client deprecated notice** (*if* `client-deprecated` flag on account attributes), **Age assurance** (gated by `enableNavbarUpdateFlow === "Control"`), and **Onboarding** items (conditional).
13. **Log out** (`data-testid="user-widget-dropdown-logout"`, divider after only when `enableNotificationCenter` is true).
14. **Notification Center / In-App Messaging feed** — *if* `enableNotificationCenter` (default `false`, live `true`) is true.

---

## 11. Feature Flags Affecting Context Menus

All defaults below come from module `52016`. **The live values for the running account must be read later (`unconfirmed`).**

| Flag name | Module | Client default | Effect |
| --- | --- | --- | --- |
| `enableContextMenuLayoutV2` | `52016` | `false` | Switches context menus to Context Menu 2.0 layout |
| `enableShareDialog` | `52016` | `"Control"` | Non-`"Control"` values replace Share submenu with unified Share dialog action |
| `enableCurationTraitForAllEntities` | `52016` | `false` | Uses unified `CurationExperienceTrait` save action across tracks, local tracks, episodes, and podcast chapters |
| `enableExcludeTrackFromTasteProfile` | `52016` | `false` | Shows Exclude from / Include in taste profile on tracks |
| `enableSleepTimer` | `52016` | `false` | Shows Sleep timer submenu on tracks and music videos |
| `enableReportTrack` | `52016` | `false` | Shows Report on tracks |
| `enableReportMusicVideo` | `52016` | `false` | Shows Report on music video tracks |
| `enableReportAlbum` | `52016` | `false` | Shows Report on albums |
| `enableReportPodcastShows` | `52016` | `false` | Shows Report on podcast shows |
| `enableReportPodcastEpisodes` | `52016` | `false` | Shows Report on podcast episodes and chapters |
| `enableReportAudiobookAuthors` | `52016` | `false` | Shows Report on audiobook authors |
| `enableFolderPlayback` | `52016` | `true` | Shows Play / Pause on non-empty folders |
| `enableSnake` | `52016` | `false` | Reserved Easter-egg slot at end of playlist menu (stubbed no-op) |
| `enableNotificationCenter` | `52016` | `false` | Adds divider after Log out and trailing Notification Center item in User Widget menu |
| `enableNavbarUpdateFlow` | `52016` | `"Control"` | Controls whether legacy profile update/age-assurance item renders in User Widget menu |

## Desktop measurements for layout V2

Evidence from the shared menu chrome in section 1 and entity handlers cited above.
Confirmed in the isolated desktop menu captures at 800×600, 1440×900 and 1920×1080
at 100% scale. The root surface is #1f1f1f with 8 px corners and 8 px padding.
Standard rows are 32 px tall, use 14 px text and have 6 px corners. Two song-menu
groups are separated by a 17 px gap including the line. The writable playlist
submenu has a 234 px inner list within its 250 px surface. Search stays above
the scrolling rows. In those song menus the search box is 230 × 32 px, inset
10 px from the top and sides. The list starts 44 px from the top and measures
300 px tall at 800 × 600 and 438 px at both larger sizes. Icons are centered
20 px into each row.

### Icons and hints

Layout V2 (module `63495`) keeps two lists of menu actions. The first says which
rows show their icon, the second which rows show a shortcut. The same second list
decides whether the shortcut works at all (`49952`). Confirmed in the captures of
the song, multiple songs, playlist, album, artist, episode, audiobook, author, show
and profile menus.

- Shortcuts shown and bound: Q add to queue, P add to a playlist, L Liked Songs,
  Your Episodes and Your Library, F follow, S share, R radio, A go to album, Alt+A
  go to artist, Backspace (drawn as ⌫) delete and
  remove from playlist. Contribution notes are in the list too but were not captured.
- With several artists the row "Go to artist" has no shortcut. The first artist of its list has it (module `72398`
  marks that one as the main artist). Captured with two artists: the list is 191 px wide, 12 + 103 for the name + 28 +
  36 for the keys + 12. A row binds its key while it is on the screen (`49952`), so the key works only while the list is
  open. That was read, not tried: `unconfirmed`.
- Every key of a hint stands in a slot of its own of at least 16 px, 4 px apart. `Alt` and `A` measure 16 px each in
  the capture.
- Not shown and not bound in V2: remove from queue, copy link, exclude from taste
  profile, credits, start a Jam, download. The multi-song Liked Songs row shows none.
- With an icon: add to playlist (plus), Liked Songs (a 16 px copy of the Liked Songs
  cover), Your Episodes (a 16 px green tile with a bookmark), Your Library and follow
  (plus in a ring), hide (cross), add to queue, start a Jam, sleep timer, share, pin,
  mix (two sliders), download, rate (star), edit details (pencil), create playlist and
  folder. Every other row has none.
- Labels start 40 px into the row when any row of the panel has an icon, otherwise
  at 12 px. Profile menus and all submenus except the two pickers have no icons.
- At the right edge, 12 px in: a 16 px filled triangle for a submenu, the external
  link sign for Report. A hint is 12 px text in #7c7c7c, centered in a slot of at
  least 16 px, 8 px left of the triangle if there is one.
- A row with something at the right keeps 28 px between the label and that. Widths
  measured this way: song 277, playlist 265, multiple songs 264, episode 246, album and
  audiobook 233, artist 219, author and show 173, profile 160.
- Separators are inset 8 px from the row edges.

### Placement

Confirmed with 56 submenu captures at the three sizes.

- The root keeps 10 px from the edges of the window, a submenu 12 px.
- A submenu starts 4 px inside the right edge of its parent. Without room there it
  ends at the left edge of the parent.
- When the center of the trigger is in the upper half of the window, the top of the
  submenu is level with the top of the trigger. In the lower half the bottoms are level.
- The top is never less than 12 px below the top of the parent. This is why the tall
  playlist list appears lower than its trigger. The window margin has the last word.
- Submenu rows are at least 160 px wide.

### The two pickers

Modules `80897` (playlists) and `99809` (folders). Both are 250 px wide with a pinned
search field. The list fits its rows up to 438 px or half the window.

- Playlists: **New playlist**, a separator when there is something to add to, folders
  (each a further submenu) and writable playlists without icons. A playlist of somebody
  else that takes songs has a person sign at the right.
- Folders: **Create folder** (the item goes into it), **Remove from folders** only for a
  playlist that is inside one, a separator, then the folders. A folder without folders in
  it takes the item at once. One with folders opens a further submenu.
- The first row and the separator scroll with the others. A list that scrolls has the
  classic 15 px Chromium bar: arrows at both ends, a 9 px thumb in #636363.
- The entry that opens the folders is called **Move to folder** when the playlist is in
  the library and **Add to folder** when it is not.

### What gravify does differently

- Rows stay in their place and are disabled while they cannot be used: Turn on mix until
  the mixing of the list is known, Report where the server does not allow it, and Exclude
  from your taste profile while its state is unknown. If the question for that has failed, an open
  menu asks again, not before the usual pause after a failure or the one that the server named.
  There is no Download at all.
- Whose playlist it is comes from its page. Before that was open, the user name of the owner in the
  library or on a card says it. Recorded cards on the pages of artists and concerts have only the shown
  name; whether the library has the user name is `unconfirmed`. A list whose owner has the shown name
  of the account gets the rows of an own list with Edit details and Delete gray, any other one those of
  a foreign list with Report gray. The menu asks for the page and is put right while it is open, but not
  under a held button.
- A folder inside a picker opens in place, with a row that leads back. The official
  client opens another submenu.
- **Leave playlist** is hidden: the request behind it is only in the native part of the client, and an entry that never
  does anything helps nobody. Once `App::knows_leaving` is true it is there where the account may leave. The entry, its question and what follows are built and tested against made-up answers
  (only tests turn the condition on). Whether the server removes a private list from the library by
  itself is `unconfirmed`, so that is still to be done together with the request.
- Make private and Remove from profile send the same request. The official client changes the
  base permission of the playlist for the first, see below.
- **Remove from folders** shows only in menus opened from Your Library. Elsewhere we do not know
  whether the playlist is in a folder.

### Requests that are still missing

Read from the modules named, none of them seen on the wire (`unconfirmed`), and none sent by gravify:

| Row | What the official client does | Modules |
| --- | --- | --- |
| Leave playlist | Shows only when the playlist's permissions allow to cancel the membership. Asks in a dialog, whose text depends on whether the playlist is private and may be edited. Removes the own account from the members, takes a private playlist out of the library and goes to `/` | `34493`, `97471`, `37781` |
| Make private, Make public | Reads the base permission of the playlist and writes it back as `BLOCKED` or `VIEWER` | `37781`, `40074` |

The English locale entries used by these handlers distinguish “Copy link to Album”,
“Copy link to Audiobook”, “Copy link to Podcast” and “Copy link to Episode”.
The hide labels distinguish the album, playlist and general song cases. Their
visibility for individual account types is unconfirmed.

## More buttons of the action bars

Modules `38086`, `80916` and `47200`; running client: `unconfirmed`. The button of a playlist (`73617`) opens and closes the
menu with a click, or Enter and Space. It has no handler for a right click, and nothing around it has one either. Albums
and artists use the same component.
