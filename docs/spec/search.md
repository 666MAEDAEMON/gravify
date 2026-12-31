# Search Page & Global Search Bar Specification

Clean-room specification of the Spotify Desktop Global Search Bar, Search Suggestions and Recent Searches dropdowns, Browse All landing page (`/search`), Search Results pages (`/search/:query` and `/search/:query/:category`), and Recent Searches page (`/search/recent`), derived from `xpui` version `1.3.14.3042`.

**Evidence baseline**: Every behavior below is `code: read` and `running client: unconfirmed`. Every feature flag lists its client default as declared in code; the live runtime value for a given account must be confirmed in the running client.

---

## 1. Routes and Page Lifecycle

Evidence: modules `45262`, `49179`; running client: `unconfirmed`.

- **Routes**:
  - `/search`: Browse All / Find landing page (`pageId: FIND`, entity URI `spotify:app:search`).
  - `/search/:query`: All-results view (`pageId: SEARCH`, entity URI `spotify:app:search:<query>`).
  - `/search/:query/:category`: Filtered category view (`pageId` mapped by category: `albums`, `artists`, `authors`, `episodes`, `genres`, `playlists`, `podcasts`, `audiobooks`, `tracks`, `videos`, `users`, `podcastAndEpisodes`, `topResults`). If `:category` is `videos` and Video Search is disabled for the user, redirects (`replace: true`) up one path segment to `/search/:query`.
  - `/search/recent`: Full Recent Searches page.
- **Playback referrer**: Mounts a referrer provider with value `"search"` on mount so playback initiated from Search reports `featureIdentifier: "search"`.
- **Search history recording**: Navigating to a non-autocomplete search result or starting playback on a non-track entity (or from the Classic Songs tracklist play/double-click handlers or Episode play/click handlers) records the entity in search history.

---

## 2. Global Search Input Bar & Dropdown

Evidence: modules `58870`, `76234`, `97263`, `52016`; running client: `unconfirmed`.

### 2.1 Input Controls, Placeholder, Tooltips, and Responsive Collapse
- **Form and ARIA**: `<form role="search">` wrapping an input with `role="combobox"`, `type="search"`, `spellCheck: false`, `data-testid="search-input"`, `aria-expanded` (true only when focused and a dropdown renders), `aria-controls` / `aria-owns` (`search-dropdown`), and `aria-activedescendant`.
- **Leading Search Icon** (`data-testid="search-icon"`): Tooltip localized `"Search"` (`navbar.search`). When the search bar is collapsed and not force-expanded, the input sets `tabIndex: -1` while the search icon remains Tab-focusable; clicking the search icon toggles expansion and focuses the input. When expanded, the search icon has `tabIndex: -1`. Blurring the search container while the input is empty collapses it back.
- **Responsive collapse threshold**: The search bar collapses when its center container's width shrinks to `<= 400px` (and expands again when widening above `400px`), and also tracks overlap between left/right top-bar clusters and a centered search target width clamped to `350px`–`546px` (`50%` of nav bar width).
- **Keyboard shortcut hint**: A decorative (`aria-hidden="true"`) placeholder overlay shows the localized search prompt alongside `<kbd>` keycaps for the first `GO_TO_SEARCH` shortcut (`Ctrl+K` / `Cmd+K` on Desktop).
- **Trailing Clear Button** (`data-testid="clear-button"`): Tooltip localized clear-input label (`search.a11y.clear-input`). Prevents default on `mousedown` so clicking does not blur the input. Clicking clears the text, resets local query state and search input context (`serpId`, `requestId`, `query`), and keeps focus inside the input.
- **Trailing Browse Button** (`data-testid="browse-button"`): Tooltip localized `"Browse"` (`browse`). Prevents default on `mousedown`. Clicking navigates to `/search` (with router state marking browse entry) and displays an active filled icon whenever the current pathname is `/search`.
- **Window drag exclusion**: Focusing the search bar disables global top-bar window dragging until the dropdown closes.
- **Screen-reader live status**: While focused with Search Suggestions active and a non-empty query, announces the suggestions navigation instructions in a `role="status"` live region.

