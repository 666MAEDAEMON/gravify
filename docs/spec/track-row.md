# Track Row & Tracklist Interactions

Behavior specification for every input (click, double-click, Ctrl/Cmd, Shift, right-click, middle-click, hover, drag-and-drop, and keyboard) on tracklist rows (`data-testid="tracklist-row"`) and the surrounding `role="grid"` tracklist in Spotify Desktop `1.3.14.3042`.

- Evidence basis: modules `20708` (tracklist row), `72415` (row input & multi-select context menu hooks), `44392` (selection state provider), `46904` (tracklist grid, clipboard, column resizing & reordering), `67511` (column layout & persistence), `27309` (Columns V2 flag), `32440` (ARIA grid navigation), `58463` (row cells, playability, badges, hover actions), `64047` (multi-select track menu), `52016` (remote-config flags).
- Verification status: `code: verified`, `running client: confirmed` (rows 41–47, 49, 52, 55–56 of the checklist; double-click playback stays open under "needs silent playback"; live flags in `docs/spec/live-flags.md`).

---

## 1. Row Geometry, Visual States, and Cell Anatomy

Evidence: modules `46904`, `20708`, `58463`, `64965`.

- **Row heights**:
  - Standard List mode: **`56px`** (`+8px` -> **`64px`** in Arabic translation locale `ar`).
  - Compact List mode: **`32px`** (`+8px` -> **`40px`** in Arabic translation locale `ar`).
  - Mixed playlist with transition rows: adds **`40px`** (`extraRowHeight`) per pair.
- **Row state classes**:
  - `active`: currently playing item in this context (title turns bright accent green `#1ed760`, index cell shows equalizer bars while playing).
  - `disabled`: `!isPlayable` (dimmed row; visually overridden by `showDisabledAsEnabled` where configured).
    Seen in the running client on 29 December 2026: number, cover, texts and duration stand at 40 %. The row keeps its place
    and its number, also under the pointer, where it gets the usual background but no play button. The buttons for adding
    and for more are at full strength. A local file has a note on `rgb(40, 40, 40)` as its cover, at 40 % as well.
  - `selected`, `isPreviousRowSelected`, `isNextRowSelected`: tinted selection fill with connected corners across contiguous selected rows; sets `aria-selected="true"` on the ARIA row wrapper. When a row mounts with `initialSelectedState = true` (e.g., `?highlight=<uri>`) outside `selectMode`, it selects itself and receives focus automatically.
  - `dropTargetBefore` / `dropTargetAfter`: horizontal insertion line on the top or bottom edge during drag-over.
  - `selectMode` / `editMode`: replaces the `#` index cell with a selection checkbox (`id="playlist-select-<uid>"`, falling back to row index) and, in `editMode`, renders a drag-grip icon (`data-testid="tracklist-edit-grip"`, `aria-hidden="true"`).
- **Title linkability**:
  - On **Desktop**, track titles render as **plain non-link text** (clicking selects the row rather than navigating to `/track/:id`), **except** for **Audiobooks** (which render `<Link data-testid="internal-track-link">` to the audiobook page) or when running in the **Web** container.
  - Artist names, Album/Show names, and Added-By user avatars/names render as clickable links (plain non-interactive text for local tracks or items missing artist URIs).
- **Badges**: Download availability, Explicit (`E`), Paid/Paywalled lock (or gated-entity badge), `18+`, `19+` (`16px` MOGEF icon), Music Video badge (`VIDEO`), and item-type pill in mixed-media lists. Listen/stream count pills appear in eligible Wrapped / All-Time Top Songs playlists when their respective flags are enabled.
- **Trailing Duration cell controls**:
  - Contextual Hide/Ban button (on eligible editorial/radio contexts or already-banned tracks).
  - Add/Curate (`+` / green checkmark) button (hidden until hover on own/system playlists unless already curated).
  - Formatted duration (`M:SS`).
  - More (`...`) menu button (`aria-label="More options for <title> by <artist>"`).

---

## 2. Pointer Inputs

### 2.1 Primary Click (Single Left-Click)
Evidence: modules `72415`, `44392`, `58463`.

