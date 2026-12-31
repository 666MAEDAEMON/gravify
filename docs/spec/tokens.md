# Design Tokens

Design tokens verified against the official Spotify desktop client (version `1.3.14.3042`) stylesheets and shell layout modules.

- Evidence basis: `xpui-snapshot.css`, `dwp-top-bar.css`, `dwp-now-playing-bar.css`, `dwp-feedback-bar.css`, `dwp-watch-feed-view-container.css`, `dwp-whats-new-feed.css`, `xpui-routes-search.css`, `xpui-routes-episode.css`, `xpui-root-dialogs.css`, `6438.css`, `index.html`, and modules `58870` (shell layout) and `52016` (remote-config flags).
- Verification status: `code: verified`, `running client: confirmed` (rows 1–8 of the checklist; live flags in `docs/spec/live-flags.md`).

---

## 1. Color System

The desktop document root (`index.html`) sets `lang="en"`, `dir="ltr"`, and applies the Encore dark theme and responsive layout theme classes (`encore-dark-theme encore-layout-themes`). Surface subtrees override the same 25 semantic tokens (plus `--parents-essential-base` on direct children) by attaching an Encore color-set class. The stylesheet also ships a full `encore-light-theme` palette, though the desktop client hard-codes `encore-dark-theme` in `index.html`.

### 1.1 Base Dark Theme (`encore-dark-theme` / `encore-base-set`)

| Role | Token | Value | Notes |
| --- | --- | --- | --- |
| Background base | `--background-base` | `#121212` | Primary panel surface (left sidebar, main view, right sidebar); also `html` background |
| Background highlight | `--background-highlight` | `#1f1f1f` | Hover surface on base panels |
| Background press | `--background-press` | `#000000` | Pressed surface on base panels; also outer frame/backdrop |
| Elevated base | `--background-elevated-base` | `#1f1f1f` | Cards, tooltips, elevated containers |
| Elevated highlight | `--background-elevated-highlight` | `#2a2a2a` | Hover state on elevated surfaces |
| Elevated press | `--background-elevated-press` | `#191919` | Active/pressed state on elevated surfaces |
| Tinted base | `--background-tinted-base` | `#ffffff1a` | Subtle translucent fill (`rgba(255,255,255,0.10)`) |
| Tinted highlight | `--background-tinted-highlight` | `#ffffff24` | Translucent hover fill (`rgba(255,255,255,0.14)`) |
| Tinted press | `--background-tinted-press` | `#ffffff36` | Translucent press fill (`rgba(255,255,255,0.21)`) |
| Text base | `--text-base` | `#ffffff` | Primary copy and titles |
| Text subdued | `--text-subdued` | `#b3b3b3` | Secondary metadata, timestamps, inactive labels; also default `body` and `dialog` text |
| Text bright accent | `--text-bright-accent` | `#1ed760` | Active playback highlight, active links/states |
| Text negative | `--text-negative` | `#f3727f` | Error text |
| Text warning | `--text-warning` | `#ffa42b` | Warning text |
| Text positive | `--text-positive` | `#1ed760` | Success text |
| Text announcement | `--text-announcement` | `#539df5` | Informational/announcement text |
| Essential base | `--essential-base` | `#ffffff` | Primary icons and active borders |
| Essential subdued | `--essential-subdued` | `#7c7c7c` | Secondary icons, subtle borders, resize hairlines |
| Essential bright accent | `--essential-bright-accent` | `#1ed760` | Primary accent icon/indicator |
| Essential negative | `--essential-negative` | `#ed2c3f` | Error icons and destructive indicators |
| Essential warning | `--essential-warning` | `#ffa42b` | Warning icons |
| Essential positive | `--essential-positive` | `#1ed760` | Success icons |
| Essential announcement | `--essential-announcement` | `#1278f2` | Informational badges/indicators |
| Decorative base | `--decorative-base` | `#ffffff` | High-contrast decorative strokes |
| Decorative subdued | `--decorative-subdued` | `#292929` | Dividers, hairline separators |

Direct children of each color set receive `--parents-essential-base` equal to the parent set's `--essential-base` (`#ffffff` on base dark, `#000000` on bright accent / inverted light, etc.), which focus rings reference.

### 1.2 Encore Semantic Color Sets (under `encore-dark-theme`)

