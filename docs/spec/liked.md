# Liked Songs

Evidence from the collection songs route, module 6388 and the English strings in the desktop bundle.
Confirmed in the playlist/liked-songs captures at 800, 1440 and 1920 pixels wide for the nonempty list. The tag carousel is 48 pixels tall, with 32 pixel options inset 8 pixels vertically. Empty state unconfirmed. The route uses the playlist page surface with a fixed purple header
(`#5038a0`), Liked Songs title, playback, download, playlist search, filtering and sort controls.
The empty collection shows “Songs you like will appear here”, “Save songs by tapping the heart icon.”
and a “Find songs” action. The genre filters depend on tags returned for the collection.
Track interactions follow [track rows](track-row.md). Removing a track removes its like.

Local files that were saved stand among the other songs, at the place of the day they were added. They show the artist, album,
title and length of their address, see "A local song in a list" in [api-requests](api-requests.md). The number of songs and
the length above the list include them.

## Measurements

From the liked-songs captures at the three sizes.

- The row of tags fades out over 112 px where more tags follow. The arrow there is a white circle of 32 px with a black
  arrow.
- Rows show the green check only under the pointer.
- The list starts with the newest song first. No column title carries an arrow for that order.

The page takes no drops (modules `6388` and `58463`). Songs are saved by dropping them on the entry in the sidebar.
