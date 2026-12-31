# Windows over the page: cover view, About the artist

How the desktop client `1.3.14.3042` behaves, and where gravify does something of its own. The other dialogs are in
[dialogs-and-feedback.md](./dialogs-and-feedback.md). No capture of the client shows these two windows, so everything about
their looks was read from the code and is `unconfirmed` in the running client.

## 1. Cover view

Evidence: `23756` (window), `42960` (card), `574` (container), `52440` (reduced motion), `xpui-snapshot.css`. Opened from
`35145` (album), `69127` (show, audiobook), `16730` (episode), `86039` (label), `99535` and `87637` (lists with a wide
picture, `87637` behind a flag).

### 1.1 The client

- **Which file**: the largest source of the cover. Without a width and a height the picture is shown without the card.
- **Size**: the width of the picture in CSS pixels, but at most 80 % of the window width, and at most what is left of 80 % of the
  window height after the button (48 px) and the gap above it (24 px), with the shape of the picture. The picture and the
  button are centered together. A small picture is not enlarged, except by the scale of the display.
- **Behind it**: black at 70 %. The page behind loses its colors.
- **Card**: it stands 1000 px in front of the eye and turns around both axes, away from the pointer: the edge under the
  pointer goes back. In the middle it lies flat, at an edge it is turned by 5°. Held down, it follows by 10°. The angle goes
  with the distance of the pointer from the middle of the flat picture.
- It grows to 1.01 under the pointer and to 1.02 while held, and gets 5 % brighter in 300 ms.
- **Light**: a round spot in soft light, white at 40 % in its middle, 20 % at a fifth, 10 % at two fifths and nothing from three
  fifths of the way to the farthest corner. It wanders against the lean, and its strength is 0.3, or 0.5 while held.
- **Movement**: every change takes 300 ms with `cubic-bezier(.2, .8, .2, 1)`. When the pointer leaves, the card goes back.
- **Shadow**: 52 px down, 52 px soft, 20 px smaller, black at 30 %, and 4 px down, 20 px soft, black at 10 %.
- **Corners**: the card is given a radius of 0.
- The pointer is an open hand over the card and a closed one while it is held.
- **Opening**: from 60 % of the size and a quarter of the height lower, 300 ms, `ease-out`, with a linear fade. Closing is the
  same backwards.
- **Closing**: a button with the word "Close" below the picture, Escape, a click beside the card. A click on the card does not
  close it.
- **Right click**: neither module handles it, and no page puts the window inside of one of its menus.
- With reduced motion the card stays flat and has no light, and the window appears at once.

### 1.2 gravify

The same, with these differences on purpose:

- The picture grows out of the cover that was clicked and goes back into it, on a spring, with its corners between the two
  radii. A click while it moves turns it around where it is. The place it came from is dark meanwhile. When that cover is gone
  (another page, scrolled away), the picture shrinks a little and fades.
- The card follows on a spring instead of a fixed curve, so it does not start again with every movement of the pointer. It
  leans by up to 8°, and 12° while held: with 5° the movement was hard to see on a cover of 640 px.
- The corners are round, 8 px. The shadow moves against the lean.
- A picture is never drawn with more pixels than it has, also at 125 % and 150 %. It is not smaller than the cover that was
  clicked, unless the client's size is.
- The button has a cross instead of the word.
- A right click on the card opens the menu that the cover on the page has.
- The page keeps its colors.
- The cover in the Now Playing view, the cover of a playlist that cannot be edited and the round picture of an artist without a
  wide one open it too. In the client a click on them does nothing.

## 2. About the artist

Evidence: `69497` (contents), `84568` (window), `811` (container), `38151` (gallery), `56663` with `xpui-snapshot.css`
(sizes), `32753`, `23537`, `53187`, `49393` (card in the Now Playing view), `85637` (card on the page of the artist).

### 2.1 The window

- 768 px wide, at least 500 px, **as high as its contents** but at most 70 % of the window. #121212, corners 8 px, black at 70 %
  behind it. It comes from a quarter of its height above, 300 ms, as other dialogs.
- Everything scrolls together, the pictures too. Only the round close button stays: 32 px, 16 px from the top and the right,
  black at 70 % with a 16 px cross in white at 70 %. Under the pointer #121212 with a white cross.
