# User Profile Page Specification

Clean-room specification of the Spotify Desktop User Profile page (`/user/:username` and `/id/:accountId` / `/id/:accountId/username/:socialHandle`) and all profile sub-routes, derived from `xpui` version `1.3.14.3042`.

**Evidence baseline**: Every behavior below is `code: read` and `running client: unconfirmed`. Server-controlled flags list their code defaults; their live values on the running account must be read later.

---

## 1. Routes, URL Normalization, Data Sources, and Page States

Evidence: `87752` (`xpui-routes-profile.js`), `91371`, `59429`, `43133`, `43156`, `68575`, `43395`, `52016`.

### 1.1 Supported Routes and Queries

All User Profile View requests target `https://spclient.wg.spotify.com/user-profile-view/v3` with `accept: application/x-protobuf`. Legacy user URIs request `/profile/{username}...`; account-ID URIs request `/profile-by-id/{accountId}...` with optional `social_handle` query parameter.

| Route | Page ID | Data Source / Parameters | Access |
| --- | --- | --- | --- |
| `/user/:username` (or `/id/:accountId/username/:socialHandle`) | `PROFILE` | 1. Profile overview (`GET .../profile/{username}` with `playlist_limit=10`, `artist_limit=10`, `episode_limit=10`; `gcTime: 1800000 ms`).<br>2. Following list (`GET .../following`; `gcTime: 1800000 ms`) and Followers list (`GET .../followers`; `gcTime: 1800000 ms`), enabled only when signed in AND (`showFollows !== false` OR own profile).<br>3. Own profile only: GraphQL query `userTopContent` (`topArtistsLimit: 10`, `topTracksLimit: 4`, `sortBy: Affinity`, `timeRange: ShortTerm`, `staleTime: 300000 ms`, `gcTime: 1800000 ms`; top tracks included only when `enableUserTopTracks` is true). | Own & Other (requires `username` or `socialHandle` param; otherwise root route renders nothing) |
| `.../playlists` | `PROFILE_PLAYLISTS` | `GET .../playlists` (`offset: 0`, `limit: 200`, protobuf) | Own & Other |
| `.../top/artists` | `PROFILE_TOP_ARTISTS` | GraphQL `userTopContent` (`includeTopArtists: true`, `limit: 100`, `sortBy: Affinity`, `timeRange: ShortTerm`) | Own only (renders error state for other users) |
| `.../top/tracks` | `PROFILE_TOP_TRACKS` | GraphQL `userTopContent` (`includeTopTracks: true`, `limit: 100`, `sortBy: Affinity`, `timeRange: ShortTerm`) | Own only (error state for other users); redirects (`replace: true`) to the user's profile root if `enableUserTopTracks` is false |
| `.../recently-played-artists` | `PROFILE_RECENTLY_PLAYED_ARTISTS` | `GET .../artists` (`limit: 50`, protobuf) | Own & Other |
| `.../following` | `PROFILE_FOLLOWING` | `GET .../following` (protobuf) | Own & Other |
| `.../followers` | `PROFILE_FOLLOWERS` | `GET .../followers` (protobuf) | Own & Other |

- **Own-profile detection**: Determined by checking the user is not anonymous and either `accountId === currentUser.accountId` (when an `accountId` route param is present) or `username === currentUser.username`.
- **Account-ID / Social-Handle URL redirect**: When both `enableAccountIdProfileUrls` (default `false`) and `enableAccountIdUrlRedirect` (default `false`) are enabled and a legacy `/user/:username` URL (root or supported sub-route: `playlists`, `recently-played-artists`, `followers`, `following`, `top/artists`, `top/tracks`) is visited without an `accountId` param, queries GraphQL `userAccountId`. If the response returns a `User` with both `accountId` and `socialHandle`, replaces the URL (`replace: true`) with the canonical `/id/:accountId/username/:socialHandle/...` path while preserving query string and hash.
- **Live cache invalidation**: Subscribes to Rootlist operation-complete and Library operation-complete events, invalidating the overview profile query whenever playlists or library entries change.

### 1.2 Loading, Offline, Error, and Empty States

