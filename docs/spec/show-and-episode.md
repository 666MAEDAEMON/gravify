# Show (Podcast / Audiobook) & Episode Page Specification

Clean-room specification of the Spotify Desktop Podcast Show page (`/show/:showId`), Audiobook page (`/show/:showId` for audiobooks), and Podcast Episode page (`/episode/:episodeId`), derived from `xpui` version `1.3.14.3042`.

**Evidence baseline**: Every behavior below is `code: read` and `running client: unconfirmed`. Every feature flag lists its client default as declared in code; the live runtime value for a given account must be confirmed in the running client.

---

## 1. Routes, Redirects, and Data Sources

Evidence: modules `69127`, `16730`, `52016`; running client: `unconfirmed`.

- **Show & Audiobook route (`/show/:showId`)**:
  - Fetches metadata via the Show API / GraphQL show metadata hook.
  - If `redirectUri` is returned, redirects immediately to that entity path.
  - Region-unavailable errors render the error page with localized `error-page.not-available-in-region.title`; other errors render `error.not_found.title.page`.
  - Branches on entity type:
    - **Audiobook** -> `pageId: PODCAST_SHOW_AUDIOBOOK`.
    - **Podcast Show** -> `pageId: PODCAST` (or Traits view when `enableShowTraits`, default `false`, `unconfirmed`, is enabled).
  - If podcasts or audiobooks are disabled by account `productState` (or anonymous capability settings), redirects to `/`.
- **Episode route (`/episode/:episodeId`)**:
  - Fetches episode/chapter via the Episode API / GraphQL hook; errors render `error.not_found.title.podcast`.
  - **Audiobook chapter redirect**: If the URI resolves to an audiobook chapter, redirects to the parent audiobook's `/show/:id` route (or renders error page if parent book URI is missing; redirects to `/` if audiobooks are disabled).
  - **Deep-link timestamp (`?t=<seconds>`)**: If `?t=` is present, the episode is not already active, and `t * 1000 <= duration`, strips `t` from the URL (`replace: true`) and immediately starts playback seeking to `t * 1000 ms`.
  - **Gated share redirect (`?si=...`)**: If `?si=` is present and `gatedEntityRelations` defines a primary gated entity or fallback navigation, redirects (`replace: true`) to the primary entity (if user has access and URI differs) or to the fallback URI (if user lacks access).
  - **Comment deep-link (`?commentIdOrPosition=...`)**: Switches the episode tab to `"description"` so the comments section is visible.

---

## 2. Podcast Show Page (`/show/:showId`)

Evidence: modules `69127`, `15340`, `52016`; `xpui/xpui-routes-show.css`; running client: `unconfirmed`.

### 2.1 Header & Cover Art Modal
- Standard entity header tinted from extracted color of `coverArt[0].url`.
- Type label: `"Show"` (`podcastType === "SHOW"`) or `"Podcast"`, optionally accompanied by a subscriber indicator (`"Subscriber"` / one-time-purchase vs subscription badge from `gatedContentAccessReason`).
- **Cover art**: Square artwork (`loading: eager`). When `coverArt.length > 0`, single click opens the full-resolution **Cover Art Modal** (`aria-label="web-player.show.open_coverart_modal"`, closes via `Escape`, backdrop click, or close button). Right-click opens Show Context Menu. **Not draggable**.
- **Title** (`data-testid="show-title"`): Draggable (show URI + name); right-click opens Show Context Menu.
- **Publisher name** (`data-testid="entityAuthor"`).
- **Sticky top bar** (on scroll): Show title only (draggable, right-click opens Show Context Menu); **no** Play/Pause button in the Show sticky top bar.

