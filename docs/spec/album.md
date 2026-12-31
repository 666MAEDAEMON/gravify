# Album & Pre-Release Page Specification

Clean-room specification of the Spotify Desktop Album page (`/album/:id`) and dedicated Album Pre-Release page (`/prerelease/:id`), derived from `xpui` version `1.3.14.3042`.

**Evidence baseline**: Every behavior below is `code: read` and `running client: unconfirmed`. Every feature flag lists its client default as declared in code; the live runtime value for a given account must be confirmed in the running client.

---

## 1. Routes, Data Sources, Caching, and Lifecycle

Evidence: modules `35145`, `15786`, `42106`, `47212`, `78207`, `52016`; running client: `unconfirmed`.

- **Routes and query parameters**:
  - `/album/:id`: Main Album page (`pageId: ALBUM`, or `PRERELEASE` when `preReleaseEndDateTime` is in the future).
    - `?highlight=<trackUri>`: Scrolls to and highlights the matching track row once on initial load (matches either `track.uri` or `track.linkedUri`).
    - `?index=<n>`: Scrolls the tracklist to 0-based index `n` when `?highlight` is not set.
  - `/prerelease/:id`: Dedicated Pre-Release Album page.
    - Supports `?index=<n>` for initial tracklist scroll (does not read `?highlight=`).
    - **48-hour post-release redirect**: Once the release timestamp is at least **48 hours** (`172,800,000 ms`) in the past (`remaining <= -172800000`) and the released album URI exists, redirects automatically to the standard `/album/:id` route.
- **Implementation toggle**:
  - Controlled by remote config `enableAlbumTraits` (default `false`; live account value `unconfirmed`). When true on `/album/:id` (and no `prereleaseUri` is passed), renders the Traits-backed album list view (`featureIdentifier: "album"`); otherwise renders the standard GraphQL album view.
- **Queries, caching, and prefetch**:
  - `getAlbum`: Fetches initial album metadata and the first **50** tracks (`offset: 0, limit: 50`, header `spotify-app-version: 896000000`, `staleTime: 5000 ms`, `gcTime: 900000 ms`, retries only when error is falsy). Hover/link prefetch uses the same query key and cache timings.
  - `queryAlbumTracks`: Loads subsequent tracklist pages up to **`limit: 300`** tracks per request.
  - `queryAlbumMerch`: Fetches album merchandise (`gcTime: 300000 ms`).
  - `albumPreRelease`: Fetches pre-release metadata (`staleTime: 300000 ms`, `gcTime: 3600000 ms`).
  - `albumPreReleaseTracks`: Paginates pre-release preview tracks up to **`limit: 300`** per request.
- **Loading, error, and offline states**:
  - **Loading / Error**: Displays the standard loading/error page template with localized album-not-found text (`error.not_found.title.album`) on failure.
  - **Offline (downloaded album)**: When offline and the album is downloaded, `/album/:id` falls back to loading tracks and metadata from the offline local store (with `isSaved: false`, `playcount: "0"`, untyped copyrights, and omitting `moreAlbumsByArtist`, `releases`, `extractedColors`, `discs`, and `sharingInfo`). If offline and `canModifyOffline` is false on library capabilities, the Save/Add button is disabled.
  - **Offline (not downloaded)**: Displays the error/offline page template.

---

## 2. Album Header, Pre-Release Headers, and Cover Art Modal

Evidence: modules `35145`, `15786`, `83963`, `52016`; `xpui/xpui-routes-album.css`, `xpui/xpui-routes-album-prerelease.css`; running client: `unconfirmed`.

### 2.1 Standard Album Header (`/album/:id`)
- **Background theming**: The header runs between the two colors of the dynamic color set of the cover, see "Header colors" in [images-and-motion.md](./images-and-motion.md). The raw cover color (`extractedColors.colorRaw.hex`) serves only where that set is missing.
- **Type label**: Maps `albumType` to localized `"Album"`, `"Single"`, `"EP"`, `"Compilation"`, or `"Audiobook"`.
- **Metadata row**: Clickable artist links (`/artist/:id`), bullet separator, localized release date (in local IANA timezone for released albums; in `prereleaseDisplayTimeZone` falling back to local timezone for pre-releases), bullet separator, total track count, and total duration (marked as estimate when `duration.isEstimate` is true).
- **Sticky top bar** (revealed on scroll): Medium Play/Pause button (`disabled` when `!isPlayable`) plus album title (draggable with album URI and name; right-click opens Album context menu).
- **Cover art interaction**:
  - Single click opens the full-resolution **Cover Art Modal** (`aria-label="web-player.album.open_coverart_modal"`). Closes via `Escape`, backdrop click, or close button.
  - Right-click opens the Album context menu (or Pre-Release context menu when pre-released).
  - Draggable with album URI.
