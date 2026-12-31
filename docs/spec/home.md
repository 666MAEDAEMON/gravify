# Home Page Specification

Clean-room specification of the Spotify Desktop Home page (`/`), Home subfeeds (`/home?facet=<id>`), and Full-Page Section view (`/section/:uri`), derived from `xpui` version `1.3.14.3042`.

**Evidence baseline**: Every behavior below is `code: read` and `running client: unconfirmed`. Every feature flag lists its client default as declared in code; the live runtime value for a given account must be confirmed in the running client.

---

## 1. Routes, Data Fetching, and Lifecycle

Evidence: modules `35882`, `47270`, `61637`, `1435`, `9692`, `44718`, `76843`, `52016`, `12664`, `34832`; `xpui/home-subfeed.css`; running client: `unconfirmed`.

- **Routes**:
  - `/`: Main Home feed. If a `?facet=` query parameter is present on `/`, redirects immediately to `/`. Mounts a playback referrer provider with value `"home"` so playback started from Home reports `featureIdentifier: "home"`.
  - `/home?facet=<chipId>`: Home subfeeds (Music, Podcasts, Audiobooks, Following subfeeds, Pinned, Pinned-by). If accessed without a facet or by an anonymous session with any facet, redirects to `/`.
  - `/section/:uri`: Full-page "Show all" shelf view.
- **Primary Home query**:
  - GraphQL query `home` with variables: local IANA time zone, `sp_t` cookie value (or empty string), active `facet` string, `sectionItemsLimit`, `includeHomeChapterVideoCards`, `homeEndUserIntegration`, and `includeEpisodeContentRatingsV2`.
  - `sectionItemsLimit` comes from remote config `homeSectionsLimits` (default `10`, range `10`–`40`; live account value `unconfirmed`).
  - Cache timings: `staleTime: 300000 ms` (5 minutes), `gcTime: 1800000 ms` (30 minutes), retains previous data as placeholder while switching facets.
  - **Window visibility pause (Desktop)**: When running on Desktop and the window visibility state is not `"visible"`, the query is disabled (`enabled: false`). If no cached data exists while hidden, it reports a loading state rather than an error.
  - **Facet error fallback**: If the `home` query fails (after retries) while a non-empty `facet` query parameter is active, the client deletes the `facet` query parameter from the current URL to recover. Note (confirmed in running client `1.3.14.3042`): navigating to an unrecognized facet such as `/home?facet=invalid-test-facet` returns HTTP 200 with a fallback Home feed rather than an error, so the URL retains `?facet=invalid-test-facet`.
  - **Web lazy slicing**: On Web only (non-crawler user agent on initial single-entry navigation), initial shelf rendering is sliced to `ceil((window.innerHeight - 64 - 90) / 260)` shelves and reveals all remaining shelves on the first scroll or after a `3000 ms` fallback timeout. Desktop renders all returned shelves directly without lazy slicing.
- **States**:
  - **Loading**:
    - Main Home (`/`): Renders while loading or while placeholder data is active: shortcuts grid skeleton (no title) followed by **6** shelf skeletons of **6** cards each (`data-testid="home-page-skeleton"`).
    - General subfeeds (`/home?facet=...`): Renders shortcuts skeleton plus **50** card skeletons (`data-testid="home-subfeed-page"`).
    - Pinned subfeeds: Renders **10** card skeletons.
    - Full-page section (`/section/:uri`): Renders **10** card skeletons with a title placeholder.
  - **Empty**:
    - Main Home or generic subfeed returning 0 sections renders the generic error page (`error.generic`).
    - Following subfeeds render a centered empty-state column (`min-height: 50vh`, `width: 100%`, `gap: var(--encore-spacing-looser)`, artwork `max-width: 350px`, text block `gap: var(--encore-spacing-tighter-4)`). See Section 6 for per-subfeed empty states.
  - **Error**:
    - Top-level Home query failure, non-`HomeResponsePayload` response, or `/section/:uri` query failure renders the standard error template with localized generic error text.
    - Our own choice: the first question is tried up to three times. While Home keeps failing it is asked again by itself, one request each time, after 2, 4, 8 up to 64 seconds. After a 403, or a 429 without a time, the wait is at least 60 seconds; a time that the server names is kept.
    - Our own choice: the first row begins where its placeholder was. On a page without filter chips it begins 20 px below the upper edge.
    - The top shortcuts grid is wrapped in its own error boundary so a shortcuts rendering failure does not crash the rest of Home.
  - **Offline**:
    - When offline, the top Home header gradient is hidden (`display: none`) and the entire top shortcuts grid renders nothing.
    - Cached Home shelves still render if present in cache; podcast Following subfeed exposes an `AVAILABLE_OFFLINE` filter chip.

