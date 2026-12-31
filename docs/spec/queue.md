# Queue Panel Specification

Clean-room specification of the Spotify Desktop Queue right-sidebar panel (Queue tab, Recently Played tab, Jam queue controls, and Jam Participant List), derived from `xpui` version `1.3.14.3042`.

**Evidence baseline**: Every behavior below is `code: read` and `running client: unconfirmed`. Server-controlled flags list their code defaults; their live values on the running account must be read later.

---

## 1. Panel Shell, Tabs, and Opening/Closing

Evidence: `33069`, `84861`, `66713`.

- **Host panel**: Right sidebar panel (`panel: Queue`, `focusTransferId: "QUEUE-HISTORY-PANEL"`). Opening, closing, width limits, and panel transitions follow [global-shell.md](./global-shell.md).
- **Fixed header**:
  - When `playHistoryApi.getCapabilities().isSupported` is true, displays a 2-tab bar:
    1. **Queue** (default tab)
    2. **Recently played**
  - When Play History capability is unsupported, displays a plain `"Queue"` panel title with no tab bar.
  - When viewing the **Jam Participant List**, replaces the tab bar with a small condensed **"Back to queue"** button with leading chevron that switches back to the Queue tab.
  - Always includes the standard right-panel close (`×`) button.
- **Cinema Mode Queue**: The same Queue list component renders inside Cinema Mode with `spacingVariant="cinema"`.

---

## 2. Queue Tab Structure & Sections

Evidence: `66713`, `9577`, `47651`, `51211`, `52016`.

### 2.1 Empty State
- Rendered when `current`, `queued`, and `nextUp` are all empty (`isEmpty === true`).
- Container-height responsive breakpoint at **`480px`** (`SMALL` `< 480px` vs `MEDIUM` `>= 480px`):
  - Queue icon (`large` when `< 480px`, `xlarge` at `>= 480px`).
  - Title `"Add to your queue"` (`bodyMediumBold` / `titleSmall`), description `"Tap \"Add to queue\" from a track's menu to see it here"` (`bodySmall` / `bodyMedium`).
  - `invertedLight` button `"Find something to play"` (`small` / `medium`) linking to `/search`.

### 2.2 Vertical Section Order & Layout Animations
All sections share a Framer Motion `AnimatePresence mode="popLayout"` container. Individual rows and section headers animate position (`layout="position"`) and opacity (`0 -> 1 -> 0`). Position animations are automatically disabled (`layout={false}`) whenever the Levenshtein edit distance between the previous and next queue snapshots exceeds **`16`** or is greater than or equal to the larger snapshot's total item count, avoiding jank on large context switches.

Section headers (`bodyMediumBold`, `textBase`) truncate cleanly and display a hover tooltip only when overflowing.

1. **Jam Queue Header** (conditional — shown only when an active Jam session exists):
   - Heading: `"<Host>’s Jam"` (`titleSmall`).
   - Action row:
     - **Participant face-pile button**: Displays up to **3** circular avatars (current user first) plus `+<remaining>` overflow count (`bodySmallBold`); clicking switches the panel to the **Jam Participant List**.
     - **Invite button** (shown if user has invite permission): Toggles an inline QR-code invitation card (initially expanded `true`) containing `"Invite friends to your Jam"`, description, close (`×`) button, `invertedLight` **"Copy link"** button, and a **`100 × 100 px`** QR code.
     - **End** button (if session owner; opens End Session confirmation modal) OR **Leave Jam** button (if guest; opens Leave Session confirmation modal).
   - **Listen-Along Upgrade Request Banner** (for listen-along guests when Social Connect is enabled AND `listenAlongExperience` is `"full"`):
     - Initial state: Tinted medium row with positive icon, `"Want to pick what plays next?"`, and trailing chevron. Clicking refreshes stale approval errors if needed and opens the upgrade request dialog (paused or request-queue variant, with Leave option).
     - Pending state: Shows spinner, `"Waiting on host…"` (announced via `role="status"`), and a negative condensed **"Cancel"** button calling `cancelApprovalRequest` (displays generic error snackbar on failure). Restores focus to the banner when the dialog closes or request cancels.
   - **Host controls** (shown if user has host control permissions):
     - Toggle **"Let others change what's playing"** (`id="queueOnlyMode"`, inverted against `session.queueOnlyMode`).
     - Toggle **"Let others change the volume"** (`id="participantVolumeControl"`, hidden when `participantVolumeControl === "UNAVAILABLE"`).
