# Notifications and What's New Feeds Specification

Clean-room specification of the What's New feed (`/content-feed`), Notification Center ("Your Updates"), and related release/following feeds in the official Windows desktop client, derived from `xpui` version `1.3.14.3042`.

**Evidence**. The handler and module descriptions are code observations. Other runtime behavior remains unconfirmed. See [live flags](./live-flags.md) for the configuration sample.

---

## 1. What's New Bell Button and Unread Indicator

Evidence: `58870`, `74826`, `8164`, `27908`.

- **Location**: Global top navigation bar (`data-testid="whats-new-feed-button"`), tooltip and `aria-label` `"What's New"`.
- **Offline state**: Disabled while offline (tooltip remains `"What's New"`).
- **Active state**: When the current route is `/content-feed`, displays the filled bell icon (`textBase`); otherwise displays the outline bell icon.
- **Click behavior**:
  - If currently **not** on `/content-feed`: clears the local unread dot immediately and navigates to `/content-feed` (`spotify:app:content-feed`).
  - If **already** on `/content-feed`: navigates back (`history.goBack()` if history length > 1, otherwise navigates to `/`).
- **Unread indicator dot** (`data-testid="notification-dot"`, visually hidden label `"New Releases"`):
  - Polled via GraphQL query `whatsNewFeedNewItems` (SHA-256 `d889c8c936ab192af8ced595427f5ba2acdf63478fdc0a181c8d477f8322630e`) on a `setInterval` of **`14,400,000 ms` (4 hours)** (no initial poll on mount).
  - When `whatsNewFeedHasNewItems` transitions from `false` to `true`, displays the dot and invalidates React Query cache `["queryWhatsNewFeed"]`.
  - Driven solely by What's New (`whatsNewFeedNewItems`); Notification Center unread state is rendered on the User Widget avatar button instead (Section 3).

---

## 2. What's New Page (`/content-feed`)

Evidence: `75295`, `8164`, `52016`, `9692`.

### 2.1 Header and Optional Home-Subfeed Migration Banner
- **Optional dismissible banner**: Shown above the header when `enableHomeFollowingSubfeeds` (default `false`) is enabled AND `localStorage` key `dismissed-following-feed-banner-on-whats-new` is `false`:
  - Text: `"Looking for the latest from creators you follow? Check the Music or Podcast feeds on Home"` (links `"Music"` and `"Podcast"` navigate to `/home` with the respective subfeed query parameter, `referrer: "whats_new_panel"`). When podcasts/shows are unavailable, shows `"Looking for the latest from creators you follow? Check the Music feed on Home"`.
- **Look of the banner** (captures `whats-new/default` at three sizes): blue `#0d72ea`, corners of 6 px, 12 px above and
  below the text, at least 48 px high, information icon and close button of 24 px in white. The title keeps its distance.
- **Page header**: `h1` `"What's New"` (`titleMedium`, `textBase`) and subtitle `"The latest releases from artists, podcasts, and shows you follow."` (`bodySmall`, `textSubdued`).

### 2.2 Filter Chips
- Rendered below the header unless the feed request errored (`aria-label="Filter options"`):
  - `"Music"` (`ALBUM`)
  - `"Podcast & Shows"` (`EPISODE`)
  - (A third filter definition `"Merch & Events"` / `WHATS_NEW_FEED_NOTIFICATION` exists in the filter constants, while the active filter state initializes with `ALBUM` and `EPISODE`.)
- Selecting a filter toggles it active and hides unselected chips behind the clear (`×`) chip; clearing resets to unfiltered (`includedContentTypes: []`). Changing the filter remounts the list (`key={includedContentTypes.join(" ")}`).

### 2.3 Data Fetching, Mark-as-Seen, and Sectioning
- **Query**: GraphQL `queryWhatsNewFeed` (SHA-256 `d889c8c936ab192af8ced595427f5ba2acdf63478fdc0a181c8d477f8322630e`), variables `{ offset: 0, limit: 50, onlyUnPlayedItems: false, includedContentTypes, includeEpisodeContentRatingsV2 }`, `gcTime: 1800000 ms`.
- **Automatic mark-as-seen**: Immediately upon loading `whatsNewFeedItems.items`, collects every item whose `state.state === "New"` and invokes GraphQL mutation `SetItemsStateInWhatsNewFeed` (SHA-256 `d889c8c936ab192af8ced595427f5ba2acdf63478fdc0a181c8d477f8322630e`) with `{ items: [{ id, state: "Seen" }] }`.
- **"New" vs "Earlier" sections**:
  - An item belongs to **"New"** if:
    - `state.timestamp` is absent AND `state.state === "New"`, **OR**
    - `state.timestamp.isoString` is present AND **`Date.now() - timestampMs <= 3,600,000 ms` (1 hour)** (keeps recently seen items in `"New"` for up to one hour after viewing).
  - Finds `firstEarlierIndex = items.findIndex(item => !isNew(item))`. The `"New"` heading (`h2`, `titleSmall`) renders before index `0` when index `0` is new **and** `0 < firstEarlierIndex` (note: if all returned items are new so `firstEarlierIndex === -1`, neither `"New"` nor `"Earlier"` renders); `"Earlier"` renders before `firstEarlierIndex`. Each item is preceded by a horizontal divider (`<hr>`).