| Color set | Bg base | Bg highlight | Bg press | Text base | Text subdued | Essential subdued | Decorative subdued |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `encore-bright-accent-set` | `#1ed760` | `#3be477` | `#1abc54` | `#000000` | `#000000` | `#000000` | `#1abc54` |
| `encore-positive-set` | `#1ed760` | `#3be477` | `#1abc54` | `#000000` | `#000000` | `#000000` | `#1abc54` |
| `encore-positive-subdued-set` | `#073116` | `#093c1b` | `#0d5928` | `#96f0b6` | `#96f0b6` | `#96f0b6` | `#0a4620` |
| `encore-negative-set` | `#e91429` | `#d81326` | `#a60e1d` | `#ffffff` | `#ffffff` | `#ffffff` | `#ee3a4c` |
| `encore-negative-subdued-set` | `#590810` | `#6b0a13` | `#9b0e1c` | `#ffd2d7` | `#ffd2d7` | `#ffd2d7` | `#7b0b16` |
| `encore-warning-set` | `#ffa42b` | `#ffb656` | `#ee8800` | `#000000` | `#000000` | `#000000` | `#f18900` |
| `encore-warning-subdued-set` | `#491e00` | `#582400` | `#833600` | `#ffd97e` | `#ffd97e` | `#ffd97e` | `#652a00` |
| `encore-announcement-set` | `#0d72ea` | `#0c69d8` | `#0951a6` | `#ffffff` | `#ffffff` | `#ffffff` | `#2a86f3` |
| `encore-announcement-subdued-set` | `#052a56` | `#063368` | `#094b9a` | `#c8e0fc` | `#c8e0fc` | `#c8e0fc` | `#073c7b` |
| `encore-inverted-light-set` / `encore-inverted-set` | `#ffffff` | `#f0f0f0` | `#c7c7c7` | `#000000` | `#5a5a5a` | `#8a8a8a` | `#dedede` |
| `encore-inverted-dark-set` | `#000000` | `#141414` | `#343434` | `#ffffff` | `#939393` | `#626262` | `#1f1f1f` |
| `encore-muted-accent-set` / `encore-app-frame-set` | `#000000` | `#141414` | `#2b2b2b` | `#ffffff` | `#a9a9a9` | `#747474` | `#1f1f1f` |
| `encore-over-media-set` | `#0000008a` | `#00000094` | `#000000ad` | `#ffffff` | `#ffffff` | `#ffffff` | `#ffffff21` |

Notes on accent/surface overrides and global chrome colors (`xpui-snapshot.css`):
- `encore-inverted-light-set` / `encore-inverted-set`: `--text-bright-accent` is `#127e38` and `--essential-bright-accent` is `#169f47`.
- `encore-inverted-dark-set`, `encore-muted-accent-set`, and `encore-app-frame-set`: `--text-bright-accent` and `--essential-bright-accent` remain `#1ed760`; `encore-muted-accent-set` and `encore-app-frame-set` set elevated surfaces to `#141414` (base), `#212121` (highlight), `#0b0b0b` (press) and tinted surfaces to `#ffffff21` / `#ffffff2b` / `#ffffff3d`.
- Root grid container backdrop behind the rounded panels is `#000000`.
- Root noise texture (`--background-noise` on `:root`): a `300x300` desaturated fractal-noise SVG overlay at `0.05` opacity layered on gradient headers.
- Overlay scrollbar handle colors (Spotify overlay scrollbar theme): rest `#ffffff4d`, hover `#ffffff80`, active/drag `#ffffffb3`.
- Focus outlines: programmatic focus targets with `tabindex="-1"` on `:focus-visible` get `5px auto #3673d4` (and `main.main-view-container:focus::after` draws the same outline inset by `2px`). When the root carries the pointer-input suppression class (`no-focus-outline`), `:focus` outlines are suppressed except on Encore buttons, icon buttons, and button-styled links, and `[tabindex="-1"]:focus-visible` outlines are suppressed.

---

## 2. Typography

### 2.1 Font Stacks

Preloaded in `index.html` (`SpotifyMixUI-Regular.woff2`, `SpotifyMixUI-Bold.woff2`, `SpotifyMixUITitle-Bold.woff2`, `SpotifyMixUITitle-Extrabold.woff2`) and declared on `:root` (`xpui-snapshot.css`, `@layer encore`). Each generic fallback is wrapped in `var(--fallback-fonts, <generic>)`.

