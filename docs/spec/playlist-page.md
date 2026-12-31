# Playlist Page

Behavior specification for the playlist page (`<section data-testid="playlist-page">`, route `/playlist/:id`) in Spotify Desktop `1.3.14.3042`.

- Evidence basis: `xpui-routes-playlist.css`, modules `51234` (playlist page), `73617` (playlist action bar), `29700` (playlist tracklist), `64047` (multi-select track menu), `1655` (playlist menu), `52016` (remote-config flags).
- Verification status: `code: verified`, `running client: confirmed` (rows 39–41, 48–49, 53–54, 56 of the checklist; toolbar flags `enablePlaylistToolbarOnUserPlaylists` / `enablePlaylistToolbarOnSpotifySets` are `false` on live account, see `docs/spec/live-flags.md`).

---

## 1. Page Structure, Routing Guards, and Header

Evidence: `xpui-routes-playlist.css`, modules `51234`, `52016`.

- **Traits implementation switch**: when `enablePlaylistTraits` (default `false`) is true, renders the traits-based playlist page implementation instead of the standard playlist page.
- **Most-Read-Lyrics guard**: playlists whose ID begins with `37i9dQZF1CLcTo7UzL0sY` redirect (`replace: true`) to `/` when `isMostReadLyricsEnabled` is false.
- **Dynamic background & theming**: extracts palette colors from cover artwork (`header_image_url_desktop || image_url` for editorial hero headers, otherwise `images[0]`) to tint the sticky top bar and hero gradient. Sponsored playlists use fixed sponsored palette tokens and suppress dynamic color extraction.
- **Full-bleed editorial header**: when `owner.username === "spotify"` (excluding specific format-list exceptions) and `header_image_url_desktop || image_url` is present, renders a full-bleed banner header (`hideExtendedInfo = true`), moving the metadata summary into the action bar's header slot.
- **Narrow container layout**: under `@container (width < 480px)`, header padding narrows to `16px` and rearranges into a compact stacked grid (`xpui-routes-playlist.css`).
- **Highlight deep-link**: reads `?highlight=<uri>` and passes `highlightURI` to the tracklist to highlight that row.
- **Sticky top-bar selection controls**: an `IntersectionObserver` (`rootMargin: "-64px 100% 100% 100%"`, `threshold: 1`) watches the toolbar row; when scrolled out of view while selection/edit mode is active, moves the selection action trigger into the sticky page top bar and preserves keyboard focus across the mount switch (`[data-playlist-select-trigger]`).

---

## 2. Action Bar

Evidence: modules `73617`, `12664`, `52016`.

Rendered in order inside the action bar row (horizontal drag-to-scroll enabled; when `hideActionButtons` is true, secondary action buttons and `More` are omitted):

