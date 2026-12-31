# Artist Page Specification

Clean-room specification of the Spotify Desktop Artist page (`/artist/:artistId`) and all Artist sub-routes, derived from `xpui` version `1.3.14.3042`.

**Evidence baseline**: Every behavior below is `code: read` and `running client: unconfirmed`. Every feature flag lists its client default as declared in code; the live runtime value for a given account must be confirmed in the running client.

---

## 1. Routes, Data Sources, Caching, and Prefetch

Evidence: modules `85637`, `62038`, `81550`, `52016`; running client: `unconfirmed`.

| Route | Page ID | GraphQL Query / Data Source | Cache & Prefetch |
| --- | --- | --- | --- |
| `/artist/:artistId` | `ARTIST` | `queryArtistOverview` (header `spotify-app-version: 896000000`) + local `libraryApi.getArtistView(uri)` (subscribes live to `UPDATE_ARTIST_VIEW`) + Top Tracks live list (`spotify:list:popular-release-segments-main-roles:artist_<id>`). If `?pageUri=<validSpotifyUri>` is present, redirects to `/artist/:artistId/discography` preserving query string. | `gcTime: 300000 ms`, `staleTime: 300000 ms`; prefetches Top Tracks list alongside overview |
| `/artist/:artistId/discography` and `/discography/:albumType` (`all`, `album`, `single`, `compilation`) | `ARTIST_ALBUMS` | `queryArtistDiscographyOverview` + `queryArtistDiscographyAll` / `Albums` / `Singles` / `Compilations` (`limit: 20` per page) | Overview `gcTime: 900000 ms` |
| `/artist/:artistId/featuring` | `ARTIST_FEATURING` | `queryArtistFeaturing` | `gcTime: 900000 ms` |
| `/artist/:artistId/related` | `ARTIST_RELATED` | `queryArtistRelated` | `gcTime: 900000 ms` |
| `/artist/:artistId/appears-on` | `ARTIST_APPEARS_ON` | `queryArtistAppearsOn` | `gcTime: 900000 ms` |
| `/artist/:artistId/playlists` | `ARTIST_PLAYLISTS` | `queryArtistPlaylists` | `gcTime: 900000 ms`, `staleTime: 300000 ms` |
| `/artist/:artistId/discovered-on` | `ARTIST_DISCOVERED_ON` | `queryArtistDiscoveredOn` | `gcTime: 900000 ms` |
| `/artist/:artistId/saved` | `ARTIST_SAVED_TRACKS` | `queryArtistMinimal` + live list `spotify:list:liked-songs-artist:<artistId>` + `libraryApi.getArtistView` | Live |
| `/artist/:artistId/saved-releases` | `ARTIST_SAVED_TRACKS` | `libraryApi.getArtistView` saved albums | Live |
| `/artist/:artistId/related-videos` | `ARTIST_MUSIC_VIDEOS` | `queryArtistRelatedVideos` (`showMapped: true`, `limit: 20` infinite scroll) | `gcTime: 900000 ms`, `staleTime: 900000 ms` |
| `/artist/:artistId/related-other-videos` | `ARTIST_RELATED_VIDEOS` | `queryArtistRelatedVideos` (`showUnmapped: true`, `limit: 20` infinite scroll) | `gcTime: 900000 ms`, `staleTime: 900000 ms` |
| `/artist/:artistId/concerts` | `ARTIST_CONCERTS` | `ArtistConcertsPageLocation` (logged-in only) + `ArtistConcerts` | Standard query defaults |

- **Loading & error states**: All sub-routes render the standard loading/error page template with route-specific localized error strings (`error.request-artist-failure`, `error.request-artist-discography`, `error.request-artist-featuring`, `error.request-related-artists`, `error.request-artist-appears-on`, `error.request-artist-playlists`, `error.request-artist-related-videos`, `concert.error.concert_not_found_title`).
- **Related Music Videos anonymous redirect**: On `/artist/:artistId/related-videos`, anonymous sessions without video eligibility redirect (`replace: true`) back to `/artist/:artistId` unless held back by `enableMusicVideoThumbnailsSeoHoldbackDwp` (default `false`; live account value `unconfirmed`) outside the SEO experiment bucket. Restricted tracks are filtered out for anonymous sessions.