### 2.2 Typing, Debounce, IME Composition, and Direct URI Navigation
- **IME composition**: `compositionstart` pauses query dispatch and queues the latest text change; `compositionend` flushes the queued change so CJK/IME composition does not trigger premature navigation or suggestions. Pressing `Enter` while composing is ignored.
- **Debounce**:
  - When `enableSearchSuggestions` (default `false`; live account value `unconfirmed`) is **false**: keystrokes debounce at **`200 ms`** (`trailing: true`) before updating the route to `/search/:query` (preserving active `:category`) and resetting main container scroll position to `0`.
  - When `enableSearchSuggestions` is **true**: typing updates local state immediately and queries GraphQL `searchSuggestions` debounced at **`200 ms`** (`leading: true`, `trailing: true`, `maxWait: 200`), staying on the current page until the user submits or picks a suggestion. Clearing the input to empty resets the stored search context.
- **Submit (`Enter` / form submit)**:
  - **Direct Spotify URI / URL detection**: Parses the trimmed input as a Spotify URI or link (including unknown URI types):
    - If it is an Ad URI whose decoded ID differs from the raw ID, dispatches the ad preview action (otherwise no-op).
    - If it is any other valid Spotify URI/link, cancels pending debounce, resolves its app URL, and navigates directly to that entity route (passing `preventMoveFocus: true`).
  - **Non-URI query**:
    - If `enableSearchSuggestions` is `true`: navigates immediately to `/search/:query` (preserving `:category`), resets main scroll to `0`, and moves focus to the main landmark on the next animation frame.
    - If `enableSearchSuggestions` is `false`: triggers the `200 ms` debounced search update and moves focus to the main landmark.
  - **Empty input submit**: Navigates to `/search` (Browse All).
- **Shortcuts inside input**:
  - `SHOW_SEARCH` action (`Ctrl+L` / `Ctrl+K` / `/`): focuses the search input and selects all existing text.
  - `OPEN_SEARCH_MODAL` binding inside the input opens the Quick Search modal.

### 2.3 Dropdown Variants and Closing Rules
The dropdown can render whenever the search input has focus (`focused === true`). It closes on outside `mousedown` or `focusin`, suppressed while a context menu opened from inside the dropdown is open. Branch priority when focused:

1. **Search Suggestions Dropdown** (when `enableSearchSuggestions` is `true` AND query is non-empty):
   - **Query**: GraphQL `searchSuggestions` (`limit: 30`, `numberOfTopResults: 30`, `offset: 0`, `includeAuthors` per `enableAuthorPage`, `includeAlbumPreReleases` per `enableAlbumPrereleaseAsNativeAlbumEntryPointsSearch`, `includeEpisodeContentRatingsV2`; `gcTime: 900000 ms`, `staleTime: 300000 ms`, keeps previous placeholder data while typing, does not abort inactive requests).
   - **Offline state**: Renders offline notice (`id="search-suggestions-offline-dropdown"`) with localized title (interpolating the query) and description.
   - **Loading state**: Renders **6** shimmer skeleton rows (`data-testid="search-suggestions-loading-dropdown"`, square media placeholder, title char counts `28, 25, 21, 20, 19, 24`, subtitle char counts `17, 14, 15, 10, 14, 13`).
   - **Header**: Visual keyboard hint showing Up/Down arrows ("Navigate") and Enter ("Search").
   - **Rows** (`role="grid"` / `role="row"`, hover and active background `backgroundTintedHighlight`, `hoverAnimationDuration: 0ms`):
     - Supports Album, Artist, Author, Episode, Genre, Playlist, Track, User, PreRelease, Liked Songs, Podcast, Audiobook, and Autocomplete query rows (`SearchAutoCompleteEntity` bolds the matching prefix in `textBase` bold and renders the suffix in `textSubdued`).
     - Artwork: Requests `48px` size (`loadingMode: eager`), circular for Artist/Author/User/Autocomplete, `16:9` when a track/episode displays a video thumbnail, rounded corners otherwise; hides artwork when age-restricted.
     - Title: 1-line clamp with tooltip displaying full name (ours only when the title is cut, else it would hide the row above); Artists show AI Persona tag (when enabled) or Verified checkmark (`xsmall`).
     - Subtitle: 1-line clamp with bullet separators, badges (Explicit, 18+ icon, 19+, Video icon, Audiobook unlimited icon), localized entity type tag, contributor links (tooltip `showDelay: 1000 ms`, `dir="auto"`, `tabIndex: -1`), and Sponsored tag on sponsored playlists.
     - **Play button** (hover/focus over artwork): Shown for `Album`, `Artist`, `Audiobook`, `Episode`, `Liked Songs`, `Playlist`, `Show`, `Track`; omitted for `Author`, `Autocomplete`, `Genre`, `Pre-Release`, `User`. Clicking toggles playback (`featureIdentifier: "search"`, passing content-rating gate for episodes, opening Cap Modal for capped audiobooks, setting single-track video metadata for video tracks).
     - **Inline `...` context menu button**: Shown ONLY when `disallowAddToQueueReasons` is empty AND entity type is `Album`, `Episode`, `Playlist`, `Track`, or `User`. Right-clicking any entity row still opens its context menu.
     - **Save / Follow button**: Shows **Follow** for `Artist`, `Author`, `Show`, `User`; **Save** (or curation button when `enableCurationTraitForAllEntities`, default `false`, `unconfirmed`, applies) for `Album`, `Audiobook`, `Episode`, `Playlist`, `Track`, `Pre-Release`; hidden for `Autocomplete`, `Genre`, `Liked Songs`.
     - **Click**: Clicking an autocomplete row submits that query with `clickedQuerySuggestion: true` (sending client feature flag on the results query); clicking an entity row navigates to its route, records it in search history, and moves focus to the main landmark.
     - **Drag**: Enabled for draggable entity types (`itemUris`, MIME type, entity name).
   - **Footer**: `"View all results for <query>"` button navigating to `/search/:query`.
