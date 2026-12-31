# Dialogs, Feedback, Tooltips, and Banners Specification

Clean-room specification of modal dialogs, confirmation prompts, snackbars/toasts, tooltips, banners, and focus trapping in the official Windows desktop client, derived from `xpui` version `1.3.14.3042`.

**Evidence**. The handler and module descriptions are code observations. Other runtime behavior remains unconfirmed. See [live flags](./live-flags.md) for the configuration sample.

---

## 1. Modal Primitives, Focus Trapping, and Dismissal

Evidence: `574`, `811`, `46205`, `8776`, `52440`, `xpui-snapshot.css`.

The client uses two shared modal containers plus a standardized confirmation dialog:

### 1.1 `react-modal` Container
- **Overlay**: Full-viewport backdrop (`position: absolute; inset: 0`), `background-color: #000000b3` (70% black; confirmation dialogs override this to `#00000080`, 50% black). Content box disables window dragging on desktop (`-webkit-app-region: no-drag`).
- **Animation**: When `animated` is true and reduced motion is **off**:
  - Overlay fades `opacity: 0 -> 1 -> 0` over **`300 ms linear`**.
  - Dialog box animates `opacity 300 ms linear` and `transform 300 ms ease-out` from `translateY(-25%)` to `translateY(0)` (and back on close), with `closeTimeoutMS: 300`.
  - When reduced motion is **on**, animations are stripped and `closeTimeoutMS` becomes `0`.
- **Focus & Scroll**: `shouldFocusAfterRender: true`, `preventScroll: true`, `ariaHideApp: false`; adds body lock class while open.
- **Escape key**: Intercepts `Escape`, calls `stopPropagation()` so global shortcuts do not also fire, and triggers `onRequestClose` when `shouldCloseOnEsc` is true.

### 1.2 Native `<dialog>` Container
- Calls `HTMLDialogElement.showModal()`, leveraging the browser top-layer modal stack and built-in focus trapping (all background content becomes inert).
- Captures `document.activeElement` before opening and restores focus via `previousElement.focus({ preventScroll: true })` on close or unmount (via the shared restore-focus hook `95163` when `unmountWhenClose: true` [default], or an internal ref when `unmountWhenClose: false`).
- **Backdrop click**: When `shouldCloseOnBackdropClick` is true (default), checks `pointerdown` coordinates against `dialog.getBoundingClientRect()` (ignoring clicks inside the box or on child `<dialog>` elements) and closes (`returnValue = "BACKDROP_CLICK_CLOSE"`) when outside.
- **Escape key**: Always calls `stopPropagation()` in `onKeyDown` (preventing global shortcuts from firing); calls `preventDefault()` when `shouldCloseOnEsc` is `false`. When `shouldCloseOnEsc` is `true` (default), native `cancel` sets `returnValue = "ESCAPE_CLOSE"` and runs optional `onCancel` override.

### 1.3 Standard Confirmation Dialog
- Built on the `react-modal` container with `animated: true`, `shouldCloseOnEsc: true`, `shouldCloseOnOverlayClick: true`, and `encore-light-theme` (white background, dark text).
- **Dimensions**: Default `width: 420px`, `padding: 32px`, `gap: 8px`, `border-radius: 8px`.
- **Structure**: `h2` title (`titleSmall`), optional body (`bodySmall`), optional assertive alert text (`role="alert"`, `aria-live="assertive"`, `textNegative`), and bottom action row with optional condensed Cancel button and primary Confirm button (supporting `colorSet="negative"` or `"brightAccent"`).
- **Initial focus**: Focuses the **Confirm** button by default (`initialFocus: "confirm"`), or the **Cancel** button when explicitly configured (`initialFocus: "cancel"`, e.g. Jam switch / pending request dialogs).

---

## 2. Core Application Dialogs

Evidence: `97471`, `90572`, `31466`, `35975`, `83413`, `42054`, `9412`, `58870`, `52016`.

### 2.1 Create & Rename
- **Create Playlist / Create Folder**: Triggered from the `+` Create menu or context menus; creates the entity immediately with default name (`"My Playlist #N"` / `"New Folder"`) without an intermediate creation modal.
- **Rename Folder Modal** (native `<dialog>`, `data-testid="playlist-edit-details-modal"`):
  - Title `"Rename"`; text input auto-selects existing name on mount; max **`100`** grapheme characters; live character counter appears at `>= 90` characters.
  - Empty/whitespace-only input disables `"Save"` (`invertedLight`) and shows error `"Folder name is required"`. `Enter` submits.

