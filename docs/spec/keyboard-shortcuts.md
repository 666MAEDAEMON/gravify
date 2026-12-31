# Keyboard Shortcuts Specification

Clean-room specification of all global, sidebar, tracklist, search, watch-feed, and context-menu keyboard shortcuts in Spotify Desktop, derived from `xpui` version `1.3.14.3042`.

**Evidence baseline**: Every behavior below is `code: read` and `running client: unconfirmed`. Native Windows/macOS application menu accelerators outside the XPUI bundle are marked explicitly, and server-controlled flags list their code defaults.

---

## 1. Platform Modifiers, Input Suppression, Repeat Rules, and Precedence

Evidence: `49552`, `48429`, `15732`, `47141`, `58870`, `7773`.

- **Modifier key (`mod`)**: Maps to `Ctrl` on Windows/Linux and `Cmd` (`⌘`) on macOS (`navigator.platform` matching `Mac|iPod|iPhone|iPad`). By contrast, `command` always maps to `Meta` (`Win` on Windows/Linux, `Cmd` on macOS), and literal `ctrl` always maps to `Ctrl`.
- **Key-repeat suppression**: The shared Mousetrap shortcut hook ignores held auto-repeating key events (`event.repeat === true`) by default unless `allowRepeat: true` is passed. None of the global application shortcuts pass `allowRepeat: true`, whereas sidebar resize shortcuts bind Mousetrap directly and repeat while held.
- **Input-field suppression**:
  - Global Mousetrap shortcuts do not fire while the focused element (or Shadow DOM `composedPath()[0]`) is `<input>`, `<select>`, `<textarea>`, or `contentEditable`, **unless** the element has class `"mousetrap"` or a shortcut is bound directly on that element.
  - Notably, `Ctrl+K` / `Cmd+K` is bound directly on the global top-bar search input element so Quick Search opens even while typing in the search bar.
- **Quick Search Modal suspension**: While the Quick Search Modal (`Ctrl+K` / `Cmd+K`) is open, the entire global shortcut component unmounts so global playback and navigation shortcuts cannot fire behind the modal.
- **Desktop native menu ownership**:
  - Ten shortcuts (`CREATE_NEW_PLAYLIST`, `CREATE_NEW_FOLDER`, `SKIP_NEXT`, `SKIP_PREVIOUS`, `RAISE_VOLUME`, `LOWER_VOLUME`, `SEEK_BACKWARD`, `SEEK_FORWARD`, `SHUFFLE`, `REPEAT`) register XPUI Mousetrap listeners **only on Web** (`condition: !isDesktop`); on **Desktop**, those shortcuts are handled by the native OS application menu / accelerator bridge.
  - **`GO_TO_PREFERENCES`** (`Ctrl+,` / `Cmd+,`) has **no** XPUI Mousetrap listener at all (only listed in the Help modal); on Desktop it is owned by the native host menu.
  - All native-owned bindings require live confirmation on the running Windows desktop client.
- **Right-to-left (RTL) mirroring**:
  - In RTL layouts (`dir="rtl"`), `Alt+Shift+L` and `Alt+Shift+R` swap which sidebar they toggle (`Alt+Shift+L` toggles Now Playing View; `Alt+Shift+R` toggles Your Library).
  - Left and right sidebar resize bindings also swap in RTL (`Alt+Shift+Left`/`Right` resize the right sidebar; `Alt+Shift+Down`/`Up` resize the left sidebar).

---

## 2. Basic & General Shortcuts

Evidence: `48429`, `49552`, `58870`, `7773`, `97471`, `52016`.

