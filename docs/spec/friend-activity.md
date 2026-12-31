# Friend Activity (Listening Activity) Specification

Clean-room specification of the Friend Activity / Listening Activity right-sidebar panel in the official Windows desktop client, derived from `xpui` version `1.3.14.3042`.

**Evidence**. The handler and module descriptions are code observations. Other runtime behavior remains unconfirmed. See [live flags](./live-flags.md) for the configuration sample.

---

## 1. Panel Shell, Entry Point, and Eligibility

Evidence: `58870`, `60386`, `79659`, `65296`, `52016`.

- **Host panel**: Right sidebar panel (`panel: BuddyFeed`, title `"Listening activity"`, `focusTransferId: "BUDDY-FEED"`, `aria-label="Listening activity"`). Opening, closing, width limits, and panel transitions follow [global-shell.md](./global-shell.md).
- **Top-bar toggle button** (`data-testid="friend-activity-button"`, `aria-label="Listening activity"`):
  - Tooltip: `"Listening activity"` when online; `"Not available while you're offline."` when offline (button becomes `disabled`).
  - Active state displays filled friends icon (`textBase`); inactive displays outline icon.
  - Clicking toggles the `BuddyFeed` right panel and moves focus to `"BUDDY-FEED"` when opening.
  - On web (when `buddyFeed.getCapabilities().isSupported` is false), clicking opens a download upsell popover (`"Check what friends are playing with the <OS> app"`).
- **Feature flags**:
  - `enableNewListeningActivity` (default `"control"`, enum `"control" | "context" | "no_context"`, `live: "control"`): Controls the redesigned Listening Activity row layout (`"context"` shows the 3rd context line with `size="xlarge"` and `48px` avatar; `"no_context"` omits the context line with `size="large"` and `42px` avatar; `"control"` renders the legacy layout with `40px` user avatar).
  - `enableAgeAssuranceFriendActivity` (default `false`, `live: false`): Enables age-assurance gating when product state `should-assure-age-social === "1"`.
  - `enableHideListeningActivityFromProfile` (default `false`, `live: true`): Enables hiding/showing an individual friend's activity from user Profile context menus (also requires product state `listening-activity` to be `undefined`, `"true"`, or `"1"`).
  - `listenAlongExperience` (default `"off"`, enum `"off" | "observation-only" | "full"`, `live: "off"`): Enables the Listening Activity slide-up detail sheet and Listen Along / Jam join actions when `"full"` (see [jam.md](./jam.md)).

---

## 2. Data Protocol: HTTP Endpoints, Real-Time Push, and Sorting

Evidence: `63227`, `35814`.

All HTTP calls target `https://spclient.wg.spotify.com/listening-activity/v1` with JSON bodies and no `market` query parameter:

| Operation | Method & Path | Request / Behavior |
| --- | --- | --- |
| Fetch feed | `POST /feed` | Body `{ unused: true, resultLimit: 100 }`. Returns `entities[]` (`userEntity` tagged as `"dm"` source or `followEntity` tagged as `"follow"` source). React Query key `["listening-activity"]`: `staleTime: 0`, `gcTime: 3600000 ms`, `refetchInterval: 86400000 ms`, `refetchOnMount: "always"`, `refetchOnReconnect: true`, `refetchOnWindowFocus: false`. |
| Subscribe to live updates | `POST /subscribe` | Body `{ subscriptions: [{ username, pusher: { connectionId } }] }` for all unique sorted usernames in the feed. Response includes `subscriptionExpirationTimestamp`; automatically schedules re-subscription at **`Math.max(expirationMs - Date.now() - 60000, 60000)`** (1 minute before expiry, minimum `60 s`). |
| Unsubscribe | `POST /unsubscribe` | Same body shape; called when friends drop out of the feed, when the Pusher `connectionId` changes, or on unmount. |
| Fetch audience count | `POST /audience` | Body `{ unused: true }`. The answer is `users[]` with `username`, `restricted` and `source`. Counts non-restricted users, for the audience menu of Settings (the answer is `unconfirmed`: no recording has one) (`staleTime: 600000 ms`, `gcTime: 3600000 ms`). |
| Check hidden state | `POST /hidden/state` | Body `{ username }`. Returns `VISIBLE_CAN_HIDE`, `HIDDEN_CAN_UNHIDE`, `NOT_ELIGIBLE`, or `HIDDEN_STATE_UNSPECIFIED` (`staleTime: 30000 ms`, `gcTime: 600000 ms`). |
| Hide / unhide friend | `PUT /hide` | Body `{ username, hide: boolean }`. Hiding immediately removes the friend from `["listening-activity"]`; unhiding invalidates the feed query. |