- **Client-side incremental paging & grid**:
  - Reveals **`10`** items per batch on reaching the bottom (`triggerOnInitialLoad: true`).
- **Row actions**: Play or pause, save and download (`featureIdentifier` and `referrerIdentifier` `"whats_new_panel"`), links to the creators, the context menu by the dots or a right click. A click elsewhere opens the release.
- **Measures**, from captures at 800, 1440 and 1920 px with `dwp-whats-new-feed.css`:
  - Rows reach 8 px beyond the column on both sides. A row is large from 600 px on. The line above it is an inset border of 2 px: `#212121`, then `#2a2a2a`. Under the pointer the row below the line becomes `#1f1f1f` with corners of 6 px, and both lines stay.
  - The cover starts 12 px from the left and 18 px from the top. Large: a box of 176 × 99 with a gradient from `#535353` to `#121212`, corners of 4 px and the shadow `0 4px 60px #00000080`. The square cover stands in the middle, and its own shadow ends at the box. Small: 56.25 px square. An episode takes the two ends of its gradient from the colors of its square cover: at the top the ground of the set with the least contrast, at the bottom that of the set with the most (`visualIdentity.squareCoverImage.extractedColorSet`, `48217`). Without them it is gray as well, and a release always is.
  - An episode is shown as a video when its formats name one, also beside sound (`76446`, `62994`). Its box is 100 × 56.25 in a small row. With a 16:9 picture (`visualIdentity.sixteenByNineCoverImage`) that picture fills the box over black (gravify leaves the black out, it showed as a dark edge in light themes), without one the square cover stands in the middle. The official client lays a transparent play button over the wide picture, where a click plays. In gravify a click there plays too, and the sign to play shows under the pointer.
  - Large: words 24 px beside the cover, height 201 px for one line of title. Small: title and creators 12 px beside the cover and centered on it, everything else below, 172 px.
  - Title 16 px in regular weight, one line for music and two for episodes. It is a link and gets a line under the pointer. Creators 14 px in white. Then the kind in 16 px, a dot and the date in 14 px. An episode has two lines of description, and kind, date and length in 14 px.
  - Buttons 24 px (16 px in a small row), 32 px apart. Save is always there, download and the dots only under the pointer or with the focus. The three keep their places: 56 px from one to the next. White play button of 32 px, 12 px from the right. The 24 px buttons are 48 px high for their tooltip, which ends 9 px above that.
  - The button that clears a filter is a circle of 32 px in the tinted ground with a cross of 16 px, 8 px before the chosen filter.
  - Seen in the running client at 1440 and 1920 px: rows of music, the row, title, save and play button and filter under the pointer, a chosen filter, and the feed without podcasts. Rows of episodes and video covers are read from the code and `unconfirmed`.
  - Banner: `#0d72ea` with white (`#ffffff`, contrast 4.55 to 1) words, signs and links in every theme, radius 6 px, 12 px of padding around at least 24 px, words 52 px from the left and 40 px from the right. The links lose their line under the pointer. The title begins 48 px below it.

### 2.4 Loading, Error, and Empty States
- **Loading**: Two times a placeholder for a title and one for its text (`75295`, `dwp-whats-new-feed.css`), 48 px below the filters and 16 px apart. The first is a `titleSmall` line 4 zeros wide. The second is a box in the tinted ground with corners and padding of 8 px, with three `bodySmall` lines 8 px apart, 20, 50 and 25 zeros wide. All lines have corners of 8 px and shimmer. `unconfirmed` in the running client: the page was not seen while it loaded.
- **Error**: Title `"Something went wrong."`, body `"Check your internet connection and try again"`, small outlined `"Try again"` button invalidating `["queryWhatsNewFeed"]`. No icon, the words begin at half of the height of the page.
- **Empty states**, without an icon, laid out as in "Pages with nothing on them" of dialogs-and-feedback.md. They take 40 % of the height of the window from the lower edge of the filters on, and the page is still 40 px higher than what is seen of it. Seen with the filter for podcasts:
  - All / unfiltered: `"We don't have any updates for you yet"` / `"When there's news, we'll post it here. Follow your favorite artists and podcasts to stay updated on them too."`
  - Music filter: `"Nothing new in music"` / `"Follow your favorite artists and we'll keep you updated on them."`
  - Podcast filter: `"Nothing new in podcasts"` / `"Follow your favorite podcasts and we'll keep you updated on them."`