| Action | Windows / Linux (Desktop) | macOS (Desktop) | Web (if different) | Ownership & Behavior |
| --- | --- | --- | --- | --- |
| **Open Keyboard Shortcuts Help** | `Ctrl+/` or `?` | `Cmd+/` or `?` | Same | XPUI global. Toggles the Keyboard Shortcuts Help modal (4 sections for standard users: *Basic*, *Playback*, *Navigation*, *Layout*, plus a 5th *Employee* section when employee debug tools are enabled; closes on `Escape`, backdrop click, close button, or pressing `Ctrl+/` / `?` again). |
| **Open Quick Search Modal** | `Ctrl+K` | `Cmd+K` | Same | XPUI global (`preventDefault`) + bound directly on top-bar search input. Opens Quick Search modal. |
| **Create New Playlist** | `Ctrl+N` | `Cmd+N` | `Alt+Shift+P` | **Desktop native menu** (XPUI on Web). Creates a new playlist. |
| **Create New Folder** | `Ctrl+Shift+N` | `Cmd+Shift+N` | `Mod+Alt+Shift+P` | **Desktop native menu** (XPUI on Web). Creates a new playlist folder at the start of rootlist (`before: "start"`). |
| **Open Context Menu** | `Alt+J` | `Alt+J` | Same | XPUI global. Dispatches a synthetic bubbling `MouseEvent("contextmenu")` at `(rect.x + rect.width / 2, rect.y + rect.height)` of `document.activeElement` (no-op if no active element rect). |
| **Select All** | `Ctrl+A` | `Cmd+A` | Same | Scoped to focused tracklist / library / queue grid (see [track-row.md](./track-row.md)). |
| **Filter (in page / playlist / settings)** | `Ctrl+F` | `Cmd+F` | Same | Scoped to pages with an in-page filter bar (playlist, show, settings, etc.). |
| **Filter in Your Library** | `Ctrl+Alt+F` | `Cmd+Alt+F` | `Shift+Mod+Alt+F` | XPUI Your Library sidebar. Expands and focuses the Your Library filter input. |
| **Log Out** | `Alt+Shift+F6` | `Alt+Shift+F6` | Same | XPUI global. Dispatches log-out action. |
| **Toggle Debug Window** *(employee only)* | `Alt+Win+X` (`alt+command+x`) | `Alt+Cmd+X` | Same | XPUI global; active only when employee debug flag (`enableDebugTools`, default `false`) is enabled. Toggles the internal debug window. |

---

## 3. Playback Shortcuts

Evidence: `49552`, `58870`, `32096`, `94081`, `69927`.

| Action | Windows / Linux (Desktop) | macOS (Desktop) | Web (if different) | Ownership, Step Size, Throttle & Conditions |
| --- | --- | --- | --- | --- |
| **Play / Pause** | `Space` | `Space` | Same | XPUI global (`preventDefault`). Calls `playerApi.resume` if paused & `canResume`, or `playerApi.pause` if playing & `canPause` (`featureIdentifier: "keyboard-shortcut"`). |
| **Like / Unlike Current Song** | `Alt+Shift+B` | `Alt+Shift+B` | Same | XPUI global. Toggles Liked Songs state for the currently playing item URI. |
| **Shuffle** | `Ctrl+S` | `Cmd+S` | `Alt+S` | **Desktop native menu** (XPUI on Web). Toggles shuffle. |
| **Repeat** | `Ctrl+R` | `Cmd+R` | `Alt+R` | **Desktop native menu** (XPUI on Web). Cycles repeat mode `(repeat + 1) % 3`: Off -> Context -> Track. |
| **Next Track** | `Ctrl+Right` | `Cmd+Right` | macOS Web: `Alt+Right`; Win Web: `Ctrl+Right` | **Desktop native menu** (XPUI on Web). Calls `playerApi.skipToNext()`. |
| **Previous Track** | `Ctrl+Left` | `Cmd+Left` | macOS Web: `Alt+Left`; Win Web: `Ctrl+Left` | **Desktop native menu** (XPUI on Web). Calls `playerApi.skipToPrevious()`. |
| **Seek Backward** | `Shift+Left` | `Cmd+Shift+Left` | Same | **Desktop native menu** (XPUI on Web, throttled **`100 ms`**). Step: **`5000 ms`** (5 s) for Tracks, **`15000 ms`** (15 s) for Podcast Episodes, **`0` (no-op)** for other item types. |
| **Seek Forward** | `Shift+Right` | `Cmd+Shift+Right` | Same | **Desktop native menu** (XPUI on Web, throttled **`100 ms`**). Step: **`5000 ms`** (5 s) for Tracks, **`15000 ms`** (15 s) for Podcast Episodes, **`0` (no-op)** for other item types. |
| **Raise Volume** | `Ctrl+Up` | `Cmd+Up` | `Alt+Up` | **Desktop native menu** (XPUI on Web, throttled **`100 ms`**). Calls `volumeApi.raiseVolume()`. |
| **Lower Volume** | `Ctrl+Down` | `Cmd+Down` | `Alt+Down` | **Desktop native menu** (XPUI on Web, throttled **`100 ms`**). Calls `volumeApi.lowerVolume()`. |
| **Decrease Playback Speed** | `Shift+,` (`<`) | `Shift+,` (`<`) | Same | XPUI global; active only when `canChangeSpeed === true` (podcasts/audiobooks). Decreases speed by **`0.05×`**, clamped at minimum **`0.5×`**. |
| **Increase Playback Speed** | `Shift+.` (`>`) | `Shift+.` (`>`) | Same | XPUI global; active only when `canChangeSpeed === true`. Increases speed by **`0.05×`**, clamped at maximum **`3.5×`**. |
| **Toggle Subtitles** | `Shift+C` | `Shift+C` | Same | XPUI global (listed under *Layout* in Help modal). When subtitles are supported, turns subtitles off (`null`) if active, or selects the first available subtitle language (`availableLanguages[0]`). |