- **Title interaction**: Draggable with album URI and name; right-click opens Album/Pre-Release context menu.
- **Anniversary celebration banner**:
  - When `release.precision` is `Day`, the release date is in the past (`now - release >= 0`), and `(now - release) % 31,557,600,000 ms` (365.25 days) is `< 302,400,000 ms` or `> 31,255,200,000 ms` (within **±3.5 days** of an integer-year anniversary), lazily loads and renders the anniversary celebration banner tinted with `colorLight` and `colorDark`.

### 2.2 Pre-Release Header Variants
- **Immersive Pre-Release Header** (on `/album/:id` when pre-released AND `enablePrereleaseEntityHeaderNew`, default `false`, `unconfirmed`, is true):
  - Full-bleed immersive header (`heightProfile: IMMERSIVE`), padding `16px` expanding to `24px` at `@container main-view-grid-area (width >= 600px)`.
  - **Width breakpoint (`600px`)**: Below `600px` (or container `XSMALL`/`SMALL`), switches metadata typography from `bodySmall` to `marginal`, stacks metadata and action controls vertically (`flex-direction: column`, `align-items: flex-start`, `row-gap: 16px`), and aligns actions to the start.
  - **Height breakpoint (`248px`)**: At height `>= 248px`, renders the standalone square cover art (`min-height: 152px`, clickable for Cover Art Modal, draggable, right-click menu) above the countdown timer (`gap: 24px`); below `248px`, hides standalone cover art and passes images into the countdown component instead.
  - Embeds the Immersive Pre-Release actions inside the header metadata row (no separate action bar below the header).
- **Standard Pre-Release Header** (on `/album/:id` when `enablePrereleaseEntityHeaderNew` is false, and on `/prerelease/:id`):
  - Uses `XLARGE` entity header with countdown timer (`margin-bottom` / `align-self: flex-start`). At container breakpoints `XSMALL` and `SMALL`, hides the standalone cover art and embeds artwork inside the countdown component.
  - The countdown is a box in the header with a cell for each unit and 16 px above it (`xpui/6029.css`; running client: `unconfirmed`). gravify's own form is one line of text below the header, on this page and on that of an audiobook, with the same 16 px above it.
  - **Differences on `/prerelease/:id`**: Sticky top bar displays **only** the album title (no Play/Pause button); cover art has **no** Cover Art Modal click handler and is **not** draggable; header and sticky titles are **not** draggable. Right-click on cover art, title, or sticky title still opens the Pre-Release context menu.

---

## 3. Action Bar

Evidence: modules `35145`, `17554`, `52016`; `xpui/xpui-routes-album.css`; running client: `unconfirmed`.

### 3.1 Released Album Action Bar (`/album/:id`)
Ordered left to right:
1. **Play / Pause Button**: Primary circular accent button (`disabled` when `!isPlayable`). Clicking toggles playback (`featureIdentifier: "album"`).
2. **Watch Feed Clip Entry** (conditional): Shown when `watchFeedEntrypoint` is present on the album (`thumbnailImage` + `entrypointUri`). Clicking opens the Watch Feed view backed by `watchFeedEntity` (`80752`).
3. **Shuffle Toggle** (conditional): Shown when shuffle-on-entity-page is enabled.
4. **Save / Remove from Your Library (`+` / Checkmark) & Follow variant**:
   - Toggles saved state via the library save API.
   - **Disabled** when offline and library capabilities report `canModifyOffline: false` (on Desktop `1.3.14.3042`, `canModifyOffline` is true so Save remains enabled offline).
5. **Download Button** (confirmed in running Desktop client `1.3.14.3042` between Save and More Options).
6. **Share Button** (conditional): Shown when share action bar is supported AND `enableShareActionBarButton` (default `false`; live account value `unconfirmed`) is true. Opens the share dialog.
7. **More Options (`...`) Button**: Opens the **Album Context Menu** (see [context-menus.md](./context-menus.md)).
8. **Trailing View-As Picker**: Right-aligned (`flex: 1`, `justify-content: flex-end`, `gap: 8px`) switcher toggling album tracklist density between **List** (`56px` rows) and **Compact** (`32px` rows).

