# Spotify Desktop API Requests (`1.3.14.3042`)

Catalog of HTTP requests sent by the official Windows desktop client (`1.3.14.3042`), how `gravify-api` mirrors them, and where `gravify-api` uses HTTP fallbacks for data that the official desktop client fetches over its native Esperanto bridge.

- **Evidence sources**:
  - Decompiled webpack modules of Spotify Desktop `1.3.14.3042` (`%LOCALAPPDATA%\GravifyLab\decomp\modules\*.js`).
  - Offline snapshot recording (`%LOCALAPPDATA%\GravifyLab\snapshot\2026-12-29`, `275` API HTTP requests across `35` operations plus `8,299` native bridge calls).
  - Live remote-config flags ([live-flags.md](live-flags.md)).
- **Status convention**: Operations confirmed in both a decompiled module and the recorded snapshot are marked `confirmed (recording + module)`. Operations present in decompiled modules but not triggered during the snapshot walk are marked `module only (unconfirmed live)`. Operations absent from the desktop bundle (web-player GraphQL fallbacks used in place of Esperanto bridge RPCs) are marked `unconfirmed (desktop uses bridge)`.

## Common HTTP Headers

| Header | Value | Evidence | Our setting |
| --- | --- | --- | --- |
| `App-Platform` | `Win32_x86_64` on 64-bit Windows (`Win32` on 32-bit, `Win32_ARM64` on ARM64) | Module `18163` (`setGlobalRequestHeaders`), bridge `DesktopPlatformInfo.GetPlatformInfo` | `LiveConfig::app_platform` (`default_app_platform()`) |
| `Spotify-App-Version` | Desktop version (`1.3.14.3042`); overridden to `896000000` on `getAlbum` and `queryArtistOverview` | Modules `18163`, `78207`, `62038` | `LiveConfig::desktop_version` + per-request header override in `LiveTransport::execute_once` |
| `Accept-Language` | The chosen language with its full code, such as `de`, `pt-BR` or `zh-TW`. `en` in the recorded session, others `unconfirmed` | Modules `18163` and `30384`, see 2.2 in `settings.md` | `LiveConfig::accept_language` (default `Some("en")`), then `Language::code` |
| `Accept-Encoding` | `gzip, deflate` | Standard HTTP transport | `LiveTransport::execute_once` |
| `Authorization` | `Bearer <access_token>` | Module `30384` | `LiveTransport::execute_once` |
| `client-token` | Granted token from `POST https://clienttoken.spotify.com/v1/clienttoken` | Client-token transport plugin | `LiveTransport::get_client_token` |

## Pathfinder GraphQL Operations (`POST https://api-partner.spotify.com/pathfinder/v2/query`)

Every persisted query body has `{ "operationName", "variables", "extensions": { "persistedQuery": { "version": 1, "sha256Hash": "<hash>" } } }`.

