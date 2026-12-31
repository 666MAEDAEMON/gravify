# Music page measurements

## Headers and grids

The entity header and title in chunk 1942 (title module 42819, styles in 1942.css)
use the center panel for horizontal breakpoints. Between 600 and 1024 the cover
interpolates from 128 to 232. At 30 percent of the window height the header has
a fluid lower and upper bound. The lower bound grows from 186 to 276. The extra large variant in
the stylesheet is inactive in the paired album at 1436, where the header
measures 324 rather than 336.
The upper bound grows from 186 to 336. The small title ladder below 640 is 32, 24 (14701, 42819, 35145 and 87166). The
regular one is 96, 72, 48, 32. Try a single line before wrapping the last size.
The title wrapper adds two pixels around the text. The artist with a backdrop
uses 40 percent of window height and adaptive type (module 21067). Its text
can vary in width as well as size.

Confirmed with album/default, playlist/public-default, playlist/liked-songs
and artist/default reference boxes at 800, 1440 and 1920. The two narrow
center panels are 416 and 568. Both have 128 artwork, a 186 header, 16
padding and 20 metadata. At 1048 these are 232, 324, 24 and 24. The metadata
may wrap at separators. Intermediate widths and exact artist font stretch
remain unconfirmed.

Track grid (46904 and 67511), playlist toolbar (73617), discography and
artist overview. Measured all three sizes in the same captures plus compact,
public-filter-open, public-scrolled-topbar and artist/discography. Rows have a
one pixel frame and 16 horizontal padding. The number occupies 16 and the
column gap is 16. At 384 and 536 the only other columns are title and a
120 duration. At 1000 the title takes twice each playlist middle column.
The album grid has a wider flexible duration and compact mode fixes plays
at 120. The header occupies 36, with 9 to 17 before the rows. The feed button stays 38 by 48, centered in either action row. The pinned
column row starts 64 below the panel top. Pinned play uses 16 even at the
largest width. The artist popular section leaves 45 above its table.
Discography shows a 136 cover, a 24 gap, a secondary 32 play control,
and 24 by 48 controls. The filter precedes the sort picker. The smallest discography example
needs an extra 18 for the second title line. The wrapping threshold is
unconfirmed. The playlist column picker uses a 166 by 273 surface with a
33 high heading and seven 32 high rows (public-column-menu). Exact middle
column thresholds between the captures remain unconfirmed.

## Data availability

Checked operation names and field presence only in the 2026-12-29 replay.
Artist overview (62038) includes profile, gallery, artist pick, world rank,
videos, concerts, playlists and related shelves. No nonempty artist merch
or prerelease sample. Album (42106) includes alternate releases, more by
the artist and prerelease fields. Module 15786 uses albumPreRelease with
uri and albumPreReleaseTracks with uri, offset and limit for the separate
prerelease page. It selects the matching prerelease from lookup. These
two requests are unconfirmed in replay. The playlist extender in 10871
asks the platform for recommended tracks in batches of ten. Collection
songs in 6388 asks the platform for track filter tags. Neither method was
recorded as a Pathfinder request. The platform HTTP calls are documented in api-requests.md.

## Paired cases

In the paired playlist the projection has a seed mix cover and no separate
header art field. As in 51234 the banner is full width, 40 percent of the
window high, and has no square cover. Its metadata includes the Made for
prefix. The paired list lacks a description in the projection. Keep the
description line without inventing text. The link between this image host
and the banner is verified for this one sample only. A supplied desktop
header image takes priority on editorial playlists. At panel widths 956 and
1436 the play and icon sizes are 56 and 32 while spacing still interpolates.
The artist grid at 1436 is two equal columns with one content gap.

The paired grid at 1388 reveals the duration minimum. On a playlist
the last column gets half the width of an ordinary metadata column,
but no less than 120. Album widths of 911, 1000 and 1388 are consistent
with 26, 13 and 9 shares for title, plays and duration, respectively.
These proportions are inferred from rounded measurements, unconfirmed
at unrecorded widths. The Follow control includes a one pixel border on
both sides before the gap to More.