| Token | Primary family | Script fallbacks | Generic fallback |
| --- | --- | --- | --- |
| `--encore-body-font-stack` | `SpotifyMixUI` | `SpotifyMixUI-{Arab,Cyrl,Grek,Hebr,Thai}`, `DevanagariFallback` | `sans-serif` |
| `--encore-bodyMono-font-stack` | `SpotifyMixMono` | `SpotifyMixUI-{Arab,Cyrl,Grek,Hebr,Thai}`, `DevanagariFallback` | `monospace` |
| `--encore-title-font-stack` | `SpotifyMixUITitle` | `SpotifyMixUITitle-{Arab,Cyrl,Grek,Hebr,Thai}`, `DevanagariFallback` | `sans-serif` |
| `--encore-variable-font-stack` | `SpotifyMixUITitleVariable` | `SpotifyMixUITitleVariable-{Arab,Cyrl,Grek,Hebr,Thai}`, `DevanagariFallback` | `sans-serif` |

Weights declared in `@font-face` rules (`xpui-snapshot.css`):
- `SpotifyMixUI` (and Arab/Cyrl/Grek/Hebr/Thai): `400`, `700`.
- `SpotifyMixUITitle` (and Arab/Cyrl/Grek/Hebr/Thai): `700`, `800`.
- `SpotifyMixUITitleVariable` (and Arab/Cyrl/Grek/Hebr/Thai): variable weight range `100 1000`.
- `SpotifyMixMono`: `400`.
- `DevanagariFallback`: local system fonts (`Devanagari Sangam MN`, `Nirmala UI`, `Noto Sans Devanagari`) at `400`, `700`.
- Legacy `CircularSp-{Deva,Grek,Arab,Cyrl,Hebr}` families remain declared at `400`, `700`, `800`.

### 2.2 Type Scale Tokens

`encore-layout-themes` switches between the small scale (`width <= 767px`) and the medium/desktop scale (`width >= 768px`) (`xpui-snapshot.css`, `@layer encore`). Assuming root `1rem = 16px`:

| Token | Desktop (`>= 768px`) | Small (`<= 767px`) |
| --- | --- | --- |
| `--encore-text-size-smaller-3` | `0.625rem` (`10px`) | `0.5625rem` (`9px`) |
| `--encore-text-size-smaller-2` | `0.75rem` (`12px`) | `0.6875rem` (`11px`) |
| `--encore-text-size-smaller` | `0.875rem` (`14px`) | `0.8125rem` (`13px`) |
| `--encore-text-size-base` | `1rem` (`16px`) | `1rem` (`16px`) |
| `--encore-text-size-large` | `1.25rem` (`20px`) | `1.125rem` (`18px`) |
| `--encore-text-size-larger` | `1.5rem` (`24px`) | `1.25rem` (`20px`) |
| `--encore-text-size-larger-2` | `2rem` (`32px`) | `1.5rem` (`24px`) |
| `--encore-text-size-larger-3` | `3rem` (`48px`) | `2rem` (`32px`) |
| `--encore-text-size-larger-4` | `4rem` (`64px`) | `2.5rem` (`40px`) |
| `--encore-text-size-larger-5` | `6rem` (`96px`) | `3rem` (`48px`) |

### 2.3 Text Style Presets

| Class | Font stack | Size token (desktop px) | Weight | Extra |
| --- | --- | --- | --- | --- |
| `encore-text-headline-large` | Title | `larger-5` (`96px`) | `800` | `text-wrap: balance` |
| `encore-text-headline-medium` | Title | `larger-4` (`64px`) | `700` | `text-wrap: balance` |
| `encore-text-title-large` | Title | `larger-3` (`48px`) | `700` | `text-wrap: balance` |
| `encore-text-title-medium` | Title | `larger-2` (`32px`) | `700` | `text-wrap: balance` |
| `encore-text-title-small` | Title | `larger` (`24px`) | `700` | `text-wrap: balance` |
| `encore-text-title-extra-small` | Title | `large` (`20px`) | `700` | `text-wrap: balance` |
| `encore-text-body-medium` | Body | `base` (`16px`) | `400` | — |
| `encore-text-body-medium-bold` | Body | `base` (`16px`) | `700` | — |
| `encore-text-body-medium-mono` | BodyMono | `base` (`16px`) | `400` | Tabular/code/time |
| `encore-text-body-small` | Body | `smaller` (`14px`) | `400` | Standard UI copy / track title in player bar |
| `encore-text-body-small-bold` | Body | `smaller` (`14px`) | `700` | Emphasized controls / headings |
| `encore-text-body-small-mono` | BodyMono | `smaller` (`14px`) | `400` | — |
| `encore-text-marginal` | Body | `smaller-2` (`12px`) | `400` | Subtitles, timestamps, artist bylines |
| `encore-text-marginal-bold` | Body | `smaller-2` (`12px`) | `700` | — |
| `encore-text-marginal-small` | Body | `smaller-3` (`10px`) | `400` | Micro badges / counters |
| `encore-text-marginal-small-bold` | Body | `smaller-3` (`10px`) | `700` | — |