| Operation | SHA-256 Hash | Variables | Page size | When sent | Evidence | Our method |
| --- | --- | --- | --- | --- | --- | --- |
| `home` | `b1580163...f1ff0b` | `facet`, `homeEndUserIntegration: "INTEGRATION_DESKTOP"`, `includeEpisodeContentRatingsV2: true`, `includeHomeChapterVideoCards: false`, `sectionItemsLimit: 10`, `sp_t: ""`, `timeZone` (no `locale`) | 10 items/section | Opening Home or switching Home filter chips (`""`, `"music-chip"`, `"podcasts-chip"`, `"audiobooks-chip"`) | Confirmed: recording (4x) + modules `11190`, `47270` | `SpotifyClient::home` |
| `homeSection` | `b1580163...f1ff0b` | `homeEndUserIntegration: "INTEGRATION_DESKTOP"`, `includeEpisodeContentRatingsV2: true`, `includeHomeChapterVideoCards: false`, `sectionItemsLimit`, `sectionItemsOffset`, `sp_t: ""`, `timeZone`, `uri` (no `locale`) | 20 (default) | Opening "Show all" on a Home shelf and scrolling | Module only (`11190`, `1435`); `unconfirmed` in recording | `SpotifyClient::home_section` |
| `feedBaselineLookup` | `31819049...bec42f` | `uris: [uri, ...]` | Batch (14–84 URIs observed) | Enriching Home feed cards with preview tracks/canvas | Confirmed: recording (5x) + module `61637` | `SpotifyClient::feed_baseline_lookup` |
| `lookupChildEntities` | `91ce02e3...bb6d10` | `uris: [uri, ...]` | Batch | Resolving cover artwork for child entities in Home `List` sections (Recently Played) | Confirmed: recording (5x) + module `7002` | `SpotifyClient::lookup_child_entities` |
| `browseAll` | `dbd8b55e...579001` | `browseEndUserIntegration: "INTEGRATION_DESKTOP"`, `pagePagination: { offset: 0, limit: 10 }`, `sectionPagination: { offset: 0, limit: 99 }` | 10 sections × 99 cards | Opening Search / Browse All category grid | Confirmed: recording (1x) + module `45262` | `SpotifyClient::browse_categories` |
| `browsePage` | `6725ed9a...42ed2d` | `browseEndUserIntegration: "INTEGRATION_DESKTOP"`, `includeEpisodeContentRatingsV2: true`, `pagePagination: { offset, limit }`, `sectionPagination: { offset: 0, limit: 10 }`, `uri` | 10 sections × 10 items | Opening a Browse category/genre page | Confirmed: recording (5x) + module `97306` | `SpotifyClient::browse_page` |
| `browseSection` | `eec39070...9dc220` | `browseEndUserIntegration: "INTEGRATION_DESKTOP"`, `includeEpisodeContentRatingsV2: true`, `pagination: { offset, limit }`, `uri` | 20 | Opening "Show all" on a Browse section | Module only (`5406`); `unconfirmed` in recording | `SpotifyClient::browse_section` |
| `searchTopResultsList` | `9b9c7270...deebbd` | `query`, `offset`, `limit`, `numberOfTopResults: 50`, `includeAlbumPreReleases: false`, `includeArtistHasConcertsField: false`, `includeAudiobooks: true`, `includeAuthors: true`, `includeEpisodeContentRatingsV2: true`, `includePreReleases: true`, `isPrefix: null`, `sectionFilters: ["GENERIC", "VIDEO_CONTENT"]` (no `clientFeatures`) | 50 | Search "All" tab | Confirmed: recording (9x) + module `45262` | `SpotifyClient::search(..., SearchTab::All, ...)` |
| `searchTracks` | `b0268319...52751` | `searchTerm`, `offset`, `limit`, `numberOfTopResults: 20`, `includeAlbumPreReleases: false`, `includeAudiobooks: true`, `includeAuthors: true`, `includeEpisodeContentRatingsV2: true`, `includePreReleases: false` (no `includeArtistHasConcertsField`) | 20 | Search "Songs" tab | Confirmed: recording (8x) + module `45262` | `SpotifyClient::search(..., SearchTab::Tracks, ...)` |
| `searchAlbums` | `202cb330...cd70e9` | Same as `searchTracks` (`includePreReleases: false`) | 30 | Search "Albums" tab | Confirmed: recording (8x) + module `45262` | `SpotifyClient::search(..., SearchTab::Albums, ...)` |
| `searchArtists` | `7bf95d75...53224d` | Same as `searchTracks` (`includePreReleases: false`) | 30 | Search "Artists" tab | Confirmed: recording (8x) + module `45262` | `SpotifyClient::search(..., SearchTab::Artists, ...)` |
| `searchPlaylists` | `d520014e...8921b1` | Same as `searchTracks` (`includePreReleases: false`) | 30 | Search "Playlists" tab | Confirmed: recording (8x) + module `45262` | `SpotifyClient::search(..., SearchTab::Playlists, ...)` |
| `searchUsers` | `8f358dd8...cb7e5a` | Same as `searchTracks` (`includePreReleases: false`) | 30 | Search "Profiles" tab | Confirmed: recording (7x) + module `45262` | `SpotifyClient::search(..., SearchTab::Profiles, ...)` |
| `searchPodcasts` | `0195d9f6...ed0f4e` | Same as `searchTracks` (`includePreReleases: false`) | 30 | Search "Podcasts & Shows" tab | Confirmed: recording (8x) + module `45262` | `SpotifyClient::search(..., SearchTab::Podcasts, ...)` |
| `searchAudiobooks` | `746e53ae...e079af` | Same as `searchTracks` EXCEPT `includePreReleases: true` | 30 | Search "Audiobooks" tab | Confirmed: recording (8x) + module `45262` | `SpotifyClient::search(..., SearchTab::Audiobooks, ...)` |
| `searchFullEpisodes` | `397a4e93...0f5571` | Only 4 variables: `searchTerm`, `offset`, `limit`, `includeEpisodeContentRatingsV2: true` | 30 | Search "Episodes" tab | Confirmed: recording (8x) + module `45262` | `SpotifyClient::search(..., SearchTab::Episodes, ...)` |
| `searchAuthors` | `4a9d403a...6f46bd` | Same as `searchTracks` (`includePreReleases: false`) | 30 | Search "Authors" tab | Confirmed: recording (3x) + module `45262` | `SpotifyClient::search(..., SearchTab::Authors, ...)` |
| `searchGenres` | `9e1c0e05...266f46` | Same as `searchTracks` (`includePreReleases: false`) | 30 | Search "Genres & Moods" tab | Confirmed: recording (8x) + module `45262` | `SpotifyClient::search(..., SearchTab::Genres, ...)` |
| `searchSuggestions` | `384b40ab...6b1c06` | `query`, `offset: 0`, `limit: 30`, `numberOfTopResults: 30`, `includeAuthors: true`, `includeAlbumPreReleases: false`, `includeEpisodeContentRatingsV2: true` (no `searchTerm`) | 30 | Typing in the search bar | Module only (`58870`); `unconfirmed` in recording | `SpotifyClient::search_suggestions` |
| `recentSearches` | `167ce429...1cb4cc` | `limit`, `includeAuthors: true`, `includeEpisodeContentRatingsV2: true` | 50 | Focusing search bar / opening Search page | Confirmed: recording (2x) + module `27901` | `SpotifyClient::recent_searches` |
| `saveRecentSearches` | `167ce429...1cb4cc` | `uris: [uri, ...]` (mutation) | — | Clicking a search result | Module only (`27901`); `unconfirmed` in recording | `SpotifyClient::save_recent_searches` |
| `removeRecentSearches` | `167ce429...1cb4cc` | `uris: [uri, ...]` (mutation) | — | Dismissing a recent search entry | Module only (`27901`); `unconfirmed` in recording | `SpotifyClient::remove_recent_searches` |
| `getTrack` | `e7b1bf4e...306a6b` | `uri`, `includeVideoAssociationItems: true`, `includeMusicVideoPreviews: false` | — | Opening the address of a song, details of a song | Module only (`62418`, `6150`); `unconfirmed` in recording | `SpotifyClient::track` |
| `npvV2TrackSupplementalSections` | `c6872e5d...4d065` | `trackUri`, `enableRelatedVideos: true`, `enableAiDisclosure: false` | — | Loading Now Playing View supplemental cards (related videos, concerts, merch) | Confirmed: recording (4x) + module `88625` | `SpotifyClient::npv_track_supplemental_sections` |
| `queryTrackCreditsGroupedModal` | `c5ac6204...4bba3d` | `trackUri`, `contributorsLimit: 100`, `contributorsOffset: 0`, `enableAiDisclosure: false` | 100 | Opening "Show credits" modal | Module only (`43853`); `unconfirmed` in recording | `SpotifyClient::track_credits` |
| `getAlbum` | `0b6ce351...c1914f` | `uri`, `locale: ""`, `offset`, `limit`; header `spotify-app-version: 896000000` | 50 | Opening an Album page | Confirmed: recording (10x) + modules `42106`, `78207` | `SpotifyClient::album` |
| `queryAlbumTracks` | `0b6ce351...c1914f` | `uri`, `offset`, `limit` | 300 | Loading album tracklist pages on an Album page | Confirmed: recording (10x) + modules `42106`, `47212` | `SpotifyClient::album_tracks` |
| `queryAlbumMerch` | `3ef44ed6...6711b5` | `uri` | — | Loading merch shelf on an Album page | Confirmed: recording (9x) + module `35145` | `SpotifyClient::album_merch` |
| `queryArtistOverview` | `eafb1620...5a89e7` | `uri`, `locale: ""`, `preReleaseV2: true`, `includeMusicVideoPreviews: false`; header `spotify-app-version: 896000000` | — | Opening an Artist page | Confirmed: recording (8x) + module `62038` | `SpotifyClient::artist` |
| `queryArtistDiscographyOverview` | `5e07d323...c56599` | `uri` | — | Opening an Artist's Discography view (tab counts) | Confirmed: recording (8x) + module `85637` | `SpotifyClient::artist_discography_overview` |
| `queryArtistDiscographyAll` | `5e07d323...c56599` | `uri`, `offset`, `limit`, `order: "DATE_DESC"` (`DATE_ASC` / `NAME_ASC` / `NAME_DESC` also supported) | 20 | Loading "All" discography list | Confirmed: recording (8x) + module `85637` | `SpotifyClient::artist_discography` / `artist_discography_ordered` |
| `queryArtistDiscographyAlbums` / `Singles` / `Compilations` | `5e07d323...c56599` | `uri`, `offset`, `limit`, `order` | 20 | Switching discography filter tab | Module only (`85637`); `unconfirmed` in recording | `SpotifyClient::artist_discography` / `artist_discography_ordered` |
| `queryArtistAppearsOn` | `9a4bb7a2...18a4c1` | `uri` | — | Opening Artist "Appears On" page | Module only (`85637`); `unconfirmed` in recording | `SpotifyClient::artist_shelf(..., AppearsOn)` |
| `queryArtistRelated` | `3d031d6c...aa66f3` | `uri` | — | Opening Artist "Fans Also Like" page | Module only (`85637`); `unconfirmed` in recording | `SpotifyClient::artist_shelf(..., Related)` |
| `queryArtistFeaturing` | `20842d6d...1f2c54` | `uri` | — | Opening Artist "Featuring" page | Module only (`85637`); `unconfirmed` in recording | `SpotifyClient::artist_shelf(..., Featuring)` |
| `userTopContent` | `61b7353d...fe2e15` | `includeTopArtists`, `topArtistsInput: { offset, limit, sortBy: "AFFINITY", timeRange }`, `includeTopTracks`, `topTracksInput: { offset, limit, sortBy: "AFFINITY", timeRange }` (caller limits preserved even when `includeTop*` is `false`) | 10 / 4 on profile overview; 100 / 0 on "Show all" | Own profile page & Top Artists/Tracks subpages | Confirmed: recording (4x) + module `87752` | `SpotifyClient::user_top_content` |
| `isFollowingUsers` | `c00e0cb6...e95596` | `uris: [user_uri, ...]` | Batch | Checking follow state on user profile pages | Confirmed: recording (8x) + module `18163` | `SpotifyClient::is_following_users` |
| `followUsers` / `unfollowUsers` | `c00e0cb6...e95596` | `usernames: [username, ...]` (mutation) | Batch | Clicking Follow / Following on a user profile | Module only (`18163`); `unconfirmed` in recording | `SpotifyClient::follow_users` / `unfollow_users` |
| `fetchExtractedColors` | `36e90fca...8596ea` | `imageUris: [image_url_or_uri, ...]` | Batch (1–10 observed) | Extracting header/card accent colors from artwork | Confirmed: recording (35x) + module `14708` | `SpotifyClient::extracted_colors` |
| `getDynamicColorsByUris` | `f0f11294...6c59d9` | `imageUris: [image_url_or_uri, ...]` | Batch (1 observed) | Fetching Encore contrast-tiered dynamic palettes (e.g. lyrics / NPV backdrop) | Confirmed: recording (14x) + module `50966` | `SpotifyClient::dynamic_colors` |
| `fetchExtractedColorFor{Track,Album,Artist,Playlist,Podcast,Episode}Entity` | `b2d6d99f...5adc6f` | `uri` | — | Entity color lookup by entity URI | Module only (`97471`); `unconfirmed` in recording | `SpotifyClient::entity_extracted_color` |

## Non-GraphQL `spclient` HTTP Endpoints (`https://spclient.wg.spotify.com`)