1. **Primary Play / Pause button**: shown when `canPlay && !isBooklist` (otherwise renders `primaryButtonSlot`); uses mixed-playlist styling when mixed. On mixed playlists or playlists with `has-custom-transitions === "true"`, may open a mixing info modal before toggling playback. When the Video filter is active, starts playback with video-toggle metadata.
2. **Watch Feed entry point**: shown when `watchFeedEntrypoint` is provided (`thumbnailImage` + `entrypointUri`). Clicking opens the Watch Feed view backed by `watchFeedEntity` (`80752`).
3. **Shuffle / Smart Shuffle**: shown when shuffle action is enabled, `totalLength > 0`, and `!isBooklist`.
4. **Automix / Mix toggle**: lazy-loaded when the playlist mixing feature is enabled.
5. **Save / Remove from Your Library (`+` / green checkmark)**: shown when `isRootlistable && (!isOwnerOrCanDelete || !isSaved)`.
6. **Download toggle**: shown when `unfilteredTotalLength > 0 && !isBooklist && !isVideoFirst`.
7. **Invite Collaborators button**: shown when `canAdministratePermissions`, client is **online**, `showCollaboratorsButton` is true, and unified share (`enableShareDialog`) is off (same action as the `+` circle in the header metadata line `95863` and the context menu entry `35737`). Calls `POST /playlist-permission/v1/playlist/{id}/permission-grant` with `permissionLevel: "CONTRIBUTOR"` and `ttlMs: 604800000` (`40074`, `92799`), copies `https://open.spotify.com/playlist/{id}?pt={token}` to the clipboard, and shows `"Link copied to clipboard"` (`9375`). There is no confirmation window when inviting collaborators on a playlist that is not collaborative yet (the only guard in `6956`/`2587` is the contribution-notes reminder when that feature flag is enabled). The member limit and its window "No shares left" (`79863`, `56858`) belong to sharing a song or an episode of one's own, not to this button.
8. **Copy Link button**: shown for concert playlists or booklists when either unified share is off OR `enableShareActionBarButton` is false.
9. **Unified Share button**: shown when unified share is enabled AND `enableShareActionBarButton` (default `false`) is true.
10. **More (`...`) menu button**: opens the Playlist Context Menu (`1655`).
11. **Trailing Search / Sort / View-As controls**:
    - When `canFilter && canSort && unfilteredTotalLength > 0`: renders inline `"Find in playlist"` search input, Sort dropdown (default `"custom-order"`, hidden when moved into the playlist toolbar or editorial full-bleed header), and List/Compact View-As toggle (disabled on booklists).
    - Otherwise renders View-As toggle alone if `enableViewModeMenu` is true.

---

### Desktop search measurements

Evidence from action bar module `73617` and the recorded public playlist filter-open,
default and scrolled states at 1440 × 900. The collapsed search button is 32 × 32.
The expanded field is 188 × 32, followed by 8 pixels before the sort control. The
captured search width transition is 220 ms ease-out. Input color and right padding
transition over 100 ms ease-out. On overflow, the sort control moves beyond the pane.
Scrolled column headers pin immediately below the 64 pixel top bar.

gravify makes a different choice on narrow pages. The sort button keeps just its icon when the label
would run off the edge. The action row scrolls with the expanding field so the clear button remains
reachable. After expansion the row can be scrolled by hand. Verified in the headless public playlist
at 800 × 600 in `music_walks.rs`. The official behavior at this width is unconfirmed.

### Rows that are fetched again

Our own choice, not the official client's: its core has the whole list at hand and is told about changes.

- An answer about a playlist carries `revisionId` (seen in the recorded answers to `fetchPlaylist`). That each change of the
  rows gives another one is known from the edits of the live check for mixing; for every other kind of change it is
  `unconfirmed`. The first page is asked for again after 30 seconds. With the same revision, number of rows and first page,
  the other pages count as right. Liked Songs has no revision: there the number of songs and the first page with its dates
  decide, because what is new stands at the top. A page in view is still fetched again, and all pages after 15 minutes.
- A list that is sorted, searched or filtered goes on with its last complete rows until all newer pages are there and in
  order. The selection follows its songs, and the page goes with most of the rows in view, also in the list's own order. A
  page that is refused is asked for again with the next look at the first page.
- When the server says that the list changed and the first page does not show it, all pages are fetched. What comes within
  10 seconds after a change that was made or seen here counts as that change.
- Selecting everything waits for all rows. It is called off by another search text or tag, by Escape, and after 10 seconds
  in which no row came. Rows that were selected between two others and never seen are not kept when the list changed: the
  whole selection is dropped and the listener is told.

### Sort and view menu

Modules `29243` (menu), `70020`, `12430` (its views) and `73617`. Confirmed in the filter-open, sorted and compact
captures and, for closing, in the running client.

- Heading "Sort by" with the orders, a line, heading "View as" with Compact, then List. Headings are 33 px high.
- Choosing an order closes the menu. Choosing a view leaves it open, on a playlist, in Liked Songs and on an album.
- The menu ends at the right edge of its button, 8 px below it. The chosen entry is focused when it opens.
- The button is white at 70 %, white under the pointer.