### Line breaks

A word with a slash in it, such as `Rowland/CultureWorks`, is not broken after the slash: it goes to the next line as a
whole. Seen in the running client on a podcast card of the search page at 1440 px. No module is involved, this is how
the browser breaks lines. For a word that is wider than the line this is `unconfirmed`, we break after the slash.

### 2.4 Single-line metrics

The Encore presets in `xpui-snapshot.css` use normal tracking and the natural line height of each face.
In the running client's album captures at 800×600, 1440×900 and 1920×1080 the 14 px column label
“Title” occupies a 20 px line. Its ink spans rows 5 through 14 relative to the line top.
The album, library and playlist measurements give these single-line heights in pixels.

| Face | Size → line height |
| --- | --- |
| Text | 12 → 17, 14 → 20, 16 → 22 |
| Title | 20 → 24, 24 → 29, 32 → 39, 48 → 58, 96 → 116 |

The local fonts' ascent plus descent is 1.375 em for text and 1.2 em for titles.
Rounding that sum up matches the measured lines. Other sizes, the narrow scale below 768 px and
the tracking of individual headings are **unconfirmed**. The JSON captures omit letter spacing.

---

## 3. Spacing, Control Sizes, Icon Sizes, and Borders

Evidence: `xpui-snapshot.css` (`@layer encore`, medium vs small device theme blocks).

### 3.1 Spacing Scale

| Token | Desktop (`>= 768px`) | Small (`<= 767px`) |
| --- | --- | --- |
| `--encore-spacing-tighter-5` | `2px` | `2px` |
| `--encore-spacing-tighter-4` | `4px` | `4px` |
| `--encore-spacing-tighter-3` | `6px` | `6px` |
| `--encore-spacing-tighter-2` | `8px` | `8px` |
| `--encore-spacing-tighter` | `12px` | `12px` |
| `--encore-spacing-base` | `16px` | `16px` |
| `--encore-spacing-looser` | `24px` | `20px` |
| `--encore-spacing-looser-2` | `32px` | `24px` |
| `--encore-spacing-looser-3` | `48px` | `32px` |
| `--encore-spacing-looser-4` | `64px` | `40px` |
| `--encore-spacing-looser-5` | `96px` | `48px` |
| `--encore-spacing-looser-6` | `128px` | `64px` |

### 3.2 Layout Margins and Control Sizes

| Token | Desktop (`>= 768px`) | Small (`<= 767px`) |
| --- | --- | --- |
| `--encore-layout-margin-tighter` | `24px` | `16px` |
| `--encore-layout-margin-base` | `32px` | `16px` |
| `--encore-layout-margin-looser` | `64px` | `24px` |
| `--encore-control-size-smaller` | `32px` | `32px` |
| `--encore-control-size-base` | `48px` | `48px` |
| `--encore-control-size-larger` | `56px` | `56px` |

### 3.3 Graphic / Icon Sizes and Border Widths

| Category | Token | Value |
| --- | --- | --- |
| Decorative icons (px) | `smaller-2` / `smaller` / `base` / `larger` / `larger-2` / `larger-3` / `larger-4` / `larger-5` | `12px` / `16px` / `24px` / `32px` / `40px` / `48px` / `64px` / `88px` |
| Informative icons (rem) | `smaller-2` / `smaller` / `base` / `larger` / `larger-2` / `larger-3` / `larger-4` / `larger-5` | `0.75rem` / `1rem` / `1.5rem` / `2rem` / `2.5rem` / `3rem` / `4rem` / `5.5rem` |
| Border widths | `hairline` / `thin` / `thick` / `thicker` / `focus` | `1px` / `2px` / `4px` / `8px` / `2px` |

---

## 4. Corner Radii

Evidence: `xpui-snapshot.css` (`@layer encore` and shell/component rules).