| Method & Path | Query / Body / Headers | Page size | When sent | Evidence | Our method |
| --- | --- | --- | --- | --- | --- |
| `GET /color-lyrics/v2/track/{trackId}/image/{encodeURIComponent(imageUrl)}` | Query: `format=json&vocalRemoval=false&market=from_token` (optional `clientLanguage`); `imageUrl` may be `https://i.scdn.co/image/...` or `spotify:image:...`, encoded with `encodeURIComponent` (`:` -> `%3A`, `/` -> `%2F`) | — | Opening Lyrics view for a playing track (returns 404 when no lyrics exist) | Confirmed: recording (20x: 16× 200, 4× 404) + modules `52968`, `59429`, `33287` | `SpotifyClient::lyrics` / `lyrics_with_options` |
| `GET /metadata/4/track/{hexGid}` | Query: `market=from_token`; `hexGid` is 32-char lowercase hex converted from base62 track ID; `Accept: application/json` | — | Checking track metadata / `has_lyrics` availability | Confirmed: recording (3x) + modules `52968`, `59429` | `SpotifyClient::track_metadata` |
| `GET /user-profile-view/v3/profile/{username}` | Query: `playlist_limit`, `artist_limit`, `episode_limit`, `market=from_token`; `Accept: application/x-protobuf` | 10/10/10 (or 0/0/0 for header refresh) | Opening a user profile page | Confirmed: recording (9x) + modules `91371`, `59429` | `SpotifyClient::profile` / `profile_with_limits` |
| `GET /user-profile-view/v3/profile/{username}/followers` | Query: `market=from_token` (no `offset`/`limit`); `Accept: application/x-protobuf` | Full list (up to 1,000 observed) | Opening a user's Followers view or profile follower counts | Confirmed: recording (9x) + modules `91371`, `59429` | `SpotifyClient::profile_followers` |
| `GET /user-profile-view/v3/profile/{username}/following` | Query: `market=from_token` (no `offset`/`limit`); `Accept: application/x-protobuf` | Full list | Opening a user's Following view | Confirmed: recording (9x) + modules `91371`, `59429` | `SpotifyClient::profile_following` |
| `GET /user-profile-view/v3/profile/{username}/playlists` | Query: `offset`, `limit`, `market=from_token`; `Accept: application/x-protobuf` | 200 | Opening "Show all" public playlists on a user profile | Confirmed: recording (1x) + modules `91371`, `59429` | `SpotifyClient::profile_public_playlists` |
| `POST /profile-privacy/v2/read-settings` | No `market` query (`withoutMarket()`); body: protobuf `{ 1: username }`; response: protobuf `{ 3: allow_follows, 4: show_follows, 5: show_published_playlists }` | — | Loading own profile privacy toggles | Confirmed: recording (1x) + modules `91371`, `59429` | `SpotifyClient::profile_privacy_settings` |
| `GET /inspiredby-mix/v2/seed_to_playlist/{uri}` | Query: `response-format=json`, no `market`; the answer has `mediaItems[0].uri` | — | **Go to song radio** / **Go to artist radio** in a context menu; the client then opens that playlist | Module only (`44892`); `unconfirmed` in recording | `SpotifyClient::radio` |
| `POST` / `DELETE /socialgraph/v4/{me}/is-blocking/{user}` | Query: `market=from_token` (added by the request builder `30384` unless a request opts out, which this one does not); both usernames through `encodeURIComponent`; no body | — | `POST`: confirming "Block" on a profile. `DELETE`: "Unblock". `GET` on the same path returns the state as protobuf `{ 1: bool }` | Module only (`91371`, dialog `97471`, menu `48249`, base in `59429`); `unconfirmed` live | `SpotifyClient::set_user_blocked` |
| `POST /collection/v2/write` | `Content-Type` and `Accept`: `application/vnd.collection-v2.spotify.proto`; body and sets: see "Decisions about songs, artists and episodes" | One item per change, several for local songs | Hide, exclude from the taste profile, mark as played, save and remove local songs | Native `Spotify.dll` (`collection2v2.proto` descriptor and the function that builds the request, read as disassembly); accepted live for `playcontextbans`, `ignoreinrecs` and `markedasfinished` and taken back; the first and the last were then seen in the set | `SpotifyClient::set_hidden`, `set_excluded_from_taste`, `set_finished`, `set_in_collection` |
| `POST https://image-upload.spotify.com/v4/playlist` | No `market`, no `App-Platform` / `Spotify-App-Version`; `Content-Type: image/jpeg`, also for PNG files; body: the bytes of the chosen file, unchanged. Answer: JSON `uploadToken` | — | Right after choosing a cover in "Edit details" | Module only (`18163`, dialog `90572`, picker `5772`); accepted live with a PNG file. Whether `client-token` is sent to this host is `unconfirmed` (we send it) | `SpotifyClient::set_playlist_cover` (step 1) |
| `POST /playlist/v2/playlist/{id}/register-image` | No `market`; JSON `{ "uploadToken" }`. Answer: JSON `picture`, the base64 id of the image | — | After the upload | Module (`18163`); accepted live | `SpotifyClient::set_playlist_cover` (step 2) |
| `POST /playlist/v2/playlist/{id}/changes` | `UPDATE_LIST_ATTRIBUTES` with `values.picture` (the string of `register-image`), or an empty `values` and `noValue: ["LIST_PICTURE"]` to remove it | — | "Save" in "Edit details" | The desktop client sets or clears the attribute `picture` through the bridge (`18163`); path, attribute and `LIST_PICTURE` are in `Spotify.dll`. Setting it was accepted live and the playlist showed the picture. `values` is a required field of `ListAttributesPartialState`: without it the server answers 400 | `SpotifyClient::set_playlist_cover` (step 3), `remove_playlist_cover` |
| `GET /playlist/v2/user/{me}/rootlist` | Query: `decorate=revision,attributes,length,owner,capabilities,status_code,timestamp`, `from`; protobuf `SelectedListContent` | Until `contents.truncated` is false | The native core loads the account's playlists and folders with it | Path, `decorate` value, `from` and the message descriptors are in `Spotify.dll`; `unconfirmed` live, also whether `from=0` may be sent and whether paging is ever needed | `SpotifyClient::rootlist` |
| `POST /playlist-permission/v1/playlist/{id}/permission-grant` | No `market`; JSON `{ "permission": { "permissionLevel": "CONTRIBUTOR" }, "ttlMs": 604800000 }`. Answer is protobuf even when `Accept: application/json` is sent: field `1` is the grant token, `2` is grant details (`1.2` level enum, `2` `ttlMs`), `3` is creation timestamp (`1` seconds, `2` nanos) | — | Clicking "Invite collaborators" (`73617`, `95863`, `35737`, `92799`) | Confirmed (30 December 2026) + modules `40074`, `59429`, `92799`, `92704` | `SpotifyClient::create_permission_grant` |
| `GET /playlist-permission/v1/playlist/{id}/permission/member-limit` | No `market`; JSON `{ "maxMemberLimit", "memberCount" }` | — | How many people may still get the link to a song or an episode that is the listener's own (`40074`, `79863`, `56858`). Not asked when somebody is invited to a playlist (`92799`) | Confirmed (30 December 2026) + modules `40074`, `79863` | - |
| `GET /playlist-permission/v1/playlist/{id}/permission/base` | No `market`; JSON `{ "revision", "permissionLevel" }` | — | Reading base permission before changing it (`40074`) | Confirmed (30 December 2026) + module `40074` | - |

## Bridge-Backed Features and gravify's HTTP Equivalents

The official Windows desktop client fetches playlists, Liked Songs, Your Library, collection membership, core account profile metadata, and shows/episodes from its native C++ core over CEF Esperanto bridge RPCs (`source: "bridge"` in `manifest.jsonl`), not over Pathfinder GraphQL. gravify does not host Spotify's native Esperanto core for UI data, so `gravify-api` uses HTTP endpoints instead:

| Feature area | Official desktop bridge RPC (and module) | HTTP request gravify uses instead | Does the desktop client's JS bundle know this HTTP request? | Bridge vs. HTTP count comparison (from `2026-12-29` snapshot) |
| --- | --- | --- | --- | --- |
| **Playlists (read & edit)** | `PlaylistDataService.Get` (43x) / `Subscribe` (948x), `PlaylistService.GetMembers` (21x) / `Resync` (95x) / `RequestLenses` (12x) (`92704.js`, `18163.js`) | Reads: Pathfinder `fetchPlaylist` (`playlist`, `playlist_all`). Row edits: `addToPlaylist`, `removeFromPlaylist`, `moveItemsInPlaylist`. Creation / metadata / rootlist: `spclient` `/playlist/v2/playlist`, `/playlist/v2/playlist/{id}/changes`, `/playlist/v2/user/{user}/rootlist`, `/playlist/v2/user/{user}/rootlist/changes` | **Partial**: `59429.js` (`eX`) defines `https://spclient.wg.spotify.com/playlist/v2` (used in `18163.js` for `/resolve-uri/{uri}`); the web-player Pathfinder operations `fetchPlaylist`, `addToPlaylist`, `removeFromPlaylist`, `moveItemsInPlaylist` are **not** in the desktop `1.3.14.3042` bundle (`unconfirmed` without a live request) | Bridge `PlaylistDataService.Get` returned 25-row pages, also for playlists with thousands of items; no HTTP `fetchPlaylist` responses exist in the snapshot to compare against |
| **Liked Songs & Collection** | `CollectionService.GetArtistView` (16x) / `StreamArtistView` (8x) / `StreamContains` (233x) / `StreamDecorate` (8x) (`39995.js`), `CollectionPlatformService.StreamContains` (51x) (`41430.js`) | Pathfinder `fetchLibraryTracks` (`liked_songs`), `areEntitiesInLibrary` (`are_in_library`), `addToLibrary`, `removeFromLibrary` | **No** (for Pathfinder): those Pathfinder GraphQL operations are web-player queries/mutations absent from the desktop `1.3.14.3042` bundle (`addToLibrary`/`removeFromLibrary` in `32532.js`/`7002.js` invoke the native bridge Platform API, not Pathfinder). Marked `unconfirmed` without a live request | Bridge `CollectionService.StreamContains` ran 233 membership checks; no HTTP `fetchLibraryTracks` or `areEntitiesInLibrary` responses exist in the snapshot |
| **Your Library (sidebar & folders)** | `YourLibraryService.All` (36x) / `StreamAll` (44x) / `Contains` (64x) / `IsCurated` (202x) / `StreamIsCurated` (198x) (`17000.js`) | Pathfinder `libraryV3` (`library`, `folder`), `pinLibraryItem`, `unpinLibraryItem`; folder CRUD via `spclient` `/playlist/v2/user/{user}/rootlist/changes` | **No** (for Pathfinder): `libraryV3`, `pinLibraryItem`, `unpinLibraryItem` are web-player GraphQL ops absent from desktop `1.3.14.3042` (`unconfirmed` without a live request). Rootlist base `/playlist/v2` exists in `59429.js` | Bridge `YourLibraryService.All` returned the whole library; the HTTP own-profile playlists are the published subset of its playlists |
| **Profile & Account** | Core user/session: `ProfileService.GetProfiles` (3x, `4546.js`), `DesktopLogin.GetSessionState` (3x), `ProductState.GetValues` (6x). Profile page itself uses HTTP (`91371.js`, `87752.js`, `18163.js`) | Profile page: `GET /user-profile-view/v3/profile/{user}`, `/followers`, `/following`, `/playlists`, `POST /profile-privacy/v2/read-settings`, Pathfinder `userTopContent`, `isFollowingUsers`, `followUsers`, `unfollowUsers`. Own account summary: Pathfinder `profileAttributes` + `accountAttributes` (`account_profile`) | **Yes for all profile view / privacy / top-content / follow endpoints** (`91371.js`, `87752.js`, `18163.js`, `59429.js`). **No** for `profileAttributes` / `accountAttributes` (web-player GraphQL ops absent from desktop `1.3.14.3042`, `unconfirmed` without a live request) | Bridge `ProfileService.GetProfiles` and HTTP `/user-profile-view/v3/profile` agree on the own profile, and its follower, following and playlist totals equal the lengths of `/followers`, `/following` and `/playlists` |
| **Shows, Episodes & Audiobooks** | `ShowService.GetShow` (12x) / `GetDecorate` (6x) / `SubDecorate` (25x) (`76622.js`, `18163.js`) | Pathfinder `queryShowMetadataV2`, `queryPodcastEpisodes`, `queryBookChapters`, `getEpisodeOrChapter` (`show`, `audiobook`, `show_episodes`, `episode`) | **No** (for Pathfinder): desktop's `getEpisodeOrChapter` method (`18163.js`) calls `ShowService.GetDecorate` over Esperanto, not Pathfinder. The four Pathfinder ops are web-player fallbacks (`unconfirmed` without a live request) | Bridge `ShowService.GetShow` returned `12` show responses (episode counts up to `50` per call); no HTTP `queryShowMetadataV2`/`queryPodcastEpisodes`/`getEpisodeOrChapter` responses exist in the snapshot |

### Sidebar ordering and rootlist moves

The Windows library route (7773) distinguishes moving an existing pin from pinning at a
target, and entering a folder from moving beside it. YourLibraryService (17000) exposes
reverse order, Pin, UnPin and MovePin. The isolated snapshot confirms 36 All and 44
StreamAll calls. It contains no HTTP libraryV3, pin mutation, or rootlist changes
sample. HTTP equivalents for reverse and MovePin remain **unconfirmed**.

gravify keeps the existing HTTP variables. It reverses unpinned siblings off the UI
thread and remembers the relative order of pins in panel settings. Pin membership still
uses the existing server mutations. Order changes between already pinned items are
local to gravify. Rootlist moves use the existing MOV request with a revision and
the actual marker range for a folder. A drop inside goes immediately after the start
marker. A drop after goes past the matching end marker. These HTTP writes are
**unconfirmed** in the running client and tested with invented fixtures only.

## Decisions about Songs, Artists and Episodes

The desktop client keeps these marks in named sets of the collection service. The interface changes them over the
bridge (`CollectionService`, `CollectionPlatformService`; modules `39995`, `41430`, `18163`), and the native core writes
them with `POST /collection/v2/write`.

The body is `WriteRequest`: `1` username, `2` name of the set, `3` items, `4` an id of the update (16 lowercase hex
digits, a random 64-bit number). An item has `1` uri, `2` time in seconds, `3` true when it is taken out of the set,
`4` uri of the context, and `5` extra data for some sets. That the time is in seconds and is also sent when an item is
taken out is `unconfirmed` for the desktop client.

| Action | What the client does | What gravify sends | Evidence and gaps |
| --- | --- | --- | --- |
| Hide a song in a playlist, album or other context, and undo | `CollectionService.BanInPlayContext` / `UnbanInPlayContext` with item, context and, when the row has one, the provider of the row | Set `playcontextbans`, with the context in field `4` | Modules `16415`, `11261`, `26743`, `18163`. The extra data can hold the provider (context, autoplay or enhance). The state does not know it, so it is left out. `unconfirmed`: that the server accepts that, and how the core treats a missing provider |
| Don't play this artist, and undo | Adds to or removes from `artistban`. Adding also removes the artist from the library, without a message of its own | Set `artistban`, then `removeFromLibrary` when hiding | Module `53084` |
| Never play a song anywhere, and undo | `CollectionService.BanGlobal` / `UnbanGlobal` | Set `ban` | Module `39995`; the set exists in `Spotify.dll`, but that these calls write to it is `unconfirmed` |
| Exclude from the taste profile, and undo | Adds to or removes from the set `IGNOREINRECS` | Set `ignoreinrecs` | Modules `52953`, `55963`, `41430` |
| Mark an episode as played / unplayed | Two things: adds to or removes from the set of finished items, and calls `CollectionService.RemoveUnplayed` / `AddUnplayed` | Only the set `markedasfinished` | Modules `22937`, `18163`. What the core sends for the second call is not known. It has a request for resume points (`herodotus/spotify.resumption.v1.ResumePointRevisionService/CreateResumePointRevision`), but its ids are not understood, so gravify does not send it. The set does not change what the server says about an episode (tried live). The client treats an episode or audiobook as played when it is in the set or when the server says so (module `49233`), and gravify does the same. An episode that the server calls played cannot be marked as unplayed this way |

**Rows of a playlist.** Live, the three operations with the hash `b907ad6b...8a418a` answered with `addItemsToPlaylist`,
`moveItemsInPlaylist` and `removeItemsFromPlaylist`, each only with a `__typename` that ends in `Payload`.

**Clear all recent searches.** There is no operation for this. After the confirmation the client calls
`removeRecentSearches` with the uris of all entries it has loaded, at most 50 (modules `27901`, `97471`, `58870`).
gravify asks for the list first, 100 entries, and removes what it gets. With an empty list nothing is written.

## Cover Picker

Module `5772`, used by `90572`. The file input accepts all images. Then the checks run in this order: type (JPEG or
PNG), file size (10 MB of 1024 × 1024 bytes), whether the picture can be decoded, smallest side (300), largest side
(10000). The file is not scaled or converted. Differences in gravify: the type comes from the content of the file and
not from its extension, and the file is uploaded with "Save" and not when it is chosen. The native file dialog of the
official client was not opened, so the names and patterns of its filter are `unconfirmed`.

## Places a Song Can Be Added to

**Curation sheet** (the checked list behind the plus button; modules `40371`, `18163`): `YourLibraryService.All` with the
filters playlist and writable, the opened folder, pages of 50, sorted by "recently updated" unless the user chose another
order. Playlists that hold the item come first. With a search text the folders are flattened. "Liked Songs" or "Your
Episodes" is offered as well.

**Add to playlist menu** (module `80897`): the tree of playlists and folders in its own order. Playlists that cannot be
edited are left out, folders stay. A playlist of somebody else that can be edited has the collaborator icon. A search
(`19112`, `17215`) looks at all folders and lists only playlists: each word has to begin a word of the name, without
regard to case, accents and punctuation, and the name of a folder counts for everything in it. More matches come first.

**In gravify** one `rootlist` request brings folders, names, owners, times and `capabilities.can_edit_items`. It is used
for 15 seconds or until the account changes something, so typing does not cause requests. Which playlists hold the item
is not part of that answer. For the curation sheet gravify uses its index of the songs in the own playlists (the one
behind the check marks). Only playlists on the shown page that are missing there or have another revision are read with
`fetchPlaylist`, four at a time.