2. **Autoplay Recommendations Disclosure** (conditional): The code path checks `current.provider === "autoplay"`. No matching disclosure text was found during the observed handoff. Visibility remains unconfirmed.
3. **Now playing**: Single row for the active item (`current`).
4. **Start a Jam Banner** (conditional): Shown between *Now playing* and *Next in queue* when NOT in an active Jam AND online AND signed in (not anonymous) AND Social Connect is enabled AND user is Premium. Dismissible (persisted in `localStorage` under `dismissStartJamButtonFromQueue`).
5. **Next in queue** (shown when `queued.length > 0`):
   - Lists all manually queued items (`queued`).
   - Trailing small condensed **"Clear queue"** button: opens a confirmation modal (`"Clear queue?"`, `"You can't undo this."`, negative **"Clear"** button, **"Cancel"** button). Confirming calls `playerApi.clearQueue()`.
6. **Next from: `<Context>` / Next up** (shown when `nextUp.length > 0`):
   - Header displays `"Next from: "` followed by a clickable link to the context URI when `description` and `uri` exist AND neither `current` nor `nextUp[0]` has `provider === "autoplay"`; otherwise displays plain `"Next up"`.
   - Lists upcoming context items (`nextUp`).

- **Mixed-media type labels**: Whenever the combined queue (`current`, `queued`, `nextUp`) contains more than 1 distinct entity type (e.g., tracks and episodes), every row displays its entity type label.
- **Queued-by attribution (Jam)**: When a Jam session is active, batch-fetches unique `metadata.queued_by` usernames via GraphQL `decorateQueuedByUsers` (`staleTime: 1800000 ms`, `gcTime: 3600000 ms`, keeping previous placeholder data) and shows the queuing member's avatar/indicator on the trailing side of each row.

---

## 3. Queue Row Rendering, Interactions, Drag-and-Drop, and Keyboard Controls

Evidence: `80556`, `64330`, `98455`, `59135`, `1130`, `72685`, `18480`, `52016`.

- **Supported row types**: Tracks (including Local Tracks and Kallax), Podcast Episodes, Podcast Chapters, Audiobook Chapters, and Ads. Unknown types with a track URI render as track rows; other unknown types render nothing.
  - When `enableQueueTraitsListRow` (default `false`) is true, all rows except Ads, Unknown types, and Local Tracks use the trait-backed list row (supporting video artwork), wrapped in Suspense with an `aria-busy="true"` loading skeleton row.
- **Row visuals & states**:
  - `48 × 48 px` artwork (`ROUNDED_CORNERS`, or `CIRCLE` for artists/users) with fade-in and a transparent hover Play/Pause overlay button (omitted when unplayable).
  - Single-line truncated title (`lineClamp: 1`, `dir="auto"`) with a hover tooltip (`showDelay: 1000 ms`). Active/playing row title turns green (`textBrightAccent`) in the Queue tab (`showActiveHighlight: true`).
  - Hover background: `backgroundHighlight` (`hoverAnimationDuration: 0ms`). Selected rows render with tinted variant and joined borders for consecutive selected rows.
  - Unplayable rows set `aria-disabled="true"`.