| Token / Usage | Value | Typical usage |
| --- | --- | --- |
| `--encore-corner-radius-smaller` | `2px` | Small tags, badges, progress tracks |
| `--encore-corner-radius-base` | `4px` | Cover thumbnails, track rows, menu items, compact buttons |
| `--encore-corner-radius-larger` | `6px` | Cards, add-account dialog list rows |
| `--encore-corner-radius-larger-2` | `8px` | Main layout panels (left sidebar, main view, right sidebar), dialogs, context menus |
| `--encore-corner-radius-larger-3` | `16px` | Large cards, banners |
| `--encore-border-radius-rounded` | `9999px` | Pill buttons, chips, circular play buttons (`50%` also used on square avatars/buttons) |
| Scrollbar handle (`--os-handle-border-radius`) | `10px` | OverlayScrollbars Spotify theme |

---

## 5. Shadows, Opacities, and Interactive Scales

Evidence: `xpui-snapshot.css`, `6438.css`, `1942.css`, `dwp-panel-section.css`, `dwp-whats-new-feed.css`, `xpui-routes-episode.css`, `xpui-routes-search.css`, `xpui-routes-your-library-x.css`.

| Token / Pattern | Value | Usage |
| --- | --- | --- |
| `--encore-overlay-box-shadow` | `0 4px 12px 0 #0000004d` | Standard popover/overlay elevation |
| `--encore-overlay-drop-shadow` | `0 4px 6px #0000004d` | Drop-shadow filter on SVG/overlay elements |
| `--encore-focus-box-shadow` | `0 3px 0 0` | Underline-style focus ring |
| Context menu / elevated popover | `0 16px 24px #0000004d, 0 6px 8px #00000033` | Context menus, floating popovers, library sort popover |
| Floating play button / card hover | `0 8px 8px #0000004d` | Card action buttons |
| Cover art hero shadow | `0 4px 60px #00000080` | Entity header cover artwork |
| Add-account dialog shadow (`--add-account-dialog-shadow`) | `0 4px 40px #0000004d` | Add-account modal dialog (`xpui-snapshot.css`) |
| Episode / What's New cover shadow | `0 4px 28px #000000cc` | Episode and What's New cover artwork thumbnails |
| Focus ring inset | `inset 0 0 0 2px #ffffff` (or `--text-bright-accent` / `--essential-subdued`) | Keyboard focus rings on dark surfaces |
| `--encore-opacity-disabled` | `0.3` | Disabled Encore controls (`cursor: not-allowed`) |
| `--encore-opacity-active` | `0.7` | Pressed Encore controls |
| `--encore-button-hover-scale` | `1.04` | Primary Encore button hover scale (gated behind `prefers-reduced-motion: no-preference`; returns to `1` on `:active` or disabled) |

---

## 6. Motion, Accessibility, and Directionality

Evidence: `xpui-snapshot.css`, `dwp-top-bar.css`, and 99 unpacked stylesheets (41 contain `prefers-reduced-motion` rules; 49 contain `[dir=rtl]` overrides).

### 6.1 Encore Motion Tokens

| Token | Value | Usage |
| --- | --- | --- |
| `--encore-shortest-1` | `50ms` | Micro feedback |
| `--encore-shortest-2` | `100ms` (`0.1s`) | Fast hover/state changes |
| `--encore-shortest-3` | `150ms` (`0.15s`) | Resize handles, Encore button transitions |
| `--encore-shortest-4` | `200ms` (`0.2s`) | Scrollbar fade, overlay exit (`--encore-productive-exit-duration`) |
| `--encore-short-1` | `250ms` (`0.25s`) | Overlay enter, top bar background color transition |
| `--encore-short-2` | `300ms` (`0.3s`) | Standard panel/opacity transitions |
| `--encore-productive` | `cubic-bezier(0.3, 0, 0, 1)` | Default standard Encore transition |
| `--encore-productive-decelerate` | `cubic-bezier(0, 0, 0.2, 1)` | Enter transitions (`--encore-productive-enter`: `0.25s` + this curve) |
| `--encore-productive-accelerate` | `cubic-bezier(0.8, 0, 1, 1)` | Exit transitions (`--encore-productive-exit`: `0.2s` + this curve) |

### 6.2 Frequent Component Curves and Durations

