# Images, Color Extraction, and Motion Specification

Clean-room specification of image sizing, CDN optimization, placeholders, fade-ins, color extraction, shared motion patterns, and reduced-motion behavior in the official Windows desktop client, derived from `xpui` version `1.3.14.3042`.

**Evidence**. The handler and module descriptions are code observations. Other runtime behavior remains unconfirmed. See [live flags](./live-flags.md) for the configuration sample.

---

## 1. Image Sizing, Selection, and CDN Optimization

Evidence: `89694`, `97117`, `7882`, `74956`, `73419`, `50003`, `62179`, `43395`.

### 1.1 URI Resolution & Mosaic Sizing
- `spotify:image:<hex>` -> `https://i.scdn.co/image/<hex>`.
- `spotify:mosaic:<id1>:<id2>:...` -> `https://mosaic.scdn.co/<desiredMosaicSize>/<concatenatedIds>` (default `desiredMosaicSize: 300`; PiP video canvas requests `640`).
- A playlist without a picture of its own arrives as `spotify:mosaic:` with the ids of four covers, 40 digits each, in the
  answers for a profile, for its list of all public playlists and for what it follows. Seen in the running client on the
  own profile and on its list of playlists: the cards load `https://mosaic.scdn.co/300/…` and draw it at 200 px (window
  1440 px wide) and 172 px (1920 px). The library and the shortcuts of Home use 640, the list of recents 64.

### 1.2 Source Selection & HiDPI Scaling
- **Source picker**: Given a list of candidate images (`url`, `width`, `height`, optional `label`), picks:
  1. Single candidate directly when length is `1`.
  2. Exact `desiredLabel` match (e.g., `"standard"`, `"small"`) if provided and found.
  3. Closest pixel-area match minimizing `max(imageArea, targetArea) / min(imageArea, targetArea)` (default `desiredSize: 300` when zero or omitted in the URL helper, `Number.MAX_SAFE_INTEGER` in the raw selector).
- **HiDPI (`2×`) multiplier**: When not in data-saver/offline mode and `devicePixelRatio > 1` (or media query `min-device-pixel-ratio: 1.5` matches), multiplies `desiredSize` by **`2`**. In the optimizer context, scales desired width/height by `Math.max(devicePixelRatio, 1)` (forced to `1` when `navigator.connection.saveData === true`).

### 1.3 Requested Image Sizes by UI Surface
Summary of explicit `desiredSize` / `estimatedRenderSize` targets across the desktop app:

| Requested Size (logical px) | Surfaces / Usage |
| --- | --- |
| **`16 px`** | Tiny inline badges / secondary stream (Dodo) bar icons |
| **`24 px`** | Mini user/artist avatars in headers, pills, attribution chips, inline badges |
| **`40 px`** | Track-row cover thumbnails, Friend Activity avatars |
| **`48 px`** | Queue rows, Library sidebar rows, Home shortcut thumbnails |
| **`64 px`** | Small cover previews (`desiredLabel: "small"`) |
| **`92 px` / `96 px`** | Card hero image (`estimatedRenderSize: 92`) and 1D card header (`96`) |
| **`300 px`** | Standard entity cards (Home, Search, Discography), default mosaic size |
| **`320 px`** | Artist/profile circular avatars & dialogs |
| **`384 px`** | Right-sidebar Now Playing View panel artwork |
| **`600 px` – `640 px`** | Page headers (Album, Playlist, Artist, Show), Now Playing fullscreen/Cinema artwork, Document PiP mini player, `MediaSession` artwork |
| **`10000 px`** | Full-resolution lightbox / cover zoom views (selects largest available source) |

### 1.4 CDN Size Variants & Flag-Gated Rewriting
- Recognized CDN hosts: `https://i.scdn.co/image/...` and `https://image-cdn-*.spotifycdn.com/image/...` (`<8-hex collectionId><8-hex sizeCode><hash>`).
- Standard collection variant widths (both JPEG `defaultGroup` and `webp` size codes):
  - **Album covers (`ab67616d`), Playlists (`ab67706c`), Podcasts (`ab676563`), Audiobooks (`ab676663`)**: **`64`**, **`300`**, **`640`**.
  - **Artist avatars (`ab676161`), Author avatars (`ab671e2d`)**: **`160`**, **`320`**, **`640`**.
  - **Artist gallery (`ab676167`)**: **`64`**, **`200`**, **`640`**, **`1000`**, **`2660 × 1140`**.
  - **User profiles (`ab677570`)**: **`64`**, **`300`**.