- **Pointer interactions**:
  - **Single click**: Selects the row in the multi-select grid (`Ctrl/Cmd+Click` toggles, `Shift+Click` selects range). Clicking an artist name link navigates to `/artist/:id` (`stopPropagation: true`); middle-clicking an artist link follows standard link behavior; right-clicking an artist name opens the Artist Context Menu.
  - **Double click**: Starts playback / jumps to that item in the queue (if the primary artist is banned, triggers the artist-ban undo prompt instead).
  - **Hover play/pause button**: Toggles play/pause for the active row or starts playback for another row.
  - **Right-click or `...` button**: Opens the item's context menu (Track menu with queue section context so **"Remove from queue"** appears for queued items and `canBan: false`; Local Track menu for local files; Episode/Chapter menus for podcasts/audiobooks).
- **Keyboard navigation & shortcuts**:
  - ARIA treegrid (`aria-colcount: 3`) with Up/Down/Left/Right arrow navigation.
  - **`Enter`** on a focused row wrapper: Plays / jumps to that item.
  - **`Delete` or `Backspace`** (non-repeating, Queue tab only): Calls `playerApi.removeFromQueue(selectedItems)` for all selected rows.
  - **`Escape`** (non-repeating): Clears the current selection (ignored while an active filter query is present).
- **Drag-and-Drop**:
  - Accepted MIME types: `TRACKS`, `LOCAL_TRACKS`, `EPISODES`, `CHAPTERS`, `ALBUMS`.
  - A drop-indicator line renders above (`BEFORE`) or below (`AFTER`) the hovered row depending on drop half.
  - **Reordering within Queue**: Dragging one or more selected items from `NextInQueue` or `NextUp` onto another row in `NextInQueue` or `NextUp` calls `playerApi.reorderQueue(itemsByUid, { before } | { after })`.
  - **Dragging from `NowPlaying`**: Dropping onto `NextInQueue` or `NextUp` does not reorder; it inserts a copy via `playerApi.insertIntoQueue(itemsByUri, { before } | { after })`.
  - **External drops**:
    - Dropping an **Album** resolves all of its track URIs first.
    - Dropping onto **`NowPlaying`** calls `playerApi.addToQueue(items)`.
    - Dropping onto **`NextInQueue`** or **`NextUp`** calls `playerApi.insertIntoQueue(items, { before } | { after })` at the exact drop position.

---

## 4. Recently Played Tab (`HISTORY`)

Evidence: `33069`, `98455`, `80556`, `64330`, `52016`.

- **Data source**: Queries `playHistoryApi.getContents()` (`gcTime: 300000 ms`, `staleTime: 0`) and subscribes to live `UPDATE` events to update React Query cache `["play-history-contents"]` immediately as playback advances.
- **Loading state**: Renders blank (`null`) while loading.
- **Empty state**: Displays `xxxlarge` history icon, `"See what you've listened to"` (`titleMedium`), and `"Your listening history will appear here"`.
- **List layout**:
  - When `enableQueueTraitsListRow` (default `false`) is true, renders a **virtualized** list (`estimatedHeight: 64px`, `nrInitialInView: 20`, `nrRowsOverscan: 10`) using trait-backed rows for eligible items (with Suspense skeleton fallback).
  - Otherwise renders a non-virtualized 3-column ARIA grid.
- **Row behavior**: Double-clicking or clicking play starts playback as a single-item context (`featureIdentifier: "history"`). Active green title highlight is not applied (`showActiveHighlight` defaults to `false`), and `Delete`/`Backspace` removal is not bound.

---

## 5. Jam Participant List View (`PARTICIPANT_LIST`)

Evidence: `33069`, `35814`.

- **Auto-exit**: If the Jam session ends or becomes unavailable while this view is open, automatically switches `currentQueueView` back to `QUEUE`.
- **Header & actions**:
  - Title `"In this Jam"` (`titleSmall`).
  - Subtitle: `"Listen together in real time, from anywhere."` for listen-along listeners when listen-along members exist; otherwise `"Listen and add songs together in real time, from anywhere."`.
  - **"Invite"** button (when user has invite permission): copies the session short invite link.