### 2.2 Action Bar, Blocked Banner, & Membership Controls
- **Blocked show banner**: Rendered above the action row when the show is blocked by user preferences.
- **Controls ordered left to right**:
  1. **Follow / Following Button OR Member Button** (shown only if `isCurateable`):
     - **Standard show**: Pill toggle button (`"Follow"` / `"Following"`), **disabled when offline**. Clicking toggles follow via library mutation.
     - **Paid / OPAL Member show** (when logged in, `isCurateable`, `showAccess.isUserMemberOfAtLeastOneGroup`, and `unlockedBy` includes `OPAL`): Replaced by a secondary bordered **"Member"** button (`size="small"`, `aria-haspopup="dialog"`) displaying a visible-badge or hidden-badge icon according to `formatListData.attributes.membership_badge_enabled === "true"`. Clicking opens the **Membership Options Modal** (closes on `Escape`, overlay click, or close button):
       - Shows user's `120px` circular avatar with membership star badge.
       - **Badge visibility toggle** (`Public` / `Private` / `Loading` / `Unavailable`): Emits `toggle-membership-badge` protobuf signal; rolls back optimistically on error; disabled while offline or while state is `loading` / `unavailable`.
       - **Follow show toggle**: Follows/unfollows the show; disabled while offline or pending.
  2. **Share Button** (conditional): Shown when share action bar is supported, `enableShareActionBarButton` (default `false`; live account value `unconfirmed`) is true, AND `isShareable` is true.
  3. **More Options (`...`) Button**: Opens **Show Context Menu** (see [context-menus.md](./context-menus.md)).
- **Post-join Membership Confirmation Modal**: When navigated to with router state `membershipJoinSucceeded` (clears router state via `replace: true`), polls `showApi.getAccessInfo(uri, { withPurge: true })` with exponential backoff (`1000 ms` doubling up to `8000 ms`, capped at `30000 ms` total timeout, also triggered immediately by `UPDATE_SHOW_ACCESS` events) and renders a confirmation modal (`88px` user avatar + `88px` show cover art) offering to enable the public membership badge.

### 2.3 Paid / Membership Banner, About Section, Trailer, Rating, Topics & Ads
- **Responsive layout**:
  - Single-column stacked (`banner` -> `metadata` -> `episodes` -> `shelves`) below `LARGE` breakpoint.
  - At `LARGE` breakpoint: 2-column grid (`2fr 1fr`, `column-gap: 4%`) with Episodes (and optional Banner above Episodes) on the left and About/Metadata spanning on the right. Episode row density switches at container width `600px` (`MEDIUM` vs `LARGE`).
- **Paid / Membership Banner**:
  - For logged-in non-members on OPAL shows (or gated-entity relations without fallback navigation): renders OPAL membership offer banner (button CTA or full-row clickable chevron) opening the **Membership Join Modal** (`92px` user avatar + `92px` show cover art, benefit sections with heart/padlock icons, checkout CTA calling `openURLWithSessionTransfer`, external terms link opening in new window `target="_blank" rel="noopener noreferrer"`) — or an in-app-purchases-not-allowed modal when `inAppPurchasesPolicy === "notAllowed"`.
  - Otherwise renders the standard gated-entity upsell banner.
- **Long texts** (podcast, episode, chapter) are HTML: `htmlDescription`, else `description`. Read from modules `43108` and
  `82373`: `<p>` is a paragraph with 16 px to the next, `<br>` a line, `<ul>`, `<ol>` and `<li>` lists, `<h1>` to `<h6>` bold,
  `<a>` a link, and `<a href="#t=…">` a time. The plain `description` has none of the breaks, words run into each other in it
  (seen live in three podcasts). Ours: an empty line between paragraphs, never two, headings are not bold, addresses that
  are only written are links too, and a text in a row stands on one paragraph. The biography of an artist is read alike.
- **About Section** (rendered when description, HTML description, or topics exist):
  - Heading `"About"`, expandable HTML/plain description clamped to **4 lines** (`"See more"` / `"Show less"` toggle).
  - **Trailer Card** (`data-testid="trailer-component"`, `max-width: 672px`, `background-color: #ffffff1a`, `border-radius: 8px`, `padding: 0 16px 0 12px`):
    - Always rendered in `large` size: `64×64px` artwork (requesting `SIZE_56`, `border-radius: 4px`, `#0000004d` overlay scrim) with centered medium transparent Play/Pause button (`data-testid="trailer-play-button"`), title (`line-height: 20px`, `dir="auto"`, turns `#1db954` when active), `"Trailer"` tag, Explicit/19+ badges, formatted duration, `...` menu, and right-click Episode Context Menu. Clicking play toggles trailer playback (`featureIdentifier: "show"`).
  - **Rating Button** (when rating exists and enabled): Displays average star rating formatted with locale `formatNumber` (`maximumFractionDigits: 1`), star icon (filled if user already rated), and compact total rating count in parentheses (`formatNumberCompact`), or `"No ratings"` if average is hidden. Clicking opens the **Rate Show Modal**.
  - **Topic Chips**: Wrappable links (`margin-block-end: 8px`, `margin-inline-end: 8px`, `:focus-visible` ring `2px solid #5b90ec` with `2px` offset and `0 0 0 5px #121212` halo); clicking navigates to the topic URI.
  - **Podcast Ad Leavebehinds** (`data-testid="show-leavebehinds-container"`): Displays up to **6** `40×40px` advertiser logos (or **5** logos + a `#121212` `40×40px` `+N` tile when `> 6`), with localized text for 1, 2, or `> 2` advertisers. Clicking navigates to the advertiser URL (if 1 ad) or `/show/:id/ads` (if multiple ads).