---

## 4. Navigation Shortcuts

Evidence: `49552`, `58870`, `55578`, `7773`.

| Action | Windows / Linux (Desktop) | macOS (Desktop) | Web (if different) | Ownership & Destination |
| --- | --- | --- | --- | --- |
| **Back** | `Ctrl+Alt+Left` or `Alt+Left` | `Cmd+Alt+Left` or `Alt+Left` | macOS Web: `Cmd+Left`; Win Web: `Alt+Left` | XPUI global (`condition: isDesktop`). Navigates history back (`navigate(-1)`). |
| **Forward** | `Ctrl+Alt+Right` or `Alt+Right` | `Cmd+Alt+Right` or `Alt+Right` | macOS Web: `Cmd+Right`; Win Web: `Alt+Right` | XPUI global (`condition: isDesktop`). Navigates history forward (`navigate(1)`). |
| **Home** | `Alt+Shift+H` | `Alt+Shift+H` | Same | XPUI global. Navigates to `/`. |
| **Search** | `Ctrl+L` | `Cmd+L` | `Mod+Shift+L` | XPUI global navigates to `/search` (`state: { preventMoveFocus: true }`); focusing the top-bar search input is handled via host `SHOW_SEARCH` event. |
| **Preferences / Settings** | `Ctrl+,` | `Cmd+,` | Same | **Desktop native menu** (no XPUI listener). Navigates to `/preferences`. |
| **Currently Playing Context** | `Alt+Shift+J` | `Alt+Shift+J` | Same | XPUI global. Resolves active playback context and item and navigates to that entity page with highlight search params. |
| **Liked Songs** | `Alt+Shift+S` | `Alt+Shift+S` | Same | XPUI global. Navigates to `/collection/tracks`. |
| **Queue Panel** | `Alt+Shift+Q` | `Alt+Shift+Q` | Same | XPUI global. Toggles the Queue right sidebar panel. |
| **Friend Activity** | `Alt+Shift+U` | `Alt+Shift+U` | Desktop only (`condition: isDesktop`) | XPUI global. Toggles Friend Activity right sidebar panel. |
| **Connect / Device Picker** | `Alt+Shift+D` | `Alt+Shift+D` | Same | XPUI global. Toggles Connect Device Picker panel. |
| **Recents** | `Alt+Shift+Y` | `Alt+Shift+Y` | Same | XPUI global. Navigates to `/recents` (`state: { referrer: "recents" }`). |
| **Made For You** | `Alt+Shift+M` | `Alt+Shift+M` | Same | XPUI global. Navigates to `/genre/0JQ5DAt0tbjZptfcdMSKl3`. |
| **New Releases** | `Alt+Shift+N` | `Alt+Shift+N` | Same | XPUI global. Navigates to `/genre/0JQ5DAqbMKFz6FAsUtgAab`. |
| **Charts** | `Alt+Shift+C` | `Alt+Shift+C` | Same | XPUI global. Navigates to `/genre/0JQ5DAudkNjCgYMM0TZXDr`. |
| **Your Library** | `Alt+Shift+0` | `Alt+Shift+0` | Same | XPUI Your Library. Focuses/opens Your Library (clears filter). |
| **Your Playlists** | `Alt+Shift+1` | `Alt+Shift+1` | Same | XPUI Your Library. Filters Your Library to Playlists. |
| **Your Podcasts** | `Alt+Shift+2` | `Alt+Shift+2` | Same | XPUI Your Library. Filters Your Library to Podcasts & Shows. |
| **Your Artists** | `Alt+Shift+3` | `Alt+Shift+3` | Same | XPUI Your Library. Filters Your Library to Artists. |
| **Your Albums** | `Alt+Shift+4` | `Alt+Shift+4` | Same | XPUI Your Library. Filters Your Library to Albums. |
| **Your Audiobooks** | `Alt+Shift+5` | `Alt+Shift+5` | Same | XPUI Your Library. Filters Your Library to Audiobooks. |
| **Your Authors** | `Alt+Shift+6` | `Alt+Shift+6` | Same | XPUI Your Library. Filters Your Library to Authors. |
| **Events** | `Alt+Shift+7` | `Alt+Shift+7` | Same | XPUI Your Library. Filters Your Library to Events/Concerts. |

