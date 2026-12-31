# Address of a song

**The desktop client has no song page.** `/track/<id>` leads to the album of the song. Seen in the running client
(1.3.14.3042) on 29 December 2026: the address became that of the album with `highlight` and `autoplay_ok`, the row of the
song was selected with its buttons visible, and the client called play once by itself (the call was blocked, so nothing
was heard and what followed was not seen).

## Which page is shown

Read from module `58870` (route `/track/:trackId/*`). It has two pages for this address and takes the one of module `85100`
only when it runs as the web player. The desktop client always takes module `6150`, which draws nothing but the loading
page and the error "track-page.error", and leaves for another address as soon as the song is known.

gravify had built the page of module `85100`. It was removed on 29 December 2026.

## Where it leads

Modules `6150`, `57476`, `53166`. The song comes from `getTrack`. The first of these that fits:

1. The address has `context` with the address of a list, and the song is in that list: the list.
2. The song is a video: the album of its audio song, otherwise the page of its first artist.
3. The album of the song.

Without an album (and, for a video, without an artist) nothing happens and the page stays empty. The new address **replaces** the old one, so Back does not
return to it. `context` is dropped, `highlight=<song>` and `autoplay_ok=1` are added. Only the third case was seen.

gravify leaves out 1, because nothing in gravify writes such an address, and does not write `autoplay_ok`, because it plays
once when it leaves the address of the song and not when the album is shown.

## Playing

Module `41171`, which looks at every change of the address. It is behind the remote setting "autoplay in entity pages",
which was on for the account that was looked at.

- A song address plays when the player is paused, has nothing loaded, or has no state yet. While something plays it does
  not: the page opens and the music goes on.
- It plays the album from the row of the song. When the song is not among the rows that came with the answer, it plays the
  album from the start.
- A video plays alone, without the album around it.
- It plays only when this computer is the active device. The client waits up to 5 seconds to learn which one is.
- `autoplay_ok` in an address means that this has been done, so going back to the album does not play again.
- Any address with `autoplay=1` plays too. gravify has no such links.

## The row

The row gets the focus and the selection and is scrolled into view when it is not there yet, see
[track rows](track-row.md). Titles in lists are plain text on the desktop and do not lead here. Links to a song outside of
lists do, for example in Listening activity, search suggestions and pasted links.