- **Web-only shelf**: `"More podcasts like this"` (`gcTime: 900000 ms`, `staleTime: 300000 ms`) renders at the bottom on Web only (omitted on Desktop).

### 2.4 Episode List, Filtering, Sorting, and Playback Metadata

- An episode that is not allowed in this country comes as `RestrictedContent`, with its address and nothing else, and
  counts in `totalCount` (seen live on 30 December 2026 as the newest episode of a show). We draw no row for it, as in
  playlists. How the official show page treats it: `unconfirmed`. Module `18163` leaves such entries out where it asks
  for songs and episodes by address. Chapters of a book that come like this get no row in gravify either.
- **Header toolbar**:
  - **Filter dropdown** (when `showApi.capabilities.canFilter`, persisted in `localStorage` key `showFilterParams-v2`; otherwise renders static `"All Episodes"` heading):
    1. **All episodes** (empty filter)
    2. **Unplayed** (`ISPLAYED == false`)
    3. **In progress** (`STARTEDPLAYING > 0`)
  - **Inline Search Filter** (shown when `canFilter` AND `enableShowEpisodeListHeaderFilter`, default `false`, `unconfirmed`, is true): Filters episodes by text query and highlights matched substrings in episode rows.
  - **Sort dropdown** (when `showApi.capabilities.canSort`, persisted in `localStorage` key `showSortParam`; default determined by `show.consumptionOrder`: `newest-to-oldest` for `episodic`/`recent`, `oldest-to-newest` for `sequential`):
    1. **Newest to oldest** (`PUBLISH_DATE DESC`)
    2. **Oldest to newest** (`PUBLISH_DATE ASC`)
- **Pagination**:
  - Desktop loads batches of **50** episodes automatically via infinite scroll.
  - Web loads **6** episodes initially with a `"Load more episodes"` button (`+6` per click).
- **ARIA & Playback context metadata**:
  - List uses ARIA grid (`aria-colcount: 6`, `aria-rowcount: nrValidItems`, `aria-posinset: index + 1`).
  - **Important**: Playback context metadata passes **hardcoded `PUBLISH_DATE ASC`** (oldest-to-newest) for `SORTING_CRITERIA` regardless of the active sort dropdown, and passes the active filter state for `FILTERING_PREDICATE` (`featureIdentifier: "show"`).
- **Episode row look**, seen in the running client on a show at 1920 px and in the search at 1440 and 1920 px:
  - The line above a row is an inset border of 2 px: `#212121`, then `#2a2a2a`. On a show also the first row has it, 48 px below the top of the search button. Picture and words begin 18 px below the top of the line. Chapters of an audiobook have the same line.
  - Date and length are `bodySmall` in white, with a bullet between them and 4 px on each side of it. The length is subdued once the episode was started.
- **Episode row interactions**:
  - Single click navigates to `/episode/:id`.
  - Play/Pause button toggles playback (passes content-rating gate; if paywalled & unsubscribed or anonymous, wraps in paywall lock prompt; if 19+ unplayable, clicking opens age verification modal; standard episodes on Web open activation popover).
  - Progress bar polls active playback position every `10000 ms` and auto-marks fully played when stopped if `position >= duration`.
  - Right-click opens **Episode Context Menu** (with `Mark as played` updating row state immediately).
  - Drag payload includes `[episodeUri]`, label `"<Episode> • <Show>"`, and show context URI.

---

## 3. Audiobook Page (`/show/:showId` for Audiobooks)

Evidence: modules `69127`, `52016`; `xpui/xpui-routes-show.css`; running client: `unconfirmed`.