### Measurements of the header and the toolbar

From the own, public and wide-artwork captures at the three sizes.

- The line of facts is one row while it fits: owner with a 24 px portrait, saves, songs, length. A fact after a dot
  moves to the second row together with the facts that follow it behind commas. The dot stays at the end of the first
  row.
- "Made for" stands before the name of the listener. The portrait still is the one of the owner.
- The toolbar of an own list is a block of 42 px below the row of buttons. Its pills are 32 px high with a radius of 16.
- The row of buttons scrolls sideways under the edges of the page when it does not fit. It ends where the page ends, not
  where the list ends.

## 3. Playlist Toolbar & Selection / Edit Mode

Evidence: modules `51234`, `64047`, `52016`.

Depending on playlist ownership, capabilities, and flags (`enablePlaylistToolbarOnUserPlaylists`, `enablePlaylistToolbarOnSpotifySets`, `enablePlaylistSessionControlChips`), a secondary pill toolbar renders above the tracklist:

- **Duplicate**: available when `canCopy`, client is **online**, playlist is non-empty, and contents pass validation (`1..10,000` unique-UID standard tracks, no custom auto-transition recipes unless mixed, no non-`1.0×` item speed, unchanged session-control signals). Disabled when offline, empty, or busy. Opens modal pre-filled with `"<name> #2"` (name truncated to `97` graphemes) and generated 1- or 4-tile mosaic artwork; validates via `limit: 10001`, copies playlist, applies privacy with a **`30,000 ms`** resync timeout (appending a privacy-failure error notice if confirmation fails), updates details, and navigates to the new playlist.
- **Add / Find Songs**: shown when `canAdd`.
- **Mix**: shown when mixing-eligible.
- **Sort**: shown when sorting is moved into the toolbar; defaults to `"custom-order"`.
- **Name & Details**: shown for owned playlists; opens edit-details modal (`name`, `description`, `image`, `isPrivate`).
- **Modify / Session Control Signals**: shown on eligible Spotify-owned playlists when `enablePlaylistSessionControlChips` (default `false`) is true and `availableSignals` exist. Expands a signal chip row below the toolbar; keyboard activation focuses `[aria-checked="true"]`; `Escape` or outside click closes and returns focus to the Modify trigger.
- **Video filter toggle**: filters tracklist to music videos (`filterPredicates: [VIDEO]`), querying video presence (`staleTime: 5,000 ms`, `gcTime: 3,600,000 ms`, invalidated on playlist updates). Exposes `aria-pressed`, `aria-busy` while pending, and `aria-disabled` while submitting; auto-clears if filtered result contains no videos or playlist is mixed.
- **Notes toggle**: toggles `LINER_NOTES` column visibility, persisted per playlist under `"contribution-notes-disabled-playlists"`.
- **Edit / Select Mode** (`"edit"` on editable playlists with `canMoveMultipleItems`, `"select"` otherwise):
  - Entering `"edit"` mode resets custom sort (`sortState = null`) so rows can be reordered.
  - Selecting 1+ rows shows a selection action menu:
    - **Multi-selection (`> 1` item)**: opens multi-track context menu (`64047`) with leading **Move to top** / **Move to bottom** actions (in edit mode on unsorted full list; omits Move to top if already contiguous at index 0, omits Move to bottom if already contiguous at the end), followed by **Add to queue**, **Remove from queue**, **Save to / Remove from Liked Songs** and/or **Your Episodes** (disabled while loading or non-curatable), **Remove from this playlist**, and **Add to playlist** submenu.
    - **Single selection**: opens item-type-specific menu (local, episode, audiobook, chapter/clip, or track) with the same Move-to-top/bottom leading actions.
  - **Exiting Select/Edit Mode**: clicking outside rows/search/menus/dialogs/scrollbars/`[data-preserve-tracklist-selection]`, pressing `Escape` inside the playlist page (outside menus/dialogs/searchboxes), or changing sort order while in `"edit"` mode clears selection and exits mode. Changing the inline text filter also clears selection.