- **Feature flags**:
  - `enableRewriteImageSrcForPlatform` (default `false`, `live: false`): Rewrites matching CDN HTTP URLs (`i.scdn.co` / `image-cdn-*.spotifycdn.com`) to `spotify:image:<collectionId><sizeCode><hash>` URIs for native platform handling.
  - `enableGenericImageComponentSrcOptimization` (default `false`, `live: false`): Enables automatic size-code rewriting inside the shared Image component using `estimatedRenderWidth` / `estimatedRenderHeight`.
  - `image2OptimizerAllowlistedCollectionIdsBitmask` (default **`255`**, `live: 255`): Bitmask selecting which of the 23 collection IDs (bits `0..22`) may be rewritten (`255` covers bits `0..7`: Album Cover, Playlist, Artist Avatar, Podcast Cover, Audiobook Cover, Author Avatar, Artist Gallery, User Profile).

---

## 2. Placeholders and Fade-In Behavior

Evidence: `93980`, `62179`, `86487`, `xpui-snapshot.css`.

- **Core Image component**:
  - Renders `<img draggable="false">` with `object-fit: cover; object-position: center center` and optional `border-radius` (cards use `loading="lazy"` by default; dialogs/priority headers use `loading="eager"`).
  - **Automatic unoptimized fallback**: If an optimized URL fires `onError`, retries once with the original unmodified `src` before entering `data-image-status="error"`.
  - **Placeholder fallback**: When `src` is missing or enters `"error"`, renders its child fallback component (entity-specific icon such as music note / user / album / age-restricted icon at `xxxlarge` inside the card placeholder container).
  - **Static skeleton placeholder assets** bundled in `xpui`: `tracklist-placeholder.webp`, `tracklist-placeholder-compact.webp`, `ylx-row-placeholder.webp`, `ylx-compact-row-placeholder.webp`, `ylx-artist-row-placeholder.webp`.
- **Fade-In Animation** (`fadeIn={true}`):
  - Active only inside `@media (prefers-reduced-motion: no-preference)`. Starts at `opacity: 0; will-change: opacity`.
  - **Cache-hit bypass**: In `useLayoutEffect`, if `img.complete === true` on mount, disables fade-in immediately so cached images render instantaneously without flashing.
  - **Loaded transition**: When `data-image-status="loaded"`, animates `opacity: 0 -> 1` with **`var(--image-fade-in-duration, 250ms)`** and **`var(--image-fade-in-easing, ease-out)`** (`animation-iteration-count: 1`, `animation-fill-mode: forwards`).

---

## 3. Color Extraction

Evidence: `14708`, `91275`, `43967`, `11387`, `home.md`.

- **Server-side extraction (primary)**: Spotify Desktop does **not** run client-side canvas pixel quantization in XPUI; it reads pre-extracted colors either inline on GraphQL entity responses (`coverArt.extractedColors`, `images.items[0].extractedColors`) or via batch GraphQL query **`fetchExtractedColors`** (SHA-256 `36e90fcaea00d47c695fce31874efeb2519b97d4cd0ee1abfb4f8dc9348596ea`, variables `{ imageUris: string[] }`, optional `__x-geo-country` header).
- **Returned palette structure**: Each `ExtractedColors` object provides three hex colors (`colorRaw`, `colorDark`, `colorLight`), each with an `isFallback` boolean (batch query `14708` marks the combined result `isFallback: true` only when all three have `isFallback: true`):
  - Entity cards / headers (`album`, `show`, `playlist`, `track`) prefer `colorDark.hex` when `!colorDark.isFallback` (setting `--card-color` or header background tint).
  - Home shortcuts hover background (`ShortcutsColorProvider`) fetches `fetchExtractedColors` for all shortcut image URLs, caches results in memory per URL, and applies `colorRaw.hex` (falling back to `#535353` when `isFallback` is true or on request error; see [home.md](./home.md) for the `256px` Home header gradient).