### 3.1 Header, Sticky Top Bar, Action Bar, and Purchase/Cap States
- **Header**: Standard (or `XLARGE` with countdown timer for pre-releases; at `SMALL`/`XSMALL` breakpoints on pre-releases, cover art hides from the header and renders inside the countdown component).
  - Cover art click opens Cover Art Modal (`aria-label="web-player.audiobooks.open_cover_modal"`). Both cover art and title are draggable with `AUDIOBOOKS` MIME type and open Audiobook Context Menu on right-click.
  - Author links navigate to author pages.
  - Metadata row (inline in header when new entity header is enabled; inside action bar above buttons otherwise): Explicit badge, locale-formatted release/publish date (`{ month: "short", day: "numeric", year: "numeric" }` with new entity header, default locale date format otherwise; prefixed `"Releases on <date>"` for pre-releases), formatted total duration (`narrow` style in new header, `short` otherwise), and inline progress bar.
- **Sticky top bar** (on scroll): Displays the same primary CTA button as the action bar (Pre-Save / `"Go to audiobook"`, Buy / Free Checkout CTA, or medium Play/Pause/Locked button) plus the draggable Audiobook title with right-click Audiobook context menu.
- **Action Bar** (no Share button):
  1. **Pre-release CTA**: **Pre-Save** button (`isBook: true`); once the live countdown finishes, switches to **"Go to audiobook"** button that invalidates show cache and reloads the released book.
  2. **Buy / Free Checkout CTA** (when locked, not consumption-capped, and `checkoutOnWebOverlay` or `freeCheckout` is available): Primary CTA button (`disabled` while loading) calling `navigateToBookCheckoutUrl` (shows generic error snackbar on failure).
  3. **Standard / Locked / Capped Play Button** (otherwise):
     - Unlocked: Plays/resumes audiobook from `resumeEpisodeLink` (`featureIdentifier: "audiobook"`).
     - Consumption-capped: Clicking opens the **Listening Hours Cap Modal**.
     - Locked (not capped): Displays padlock icon wrapped in locked paywall prompt/sheet; clicking does not trigger playback.
  4. **Save to Your Library (`+` / Checkmark)**: Hidden during pre-release; **disabled when offline**.
  5. **Download Button**: Enabled only when unlocked and not consumption-capped; clicking while capped opens the Cap Modal.
  6. **More Options (`...`) Button**: Opens **Audiobook Context Menu**.

- **Where a book that is not out yet comes from** (`18163` `getMetadata`, `82856`, `50505`; running client: `unconfirmed`): the usual answer for the show fails. The page is then made of extended metadata: kind `138` (`PRERELEASE`: `2` release time, `3` entity with `3` name, `4` agents, `5` covers, `6` explicit) together with kind `52`, only while the release time lies in the future. The authors come from kind `178` and otherwise from the agents, the text from `54`, the topics from `83`. There is no rating.
  - The countdown is a box in the header with a cell for each unit and 16 px above it (`xpui/6029.css`; running client: `unconfirmed`). gravify's own form is one line of text below the header, on this page and on that of an album, with the same 16 px above it.
  - gravify asks for this only after the show answer was refused with 404, a GraphQL error or no data. That the server really refuses in one of these ways is `unconfirmed`.
  - gravify has no **Pre-save** button on this page. The official client writes the book into the set `prerelease` of the collection (`38796`, `55963`), a request gravify does not have. The album page saves with the library request instead, and nothing recorded shows that this works for a book.

### 3.2 About, Price, Sample, Rating, Chapters List, and Copyrights
- **Responsive layout**: Single-column below `LARGE`; 2-column grid (`2fr 1fr`, `column-gap: 4%`) at `LARGE` (`metadataLeft` + `chapters` left, `metadataRight` [Sample, Rating, Topics] right; chapters add `margin-right: 16px` at `@media (width >= 1280px)`).
- **Signifier / Price / Disclaimer**:
  - Displays listening-hours signifier (e.g., `"Included in Premium"`), OR price (only when locked, not capped, and `inAppPurchasesPolicy !== "notAllowed"`: shows `"Free"` description + explanation if both final and list prices are `0`, or formatted price with `line-through` retail list price when `finalPrice.amount < finalListPrice.amount`), plus optional disclaimer card (with unlimited icon if applicable).