| Curve / Duration | Value | Common uses |
| --- | --- | --- |
| Standard hover/opacity curve | `cubic-bezier(0.3, 0, 0.4, 1)` | Button/card hover fades (most frequent curve in CSS: 69 occurrences) |
| Smooth ease-in-out curve | `cubic-bezier(0.6, 0, 0.7, 1)` | Secondary transitions (44 occurrences) |
| Fast decelerate | `cubic-bezier(0.16, 1, 0.3, 1)` | Dialog/panel reveals |
| Panel spring overshoot | `cubic-bezier(0.47, 0, 0.23, 1.38)` | Main view / cinema panel slide transitions (`0.5s`) |
| Common durations | `0.15s`, `0.2s`, `0.22s`, `0.25s`, `0.3s`, `0.4s`, `0.5s` | Hover (`0.15s–0.2s`), top-bar fade (`0.25s` bg / `0.4s` opacity in `dwp-top-bar.css`), panel slide (`0.5s`) |

### 6.3 Reduced Motion, High Contrast, and RTL

- **Reduced motion**: Under `@media (prefers-reduced-motion: reduce)`, CSS view-transition pseudo-elements disable animations globally (`animation: none !important`), and route/panel transitions disable opacity/transform animations. Smooth scrolling on the main view container, Encore button hover scale (`1.04`), and toggle/drawer transforms are opted in only under `@media (prefers-reduced-motion: no-preference)`.
- **High contrast**: Under `@media (prefers-contrast: more)`, scrollbar color switches to `#ffffff transparent` and secondary text contrast is raised (`xpui-snapshot.css`).
- **Right-to-left (`[dir=rtl]`)**: Layout margins, padding, borders, and resize handles use CSS logical properties (`inset-inline-start/end`, `margin-inline-*`, `padding-inline-*`). Horizontal `translateX` animations (sidebar slides, cinema slides, drawer offsets, menu item slide-ins) invert their sign under `[dir=rtl]`.

---

## 7. Z-Order Hierarchy

Evidence: `xpui-snapshot.css`, `dwp-top-bar.css`, `dwp-feedback-bar.css`, `dwp-watch-feed-view-container.css`, `xpui-root-dialogs.css`, `6438.css`, `8140.css`.

| Layer / Token | `z-index` | Element(s) |
| --- | --- | --- |
| Video player base (`--video-player-z-index`) | `0` (+1..+3 for overlays) | Embedded video player surface (`8140.css`) |
| Page top bar (`--top-bar-z-index`) | `1` | Sticky page header inside main view (`dwp-top-bar.css` and route sheets) |
| Main view vertical scrollbar | `calc(var(--top-bar-z-index) + 1)` (`2`) | Main view scroll container vertical scrollbar |
| Left sidebar grid area (`--left-sidebar-grid-area-z-index`) | `4` | Desktop left sidebar (`Your Library`) and lyrics cinema overlay (`Root__lyrics-cinema`) |
| Above-everything-except-NPB (`--above-everything-except-now-playing-bar-z-index`) | `5` | Full-area overlay spanning `global-nav / main-view` across `left-sidebar / right-sidebar` |
| Now Playing bar (`--now-playing-bar-grid-area-z-index`) | `6` (`+1` above layer 5) | Bottom player bar (stays above cinema/panels); watch-feed container also uses `--watch-feed-z-index: 6` (+1/+2 for controls) |
| Above-everything grid area (`--above-everything-grid-area-z-index`) | `7` | Full-window grid overlays above player bar |
| Onboarding search overlay (`--onboarding-search-grid-area-z-index`) | `8` (`+1` above layer 7) | Onboarding search focus overlay |
| Legacy feedback bar / dialog | `102` / `104` | Legacy feedback bar (`102`, `dwp-feedback-bar.css`), legacy `.dialog` (`104`, `xpui-snapshot.css`) |
| Local tooltip layer | `1000` | Concerts/debug local animated tooltips (`6438.css`, `xpui-debug-window-contents.css`) |
| Encore header wrapper / app sidebar & banner | `1020` / `1030` | Encore shell chrome (`xpui-snapshot.css`) |
| Encore modal backdrop | `1040` | Semi-transparent backdrop (`#00000080`, `xpui-snapshot.css`) |
| Encore dialog (`--encore-z-index-dialog`) | `1050` | Modal dialogs, full-screen dialogs, snackbars |
| Menu button above dialog | `1051` | Mobile/compact menu toggle button (`.menu-button`) |
| Encore popover (`--encore-z-index-popover`) | `1060` | Context menus, standard Encore tooltips, overlay portals, popovers |
| Skip link (`--encore-z-index-skiplink`) | `9999` | Accessibility skip-to-content link; offline/grayscale lockout overlay |
| Root portal overlay / modal backdrop | `10000` | Top-most root dialogs (`xpui-root-dialogs.css`), toast confirmation overlay |
| Body overlay scrollbar | `99999` | Document body overlay scrollbar |