- **Real-time push topic**: Subscribes to Dealer topic **`hm://listening-activity/`** (UTF-8 JSON `{ username, activity: { uri, contextUri?, isPlaying, timestamp } }`). Incoming updates are hydrated via Metadata Extensions (`IDENTITY_TRAIT`, `VISUAL_IDENTITY_TRAIT`, and `LIST_METADATA_V2` for playlist contexts) and merged in-place into the feed cache (preserving the existing `listeningActivitySource`).
- **Sorting order**:
  1. Currently playing friends first (`isPlaying === true` ahead of `false`).
  2. Within each group, **most recent `timestamp` descending**.
- **"Now Playing" live threshold**: When `isPlaying` is not explicitly set, a friend is treated as actively playing if **`Date.now() - timestamp < 900000 ms`** (15 minutes).
- **Context link resolution**:
  - Album and Artist contexts navigate directly to their URIs.
  - Playlist contexts navigate only if `capabilities.canView === true`, the playlist is not restricted, and its format is either empty or in the allowlist (`artistsets`, `chart`, `editorial`, `format-shows`, `format-shows-shuffle`, `inspiredby-mix`, `sporty`, `topic-mix`).
  - Otherwise falls back to the track's album URI or renders as non-clickable text.

---

## 3. Panel States (Age-Gated, Empty, Populated)

Evidence: `60386`.

1. **Age Assurance Gate** (`data-testid="buddy-feed-age-assurance"`): Shown when `enableAgeAssuranceFriendActivity` is enabled AND product state `should-assure-age-social === "1"`:
   - Warning icon + `"Check your age to let friends and followers on Spotify see what you’re listening to."`
   - Secondary button `"Confirm your age"` (opens the age verification modal for `resource: "spotify:listening-activity"`).
   - Followed by **3** decorative skeleton placeholder rows (first two with online indicator dots).
2. **Empty State** (`data-testid="buddy-feed-empty-state"`): Shown when not age-gated and `friends.length === 0`:
   - Text `"Let friends and followers on Spotify see what you're listening to."`
   - **3** skeleton placeholder rows (first two with online dots).
   - Text `"Go to Settings > Listening activity and insights, and turn on Listening activity. You can turn this off at any time."`
   - `invertedLight` `"Settings"` button navigating to `/preferences?highlight=publish_listening_activity`.
3. **Populated List**:
   - Optional top **"Start a Jam"** prompt item when eligible and not already in a Jam (dismissible via `localStorage` key `dismissStartJamButtonFromFriendFeed`, showing the `5000 ms` reminder snackbar on dismiss).
   - Rows animate position smoothly with Framer Motion `layout={true}` as live updates reorder friends.
   - **Both** legacy and new layouts cap rendered rows to the first **`100`** items.

---

## 4. Friend Row Rendering, Interactions, and Detail Sheet

Evidence: `60386`, `35814`, `21575`, `82581`.

- **Relative timestamps** (when not live, `21575`): Computes `Date.now() - timestamp` and rounds with `Math.round` into buckets (`short` format in legacy layout, `narrow` format in new layout):
  - `roundedDays >= 7` -> weeks (`time.weeks.{short|narrow}`)
  - `roundedHours >= 24` -> days (`time.days.{short|narrow}`)
  - `roundedMinutes >= 60` -> hours (`time.hours.{short|narrow}`)
  - `roundedMinutes > 0` -> minutes (`time.minutes.{short|narrow}`)
  - `roundedMinutes <= 0` -> `"now"` (`time.now`)