### 2.2 Edit Playlist Details Modal & Unsaved Changes
- Built on the `react-modal` container; title `"Edit details"`.
- **Fields & Limits**:
  - **Name**: Required (`Enter` submits; auto-selects when opened targeting the title); max **`100`** graphemes with live counter appearing at **`>= 90`**; missing name displays `"Playlist name is required."` (empty string in edit mode, whitespace-trimmed in creation mode).
  - **Description**: Optional; max **`300`** graphemes with live counter appearing at **`>= 280`**; rejects `<b`/`<i` tags (`"HTML isn't supported in playlist description."`) and strips control/newline characters (`"Line breaks aren't supported in the description."`).
  - **Cover image**: Accepts **JPG or PNG** only; max file size **`10 MB`** (`"Image too large. Please select an image below 10MB."`); minimum dimensions **`300 × 300 px`** (`"Image too small. Images must be at least 300x300."`); maximum dimensions **`10000 × 10000 px`** (`"Image too big. Size must be less than 10000 by 10000 pixels."`); unsupported MIME shows `"The file you selected isn't supported. Please choose a JPG or PNG file instead."`. Menu on cover allows choosing photo or removing photo (`imageToken: null`).
  - **Privacy toggle** (when `canEditPrivacy` is true): Toggles `"Make private"` / `"Make public"`. Saving a change from public to private opens a nested Confirmation Dialog (`"Make '<playlistName>' private?"` / `"Make private"` / `"Cancel"`) before persisting.
  - **Offline warning**: If offline, shows inline info banner `"No internet connection found. Changes to description and image will not be saved."` (Save remains clickable in normal edit mode, disabled while offline in creation mode).
- **Unsaved Changes Warning (Edit Details)**:
  - Attempting to close via `×`, `Escape`, or backdrop click while name, description, or cover image has unsaved edits does **not** open a second modal; on the **first** close attempt, it blocks closing and displays an inline warning banner `"Press save to keep changes you've made."` (`hasWarnedAboutUnsavedChanges: true`). A **second** close attempt closes and discards changes.
  - While an upload or save is processing in customized edit-details mode, `shouldCloseOnEsc` and `shouldCloseOnOverlayClick` are temporarily disabled.
- **Discard Changes Confirmation Dialogs (Other Editors)**:
  - Playlist Mixing editor, Contribution Note editor, Taste Profile ("Tell us more"), and Prompted Playlists use a standard Confirmation Dialog:
    - Title: `"Discard changes?"` (or `"Discard this prompt?"` for Prompted Playlists).
    - Body: `"If you go back now, you'll lose your changes."` (or `"If you turn Mix off now, you'll lose your changes."` / `"Any changes you've made won't be saved."`).
    - Buttons: `"Discard"` and `"Keep editing"` (or `"Cancel"`).

### 2.3 Delete, Remove, and Storage Confirmation Dialogs
All destructive confirmations use the standard Confirmation Dialog (or light-theme native `<dialog>` for storage):
- **Delete Playlist**: Title `"Delete from Your Library?"`, HTML description `"This will delete <b><name></b> from <b>Your Library.</b>"` (playlist name HTML-escaped), negative `"Delete"` / `"Cancel"`. If currently viewing that playlist, navigates to `/` (`replace: true`).
- **Delete Folder**: Title `"Do you really want to delete this folder and all playlists inside?"`, negative `"Delete"` / `"Cancel"`. If viewing that folder, navigates to `/` (`replace: true`).
- **Remove from Your Library** (multi-item or single entity): Title `"Remove from Your Library?"`, entity-specific description (playlist / show / audiobook / generic, or blank for multi-select), negative `"Remove"` / `"Cancel"`.
- **Clear Queue**: Title `"Clear queue?"`, description `"You can't undo this."`, negative `"Clear"` / `"Cancel"`. See [queue.md](./queue.md).
- **Clear Recent Searches**: Title `"Are you sure?"`, description `"This will clear all recent searches."`, `"Clear"` / `"Cancel"`.
- **Remove All Downloads** (Settings): Title `"Remove downloads?"`, body `"You'll no longer have access to downloaded content on this device."`, `"Remove"` / `"Cancel"`. Success toast: `"All downloads have been removed"`. On error, stays open and swaps content to generic error with `"Close"` and `"Help"`.
- **Clear Cache** (Settings): Title `"Clear cache?"`, body `"Any temporary files that Spotify has saved to this device will be removed. Your downloads won't be affected."`, `"Clear cache"` / `"Cancel"`. Success toast: `"Your cache has been cleared"`.
- **Block User** (native `<dialog>`, animated): Title `"Block <name>?"`, description `"<name> will no longer be able to see your profile, follow you, or see your listening activity."`, `"Block"` / `"Cancel"`. On confirm, shows snackbar `"You have blocked this account."`.