2. **Recent Searches Dropdown — Traits Variant** (when branch 1 does not apply AND `enableRecentSearchesDropDownTraits`, default `false`, `unconfirmed`, is `true`):
   - Note: Because this branch checks only the flag once branch 1 is false, it renders on focus even if the query is non-empty (when suggestions are off) or the session is anonymous.
   - Reads live list `spotify:list:recent-searches:default` (`initialResync: true`, cached items only, shimmer fallback row `20`-char title / `12`-char subtitle while resolving traits).
   - Renders `48px` artwork (circle for Artist/Author/User, rounded corners otherwise; age-restricted hides artwork), 1-line title with tooltip, 1-line subtitle (Explicit/19+/Video badges, type tag, contributor links with `showDelay: 1000 ms`, Sponsored tag on Desktop playlists). Clicking navigates to the entity. No play button, remove button, or clear-all footer in this variant.
3. **Recent Searches Dropdown — Standard Variant** (when branches 1 and 2 do not apply, user is not anonymous, input is empty, and `searchHistory.length > 0`):
   - Header: `"Recent searches"`.
   - Rows: Same `48px` grid row component with hover play button (playable types), right-click context menu, drag support, and trailing per-item remove (`×`) button removing that single URI from search history.
   - Footer: `"Clear recent searches"` button that dispatches `OPEN_CLEAR_RECENT_SEARCHES_DIALOG` (opens confirmation dialog).

### 2.4 Dropdown Keyboard Navigation
Applies to Search Suggestions and Standard Recent Searches dropdowns:
- `ArrowDown`: Moves active row index down (clamped at `items.length - 1`), scrolling row into view (`block: "nearest"`). Resets sub-element to `"title"` if the newly highlighted entity type does not support the previous sub-element.
- `ArrowUp`: Moves active row index up (clamped at `0`).
- `ArrowLeft` / `ArrowRight`: Moves across available sub-elements within the highlighted row (clamped at ends, does not wrap):
  - **Recent Searches**: `[play-button (if playable), title, remove-item-button]`.
  - **Search Suggestions**: `[play-button (if playable), title, context-menu-button (if supported), save-button (if supported)]`.
- `Enter`:
  - When a row is highlighted (`selectedIndex >= 0`): clicks the active `aria-activedescendant` sub-element and stops propagation.
  - **`Shift+Enter`** on a highlighted row: starts, resumes, or pauses playback of that entity (`featureIdentifier: "search"`) without navigating (supported for `album`, `artist`, `track`, `playlist`, `show`, `episode`; opens Cap Modal for capped audiobooks).