| Target | Context / mode | Behavior |
| --- | --- | --- |
| Row background / non-link text | Normal mode (Desktop) | Clears any prior selection, selects only this row, pushes its index onto the range-selection anchor stack. Does **not** start playback on desktop (`ui.playOnTap` is false). |
| Row background | `selectMode` active | Toggles this row's selected state without clearing other selected rows (clicking a `<label>` wrapping the row's checkbox ignores the bubbled click to avoid double-toggling). |
| Row background | Touch/Web (`playOnTap = true`), not `selectMode`, no modifiers (or `!supportsSelectMode`) | Selects the row **and** invokes the row's double-click playback/error handler immediately. |
| Select checkbox | `selectMode` / `editMode` | Stops propagation and toggles this row's selected state (honoring `Shift` and `Ctrl/Cmd`). |
| `#` cell Play / Pause button | Normal mode | Toggles Play / Pause / Resume via `gatedPlay`. For unbought paywalled audiobooks, navigates to the audiobook page; for capped audiobooks, opens the consumption-cap modal; for paywalled episodes, opens the paywall prompt. |
| Artist / Album / Added-by link | Any non-local item | Navigates to the linked entity page. |
| Inline Add/Like, Ban, or `...` button | Any | Executes that button's action (curation toggle/sheet, ban toggle, or entity context menu). |

### 2.2 Ctrl / Cmd + Click
Evidence: modules `72415`, `44392`.

- Toggles the clicked row's selection state without clearing existing selections (requires `canMoveMultipleItems`, active `selectMode`, or entering `selectMode`).
- When `supportsSelectMode` is true and not yet in `selectMode`, automatically enters `selectMode` while preserving the existing selection.
- Updates the anchor stack (`push` on select; `pop` on deselect outside `selectMode` when stack length `> 1`).
- Suppresses double-click playback when `supportsSelectMode` is true.

### 2.3 Shift + Click
Evidence: modules `72415`, `44392`.

- Selects the contiguous inclusive range `[min(anchor.index, index) .. max(anchor.index, index)]` across cached items using the top anchor on the anchor stack.
  - When a selection already exists, or when outside `selectMode` with `canMoveMultipleItems` and `supportsSelectMode` did not just enter `selectMode`, uses the top anchor (defaulting to index `0` when `defaultRangeSelectFromTop = true`).
  - When `Shift+Click` enters `selectMode` from an empty selection, toggles that single clicked row rather than selecting `0..index`.
- Repeating `Shift+Click` replaces only the previous range generated from that same anchor, leaving independently `Ctrl`-selected items outside that range intact.
- Suppresses double-click playback when `supportsSelectMode` is true.

### 2.4 Double-Click
Evidence: modules `20708`, `72415`, `58463`.

- Ignored when: `selectMode` is active; `supportsSelectMode` is true while `Shift`, `Ctrl`, or `Meta` is held; or the click target is inside `a`, `button`, or `[role="button"]`.
- Throttled **`300 ms`** (`leading: true`, `trailing: false`) on playable playback triggers.
- Evaluated in strict priority order:
  1. **Paywalled / Locked (`isLocked`)**: invokes paywall handler (navigates to audiobook page for unbought audiobooks; opens podcast subscription paywall dialog for locked episodes).
  2. **Playable (`isPlayable`)**: invokes playback (`doubleHitPlay` via `gatedPlay`):
     - Audiobook with consumption cap -> opens consumption-cap modal.
     - Unmapped music video -> starts playback forcing audio mode (`modes: { media: "audio" }`).
     - Otherwise starts context playback at `{ uri, uid, index }`.
  3. **Artist banned (`isArtistBanned`)**: shows artist-banned toast with Undo action.
  4. **Banned in context (`isBannedInContext && contextName`)**: shows **`7000 ms`** custom snackbar (`"Hidden from <contextName>"`) with Undo CTA removing the context ban.
  5. **Age restricted (`ageRestricted && !explicitDisabled`)**: opens age-restriction prompt.
  6. **Explicit content disabled (`isExplicit && explicitDisabled`)**: opens explicit-content-disabled modal.
  7. **Otherwise unplayable / unavailable**: runs custom fallback handler (e.g., navigates to audiobook page) or shows `"Unable to play"` snackbar.