### 2.4 Share & Embed Dialogs
- Most share actions in context menus copy a link directly to the clipboard with a toast (see [context-menus.md](./context-menus.md)).
- **Share Destination Dialog** (gated by `enableShareDialog`; default `"Control"`, **live: `"Control"` — switched off on this account**): Lists supported external share destinations: `"WhatsApp"`, `"X"`, `"Facebook"`, `"Telegram"`, `"Reddit"`, `"Gmail"`, `"Embed"` / `"Embed code"`, and `"More..."` (native share).
- **Embed Code Generator Modal** (handler in `97471`, captures at 800×600, 1440×900 and 1920×1080):
  - 664 px wide on #181818. Its height is 287 px plus the preview, which is 352 px or the window height minus 402 px,
    whichever is less. The section with the code keeps its room below the dialog while it is hidden, and both are
    centered together, so the dialog stands higher than the middle and may reach past the top of a low window.
  - **Color**: two round 24 px swatches, the color of the entity (white until it is known) and #282828. The chosen one has
    a white line. The dark one adds `theme=0` to the address.
  - **Size**: `"Normal (352px)"` or `"Compact (152px)"`; for video podcasts 351 and 279 px, whose width is fixed at 624
    and 496 px. The width field takes 280 to 600 with `px`, any other number is a percentage from 40 to 100, anything else
    becomes `100%`. It is corrected on Enter and when the field loses focus. Both controls stand on #1f1f1f with subdued
    text. The question mark in the field explains what 100% means.
  - **Start at** exists for episodes and shows. Until it is checked its time is dimmed and cannot be edited. It starts at
    the present position when that episode is playing, else at 0. It reads `m:ss`, `h:mm:ss` or seconds and adds `t`.
  - **Preview**: the web player in a frame, centered in its area. When the area is lower than the frame it scrolls with the
    bar Chromium draws, 15 px wide with arrows. Three white dots stand on #181818 until it is loaded.
  - Below it 12.8 px text in #7f7f7f with two bold white links, to the developer terms and the platform rules.
  - **Show code** slides a #121212 section out from under the dialog in 700 ms (`cubic-bezier(.16,1,.3,1)`) and back in
    500 ms (`cubic-bezier(.4,0,1,1)`). The code is white monospace text of 16 px on white at 10%.
  - **Copy** puts the code on the clipboard and reads `"Copied!"` for 5 s. The dialog stays open.
  - The address is `https://open.spotify.com/embed/<kind>/<id>` with `utm_source=generator`; the official client also adds
    a share id `si`. Where that id comes from is `unconfirmed`, and gravify leaves it out.
  - gravify has no web view. It paints the preview from the name, artists, cover and color it knows, after the two captures
    of a song at 352 px. The logo is left out. The looks of the 152 px player and of albums, playlists, artists and podcasts
    were not captured and are `unconfirmed`: gravify shows cover, name and byline without a list.

### 2.5 Song Credits Modal
- Native `<dialog>` (`unmountWhenClose: false`), auto-closes whenever the app route changes.
- **Header**: `"Credits"` (`h1`, `titleSmall`), track title (`h2`, `bodyMediumBold`), and small close (`×`) button.
- **Body** (scrollable):
  - Optional AI disclosure contextual banner (`data-testid="ai-disclosure-banner"`).
  - Contributors grouped by role group in the order of the answer (`82065`, `59077`). Within a group a name appears once with
    its roles joined by a dot; each word of a role starts with a capital letter. Only the artists of the song are linked, and
    only in the first group. Their rows show `"Follow"`, open the artist and close the dialog. A contributor with a web
    address opens it instead; gravify does not know these addresses yet.
  - Measured at 1440×900: the first heading 25 px below the line, rows of 60 px from 40 px below a heading, 24 px between
    groups. No shadow lies over the list.
  - `"Sources"` row listing credited source names joined by the locale list separator.
  - External link button `"Report error"` -> `https://support.spotify.com/artists/article/song-credits/`.