---

## 2. Artist Header & Badges Modal

Evidence: modules `85637`, `8926`, `43395`, `52016`; running client: `unconfirmed`.

- **Visual modes**:
  - **Full-bleed header** (when `headerImage.sources.length > 0`): `heightProfile: FULL_BLEED`, renders full-bleed banner artwork and omits the circular avatar image. Header background color uses `headerImage.extractedColors.colorRaw.hex || avatarImage.extractedColors.colorRaw.hex` (populated from `wideFullBleedImage` dynamic colors when present).
  - **Standard header** (no header image): Renders circular artist avatar (`shape: CIRCLE`, `placeholderType="artist"`), draggable with artist URI, right-click opens Artist context menu.
- **Header Image Modal**: When a header image exists AND `enableArtistHeaderImageModal` (default `false`; live account value `unconfirmed`) is true, clicking the banner opens a full-screen image modal (`aria-label="web-player.artist.open_header_image_modal"`). Closes via `Escape`, backdrop click, or close button.
- **Title**: Draggable (artist URI + name); right-click opens Artist context menu; `dir="auto"`. Uses the adaptive 2-line title (`maxLines: 2`, `data-testid="adaptiveEntityTitle"`) when `enableAdaptiveTitleEntities` (default `false`; live account value `unconfirmed`) is true AND the new dynamic entity header is inactive.
- **Verification, AI Persona, and Fresh Finds Forward badges**:
  - Displays the **AI Persona** badge (`size="large"`) when AI persona metadata is non-null and AI persona display is enabled; otherwise displays the **Verified Artist** badge when verified.
  - When a header image exists, renders the **Fresh Finds Forward** badge component if active.
  - Clicking any badge opens the **Artist Badges Modal** (`aria-label="artist.badges-modal.title"`), showing AI Persona or Verified explanation, Fresh Finds Forward cohort year with an Explore link (`spotify:genre:0JQ5DAqbMKFImHYGo3eTSg`, gated on `enableFreshFindsForward`, default `false`, `unconfirmed`, AND status `FRESH_FINDS_FORWARD_STATUS_ACTIVE`), and artist facts when enabled. Closes via `Escape`, backdrop click, or close button.
- **Monthly listeners**: Displays locale-formatted compact number visually (`aria-hidden="true"`, e.g., `12.3M monthly listeners`) paired with a visually hidden screen-reader exact formatted count.
- **Sticky top bar** (revealed on scroll): Medium Play/Pause button (plays `artistUri`, does not check `isArtistBanned`) plus artist name (draggable, right-click opens Artist context menu).

---

## 3. Action Bar

Evidence: modules `85637`, `8926`; running client: `unconfirmed`.