- **Offline**: While offline and data is not yet loaded, the loading page displays an offline icon (`xxxlarge`) and `"Not available while you're offline."` (`titleMedium`).
- **Loading**: Online loading waits **`1000 ms`** before showing the centered loading spinner (to prevent flash on fast responses). If loading does not complete within **`30000 ms`**, it automatically transitions to the error state.
- **Error**: Shows an error icon (`xxxlarge`), `"Couldn't find that page"` (`titleMedium`), and `"Search for something else?"` (`bodyMedium`).
  - Note: On the profile overview route, query errors are not passed explicitly to the loading page (`hasError` is always `false`); a failed overview fetch therefore stays in loading state until the `30000 ms` timeout triggers the error screen. On sub-routes (`playlists`, `recently-played-artists`, `followers`, `following`, `top/artists`, `top/tracks`), errors transition immediately.
- **Empty profile overview**: If none of Top Artists, Top Tracks, Public Playlists, Recently Played Artists, Followers (when visible), or Following (when visible) have any items, renders centered `titleMedium` (`textBase`) text `"No recent activity."` with `40px` vertical margin below the header and action bar.
- **Empty top sub-pages**: If `/top/artists` or `/top/tracks` returns zero items (after filtering out tracks with null `albumOfTrack`), the sub-page renders blank (`null`).

---

## 2. Profile Header

Evidence: `87752`, `25314`, `88898`, `42819`, `77022`, `xpui-routes-profile.css`.

- **Background gradient and color**:
  - Header background color is extracted from the profile API response's avatar URL (`imageUrl`), even on own profile.
  - The color is `colorRaw` of the extracted colors of that picture (`fetchExtractedColors`, module `59130`). Without a picture or an answer it is `#535353`. The color of the profile answer itself is not used. Confirmed in the running client on the own and on a foreign profile (header pixels at 1440x900).
  - Background gradient fades smoothly (`opacity 0.3s ease-in-out 0.1s`; `transition: none` under `prefers-reduced-motion: reduce`), using OKLCH interpolation where supported.
  - In RTL (`dir="rtl"`), the top-bar radial backdrop mirrors its focal point horizontally from `14% 12%` to `86% 12%`.
- **Avatar** (circular, user placeholder icon when no image is set):
  - **Responsive dimensions**: `192 × 192 px` with `24px` trailing inline margin (`margin-inline-end: 24px`), scaling up to `232 × 232 px` at viewport width `>= 1280px`.
  - **Data source**: Own profile displays the Redux current-user avatar image (selected for best size) so edits appear immediately; foreign profiles display the profile API's `imageUrl`.
  - **Own profile edit overlay** (when `!editImageDisabled`): Hovering or keyboard-focusing (`:focus-visible`; hidden on non-visible programmatic focus) reveals a circular full-size overlay button (`opacity: 0 -> 1`) with an `xlarge` pencil icon and `"Choose photo"` label. Background is `#282828` when no image is loaded and `rgba(0, 0, 0, 0.7)` when an image is loaded. Clicking opens the **Edit Profile Details Modal** and immediately opens the OS file picker.
  - **Other user's profile** (or when `editImageDisabled` is true): Non-editable, not draggable.
  - **Right-click**: Opens the User Context Menu (without the `"Edit profile"` item; see Section 3).
- **Type label**:
  - Displays `"Profile"` above the display name, preceded by a verified badge icon (`medium`, white over image) when `isVerified` is true.
  - **Flagged visibility**: Hidden entirely when `enableEntityHeaderNew` (default `false`) is enabled.
- **Display Name**:
  - **Data source**: Own profile displays the Redux current-user display name; foreign profiles display the profile API's `name`.
  - **Typography & truncation**: Uses adaptive title sizing with `dir="auto"`. Under the default header, steps down through preset headline sizes (including `4.5rem` and `3rem`, debounced `200 ms` on resize) until single-line fit or wraps with `text-wrap: balance` at the smallest step. Under `enableEntityHeaderNew`, uses Encore Adaptive Title (`maxLines: 1`).
  - **Own profile** (when `!editNameDisabled`): Rendered as a clickable `<button>` with native tooltip (`title="Edit details"`). Clicking opens the **Edit Profile Details Modal** (without auto-opening the file picker).
  - **Other user's profile** (or when `editNameDisabled` is true): Plain non-clickable heading.
  - **Right-click**: Opens the User Context Menu (without `"Edit profile"`).