---

## 8. Breakpoints

Evidence: `xpui-snapshot.css` (`@media` and `@container main-view-grid-area`), module `58870`.

### 8.1 Viewport Media Breakpoints

| Width / Height | Role |
| --- | --- |
| `width <= 479px` / `>= 480px` | Extra-compact / mobile-narrow threshold |
| `width <= 767px` / `>= 768px` | Primary Encore layout theme switch (small vs medium/desktop scale) |
| `width <= 992px` / `>= 992px` | Mid-desktop layout breakpoint |
| `width >= 1024px` | Wide desktop layout threshold |
| `width >= 1199px` / `>= 1280px` | Extra-wide desktop layouts (column counts, cinema layouts) |
| `height <= 132px`, `133px..170px`, `>= 171px`, `<= 768px` | Mini-player / compact window height rules |

### 8.2 Main-View Container Breakpoints (`main-view-grid-area`)

Module `58870` registers three responsive width tiers on the `<main>` container (`0`, `600`, `1024`), while `xpui-snapshot.css` computes `--content-spacing` from `--main-view-grid-width` (`100cqw` when container width `> 0`, falling back to `calc(100vw - 720px)`):

| Tier | JS width range (`58870`) | CSS container rule (`xpui-snapshot.css`) | `--content-spacing` |
| --- | --- | --- | --- |
| Small | `0 .. 599px` | `width > 0` and `width <= 600px` | `16px` |
| Medium | `600 .. 1023px` | `601px .. 1023px` (default clamp formula) | `clamp(16px, 16px + (var(--main-view-grid-width) - 600px) / 424 * 8, 24px)` |
| Large | `>= 1024px` | `width >= 1024px` | `24px` |

---

## 9. Shell & Component Layout Sizes

Evidence: `xpui-snapshot.css`, `dwp-top-bar.css`, `xpui-routes-search.css`, modules `58870`, `52016`, `79489`, `73190`.

| Element / Token | Value | Notes |
| --- | --- | --- |
| Outer grid gap & padding (`--panel-gap`) | `8px` | Set inline on root shell alongside `--zoom-level` (`58870`); applied as grid `gap` and `padding` |
| Now-playing bar height (`--now-playing-bar-height`) | `72px` (`54px` with `enableNPBNext`) | Default desktop height is `72px`. Switches to `54px` when remote-config flag `enableNPBNext` (default `false`, module `52016`) is enabled — **running account flag value must be read later** |
| Page top bar height | `64px` | Sticky/overlay header inside main view (`dwp-top-bar.css`) |
| Content max width (`--content-max-width`) | `1955px` | Root default (`1200px` on search page sections, `xpui-routes-search.css`) |
| Encore sidebar base width (`--encore-sidebar-base-width`) | `200px` | Encore design-system default (`xpui-snapshot.css`) |
| Left sidebar width property (`--left-sidebar-width`) | `232` (unitless CSS `@property`, `inherits: false`) | Overridden dynamically at runtime by the JS sidebar controller (`58870`, `79489`) and multiplied by `1px` |
| Right sidebar width property (`--right-sidebar-width`) | `0` (unitless CSS `@property`, `inherits: false`) | Set dynamically at runtime (`58870`, `73190`); `24` (`24px`) when the right sidebar is in its `Disabled` state |
| Resize bar hit area (`LayoutResizer__resize-bar`) | `8px` (`var(--panel-gap)`) | Hairline visual indicator is `1px` wide, `calc(100% - 16px)` tall, `1px` radius |
| Overlay scrollbar thickness (`--os-size`) | `8px` | Minimum thumb height `--os-handle-min-size: 30px`, radius `10px` |
| Tracklist index column (`--tracklist-index-column-width`) | `16px` default / `36px` expanded | `16px` fallback in normal rows; `36px` when index column carries an extra indicator (`xpui-snapshot.css`) |
| Unsupported-browser banner top offset | `50px` | Top padding added to root grid container when unsupported-browser banner is open (`58870`, `xpui-snapshot.css`) |