- **Header colors** (album, artist, playlist, show, episode, audiobook, track; confirmed in captures of the running client at 800x600, 1440x900 and 1920x1080):
  - The dark theme of the dynamic color set of the picture (`dynamicColors`, or `visualIdentity.squareCoverImage` of an album and `visualIdentity.wideFullBleedImage` of an artist) gives two colors: `minContrast.backgroundBase` at the top of the header and `higherContrast.backgroundBase` at its end. The gradient is linear between them. `higherContrast.textSubdued` colors the quiet part of the facts line on playlists.
  - Below the header the end color lies over the page at 70 % and is gone 174 px further down.
  - A page without such a set (Liked Songs, profiles, genres) starts with its own color, ends the header at half the light of that color, and lays 40 % of the color over the page below, gone after 232 px. Fine grain lies over these.
  - The top bar that appears while scrolling has the end color of the header. Without a palette it is the plain color of the page under black at 60 %, not the 50 % at the end of the header (seen on a scrolled profile: `#383030` becomes `#161313`).

---

## 4. Shared Motion Tokens and Patterns

Evidence: `64849`, `21246`, `574`, `92611`, `14254`, `xpui-snapshot.css`, `tokens.md`.

### 4.1 Encore Motion Tokens
- **Durations**:
  - `--encore-shortest-1`: **`50 ms`**
  - `--encore-shortest-2`: **`100 ms`**
  - `--encore-shortest-3`: **`150 ms`**
  - `--encore-shortest-4`: **`200 ms`** (`--encore-productive-exit-duration`)
  - `--encore-short-1`: **`250 ms`**
  - `--encore-short-2`: **`300 ms`**
- **Easing curves**:
  - `--encore-productive`: **`cubic-bezier(0.3, 0, 0, 1)`**
  - `--encore-productive-decelerate`: **`cubic-bezier(0, 0, 0.2, 1)`**
  - `--encore-productive-accelerate`: **`cubic-bezier(0.8, 0, 1, 1)`**
  - `--encore-productive-enter`: `250 ms cubic-bezier(0, 0, 0.2, 1)`
  - `--encore-productive-exit`: `200 ms cubic-bezier(0.8, 0, 1, 1)`
- **Shared panel/sheet Framer Motion presets**:
  - Enter: **`200 ms`**, `cubic-bezier(0.9, 0, 0, 1)`
  - Exit: **`300 ms`**, `cubic-bezier(0.5, 0, 0.3, 1)`

### 4.2 Component Motion Patterns
- **Page & Header Transitions**:
  - Main route navigation swaps content immediately without a full-page crossfade; Document PiP layout transitions use `document.startViewTransition` when supported.
  - Sticky entity top-bar titles and scroll-linked header fades use `@supports (animation-timeline: view())` (`entry-crossing entry 40%` / `100px`) or opacity transitions (`160 ms`–`220 ms ease-out`).
  - Top feedback/error bar slides down from `y: -50px` to `0` (`250 ms` enter, `200 ms` exit).
  - Animated `react-modal` dialogs slide `translateY(-25%) -> translateY(0)` (`300 ms ease-out`) with overlay opacity `300 ms linear`; snackbars fade opacity over **`225 ms` enter** and **`195 ms` exit** (`cubic-bezier(0.4, 0, 0.2, 1)`).
- **Button Hover Scale**:
  - Encore legacy buttons transition over **`50 ms`** (`--encore-shortest-1`), scaling to **`--encore-button-hover-scale: 1.04`** on `:hover` (under `prefers-reduced-motion: no-preference`) and returning to `scale(1)` on `:active` / `:disabled`.
  - Interactive chip icons scale to **`1.17`** over **`50 ms`** (`--encore-shortest-1`) on hover/focus-visible.