### 2.6 Sleep Timer (Submenu & Popover)
- **Gating**: Requires BOTH feature flag `enableSleepTimer` (default `false`; **live: `true` — enabled on this account**) AND `playerApi.getCapabilities().canUseSleepTimer === true`.
- **Options in exact order**:
  1. `"5 minutes"`
  2. `"10 minutes"`
  3. `"15 minutes"`
  4. `"30 minutes"`
  5. `"45 minutes"`
  6. `"1 hour"`
  7. Context-dependent end-of-item option: `"End of track"` (tracks/default — hardcoded in the track context-menu submenu `31466`), `"End of episode"` (podcast episodes in Talk/Podcast player bar popover), or `"End of chapter"` (audiobooks/chapters).
  8. `"Turn off timer"` — appended **only when a sleep timer is currently active** (`sleepTimer.type !== NONE`).
- **Action & Restrictions**: Each option checks `playerState.restrictions` (`disallowSleepTimerDurationReasons`, `disallowSleepTimerEndOfTrackReasons`, `disallowSleepTimerClearReasons`) and disables disallowed options (if every option is disallowed, the submenu trigger itself is disabled). Selecting an option calls `playerApi.setSleepTimer(option)`; setting any non-Off timer enqueues toast `"OK, your sleep timer is set."`. Active popover title shows `"Sleep timer - <time> left"`.

### 2.7 Report Content / Abuse
- Reporting a track, playlist, artist, profile, or contribution note does **not** use a local form modal for general abuse; it calls `reportAbuseApi.getReportURL(uri, ...)` and opens Spotify's web reporting portal via `openURLWithSessionTransfer(url)` (disabled while offline).
- Exception: Concert event pages include an in-app `"Flag issue"` modal (`"Lineup"`, `"Event"`, `"Sold out"`) for reporting event metadata inaccuracies.

### 2.8 Sign Out
- Clicking `"Log out"` (`data-testid="user-widget-dropdown-logout"`) in the top-bar account menu has **no confirmation dialog** on desktop. It logs the interaction, flushes pending telemetry (`finalFlush()`), and calls `authorizationApi.logout()` immediately.

### 2.9 Age Assurance / Age Gate Dialogs
- **Blocking Account Modal** (when account fails age check or awaits ID verification):
  - Rendered via `react-modal` with **`shouldCloseOnEsc: false`** and **`shouldCloseOnOverlayClick: false`** (non-dismissible) plus a focus trap (`allowOutsideClick: true`), QR code (`"Scan this code with your camera or a QR scanner app."`), and a `"Log out"` action.
  - Initial block title: `"Your Spotify account is blocked."` (or `"Confirm your age with ID"` for reactivation), with deactivation countdown (`"{0} day"` / `"{0} days"` / `"less than a day"` / no timestamp).
  - Local flow variant also offers `"Ask a parent or guardian for permission"`, `"Confirm age with ID"`, `"Confirm age with phone"`, and `"Log out"`.
- **Content Age Verification Modal**: Triggered when opening age-restricted content (`verifyAgeModal`) or reading/adding comments (`"We need to check your age before you can read or add comments."`) or enabling Friend Activity (`"Check your age to let friends and followers on Spotify see what you’re listening to."`).

### 2.10 Explicit Content & Playback Restriction Dialogs
- **Explicit Content Dialog**: Standard Confirmation Dialog triggered when trying to play explicit content while explicit playback is disabled:
  - Title: `"This contains explicit content"`
  - Description: `"To play it, go to Settings and allow explicit content."`
  - Buttons: `"Go to Settings"` (navigates to `/preferences` and closes dialog) and `"Not now"`.
  - Toast fallback when filtered during playback: `"Spotify can't play this right now because it contains explicit content."`.
- **Cannot Switch to Video Modal**: Width `minWidth: 420px, maxWidth: 600px`; title `"We can't switch to video"`, reason-specific body (family manager restriction, all other videos off, or music videos off), single dismiss button.
- **Smart Shuffle Introduction Modal**: One-time informational modal (`"Introducing Smart Shuffle"`, `"Got it"`).
- **In-App Messaging (IAM) Modal**: Flag-gated server-driven modal (`shouldCloseOnEsc: true`, `shouldCloseOnOverlayClick: false`) hosting sandboxed IAM HTML content.