### 2.5 Right-Click (`contextmenu`)
Evidence: modules `72415`, `20708`, `64047`.

- **Outside `selectMode`**:
  - If clicked row is **not** selected: toggles selection on that row first (clearing prior single selection unless modifiers are held), then opens its context menu (or multi-track menu if modifiers produced `>= 2` selected rows).
  - If clicked row **is** already part of a multi-selection (`selected.length >= 2`): preserves selection and opens the **Multi-Track Context Menu** (`64047`, with leading `Move to top` / `Move to bottom` actions in playlist edit mode).
- **Inside `selectMode`**:
  - Right-clicking an **unselected** row leaves the active selection untouched and opens that single row's context menu.
  - Right-clicking a **selected** row when `selected.length >= 2` opens the Multi-Track Context Menu (`64047`).

### 2.6 Middle-Click (`auxclick` / button `1`)
- No `onAuxClick` handler is registered on `tracklist-row` (`20708`, `72415`). Middle-clicking empty row area performs no action; middle-clicking an `<a>` link cell behaves as a standard anchor element.

### 2.7 Hover
Evidence: modules `58463`, `64965`.

- Hovering a row highlights the row surface and reveals:
  - Play / Pause icon button inside the `#` index cell (replacing the row number or active equalizer bars).
  - Add/Like button (when hidden by default on owned/system playlists).
  - Contextual Ban button (when eligible).
  - Trailing `...` More options button.

---

## 3. Drag-and-Drop

Evidence: modules `20708`, `44392`, `81023`, `58463`, `29700`.

- **Drag start**:
  - Enabled when `draggable` is true; drag label is `"<title> • <creators>"`, carrying `text/x-spotify-context`, `text/x-spotify-section`, entity MIME URIs, and optional `UIDS`.
  - If the dragged row is **already selected**, drags all currently selected rows in index order.
  - If the dragged row is **unselected**, drags **only that single row** without altering selection.
- **Drag over**:
  - Active only when `allowedDropTypes` matches the dragged MIME types (in playlists: requires `canAdd && canRemove && hasCustomOrder && sortState.column === null`).
  - Sets `dropEffect = "copy"`.
  - Pointer in the top half (`clientY < rowTop + rowHeight / 2`) sets `dropTargetBefore`; bottom half sets `dropTargetAfter`.
- **Drop**:
  - Same `contextUri` and `sectionId` with an active drag selection -> calls `onMove(dragSelection, targetIndex, dropPosition)` to reorder items in place.
  - External source -> splits newline-delimited URIs + optional `UIDS` -> calls `onInsert(uris, targetIndex, dropPosition, sourceContextUri, sectionInfo, uids)`.
  - Clears drop highlight, clears drag selection, and outside `selectMode` clears row selection.

---

## 4. Keyboard Interactions, Column Resizing, and RTL

Evidence: modules `32440`, `72415`, `44392`, `46904`, `67511`, `27309`, `52016`.

- **Grid focus & navigation**:
  - Container is `<div role="grid" tabIndex={0}>`; records the last focused `(aria-rowindex, aria-colindex)` on `focusout` and restores focus to that cell if the previously focused element unmounts during virtualization or re-render.
  - `ArrowUp` / `ArrowDown`: prevents page scroll, removes `.no-focus-outline` to reveal focus rings, moves grid focus one row up/down, and outside `selectMode` updates single selection to `index ± 1`.
  - `ArrowLeft` / `ArrowRight`: reveals focus rings and moves focus across cells within the current row.
  - `Shift + ArrowUp` / `Shift + ArrowDown` (outside `selectMode`): extends selection into the adjacent row if unselected, or deselects the current row when stepping back into an already-selected row.
- **Select All (`Ctrl/Cmd + A`)**:
  - Active when focus is inside the tracklist (or when no tracklist has focus and this is the primary tracklist on the page).
  - If `canFetchAllTracks` is true, fetches the full tracklist into cache first while showing an inline loading spinner (`aria-label="Loading"`) and `aria-busy="true"` on the header select-all checkbox, then selects all rows and enters `selectMode` if supported.
  - Header select-all checkbox toggles `selectAll` / `deselectAll` (`aria-checked="true" | "false" | "mixed"`, disabled when `nrTracks === 0`).