---

## 2. Header Gradient and Dynamic Background Color

Evidence: modules `65272`, `11387`, `60272`, `8926`, `12664`; `xpui/dwp-home-header.css`; running client: `unconfirmed`.

- **Visual geometry and tokens**:
  - Positioned behind the top of Home: `position: absolute`, `z-index: -1`, `width: 100%`, `height: 256px`, `margin-top: 0`.
  - Background composite: `linear-gradient(rgba(0, 0, 0, 0.6) 0%, var(--background-base) 100%), var(--background-noise)` overlaid on the active extracted background color.
  - Color transition: `transition: background 1s ease`.
  - **Offline hide**: Hidden (`display: none`) whenever the client is offline.
- **Dynamic color source**:
  - When the shortcuts grid mounts or its items change, the client batch-extracts dominant raw hex colors for every shortcut's primary artwork URL.
  - Default resting color is the first shortcut item's extracted hex color, falling back to `#535353`. If an active Home display ad has an extracted raw color, that ad color takes precedence whenever the color resets or a shortcut card unmounts.
  - **Hover interaction**: Entering any shortcut card updates the header background color to that shortcut's extracted hex color (falling back to `#535353`); leaving restores the resting color (ad color if present, otherwise item 0's color).

---

## 3. Filter Chips Row

Evidence: modules `52036`, `47270`, `24882`, `34832`, `52016`; `xpui/dwp-home-chips-row.css`; running client: `unconfirmed`.

- **Visibility and loading**:
  - Rendered only when the user is logged in (not anonymous), personalized recommendations are enabled (not in DSA non-personalized mode), there is no Home query error, and `homeChips` data is present.
  - While `homeChips` has not yet loaded (before the first response), displays a loading title skeleton (`titleMedium`, 25 characters) in place of the chips row.
  - Hidden completely if personalized recommendations are disabled, the user is anonymous, or an error occurs after data exists.
- **Layout, sticky behavior, and edge masking**:
  - Sticky container (`position: sticky`, `top: 0`, `z-index: 1`, `padding-top: 8px`) with a `1px` intersection sentinel above it.
  - Inner row height: `56px`, horizontal padding `var(--content-spacing)` (overridden to `40px` inline padding in the Home chips row).
  - Sticky background layer starts at `opacity: 0` with `background-color: var(--background-base)` (plus a `rgba(0, 0, 0, 0.6)` pseudo-element scrim when dynamic color is inactive) and transitions via `background-color 0.25s, opacity 0.4s ease-out` to `opacity: var(--top-bar-opacity, 1)` once scrolled past the sentinel.
  - Horizontal scroller uses a `mask-image` linear gradient (`32px` to `72px` fade stops on both inline edges, `scroll-padding-inline: 72px`) with CSS scroll-driven animation where supported, plus carousel chevron buttons (`#0000002b`, or `--background-elevated-base` / `--background-elevated-highlight` fallback).
  - **RTL**: Edge mask start/end variables swap in `[dir="rtl"]`; sub-chip fade gradient flips from `to right` to `to left`.