---

## 3. Toasts / Snackbars

Evidence: `92611`, `19065`, `95703`, `7631`, `97471`, `58870`, `76924`, `35814`.

- **Provider & Stacking**: Notistack `SnackbarProvider` anchored at **`bottom` / `center`**.
  - **`maxSnack: 3`**: At most **3** snackbars are visible simultaneously; additional snackbars queue or evict the oldest.
  - **`preventDuplicate: true`**: Duplicate messages with the same text/identifier are suppressed while already shown.
  - **`disableWindowBlurListener: true`**: Auto-hide timers continue running even if the desktop window loses focus.
- **Durations**:
  - **Default (informational toasts, no action button)**: **`5000 ms`**.
  - **Action / Undo / CTA toasts** (e.g. Jam join `"Manage"`, Jam accepted `"Go to Jam"`, system audio output changed `"Change"`, concert not-interested `"Undo"`, hide friend listening activity `"Undo"`, playlist/recommendation undo toasts): **`7000 ms`**.
- **Transitions & Dismissal**:
  - Opacity fade (`0 -> 1 -> 0`) using Notistack's default transition timeouts: **`225 ms` enter** and **`195 ms` exit** (`cubic-bezier(0.4, 0, 0.2, 1)`).
  - Every snackbar wrapper has `role="alert"`, `aria-live="polite"`, and **clicking anywhere on the snackbar dismisses it immediately**.
  - Clicking an inline CTA / Undo button executes the callback and calls `closeSnackbar(key)` explicitly.

---

## 4. Tooltips

Evidence: `66144`, `77592`, `80916`, `queue.md`.

- **Default Hover-or-Focus Tooltip**:
  - Trigger: **`hover-or-focus`** (`interactive: false`, `role="tooltip"`, `data-testid="hover-or-focus-tooltip"`). Focus triggers open the tooltip **only** when `document.documentElement` does not carry class `no-focus-outline` (i.e., keyboard focus, not mouse click focus).
  - Default show delay: **`200 ms`** (`showDelay = 200`). Specific surfaces override this (for example, truncated Queue row titles use **`1000 ms`**). Non-interactive tooltips close immediately on mouse/focus leave; interactive hover popovers (`interactive: true`) delay closing by **`100 ms`**.
  - Default placement: **`"top"`** (base Popper wrapper defaults to `"top-start"` when used directly without the tooltip helper).
  - Coordinates are rounded to physical device pixels (`Math.round(coord * devicePixelRatio) / devicePixelRatio`).
  - **Auto-close on click**: Once visible, attaches a one-shot `click` listener on the trigger element so clicking a button immediately hides its tooltip.
  - For Popper menus that opt into `blockDismissClickPropagation={true}` (default `false`), clicking outside `[data-tippy-root]` with the primary mouse button intercepts the pointer/mouse/click sequence and closes the topmost open popover/menu.

---

## 5. Banners

Evidence: `49914`, `58870`, `97471`.

- **Shared Encore Banner primitive**: Supports `colorSet` (`negative`, `warning`, `positive`, `announcement`, or default info) with corresponding leading `small` icon and accessible prefix (`"Error:"`, `"Warning:"`, `"Success:"`, `"Announcement:"`, `"Info:"`), `size` (`"medium"` default or `"small"`), optional `align="center"`, message slot, and optional condensed tertiary `×` close button (`aria-label="Close"`).
- **Contextual Banners**:
  - AI disclosure banner in Song Credits (`contextual: true`, `size: "small"`).
  - Edit Details inline validation/offline/unsaved-changes banner.
  - Queue Start-a-Jam and Listen-Along upgrade banners (see [queue.md](./queue.md) and [jam.md](./jam.md)).
- **Desktop Update Indicator**: Appears in the top-bar user widget (`data-testid="user-widget-update-available"`) rather than a full-width persistent banner (see [window-and-native.md](./window-and-native.md)).
- **Offline / No Connection Feedback**: Handled via the offline indicator/toast (`offline.feedback-text`) and full-page offline error views rather than a dismissible Encore banner (see [window-and-native.md](./window-and-native.md)).

---

## 6. Open / Unconfirmed Points