---

## 4. Tracklist Columns and View Modes

Evidence: modules `51234`, `29700`.

- **Column persistence**: persisted separately for standard playlists (`PLAYLIST`) vs mixed playlists (`MIXED_PLAYLIST`).
- **Compact mode**: splits `TITLE_AND_ARTIST` into `TITLE_COMPACT` + `ARTIST` (or `TITLE_AND_AUTHOR` into `TITLE_COMPACT` + `AUTHOR`).
- **Default column sets by playlist type**:
  - **Standard music playlist**: `#`, `Title` (with artist), `Album`, `Date added` (omitted if `!hasDateAdded`), `Duration`. (With mixing enabled: adds `BPM`, `Key`, `Waveform`.)
  - **Collaborative playlist**: inserts `Added by` before `Date added` (and `Liner notes` when notes are enabled).
  - **Mixed media (tracks + episodes)**: replaces `Album` with `Album or podcast` (omitted when audiobooks are present); inserts `Added by` when collaborative.
  - **Podcast-only playlist**: `#`, `Title`, `Album or podcast`, (`Added by`), `Release date`, `Date added`, `Duration`.
  - **Chart playlist (`type === "chart"`)**: `#`, `Title`, (`Plays` when `rank_type === "plays"`), `Album`, `Duration`.
  - **Booklist**: `#`, `Title & Author`, (`Added by`), `Date added`, `Duration`.
  - **Blend**: `#`, `Title`, `Album`, `Added by` (or `Reasoning` / `Liner notes`), `Duration`.
  - **Live streams / Concerts near you**: includes `Event date` or `Concert` column.
  - **Video-first playlist**: removes `Album` column; displays video thumbnails.
  - **Mixed playlist transitions**: renders a `40px` transition row (`extraRowHeight: 40`) between adjacent tracks when not filtering, with a **`1000 ms`** exit delay when mixing is toggled off.
- **Hidden-by-default & locked columns**: `BPM`, `Key`, `Waveform`, and `Release date` are hidden by default (automatically shown for mixed playlists, BPM default settings, or podcast-only playlists). `Release date` is locked (`lockedColumns`) and cannot be toggled off by column settings when active.
- **Sorting**: disabled on editorial full-bleed Spotify playlists and mixed playlists (`isSortingEnabled = canSort && !isMixed`). Clicking column headers cycles sort order; Sort dropdown mirrors `sortableColumns`.

---

## 5. Editing, Clipboard Paste, Drag-and-Drop, and Recommendations

Evidence: `xpui-routes-playlist.css`, modules `51234`, `29700`, `52016`.

- **Clipboard Paste (`Cmd/Ctrl+V` or `PASTE` event)**:
  - Throttled **`500 ms`** (`leading: true`, `trailing: false`).
  - Splits clipboard text by newlines, parses Spotify URIs/URLs, and filters for `track`, `episode`, or `local track` URIs.
  - When `canAdd` is true, inserts parsed URIs after the last currently selected track (or at `"end"` if none selected).
- **Drag-and-Drop**:
  - **Reorder within playlist**: dropping dragged row(s) `BEFORE` or `AFTER` a target row calls `playlist.move` (no-op when a mixed playlist drops items onto their exact existing contiguous position). On multi-item move failure in select mode, displays a generic error snackbar.
  - **Insert external items**:
    - Dropping onto a track row inserts `before` or `after` that row.
    - Dropping onto the playlist page/header appends items to the playlist.
    - In a list sorted by a column the rows take nothing and show no line. They leave the drop to the page around them (`20708`, `39976`), so the items go to the end.
    - Accepted MIME types adapt to playlist type: `[EPISODES]` for episode playlists, `[AUDIOBOOKS]` for booklists, or `[TRACKS, LOCAL_TRACKS, EPISODES, ALBUMS, PODCAST_CHAPTERS, CLIPS, KALLAX]` for general editable playlists.