- **Chip list, ordering, and click behavior**:
  - **All** chip: Always first, selected (`colorSet="invertedLight"`) when no facet is active. Clicking navigates to `/` (and closes any open parent sub-chips).
  - **Server-supplied facet chips**: Rendered in server order, excluding any chip with ID `"wrapped-chip"` or missing ID/label.
    - Clicking an unselected top-level chip navigates to `/home?facet=<id>` (and opens its sub-chips if it has any, closing previously open parent chips).
    - Clicking an already-selected top-level chip (or a parent whose child sub-chip is selected) closes open sub-chips and returns to `All` (`/`).
  - **Sub-chips (hierarchical facets)**:
    - Gated by `enableHomeFollowingSubfeeds` (default `false`; live account value `unconfirmed`).
    - Sub-chips appear immediately after their parent chip when the parent is open or the sub-chip itself is selected. Accessible name combines parent and child labels.
    - Visual overlap: Secondary sub-chips overlap the preceding chip by `48px` (`margin-inline-start: -48px`, `padding-inline-start: 48px`) with an unselected linear fade mask (`transparent` 0–`22px` into `--background-tinted-base` at `48px`, `--background-tinted-highlight` on hover/focus/active). On keyboard `:focus-visible`, the overlap collapses to `var(--encore-spacing-tighter-2)` (`z-index: 2`) and the gradient is replaced by solid `--background-tinted-highlight`.
    - Clicking an unselected sub-chip navigates to `/home?facet=<subChipId>`. Clicking an already-selected sub-chip returns to its parent facet (`/home?facet=<parentId>`).
  - **Highlighted chips**:
    - Gated by `enableHomeChipsHighlight` (default `false`; live account value `unconfirmed`). Applies to the first chip with a non-`"WRAPPED"` `highlightScheme`:
      - `NEW_RELEASES`: Unselected ring gradient `linear-gradient(to top right, #ffffff, <highlightColor || #ffffff>)` with ring thickness `round(devicePixelRatio * 1.5) / devicePixelRatio` px. When selected, background uses `<highlightColor>` (92% color-mix with black on hover/focus, 80% on active, 72% mixed with `--essential-subdued` during pending React transition; child sub-chip uses 87% resting, 80% hover/focus, 70% active).
      - Other non-`WRAPPED` schemes: Unselected ring gradient `linear-gradient(to top right, #ff8b1f, #ff4834, #2d28ff)` with no custom selected background color.
  - **Pinned / Pinned-by chips**:
    - Gated by `enableHomePin` (default `false`; live account value `unconfirmed`).
    - Separated from facet chips by a `1px × 20px` `#ffffff33` vertical divider (`margin-inline: 8px 16px`).
    - **Pinned** chip: Shown when at least 1 shelf URI is pinned; displays `"Pinned"` plus a count pill (`color: #000`, `background: #73aff7`, `border-radius: 8px`, `padding: 2px 6px`, `margin-inline-start: 8px`). Clicking navigates to `/home?facet=pinned`.
    - **Pinned by `<name>`** chip: Shown when viewing a shared pinned link; displays `"Pinned by <name>"` as a read-only indicator (no click handler).
- **Transition, focus, and keyboard**:
  - While a facet route transition is pending, chip CSS transitions are disabled and the newly selected chip uses `--essential-subdued` background.
  - Keyboard `:focus-visible` ring: `outline: 2px solid #5b90ec`, `outline-offset: 2px`, `box-shadow: 0 0 0 5px #121212`.
  - Chips are standard interactive buttons/chips inside the horizontal carousel scroller; `Enter` / `Space` activates the focused chip, and Tab / carousel navigation moves across chips.

---

## 4. Top Shortcuts Grid (`HomeShortsSectionData`)

Evidence: modules `60272`, `85795`, `24882`, `29327`, `12664`, `52016`; `xpui/6438.css`; running client: `unconfirmed`.

### 4.1 Item Ordering, Filtering, Greeting, and Responsive Breakpoints
- **Offline suppression**: When offline, the entire shortcuts section returns nothing (not rendered).
- **List preparation order**:
  1. Prepends any local override shortcut items (`home-shortcuts-override`) before the server-returned shortcut items.
  2. If the combined list has fewer than 8 items AND an odd count, drops the last item before error/dismiss filtering.
  3. Filters out errored items (except `Your Episodes`), filters out episodes dismissed in the current session, and caps the rendered list at **8 items**.
- **Time-of-day greeting header**:
  - Rendered **only** for anonymous sessions (`isAnonymous === true`), not for logged-in users.
  - Uses server greeting title if supplied, otherwise local hour: `05:00–11:59` (`home.morning`), `12:00–17:59` (`home.afternoon`), `18:00–04:59` (`home.evening`).
- **Container-width breakpoints** (`@container` inline-size on the shortcuts section):
  - The 2-to-3/4-column width threshold is driven by remote config `shortcutsGridMinSize` (default `700`, range `600`–`815`; live account value `unconfirmed`):
    - `<= 600`: threshold `600px`
    - `601`–`700`: threshold `700px` (default)
    - `701`–`814`: matches none of the three modifier classes; remains at the base 2-column grid
    - `>= 815`: threshold `815px`
  - **Below threshold (or `701–814` config)**: **2 columns**, `--item-height: 48px`, `grid-gap: 8px`.
  - **`>= threshold` and `< 1141px`**: **3 columns** (or **4 columns** when rendered item count is divisible by 4, i.e., 4 or 8 items), `--item-height: 48px`, `grid-gap: 8px`.
  - **`>= 1141px` and `< 1599px`**: `--item-height: 64px`, `grid-gap: 12px`; title typography upgrades from `bodySmallBold` to `bodyMediumBold`; play button upgrades from `small` to `medium`.
  - **`>= 1599px`**: `--item-height: 80px`, `grid-gap: 12px`.