- `Escape` (3-step cascade):
  1. If a dropdown row is highlighted (`selectedIndex >= 0`): clears highlight back to `-1`, resets sub-element to `"title"`, scrolls header into view, and keeps focus in input.
  2. If no row is highlighted and input text is non-empty: clears input text and keeps focus in input.
  3. If input text is empty: closes dropdown, blurs input, and moves focus to the main landmark.
- Highlight index resets to `-1` automatically when the item list changes or when the input receives `focus` or `blur`.

---

## 3. Browse All Landing Page (`/search`)

Evidence: modules `45262`, `78018`; `xpui/xpui-routes-search.css`; running client: `unconfirmed`.

- **Query and caching**: GraphQL `browseAll` (`pagePagination: { offset: 0, limit: 10 }`, `sectionPagination: { offset: 0, limit: 99 }`, `staleTime: 1800000 ms` [30 min], `gcTime: 7200000 ms` [120 min]).
- **Layout and visuals**:
  - Top margin `32px`; grid container `browse-all-container` (`margin-top: 16px`, `container-type: inline-size`).
  - Renders only `BrowseGridSectionData` sections (other browse section types render nothing).
  - Category tile geometry: `16:9` aspect ratio (`padding-bottom: 56.25%`), `border-radius: 8px`, `overflow: hidden`, server-provided hex background color.
  - Title: `padding: 16px`, `padding-inline-end: 30%`, `padding-bottom: 0`, `overflow-wrap: break-word`, `hyphens: auto`, clamped to **3 lines** (`-webkit-line-clamp: 3`); collapses to `var(--encore-text-size-base)` bold body font at `@container browse-all-container (width <= 520px)`.
  - Angled cover art: `width: 45%`, `1:1` square, `border-radius: 4px`, `inset-inline-end: 0`, `bottom: 0`, `box-shadow: 0 2px 4px rgba(0, 0, 0, 0.2)`, rotated `rotate(25deg) translate(18%, -2%)` in LTR and mirrored `rotate(-25deg) translate(-18%, -2%)` in RTL.
- **Interactions**:
  - Single click navigates to `featureUri` (for `BrowseClientFeature`) or `/genre/:id` (for `BrowseSectionContainer`).
  - No play button, hover play overlay, or context menu on Browse tiles.

---

## 4. Category Filter Chips Bar

Evidence: modules `45262`, `76234`, `52016`; `xpui/xpui-routes-search.css`; running client: `unconfirmed`.

- **Visibility and geometry**: Sticky bar (`position: sticky`, `top: 0`, `z-index: 1`, `background: var(--background-base)`, `padding: 16px 0`, content max-width `1200px`). Shown on `/search/:query` and `/search/:query/:category` when query is non-empty, **except** hidden on `:category` values `"podcasts"` and `"episodes"`.
- **Available chips**: Always begins with **"All"** (`/search/:query`), followed by server-ordered categories from `chipOrder` (excluding `TopResults` and omitting categories with `totalCount === 0` unless currently selected). `"videos"` appears only when `enableVideoSearch` (default `false`, `unconfirmed`) AND user/account music video entitlements are active.
- **Interaction and keyboard**:
  - Single-select horizontal list (`selectionMode="single"`, `disallowEmptySelection: true`) with drag-to-scroll enabled.
  - Selected chip uses `colorSet="invertedLight"`.
  - Clicking or pressing `Enter`/`Space` on a chip replaces the current history entry (`replace: true`) with `/search/:query/:category` (or `/search/:query` for `All`).

gravify brings the selected category into view on entry and resize. Manual scrolling can still move it
out of view. On empty pages the illustration fits below the sticky bar. Verified in the headless
`discover.rs` walks at 800 and 1100 pixels. The official scrolling behavior is unconfirmed.

---

## 5. All-Results View (`/search/:query`)

Evidence: modules `45262`, `76234`, `83963`, `52016`, `12664`; `xpui/xpui-routes-search.css`; running client: `unconfirmed`.

