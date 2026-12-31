# The Save Sign and the "Add to playlist" Sheet

How the official Windows client (`xpui` `1.3.14.3042`) likes a song from the round plus sign and opens the sheet with
the playlists. In our own words, read from the modules `40371` (button, sheet, rows, changes), `41634` (tooltips),
`44490` (the older save button), `59238` and `69393` (animation), `80916` (popover), `78944` (hover of rows), `91358`
(find field), `55802` (row), `18163` (data), `34290` and `40294` (messages), the style sheets, and the two animation
files of the sign.

**Evidence.** Everything is a code observation. No capture of the open sheet exists, so the rendered result was not
compared: every pixel value that follows from more than one rule is `unconfirmed`. What gravify does differently is
listed at the end.

## 1. The sign

- Not saved: a ring with a plus, subdued, white under the pointer. Saved: a green disk with a check cut out.
- "Saved" means that Liked Songs, Your Episodes **or any own playlist** holds the item.
- A local file has the same sign, the same sheet and the same places as a song (`7159`, `89189`, `16103`, `37852`).
- A click on the plus puts the item into the default place (Liked Songs for a song, Your Episodes for an episode). A
  click on the check opens the sheet and closes the message of the quick save.
- Tooltip: "Add to Liked Songs", "Add to Your Episodes", "Add to Your Library"; with the check "Add to playlist".
- The older save button (albums, shows, playlists) shows the same two signs with the same animation and switches in
  both directions.
- Only the click starts the animation. A change from elsewhere (menu, key, another device) switches the sign at once.
  With reduced motion the sign always switches at once.
- The animation starts with the click and does not wait for the server. When the request fails, the sign goes back.

### 1.1 From plus to check

The drawing area is 2.448 times the icon, centered on it, and takes no input. Times from the click:

| ms | What moves |
| --- | --- |
| 0 – 136 | The plus shrinks to nothing around the center, faster towards the end. At the same time the ring grows inwards until it is a full disk, and turns from white to green |
| 136 – 318 | The check grows out of the center. It overshoots clearly and settles |
| 33 – 400 | A thin green ring leaves the sign. It is at half its way after 133 ms and ends at about 2.1 times the icon. Its line gets thinner until it is gone, and it fades from 100 ms on |
| 117 – 870 | A few small pieces at half opacity |
| 167 – 650 | Ten small four-pointed stars in three greens fly out of the center to all sides, mostly upwards, up to 1.2 times the icon away. They turn on the way, cover most of it in the first 150 ms and fade from 383 ms on |

### 1.2 From check to plus

333 ms, without stars and ring: the check shrinks into the center, the disk opens into a ring from the inside and turns
white, and the plus grows.

## 2. The sheet

### 2.1 Place, opening, closing

- Popover of the sign, 8 px from it, at least 10 px from the edges of the window. Default below and aligned with its
  left edge; the song card of the right panel (`80752`) passes the side of its tooltips, and the place in the
  player bar has to turn over because there is no room below. It has no arrow and does not animate.
- The place of the sign is taken once at the opening. The sheet does not follow when the page moves.
- "Change" in the message opens the sheet at the sign that was clicked, not at the message.
- A press outside closes it only when nothing was changed. Cancel closes it. Escape first empties the find field, then
  closes the sheet, also with changes.
- The focus stays inside while it is open.

### 2.2 Box