### 4.2 Card Visuals, Truncation, Tooltips, and States
- **Card container**: `height: var(--item-height)`, `border-radius: 4px`, `background-color: var(--background-tinted-base)`, `transition: background-color 0.3s`, `container-type: size`.
- **Hover / Focus-within / Context-menu-open (`[data-context-menu-open="true"]`)**: Background changes to `#ffffff33` (`rgba(255, 255, 255, 0.2)`), reveals the trailing play button overlay (opacity `0` to `1` over `0.3s`, `box-shadow: 0 8px 8px rgba(0, 0, 0, 0.3)`), and updates the Home header gradient color on pointer enter (resets on pointer leave).
- **Coarse pointer (`@media (pointer: coarse)`)**: Play button overlay is hidden (`display: none`).
- **Cover art**: Square `var(--item-height) × var(--item-height)` (`box-shadow: 0 8px 24px rgba(0, 0, 0, 0.5)`, fallback background `#ffffff33`), lazy-loaded requesting `estimatedRenderWidth: 80`, `estimatedRenderHeight: 80`. Age-restricted shows/episodes omit artwork and show the age-restricted placeholder icon (`data-testid="age-restricted-placeholder-icon"`). `Your Episodes` displays its themed bookmark icon tile.
- **Title truncation and responsive card internals (`@container` height)**:
  - Default title uses 2-line clamp (`-webkit-line-clamp: 2`, `word-break: break-word`, `text-wrap: balance`, `title` attribute holds full name).
  - At card height `<= 63px`: horizontal content margin `8px`, vertical gap `2px`, trailing play/equalizer width `48px`, trailing new-episode dot width `24px`; if episode extra content is present, title clamps to **1 line**.
  - At card height `64px`–`79px`: horizontal content margin `16px`, vertical gap `4px`, trailing play/equalizer/indicator width `64px`; if episode extra content is present, title clamps to **1 line**.
  - At card height `>= 80px`: horizontal content margin `16px`, trailing width `64px`; title remains **2 lines** even when extra content is present.
- **Tooltips**:
  - Episode cover art shows a tooltip displaying the parent podcast name (disabled for non-episode entities).
  - Title element sets the native HTML `title` attribute to the entity name.
  - New-episode blue dot shows a tooltip with localized `"New episode"`.
- **Playing state**: When actively playing the shortcut URI, displays an animated equalizer on the trailing side (hiding any new-episode dot); hovering/focusing reveals the pause button over it.
- **Episode & Show indicators**:
  - **Episode extra content**: Shows green downloaded icon (`semanticColor="textBrightAccent"`) when downloaded, and a `4px`-tall progress bar (`semanticColor="essentialBase"`) when partially played (`resume > 0`, `duration > 0`, and not fully played; polls live playback position every `10000 ms` while active/playing). Marking an episode as played via context menu updates state and immediately dismisses the card from the grid.
  - **New-episode blue dot**: Shown on an Episode shortcut (or on a Show shortcut by querying its latest episode sorted by `PUBLISH_DATE DESC`, limit `1`) only when the episode release date is within **7 days** (`< 604,800,000 ms`), is not fully played, and resume position is `<= 5 minutes` (`<= 300,000 ms`, or absent).

### 4.3 Shortcut Card Interactions by Entity Type
| Entity Type | Single Click (Card Background) | Play Button Visible? | Play Button Click | Right-Click Context Menu | Drag |
| --- | --- | --- | --- | --- | --- |
| **Playlist / Liked Songs** | Navigates to `/playlist/:id` or `/collection/tracks`. **DJ / play-instead-of-navigating URIs**: clicking card background starts/pauses playback instead of navigating. | Yes (hidden if format list attributes mark unplayable) | Toggles playback (`featureIdentifier: "home"`, `referrerIdentifier: "home"`). | Playlist context menu; omitted for Liked Songs and DJ URIs. | Draggable (URI + name) |
| **Album** | Navigates to `/album/:id`. | Yes (unless marked unplayable) | Toggles playback (`home`). | Album context menu. | Draggable |
| **Artist** | Navigates to `/artist/:id`. | Yes (unless marked unplayable) | Toggles playback (`home`). | Artist context menu. | Draggable |
| **Show (Podcast)** (also fallback for unknown URI types) | Navigates to `/show/:id`. | **No** | N/A | Show context menu. | Draggable |
| **Episode** | Navigates to `/episode/:id`. | **Yes** (always shown) | Toggles playback (`home`). | Episode context menu (marking as played dismisses the card). | Draggable |
| **Audiobook** | Navigates to `/show/:id`. | Only if `enableAudiobookCardPlayButton` (default `false`; live account value `unconfirmed`) is true AND (`isPlayable` or consumption-cap explanation exists). | If consumption-capped, opens the Listening Hours Cap modal instead of playing; otherwise toggles playback. | Audiobook context menu. | Draggable |
| **Author** | Navigates to `/author/:id`. | **No** | N/A | Author context menu. | Draggable |
| **Your Episodes** | Navigates to `/collection/your-episodes`. | Yes | Toggles playback (`home`). | None. | Draggable |