### 4.1 Legacy Layout (`enableNewListeningActivity === "control"`)
- **Avatar (`40 × 40 px`)**: User avatar with online/now-playing badge when live; hovering reveals a Play/Pause overlay button that plays the friend's track (or toggles pause if already playing that track). Right-clicking opens the context's menu (when navigable).
- **Line 1**: Bold clickable display name (navigates to user profile, or opens the Listening Activity detail sheet when `listenAlongExperience === "full"` and track is a `TRACK`; right-click opens User Context Menu) + trailing live equalizer icon or `short` relative timestamp.
- **Line 2**: Track title (links to the **track URI**; draggable; right-click opens Track Context Menu) `" • "` Artist name (links to artist; draggable; right-click opens Artist Context Menu).
- **Line 3 (when context shown)**: Context icon (`16px`) + context name (clickable & draggable with Album/Artist/Playlist context menu when navigable; plain text otherwise).

#### Measures of the legacy row

Read from `60386`, `61034` (picture), `98370` (play), `12534` (icon), `12536` (panel body), `82608` (header), `36985`
(banner) and their styles. Seen in the running client on 29 December 2026 at 1440 px with six rows, one of them playing,
and with the pointer on a row, the picture, the title, the context and the close button. The empty state and the lines
that are too short are `unconfirmed`: the account had neither.

- The body has 16 px of room on all sides. Rows are 24 px apart and have 8 px more room at their end. A row is three
  lines of 17 px with 2 px below each, 57 px together. The playing sign makes the first line 1 px higher, so such a row
  has 58 px. The picture is 40 px, 2 px below the top, and the text begins 12 px
  behind it.
- Line 1: the name, 14 px bold, and at the end the time, 12 px. The name ends 4 px before it. Names, titles, contexts
  and times are white at 70 %. Somebody who listens now has a still icon of three bars, 16 px, in the same ink instead
  of the time, with the tooltip "now". It is neither green nor moving.
- Line 2: title, dot and artist, 12 px. The dot is white and has a hard space on each side. Where the line is too short
  title and artist both shrink, in the ratio of their lengths, and both end with an ellipsis.
- Line 3: the icon of the context has a place of 16 px, and its last 4 px stay empty, which leaves a drawing of 12 px. Then
  the name, 12 px. Album is a disc, artist a person with a microphone, track one note, show and episode a podcast,
  playlist two notes with hollow heads under one level beam.
- Under the pointer a title, an artist or a name turns white and gets a line below it. The third line is one link as wide
  as the row. It gets the line below its text and keeps its ink. The row itself has no ground.
- The badge of somebody who listens now is 8 px, `#2e77d0`, 2 px below the upper edge and at the right edge of the
  picture, with a black line of 1 px around it.
- Under the pointer the picture gets a disc of black at 50 % with an icon of 16 px. It fades in over 200 ms, linear, and
  goes at once, and the badge stays bright above it. Its tooltip is "Play", the artist and the title, or "Pause".
- The banner for a Jam is as wide as the body, `#282828` with corners of 8 px and 16 px of room inside, and has 16 px below it.
  Its close button has only 28.8 px of width left, so the middle of its icon stands 27 px from the right edge of the card.
- Empty: 8 px and 16 px more room, words in 16 px `#ccc`, three places for people of 48 px in `#333` with a badge of 10 px
  on the first two, and beside each three bars of 8 px, 80, 62 and 62 px wide, 4 px apart. Then the other words and the
  button "Settings" in the middle.