Covers, pins, the number of liked songs and the orders "Recently added" and "Recents" come from one `libraryV3` request
with the filter Playlists, flattened, asked together with the `rootlist` and used for two minutes. When it fails the
sheet opens without covers. "Done" sends `addToPlaylist` for each new place, then for each place that is left
`fetchPlaylist` and `removeFromPlaylist` with all rows of the song, and `addToLibrary` or `removeFromLibrary` last.

- `unconfirmed`: that the flattened answer holds the playlists inside folders for every account. A playlist that is
  missing in it has no cover and comes last in these two orders.
- A playlist that holds the item but was not read yet comes first only within its page of 50.
- `unconfirmed`: the place of folders in the "recently updated" order (gravify uses the newest playlist in them), whether
  the client's library uses the same rules for its text filter as the menu, and whether folders without a writable
  playlist are left out of the sheet (gravify shows them).
- Quoted search words, and splitting Chinese characters into words, are not implemented.

## Recommended Songs

**Under a playlist** (modules `7092`, `10871`, `18163`, host in `59429`): `POST /playlistextender/extendp/` with
`playlistURI`, `trackSkipIDs` (plain ids) and `numResults`. No market is sent. The answer has `recommendedTracks`, each with
`id`, `name`, `artists`, `album` (with `imageUrl` of 300 and `largeImageUrl` of 640 pixels), `duration` in milliseconds and
`explicit`. Confirmed by the 6 requests of the recorded session: the same three fields in each body, `numResults` 20, and
one follow-up with 11 more that skipped the 19 songs that had come.

The client shows 10, keeps 10 to 20 more ready, and "Refresh" drops the 10 on top. It skips every song it has received.
When an answer is short, it forgets the skipped ones and starts again. When songs are added to or removed from the playlist,
it drops them from the list and asks again. The playlist page of gravify keeps the songs that are ready and the ones to skip.

## Mixed Playlist

Modules `58368` (menu entry), `22316` (page), `59207`, `18163`, names in `67686`. The client creates an ordinary playlist with
the default name at the position of the menu, then sends the signal `mix-state` for the playlist and opens it. Its signal data
names the lens `mix` (field `1`), its payload says that the playlist is mixed (field `1`, true). A refused signal is not
reported: the playlist opens as an ordinary one. The entry is shown only when the account may edit and the feature is on.

Over the bridge this is `EmitSignals` with the lens `mix` and `force`. The native core has the path `playlist/v2/…/signals`, the
message `ListSignals` (`1` base revision, `2` signals) and the header `spotify-apply-lenses` in `Spotify.dll`. gravify sends
`POST /playlist/v2/playlist/{id}/signals` as JSON with the revision from the answer to the creation, and that header.
The server accepted the signal live. Read with the header `spotify-apply-lenses: mix`, the playlist then came with an applied lens
and attributes that it does not have without. `unconfirmed`: what `force` changes in the request (it is not sent).

## Profiles

Module `91371` holds the requests of a profile, `87752` the dialog for the own one, `35814` the listening activity. All paths
are on spclient.

| What | Request | Evidence and gaps |
| --- | --- | --- |
| Is somebody blocked | `GET /socialgraph/v4/{me}/is-blocking/{user}?market=from_token`, answer field `1` | `91371` |
| Is somebody's listening activity hidden | `POST /listening-activity/v1/hidden/state`, JSON `username`. The answer's `state` says visible and can be hidden, hidden and can be shown, or not eligible. The menu has the entry only for the first two | `35814`, `18163`. The entry depends on the flag `enableHideListeningActivityFromProfile`, which was on in the recorded session |
| Hide or show it | `PUT /listening-activity/v1/hide`, JSON `username` and `hide` | `35814`. The client shows a message with "Undo" for 7 seconds. gravify has messages without a button |
| Can a profile be reported | Field `13` of the profile view (`/user-profile-view/v3/profile/{user}`) switches the entry off | `91371`. The page is `https://support.spotify.com/abuse/?uri={uri}`, from the product state value `ugc-abuse-report-url` (modules `1555`, `18163`; the value was in the recorded product state). The client adds the platform and its version |
| Artists played lately, all | `GET /user-profile-view/v3/profile/{user}/artists?limit=50&market=from_token` | `87752` |
| What the own profile shows: read | `POST /profile-privacy/v2/read-settings`: `1` username, `2` field mask | `91371` |
| … and write | `POST /profile-privacy/v2/store-settings`: `1` username, `3` field mask with `show_follows` or `show_published_playlists`, `5` and `6` the two values | `91371` |
| Own name | `POST /identity/v3/user/username/{me}`: `1` mask with `name`, `2` profile, whose `2` is a string value | `87752` |
| Own picture | The file goes to `https://image-upload.spotify.com/v4/user-profile`, then `POST /identity/v3/profile-image/{me}/{uploadToken}` without a body. `DELETE /identity/v3/profile-image/{me}` takes it away | `87752` |

Name and picture are two requests after each other. If the second fails, the first stays. `unconfirmed`: the writes in this
table were not sent to the server by gravify's tests, because they change what other people see.

**Settings page, "Social"** (module `63757`): a switch changes at once, goes back with the general error message when the
request fails, and the values are read again afterwards. "Show my followers and following" and "Show my public playlists" have the request above. The others are values of the product
state, see the next section.

## Settings of the Account

Several switches of the settings page are values of the product state: texts the server keeps for an account. The interface sets
them over the bridge (`ProductState.PutValues`). Read from module `18163` (class for class: key, how it is written and read),
`63757` (page), `66087` and `Spotify.dll` 1.3.14.

**Read**: `GET /nebula/v1/configuration/attributes` with `Accept: application/x-protobuf` and `Cache-Control: no-cache`. The
answer (`spotify.remote_config.nebula.proto.GetAttributesResponse`) is a map in field `1`: `1` name, `2` value, which is a
boolean in `2`, a number in `3` or a text in `4`. The official core uses this request when the flag
`com.spotify.madprops.use.ucs.product.state` is on, otherwise its own connection brings the same values. Changes made elsewhere
arrive as the dealer message `spotify:user:attributes:update` (a list of names and values). gravify reads at the sign-in and when
the settings page opens; it does not listen to the message.

**Write**: `PUT /clientsettings/api/v1/` with `Content-Type: application/x-protobuf` and
`spotify.settingsapi.v1.UpdateSettingRequest`: `1` name, `2` value, a text in its field `4`. One request per value, one after the
other. A status from 200 to 299 is success. In the core the object that changes the product state hands each name and value to the
sender of exactly this request. `ap://product-state-update`, which stood here before, is only what the core listens to.

Tried once with each request on a real account: the answer holds 141 names, among them all of the table except
`filter-explicit-content`, which is missing while explicit content is allowed. What it says when it is turned off is
`unconfirmed`. `autoplay` was written with its own value, then with the other one, which the next answer showed, and put back.
Writing the other names is `unconfirmed`.

| Setting | Where it lives | What it does in the official client | gravify |
| --- | --- | --- | --- |
| Allow explicit content | Account, `filter-explicit-content`, turned round: `1` hides. Missing is allowed. `lock-filter-explicit-content` = `1` disables the switch | See below | Read, written, lock shown, dialog, songs passed over |
| Autoplay | Account, `autoplay`, `1` or `0`. Missing is on | Similar songs after the end of a context | Read and written, the engine follows |
| Share my listening activity | Account, `share-listening-activity`, written `true` or `false`, read `true` or `1` | What friends see. Switched off and disabled during a private session | Read and written. gravify asks it before it tells friends of a play, see [plays.md](./plays.md) |
| Who can view it | Account, `publish-activity`, `1` or `0`. "All followers" writes `1`, "People you choose" `0`, and both then `share-listening-activity` = `true`. The core also asks this value before it reports to the friend activity (`presence2`) | Who sees the activity | Read and written |
| Recently played artists on the profile | Account, `public-toplist`, written `1` or `0`, read from the lowest bit of the number | The row on the public profile. Switched off and disabled during a private session | Read and written |
| New playlists are public | Account, `publish-playlist`, `1` or `0` | The core's playlists ask it when a playlist is made | Read and written. A new playlist gets the request behind "Add to profile" after it was made. `unconfirmed`: that the core does it in a request of its own and not in the one that enters the playlist into the list |
| Show my public playlists, my followers and following | Account, `/profile-privacy/v2/…`, see above | What others see on the profile | Read and written |
| New release announcements | This computer, preference `ui.hide_hpto`, turned round. The switch is missing for the product `free` | Hides the large advertisement at the top of Home (`58870`). Closing one there sets it too | Kept here. gravify asks for no such advertisement, so there is nothing to hide |
| Private session | See below | See below | Kept here with its end and told to the Connect devices |