- **Card Hover & Play Button Lift**:
  - Standard entity card Play button: resting state `opacity: 0`, `pointer-events: none`, positioned `bottom: 8px; inset-inline-end: 8px`, `transform: translateY(8px)`, `box-shadow: 0 8px 8px #0000004d`. On card hover/focus-within (or while playing), lifts to `translateY(0)` and `opacity: 1` over **`200 ms ease-out`** (under `prefers-reduced-motion: no-preference`).
  - Top Result / large card Play button: positioned `bottom: 20px; inset-inline-end: 20px`, `translateY(8px) -> 0` over **`300 ms`**.
- **Playing Equalizer**:
  - **Bitmap equalizer** (track rows, Home shortcuts, Library, and `12 × 12 px` new Listening Activity live indicator): Default **`14 × 14 px`**. Uses `images/equaliser-animated-green.gif` (`24 × 24 px`, 30 frames at **`30 ms`** per frame, `900 ms` loop) or `images/equaliser-animated-white.gif` (`75 × 75 px`, 127 frames at **`30 ms`** per frame, `3810 ms` loop) while playing; switches to static `images/equaliser-green.svg` / `equaliser-white.svg` when paused, inactive, under reduced motion, or (for the default focus-aware wrapper `21246.e`) while the window is unfocused.
  - **CSS loading spinner pause**: Pending-request spinners such as the Jam Listen Along banner spinner pause child animations via `animation-play-state: paused` inside `@media (prefers-reduced-motion: reduce)`.
- **Skeleton Shimmer**:
  - Overlay pseudo-element (`:after`, `position: absolute; inset: 0`) with `background-image: linear-gradient(90deg, #0000, #ffffff1a, #0000)` translating `translate(-100%) -> translate(100%)` over **`2s infinite`** — enabled **only** inside `@media (prefers-reduced-motion: no-preference)`.
- **Accordion & Progress Indicators**:
  - Accordions and progress bar fills transition over **`300 ms`** (`--encore-short-2`, `--encore-productive` for chevron rotation).

---

## 5. Reduced Motion (`prefers-reduced-motion: reduce`)

Evidence: `52440`, `574`, `21246`, `xpui-snapshot.css`.

The client honors the OS reduced-motion setting both in CSS (`@media (prefers-reduced-motion: reduce)` / `no-preference`) and in JavaScript via a `matchMedia("(prefers-reduced-motion: reduce)")` hook:
1. **Shimmer & image fade-in disabled**: Skeleton loading placeholders remain static solid fills (no `2s` sliding highlight gradient), and `fadeIn` image opacity transitions (`250 ms ease-out`) are omitted.
2. **Equalizer & spinners static**: Bitmap equalizers render static SVG (`equaliser-green.svg` / `equaliser-white.svg`) instead of animated GIFs; reduced-motion spinner rules set `animation-play-state: paused`.
3. **Modals instant**: `react-modal` strips enter/exit slide-and-fade classes and sets `closeTimeoutMS: 0`.
4. **Reduced hover motion**. With CDP emulating reduce, the player Play button had no hover scale. Card Play still changed from translateY(8px) to zero and opacity 0 to 1. The transition duration was zero. Chip behavior remains unconfirmed.
5. **Scroll-linked & smooth scrolling disabled**: `scroll-behavior: smooth`, view-timeline scroll animations, accordion/toggle/progress transitions, and decorative entrance keyframes are omitted or set to `animation: none` / `transition: none`.

---

## 6. Open / Unconfirmed Points

- Whether Windows "Show animations in Windows" OS toggle directly drives Chromium's `prefers-reduced-motion: reduce` media query inside the official desktop CEF shell (`running client: unconfirmed`).

## CDP wheel comparison on Windows 1.3.14.3042

The Home scroll viewport had computed scroll-behavior auto and overflow-y scroll at 1440 × 900, scale 1. No lab process command line included a scroll switch. No smooth-scroll setting was exposed in the client display settings or the inspected CEF page. The native CEF preference is **unconfirmed**. Windows SystemParametersInfo returned client-area animation on, smooth listbox scrolling on, and three lines per wheel notch. The renderer reported prefers-reduced-motion false.