- **Click layering, middle click, double click, and keyboard**:
  - A full-card background overlay (`data-testid="shortcut-background"`, `z-index: 0`) sits over the non-positioned text area (`cursor: pointer` on fine pointers) and handles single-click navigation (or playback for DJ URIs); the cover link and play button sit above it (`z-index: 2`).
  - No separate double-click handler; single click fires immediately.
  - Middle click on the cover/title anchor follows standard link behavior; the background overlay only listens to primary click.
  - Keyboard: Title link is Tab-focusable (`Enter` navigates); cover art link has `tabIndex={-1}` and `aria-hidden="true"` to prevent duplicate Tab stops; play button is Tab-focusable (`Enter`/`Space` toggles playback).

---

## 5. Home Shelves, Section Types, and 1D Feed Baseline Cards

Evidence: modules `61637`, `7002`, `52016`, `52440`, `83963`, `62171`; `xpui/home-ads-container.css`; running client: `unconfirmed`.

### 5.1 Shelf Coalescing, Ordering, Edge Detection, and Fixed-Shelf Suppression
- Adjacent `HomeFeedBaselineSectionData` items are coalesced into a single `HomeFeedBaselineUnifiedShelf` grid (`rowTruncationMethod: "floor"`).
- Insertion order when shortcuts (`HomeShortsSectionData`) is first: `[Shortcuts, <injected top shelves>, <DesktopOnboardingHomeShelf if active>, <remaining shelves>]`; otherwise injected shelves and onboarding shelf appear at the top.
- When the Desktop Onboarding Checklist is active and incomplete in the `NavAndHome` experiment variant, **fixed shelves** (`HomePromotionSectionData`, `HomeSpotlightSectionData`, `HomeNativeAdsSectionData`, `HomeYourDJSectionData`) are suppressed (`return null`).
- On container width resize, each direct child carousel shelf (`[data-shelf="carousel"]`) toggles the `data-shelf-notatedge` attribute according to whether it reaches the inline edge (RTL-aware).
- **Show all link**: Generic and Video shelves link to `/section/:uri` (or `/genre/:id` if the shelf header entity is a Genre). Recently Played links to the new Recents route when `enableNewRecentsPage` is enabled. Watch Feed shelves hide "Show all".