### 3.2 Pre-Release Action Bars
- **Standard Pre-Release Action Bar** (used on `/prerelease/:id`, and on `/album/:id` when `enablePrereleaseEntityHeaderNew` is false):
  1. **Pre-Save / Pre-Saved Button** (before release timestamp) — OR **"Listen now"** button (once the release timestamp has passed, navigating to the released album). On `/album/:id`, the pre-save target URI follows `enableAlbumPrereleaseAsNativeAlbumPreSaveUri` (default `"prerelease_uri"`, or `"album_uri"`; live account value `unconfirmed`).
  2. **More Options (`...`) Button**: Opens the Pre-Release context menu (Pre-save, Go to artist, Share). On `/album/:id`, the share URI inside the menu follows `enableAlbumPrereleaseAsNativeAlbumShareUrl` (default `"prerelease_uri"`, or `"album_uri"`; affects `/album/` only, not `/prerelease/`; live account value `unconfirmed`).
  - Does **not** render a standalone Share button.
- **Immersive Pre-Release Header Actions** (used only on `/album/:id` when `enablePrereleaseEntityHeaderNew` is true; `min-block-size: 32px`, `min-inline-size: 194px`, `gap: 16px`):
  1. **Pre-Save / Pre-Saved Button** (`size="small"`, URI per `enableAlbumPrereleaseAsNativeAlbumPreSaveUri`).
  2. **Share Button** (conditional on share action bar support AND `enableShareActionBarButton`; URI per `enableAlbumPrereleaseAsNativeAlbumShareUrl`).
  3. **More Options (`...`) Button** (`size="medium"`, opens Pre-Release context menu).

---

## 4. Catalogue-Restricted Banner

Evidence: modules `35145`, `97273`, `24882`; `xpui/xpui-routes-album.css`; running client: `unconfirmed`.

- Rendered above the tracklist (`margin-bottom: 24px`) when `album.isCatalogueRestricted` is true AND the user is **not** anonymous.
- Tinted list row (`id="catalogue-restricted-banner"`) with a leading info icon, album-type-specific restriction message (distinct strings for `Album`, `Single`, `EP`, `Compilation`), and a trailing small **Upgrade** icon button (`aria-label` and `title` tooltip localized `"Upgrade"`; icon switches between external-link and upsell variant) that opens the upgrade destination.

---

## 5. Tracklist & Multi-Disc Separators

Evidence: modules `47212`, `15786`, `78664`, `97273`, `35145`; `xpui/xpui-routes-album.css`, `xpui/xpui-routes-album-prerelease.css`; running client: `unconfirmed`.

- **Columns**:
  - Standard Album (`/album/:id`): Resolved per album context (`isWebPlayer`, `isCompactMode`), persisted under column persistence key `ALBUM` (on Desktop: `#`, `Title`, `Plays`, `Duration`; adapts in Compact mode).
  - Pre-Release (`/prerelease/:id`): Fixed to `[INDEX, TITLE_AND_ARTIST, DURATION]`, also persisted under `ALBUM`.
- **Pagination**: Loads additional batches up to **`limit: 300`** tracks per request.
- **Multi-Disc Separator Rows**:
  - Inserted **only** when the album has between **2 and 10 discs inclusive** (`2 <= discs.totalCount <= 10`). Albums with 1 disc or more than 10 discs render no disc separator rows.
  - A non-playable `AlbumDisc` separator row is inserted whenever a track's `trackNumber` is `1` or less than the preceding track's number; total virtual row count is `discs.totalCount + nrTracks`, and pagination offsets subtract the number of preceding separator rows.
  - Displays a small disc icon in the index column and localized `"Disc <n>"` (`bodyMediumBold`, `dir="auto"`, single-line ellipsis) in the title column.
  - Contains a hardcoded display override for one compilation album URI (`spotify:album:4jI9SU1GmpIVhHMuYZuvX7`) mapping disc `1` to `29` and disc `2` to `39`.