The operator sampled scrollTop with requestAnimationFrame and counted wheel events. Input.dispatchMouseEvent with deltaY 120 delivered a single event and advanced 120 CSS px in one sample. Input.synthesizeScrollGesture with a mouse source and yDistance −120 gave the following results.

| Requested speed | Wheel events | Changed frames | Distance | First to last changed frame |
| --- | ---: | ---: | ---: | ---: |
| 400 px/s | 65 | 67 | 120 px | 299 ms |
| 1200 px/s | 23 | 22 | 120 px | 100.2 ms |

The two ramps followed the injected speeds approximately linearly. Neither CDP test measured the native input path. Use the posted-message results below for Windows. A native notch's distance, duration and easing remain **unconfirmed**.

For a separate two-minute manual check, use a detented mouse in the isolated client at 100% zoom with the same Windows settings. Get desktop-input permission first. On a long static page away from its ends, log wheel event timestamps, deltaY and deltaMode, plus performance.now() and scrollTop each animation frame. Record 200 ms of baseline and 1 s after one downward notch. Repeat twice after settling, then repeat upward. Compare the median displacement and first-to-last motion time. Plot normalized displacement against elapsed time to distinguish a step, a linear ramp and easing. Keep raw samples in the lab directory.

## Renderer checks on Windows 1.3.14.3042

The §2 image elements showed 250 ms ease-out fades on first navigation. All six known loaded sources were complete and lacked that fade on return. Changing the mounted page from scale 1 to 2 did not change currentSrc. This does not establish selection on a cold HiDPI launch. The §3 Home gradient was 256 px high and changed over one second on shortcut hover. The §4.2 player Play hover reached 1.04 scale in 50 ms. A standard card Play button lifted 8 px and faded in over 200 ms ease-out. Delaying search suggestions exposed repeating 2000 ms shimmer keyframes from −100% to +100%. Emulating reduce removed those animations. Windows settings were unchanged.

The §4.2 active album row showed a 14 × 14 CSS px equalizer GIF during muted playback at 1920 × 1080, 1440 × 900 and 800 × 600. No equalizer image remained in that row in the paused sample. Animation frame time and the blur state remain unconfirmed in the running client.

**How the bars move**, measured from the frames of the green file: 30 frames of 30 ms each, repeated without a pause,
so one round takes 900 ms. Four bars of 4/24 of the width stand on the lower edge, at 1, 7, 13 and 19 24ths. Their
heights in 24ths, frame by frame:

| Bar | Heights |
| --- | --- |
| 1 | 14 15 16 14 16 17 18 19 21 22 23 24 24 24 23 22 20 15 11 8 5 4 3 3 4 4 6 8 11 13 |
| 2 | 24 23 22 20 17 13 10 6 4 3 3 4 4 5 7 9 12 14 15 16 16 16 16 17 18 20 21 22 23 24 |
| 3 | 13 9 6 4 3 3 3 4 5 7 9 12 14 15 15 16 16 16 17 18 20 21 22 23 24 24 23 22 21 17 |
| 4 | 20 21 22 23 23 24 23 22 20 17 13 9 6 4 3 3 3 4 5 7 9 12 14 15 16 16 16 16 17 18 |

The still picture has bars of 2/14 without a margin, 4/14 apart, with heights of 10, 14, 4 and 7
fourteenths. A paused row shows its number in green, not the still picture (`46817`: the bars belong to a playing row).
The row in Friend Activity keeps moving for 3.6 s without the focus after a change (`60386`); ours stops at once.

## Windows wheel behavior through the native window

Measured on Windows desktop 1.3.14.3042 at 96 DPI and 100% zoom. The operator posted WM_MOUSEWHEEL to Chrome_WidgetWin_1 and Chrome_RenderWidgetHostHWND with the screen coordinates of a point in the Home scroll viewport. Both delivered a wheel event at the intended point. A capture listener recorded wheel deltas and requestAnimationFrame sampled scrollTop, scrollLeft and the slider. Windows SPI_GETWHEELSCROLLLINES returned 3. These are posted Windows messages. No physical mouse was moved.

### Distance and timing