### 5.1 Query, Caching, Offline, Loading, and Error Behavior
- **Offline check**: If offline, skips querying and displays the empty/offline notice (`web-player.search-modal.offline`, centered with `padding-top: 25%`, `aria-live="polite"`).
- **Loading state**: While awaiting initial results (`results === null`), renders the loading page template.
- **Error state**: On any query failure other than request abort (`HTTP_REQUEST_ABORTED`), populates an empty result set and displays the `"No results found"` empty state (does **not** render `PageErrorTemplate`).
- **Two layout modes** controlled by remote config `enableSearchResultsAsList` (default `"DISABLED"`, values `"DISABLED"` | `"LIST"` | `"LIST_WITH_TOP_RESULT"`; live account value `unconfirmed`):
  - **`DISABLED` (Classic Grid + Shelves)**: Calls GraphQL `searchDesktop` with `limit: 10`, `numberOfTopResults: 5`, `includeAudiobooks: true`, `includePreReleases: true`, `includeArtistHasConcertsField: false`, `includeAuthors` (`enableAuthorPage`), `includeAlbumPreReleases` (`enableAlbumPrereleaseAsNativeAlbumEntryPointsSearch`), `gcTime: 900000 ms`, `staleTime: 900000 ms`.
  - **`LIST` / `LIST_WITH_TOP_RESULT` (Unified List View)**: Calls GraphQL `searchTopResultsList` with `limit: 50`, `numberOfTopResults: 50`, `sectionFilters: [Generic, VideoContent]` (or `[Generic, InstantMix, VideoContent]` with `isPrefix: false` when `enableSearchToPrompt`, default `false`, `unconfirmed`, is enabled; `isPrefix: null` otherwise), `gcTime: 900000 ms`, `staleTime: 900000 ms`.
- **Screen-reader announcement**: On results mount, announces search results ready via live region.

### 5.2 Classic Mode (`DISABLED`) Layout & Sections
Responsive multi-column layout: when a Top Result exists, the Songs/Concerts block sits alongside Top Result at `columnCount > 3` (stacks below at `<= 3`); when no Top Result exists and `Featuring` + Songs both exist, they sit side-by-side at `columnCount > 5` (stack at `<= 5`).

1. **Top Result Hero Card** (`data-testid="top-result-card"`, `aria-live="polite"`): First non-section item from `topResults.items`. Single click navigates; hover play button toggles playback; right-click opens entity context menu.
2. **Concerts Card** (conditional): Rendered above Songs when Top Result is an Artist with `hasConcerts` or a `localConcerts` item (note: the query passes `includeArtistHasConcertsField: false` in this build):
   - **Local concert row**: Displays date badge (`month: "short"`, `day: "numeric"`), city title, localized weekday/time/venue subtitle (`weekday: "short"`, `hour: "numeric", minute: "numeric"`), and an **"Interested" toggle button** (`aria-label="concerts_interested_tooltip"`, hidden for anonymous users, guarded against double-clicks while pending). Clicking Interested calls GraphQL `saveConcert` or `unsaveConcert`, toggles icon color to `textPositive`, and shows a snackbar toast. Clicking the row navigates to the concert page.
   - **No local concert, artist on tour**: Renders `"See all concerts"` linking to `/artist/:id/concerts`.
3. **Songs Section** (`data-testid="search-tracks-result"`, `showSeeAll: false`):
   - Renders up to **4 tracks** (or **3 tracks** when the Concerts card is shown above it) in a compact 2-column tracklist (`TITLE_AND_ARTIST`, `DURATION`; no header row).
   - Clicking the `"Songs"` heading navigates to `/search/:query/tracks`.
   - **Row visuals and interactions**:
     - Requests `40px` album cover artwork (image `src` omitted if explicit/video-only image filter hides it; hover play/pause button remains active).
     - Cover play/pause button click calls `togglePlay` (`featureIdentifier: "search"`) and adds track to search history.
     - Double-clicking row calls `triggerPlay` (`featureIdentifier: "search"`) and adds track to search history.
     - Track title is a link on Web only; plain text on Desktop.
     - Displays Downloaded, Explicit, 19+, Video badge (when `enableRelatedVideos` default `false`, `unconfirmed`, is true and track has associated video or is video-only), artist links with AI Persona badge, and lyrics-match badge (`isLyricsMatch`).
     - Video-only tracks without associated audio or video play with `{ modes: { media: "audio" } }`.
     - Trailing actions: Save/Like button, duration, `...` Track context menu button; right-click opens Track context menu; draggable (`name` + artists); supports banned-artist undo.