- **Pre-Release Tracklist Preview**:
  - Preceded by heading `"Tracklist preview"` (`margin-bottom: var(--encore-spacing-base)` on `/album/:id`, `16px` on `/prerelease/:id`).
  - Unreleased tracks (`!isPlayable`) render dimmed and non-playable; on `/prerelease/:id`, tracks without `hasOriginalAudio` omit duration (`null`).
  - On `/prerelease/:id`, playable preview singles play inside a synthetic track context containing only the playable preview tracks (`featureIdentifier: "album_prerelease"`).
- **Row interactions**: Single click, double click, `Ctrl`/`Shift` multi-select, right-click Track Context Menu, middle click, hover play, drag-and-drop, and keyboard navigation follow [track-row.md](./track-row.md).

---

## 6. Footer: Release Date, Copyrights, More Releases, Merch, and More by Artist

Evidence: modules `35145`, `15786`, `8750`, `4445`, `83963`; `xpui/xpui-routes-album.css`, `xpui/xpui-routes-album-prerelease.css`; running client: `unconfirmed`.

1. **Release Date & Copyrights** (`margin-top: 32px`):
   - On `/album/:id`: Localized full release date (`toLocaleDateString` with `{ year: "numeric", month: "long", day: "numeric" }`, truncated to the album's release date precision — e.g., year only or month + year), using the current UI locale.
   - Copyright block (`variant="finale"`, `dir="auto"`):
     - **`courtesyLine` renders FIRST** (above copyright lines) when present.
     - Each copyright line strips redundant leading `(C)`, `(P)`, `©`, or `℗` prefixes before prefixing `©` (type `C`), `℗` (type `P`), or `(<type>)` (untyped lines render verbatim).
   - On `/prerelease/:id`: Renders copyrights only (`margin-top: 32px`, no release-date line above them).
2. **"More releases" Dropdown Button** (`/album/:id` only):
   - Rendered on the trailing side of the release/copyright row (`justify-content: space-between`) when `album.releases.items.length > 0` (e.g., deluxe, clean, explicit editions).
   - Button geometry & states: `height: 40px`, `padding: 0 16px`, `background-color: #282828`, `border-radius: 4px`, `gap: 8px`; hover and focus background `#ffffff1a`, text `#fff`, no text decoration. Displays localized `"<N> more releases"` with chevron-up when open and chevron-down when closed.
   - Menu items (`role="menuitem"`): Lists each alternate release name in server order; clicking navigates to `/album/:id`.
3. **Merch Section** (`/album/:id` only):
   - Queries `queryAlbumMerch` (`gcTime: 300000 ms`, `margin-top: 40px`, `margin-bottom: 40px`). Hidden when empty.
   - Horizontal shelf of non-playable merch cards (omits items missing `url` or `nameV2`). Empty descriptions fall back to `"Description: <merchName>"`. Clicking a card or description link opens the external store URL in a new browser window (`target="_blank"`).
4. **More by `<Artist>` Shelf** (`/album/:id` only, `margin-top: 48px`):
   - Filters `album.moreAlbumsByArtist` to exclude the current album URI; hidden when empty.
   - Always displays a **"See discography"** link navigating to `/artist/:firstArtistId/discography`.
   - Standard album card shelf: single click navigates to `/album/:id`, play button starts playback, right-click opens Album context menu.

---

## 7. Unresolved Server Flags Summary

Evidence: module `52016`; running client: `unconfirmed`.

All defaults below come from client declarations; live account overrides must be read in the running client:
- `enableAlbumTraits`: default `false`
- `enablePrereleaseEntityHeaderNew`: default `false`
- `enableShareActionBarButton`: default `false`
- `enableAlbumPrereleaseAsNativeAlbumPreSaveUri`: default `"prerelease_uri"` (values: `"prerelease_uri"` | `"album_uri"`)
- `enableAlbumPrereleaseAsNativeAlbumShareUrl`: default `"prerelease_uri"` (values: `"prerelease_uri"` | `"album_uri"`; applies to `/album/` only)

## 8. Measurements

From the default, compact and paired captures at the three sizes.

- The header names the artist behind a 24 px portrait, then the year, the number of songs and the length.
- The view menu has the heading "View as", Compact, then List, and stays open after a choice (module `29243`, confirmed
  in the running client).
- "N more releases" is a button with a menu. It takes the focus and opens with Enter, Space or a click (module `8750`).