- **Narrators & Description**: Localized `"Narrated by <names>"` plus HTML description clamped to **4 lines** (starts pre-expanded on pre-releases).
- **Sample Card** (when `sample.isPlayable`): Uses the same `large` (`64×64px` artwork) card layout as Podcast Trailers, labeled `"Sample"`. Plays independently from main chapter playback (active sample playback does not mark the main audiobook Play button as playing). Displays `...` Chapter context menu only when the audiobook is unlocked.
- **Rating & Topics**: Same locale-formatted rating button (hidden during pre-release) and topic chips as Podcasts.
- **Chapters List** (hidden during pre-release):
  - Fetches via `showApi.getBookContents` (`limit: 50`, excluding `sampleUri`); infinite scroll on Desktop (`50`/page), `"Load more chapters"` button on Web (`6`/page).
  - Each chapter row (`id="chapter-<index>"`, `data-testid="chapter-<index>"`):
    - **Double-click**: If capped -> opens Cap Modal; if locked -> logs paywall event (no modal); otherwise toggles chapter playback.
    - **Play/Pause button**: Secondary small button (`locked` when locked and not capped; `disabled` when unplayable, unlocked, and not capped); clicking follows the same cap/lock/play logic (`featureIdentifier: "audiobook"`). Active chapter title turns `#1db954` and updates progress live from player state; if the whole audiobook is marked finished, all chapters display as completed.
    - **Right-click / `...` button**: Opens **Audiobook Chapter Context Menu**, rendered **only** when unlocked and not consumption-capped.
- **Copyrights**: Rendered below chapters only when `enableAudiobookCopyrightsOverride` (default `false`; live account value `unconfirmed`) is true.
- **Web-only shelf**: `"More audiobooks like this"` renders on Web only (omitted on Desktop).

---

## 4. Podcast Episode Page (`/episode/:episodeId`)

Evidence: modules `16730`, `52016`; `xpui/xpui-routes-episode.css`; running client: `unconfirmed`.

### 4.1 Header, Sticky Top Bar, & Action Bar
- **Header**:
  - Tinted from extracted color of `coverArt[0].url` (omitted if age-restricted).
  - **Cover art visibility**:
    - Video episode with new entity header enabled and `16:9` cover images: displays `16:9` cover art (`stackArtworkOnSmallWidths: true`).
    - Otherwise, main header square cover art (`200×200px`, expanding to `232×232px` at `@media (width >= 1280px)`) is displayed **only** when the episode's cover art URLs differ from the parent show's cover art. If identical (and legacy header is active), omits the large header art and shows an inline `24px` (`20px` at `SMALL`/`XSMALL`) rounded-corner thumbnail beside the parent show name instead.
  - **Cover Art Modal**: Clicking the cover art opens the Cover Art Modal (`aria-label="web-player.episode.open_coverart_modal"`) **only** when `enableEpisodeCoverArtModal` (default `false`; live account value `unconfirmed`) is true AND the episode is not age-restricted.
  - **Title** (`data-testid="episodeTitle"`): Draggable (episode URI + name), right-click opens Episode Context Menu.
  - **Parent show link** (`data-testid="showTitle"`): Navigates to `/show/:showId` (or `contentHierarchyParent.uri`); right-click opens Episode Context Menu.
  - **Metadata row**: Video/Explicit/19+/age-restricted badges, localized release date, formatted duration, and live playback progress bar (polled every `10000 ms`, excluding standalone podcast chapter playback).
- **Sticky top bar** (on scroll): Medium Play/Pause/Locked button plus draggable episode title with right-click Episode Context Menu.
- **Action Bar**:
  - **Blocked episode banner**: Rendered above buttons when blocked. When `enableLibraryUserCustomizationDistribution` (default `false`; live account value `unconfirmed`) is true and episode permissions exist, reads `episode.permissions.basePermissionLevel === Blocked`; otherwise checks whether the parent show is blocked.
  - **Controls ordered left to right**:
    1. **Play / Pause Button**:
       - Resumes from `playedState.playPositionMilliseconds` (or pauses/resumes if already active and not playing a standalone chapter); `disabled` when unlocked and `!playability.playable`.
       - **Offline fallback**: When offline, constructs a single-item synthetic context so downloaded episodes still play.
       - **Paywalled (`isPaywalled && !isUserSubscribed`)**: Shows padlock icon wrapped in paywall prompt/sheet (unless anonymous).
       - **19+ unplayable**: Clicking opens age verification modal.
       - **Web-only restriction**: Standard episodes on Web trigger the activation popover (`activation-trigger-mme`).
    2. **Download Button**: Enabled when unlocked and downloadable.
    3. **Save to Your Episodes (`+` / Checkmark)** (or curation button when applicable).
    4. **Share Button** (conditional on share action bar support, `enableShareActionBarButton`, and share visibility; disabled when share action is disabled).
    5. **More Options (`...`) Button**: Opens **Episode Context Menu** (including `Mark as played`).