- **Metadata Row** (horizontal wrapping flex row with `•` bullet separators, omitting zero/false items):
  1. `<N> Public Playlist` / `<N> Public Playlists` (plain text, shown when `totalPublicPlaylistsCount > 0`).
  2. `<N> Follower` / `<N> Followers` (shown when `followersCount > 0`; clickable `textBase` link to `.../followers` for signed-in users, plain text for anonymous users).
  3. `<N> Following` (shown when `followingCount > 0`; clickable `textBase` link to `.../following` for signed-in users, plain text for anonymous users).
  4. `"(Follows you)"` (plain text, shown when the current user's URI appears in this profile's fetched `following` list; therefore not shown if `showFollows === false` prevented fetching the following list).
- **Measured in the running client** (own and foreign profile at 800x600, 1440x900 and 1920x1080, element boxes and pixels):
  - A line of the metadata row is 20 px high and the row ends at the lower edge of the portrait. The words of plain items, `(Follows you)` and the bullets are white at 70 %, the two links are white. A bullet stands 4 px after its item and belongs to it: when the row breaks, the bullet stays at the end of the line. The next item starts 13 px after the end of the previous one.
  - On a narrow page the name keeps the large sizes and steps through 96, 72, 48 and 32 px until it fits on one line (module `42819`, no `scaleAtMinWidth` is passed); genres do the same. Every other header steps through 32 and 24 px there. Only the width decides, not the height.
  - The settings button is a gear of 24 px at the left edge, the dots follow after one side margin.
  - The heading "Top artists this month" is 51 px high with its second line 30 px below the first in `bodySmall`; the cards begin 59 px below its top, 56 px on the other shelves. "Show all" ends 8 px before the content edge, ours ends with it.
  - A public playlist shows only `<N> Followers` under its name, or `By <owner>` when it has none.
- **Sticky top bar** (`64px` height): Shows the profile display name once scrolled past the header; right-clicking opens the User Context Menu (without `"Edit profile"`).

---

## 3. Action Bar and User Context Menu (Own vs Other User)

Evidence: `87752`, `35814`, `48249`, `1555`, `23757`, `xpui-routes-profile.css`.

### 3.1 Action Bar Controls
- **Other User's Profile**:
  1. **Follow / Following button**: Toggles follow state via the Follow API. **Disabled when offline**.
  2. **More Options (`...`) button** (`aria-label` `"More options for <Name>"`): Opens the User Context Menu.
- **Own Profile**:
  1. **Settings icon button** (condensed icon-only button, tooltip and `aria-label`: `"Go to settings"`): Navigates to `/preferences?highlight=publish_new_playlists` (targeting "Publish my new playlists on my profile"; note the desktop settings page does not currently attach a highlight ref to that toggle).
  2. **More Options (`...`) button**: Opens the User Context Menu with the `"Edit profile"` callback enabled.

### 3.2 User Context Menu (Exact Item Order and Conditions)
Each item is omitted when its condition is not met:

| Order | Item | Shown On | Conditions & States |
| --- | --- | --- | --- |
| 1 | **Follow** / **Unfollow** | Other user only | Disabled when offline. Unfollow shows a green (`textBrightAccent`) checkmark icon; Follow shows subdued icon. |
| 2 | **Hide their activity** / **Show their activity** | Other user only | Shown only when opened from profile header/action bar (`showListeningActivityVisibilityAction`), `enableHideListeningActivityFromProfile` (default `false`) is true, Friend Activity is available, and `POST https://spclient.wg.spotify.com/listening-activity/v1/hidden/state` (`staleTime: 30000 ms`, `gcTime: 600000 ms`) returns `VISIBLE_CAN_HIDE` or `HIDDEN_CAN_UNHIDE`. Disabled while offline or request pending. Toggling calls `PUT .../listening-activity/v1/hide` and shows a `7000 ms` snackbar with an **Undo** action (or generic error snackbar on failure). |
| 3 | **Remove user from Jam** | Active Jam member | Shown only during an active Jam session when the current user has permission to remove that member. Opens the remove-participant confirmation modal. |
| 4 | **Block** / **Unblock** | Other user only (signed in) | Queries `GET .../socialgraph/v4/{me}/is-blocking/{target}`. Disabled when offline. Clicking **Block** opens a confirmation modal; clicking **Unblock** sends `DELETE .../is-blocking/{target}` and shows confirmation snackbar. |
| 5 | **Edit profile** | Own profile only | Shown **only** when opened from the Action Bar `...` button (not avatar, display name, or sticky top-bar right-click) AND at least one of `editImageDisabled` or `editNameDisabled` is false. Opens the Edit Profile Details Modal. |
| 6 | **Report** | Other user only | Shown when URI is reportable (`role="link"`, trailing external-link icon). Disabled when offline or `reportAbuseDisabled` is true. Opens report URL externally via session transfer. |
| 7 | **Copy link to profile** | Own & Other | Always shown. Holding `Alt` swaps the label live to **"Copy Spotify URI"** and copies `spotify:user:...` with a snackbar notice. |