- **Pictures**: 16:9, black behind them, each one whole (`contain`). The next one pushes the last one out in 500 ms (`ease`).
  An arrow stands 48 px from each side, a circle like that of the close button. The first picture has no arrow back and the last
  one no arrow forward. A single picture has none.
- **Contents**: 40 px from every side, two columns.
  - Left: the rank in the world on a #0d72ea disk of 80 px with 40 px below it, when there is one. Followers and Monthly
    Listeners, each a number in `titleMedium` with the name in `bodySmall` below, 40 px below each and 40 px to the right.
    The cities, 40 px high with 16 px between them, name in `bodySmallBold`, listeners in `bodySmall` subdued.
  - The links start 24 px below, each 16 px below the last: a sign of 24 px, 4 px, the name in `bodySmall`. White at 70 %, white
    under the pointer. Names: "Facebook", "X", "Instagram", "Wikipedia", "Hire Me on SoundBetter", "WhatsApp Channel",
    "TikTok", and "Other", which has no sign. Wikipedia has the sign of a link that leaves the program. The name in the answer is
    in capitals, `TWITTER` for X. The address of SoundBetter gets three fields that say where the visitor comes from.
  - Right: at most 509 px, 4 px higher than the left column. The text in `bodyMedium`, 16 px between its paragraphs. "Posted By"
    and the name with the portrait, 32 px, stand 32 px below it when the artist wrote it (`AUTOBIOGRAPHY`).
  - The text and "Posted By" are subdued, "Posted By" in `bodySmall`.
  - 32 px further down the card **Artist details** with a green tag "Beta" (#282828, 16 px padding, 24 px between its rows, a
    sign of 16 px and 8 px in front of each). Flag `enableArtistDetails`. It is on in the client that was looked at, on
    30 December 2026. Modules `89393`, `94215`, `69497`. The rows come from extension `255` (`CREATOR_ARTIST_FACTS`) of the
    artist: `2` a fact, and in it `5` verified, `3` releases, `1` playlists of the editors, `4` tours, `2` registered, `8` Fresh
    Finds, `7` a voice made by a machine (left out here), and `6` the sentence in the language of the user. Only the sentence
    for `5` is in the client. It ends with a link to the help page about it. The answer is kept for an hour.
  - Without that flag the older cards "Verified by Spotify" and "Registered artist" stand there instead. gravify has only the
    new one, and nothing when the service says nothing.
  - Left, 32 px below the links: **Report**, `bodySmallBold`, subdued, with the sign of a link that leaves the program.
- A link inside of the text opens a page and closes the window. gravify shows such names as plain text.

In gravify the arrow keys turn the pictures too, and the signs were drawn for gravify. SoundBetter gets its plain address.

### 2.2 The cards

- In the Now Playing view everything in the card shows the hand. The heading and the name are underlined under the pointer. The name
  opens the page of the artist, Follow follows, everything else opens the window.
- On the page of the artist the whole card is a button. It grows to 1.01 in 250 ms, linear.
- Own touch: the picture in the Now Playing view grows by 3 % inside of its card, in the same 250 ms.

## 3. The hand

Evidence: `cursor` in `xpui-snapshot.css` and `encore`.

- The hand: every button, link, card, chip, switch, row of the library (its row is a button), and the card about the artist.
- The arrow: rows of a track list, rows of a menu, the header cells of a list, and pictures that only can be dragged.
- "Not allowed": buttons that are switched off. The text pointer: fields.
- Two arrows to the sides: the edge between two columns of a list (8 px wide).
- In gravify the rule is in one place: whatever senses clicks and nothing else has the hand, and what should keep the arrow says
  so (`Ui::arrow`).
- Rows that open a page when they are clicked have the hand too: Recents, What's New, episodes and books. `unconfirmed`
- Windows has no pointer of an open hand, so the arrow stays over the large cover.
- In gravify a row of a menu shows the hand too, as it did before. A test (`crates/gravify-lab/tests/pointer.rs`) rests the pointer
  on everything that can be clicked, on every page and panel, and lists what is meant to keep the arrow.
- `unconfirmed` among those: the bar at the top of an artist's concerts, the bar of an episode, the cover of an album that is not
  out yet and the picture of a person. They do nothing on a click or can only be dragged in gravify.