### 5.2 Section Types
| Section Type (`__typename`) | Behavior, Media & Controls | Gating Flag & Default |
| --- | --- | --- |
| `HomeShortsSectionData` | Top 6/8-card shortcut grid (Section 4). | Always on |
| `HomeGenericSectionData` | Standard horizontal card carousel (albums, playlists, artists, shows, episodes, audiobooks, users; includes podcast chapter video cards when `enableHomeChapterVideoCards` is enabled). Clicking navigates; play button toggles playback; right-click opens entity context menu. | Always on (`enableHomeChapterVideoCards` default `false`, `unconfirmed`) |
| `HomeGridSectionData` | Renders a low-density multi-row grid ONLY when `enableHybridHomeLowDensity` is true; otherwise falls back to a standard horizontal `HomeGenericSectionData` carousel. | `enableHybridHomeLowDensity` (default `false`, `unconfirmed`) |
| `HomeFeedBaselineSectionData` (coalesced into `HomeFeedBaselineUnifiedShelf`) | Rich 1D "Big Cards" for Album, Playlist, Episode (audio or 16:9 video), and Audiobook with recsplanation header icon/label, adaptive title sizing (`32px`/`24px`/`20px` switching around `430px` card width, 2-line clamp with tooltip when truncated), hover/toggle audio/video/Canvas previews, optional synced transcript overlay (`1500 ms` word buckets), animated 32-bar audio waveform canvas (`60 fps`, `500 ms` fade-out after stop), expandable footer ("Show more"/"Show less"), Save, `...` menu, right-click menu, Play, and drag-and-drop. Batch-prefetches preview media via GraphQL `feedBaselineLookup` (`gcTime: 1800000 ms`, `staleTime: 300000 ms`). See §5.3. | `enablePreviewPlayerPool` (default `false`), `enableFeedBaselineAudioPreviews` (default `false`), `enableFeedBaselineVideoPreviews` (default `false`), `enableFeedBaselineTranscripts` (default `false`), `enable1DCardPreviewReporting` (default `false`) — all `unconfirmed` |
| `HomeRecentlyPlayedSectionData` | When `enableNewRecentsPage` is **true**: renders a carousel of `Album`, `Artist`, `Playlist`, `PodcastEpisode` (with inline progress bar), and `Audiobook` items (1-line title clamp), subscribes live to `spotify:list:recents:main` to invalidate the `home` query, and fetches up to 3 child entity covers via `lookupChildEntities` for stacked playlist thumbnails. When **false**: renders the legacy recently-played carousel shelf. | `enableNewRecentsPage` (default `false`, `unconfirmed`) |
| `HomePromotionSectionData` | Native (`PromotionDefaultNative`) or Poster (`PromotionDefaultPoster`) promotional hero card (hidden if fixed shelves suppressed or previously disliked in localStorage `home-promotion-disliked:<uri>`). Supports Play (`featureIdentifier: "home_promotion"`), Save or Pre-Save (with localized `month: "long", day: "numeric"` release date), Share (copy link), external or internal navigation, and `...` / right-click "Not interested" (persists locally + POSTs dislike feedback). RTL-aware (`dir="rtl"`). | Server-driven (suppressed by `NavAndHome` onboarding) |
| `HomeSpotlightSectionData` | Editorial hero shelf supporting Album, Playlist, Episode, and Track (uses 16:9 video layout requesting `640×360` image for music-video tracks and video episodes; standard layout requests `300px` image). When `> 1` item, shows previous/next carousel buttons in header (tooltip `"Previous"` / `"Next"`, disabled at ends). Actions: Play (`featureIdentifier: "album"`, video tracks set single-track video metadata), Save, Share (share dialog or copy link), right-click context menu. | Server-driven (suppressed by `NavAndHome` onboarding) |
| `HomeNativeAdsSectionData` | Sponsored recommendation card for Album or Pre-Release (hidden if fixed shelves suppressed or disliked in localStorage `home-native-ads-not-interested:<uri>`). Actions: Play (released albums only, `featureIdentifier: "home_native_ad"`), Save / Pre-Save, `...` menu with **"Not interested"** (dismisses card, shows snackbar, POSTs dislike feedback). Shelf subtitle includes an info button (`data-testid="sponsored-recommendation-modal-trigger"`) opening an animated iframe modal (`https://sponsored-recommendations.spotify.com/desktop`, closes via Escape, backdrop, or close button). | Server-driven (suppressed by `NavAndHome` onboarding) |
| `HomeYourDJSectionData` | "Your DJ" fixed shelf (shown only when first item is a Playlist and fixed shelves are not suppressed). | `enableYourDJ` (default `false`, `unconfirmed`) |
| `HomeWatchFeedSectionData` | Horizontal carousel of portrait (`300×533` thumbnail) Discovery Feed cards with 2-line title (`dir="auto"`, `title` attribute). Hovering loads and loops the track's Canvas (disabled under `prefers-reduced-motion: reduce`). Clicking or pressing `Enter` (`role="button"`, `tabIndex={0}`) opens the Discovery Watch Feed overlay. Does not display a "Show all" link. | `enableWatchFeed` (default `false`, `unconfirmed`) |
| `HomeMusicVideosSectionData` | Horizontal carousel of 16:9 music video cards; "Show all" navigates to `/section/:uri`. | Server-driven |
| `HomePodcastVideosCarouselSectionData` | Horizontal carousel of 16:9 video podcast cards; "Show all" navigates to `/section/:uri`. | `enableHomePodcastVideosCarousel` (default `false`, `unconfirmed`) |
| `DesktopOnboardingHomeShelf` | Interactive onboarding checklist spotlight card carousel with prev/next buttons and completion celebration card (plays Lottie confetti once per `onboarding-checklist-confetti-celebrated` flag unless `prefers-reduced-motion: reduce`). | Account onboarding state (`NavAndHome` / `NavHomeAndSpotlight`) |
| Unrendered / no-op section types | `HomeOnboardingSectionData`, `HomeOnboardingSectionDataV2`, `HomeFeatureActivationSectionData`, `HomeFeatureActivationSectionDataV2`, `HomeContentEvaluationListSectionData`, `HomeHaloCarouselSectionData`, `HomeNewMusicFridayBannerSectionData` render nothing. | N/A |