---

## 5. Layout & Sidebar Resize Shortcuts

Evidence: `49552`, `58870`, `7773`.

| Action | Binding (All Platforms) | Behavior |
| --- | --- | --- |
| **Toggle Left Sidebar (Your Library)** | `Alt+Shift+L` | Collapses/expands Your Library sidebar (swaps with `Alt+Shift+R` in RTL). |
| **Decrease Left Sidebar Width** | `Alt+Shift+Left` | Shrinks left sidebar width by **`10 px`** per keypress (repeats when held, snaps across range gaps to `10 px` multiples; swaps with right sidebar resize in RTL). |
| **Increase Left Sidebar Width** | `Alt+Shift+Right` | Expands left sidebar width by **`10 px`** per keypress (swaps with right sidebar resize in RTL). |
| **Toggle Right Sidebar (NPV)** | `Alt+Shift+R` | Opens/closes Now Playing View right sidebar (swaps with `Alt+Shift+L` in RTL). |
| **Decrease Right Sidebar Width** | `Alt+Shift+Down` | Shrinks right sidebar width by **`10 px`** per keypress (swaps with left sidebar resize in RTL). |
| **Increase Right Sidebar Width** | `Alt+Shift+Up` | Expands right sidebar width by **`10 px`** per keypress (swaps with left sidebar resize in RTL). |

---

## 6. Scoped & Surface-Specific Shortcuts

### 6.1 Context Menu Open Shortcuts
Evidence: `51760`, `48429`, `52016`.

Gated behind remote config `enableContextMenuShortcuts` (default `false`; also controllable via Settings -> Display -> *Context Menu Keyboard Shortcuts* when enabled). Additionally, holding `Alt` while a Share/Copy link item is visible swaps *"Copy link"* to *"Copy Spotify URI"* (see [context-menus.md](./context-menus.md)).

- `q`: Add to queue
- `Alt+q`: Remove from queue
- `p`: Add to playlist
- `l`: Save to Liked Songs
- `s`: Add to Your Library or Share
- `f`: Follow / Unfollow
- `a`: Go to album
- `Alt+a`: Go to artist
- `r`: Go to radio
- `i`: Show credits
- `d`: Download
- `j`: Start a Jam
- `n`: Add contribution note
- `x`: Exclude from your taste profile
- `c`: Copy link
- `Ctrl+c`: Copy Spotify URI (literal `Ctrl+c` across all platforms, not `Cmd+c`)
- `Backspace`: Delete / Remove

### 6.2 Watch Feed Shortcuts
Evidence: `49552`, `80752`.

Active while the Watch Feed overlay is open:
- `Up`: Previous item
- `Down`: Next item
- `Left`: Add to Library
- `Right`: Add to Queue
- `m`: Mute / Unmute preview (gravify has no sound there, see [watch-feed.md](watch-feed.md))

### 6.3 Grid / List / Search Dropdown / Queue / Settings Shortcuts
- **Tracklist & Playlist Grid** ([track-row.md](./track-row.md)): `Up`/`Down`/`Left`/`Right` cell navigation, `Home`/`End`, `PageUp`/`PageDown`, `Ctrl+A` select all, `Ctrl+C`/`Ctrl+X`/`Ctrl+V` copy/cut/paste tracks, `Delete`/`Backspace` remove from editable playlist, `Escape` clear selection.
- **Queue Panel** ([queue.md](./queue.md)): `Enter` plays focused row; `Delete`/`Backspace` removes selected items from queue (Queue tab only); `Escape` clears selection.
- **Global Search Dropdown** ([search.md](./search.md)): `ArrowUp`/`ArrowDown` rows, `ArrowLeft`/`ArrowRight` row actions, `Enter` activate, `Shift+Enter` play entity immediately, `Escape` 3-step unwind.
- **Settings Page** ([settings.md](./settings.md)): `Escape` clears the active Settings search filter; `Ctrl+`/`Ctrl-` (`Cmd+`/`Cmd-`) adjusts viewport zoom (native host menu).

---

## 7. Unresolved Server Flags Summary

Defaults read from `52016`; live values on the running account must be read later (`running client: unconfirmed`):
- `enableContextMenuShortcuts` (default `false`): Enables inline single-key/chord shortcuts inside open context menus.
- `enableDebugTools` (default `false`): Enables employee debug window shortcut (`Alt+Win+X` / `Alt+Cmd+X`) and the *Employee* section in the Help modal.