- **Section layout**:
  - When listen-along is enabled AND at least one listen-along listener is present, splits into two titled sections:
    1. **"Participants"** (host pinned first, then other named participants, followed by anonymous guest count if `> 0`).
    2. **"Listening along (`<count>`)"**: Includes a small info icon button for the host that opens the **Listen-Along Info Modal** (adapts title for 1 named listener vs multiple listeners, displays `"Got it"` primary button, and when host has host-control permission shows a tertiary **"Manage access"** button navigating to `/preferences?highlight=publish_listening_activity`).
  - Otherwise renders a single flat list of participants (plus anonymous count if applicable).
- **Member rows**:
  - `48px` circular avatar (`42px` with a small listen-along badge overlay for listen-along members), single-line truncated display name (`"Guest"` for anonymous users), and role subtitle (`"Host"`, `"Listening along"`, or `"Guest"`).
  - Named members: click navigates to `/user/:username`; right-click opens the User Context Menu. Anonymous members are non-clickable and have no context menu.
  - When the current user has permission to kick a member, shows a trailing small **"Remove"** button that opens the remove-participant confirmation modal.
- **Remove all guests**: Small `invertedLight` **"Remove all guests"** button shown when the user has kick-all permission and `sessionMembers.length > 1`; calls `kickAllParticipants(sessionId)`.
- **Footer notice**: Subdued `marginal` text `"People in the Jam can see your username and profile picture."`.

---

## 6. Unresolved Server Flags Summary

Defaults read from `52016`; live values on the running account must be read later (`running client: unconfirmed`):
- `enableQueueTraitsListRow` (default `false`): Enables trait-backed video-capable rows in Queue and virtualization in Recently Played.
- `listenAlongExperience` (default `"off"`; `"full"` enables the Listen-Along upgrade request banner in the Jam Queue Header).

## Paused queue check, Windows 1.3.14.3042

In the Queue panel (§2.2), a manually added song between two episodes made all three type labels visible. Clear queue showed the warning and both buttons described above. Confirming removed just the manual section.

For the §3 drop handlers, synthetic HTML5 drag events with a shared DataTransfer swapped two manual songs. Dropping a 20-track album on Now playing appended its tracks. Dropping it after the first manual song inserted all 20 in order before the second song. Two accepted drops of the current paused episode into the manual section added no copy. The insert-copy path remains unconfirmed for physical drags.

## Playing queue check on Windows 1.3.14.3042

The §2 header switched to Next up while the last album song was still current and the first recommendation was next. It stayed Next up after the handoff. The first recommended song became current and 49 remained. See [engine.md](./engine.md) for manual queue retention and repeat behavior.

## Windows 1.3.14.3042 keyboard and drag follow-up

A synthetic track drag over the player Queue button was accepted. The panel was closed at 240 ms and open by 1340 ms. Drop appended one song. With two manual songs selected, each inner row had a white 10% background. The first row had 6 px top corners and square bottom corners. The second had the reverse. Escape cleared both backgrounds and restored 6 px corners on all sides.

Dropping a paused current song below the first manual entry produced no copy even though both dragover and drop were accepted. This reproduces the earlier result with an episode. Physical input remains unconfirmed.

## Measured panel, 29 December 2026

Module `55033` and the row module `72814`. Confirmed in `queue/user-songs`, `queue/default`, `lyrics/synced`,
`panels/queue-with-entries` and `panels/paired`.

- The panel has square corners. The devices panel too (`panels/devices`). Now Playing and friends' activity are rounded.
- A title that is too long breaks at a word and then ends with an ellipsis, as a line clamp does.
- The line below the title starts with the explicit badge, then, for a song with a music video, the framed triangle,
  "Music video" and a dot, then the artists. The official client decides this by the formats of the song. We use the
  number of music videos the service sends with the song. That both always agree is `unconfirmed`.
- The Jam card ends 24 px before the right edge. Its text is subdued.