- **Home Display Ad Container** (`xpui/home-ads-container.css`, module `62171`): Separate from `HomeNativeAdsSectionData`, top/inline display ads use `0.3s ease-out` slide (`±32px`) / fade entry animations, `48px × 48px` advertiser artwork, `1.91:1` media aspect ratio, responsive container breakpoints at `>= 480px`, `>= 704px`, and `>= 960px`, and can provide an extracted raw color to the Home header color provider.
- **DSA Banner**: Displayed at the top of Home (`data-testid="home-dsa-message-banner"`) whenever personalized recommendations are disabled (non-personalized DSA mode). Clicking the inline link opens the DSA information/control modal.

#### When there is no top promotion

Module `62171` omits the display container when there is no content. No placeholder
height remains above the chips. In the paired Home captures the container was
populated, so its absence in the running client is **unconfirmed**. The separate
`HomePromotionSectionData` shelf is not the top display container.

### 5.3 Feed Baseline 1D Big Card Preview Pools, Media Sizes, Reduced Motion, and Formatting
- **Preview player pools**: Home wraps shelves in three preview player pools — **Audio**, **Canvas**, and **Video** — each with `maxPlayers: 2` (used when `enablePreviewPlayerPool` is true; otherwise cards create standalone preview players).
  - Audio and Video pools participate in main-playback exclusivity and preview reporting (when `enable1DCardPreviewReporting` is true); Canvas pool is muted, looped, does not report previews, and does not participate in playback exclusivity.
  - Video and Canvas previews observe card visibility at `threshold: 0.5` intersection.
- gravify plays no sound of a preview, so its cards have no button for it. The silent picture, the words of an episode and the waves show under the pointer.
- **Reduced motion**: When `prefers-reduced-motion: reduce` matches, 1D card Canvas previews do not load or animate and fall back to static background artwork (`estimatedRenderWidth: 570`, `estimatedRenderHeight: 742`).
- **Requested image sizes**: Audio episode card main art requests `180 * devicePixelRatio` (`estimatedRenderSize: 180`), parent show badge requests `80 * devicePixelRatio` (`estimatedRenderSize: 80`), video poster requests `640×360`, carousel background requests `570×742`.
- **Date and number formatting**:
  - Episode release date and Audiobook publish date format via locale-aware `Intl.DateTimeFormat`: localized `"Today"` if same UTC date, short month + numeric day (`UTC`) if same UTC year, or short month + numeric year (`UTC`) if a prior/future year.
  - Audiobook average rating formats via locale-aware `formatNumber` with `maximumFractionDigits: 1`.

---

## 6. Home Subfeeds (`/home?facet=...`)

Evidence: modules `9692`, `47270`, `52016`; `xpui/home-subfeed.css`; running client: `unconfirmed`.

- **Music Following subfeed**:
  - Displays a header above the filtered Home shelves.
  - **Empty state** (when the first section has 0 items): Checks if the user follows at least 1 artist. If yes, shows an `"All caught up"` icon and message (no button). If no, shows an illustration, title, description, and an inverted CTA button navigating to `/genre/0JQ5DAqbMKFSi39LMRT0Cy`.
- **Podcasts Following subfeed** (`spotify:list:whats-new:podcasts`):
  - **Header toolbar**: Title, inline search/filter input (highlights matched substrings in episode title and subtitle), sort selector (**Publish date** default, or **Show name**), and filter chips: `UNPLAYED`, `AVAILABLE_OFFLINE`, `IN_PROGRESS`, `VIDEO`.
  - **Responsive header wrap**: Observes header width and wraps the title and search/sort controls onto two lines whenever `titleWidth + 188 + sortBoxWidth + 10 > containerWidth`.
  - **Playback**: Starts episodes in list order with `shuffle: false`, `repeat: REPEAT_NONE`, `featureIdentifier: "home"`.
  - **Empty state**:
    - If no filter is active AND the user follows at least 1 podcast (excluding `Your Episodes`): displays `"All caught up"` (no button).
    - If a filter is active (0 matching items) OR the user follows 0 podcasts: displays illustration, localized empty/filtered title and description, and a single inverted button navigating to `/genre/0JQ5DArNBzkmxXHCqFLx2J` (Browse Podcasts). There is no reset-filter button.