4. **Featuring `<Artist>` Shelf** (`id="top-recommendations"`, `showSeeAll: false`): Shown when `topResultsV2.featured` contains playlists.
5. **Category Card Shelves** (`showSeeAll: false`): Rendered in fixed order `artists`, `albums`, `playlists`, `podcasts`, `episodes`, `audiobooks`, `authors`, `users`, `genres`, omitting empty categories (`data-testid="<category>-search-entity"`).

### 5.3 Unified List Mode (`LIST` / `LIST_WITH_TOP_RESULT`)
- **Structure**:
  - Splits `topResults.items` into vertical ARIA grids (`aria-colcount: 3`) separated by horizontal carousels for any `SearchSectionEntity` (generic or music-video carousels).
  - **`LIST_WITH_TOP_RESULT` Top Result hero row** (row `0`): Tinted row (`variant="tinted"`, `72px` artwork, `titleSmall` title, pre-title, subtitle, trailing `...` context menu + Save/Follow + medium Play button). **No double-click handler** on the hero row; single click navigates for non-track entities and is a no-op for tracks.
  - **Standard list rows**:
    - Artwork: `48px` (`SIZE_48`) normally, upgrading to `64px` (`SIZE_64`) at container breakpoints `LARGE` and `XLARGE`; circular for Artist/Author/User, `16:9` when video thumbnail applies, rounded corners otherwise; hover play button with tooltip (`showDelay: 1000 ms`, shown for playable entity types).
    - Pre-title: Audiobook signifier (icon + text) or `"Lyrics match"` for lyrics-matched tracks.
    - Title: Clickable link (`aria-label` = name, tooltip `showDelay: 1000 ms`, up to **3-line clamp**); Artists display AI Persona tag when enabled.
    - Subtitle: 1-line clamp with badges (Explicit, 18+ icon, 19+, Video icon), type label, contributor links (tooltip `showDelay: 1000 ms`, `dir="auto"`, `tabIndex: -1`, AI Persona tag on artists), pre-release date (formatted in entity timezone), Sponsored tag on sponsored playlists, or `"Made from your search"` attribution for Instant Mix playlists.
    - Trailing column: Localized **entity type pill** (e.g., Song, Album, Artist, Music Video) + `...` context menu button + Save/Follow toggle button (no duration in trailing column).
    - Body (Episodes and Audiobooks only): 2-line clamp with bullet-separated localized release date (Today / weekday if this week / short month + day + year), formatted duration, and description text.
  - **Interactions**:
    - **Single click on row**: Navigates and adds to search history for non-track entities; on Desktop `1.3.14.3042` (`LIST_WITH_TOP_RESULT`), single-clicking a track row also navigates to `/album/:albumId?highlight=<trackUri>&autoplay_ok=1` and initiates playback (confirmed in running client).
    - **Double click on standard row**: For tracks only, toggles/starts playback (`doubleHitPlay`).
    - **Play button click**: Opens Cap Modal for capped audiobooks; plays video tracks with single-track video metadata; passes episodes through content-rating gate; otherwise toggles playback (`featureIdentifier: "search"`). Records non-track entities in search history when starting playback.
    - **Right-click**: Opens entity context menu.
    - **Drag**: Enabled for draggable entity types.

---

## 6. Filtered Category Views (`/search/:query/:category`)

Evidence: modules `45262`, `15340`, `52016`; `xpui/xpui-routes-search.css`; running client: `unconfirmed`.

- **React Query infinite pagination & cache trimming** (used by `tracks`, `videos`, and all card-grid categories — **not** `episodes`):
  - `useInfiniteQuery` (`gcTime: 600000 ms`, `staleTime: 300000 ms`), loading next pages on scroll bottom (or intersection beacon for `videos`).
  - On unmount, trims cached pages to the first **2 pages** to bound memory.