---

## 3. Notification Center ("Your Updates")

Evidence: `58870`, `59429`, `52016`.

- **Gating**: Controlled by feature flag `enableNotificationCenter` (default `false`; **live: `true` — enabled on this account** per `live-flags.md`).
- **Location**: Mounted inside the top-bar account dropdown (`data-testid="user-widget-menu"`), directly below `"Log out"` (separated by a divider after `"Log out"`), with section header `"Your Updates"`.
- **Endpoints** (base host `https://spclient.wg.spotify.com/gander/v2`, JSON, no `market`):
  - **Fetch notifications (infinite cursor pagination)**: `GET /GetNotifications?locale=&limit=20` (appending `&cursor=<forwardCursor>` for subsequent pages) — React Query key `["notifications", "items"]`, `staleTime: 600000 ms` (10 min), `gcTime: 1800000 ms` (30 min), paginating via `forwardCursor` (triggered by an intersection observer at the bottom of the list).
  - **Check unread indicator**: `GET /GetUserHasUnreadNotification?postFix=a` — React Query key `["notifications", "unread-status"]`, `staleTime: 600000 ms`, `refetchInterval: 10,800,000 ms` (3 hours) while `userHasUnreadNotification` is `false` (stops polling once `true`). Drives the unread badge on the **User Widget avatar button** (not the What's New bell).
  - **Mark feed seen on close**: When the Notification Center menu unmounts/closes and `latestCursor` is present, sends `POST /ResetLatestCursor` with body `{ cursor: latestCursor }` and invalidates `["notifications"]`.
- **Item rendering & interactions**:
  - Displays media (`multiUser`, `entity`, `userAndEntity`, or fallback `48px` avatar), title + `" • "` + space-stripped relative timestamp (`21575`), and a trailing unread dot when `isNew === true`.
  - Clicking a notification marks it locally read (`isNew: false`), emits a `YourUpdatesNotificationInteraction` telemetry event (`interaction_type: "NAVIGATE"`), rewrites `:internal:podcast:` URIs to `:`, parses the target Spotify URI to an app path, and navigates there.
- **Look of the rows** (capture `notifications/default` at 1440x900, module `58870`): the heading scrolls with the rows.
  A row is 64 px high, its text has 12 px and wraps, the age follows the last word in the subdued colour and does not
  break. A picture alone is 48 px. With a person it is 40 px and the person 24 px in the lower right corner, inside a
  ring of 2 px `#282828` (`#3e3e3e` under the pointer). Several people overlap, 32 px each, 8 px apart, the first on top.
  The dot of a new row is 8 px `#4687d6`. Ring, several people and dot are read only.
- **Loading & Empty states**:
  - Loading: Disabled loading menu item (`page.loading`).
  - Empty: `"You're all caught up"` / `"Watch this space for news on your followers, playlists, events and more."`.

---

## 4. Related Following Feeds & Track-Change Notifications

Evidence: `9692`, `52016`, `settings.md`.

- **Home Following Subfeeds** (gated by `enableHomeFollowingSubfeeds`, default `false`): Music Following and Podcasts Following (`spotify:list:whats-new:podcasts`) subfeeds on `/home`, with text filter highlighting and separate empty states for unfollowed vs filtered-empty vs all-caught-up.
- **OS Track-Change Notifications**: Desktop OS toast notifications on track change are gated in Settings by `enableTrackChangeNotificationsToggle` (default `false`; see [settings.md](./settings.md)). Native toast rendering itself lives in the C++ host (`running client: unconfirmed`).

---

## 5. Open / Unconfirmed Points

- Visual styling (size/color/position) of the unread dot on the User Widget avatar button and inside `"Your Updates"` rows in the live client.
- Whether `queryWhatsNewFeed` returns `WHATS_NEW_FEED_NOTIFICATION` ("Merch & Events") items on live accounts even though the initial filter chip map only initializes `ALBUM` and `EPISODE`.
