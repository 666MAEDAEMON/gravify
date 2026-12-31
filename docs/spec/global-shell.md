# Global Shell

Behavior specification for the Spotify Desktop (`1.3.14.3042`) outer frame: root CSS grid, global navigation bar, page top bar, three-panel resizing and coordination, breakpoints, scrollbars, and global window input handling.

- Evidence basis: `xpui-snapshot.css`, `dwp-top-bar.css`, modules `58870`, `25798`, `67324`, `44246`, `73190`, `71153`, `8654`, `50974`, `58906`, `52016`, `66144`.
- Verification status: `code: verified`, `running client: confirmed` (rows 9–26 of the checklist, except physical OS drag/zoom while minimized; live flags in `docs/spec/live-flags.md`).

---

## 1. Root Layout Grid

Evidence: `xpui-snapshot.css`, modules `58870`, `52016`.

- Root wrapper (`data-testid="root"`) sets inline CSS variables `--panel-gap: 8px` and `--zoom-level`.
- Inner layout grid spans `100% × 100%` on a `#000000` backdrop with `padding: 8px` and `gap: 8px`:
  - Row 1 (`top-banner`): auto height; when the unsupported-browser notice is open (Chrome `< 62` or Edge `< 16`), adds `50px` top padding.
  - Row 2 (`global-nav`): auto height; global navigation / titlebar region.
  - Row 3 (`1fr`): `left-sidebar` (`auto`), `main-view` (`1fr`), `right-sidebar` (`auto`).
  - Row 4 (`now-playing-bar`): auto height (`72px` default, `54px` under `enableNPBNext`).
- Each of the three middle panels sits on `#121212` (`--background-base`) with `8px` corner radius.
- Overlay grid layers:
  - `Root__lyrics-cinema` (`z-index: 4`, spanning from left-sidebar end to right edge above the now-playing bar).
  - Full-area overlay container (`grid-row: global-nav / main-view`, `grid-column: left-sidebar / right-sidebar`, `z-index: 5`) holds video cinema and snackbar layers strictly below the now-playing bar (`z-index: 6`).
  - Popovers (`1060`), dialogs (`1050`), skip link (`9999`), and root portals (`10000`) sit above all panels.
- **Inert management**:
  - Whenever Cinema mode or Now Playing View Cinema is open, `inert=""` is applied to obscured panels so keyboard and screen-reader focus cannot escape behind overlays:
    - Left sidebar is `inert` in `NOW_PLAYING_VIEW` and `EXPANDED_PANEL` (interactive in `LIBRARY` and `CLOSED`).
    - Main view is `inert` in `NOW_PLAYING_VIEW`, `EXPANDED_PANEL`, and `LIBRARY` (interactive only in `CLOSED`).
    - Right sidebar is `inert` in `EXPANDED_PANEL` (interactive in `NOW_PLAYING_VIEW`, `LIBRARY`, and `CLOSED`).
  - Navigating to another route while in `EXPANDED_PANEL` cinema mode resets Cinema mode to `CLOSED`.
- **Focus after a visit** (`21858`, confirmed in the running client, row H5 of `docs/interaction-parity.md`): every new
  page moves the focus to the main landmark, also after Back and at an address that has no page. A visit leaves it alone
  when it comes from a library row (`7773`), from the search field or the browse button (`58870`, `81354`), and the first
  page of a session does too.
- **An address without a page** stays in the history and shows an empty main view (`58870`, row H10).
  Ours says that the page was not found.

---

## 2. Global Navigation Bar (`#global-nav-bar`)

Evidence: `xpui-snapshot.css`, modules `58870`, `66144`, `66184`, `40414`.

Landmark & ID: `id="global-nav-bar"`, `data-testid="global-nav-bar"`. Icon buttons share the `200 ms` hover-or-focus tooltip (`66144`).