- **Category-specific layouts and GraphQL queries**:
  - **`tracks`** (`searchTracks`, page size `20`, max API limit `100`): Full 4-column tracklist (`#`, `Title & Artist`, `Album`, `Duration`), sticky header (`headerTop: 48px`), `40px` artwork, column persistence key `SEARCH_RESULTS`, Video badge or `"Music Video"` label when `enableRelatedVideos` is enabled, banned-artist undo, full Track context menu.
  - **`videos`** (`searchVideos`, page size `30`, token-paginated via `nextTopHitPageToken` with intersection beacon `data-testid="search-videos-scroll-beacon"`; automatically fetches next page immediately if a filtered page yields 0 video items): Filters `topResultsV2` strictly to video-format tracks and episodes (deduplicated by URI) inside a vertical ARIA grid (`aria-colcount: 5`, `scrollMarginTop: 48px`). Clicking play plays as video (`playAsVideo: true`, `switchActiveAudioToVideo: true`). When `enableImprovedCinemaModeOpenOnMusicVideoPlayback` (default `false`, `unconfirmed`) is enabled and Now Playing View is closed: opens NPV immediately for tracks, or waits until playback `UPDATE` confirms non-buffering active video rendering for Desktop episodes.
  - **`episodes`** (`searchFullEpisodes`, page size `30`): Uses local React state/ref offset pagination (no React Query cache or unmount trim) with infinite scroll (`max-width: 732px`, `margin-top: 16px`). Renders full-width episode cards with responsive container breakpoint at `600px` (`MEDIUM` vs `LARGE`; video thumbnails `100×56.25px` / `176×99px` or `56.25×56.25px` square), query-term substring highlighting, progress bar (`4px` height, `30px–85px` width, active color `#1db954`, live-polled every `10000 ms` while playing, auto-marked fully played on stop if `position >= duration`), paywall lock wrapper, 19+ age-verification modal trigger, Web-only activation trigger for standard episodes, Episode context menu (`Mark as played`), and drag support (`"<Episode> • <Show>"`).
  - **`podcastAndEpisodes`**: Stacked view (top margin `32px`, `32px` gap between blocks) showing a `"Podcasts & Shows"` shelf (`searchPodcasts`, single batch of `30`, no infinite scroll) above an Episodes list (`searchFullEpisodes`, single batch of `30`, `enableInfiniteScroll: false`, `"See all"` link to `/search/:query/episodes` when loaded count `< totalCount`).
  - **Card grid categories** (`albums` -> `searchAlbums`, `artists` -> `searchArtists`, `authors` -> `searchAuthors`, `playlists` -> `searchPlaylists`, `podcasts` -> `searchPodcasts`, `audiobooks` -> `searchAudiobooks` with `includePreReleases: true`, `users` -> `searchUsers`, `genres` -> `searchGenres`): Page size `30`, infinite scroll responsive card grid (`data-testid="search-category-card-<index>"`, `margin-top: 24px` when chips are shown, `32px` when hidden).
  - **Audiobooks that are not out yet** (`21198`, `86013`; the card of every shelf and grid): while the answer says `isPreRelease`, the line below the title begins with `"Releases on <date>"`, the month written out, and the authors follow after a dot. Both together take up to two lines. The day is `preReleaseEndDateTime`, otherwise `publishDate`. Seen in the running client at 1920 px. It formats the day in the time zone of the PC, we show the day as sent.
- **Empty and Error states**:
  - **Empty**: Centered message (`padding-top: 25%`, `aria-live="polite"`) displaying localized `"No results found for <query>"` (or chip-specific empty title) plus an `invertedLight` **"See all"** button navigating to `/search/:query`.
  - **Error**: Renders `PageErrorTemplate`.

---

## 7. Recent Searches Page (`/search/recent`)

Evidence: module `49179`; `xpui/xpui-routes-recent-searches.css`; running client: `unconfirmed`.

- **Note (confirmed in running client `1.3.14.3042`)**: Navigating directly to `/search/recent` is matched by `/search/:query` as a literal search for `"recent"` rather than rendering a standalone Recent Searches page; recent searches are presented in the Global Search Bar dropdown (Section 2.3).
- **Per-card remove button**: Positioned `top: 8px`, `inset-inline-end: 8px` (RTL-aware), circular `28px × 28px`, `background-color: rgba(0, 0, 0, 0.3)`, `color: #fff`, `border-radius: 500px`, scales to `1.1` on hover/focus (`aria-label` localized `"Remove"`). Clicking removes that item immediately; if it was the **last remaining item** (`length === 1`), navigates automatically to `/search`.
- **"Clear recent searches" button**: Positioned `top: 6px`, `inset-inline-end: 0` (RTL-aware), `color: #b3b3b3`, transparent background. Clicking clears all search history immediately (no confirmation modal) and navigates to `/search`.