- **Pinned and Pinned-by subfeeds** (when `enableHomePin` is true):
  - Fetches pinned section URIs via `homeSections` GraphQL query (`sectionItemsLimit: homeSectionsLimits ?? 10`, `staleTime: 300000 ms`, `gcTime: 1800000 ms`). Redirects to `/` if the URI list is empty.
  - Displays a **"Share your home"** button that builds `https://open.spotify.com/home?facet=pinned-by&hpuris=<comma-separated-section-ids>&hpname=<display_name-or-id>`, copies it to the clipboard, and shows a `"Link copied"` snackbar.

---

## 7. Full-Page Section View (`/section/:uri`)

Evidence: modules `1435`, `44718`, `52016`; running client: `unconfirmed`.

- Reached by clicking **"Show all"** on a Home shelf.
- Queries GraphQL `homeSection` (`initialPageParam: 0`, `sectionItemsLimit: homeFullPageSectionsLimits ?? 20`, range `20`–`50`; `staleTime: 300000 ms`, `gcTime: 1800000 ms`).
- **Pagination caveat**: Although configured via `useInfiniteQuery` with `getNextPageParam` checking `pagingInfo.nextOffset > 0`, the component never destructures or calls `fetchNextPage`, so **only page 0 is loaded** (no scroll-triggered pagination).
- **Supported section types**: Renders only:
  - `HomeGenericSectionData` (standard responsive card grid)
  - `HomeMusicVideosSectionData` (16:9 music video card grid)
  - `HomePodcastVideosCarouselSectionData` (only if `enableHomePodcastVideosCarousel` is true)
  - `HomeGridSectionData` (only if `enableHybridHomeLowDensity` is true; section URI `spotify:section:0JQ5DAnM3wGh0gz1MXnu3K` is also coerced to `HomeGridSectionData` when this flag is enabled)
  - All other section types render nothing.
- **States**: Shows 10 loading skeleton cards while fetching; shows generic error page on query error, empty sections array, or non-`HomeSection` response.

---

## 8. Unresolved Server Flags Summary

Evidence: module `52016`; running client: `unconfirmed`.

All defaults below are read from client declarations; live account overrides must be read in the running client:
- `homeSectionsLimits`: default `10` (range `10`–`40`)
- `homeFullPageSectionsLimits`: default `20` (range `20`–`50`)
- `shortcutsGridMinSize`: default `700` (range `600`–`815`)
- `enableHomeFollowingSubfeeds`: default `false`
- `enableHomeChipsHighlight`: default `false`
- `enableHomePin`: default `false`
- `enableNewRecentsPage`: default `false`
- `enableYourDJ`: default `false`
- `enableWatchFeed`: default `false`
- `enableHybridHomeLowDensity`: default `false`
- `enableHomePodcastVideosCarousel`: default `false`
- `enableHomeChapterVideoCards`: default `false`
- `enableAudiobookCardPlayButton`: default `false`
- `enablePreviewPlayerPool`: default `false`
- `enableFeedBaselineAudioPreviews`: default `false`
- `enableFeedBaselineVideoPreviews`: default `false`
- `enableFeedBaselineTranscripts`: default `false`
- `enable1DCardPreviewReporting`: default `false`

### Regular shelves and grids

Modules `10852` and `82489` size the default grid by fitting whole columns of at least
180 px, with at least one column. The regular carousel in `287.css` sizes each slot
as a fraction of 1955 px. The divisor is 11 below 1024 px of main panel width,
10 below 2304 px and 9 thereafter. The last breakpoint is unconfirmed in the running client.

In the Section captures at 800×600, 1440×900 and 1920×1080 the main panel measures
416, 568 and 1048 px. The first row has 2, 3 and 5 covers of 180, 163 and 181 px,
with 24 px between covers. In the latter two Home captures the regular shelf has
154 and 172 px covers. The 48 px heading ends 20 px above the artwork.
The grid row pitch varies with wrapping. The observed first row step is 104 px more
than the cover side. At 1440×900 the second step is 289 px (image tops at 487 and 776),
22 px taller than the first. This matches one extra line of 16 px body text.
The maximum number of lines beyond this example is unconfirmed.

The Home captures for modules `60272` and `61637` show 32 px between the last
shortcut and the first regular shelf at panel widths 568 and 956 px, and 40 px at
1048 and 1436 px. The exact breakpoint between those samples is unconfirmed.
The shelf heading can include a 48 px image with 12 px before the text.
The paired captures have a masked slot above the chip row. That slot accounts
for 331, 280 and 336 px at 800×600, 1440×900 and 1920×1080 respectively.