---

## 4. Edit Profile Details Modal (Own Profile)

Evidence: `87752`, `5772`, `59429`, `xpui-routes-profile.css`.

- **Modal shell & responsive layout**:
  - Dark surface `#282828`, text `#fff`, `width: min(524px, 100vw - 32px)`, `max-height: calc(100vh - 32px)`, `border-radius: 8px`, `box-shadow: 0 4px 4px rgba(0, 0, 0, 0.3)`. Container queries enabled (`container-type: inline-size`).
  - Sticky header (`padding: 24px`) with `titleSmall` heading `"Profile details"` and `32 × 32 px` circular close (`×`) button (`aria-label="Close"`, default color `rgba(255,255,255,0.7)`, hover/focus background `rgba(255,255,255,0.1)`, active background `rgba(255,255,255,0.2)`). Closes on `Escape`, backdrop click, or close button.
  - **Default grid (`container width >= 520px`)**: Two columns (`180px auto`, `gap: 16px`, `padding: 0 24px 24px`): `180 × 180 px` circular avatar on the left; name input and right-aligned Save button on the right; legal disclaimer (`marginal` variant) spanning the bottom row.
  - **Narrow breakpoint (`@container (width < 520px)`)**: Collapses to a single `1fr` column (`padding: 0 20px 20px`, header `padding: 20px`), avatar shrinks to `144 × 144 px` centered, and the Save row stretches full width.
- **Error / status banner**: Rendered between header and form when active; height `32px`, `border-radius: 4px`, `margin: 0 24px 16px`, `padding: 0 8px`, white text on `#e22134` (error) or `#2e77d0` (info).
- **Avatar controls** (when `!editImageDisabled`):
  - Hovering or keyboard-focusing (`:focus-within`) inside the circular avatar fades in an overlay (`opacity: 0 -> 1`) containing three vertically stacked items: **"Choose photo"** button (underline on hover), `xlarge` pencil icon (`8px` vertical margin), and **"Remove photo"** button (underline on hover). When an image is loaded, the overlay has a circular `rgba(0, 0, 0, 0.7)` backdrop.
  - **Image validation rules**:
    - Allowed MIME types: `image/jpg`, `image/jpeg`, `image/png` (otherwise shows `"The file you selected isn't supported. Please choose a JPG or PNG file instead."`; unreadable image or `FileReader` failure shows the same error).
    - Maximum file size: **`10 MiB`** (`10 × 1,048,576` bytes; error: `"Image too large. Please select an image below 10MB."`).
    - Minimum dimensions: **`300 × 300 px`** (error: `"Image too small. Images must be at least 300x300."`).
    - Maximum dimensions: **`10000 × 10000 px`** (error: `"Image too big. Size must be less than 10000 by 10000 pixels."`).
  - **Upload flow**: Choosing a valid file clears any previous error, previews the image immediately from its data URL, overlays a circular `rgba(0, 0, 0, 0.5)` loading spinner on the avatar, and uploads the raw file via `POST https://image-upload.spotify.com/v4/user-profile` with `Content-Type: <file.type>`. Receives `uploadToken`; on failure displays `"Failed to upload image. Please try again."`.
  - **Remove photo**: Clears local preview and token and flags image removal (sent only when Save is clicked).