| Input | Renderer delta | Net displacement | Last changed sample after first event |
| --- | --- | ---: | ---: |
| +120 | Y −100 | −100 px | 185 ms |
| −120 | Y +100 | +100 px | 188 ms |
| +30 or −30 | Y −25 or +25 | ∓25 px | 176–177 ms |
| Three +120 at 60 ms spacing | Three Y −100 | −300 px | 285 ms |
| Four +30 at 60 ms spacing | Four Y −25 | −100 px | 364 ms |
| WM_MOUSEHWHEEL +120 / −120 over a shelf | X +100 / −100 | +100 / −100 px | 185 ms |
| Shift + WM_MOUSEWHEEL −120 over the same shelf | Y +100 with Shift | +100 px horizontally | 185 ms |

With this Windows setting, multiply a vertical message delta by −100/120. Preserve fractional notches. Other system line counts are unconfirmed. Over the volume bar, −120 arrived as Y +100 and left the muted slider at zero. The nonzero step was not tested in this pass. Ctrl +120 left the page stationary and increased devicePixelRatio from 1 to 1.1. Ctrl −120 restored 1.

### Curve for the UI implementation

A single notch fits **cubic-bezier(0.42, 0, 0.58, 1)** over about **197 ms**. A fit to frame timestamps allowing the start to precede event delivery by 4–7 ms had at most 0.7 px error for the individual vertical, horizontal and quarter-notch traces. The last changed integer pixel precedes the end of the fitted animation. No native easing constant was read from the host.

Retarget the moving page when another notch arrives. Add the new displacement to the pending destination and preserve velocity. The burst did not run three consecutive animations. The following displacements are magnitudes in CSS pixels, interpolated against frame timestamps relative to the first DOM wheel event. They provide test points for tuning burst behavior.

| ms | One notch | Three notches | Four quarter notches |
| ---: | ---: | ---: | ---: |
| 0 | 0 | 0 | 0 |
| 40 | 11 | 11 | 3 |
| 80 | 38 | 40 | 9 |
| 120 | 72 | 87 | 21 |
| 160 | 95 | 152 | 35 |
| 200 | 100 | 223 | 51 |
| 240 | 100 | 278 | 69 |
| 280 | 100 | 299 | 84 |
| 320 | 100 | 300 | 95 |
| 360 | 100 | 300 | 100 |

In a direction reversal, the second DOM event arrived 45 ms after the first. The page continued forward to about 31 px before returning to its starting offset by 235 ms. A discrete stop at the reversal would miss that overshoot.

## Picture across a page header

Module `1942`. The sizes are confirmed in the captures of playlists with a wide picture and of artists, at the top of the
page and scrolled by a few hundred pixels. The steps in between are read from code.

- The picture fills the header and is placed at 50 % across and 15 % down. It starts 1.1 times larger than its box.
- While the page scrolls it shrinks towards its own size, which it would reach at 80 % of the height of the page. It
  stops changing at 40 %, when the header is out of sight.
- A gradient from transparent to 60 % black lies over it.
- Within the first 20 % of the height of the page a color covers it completely. That it is the color of the header,
  darkened by the same 60 % black, matches the scrolled captures. Which token supplies it is `unconfirmed`.
- With reduced motion it keeps its own size.

## Where gravify differs on purpose

In gravify, pages are there at once and move like Rustify's. That ranks above parity. These points are ours and not observed in the official client:

- **Page change:** the new page rises by 16 px and fades in within 240 ms, and comes from above when going back. Typing a search or choosing a filter moves nothing. Reduced motion turns it off.
- **Known header:** name, cover and color come from whatever led to the page (Home, library, search, shelves). The rest fades in under them within 220 ms once it is loaded.
- **Fetching ahead:** a pointer that rests on a link for 120 ms, or presses it, fetches the first page behind it. One at a time, and only what is not there yet. Covers of the shelves within one screen below and above the view are loaded after the visible ones.
- **Stand-in covers:** another size of the same picture is shown until the exact one has arrived.
- **Wheel:** a critically damped spring of 170 ms instead of the measured 197 ms curve. After 33 ms a notch of 120 px has moved 41 px instead of 9.