- Whether Sleep Timer (`enableSleepTimer` is confirmed `true` in `live-flags.md`) also appears as a standalone Now Playing Bar button in Talk/Podcast mode in addition to the track context-menu submenu.
- Whether any native Windows OS dialogs (file picker for playlist cover upload, native crash dialog) trap focus differently from the XPUI `<dialog>` / `react-modal` wrappers.
- Exact visual styling and padding of the Embed Code generator modal (lazy chunk).
- The looks of the delete dialogs and of the open sort menu of a track list: neither was captured.

## 7. Desktop measurements

Evidence from the Edit details, song credits and shortcuts handlers in sections 1–2 and
the snackbar provider in section 3. Checked against the isolated desktop captures at
800×600, 1440×900 and 1920×1080 at 100% scale. Only the listed layouts are confirmed.

- The playlist editor is centered, 524×384 px with a #282828 surface and 8 px corners.
  The name field is 280×40 at (220, 77) within the dialog. The description is
  280×124 at (220, 133). Save is 100×48 at (400, 265). The inline error layout is unconfirmed.
- The credits heading starts 24 px inside a 440 px wide #121212 dialog. The song
  title starts 57 px below the top. The header ends at 103 px. The observed height
  was 542 px, with a scrolling list. Different amounts of content are unconfirmed.
- Keyboard shortcuts (handlers 48429 and 49552) uses a centered 500 px wide #1f1f1f
  dialog, 80% of the viewport height, with a 123 px header and 48 px shortcut rows.
- The white snackbar surface is 48 px high and ends 108 px above the viewport bottom, with a shadow
  4 px below it (12 px soft, 30 % black). Seen in the three captures of `queue/user-songs`, where a real
  message is open. The captures of `toasts/` were made with a message that was wrapped twice, so their second
  surface and their place 12 px higher are not what the client shows. Several messages stand 12 px apart
  (`19065`). A message is at most 450 px wide (`36150`) and goes on in a second line, which is read only.
  The message is regular 16 px black text.
  Action text is bold 14 px #107434, 8 px after the message. The provider's opening
  transition is 225 ms and the captured exit transition is 195 ms, both with the
  curve from section 3.

### Edit details, measured 29 December 2026

From the captures of `dialogs/edit-details` at three sizes and the handlers of §2.2:

- Opened from the title the name is selected. Opened from the menu nothing is focused (confirmed by the capture, where no
  field has a focus line).
- A field has #333333 and a 1 px #535353 line while it is edited, and its label stands on the upper edge. Placeholder text is
  #757575. The counter is a #2e77d0 pill of 73×22 px that appears from 90 of 100 and 280 of 300 characters.
- A click on the cover, or on the picture in the page header, chooses a file. Under the pointer the cover is darkened and
  shows a pencil and "Choose photo", with a round button at its upper right for "Change photo" and "Remove photo". The place
  of these two entries was read from the handler; their look is `unconfirmed`.
- The cover has the shadow of the entity pictures: black at 50 %, 4 px down and 60 px soft (style sheet of the client).
  It lies below everything else in the dialog. The ground beside the cover goes from 40 to 31 of 255 and the fields let
  it through (57 instead of 62 at their left edge), but the title, the fields' text and the legal text are not darker.
- "Make private" or "Make public" is an outlined pill below the cover with a lock or a globe. The note about picture rights
  stands below it in bold 12 px text.

### Loading dots

`75465`: three white circles of 3.98 px radius, 17.42 px apart. Each grows to 1.3 times its size while its opacity goes from
0.5 to 0.75, within 0.53 s, and returns by 0.96 s of a cycle of 1.32 s. They start 0.1 s apart.

gravify has the eyes of Grave in the same place instead, see [motion.md](motion.md). That is our own.

### What gravify says when there is little to show

All of this is ours. What the official client says to a new account, on a slow server and without a sound device is
`unconfirmed`.

| Situation | Words | Way on |
| --- | --- | --- |
| Home without a row | "Nothing here yet", "Play something, and Spotify will suggest more like it." | "Find songs" |
| Nothing plays, "Now playing" panel | "Choose a song, an album or a playlist, and it appears here." | "Search" |
| An answer takes more than 8 s | "Spotify is slow to answer. This fills in as soon as it does." | It goes on waiting. Requests end by themselves, then "Try again" |
| Home of the last run is shown and could not be renewed twice in a row | "Home couldn't be updated. This is how it looked last time.", as a short message, once per start. Not while offline, which the top bar already says | It goes on trying while Home is open and something is drawn |
| The session ended by itself | "Your session has ended. Log in again to go on." | "Log in" |
| The kept sign-in cannot be read for 3 s | "Waiting for the password store of your system. Unlock it if it asks you to." | It goes on by itself |
| No sound output | "No sound output found, so nothing can be heard. Connect headphones or speakers.", on Linux "... Start PipeWire or PulseAudio." | "Try again" looks for one. gravify also looks after every failure on this PC, because nobody tells it when headphones are pulled out or come back. An empty list is read again after a second before this is said |
| The player did not start | "The player didn't start, so nothing can be played." | "Try again" starts it |