### 4.2 Content Tabs: Description, Transcript, and Chapters
- **Tab bar visibility**: Rendered when the episode has a playable transcript (`transcript.length > 0 && playability.playable`) OR at least one podcast chapter; otherwise renders Description directly with an `"Episode Description"` heading.
- **Sticky tab bar**: Becomes sticky at `65px` top threshold (`rootMargin: "-65px 100000px 0px 100000px"`). Switching tabs scrolls the container back up to `tabBarTop - 64px` if currently scrolled past it.
- **Tab 1 — Description (`value="description"`)**:
  - Optional content-information advisory card (`background: #2e77d0`, `border-radius: 4px`, `max-width: 672px`, `padding: 16px`, `invertedLight` CTA button).
  - Expandable HTML/plain description (`max-width: 672px`, clamped to **4 lines**, `"See more"` / `"Show less"`).
  - **Clickable timestamps**: Enabled when `playability.playable`; clicking seeks/starts playback at that millisecond offset.
  - **Automatic URL linkification**: Enabled only when `enablePodcastDescriptionAutomaticLinkification` (default `false`; live account value `unconfirmed`) is true AND `htmlDescription` is non-empty.
  - **"See all episodes" button**: Navigates to `/show/:showId`.
  - **Ad Leavebehinds**: Displays up to **3** recent ads heard during the episode (refreshes automatically when playback transitions from an `AD` back to an `EPISODE`), with a `"See all"` link if `> 3`.
  - **Comments section**: Lazily loaded (`GatedCommentsList`) when podcast comments are enabled.
- **Tab 2 — Transcript (`value="transcript"`, `data-testid="transcript-tab"`)**:
  - `aria-disabled="true"` until transcript content is available (`readAlongUrlV2` present in `READ_ALONG` mode, or decoded protobuf sections ready in `CDN` mode).
  - On Desktop, enables text selection (`--episode-transcript-user-select: text`) highlighted with the episode's `highContrast` dynamic background base color.
  - Styling: Disclaimer card (`border: 1px solid #ffffff4d`, `border-radius: 8px`, `width: min(465px, 75%)`, `padding: 16px`); sections `width: min(600px, 75%)`, `content-visibility: auto`, text `dir="auto"`; timestamp buttons turn `#fff` and underline on hover.
  - Controlled by `episodeTranscriptTabSource` (default `"CDN"`, values `"CDN"` | `"READ_ALONG"`; live account value `unconfirmed`):
    - **`CDN` mode** (also fallback if `readAlongUrlV2` is missing): Fetches binary protobuf from `transcript[0].cdnUrl`, decodes `PLAINTEXT_CONTENT` and `MUSIC_TRACK` (fallback plaintext) sections, and renders disclaimer + timestamp buttons + text blocks.
    - **`READ_ALONG` mode**: Fetches via Read-Along service (`maxSentenceLength: 500`, `excludeCC: true`), shows loading skeleton (1 disclaimer line + 2 blocks of timestamp + 3 text lines), creator-provided vs auto-generated disclaimer, optional music closed-caption rows (when `episodeTranscriptAdditionalSections`, default `false`, `unconfirmed`, is true), section titles, and clickable timestamps (hidden when `timeSyncedStatus` is neither `SENTENCE_SYNCED` nor `SYLLABLE_SYNCED`).
  - **Timestamp click**: Seeks/starts playback at `startMs` (`featureIdentifier: "episode"`).
- **Tab 3 — Chapters (`value="chapters"`, `data-testid="chapters-tab"`)**:
  - Renders the interactive Podcast Chapters list (`featureIdentifier: "episode"`, `size: "large"`). Can also be activated programmatically via chapter-tab navigation events.

---

## 5. Unresolved Server Flags Summary

Evidence: module `52016`; running client: `unconfirmed`.