---

## 8. Unresolved Server Flags Summary

Evidence: module `52016`; running client: `unconfirmed`.

All defaults below come from client declarations; live account overrides must be read in the running client:
- `enableSearchSuggestions`: default `false`
- `enableRecentSearchesDropDownTraits`: default `false`
- `enableSearchResultsAsList`: default `"DISABLED"` (modes: `DISABLED`, `LIST`, `LIST_WITH_TOP_RESULT`)
- `enableVideoSearch`: default `false`
- `enableAuthorPage`: default `false`
- `enableSearchToPrompt`: default `false`
- `enableAlbumPrereleaseAsNativeAlbumEntryPointsSearch`: default `false`
- `enableRelatedVideos`: default `false`
- `enableImprovedCinemaModeOpenOnMusicVideoPlayback`: default `false`
- `enableCurationTraitForAllEntities`: default `false`

### Music videos among the results

Modules `13501`, `76234`, `45262`, `xpui-routes-search.css`. Confirmed in the recorded answers: a video in the search has
`trackMediaType` `VIDEO` and a 16:9 picture under `visualIdentity.sixteenByNineCoverImage`. A song that has a video too
(`trackMediaType` `AUDIO`) can bring such a picture as well and still shows its cover. All videos in the recordings stand in
shelves (`VIDEO_CONTENT`). How one looks as a row of its own is read from the code and `unconfirmed`.

- The picture of a row is 85.33 × 48, from a row of more than 952 inside its padding on 113.78 × 64. As the first result it is
  85.33 × 48, from 600 on 113.78 × 64 and from 1024 on 156.44 × 88.
- One video in the list gives every row from 700 on a box of 16:9. Read from `45262`: the list asks `76234` (`Kx`) whether any
  of its results shows a video thumbnail and hands the answer to every row as `isWide`. The picture of the row takes the
  classes `zKNkspqY42LLNMv1RwBX` (wide), `kIN5JdhNGEv0HNRF2qd7` (round) and `NaDo845sOPKZu3tuyCi2` (video) from it, whose
  sizes and tint stand in `xpui-routes-search.css`. Not seen in the running client, as no recording has such a row.
  A square cover stands in the middle of its box over a pale tint of its color, a round picture without a ground. gravify tints the box evenly, the official client from corner to corner.
- The kind is "Music video". The suggestions below the search field show the same wide picture, 85.33 × 48.
- An episode counts as a video here only when it has no sound version. None was recorded, and gravify shows its cover.

### Recorded layout measurements

Modules `45262` and `78018`. The Search results, Songs, Browse all and genre
captures use main panels of 416, 568 and 1048 px at 800×600, 1440×900 and
1920×1080. In the results list the top row begins at y 128 and is 104 px high.
The first embedded carousel begins at y 304 and is 209 px high. Its covers are
109 px square and the distance between every third cover is 400 px. The first
song follows immediately at y 513. That is the height of its tallest card: a name of
two lines ends at y 477, one line of artists at y 501, and 12 px of padding
follow. Ours grows with more lines. That the official one does is unconfirmed. The recorded video carousel is 200 px high,
with 216×122 px images at 240 px intervals. Other server arrangements are
unconfirmed.

The Browse all tiles start at y 180. Their recorded widths are 180, 256 and
232 px. In the Music and Charts captures the first covers start at y 366, 366
and 504. The heading fills the available width with a 2 px focus margin. The
Podcasts heading uses 72 px type in the smallest capture and 96 px in both
larger captures. The smaller type threshold for other titles is unconfirmed.

In the later paired captures with the right panel collapsed, the 956 px main
panel has three Browse all columns and the 1436 px panel has four. Browse all,
the search chips and mixed results center a 1200 px wrapper including the
horizontal padding. The Songs table and genre shelves still span the panel.
The next shelf of a genre begins 24 px below the cards of the one before: the
shelves are 339 and 354 px high in the Music and Charts captures at 1440 and
1920, and their headings follow each other after 363 and 378 px.
At 956 px panel width the mixed rows have 48 px images. At 1048 px the images
are 64 px. The result container rule in the search stylesheet for module
`45262` changes at 952 px of inner width. The precise Browse column thresholds
and behavior above four columns are unconfirmed.