- **Clipboard Copy & Cut**:
  - `Ctrl/Cmd + C`: copies selected items as newline-separated `open.spotify.com` URLs (or Spotify URIs when modifier flag is passed).
  - `Ctrl/Cmd + X`: copies selected items' URLs and immediately triggers removal (cut).
- **Delete / Backspace**:
  - When focus is inside the tracklist and `selected.length > 0`, calls `onRemove(selected, clearSelected)` (removes from editable playlist or Liked Songs, showing confirmation dialog where configured).
- **A selection with songs that are not loaded yet (gravify's own)**: gravify asks for them at once and never acts on a part.
  - The menu shows the two eyes over its row in the same frame and opens there by itself when all songs are in. Any click, key,
    scroll, change of page or other window forgets it. After 10 seconds, or when Spotify refuses, a message says so.
  - Delete, cut, copy and drag do nothing and say that the songs are still loading. They are not made up for later.
- **Filter-clear scroll-back**:
  - When an active tracklist text filter is cleared to `""`, scrolls back to the lowest index among currently selected items within a **`1000 ms`** window after clearing.
- **Column Header Keyboard, Resizing, and Reordering**:
  - Column resize separator handles (`role="separator"`, `aria-orientation="horizontal"`, `tabIndex={0}`): mouse drag or arrow keys (`ArrowRight` applies `+10px`; `ArrowLeft`, `ArrowUp`, `ArrowDown` apply `-10px`, multiplied by `-1` in RTL) resize adjacent columns subject to column minimum widths, persisted debounced **`200 ms`** under `"column-widths"` (or the Columns V2 width store).
  - Column visibility/order menu (opened by right-clicking the header or clicking the header chevron button): checkboxes toggle column visibility (`autoClose={false}`).
  - When `enableTracklistColumnsV2` (default `false`) is true, middle-slot columns support drag-to-reorder AND keyboard **`Alt + ArrowUp` / `Alt + ArrowDown`** reordering with hidden instructions (`aria-describedby`) and polite `role="status" aria-live="polite" aria-atomic="true"` announcements.
  - Pressing `Escape` or blurring the window while dragging a column header cancels the drag cleanly.

---

## 5. Feature Flags Affecting Track Row & Tracklist

All defaults below come from module `52016`. **The live values for the running account must be read later (`unconfirmed`).**

| Flag name | Module | Client default | Effect |
| --- | --- | --- | --- |
| `enableTracklistColumnsV2` | `52016` | `false` | Enables identity-keyed columns, middle-slot keyboard `Alt+Arrow` reordering, polite live announcements, and V2 column width persistence |
| `enableWrapped2025ListenCount` | `52016` | `false` | Shows listen counts on tracks in Wrapped 2025 Your Top Songs playlists |
| `enableWrapped2026ListenCount` | `52016` | `false` | Shows listen counts on tracks in Wrapped 2026 Your Top Songs playlists |
| `enableYourAllTimeTopSongsStreamCounts` | `52016` | `false` | Shows stream counts in "Your All Time Top Songs" playlist |

### Row audit follow-up

20708 throttles double-hit playback per mounted row, leading edge only,
for 300 ms. 58463 exposes More and contextual hide. The artist and
context notices have an Undo button. 32440 moves focus horizontally
and 46904 resizes neighboring cells by 10 with the keyboard. The
public-row-hover and public-column-menu captures confirm the extra
controls. Autoscroll uses the body of a row or header, outside its links
and buttons. The live representations of locked and explicit-disabled
reasons in HTTP playlist rows are unconfirmed. Never infer that all
unavailable explicit songs are blocked by settings.

The desktop contextual hide operation is a platform call. Module 18163
uses banInPlayContext or unbanInPlayContext and publishes the result to
subscribers. No equivalent HTTP write has been confirmed in this snapshot.
The lab supplies a successful change event to exercise Undo. Runtime
failures restore the previous state.

### Measurements in the recorded lists

Read from the playlist, album, artist and Liked Songs captures at 800x600, 1440x900 and 1920x1080. All values are pixels
at scale 1.

- **Tall row** (56): the number stands 1 px above the middle of the row, everything else on it. The number ends 13 px
  behind the start of the text of its column. Numbers, plays and lengths have figures of one width.
- **Compact row** (32): the text stands 1 px lower than in the middle, the number on it. The explicit and video badges
  follow the title at 8 px instead of standing before the artists.
- **Badges** are 16x16 with a radius of 4, 4 px apart, in rows of both heights. The box is white at 10 %. The letter has
  the color of the text and is 10 px high and 5.7 px wide. The video badge is a frame of 16x14 with a line of 1.5
  (modules `25893`, `7252`, `77146` and `66041`, confirmed in the album, artist, playlist and Liked Songs captures).
- **Play and pause** in place of the number are 16 px boxes with the drawing of the large icon in them, so that the
  triangle is only 10 px wide and 11 px high (modules `46817` and `98370`, confirmed in the public-row-hover and
  song-address captures; pause: `unconfirmed`). They show for the row under the pointer and for the row with the focus.
- **Length**: it ends 29 px before the end of its column. The save button stands in front of it. It stays subdued when
  the row is selected, which the other words do not (public-rows-selected and song-address captures).
- **Row named in the address** (`?highlight=`): it is selected and has the focus, without a ring. The arrow keys bring
  the ring. A row that is in view does not move, seen in the song-address captures. Module `20708` leaves the scrolling
  to the browser's focus, which moves a hidden row to the middle and a cut one to the near edge: `unconfirmed`.
- **Plays** in the popular songs of an artist end 100 px behind the start of their column, however wide it is.
- **Selected rows** are white at 30 %, a row under the pointer at 10 %. Neighbors that are both selected join without
  round corners between them.
- **Titles of the columns**: the lines between them (1x18, white at 30 %) and the arrow that opens the column menu show
  only while the pointer or the focus is in the header. Liked Songs sorts by the newest first without an arrow.
- **Saved mark**: a public list shows the green check in every saved row. An own list and Liked Songs show it only under
  the pointer.

### Date added

Module `71460`, function `formatRelativeDate`, called from `17777`, `75295` and `7773`. Confirmed in the Liked Songs,
playlist and own playlist captures for hours, days, weeks and days of the year. Minutes and seconds are read from code.

- For 30 days the column names the time that has passed in the largest unit that fits: weeks from 7 days, days from 24
  hours, hours from 60 minutes, minutes from 60 seconds, else seconds. Each unit is rounded to whole numbers. The limits
  apply to the rounded value of the next smaller unit. Half a unit is rounded towards the present.
- After 30 days it shows the day, for example `Feb 8, 2026`.
- An entry without a date, or with the first second of 1970, stays empty.

### Column menu

Module `46904`, confirmed in the public-column-menu captures. Heading "Columns", then in this order Album, Date added,
BPM, Key, Waveform, Release date, Duration. BPM, Key and Waveform only appear in lists that can be mixed. A shown column
has a green label and a green filled box with a check at the end of the row, the others a dark box. The menu stays open
after a choice.

gravify shows only the rows that can be chosen: no Release date, because no answer for a list names it, and BPM, Key and
Waveform only in playlists.

### Playing from a row

Modules `58463`, `84850` and `20708` for the double click, `32440`, `72415`, `20708` and `46904` for the keyboard; running
client: `unconfirmed`.

- Two clicks on the row that plays start it from the beginning. Only the button in front of the song pauses it.
- Enter does nothing on a focused row. Controls inside the row keep their own keys.

### Clicks on a column title

Modules `46904`, `80187`, `80282` and `82378`. Up, down and back to the own order were seen in the running client, the
rest is read from code.

- Another column always starts upwards, the date too. The second click runs downwards.
- The third click brings back the own order of the list. A list without one, such as Liked Songs, starts again upwards.
- The title of the column with title and artist has two orders: title up, title down, artist up, artist down, then the
  own order. While it sorts by artist it reads "Artist". In compact rows title and artist are columns of their own.
- "#" and "Plays" do not sort.
- The sort menu is different: it starts dates downwards and a second choice only turns the order around.