**Explicit content.** The interface greys nothing out by itself: the server says that a song cannot be played (the setting takes
"a few minutes" according to the page). Only two things depend on the value there: a double click on such a row that is explicit
opens "This contains explicit content" (`20708`), and rows whose picture is a video frame show none (`81991`). The core has a
filter (`ExplicitContentFilter`) that takes explicit songs out of what plays, with the reason `explicit_content_filtered`. When
playback fails with this reason, the same dialog opens (`97471`). gravify passes explicit songs over once it knows their names,
going forward and back, and opens the dialog when nothing else is left. `unconfirmed`: whether the official queue still shows the
songs that are passed over, and that a song that is playing while the setting changes is not cut off.

**Private session.** `Scrobble.PutIncognitoMode` in the core, which knows two ways. The flag `global_private_session_enabled`
(component `core-scrobble`, off when the server says nothing) chooses.

- Off: the session belongs to this computer. It lasts `incognito_mode_timeout` seconds, a value of the product state, and ends by
  itself. The start is kept in the preference `core.incognito.start_time`, so it goes on after a restart until its time is over.
  Without that value, or with zero, nothing is kept and it ends when the program closes. gravify does this.
- On: the core writes `private-session-duration` = 21600 (6 hours) or 0 as above and follows `private-session-remaining`. It waits
  3 seconds for the answer after a change of its own. `unconfirmed` whether any account has it. gravify does not do this.

During the session the core reports nothing to the friend activity, marks what it reports about playback (`incognito_mode`) and
puts `is_private_session` into the state of the Connect device (`DeviceInfo` 11, reason `PRIVATE_SESSION_CHANGED` = 16 of
`PutStateReason` in the descriptors of the core). gravify does the same with the state, and reports no plays at all during the session ([plays.md](./plays.md)). Confirmed with a silent device of our own: Spotify gave
the flag back as it was sent, on and off. The settings page disables listening activity, its audience and the recently played
artists; their values on the server do not change.

## Settings of This Computer That Concern the Network and the Disk

- **Proxy.** The page (module `63757`, spec `settings.md` 2.14) hands kind, `<host>:<port>@<http|socks4|socks5>`, name and
  password to `spotify.desktop.proxy_settings_esperanto.proto.DesktopProxySettings/SetProxySettings`. The core keeps them in its
  preferences as `network.proxy.mode`, `.addr`, `.user` and `.pass` and reads them at its start, therefore the button "Restart app".
  gravify uses them for every request from the next start on. "Auto-detect" means the proxy that Windows or the environment names;
  a configuration script (PAC) is not run, and whether the official client runs one is `unconfirmed`. With HTTP and SOCKS5 the proxy
  looks up the names, SOCKS4 gets an IPv4 address and no name of the user. Settings without a usable host or port lead to no
  connection at all, never to a direct one; what the official client does then is `unconfirmed`. The password is not in
  `settings.json` but beside it, encrypted for the Windows user.
- **Clear cache.** The core method is `DeleteUnlockedItems`: downloads are locked and stay. gravify deletes the songs and
  pictures it kept, nothing in other folders.
- **Offline storage location.** The new folder is used after "Restart app". Nothing was found in the core that moves the old files,
  but that it does not is `unconfirmed`. gravify moves nothing and uses a folder `gravify` inside the chosen one. If the chosen
  folder is missing at the start, the usual one is used for that time.
- **Edit login methods.** Opens `https://www.spotify.com/account/login-methods/` (module `63757`, address from module `70447`) through
  module `37443`, which adds a session transfer so that the web browser is signed in. gravify opens the page without it.

## Shows, Episodes and Audiobooks

**Episodes of a show** (module `18163`, `ShowService`): the client's core filters by "available", "is played", "has progress"
and text, and sorts by date. Pathfinder `queryPodcastEpisodes` has only `offset` and `limit`. gravify asks for the page directly
when it shows everything, newest first. For the oldest first it asks for the total and then reads from the end. For a filter or a
text it reads up to 2000 of the newest episodes in pages of 50 and keeps them for 5 minutes or until an episode is marked. Read
live: the first 50 of a public show came newest first. `unconfirmed`: that this holds for every show, and which fields the text
filter looks at (gravify: name and description).

**Rating** (`18163`): `POST /ratings/v1/rating/show/{id}?market=from_token`, JSON `rating`, 1 to 5.

**Transcript** (modules `622`, `74549`, `16730`): the episode has the address in `transcripts.items[].readAlongUrlV2`. The
client reads it with `format=json`, `maxSentenceLength=500` and `excludeCC=true`. `section` has headings (`title.title`) and
sentences (`text.sentence.text`) with `startMs`. A line can be pressed only when `timeSyncedStatus` is synced by sentence or by
syllable. The flag `episodeTranscriptTabSource` was `READ_ALONG` in the recorded session. gravify follows the address only on
spclient and only when it names the episode.

**Chapters of an episode** (module `62741`): the client opens the list `spotify:list:podcast-chapters:{uri}` in its core, whose
items have a start in milliseconds. gravify reads the extension `DISPLAY_SEGMENTS` (38) of `/extended-metadata/v0/extended-metadata`:
segments (`2`) with kind (`2`), start (`4`) and title (`6`). Read live: the 11 chapters of a public episode came with the kind talk
(1), not with the kind chapter (3), so gravify takes every segment with a title that is not music (2). `unconfirmed`: that the
client's list has the same chapters, and what it does with shows that mix talk and songs.

**Audiobook** (modules `50505`, `87168`, `65175`): length and date from the extension `AUDIOBOOK_SPECIFICS` (52: `4`, `5`), the
used-up listening hours and the short label from `SHOW_ACCESS` (31: `13`, `15`), the authors and their pages from `IDENTITY`
(178: `5`). The client gets the chapter to go on with from its core (`resumeEpisodeLink`). gravify derives it from up to 500
chapters: the last one that was started, or the one after the last finished one. `unconfirmed`: that this is the same rule.

## Genres above Liked Songs

The chips come from `GET /content-filter/v1/liked-songs?subjective=true`: `contentFilters`, each with `title` and `query`. The
native core filters the saved songs with the query. Its texts in `Spotify.dll` have the operator "tags contains", and the filter is
a `descriptorFilter` on the data of the extension `TRACK_DESCRIPTOR` (6): words (`1`, with the word in `1`) that describe a song.

Read live with an account of several thousand saved songs: all 15 chips had the form `tags contains {word}`, the word was the title in
lower case, and every word was found among the descriptors of some of the saved songs, written the same way. About 98 % of the songs had
descriptors. gravify takes a song into a genre when one of its words is exactly the word of the chip. A chip with another form of
query, or without a song, is left out. `unconfirmed`: that the core compares whole words and not parts of them.

The addresses of all saved songs come from `POST /collection/v2/paging` (`PageRequest`: `1` username, `2` set, `3` token of the
next page, `4` limit; answer: `1` items, `2` token), the set is `collection`. Pages of 300 and 500 songs in one request for
descriptors were accepted live. That the desktop client uses these sizes is `unconfirmed`.

**The length in the header** (in the form "1,234 songs, 56 hr 7 min"): the page (module `6388`) uses the header of the playlists (`99535`,
`95863`), which shows the seconds that the core sends with the metadata of the list (`duration`, module `18163`) as an exact time,
not as "about". The core has all songs and adds them up. gravify reads the length of each saved song from the extension
`CONSUMPTION_EXPERIENCE_TRAIT` (182, `consumption_experience_trait.proto`: `1` a `google.protobuf.Duration`), in the same request
as the descriptors, and adds them up. Read live: all but 2 of the saved songs had a length, and the sum fits the header of the
official client, which was seen a few songs later.

**The number of saved songs** is not the same in the library and on the page, also in the official client. Its library takes it
from the entry of the collection (`YourLibraryService.All`, shown by `7773`), its page from the core playlist behind Liked Songs
(`PlaylistDataService.Get`, `unrangedLength`, `18163`, `59066`). Recorded within three minutes of one session: the page had
3 more than the library before and after it, and 5 of its entries are of another kind than songs: as many as there are local
songs in the collection. gravify has two numbers of its own: `count` of the entry in `libraryV3`, and `totalCount`
of `fetchLibraryTracks`. The first was seen 2 higher than the second. Why is `unconfirmed`, no answer of both was recorded
together. gravify shows the number of the page in the library and in the sheet too as soon as the page was open, so that
there are no two numbers side by side. This is a choice of gravify and not what the official client does.

**Local songs in Liked Songs.** They are ordinary entries of the set `collection`: the recorded answers of `POST
/collection/v2/paging` have them with their address `spotify:local:...` and the second they were added in (`2`). The first page
had albums first, then the local songs, then songs, and all later pages only songs. gravify reads pages until one ends with a
song and has all local songs then, usually after one request.

Tried live once with a made-up address, which was saved, looked for and removed, and with a private playlist that was deleted again:

- `POST /collection/v2/write` in the set `collection` accepts a local address, for saving and for removing. The next answer of
  `paging` had it, and no longer had it after the removal.