### 2.1 Window Chrome & Dragging
- First focusable element: skip-to-content link targeting `#main-view`.
- **Window drag region**: implemented via a `100% × 60px` `.body-drag-top` overlay strip (`app-region: drag`) across the top bar; dragging is temporarily disabled while the user account menu **or** the global search dropdown is open, and on interactive child controls (`app-region: no-drag`).
- **OS chrome spacers**:
  - Left side: Windows/Linux spacer or macOS traffic-light spacer.
  - Right side: Windows caption-button spacer (omitted on Web and macOS).
- **Native titlebar height scaling**: whenever `viewportZoom` changes, updates native titlebar height to `64 * scale` across 13 discrete zoom steps from `-200` (`0.694444418×`) through `0` (`1.0×`) to `+400` (`2.073600054×`).

### 2.2 Left Cluster: History Navigation
- **Back (`data-testid="top-bar-back-button"`)**: tooltip & `aria-label` `"Go back"`; disabled when history cannot go back; click navigates `-1`.
- **Forward (`data-testid="top-bar-forward-button"`)**: tooltip & `aria-label` `"Go forward"`; disabled when history cannot go forward; click navigates `+1`.

### 2.3 Center Cluster: Home & Global Search
- **Home button (`data-testid="home-button"`)**:
  - Tooltip & `aria-label`: `"Home"`. Filled icon on `/` or `/home`, outlined otherwise.
  - Clicking when **not** on Home navigates to `/`.
  - Clicking when **already** on Home closes Cinema mode (`CLOSED`) and scrolls the main view to `top: 0` (`"instant"` when reduced motion is active, `"smooth"` otherwise).
- **Global Search bar (`role="search"`, `data-testid="search-input"`)**:
  - Leading search icon (`data-testid="search-icon"`, `aria-label="Search"`): expands search input if collapsed and focuses it; `tabIndex` is `-1` unless collapsed.
  - Text input (`role="combobox"`, `type="search"`, `spellCheck={false}`): displays placeholder and keyboard shortcut `<kbd>` hints.
  - Trailing **Clear button (`data-testid="clear-button"`)**: `onMouseDown` calls `preventDefault()` so the input retains focus; click clears the query.
  - Trailing **Browse button (`data-testid="browse-button"`)**: tooltip & `aria-label` `"Browse"`, filled icon when on Browse; `onMouseDown` calls `preventDefault()`; click navigates to `/search`.
  - **Keyboard handling inside search input**:
    - `Escape`: stops propagation; if input has text, clears query; if empty, closes dropdown, blurs input, and moves focus to `<main>`.
    - `Enter`: submits non-empty query (ignored during IME composition).
  - **Responsive centering and collapse**:
    - A `ResizeObserver` on the nav bar and a `MutationObserver` on the right cluster compute a centered target width of `clamp(350px, 50% of nav width, 546px)`.
    - If that centered span would intersect either the left or right cluster, switches to non-centered flex alignment.
    - When the center wrapper narrows to `<= 400px` while shrinking, the search input collapses to an icon (`tabIndex = -1`); when widening past `> 400px`, it uncollapses.
    - Focusing the input or having non-empty text forces the search input expanded; blurring outside the form while empty releases forced expansion.