- **Display Name input** (`id="user-edit-name"`, `data-testid="user-edit-name-input"`):
  - `height: 40px`, `padding: 0 12px`, `font-size: 14px`, `border-radius: 4px`, `dir="auto"`, `maxLength: 32`, placeholder `"Add a display name"`.
  - Default background `rgba(255, 255, 255, 0.1)` with transparent border; focus background `#333` with `1px solid #535353` border and no default outline.
  - Floating `"Name"` label (`top: -12px`, `inset-inline-start: 10px`, `color: #b3b3b3`) starts hidden (`opacity: 0`) and fades in (`transition: opacity 0.2s`) on `:focus-within`.
  - Disabled when `editNameDisabled` is true (text dims to `var(--text-subdued)`).
- **Save button & submission** (`invertedLight`, `size="small"`, also triggered by pressing `Enter` in the form):
  - Disabled while uploading or saving; label changes from `"Save"` to `"Save..."`.
  - If trimmed display name length is `0`, blocks submission and displays `"Display name is required."`.
  - If neither name nor image was modified, closes the modal immediately without network calls.
  - Otherwise calls identity service (`https://spclient.wg.spotify.com/identity`):
    - Name changed: `POST /v3/user/username/{username}` with protobuf mask `["name"]`.
    - Image uploaded: `POST /v3/profile-image/{username}/{uploadToken}`.
    - Image removed: `DELETE /v3/profile-image/{username}`.
  - On success, updates Redux display name and avatar images and closes the modal. On error, re-enables the form and displays `"Failed to save profile changes. Please try again."`.

### 4.1 Measures

Read from `87752` and its styles. Seen in the running client on 29 December 2026 at 1440 and 1920 px: the dialog, the field
under the pointer and with the focus, and the pointer on *Save*, the close button and the picture. The narrow layout, an
error and the state while it saves are `unconfirmed`.

- The title begins 24 px (narrow 20 px) from the corner. A line of 1 px that cannot be seen ends the header, and the form
  begins right below it.
- Wide: the name is 38 px below the top of the picture and 40 px high, *Save* is 110 px below it and 32 px high, at the
  right edge. An empty place for further fields keeps its gap of 16 px between the two. The legal text is 16 px below
  the picture.
- Narrow: picture, name, *Save* and legal text below each other, 16 px apart, 32 px before *Save*, which stands at the left.
- Nothing is being edited when the dialog opens. The word "Name", 12 px bold, stands on the upper edge of the field only
  while it has the focus. A strip in the color of the dialog cuts the line of the field behind it.
- The ground of the field is white at 10 %, with the focus `#333` with a line of 1 px in `#535353`. The pointer changes nothing.
- The field takes 32 characters. It has no counter and no notice for more.
- The picture has a shadow of black at 50 %, 4 px down and 60 px soft, cut off at the edge of the dialog. It
  lies on the legal text, but not on the title and the fields.
- Over the picture stand "Choose photo", a pencil of 40 px and "Remove photo", 16 px regular. The texts begin and end
  30.5 px from the middle, the middle of the pencil is 2.5 px above it. The text under the pointer has a line below it.
  Only the two texts can be clicked. They are there without a picture too, then without the dark disc. Nothing fades.
- A field in the settings (`63757`: proxy, name of a preset) is always `#333`, 40 px, with 12 px of room, 14 px and corners of
  4 px.

---

## 5. Overview Page Shelves and Sub-Pages (Own vs Foreign Profile)

Evidence: `87752`, `73390`, `33722`, `37643`, `52016`.

Shelves render in strict vertical order with `40px` top margin between consecutive shelves (`min-height: 260px` per card shelf). Empty shelves are omitted. For card shelves, `"Show all"` appears whenever `total > visibleColumns` for the current container width.