- **Inline Curation ("Let's find something for your playlist")**:
  - Shown automatically on empty editable playlists (`canEdit && unfilteredTotalLength === 0`); on non-empty editable playlists, collapsed behind a `"Find more"` button.
  - Queries inline curation search (tracks, albums, artists, episodes; or audiobooks on booklists) with drill-down into album/artist tracklists.
- **Recommended Songs / Books footer**:
  - Shown below the tracklist on non-empty or editable playlists (omitted on `37i9dQZF1CLcTo7UzL0sY*` playlists). Provides `Add` (appends `{ after: "end" }`), drag-out, and `Refresh`. Displays a DSA non-personalized notice when personalization is disabled.
  - The rows are rows of a tracklist (`7092`, `5159`): title with cover, album, an empty *Date added* and `Add`. No number, no
    length, no dots. The button to play lies on the cover, 16 px on black at 50 %, and shows with the pointer or the focus.
    Selection, keys, drag and the menu are those of every tracklist. The songs play one after another in a context of their
    own, `spotify:internal:recs:…`. Ours sends no context. (ours)
  - Below the title: *Based on what's in this playlist*, or *Based on your listening* for an empty one.
  - 10 of up to 20 known songs are shown (`10871`). An added song leaves the list once it is in the playlist.
- **Special Playlist Modules**:
  - **Trending Near You**: shows reasoning toggle bar (`showReasoning`, default `true`).
  - **Blend Social Prompting**: shown on 2-member Blends when `enableSocialPrompting` (default `false`) is enabled.
  - **This Is / Artist Sets Concerts Carousel**: fetches `thisisPlaylistExtension` (`gcTime: 300,000 ms` / 5 min) and shows live concert cards when the artist is on tour.
  - **Sponsored / Ad-supported leavebehinds**: shown on Spotify-owned non-sponsored playlists for ad-supported tiers.
- **Hover / Touch / RTL**: hover-only playlist action controls stay hidden until hover on `@media (hover: hover)` (except while `[data-context-menu-open=true]`) and remain visible on `@media (hover: none)`. Under `[dir=rtl]`, inline header padding mirrors.

---

## 6. Feature Flags Affecting Playlist Page

All defaults below come from module `52016`. **The live values for the running account must be read later (`unconfirmed`).**

| Flag name | Module | Client default | Effect |
| --- | --- | --- | --- |
| `enablePlaylistTraits` | `52016` | `false` | Switches playlist page to traits-based implementation |
| `enableShareActionBarButton` | `52016` | `false` | Shows unified Share button in action bar (when `enableShareDialog` is also active) |
| `enablePlaylistToolbarOnUserPlaylists` | `52016` | `false` | Enables threshold-based secondary toolbar on user playlists |
| `enablePlaylistToolbarOnSpotifySets` | `52016` | `false` | Moves Spotify-made playlist controls into the secondary toolbar |
| `enablePlaylistSessionControlChips` | `52016` | `false` | Shows Modify / session control signal chips on eligible Spotify playlists |
| `enableSocialPrompting` | `52016` | `false` | Shows social prompting on 2-member Blend playlists |
| `enableCurationTraitForAllEntities` | `52016` | `false` | Groups multi-select save/remove actions by `CurationExperienceTrait` destination |

### Visibility above the title

Modules 87166 and 99535 use playlist permissions. Private Playlist is the
private permission, Public Playlist is a nonprivate permission, and Playlist
is the fallback without permissions. The published-on-profile state in
51234 is separate. The observed Spotify editorial page was public although
the HTTP public flag was false. Treat a Spotify editorial owner as public
when the HTTP fallback lacks permissions. A false publication flag alone
cannot establish private access. The snapshot has no fetchPlaylist reply
to verify the shape of the permissions object, so this mapping remains
unconfirmed outside the reported editorial case.