### Shortcut help

The close cross is thin and 24 px wide (`97471` passes its own drawing). The list has the 15 px bar with arrows. No shadow
lies over its lower edge.

## Read-only checks on Windows 1.3.14.3042

The song menu entry in §2.5 reads **View credits**. It opened a native dialog with Credits, Sources and Report error. Escape closed the dialog. No artist anchor was present in the sample. The §2.4 Share submenu opened an Embed dialog with size, color and copy controls. The timer menu in §2.6 matched the listed durations, with different end labels for songs and episodes. No timer was set.

In §3 a local snackbar-provider test with duplicate prevention reached three concurrent alerts centered at x = 720 in a 1440 px viewport. Opacity entered over 225 ms. The earlier CTA capture recorded a 195 ms exit. Click dismissal and background timing remain unconfirmed. In §4 two Tab focus tests measured 222 ms from focusin to a visible tooltip. A mouse click hid the hovered Queue tooltip.

### Measured default controls

The shell Queue, Play and What's New hover captures at 1440×900 confirm `66144`'s
tooltip placement with a 9 px gap. A 14 px regular line has 8 px padding on each
side and 4 px above and below it. The surface uses #282828 with 4 px corners and
a 200 ms ease-in-out entrance. It flips below a top bar trigger. It keeps 10 px to the
edge of the window (fullscreen and miniplayer captures at three sizes). Text beyond
four lines is cut off. The shadow is 0 16px 24px at 30 % and 0 6px 8px at 20 %.

The `xpui-snapshot.css` Encore toggle track measures 28×16 px with a 12 px knob
inset by 2 px. Pressing stretches the knob to 16 px towards the middle.
The checkbox measures 16×16 px with 3 px corners. These control dimensions and
pressed states are unconfirmed in the running client.

## Pages with nothing on them

Evidence: `45307` with `1367.css`, used by `75295` (What's New), `6388` (Liked Songs), `37106` (Your Episodes), `50465`
(Local Files), `32532`, `44104` and `63645` (concerts). Seen in the running client on What's New without podcasts, at 1440 px.

- Everything is white and centered in both directions, in this order: an icon if there is one, the title, the message, and
  a white button of medium size if there is one. 16 px lie between them, and besides 20 px above the title, 8 px below it
  and 32 px below the message (20 px in a window narrower than 1024 px).
- Title `titleMedium` and message `bodyMedium`, in a window narrower than 1024 px `titleSmall` and `bodySmall`. Icon 64 px,
  there 32 px.
- The part takes 40 % of the height of the window. In Local Files it is the height of the window less 96 px and begins
  64 px higher, under the header.
- Words: Liked Songs with a note, "Songs you like will appear here", "Save songs by tapping the heart icon.", "Find
  songs". Your Episodes with a plus in a circle, "Add to Your Episodes", "Save episodes to this playlist by tapping the
  plus icon.", "Find podcasts". Local Files with a folder, "Listen to local files", "Add a source or turn off local files
  in Settings.", "Go to Settings". These three are `unconfirmed` in the running client: none of the lists is empty there.
### Links and pills, 29 December 2026

Seen in the running client with the pointer on a link of the listening activity and of the device picker, and on "Start a
Jam" there.

- The line below a link is one pixel row, about 86 % down the line box, and never spread over two rows.
- A pill with an icon grows by 4 % around its middle under the pointer, with its icon, its words and its outline, like a
  button without an icon.
- gravify: a tooltip of the player bar stands 4 px above the whole bar. The official client keeps it at the control, where
  that of the Smart Shuffle sign covers the title.
- A tooltip keeps 8 px to the control as it is drawn. A control of 32 px that grows under the pointer is 0.64 px nearer, which
  gives the 9 px above. For a control that does not grow, such as a picture, ours stands 1 px too high.