All defaults below come from client declarations; live account overrides must be read in the running client:
- `enableShowTraits`: default `false`
- `enableShowEpisodeListHeaderFilter`: default `false`
- `enableAudiobookCopyrightsOverride`: default `false`
- `enableEpisodeCoverArtModal`: default `false`
- `episodeTranscriptTabSource`: default `"CDN"` (values: `"CDN"` | `"READ_ALONG"`)
- `episodeTranscriptAdditionalSections`: default `false`
- `enablePodcastDescriptionAutomaticLinkification`: default `false`
- `enableLibraryUserCustomizationDistribution`: default `false`
- `enableShareActionBarButton`: default `false`

## 6. Your Episodes (`/collection/your-episodes`)

Evidence: modules `37106` (page), `18640` (filters), `71348` and `70020` (search and order), `80282` (names and
directions of the orders), `49156` (loading and counting), `85506` (list). Running client: `unconfirmed`, there is no
picture of the page.

- The page is a list of episode rows, not a table of songs. An audiobook chapter gets a chapter row and a song a row of
  the same shape.
- Header: `#006450`, the picture with the bookmark, "Playlist", "Your Episodes", then the own picture and name as a link
  and "N episodes". There is no total length.
- Action bar: play only, no shuffle and no download. On the right the search in the list and the order.
- Orders: Title, Recently added, Release date, Creator. The start is Recently added. Title and Creator begin ascending,
  the two dates descending. A second choice of the same entry turns the direction.
- Filters below the action bar: Unplayed, Available offline, In Progress, Video. One can be on. The others go away then
  and a round button takes it off.
- Rows are asked for in steps of 50. Each row but the first has the line above it.
- A row plays the list from there on. The words of the search are marked in the title and the name of the show.
- Episodes can be dropped anywhere on the page to save them.
- Without episodes: "Add to Your Episodes", "Save episodes to this playlist by tapping the plus icon." and "Find
  podcasts", which leads to the podcast page of Browse.
- `unconfirmed`: the space around the filters, and what the page says when a filter leaves nothing. According to
  `49156` the number in the header is that of the filtered list. gravify keeps the number of all episodes there and
  says "No episodes available".
- gravify filters and sorts by itself. It loads all of the list for that and plays the rows in the order shown.
  Episodes that come as `RestrictedContent` get no row, see 2.4.

## Author page

Evidence: modules `53008` (page, `/author/:id` and `/author/:id/bibliography`) and `45268` (row of a book). Measured in the running client on one author without a description at 800x600, 1440x900 and 1920x1080.

- Rating, first topic, date and the E come with the books from the extended metadata: kinds `PODCAST_RATING` (37), `AUDIOBOOK_GENRE` (83), `AUDIOBOOK_SPECIFICS` (52) and `SHOW_V4` (11), read from `53008` and the readers in `65175`. A rating without `showAverage` is left out. No recording has an answer with them, so the fields are `unconfirmed`.
- Header as on a show, with a round portrait, "Author" above the name and no line below it. The sizes of the name are 32 and 24 px on a narrow page. The portrait is asked for in 16:9 first.
- Action row: Follow, then the dots.
- "Audiobooks" stands 8 px below the action row and is 29 px high; the rows begin 37 px below its top. The heading and "Show all" both lead to the bibliography, "Show all" is always there.
- At most five books. A row is at most 816 px wide and 184 px high, with a line above every row but the first.
  - Cover 112 px, 12 px from the edges, the words 16 px after it: title (one line), "Audiobook • <authors>" 24 px below, two lines of description 52 px below the title, then the numbers 48 px further: filled star of 12 px and rating with one digit, first topic, date with the whole month, length. They are white in `bodySmall`, 13 px apart with a bullet between them. Rating, topic and length are left out when unknown. The topic is a link.
  - Buttons 28 px above the lower edge: save, copy the link and more, 24 px each and 32 px apart. The last two show with the pointer or the focus in the row. The white play button of 32 px is on the right. A locked book has the lock there and opens its page, a used up monthly limit opens the notice about it.
  - Below 576 px the cover is 64 px with the title (two lines) and author beside it, centered on the cover. Description, numbers and buttons follow below, the buttons are 16 px. The row is 204 px high and grows with the second line of the title.
- About is a card with the picture behind it, name, Follow and the biography; a click opens a dialog with the pictures. `unconfirmed`, the measured author had no description. gravify shows the text without the card.
- The bibliography lists all books. Its header has the name as a link and buttons for list and grid, the choice is kept. `unconfirmed` in the running client. gravify has the list only.