| Order | Section Title | Own Profile | Foreign Profile | Data Source & Overview Limit | Sub-Page Route & Limit |
| --- | --- | --- | --- | --- | --- |
| 1 | **Top artists this month** (subtitle: `"Only visible to you"`) | Shown if non-empty | Never shown | GraphQL `userTopContent` (`topArtistsLimit: 10`, `Affinity` / `ShortTerm`) | `/top/artists` (up to **100** artists) |
| 2 | **Top tracks this month** (subtitle: `"Only visible to you"`) | Shown if `enableUserTopTracks` is true and non-empty | Never shown | GraphQL `userTopContent` (`topTracksLimit: 4`, `Affinity` / `ShortTerm`; drops tracks with null `albumOfTrack`) | `/top/tracks` (up to **100** tracks; `"Show all"` shown when `totalCount > 4`) |
| 3 | **Public Playlists** | Shown if non-empty | Shown if non-empty | Profile overview API (`playlist_limit: 10`) | `/playlists` (`offset: 0, limit: 200`) |
| 4 | **Recently played artists** | Shown if non-empty | Shown if non-empty | Profile overview API (`artist_limit: 10`) | `/recently-played-artists` (`limit: 50`) |
| 5 | **Followers** | Shown if signed in and non-empty | Shown if signed in, `showFollows !== false`, and non-empty | `GET .../followers` (all returned profiles; shelf truncates to visible row) | `/followers` (full grid) |
| 6 | **Following** | Shown if signed in and non-empty | Shown if signed in, `showFollows !== false`, and non-empty | `GET .../following` (all returned profiles; shelf truncates to visible row) | `/following` (full grid with filter chips) |

### 5.1 Top Tracks Tracklist Behavior (Overview & `/top/tracks`)
- 4-column tracklist (`#`, `Title & Artist`, `Album`, `Duration`), column persistence key `USER_TOP_TRACKS`, feature identifier `"profile"`, referrer `"user_profile"`.
- **Overview**: Renders up to **4** rows with no column header row (`hasHeaderRow: false`).
- **`/top/tracks` sub-page**: Renders up to **100** rows with column header row enabled (`hasHeaderRow: true`), beneath a `64px` top-spaced heading (`"Top tracks this month"` + `"Only visible to you"`).
- **Row interactions**: Single-click selects row; hover play button toggles play/pause (when playable); double-click starts playback in the top-tracks context; clicking artist or album links navigates to their pages; right-click or `...` opens the Track Context Menu; rows are draggable; artist-ban undo is supported. When `enableRelatedVideos` (default `false`) is enabled, music-video tracks may display a `16:9` video thumbnail (`40px` desired size) and video badge or `"Music video"` label. Explicit (`E`), `19+`, and download-availability badges render per standard track-row rules.

### 5.2 Card Interactions (Artists, Playlists, Profiles)
- **Playlist cards**: Square artwork (`300 × 300`), title, owner name, and follower count (`"<N> Followers"`, omitted if `0`). Click navigates to playlist; hover play button starts playback; right-click opens Playlist Context Menu; middle-click follows standard link behavior (`<a>` navigation).
- **Artist cards**: Circular avatar, artist name, `"Artist"` tag. Click navigates to artist; hover play button starts playback; right-click opens Artist Context Menu.
- **User profile cards** (Followers & Following): Circular avatar (user icon fallback, `titleLineClamp: 2`), display name, `"Profile"` tag. Not playable (no hover play button). Click navigates to `/user/:username` (or account-ID/handle URL when `enableAccountIdProfileUrls` is enabled and both `accountId` and `socialHandle` are present); right-click opens User Context Menu (without `"Edit profile"` or listening-activity toggle).

### 5.3 Following Sub-Page Filter Chips (`/following`)
- Displayed below the `"Following"` heading (`margin-bottom: 12px`) **only when** the user follows **both** at least one artist AND at least one user profile.
- Three single-select `invertedLight` chips in order: **All** (default), **Artists**, **Profiles**.

---

## 6. Unresolved Server Flags Summary

Defaults read from `52016` and `43395`; live values on the running account must be read later (`running client: unconfirmed`):
- `enableUserTopTracks` (default `true`, loading fallback `true`): Controls Top Tracks shelf on own profile and `/top/tracks` route.
- `enableRelatedVideos` (default `false`): Controls music-video thumbnails and badges in Top Tracks rows.
- `enableEntityHeaderNew` (default `false`): Switches profile header to Encore Adaptive Title and hides the `"Profile"` type label / verified badge row.
- `enableHideListeningActivityFromProfile` (default `false`): Enables `"Hide their activity"` / `"Show their activity"` in another user's profile context menu.
- `enableAccountIdProfileUrls` (default `false`): Enables `/id/:accountId` and `/id/:accountId/username/:socialHandle` profile links and resolution.
- `enableAccountIdUrlRedirect` (default `false`): Redirects legacy `/user/:username` URLs to canonical account-ID/handle URLs (requires `enableAccountIdProfileUrls`).