- `fetchLibraryTracks` leaves local songs out: the new one would have been the first row, and there was none among the first 50. The
  number was the same as before. gravify puts them into the list by their date (one that was saved in the same second as a song
  stands before it) and adds their number. Should a page ever have a local song in it, the list of the server is shown as it is.
- `count` of Liked Songs in `libraryV3` did not change with it either.
- `areEntitiesInLibrary` answers nothing for a local address, not even "no". gravify does not ask it and looks into the collection.
- `context-resolve` for Liked Songs gave all songs in one page, without the local ones. gravify puts those that it can play from this PC
  between them, at the place that the list gives them: so many songs of the server stand before each. That is known from the pages that
  were shown. Otherwise requests for pages find it, six at once and six times at most, and the music waits 2 s for them at
  most and starts without local songs then. This search goes on once at a time. When a page does not come, only the songs whose place
  is known by then play, and unless the PC is offline no page is asked for again for 60 s. With a hundred local songs or more the pages
  do not suffice for all of them, and those that are left play near their place.
  That both answers have the same songs in the same order is `unconfirmed`. How the official client does this is in its native part,
  `unconfirmed` too.
- `POST /playlist/v2/playlist/{id}/changes` with an `ADD` accepts a local address with `addLast` and with `addFirst`, and `fetchPlaylist`
  shows the rows there. With `fromIndex` and no base revision the answer was 400. gravify adds at the end then and moves the new rows with
  `moveItemsInPlaylist`. That moving and `removeFromPlaylist` take the row of a local song is `unconfirmed`, both go by the id of the row.

**The spelling of a local address.** The recorded addresses escape everything but letters, digits and the space, which is `+`:
seen were `,` `$` `(` `)` and `'`, with capital hex digits. gravify wrote brackets and the apostrophe as they are, so a file with
one of them had another address than the same song in the account. `unconfirmed`: `-`, `_`, `.`, `~` stay as they are,
`!` and `*` are escaped. When two addresses are compared, both are brought into this spelling first.

**Saved songs and releases on an artist page ("You Liked")** (module `85637`): the official client reads them from its
local library store (`libraryApi.getArtistView`). gravify has no such store and derives the answer: `POST
/collection/v2/paging` (`collection`) has all saved songs and albums, `IDENTITY_TRAIT` (178: `5` contributors) says whose they
are. That this field names every artist of a song or an album is `unconfirmed`.

A collection of 6,000 songs, as an example, takes about 20 requests for the list and 12 for the artists. They are sent once, at the first
page of an artist. After that all artist pages use the same list for 30 minutes: what is saved in gravify changes it in
place, and news from another device make it read again after 5 minutes at the earliest. When the server refuses, nothing
is asked for during the time it names, or for a minute, then two and so on up to half an hour, whatever artist is opened.
What had arrived by then is kept. The songs themselves are read with `decorateTracks` when the page that lists them is opened.

**Album release type in Your Library** (modules `7773`, `65175`): `libraryV3` items with `type`/`albumType` are read directly;
for the others gravify asks `IDENTITY_TRAIT` (178: `1` type string) about up to 100 albums at a time. The library is shown
before that answer is there, and an album whose kind is not known is called "Album". The exact strings (`Album`, `Single`,
`EP`, `Compilation`) are `unconfirmed` live.

**Hidden songs and artists** are read in the same way from `playcontextbans` (each item has its context) and `artistban`,
and what is left out of the taste profile from `ignoreinrecs` (read live once on 31 December 2026: 200, entries with an
address and a time). The client's core keeps these sets in step all the time. gravify reads them after the start and again after 30 minutes.
The one for the taste profile is a question of its own, which the menus ask again after a failure.
gravify's player passes over a hidden song in the playlist where it is hidden, not when it comes from the queue, and over every song of
a hidden artist. A song that already plays is not cut off. How the official client treats the queue and the playing song is
`unconfirmed`.

## What's New

The page is described in `notifications.md`. Pathfinder `queryWhatsNewFeed`, `whatsNewFeedNewItems` and the mutation
`SetItemsStateInWhatsNewFeed` (module `8164`). The variable of the mutation is `items`, an object with `items`, each with `id` and
`state` `SEEN` (module `75295`). Content types are `ALBUM` and `EPISODE`, no type means everything. A failed mutation is not shown.

Read live: the feed came with 10 of 10 entries, each with an id, a state and the time it was seen. The mutation was not sent live,
because there was nothing unseen. The answer to it is not known; the client does not look at it either.

The bell asks `whatsNewFeedNewItems` every 4 hours and not right after the start. gravify does the same and shows the dot when the
answer turns to yes. How old a release is comes from module `71460`: "5 days ago" within 30 days, the date after that.

## Recents

**List** (modules `99963`, `18163`, `26407`). The client opens the list `spotify:list:recents:page` in its native playlist service
and lets it filter by the attributes of the lines. gravify reads the same list with `GET /playlist/v2/list/recents/page?format=json`
and filters by itself. Read live: the lines of many weeks came in one answer that was not cut off.

Each line has an address, a time in milliseconds and attributes: `content_type_music`, `content_type_podcasts` or
`content_type_audiobooks`, and `recent_type_played`, `recent_type_saved` or `recent_type_shared`. A line with `children_group_id`
opens a group, and its `group_metadata` (protobuf in base64, `1` is the number of songs) says how much is in it. A line with
`group_id_{id}` belongs to a group. Read live: no line belonged to a group that was missing, groups were always on the same day as
their lines, and about one group in six had no address of its own. Shared lines and audiobooks did not occur.

**Names** (module `65175`): `POST /extended-metadata/v0/extended-metadata` with `IDENTITY_TRAIT` (178: `2` name, `3`
description, `4` parent, `5` people), `VISUAL_IDENTITY_TRAIT` (179: `1` square picture with sizes and colours) and
`ENTITY_TYPE_TRAIT` (220). gravify asks for
100 things in a request. Read live: everything but one deleted playlist had a name and a picture.

**What a line says** (modules `99963`, `75337`, `1360`): days are those of UTC. An album that was played shows people and the
number of songs, one that was saved shows "Album added". A playlist starts with the number and what it counts, "3 songs played" or
"2 episodes added", and "items" when there are several kinds. "Your Episodes" (module `76783`) always counts episodes.

gravify's page shows groups closed. It cannot open them, and it has no filter for audiobooks, played, saved and shared.

## Your Updates

Hosts, paths and times are in `notifications.md` (modules `58870`, `59429`, `21575`). All requests go to
`https://spclient.wg.spotify.com/gander/v2`. Read live: `GetNotifications` gave 10 entries with RFC 3339 times and both cursors,
`GetUserHasUnreadNotification` gave no. Entries had `multiUserImage` or `userAndEntityImage`. `entityImage` alone did not occur.
`unconfirmed`: the answer to `ResetLatestCursor`. It was not sent, because it cannot be taken back.

## Authors

Modules `53008`, `65175`. The page asks `/extended-metadata/v0/extended-metadata` about the author for `IDENTITY_TRAIT` (178),
`DETAILED_EVALUATION_TRAIT` (184: `1` text), `VISUAL_IDENTITY_TRAIT` (179: `2` is the wide picture) and `AVAILABLE_RELEASES` (189:
`1` books, each with its address in `1`). Then it asks about
the books: `AUDIOBOOK_SPECIFICS` (52: `4` length, `6` title), `HTML_DESCRIPTION` (54: `2`), `SHOW_ACCESS` (31: `15` label) and
`PLAYABILITY` (78: `1`). Read live: name and 10 books with length, picture and text. That author had no picture and no text, so the
fields of those two are `unconfirmed`. The client shows 5 books and has a page of its own for all of them. gravify shows up to 50
on the one page.

## Your Episodes and Local Files

**Your Episodes** (modules `59066`, `37106`): the saved episodes are the playlist `37i9dQZF1FgnTBfUlzkeKt`, which has the same
address for everybody. gravify reads it like any playlist. The length of an episode comes as `episodeDuration` there, not as
`duration`. Entries that are not allowed in the country come as `RestrictedContent`. The page: `show-and-episode.md`, section 6.

**Local Files**: the client's core looks through the folders by itself. `Spotify.dll` names the endings `.mp3`, `.m4a`, `.aac`,
`.adts`, `.wav`, `.aif`, `.aiff` and `.flac`, and builds addresses as `spotify:local:{artist}:{album}:{title}:{seconds}`. Modules
`47136` and `7136` encode the parts like a web address with `+` for a space. A missing part stays empty.

gravify looks through the folders of the setting only while local files are switched on. It does so on a thread for blocking work, reads
tags and length, opens only files that changed since the last look, does not follow links and does not open files that are only in
the cloud. `unconfirmed`: the order of the client's list, what it calls a file without a title (gravify: the name of the file), and
what it does with AIFF files (gravify lists them as not playable).