292 wide, at most 490 high, `background-elevated-base` (#1f1f1f), radius 8, two shadows: 0 16 24 at 30 % black and
0 6 8 at 20 %. From top to bottom:

1. **Title** "Add to playlist": 40 high, 20 px from the sides, `marginalBold`.
2. **Find field**: 12 px from the sides, 32 high, 4 px below it. Radius 4, white at 10 %, text, hint and magnifier white
   at 70 %. "Find a playlist". A cross empties it. At most 80 letters. It takes effect 200 ms after the last letter.
3. **New playlist**: a row with a 16 px plus, 8 px padding, at least 48 high. It stays while the list scrolls. A 16 px
   shade (15 % black to nothing) lies below it as soon as the list is scrolled. Below it a line with 8 px around it,
   unless the list is empty.
4. **The list**, see 2.3.
5. **Footer**: 56 high, padding 12 and 24, gap 16, on the right "Cancel" (text only, subdued) and, only with changes,
   "Done" (white, small). A 16 px shade above it.

The height follows the list: 56 for each row, 38 for the sort line and 8 at the end. Before the number is known, 7 rows.

### 2.3 List

- "**Saved in**" (`bodySmallBold`, subdued, 12 above and 4 below, 8 px further in) and all places that hold the item, up
  to 50, also those inside folders. Without such a place the part is missing.
- The **sort line**, in the same style: the name of the present order. A click goes on to the next one, in this circle:
  "Recently updated", "Recently added", "Alphabetical", "Recents". The choice is kept.
- The places that do not hold the item, and the folders.
- For a song Liked Songs is among the places, for an episode Your Episodes, always, both as normal rows.
- Only playlists that can be edited. 50 are asked for at a time.
- A choice does not move a row. The parts are sorted again when the sheet is opened the next time.
- With a search text the folders are opened up: playlists from inside them are found and name their folder. The part of
  a name that matches is highlighted (white on #2e77d0, radius 4).
- Nothing found: 310 high, in the middle "No results found for “x”" in bold and "Try searching again using a different
  spelling or keyword.", 12 between them.
- Not loaded yet: rows of gray shapes with the same height.

### 2.4 Row

56 high, 12 px from the sides of the box, radius 8, white at 10 % under the pointer. Inside, 8 px from the sides:

- cover 40 × 40 with small round corners, then 12 px,
- name (`bodyMedium`, one line) and below it (`marginal`, subdued) the green pin of a pinned playlist and "N songs",
  "N episodes" or both; Your Episodes says "Saved & downloaded episodes". When a search found the row in a folder, a
  small folder and its name come first,
- at the right a circle of 16 px with a thin gray line, or the green check. For a folder an arrow to the right.

A folder says how many folders and playlists it has. It opens to the side on hover, on a click and with the right arrow
key: the same box without the find field and the footer, its name as title, its own "New playlist", its own "Saved in"
and sort line. A second sheet replaces the first of the same depth. Moving diagonally towards the open folder does not
close it for 500 ms.

### 2.5 Keys

Up and down go through the rows of the level, from the field into the list and back. Space and Enter switch a row. Right
opens a folder, left closes it.

### 2.6 New playlist

Saves the changes made so far, creates a playlist with the item, at the top or inside the folder, opens it and closes the
sheet.

### 2.7 Done

Sends all changes as one operation. One message follows, for 5 seconds and without a button:

| Changes | Message |
| --- | --- |
| One place added | "Added to X." with its cover |
| One place removed | "Removed from X." with its cover |
| Anything else | "Changes saved." |

An error shows the common error message.

## 3. The message after the quick save

"Added to Liked Songs." (or "Added to Your Episodes.") with the cover of that place, 24 px, on the left and "Change" on
the right, 7 seconds. Only one of these is open at a time.

## 4. gravify

What is our own, on purpose:

- **The sheet moves**: it comes out of the sign (scaled from its corner and faded) and goes back into it, faster. Rows are
  usable from the first frame. With reduced motion it is there at once.
- **All signs of a song move together.** The one that was clicked has the ring and the stars, the others only turn. A like
  from a menu or a key turns them too. An answer that arrives never moves a sign.
- The stars are small round and square pieces. They leave the edge of the disk, so nothing covers the growing check.
- When the server refuses, the sign turns back without stars.
- "Recently updated" comes from the times in the list of playlists. The other three orders are those of the library
  request, which knows the three by name. Pinned places come first and Liked Songs or Your Episodes before them
  (`unconfirmed` for the official client).
- Which playlists hold the song is known from the index of songs that gravify keeps for the check marks. Only playlists
  that changed since then are read when the sheet opens.
- Done and Cancel are both there from the first change. Cancel alone before.
- The sheet is asked for when the pointer rests on a check for 0.12 s, so that it is complete when it opens, with the
  covers of its first rows. It is not asked for again while it is open: no row moves under the pointer.
- A folder opens after the pointer rested on it for 0.15 s. Without room at either side it lies over the sheet, with an
  arrow back and the footer, and opens only on a click or with the keyboard.
- When neither above nor below the sign has 380 px of room, the sheet stands beside the sign with that height.
- In a window lower than 400 px (the small player) the title is left out and "New playlist" is a plus beside the field,
  in a folder beside its name. The sign of the small player opens the sheet in the small window.
- A new playlist made from the sheet does not open. The message names it.
- The counter of episodes is left out: the list of playlists has only one number for everything.