### 2.4 Right Cluster
- **Authenticated layout**:
  1. **Upgrade / Explore Premium** button (when eligible and viewport `>= 1024px`).
  2. **Desktop Update Notification** button (lazy-loaded when an update is pending).
  3. **What's New (`data-testid="whats-new-feed-button"`)**: tooltip & `aria-label` `"What's New"`. Disabled when offline. Polls for unread feed updates every **4 hours (`14,400,000 ms`)** and shows an unread indicator dot. Clicking toggles `/content-feed` (navigates back if already on it, or `/` if history length `<= 1`).
  4. **Listening Activity / Friend Activity (`data-testid="friend-activity-button"`)**: live button `aria-label` and right-panel `<aside>` `aria-label` are `"Listening activity"` (formerly `"Friend Activity"`). Clicking toggles the Listening Activity right panel and focuses it on open.
  5. **User Widget (`data-testid="user-widget-link"`, avatar `user-widget-avatar`)**: displays `32px` photo avatar (or `24px` initial/fallback icon on user's `avatarBackgroundColor`). Opens `data-testid="user-widget-menu"` containing `Account`, `Profile`, `Recents`, `Support` (when shown), `Private session` toggle, `Settings`, `Update Spotify now` (when available, `data-testid="user-widget-update-available"`), `Log out` (`data-testid="user-widget-dropdown-logout"`), and (when `enableNotificationCenter` is true) a trailing divider + Notification Center feed.
- **Unauthenticated / Anonymous layout**:
  - Viewport `>= 850px`: displays inline Premium (when enabled), Support, Download (when enabled) text links + vertical divider, followed by **Sign up** (`signup-button`) and **Log in** (`login-button`).
  - Viewport `<= 849px`: hides the inline text links and divider while keeping **Sign up** and **Log in** visible alongside the compact `unauth-user-widget-link` dropdown menu (`offset: [0, 8px]`, `placement: "bottom-end"`).

---

## 3. Page Top Bar (`data-testid="topbar"`)

Evidence: `dwp-top-bar.css`, module `58906`.

- Sticky `<header>` positioned `absolute` at the top of the main view: height **`64px`**, `z-index: 1` (`--top-bar-z-index`), `contain: content`, `pointer-events: none` on the wrapper and `pointer-events: auto` on direct children.
- Background layer (`border-top-left-radius: 8px`, `border-top-right-radius: 8px`) adopts per-page dynamic `--background-base` color with `0.25s` background-color and `0.4s ease-out` opacity transitions (optional backdrop blur, and a `#00000099` dark overlay scrim when not dynamic). Under `prefers-reduced-motion: reduce`, the overlay fade transition is disabled.
- Provides its own container-width breakpoint context (`0 / 600 / 1024`) and a portal mount (`data-testid="topbar-content-wrapper"`) inside `.contentSpacing` where pages inject sticky titles, play buttons, or filter chips on scroll.
- **Background while scrolling** (modules `76127`, `85494`, `4253`, `17852`): on a page with a color of its own the opacity rises in a straight line from 0 at 76 px of scrolling to 1 at 186 px, the least height of a header. The height of the actual header plays no part. On a page without a color it rises from 0 to 1 over the first 64 px. The start page has its own rule. Confirmed in the capture of a playlist at 800x600, scrolled by 131 px: the bar covers the title of the header by half and holds nothing yet.
- **Content while scrolling** (modules `54811`, `90077`): the title and the play button come in over `0.5s` once the whole header has left the view, and go the same way. The time was read in the style sheet only.

---

## 4. Three Panels: Width Limits, Resizing, and Auto-Coordination

Evidence: modules `25798`, `67324`, `44246`, `73190`, `71153`, `8654`, `58870`, `52016`.

### 4.1 Panel Size Constraints

| Panel | State | Min width | Max width | Default initial width | Persistence key |
| --- | --- | --- | --- | --- | --- |
| **Left Sidebar** (`#Desktop_LeftSidebar_Id`) | `COLLAPSED` | `72px` | `72px` | `72px` | `left-sidebar-state` (`0`=Default, `1`=Collapsed, `2`=Expanded) |
| **Left Sidebar** | `DEFAULT` | `280px` | `420px` | `clamp(280, round(0.23 * innerWidth), 420)` (or `280px` when `enablePanelDefaultWidthFixed` is true) | `left-sidebar-default-state-width` (legacy fallback `ylx-default-state-nav-bar-width`) |
| **Left Sidebar** | `EXPANDED` | `584px` | `windowWidth - 416 - 24 - 40` (`PEEK_WIDTH = 40px`) | `max(584, round(0.55 * innerWidth))` (or `584px` when `enablePanelDefaultWidthFixed` is true) | `left-sidebar-expanded-state-width` (legacy fallback `ylx-expanded-state-nav-bar-width`) |
| **Main View** (`#main-view`) | Always visible | `416px` | Unbounded (content capped at `--content-max-width: 1955px`) | Remaining `1fr` | — |
| **Right Sidebar** (NPV / Queue / Devices / Friends / EditTransition) | Open | `280px` | `min(max(0, windowWidth - leftMinWidth - 416 - 32), 420px)` | `clamp(280, round(0.23 * innerWidth), 420)` (or `280px` when `enablePanelDefaultWidthFixed` is true) | `panel-width` |
| **Right Sidebar** | `Disabled` | `24px` (CSS var) / `40px` (`PEEK_WIDTH` in layout math) | — | Closed | Panel state machine |

- **Left sidebar capability guards**:
  - `canCollapse`: `!isAnonymous`.
  - `canExpand`: `windowWidth >= 1024px` (`584 + 24 + 416`) AND `!isAnonymous` AND `!enableFullscreenLibrary`.

### 4.2 Resize Bar Interaction (`data-testid="LayoutResizer__resize-bar"`)

- Hit strip: `8px` wide (`var(--panel-gap)`), `cursor: col-resize`, `touch-action: none`. Draws a `1px` vertical hairline (`height: calc(100% - 16px)`) on hover, focus-within, or active drag (`0.15s ease-out`).
- Mounted on `inline-end` of Left Sidebar (hidden during `LIBRARY` cinema) and `inline-start` of Right Sidebar (hidden when Right Sidebar is `Disabled`).
- **Pointer drag**:
  - Mounts a full-viewport transparent overlay (`.LayoutResizer__resize-overlay`) during drag to capture pointer events.
  - Snaps continuously inside allowed ranges `[min, max]`; inside gaps between ranges (`72..280`, `420..584`), snaps to the nearest boundary.
  - Left sidebar: dragging `< 280px` enters `COLLAPSED`; `280..420px` enters `DEFAULT` and persists width; `>= 584px` enters `EXPANDED` and persists width.
  - Right sidebar in `EditTransition` mode: dragging past `max` stretches visually with **`0.2×` rubber-band damping** (`max + 0.2 * overshoot`); reaching **`>= 100px`** overshoot triggers expand, dropping back `< 100px` triggers collapse.
  - **RTL**: pointer drag measurement inverts horizontal direction for `inline-start` (`clientX - rect.left`) and `inline-end` (`rect.right - clientX`).
- **Double-click on resize bar**:
  - First checks if current width equals a range's upper bound (`size === range[1]`): if so, jumps to the next range's lower bound (`72 -> 280`, `420 -> 584`).
  - Otherwise checks if current width equals a range's lower bound (`size === range[0]`): if so, jumps to the previous range's upper bound (`280 -> 72`, `584 -> 420`).
- **Keyboard resizing**:
  - Contains an accessible `<input type="range" step="10">` (`aria-label="Resize sidebar"`); `onChange` is ignored while pointer-dragging.
  - Global keyboard shortcuts (`LEFT_SIDEBAR_DECREASE_WIDTH`, `LEFT_SIDEBAR_INCREASE_WIDTH`, `NPV_SIDEBAR_DECREASE_WIDTH`, `NPV_SIDEBAR_INCREASE_WIDTH`; left/right bindings swap in RTL) adjust by `±10px` and jump across range gaps rounded to a multiple of `10px`.

### 4.3 Three-Panel Auto-Collapse and Auto-Restore

The exact arithmetic, and what the panel buttons do, are in [right-panel.md](./right-panel.md).

Runs synchronously in a layout effect whenever window width or panel widths/states change. Main content width is:
`mainContentWidth = clientWidth - leftWidth - 24 - (rightOpen ? rightWidth + 8 : 40)`.

1. **Shrinking / Pressure (`mainContentWidth < 416px` or window shrinking while `mainContentWidth <= 1248px`)**:
   - Available slack is computed per sidebar (`leftSlack = leftWidth - leftMin`, `rightSlack = rightWidth - rightMin`, with active-growth protection so an actively expanding sidebar contributes `0` slack unless it just entered `DEFAULT` or `EXPANDED`).
   - If `mainContentWidth < 416px` and total slack cannot cover the pressure:
     - **Close Right Sidebar first** when Right Sidebar is open AND (Left Sidebar is actively growing OR (window is shrinking AND Left Sidebar is already `COLLAPSED` or cannot collapse)). Saves previous panel as `rightSidebarPanelRestoreTarget`.
     - **Otherwise downgrade Left Sidebar**: if `EXPANDED` and `mainContentWidth + (leftWidth - 280) > 416`, switches to `DEFAULT`; otherwise switches to `COLLAPSED`. Saves previous state as `leftSidebarStateRestoreTarget`.
   - Any remaining shrinkage pressure within total slack is absorbed `1px` at a time: decrements Left Sidebar by `1px` when left is strictly wider than right and above its minimum with slack, otherwise decrements Right Sidebar by `1px` when above its minimum with slack.
2. **Expanding / Auto-Restore (when window widens)**:
   - Priority 1: if Right Sidebar is `Disabled`, has a saved restore target distinct from the previous restore target, and `mainContentWidth - rightWidth - 8 >= 416`, re-opens Right Sidebar and clears restore target.
   - Priority 2: if Left Sidebar is `DEFAULT` with `EXPANDED` restore target and `mainContentWidth - (storedExpanded - leftWidth) >= 416`, restores `EXPANDED`.
   - Priority 3: if Left Sidebar is `COLLAPSED` with `DEFAULT` restore target and `mainContentWidth - (storedDefault - leftWidth) >= 416`, restores `DEFAULT`.
   - Priority 4: if window widened (`deltaWidth > 0`), DPR and screen available dimensions did not change, `mainContentWidth >= 800px`, and `enablePanelCoordinationSidebarNoGrow` is false, grows sidebars by up to `min(deltaWidth, leftHeadroom + rightHeadroom)` `1px` at a time (growing Left Sidebar when strictly narrower than Right Sidebar and below max, otherwise growing Right Sidebar when below max).
   - Any manual change to left state or right panel clears its corresponding restore target.

---

## 5. Breakpoints

Evidence: `xpui-snapshot.css`, modules `58870`, `58906`.

- **Encore layout theme switch (`@media`)**: `<= 767px` (small scale) vs `>= 768px` (medium/desktop scale).
- **Global nav right cluster**: `<= 849px` hides unauthenticated text links (showing `unauth-user-widget-link`); `>= 1024px` shows Upgrade button.
- **Global nav search box**: collapses when center wrapper `<= 400px` while shrinking; uncollapses at `> 400px` while growing.
- **Left sidebar expand eligibility**: window width `>= 1024px`.
- **Main view & Page top bar container breakpoints**:
  - `SMALL`: `0 .. 599px` (`--content-spacing: 16px`, CSS rule `width <= 600px`).
  - `MEDIUM`: `600 .. 1023px` (`--content-spacing` scales linearly `16px .. 24px`).
  - `LARGE`: `>= 1024px` (`--content-spacing: 24px`).

---

## 6. Scrollbars and Scroll Restoration

Evidence: `xpui-snapshot.css`, modules `50974`, `58870`.

- **Custom Overlay Scrollbars**:
  - Theme: `os-theme-spotify` (`8px` thickness, `30px` min handle height, `10px` radius, `#ffffff4d` rest / `#ffffff80` hover / `#ffffffb3` active, `0.2s` fade).
  - Auto-hide mode tracks the latest global `pointerdown` `pointerType`: `"leave"` for `"mouse"`, `"never"` for touch/pen.
  - Options: `autoHideDelay: 800ms`, `clickScroll: true`, `autoHideSuspend: false`, observer debounce `100ms` (resize, mutation, event, env).
  - Main view vertical scrollbar sits at `z-index: 2` (`calc(var(--top-bar-z-index) + 1)`) above the sticky page top bar.
- **Main-View Scroll Restoration**:
  - Sets `window.history.scrollRestoration = "manual"`.
  - Records `scrollTop` per pathname before leaving (all `/search/*` routes coalesce to key `"search-result"`).
  - On `PUSH` / `REPLACE`: resets `scrollTop = 0`.
  - On `POP` (Back/Forward): sets `data-main-view-scroll-restoration-pending="true"` and polls every **50 ms** for up to **3000 ms** until `scrollHeight` stabilizes across two consecutive ticks AND `scrollHeight >= savedScrollTop + offsetHeight`, then restores `scrollTop` and removes the pending attribute.

---

## 7. Global Window Input, Shortcuts, and Lifecycle Behaviors

Evidence: modules `58870`, `52016`.

- **Context menu suppression**: prevents default browser context menu on all elements except `<input>` and `<textarea>` unless Developer Mode is enabled.
- **Global keyboard shortcuts**: binds `OPEN_SEARCH_MODAL`, `OPEN_HELP`, `TOGGLE_PLAY`, `LOG_OUT`, `OPEN_CONTEXT_MENU` (dispatches a synthetic `contextmenu` mouse event at the bottom-center of `document.activeElement`), `GO_BACKWARDS`, `GO_FORWARDS`, and `GO_TO_HOME`.
- **Mouse side buttons**: `mouseup` button `3` calls `navigate(-1)` and calls `preventDefault()`; button `4` calls `navigate(1)` (without `preventDefault()`).
- **Ctrl + Wheel zoom**: when zoom capabilities allow both zoom-in and zoom-out, holding `Control` attaches a non-passive `wheel` listener that prevents default scroll and calls `zoomIn()` (`deltaY < 0`) or `zoomOut()` (`deltaY > 0`).
- **Global drag guards**: `dragstart` is prevented and stopped on elements lacking `draggable="true"`; unhandled `dragover` sets `dropEffect = "none"`; `drop` and `dragend` clear `document.body[data-dragging-type]`.
- **Duplicate navigation guard**: cancels `PUSH` navigation when target `pathname + search + hash` equals the current URL.
- **Miniplayer auto-open on window minimize**: active when `enablePiPMiniPlayerAutoOpenOnDesktop` is not `"off"`, PiP capability is enabled, and either user setting `display.miniplayerAutoOpen` is `true` or (when unset/non-boolean) the flag value is `"default_enabled"`. Minimizing the desktop window (`WINDOW_STATE_MINIMIZED`) while PiP is closed and openable opens Document PiP (`300×300px` default; `425×300px` for episodes with `mediaType` `"video"` or `"mixed"`).

---

## 8. Feature Flags Affecting Global Shell

All defaults below come from module `52016`. **The live values for the running account must be read later (`unconfirmed`).**

| Flag name | Module | Client default | Effect |
| --- | --- | --- | --- |
| `enablePanelDefaultWidthFixed` | `52016` | `false` | Locks initial sidebar default widths to minimum (`280px` / `584px`) instead of `23%` / `55%` of window width |
| `enableFullscreenLibrary` | `52016` | `false` | Disables left-sidebar `EXPANDED` state (`canExpand = false`) in favor of fullscreen library |
| `enablePanelCoordinationSidebarNoGrow` | `52016` | `false` | Disables auto-growing sidebars when window widens with `mainContentWidth >= 800px` |
| `enablePiPMiniPlayer` | `52016` | `true` | Enables Document Picture-in-Picture miniplayer |
| `enablePiPMiniPlayerAutoOpenOnDesktop` | `52016` | `"off"` | Auto-opens PiP miniplayer on desktop window minimize (`"off"` / `"default_disabled"` / `"default_enabled"`) |