- **Background color**: Uses `wideFullBleedImage.higherContrast.backgroundBase` (hex), falling back to `avatarImage.extractedColors.colorRaw.hex`, then `#535353`.
- **Controls ordered left to right**:
  1. **Play / Pause Button**: Hidden when the artist is **banned** (`isArtistBanned === true`). Plays the artist's Top Tracks live list (`spotify:list:popular-release-segments-main-roles:artist_<id>`, falling back to `artistUri`; `featureIdentifier: "artist"`).
  2. **Watch Feed Clip Entry** (conditional): Shown when `watchFeedEntrypoint` is present.
  3. **Shuffle Button** (conditional): Shown when shuffle-on-entity-page is enabled AND the artist is **not** banned.
  4. **Follow / Following Button OR Unban Button**:
     - **Normal artist**: Pill toggle button (`"Follow"` / `"Following"`) invoking the library follow/unfollow mutation.
     - **Banned artist**: Replaced by the **Unban** icon button (`data-testid="ban-button"`, tooltip localized `"Allow to play this artist"` / unban label); clicking clears the artist ban.
  5. **More Options (`...`) Button**: Opens the **Artist Context Menu** (Follow, Don't play this artist, Go to artist radio, Report, Share — see [context-menus.md](./context-menus.md)).

---

## 4. Main Overview Page Sections (`/artist/:artistId`)

Evidence: modules `85637`, `69497`, `52016`; `xpui/xpui-routes-artist.css`; running client: `unconfirmed` unless a part says otherwise.

### 4.1 Popular Tracks and the side blocks
Confirmed in the running client on 29 December 2026 at 1440x900 and 1920x1080 (four artists, page grid of 4 and 6 columns);
read from module `85637` and `xpui-routes-artist.css`.

The side blocks are Upcoming release, You Liked and Artist pick, in this order. They stand **next to each other**, 24 px
apart, and wrap to a new line when they do not fit.

- From 6 columns, and with at least one block: Popular takes `min(columns - 3, 6)` columns on the left, the blocks share
  the 3 columns on the right. With fewer columns Popular takes the whole width and the blocks share one line below it.
- Upcoming release and You Liked are half as wide as that place, less 12 px. The Artist pick is as wide as its content and
  shrinks when the line is too short.
- The page has `floor((content width + 24) / 204)` columns: at least 180 px wide, 24 px apart (modules `10852`, `82489`).
- The gap between the rows of this grid is 24 px too, with 40 px below the last. The heading of a block is 29 px high with
  16 px below it. The heading of the discography follows 19 px after that.
- Beside the blocks Popular spans **three** rows of the grid. Two of them are empty, but their gaps count: the blocks have
  48 px more below them. When the blocks are higher than the songs, the discography moves down by that much.
- A wrapped line stands 24 px below the one before (seen: You Liked above a pick with its own picture at 1920x1080).
- Upcoming release was not seen, so all about it is `unconfirmed` in the running client.

1. **Popular Tracks**:
   - Heading: `"Popular"`.
   - Loading skeleton (`data-testid="popular-track-list-skeleton"`, `aria-busy="true"`): **5** rows of `56px` height (`gap: 16px`, `padding: 0 16px`, `40×40px` `4px`-radius artwork placeholder, `20`-char title, `8`-char playcount, `4`-char duration) plus an `8`-char `"See more"` placeholder.
   - Displays **5 tracks** initially (`hasHeaderRow: false`, list mode only, columns: Index, Artwork + Title, Playcount, Duration).
   - **"See more" / "Show less" toggle button** (shown only when `min(10, nrValidItems) > 5`): Expands from **5 to 10 tracks** and toggles back to 5. Styling: `padding: 16px`, text `#ffffffb3`, hover `#fff`, transparent background.
   - Playback uses `featureIdentifier: "artist"` on the top-tracks list URI. Row interactions follow [track-row.md](./track-row.md).
2. **Upcoming Release** (conditional, heading `"Release countdown"`, type `"Album"`, `"Single"`, `"EP"` or `"Compilation"`, module `76977`):
   - Uses `preReleaseV2` (native album URI) when `enableAlbumPrereleaseAsNativeAlbumEntryPoints` (default `false`; live account value `unconfirmed`) is true; otherwise legacy `preRelease`.
   - Displays `88×88px` eager-loaded cover art (`border-radius: 4px`), clickable title, and localized album type label; clicking artwork or title navigates to the pre-release/album page.
3. **Liked Songs / Saved by Artist** (conditional):
   - Shown when `numberOfExplicitlyLikedTracks > 0 || numberOfAlbums > 0` from local library artist view.
   - Displays `88px` circular artist avatar (`data-testid="saved-tracks-avatar"`) overlaid with a green heart badge (`textBrightAccent`), plus `"<N> song(s) • <M> release(s)"` (`data-testid="saved-tracks-link"`) and `"By <Artist>"`. Clicking avatar or link navigates to `/artist/:artistId/saved`.
   - gravify asks for this apart from `queryArtistOverview`, so the page never waits for it. How often it reads the saved songs is in [api-requests.md](api-requests.md).
4. **Artist Pick** (conditional):
   - Supports Album, Pre-Release, Artist, Playlist, Track, Episode, Music Video, Concert (renders concert card when venue exists), and Merch.
   - **Merch variant** (`data-testid="artist-pick-merch-container"`): Full-bleed product photo (`desiredWidth: 640`), optional `24px` avatar + single-line ellipsized comment pill (hidden if comment is empty, `title` tooltip), title, price, and `"Go to item"` button; clicking anywhere opens the external URL in a new tab (`target="_blank"`, `noopener`).
   - **Background-image variant** (`data-testid="artist-pick-with-background-container"`): Custom background photo (`estimatedRenderWidth: 343`, `estimatedRenderHeight: 250`), `24px` artist avatar + comment pill (falls back to `"Posted by <Artist>"`, single-line ellipsis with `title` tooltip), `76×76px` item cover art, title link, type subtitle, and a `32px` play/pause icon for Music Video picks. Draggable.
   - **Standard variant**: `88×88px` cover art (`radius: 4`, Episode/Pre-Release sources select `desiredHeight: 300`), `24px` avatar + comment/attribution line, title link, and type label. Draggable.
   - **Type label**: `Song`, `Artist`, `Playlist`, `Episode`, or the kind of the release (`Album`, `Single`, `EP`, `Compilation`), with "Upcoming" labels before the day of release. A Music Video pick shows the subtitle of the answer. `Song`, `Album` and `EP` were seen, the others are `unconfirmed`.
   - **Click behavior**: Clicking artwork on a Music Video pick opens Now Playing View if closed and toggles video playback (`featureIdentifier: "song_videos"`) without navigating; clicking other entities navigates to their route. The title of a Music Video pick does the same as its artwork. The pick is one when its `type` is `MUSIC_VIDEO`.

### 4.2 Discography Shelf
- **Heading**: `"Discography"`, always displays **"Show all"** linking to `/artist/:artistId/discography/<activeFilter>` (`all` for Popular releases, or `album`/`single`/`compilation`).
- **Filter chips** (`selectedColorSet="invertedLight"`): Renders non-empty buckets in order:
  1. **Popular releases** (default active; prepends `discography.latest` as first card tagged `latest: true`, deduplicated from the rest)
  2. **Albums**
  3. **Singles and EPs**
  4. **Compilations**
- **Measured** (artist-pick captures, both sizes): the box of the heading is 56 px high with the text 19 px from its top. The
  chips start 8 px below it, the cards 48 px below the top of the chips. "Show all" ends 8 px before the content does, ours ends with it like on the other shelves. The
  pictures of the cards start where the heading does: the grid begins 12 px further left, because a card has 12 px of
  its own around its picture.
- Clicking a chip switches the shelf in place. Release cards show type, display a restriction icon when `CatalogueRestricted`, navigate on click, play on play button, and open the Album context menu on right-click.

### 4.3 Subsequent Shelves & Cards (in rendered order)
1. **Featuring `<Artist>`** (`id="featuring"`, "Show all" -> `/featuring`): Horizontal shelf of playlists.
2. **Music Videos** (conditional, `id="related-videos"`, "Show all" -> `/related-videos`): Shown when `enableRelatedVideos` (default `false`, `unconfirmed`) is true and mapped music videos exist.
3. **Watch more from `<Artist>`** (conditional, `id="related-other-videos"`, "Show all" -> `/related-other-videos`): Shown when both `enableRelatedVideos` AND `enableUnmappedVideos` (default `false`, `unconfirmed`) are true.
4. **Unauthenticated Music Videos Preview Shelf** (conditional, `id="unauth-music-videos"`): Shown for eligible anonymous sessions; observes card visibility at `threshold: 0.5` and preloads CDN previews for at most **2** visible cards simultaneously.
5. **On Tour** (conditional): Shown when upcoming concerts exist. Renders up to **9** concerts in an unordered grid list with a `"View all upcoming concerts (<total>)"` link to `/concerts`.
6. **About Card + Merch Grid** (side-by-side when `columnCount >= 4`, stacked when `< 4`):
   - **About Card**: Clickable `<button>` (`background-color: #282828`, `border-radius: 8px`, hover zoom `scale(1.01)` with `transition: transform 0.25s linear`).
     - Displays the first landscape gallery image (`width >= height`, gallery picks `desiredLabel: "large", desiredSize: 600`, rendered as `height: 516px` background requested at `1000×516` under `linear-gradient(rgba(0, 0, 0, 0) 0%, rgba(0, 0, 0, 0.7) 100%)`), OR a `204px` circular artist avatar if no landscape gallery image exists.
     - **World rank badge** (when `worldRank > 0`): `#0d72ea` circle (`80px × 80px`, `top: 40px`, `inset-inline-end: 40px` RTL-aware) showing `#<rank>` and `"in the world"`.
     - Monthly listeners count + bio snippet (`dir="auto"`, clamped to **3 lines**).
     - Clicking opens the **Artist About Modal**:
       - Size: `width: 768px`, `min-width: 500px`, `max-height: 70vh`, `background-color: #121212`, `border-radius: 8px`.
       - Gallery carousel (`16:9` aspect ratio, `#000` backdrop, slide `transition: transform 0.5s`, `32px` circular prev/next buttons `#000000b3` hover `#121212` at `left: 48px` / `right: 48px`; `32px` close button at `top: 16px`, `inset-inline-end: 16px`).
       - Stats column: World rank badge, locale-formatted exact `Followers` and `Monthly Listeners`, all returned `topCities` rows (`"<city>, <country>"` + `"<N> listeners"`), external social links (`Facebook`, `X`, `Instagram`, `Wikipedia`, `Hire Me on SoundBetter` with referral UTM params, `WhatsApp Channel`, `TikTok`, `Other`; `target="_blank" rel="noopener noreferrer"`), and an inline **Report** button (shown only when `enableReportArtistAbout`, default `false`, `unconfirmed`, is true and artist is reportable; disabled when offline).
       - Bio column: Full bio (`dir="auto"`, clicking internal links closes the modal), `"Posted by <Artist>"` with `32px` avatar when `bioSource === Autobiography`, AI Persona / Verified / artist facts cards, and **Registered Artist Banner** (shown only when `enableRegisteredArtistBanner`, default `false`, `unconfirmed`, is true and `isRegistered` is true).
       - Closes via `Escape`, backdrop click, or close button.
   - **Merch** (shown when merch items exist): Product cards opening external merchant URLs in a new tab.
7. **Discovered On** (`id="discovered-on"`, "Show all" -> `/discovered-on`): Playlists featuring the artist.
8. **Artist Playlists** (`id="artist-playlists"`, "Show all" -> `/playlists`): Playlists curated by the artist.
9. **Fans Also Like** (`id="fans-also-like"`, "Show all" -> `/related`): Circular artist cards.
10. **Appears On** (`id="appears-on"`, "Show all" -> `/appears-on`): Compilation and guest albums.

---

## 5. Discography Sub-Page (`/artist/:artistId/discography/:albumType`)

Evidence: module `85637`; `xpui/xpui-routes-artist.css`; running client: `unconfirmed`.

- **Empty discography**: If an artist has 0 releases across all buckets, renders the error page (`error.request-artist-discography`).
- **Sticky Header Bar** (`height: 40px`, `z-index: 3`, `top: 0` or `64px`, `box-shadow: 0 6px 10px rgba(0, 0, 0, 0.6)` when pinned):
  - Artist name link back to `/artist/:artistId`.
  - When scrolled past an album header in List mode (intersection `rootMargin: "-168px 100%"`), cross-fades the currently visible album's Play/Pause button and draggable album title into the top bar (`opacity` transition `0.3s`, `popLayout` animation). Switching view modes or scrolling back to top clears the pinned album title.
  - **Filter dropdown**: Non-empty buckets from `All`, `Albums`, `Singles and EPs`, `Compilations`. Selecting replaces the route (`replace: true`) with `/discography/<type>`.
  - **Sort & View Picker** (`role="combobox"`, `aria-controls="sort-and-view-picker"`, `aria-haspopup="true"`, `aria-expanded`, opens on click or `ArrowDown`):
    - **Sort by** (persisted in `localStorage` key `discographySortParam`, default `{ by: "DATE", order: "desc" }`):
      1. **Release date** (`DATE`; clicking active sort toggles `desc` ↔ `asc`, chevron flips up/down)
      2. **Name** (`NAME`; selecting starts with `desc`, clicking again toggles `asc`)
    - **View as** (persisted in `localStorage` key `discography-page-view-mode`, default `LIST`):
      1. **List** (`LIST`): Virtualized vertical list (`estimatedHeight: 500`, `nrRowsOverscan: 2`, `limit: 20` per GraphQL fetch). Each album header (`136×136px` cover art, `padding: 0 32px 32px`, first item `margin-top: 128px`) shows a 2-line ellipsized clickable/draggable album title, type + lock icon (if `CatalogueRestricted`) + release date + track count, secondary small Play/Pause button (`disabled` if unplayable), Save and Follow buttons, and `...` Album context menu, followed by the inline Album Tracklist (passes empty `discs`, so **no** multi-disc separators appear inline).
      2. **Grid** (`GRID`): Virtualized card grid (`margin-top: 64px`, `margin-inline: 12px`, `estimatedItemMaxHeight: 250`, `nrRowsOverscan: 2`).
- **Continuous playback context**: Playing any album creates a multi-page artist discography context (`hm://artistplaycontext/v1/page/spotify/album/<id>/km`, `disable-autoplay: "true"`, `featureIdentifier: "artist"`).

---

## 6. Saved by Artist (`/saved`) & Artist Concerts (`/concerts`) Sub-Pages

Evidence: module `85637`; running client: `unconfirmed`.

- **Saved by Artist (`/artist/:artistId/saved`)**:
  - Header shows `"Liked Songs by <Artist>"` and a medium Play/Pause button when `nrSavedTracks > 0`; if `nrSavedTracks === 0` and the user has saved albums, displays the saved-releases title **without** a Play/Pause button.
  - Tracklist reads `spotify:list:liked-songs-artist:<artistId>` (`featureIdentifier: "your_library"`, `liked-songs` columns). When the user also has saved albums (`nrSavedAlbums > 0`) AND `nrSavedTracks > 10`, initially caps the tracklist at **10** tracks with a **"See more" / "Show less"** toggle button.
  - Below tracks, renders up to **10** saved albums with a `"See all"` link to `/artist/:artistId/saved-releases`.
- **Artist Concerts (`/artist/:artistId/concerts`)**:
  - Full-bleed header (if artist has header image; sticky top bar shows `"<Artist> Tour Dates"`, no Play button) tinted from `avatarImage.extractedColors.colorDark.hex`. "All events" stands above the name.
  - Controls: **"Change location"** picker (hidden for anonymous sessions; updates location and invalidates `ArtistConcerts`) and **Share concert list** copy-link button.
  - Splits events into **"Near `<location>`"** (`nearbyConcerts`) and **"Other locations"** (`concerts` deduplicated against nearby).
  - **Empty states**: If either list is empty (or both are absent), renders localized `"No upcoming events"` plus an `invertedLight` **"Browse all events"** button linking to `/concerts`, followed by a bottom `"Find more"` promo banner linking to `/concerts`.
    An empty list near the place reads "No upcoming events near this location." and has no button. The other one reads "No upcoming events." and has it. The banner reads "Find more concerts near you" with the button "Find nearby concerts".

### Concerts

Modules `46334`, `33927`, `65962`, `14392` and `85637`; running client: `unconfirmed`.

- **On Tour**: 3 columns from a window of 1280, 2 below that, 1 up to 992, where only the first four are shown. Gaps are
  8 px. An entry is 80 px high and reaches 8 px to the left. Left a tile of 64 px (white at 10 %, radius 4) with the short
  month above the day, then the city, the name of the event, and weekday with time, a dot and the venue. Each takes one
  line.
- **Page with all concerts**: see [Concerts](concerts.md#all-concerts-of-an-artist).
- Times are those at the place of the event. The offset in the date is ignored.
- A click opens `/concert/:id` inside the program, never the browser.
- **Change location** (module `43618`): a window with a search field that has the focus ("Search locations"). Without text it
  offers "Use current location" and, under "Recent searches", the places chosen before, each with a button that removes it.
  Text brings suggestions with the full name of the place, the arrow keys and Tab move through them. A choice asks for
  confirmation and is saved as the place of the account, then the list is loaded again. The recent places are kept on the
  computer. Everything about the window is in [Concerts](concerts.md#change-location).
- **The page of a concert** is described in [Concerts](concerts.md#one-concert).

---

## 7. Unresolved Server Flags Summary

Evidence: modules `52016`, `43395`; running client: `unconfirmed`.

All defaults below come from client declarations; live account overrides must be read in the running client:
- `enableFreshFindsForward`: default `false`
- `enableArtistHeaderImageModal`: default `false`
- `enableAdaptiveTitleEntities`: default `false`
- `enableRelatedVideos`: default `false`
- `enableUnmappedVideos`: default `false`
- `enableAlbumPrereleaseAsNativeAlbumEntryPoints`: default `false`
- `enableMusicVideoThumbnailsSeoHoldbackDwp`: default `false`
- `enableRegisteredArtistBanner`: default `false`
- `enableReportArtistAbout`: default `false`

## 8. Measurements

From the default, discography and paired captures at the three sizes.

- The verified badge stands between the name and the monthly listeners. The listeners are plain text.
- The block of liked songs has the title "You Liked". Below it "N songs • M releases", then "By <artist>". The heart on
  the portrait is a green circle with a filled heart.
- An artist pick with a picture of its own is 343x250 with a radius of 8. The picture gets darker towards the bottom and
  ends in the color of the page. The note stands 15 px from the corner, the cover (76x76, radius 4) 16 px from the lower
  left corner. Title and type stand 20 px to the right of the cover, without a gap between them, in the middle of its
  height. The type is subdued.
- The other artist picks have a cover of 88x88. The text begins 16 px to the right of it, at the upper edge of the cover:
  the note, 8 px, the title (16 px bold), 4 px, the type (14 px, subdued).
- A note with a comment is black on a white pill, 28 px high: 2 px around the portrait of 24 px, 8 px to the text, 8 px
  after it. Without a comment it reads "Posted By <artist>", is 24 px high, subdued, and has no background.
- Hover changes nothing but the pointer over the cover or the picture. Seen on 29 December 2026.
- The grid of the discography has rows as high as their tallest card and nothing between them, like the other grids that
  load as they are scrolled ([cards-and-episode-rows.md](cards-and-episode-rows.md)). `unconfirmed` for this page.
- The sort and view menu of the discography closes after every choice, also after a view. Module `85637` keeps the
  default of the menu in `29243`, unlike playlists and albums. Read from code, `unconfirmed` in the running client.