### 4.2 New Listening Activity Row Layout (`"context"` or `"no_context"`)
- Uses the interactive Encore list row (`size="xlarge"` when `"context"`, `size="large"` when `"no_context"`):
  - **Leading media**: Combined `24px` rounded album thumbnail + user avatar (`48px` in `"context"`, `42px` in `"no_context"`) with hover Play/Pause overlay.
  - **Line 1**: User name + `narrow` timestamp (hidden while live).
  - **Line 2**: Live animated `12 × 12 px` bitmap equalizer indicator (`21246.J`, `data-testid="new-listening-activity-playing-indicator"`, `aria-label="now"`, turns text `textBrightAccent`; animates continuously while window is focused, or for **`3600 ms`** on track updates while unfocused, and switches to static SVG under reduced motion), track link (navigates to the **album URI**, `aria-label="<trackName>, opens album <albumName>"`) + `" • "` + artist link.
  - **Line 3 (`"context"` variant only)**: `12px` context icon + context name.
  - **Trailing**: `...` Track Context Menu button.
- **Slide-up Detail Sheet** (available in **both** legacy and new layouts when `listenAlongExperience === "full"`, Social Connect `ENABLED`, and track URI is type `TRACK`):
  - Clicking a friend's name opens an in-panel bottom sheet (`Escape` stops propagation and closes when not prevented; backdrop click and `×` close; marks the background list `inert` while open and restores focus on close).
  - Displays friend avatar (`48px`), follow subtitle (`"You follow them"` for `"follow"` entries, else `"Go to profile"`), current track artwork/title/artist/context, optional 30s audio preview button (`"Preview"` / `"Previewing"`, stops on close or handoff), Save/Add to Library toggle, Add to Queue (switches to `"Open queue"` once queued, with a `2000 ms` optimistic reset timer if queue state has not yet updated), Play/Pause button, and—only for `listeningActivitySource === "dm"` entries—Jam / `"Listen along"` / `"Jam with <name>"` / pending-cancel / leave / end / retry actions (see [jam.md](./jam.md)).

### 4.3 Hiding / Showing a Friend's Activity
- Shown in the **Profile** User Context Menu (`showListeningActivityVisibilityAction: true`; not shown in Friend Activity's own row User Context Menu) when `enableHideListeningActivityFromProfile` is enabled, product state `listening-activity` is `undefined` / `"true"` / `"1"`, and the target user's state is `VISIBLE_CAN_HIDE` or `HIDDEN_CAN_UNHIDE` (disabled while offline or request pending).
- On success, shows a **`7000 ms`** snackbar (`"<userName>’s activity is hidden."` or `"<userName>’s activity will be shown in your feed when they’re sharing."`) with an `"Undo"` CTA that reverses the `PUT /hide` mutation and closes the snackbar. Failure shows the generic error toast.

---

## 5. Open / Unconfirmed Points

- Whether the legacy Cosmos/spclient buddy-list endpoint is still used as a fallback if `listening-activity/v1/feed` fails (`running client: unconfirmed`).

## Windows 1.3.14.3042 operator check

The Listening activity toggle moved focus into the aside and returned it on close. The control layout in §4.1 showed 40 px avatars and track links. Hover exposed Play. Context menus on the name, title, artist and album had no Hide activity action. Playback, blur timing and the alternate layouts remain unconfirmed.

## Recorded feed and metadata, 29 December 2026

Modules `63227`, `30108` and `65175` describe the feed, extension kinds and field mappings. The isolated desktop
recording contains a successful feed POST and matching `MetadataService.Observe` bridge messages. In that recording
the item address is `activity.entityUri` and the timestamp is an ISO date with milliseconds. The user and track have
identity (178) and visual identity (179) extensions. Playlist contexts have list metadata (205). The bridge can
deliver a partial update before the names and pictures arrive. The runtime uses one batch for distinct addresses,
with another batch only when more than 100 entities need metadata.

The [HTTP metadata envelope](https://protodoc.io/librespot-org/librespot-java/spotify.extendedmetadata.proto)
and [endpoint](https://github.com/librespot-org/librespot/issues/650) describe the transport used here. The
desktop recording shows the bridge side only. Its native HTTP exchange remains unconfirmed. The offline check
wraps the recorded extension payloads in the HTTP envelope in memory.