### Standard entity header measurements

In `1942.css` the main panel width between 600 and 1024 px interpolates the cover
from 128 to 232 px and the height limits from 186 to 276 px and 186 to 336 px.
The header uses 30% of the window height within these limits. Module `42819`
steps the title size down until it fits and allows wrapping at the minimum.
The album and playlist captures at 800×600 and 1440×900 have a 128 px cover
at y = 106 and a 186 px header. At 1920×1080 the cover is 232 px at y = 132
and the header is 324 px. The intermediate widths are unconfirmed in the running client.

### Header grain

The root texture described above is subtle in the isolated album and playlist
captures at 800×600, 1440×900 and 1920×1080. In unobstructed 92 px horizontal
strips near the top of the header, median green-channel standard deviation was
below one level on the 8-bit scale. This includes gradient dithering. The
relative contributions of dithering and the noise layer remain unconfirmed.

The texture is the lowest layer, below the gradient (`31583`, `29162`, style sheet). Without a palette both the
header and the 232 px below it are the plain color, the texture and a gradient: clear to black at 50 % on the header,
then black at 60 % to the opaque page color. The Home header is the same as the part below. So the texture has no
edge: the gradient has covered it by the time it ends. With a palette the header gradient is opaque and hides the
texture; below, 30 % of it would show at the top. We leave that out, it is less than half a level.

How strong it is follows from pages whose color is known: `#dc148c` comes out as 218, 24, 140 at the top of a genre and
`#383030` as 59, 51, 51 on a profile. That is 3.2 % of a gray of 157 over the color, the same for both.

Measured on the Home capture at 1440×900, in the margin of the page: the noise has a standard deviation of 0.25 to 0.5
levels down to the last row of the 256 px, and every row after it is exactly 18, 18, 18.

### Sizes of our own

These are not from the official client. They are in `gravify-ui/src/theme.rs`.

| What | Points |
| --- | --- |
| The line at the open page of the library | 3 x 26, round, at the left edge of the row |
| The head as the sign to play on a cover, on a cover with a sign of 32, in a row | In the place of a circle of 32, 43, 21 |
| The icon in the menu button, and the button | 30, and 66 x 40 |
| From that icon to the dots, and from them to the arrow back | 8, and at least 14. The arrows stand 6 further right than without the icon |
| Grave on an empty page, in a panel, in a small place | 116, 80, 60 |
| The eyes while something loads | 32 each, 31 from one middle to the other |
| Grave at the start, and in a small window | 96, 72 |

The icon next to the clock has three pictures for a dark and three for a light taskbar, at 16, 20, 24 and 32 px: his
eyes are open while a song plays and closed otherwise, and offline the lines beside him are broken and all is grey.
`assets/icon/generate.py` makes them.

## 10. Our own: line and light

Not from the official client. The theme gravify uses these, the original does not. In `crates/gravify-ui/src/widgets/eye.rs`
and `theme/backdrop.rs`.

| What | Value |
| --- | --- |
| Handle ("eye") | 5 x 16, corners 1.6, leaning 12.5 degrees to the right. In the accent on the line of the song, in the color of text on volume and settings |
| In the switch of 42 x 24, in the one of 28 x 16 | 6 x 18, 4 x 12 |
| The same in a switch that cannot be used | Four times as strong as the switch around it, in the small one twice |
| Along the edge of the miniplayer | An even line of 2 without a handle, as in the original. There is no room for more |
| Between the handle and the line | 3 |
| Line of the song: not heard, loudest, not known | 3, 11, 4 |
| Line of volume and settings | 4 |
| Line behind the handle, in front of it | Text color, text color at 20 % |
| Shortcut, open row of the library | 40 % to 22 % of the cover, whose brightness is raised to 60 % (75 % on light grounds), 60 % to 30 % of its dark tone (brightness 30 to 42 %). On light grounds the open row keeps the grey of the other themes, the tone was too faint there |
| Under the player in full screen | The dark ground of pictures at 50 %, at 80 % over a picture or the views of the official client. Text on it is white in light schemes too. The right panel is as dark while it is open there |
| Light, at 1440 x 900 | Three ovals: 480 x 260 around (44, 900) at 55 %, 1500 x 620 around (300, 960) at 72 %, 1100 x 440 around (1300, 960) at 63 % with the hue 25 degrees further. All reach nothing at about three quarters of their size |