**A local song in a list.** Read in the code of 1.3.14.3042, all of it `unconfirmed` in the running client:

- The answer for a playlist or Liked Songs holds only the address and the title, as `LocalTrack`. Module `18163` takes artist, album,
  title and length from the address. Neither artist nor album has an address of its own, so they are plain text.
- The cover comes from the file. `18163` names it `spotify:localfileimage:` with the rest of the song's address.
- For the history `18163` asks the core for the local songs in it by their addresses. What the file says goes before what the entry says,
  and without a file the entry keeps its own words.
- The core says whether a song can be played. `33664` lets a local song count as available without a network, but not when the core calls
  it not playable. Such a row is gray, and `58463` and `20708` answer a double click with "Unable to play". No tooltip was found for it.
- When the files change, `18163` hears of it and asks for them again.
- How an address is compared with the files happens in the core and is not known.

gravify: `gravify-model/src/local.rs` compares artist, album and title without regard to case, to spaces at the ends and to how the address
is escaped. The lengths may be 2 s apart. One of artist, album and length may be missing on one side; if artist and album both are, the
length has to be the same second. The closest song is taken, and none when two different ones are equally close. A list shows the names of
the address and takes only what is missing there from the file, with its length and cover.

The folders are looked through once a list has such a song, on a thread of its own, and again when the system tells of a change in them or
the settings name others (`gravify-runtime/src/local_watch.rs`). Nobody tells of a disk that is unplugged, so every 30 s it is seen whether
the folders are still there. Each folder is looked through on a thread of its own, here and where our player looks for the file: one that
says nothing for 3 s, as on a network drive that is gone, holds up no other. What it had before stays listed until it answers, and no second
look at it begins meanwhile (`gravify-audio/src/folders.rs`). The rows on screen change in place, and only those whose title has other files than before. A cover is read from its file when it
is drawn, is kept in memory only in the size it is shown in, and is never written to the disk or named to another device.

How local files reach the other devices of the user: [local-files-sync.md](./local-files-sync.md).

## Music detail queries

Module 18163 and the service hosts in 59429 resolve the platform methods
used in 10871 and 6388. Confirmed six HTTP 200 responses for playlist
recommendations in the 2026-12-29 snapshot. POST JSON to
`/playlistextender/extendp/` on spclient with playlistURI, trackSkipIDs
(bare track identifiers) and numResults. Request twenty initially, show
ten, keep the rest. One captured refill skipped nineteen and asked for
eleven. The reply has recommendedTracks with duration in milliseconds and
nested album and artists. This is a playlist operation only.

The genre labels above Liked Songs and the songs behind them are described in
[Genres above Liked Songs](#genres-above-liked-songs).

For dedicated prereleases (15786), albumPreRelease uses the prerelease
URI. albumPreReleaseTracks pages its tracks with the same URI, offset
and limit. A matching PreReleaseResponseWrapper in lookup contains
releaseDate and preReleaseContent. Neither operation was captured.
See [music measurements](music-measurements.md) for overview fields.

## Live events

Modules `76924`, `32532` and `43618`. The pages are described in [Concerts](concerts.md), the code is
`gravify-api/src/concerts.rs`.

| Request | Hash | Variables | Answer | Evidence |
| --- | --- | --- | --- | --- |
| `concert` | `14ad2df4...74ffc9` | `uri`, `authenticated: true` | `data.concert` with line-up, offers, venue, genres and similar events | confirmed, 30 December 2026 |
| `addConcertToLibrary`, `removeConcertFromLibrary` (changes) | `c4670bb9...8f270f7c`, `2b6a3dc4...6dd21d` | `concertUri` | anything without `errors` counts | unconfirmed: a write, tested against made up answers only |
| `concertNotInterestedSet`, `concertNotInterestedUndo` (changes) | `81c18876...52e16e`, `6e7189dd...13494c` | `concertUri` or `artistUri`, the other one `null` | `data.setConcertNotInterested` or `data.undoConcertNotInterested` with the `__typename` of the same name | unconfirmed: a write, tested against made up answers only |
| `concertLocationDetails` | `b13f1953...50d681` | `geonameId` as text or `null`, `isAnonymous: false` | `data.me.profile.location` and `data.concertLocations.items` | confirmed, 30 December 2026 |
| `concertConcepts` | `a409c1eb...d76b72` | `geohash`, `conceptUri` of the genre in the address or `null` | `data.concertConcepts.items` with `data` and `weight` | confirmed, 30 December 2026 |
| `concertFeed` | `9cae2dbe...14ce9a` | `geoHash`, `geonameId`, `dateRange` with `from` and `to`, `conceptUris`, `radiusInKm`, `paginationKey`, each `null` if not chosen | `data.liveEventsFeed.sections` | confirmed, 30 December 2026, with a place and a radius. Days, genres, the next page and the section `AllEvents` are unconfirmed: read from the module |
| `userLocation` | `07993937...7774c2` | none | `data.me.profile.location` with `geoHash`, `geonameId` and `name` | confirmed, 30 December 2026 |
| `searchConcertLocations` | `43ededef...7deda3` | `query` | `data.concertLocations.items` with `fullName`, `geoHash`, `geonameId`, `name` and `country` | confirmed, 30 December 2026 |
| `concertCount` | `29be9d48...61b141` | `geonameId`, `radiusInKm`, `dateRange`, `conceptUris`, each `null` if not chosen | `data.concerts.concerts.totalCount` | confirmed, 30 December 2026 |
| `saveLocation`, `deleteLocation` (changes) | `5502351e...419353`, `2f681a7c...057971` | `geonameId` as text; none | `data.storeUserLocation.success` or `data.deleteUserLocation.success` is `true` | unconfirmed: writes, tested against made up answers only |
| `ArtistConcertsPageLocation` | `32069846...1c2b03` | none | `data.me.profile.location` | confirmed, 30 December 2026 |
| `ArtistConcerts` | `ef53c43b...e8bd2b` | `artistUri`, `geoHash` of the place or `null`, `includeNearby: true` | `data.nearby.concerts.items` and `data.concerts.concerts.items` | confirmed, 30 December 2026, for an artist without concerts. The rows are unconfirmed: read from the module |

## Watch Feed

Modules `80752`, `73617`, `35145`, `85637`. Confirmed live on 30 December 2026 (`wanted-watchFeedEntity.json`):

- **Entity Watch Feed (`watchFeedEntity`)**: Pathfinder query (`sha256` `d1a805f815ee0c20281330317d8c00c8fce9026686a86c38bc700ccaefb9ac5c`) with variables `{ watchFeedUri, limit: 25, offset }`. The URI comes from `watchFeedEntrypoint.entrypointUri` on `fetchPlaylist`, `getAlbum`, and `queryArtistOverview`; the button thumbnail comes from `watchFeedEntrypoint.thumbnailImage`.
- Response `data.getWatchFeedForEntity` holds `items[]` (each `TrackResponseWrapper` -> `Track` with `albumOfTrack`, `artists`, `canvas` `{ url, thumbnail, explicit }`, `contentRating`, `discoveryFeedHashtags`, `previews.audioPreviews`, `sharingInfo`), `pagingInfo.nextOffset`, and `totalCount`.
- `canvas.explicit` is a word (`NONE`, `EXPLICIT`), not a yes or no.
- What gravify does with it is in [watch-feed.md](watch-feed.md). It does not play `previews.audioPreviews`.
- **Home Watch cards (`watchFeedView`)**: not sent, see the next table.

## Requests gravify does not make yet

Read from the modules named here and never recorded, so all of them are `unconfirmed`. `gravify-api` has no method for any
of them.

| Request | Hash | Variables or body | Module | Needed for |
| --- | --- | --- | --- | --- |
| `watchFeedView` | `ce10864f...79ad743` | `discoveryFeedUri`, `firstItemUri` (first page only), `offset`, `limit: 40`, `previousItems`, `uri` of a fixed section, `country`, `homeEndUserIntegration`, `sp_t`. The value of the last one is a cookie, and there is no recording | `80752` | More watch cards than Home lists (C22), and the feeds behind the tags |
| Later pages of a playlist without its head | not known | A playlist is asked for in pages with `fetchPlaylist`, and every page brings the head again. No request for the rows alone is in a recording or was found in the modules. gravify uses `fetchPlaylist` for every page | none | Smaller answers for long playlists |
| `similarAlbumsBasedOnThisTrack` | `1d1f93a7...3dfae17` | A song. The answer lists albums in `seoRecommendedTrackAlbum.items`; what an item holds is not recorded | `46810` | Similar albums |
| `concertLocationsByLatLon` | `8a059d07...6c7c96` | `lat`, `lon` | `43618` | "Current location" |
| `reservedConcertFeed`, `reservedConcertFeedAvailable` | `bcba6678...41d093` | `pageToken` | `32532` | Reserved tickets on `/concerts` |
