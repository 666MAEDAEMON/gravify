# Music page geometry

Paired replay, 29 December 2026. The baseline comes from the shared
offline parity build of that day. The second measurement uses a later
one, including the shell author's 40 px collapsed rail. Both use the same
frozen data and 100 percent scaling. The lab runs headlessly with
`--parity <page>/paired --offline`. Only approved control names and
numeric offsets are included. The full private reports stay in the lab.

This table covers matched main panel boxes. It excludes the player, sidebars,
navigation, and artwork pixels. The first run had fewer instrumented
controls. An em dash means the tool did not match a box in that run.
The test does not establish parity for unmeasured elements.

| Page | Window | Before over 1 px / measured | After over 1 px / measured |
|---|---|---:|---:|
| playlist | 800x600 | 9 / 9 | 0 / 16 |
| playlist | 1440x900 | 12 / 12 | 0 / 21 |
| playlist | 1920x1080 | 14 / 14 | 0 / 23 |
| album | 800x600 | 7 / 9 | 0 / 17 |
| album | 1440x900 | 12 / 12 | 0 / 21 |
| album | 1920x1080 | 14 / 14 | 0 / 23 |
| artist | 800x600 | 6 / 7 | 0 / 12 |
| artist | 1440x900 | 10 / 10 | 0 / 15 |
| artist | 1920x1080 | 9 / 10 | 0 / 15 |

## Limits and remaining differences

All 163 matched main panel boxes were within one pixel after the changes.
The taller playlist banner moves one previously matched row per window past
the visible area. Those three rows have no second measurement. The reference
recorded one or two extra track rows on each playlist and album and one extra
on the smallest artist page. The lab also reported native-only markers for
shuffle and the library grid, plus search and the track list on playlists.
Counts alone do not establish whether the corresponding controls differ.

Across all nine windows the now playing widget was 1.5 px higher and 3 px
taller. At 800x600 the queue and mute controls were 8.2 px too far left.
The progress bar, its background and the volume bar were also 8.2 px too far
left and 12.2 px too wide. These were the only remaining matched boxes over
one pixel in the full window. Full-window image comparisons still reported
21.90 to 45.89 percent different pixels. Geometry checks do not cover text
rasterization, image crops or colors.

## Individual boxes

Deltas are native minus reference in logical pixels. Only components with an
absolute difference above one pixel are printed. The suffix after each name
is the visual occurrence, starting at zero. Each row exceeded one pixel in
at least one run.

| Page | Window | Element | Before | After |
|---|---|---|---|---|
| playlist | 800x600 | action-bar-row#0 | y-54.00 w+16.00 | ok |
| playlist | 800x600 | entity-header#0 | w+16.00 h-54.00 | ok |
| playlist | 800x600 | entityTitle#0 | x+144.00 y-34.00 w-128.00 | ok |
| playlist | 800x600 | main-view#0 | w+16.00 | ok |
| playlist | 800x600 | more-button#0 | x-40.00 y-54.00 | ok |
| playlist | 800x600 | play-button#0 | y-54.00 | ok |
| playlist | 800x600 | tracklist-row#0 | y-54.00 w+16.00 | ok |
| playlist | 800x600 | tracklist-row#1 | y-54.00 w+16.00 | ok |
| playlist | 800x600 | tracklist-row#2 | y-54.00 w+16.00 | — |
| playlist | 1440x900 | action-bar-row#0 | y-89.98 w+14.96 h-1.04 | ok |
| playlist | 1440x900 | entity-header#0 | w+16.00 h-90.00 | ok |
| playlist | 1440x900 | entityTitle#0 | x+242.28 y-66.02 w-227.30 | ok |
| playlist | 1440x900 | main-view#0 | w+16.00 | ok |
| playlist | 1440x900 | more-button#0 | x-56.89 y-90.00 h-1.04 | ok |
| playlist | 1440x900 | play-button#0 | y-90.00 w-1.04 h-1.04 | ok |
| playlist | 1440x900 | tracklist-row#0 | y-89.98 w+14.96 | ok |
| playlist | 1440x900 | tracklist-row#1 | y-89.98 w+14.96 | ok |
| playlist | 1440x900 | tracklist-row#2 | y-89.98 w+14.96 | ok |
| playlist | 1440x900 | tracklist-row#3 | y-89.98 w+14.96 | ok |
| playlist | 1440x900 | tracklist-row#4 | y-89.98 w+14.96 | ok |
| playlist | 1440x900 | tracklist-row#5 | y-89.98 w+14.96 | — |
| playlist | 1920x1080 | action-bar-row#0 | y-96.00 w+16.00 | ok |
| playlist | 1920x1080 | entity-header#0 | w+16.00 h-96.00 | ok |
| playlist | 1920x1080 | entityTitle#0 | x+256.00 y-76.00 w-240.00 | ok |
| playlist | 1920x1080 | main-view#0 | w+16.00 | ok |
| playlist | 1920x1080 | more-button#0 | x-56.00 y-96.00 | ok |
| playlist | 1920x1080 | play-button#0 | y-96.00 | ok |
| playlist | 1920x1080 | tracklist-row#0 | y-96.00 w+16.00 | ok |
| playlist | 1920x1080 | tracklist-row#1 | y-96.00 w+16.00 | ok |
| playlist | 1920x1080 | tracklist-row#2 | y-96.00 w+16.00 | ok |
| playlist | 1920x1080 | tracklist-row#3 | y-96.00 w+16.00 | ok |
| playlist | 1920x1080 | tracklist-row#4 | y-96.00 w+16.00 | ok |
| playlist | 1920x1080 | tracklist-row#5 | y-96.00 w+16.00 | ok |
| playlist | 1920x1080 | tracklist-row#6 | y-96.00 w+16.00 | ok |
| playlist | 1920x1080 | tracklist-row#7 | y-96.00 w+16.00 | — |
| album | 800x600 | action-bar-row#0 | w+16.00 | ok |
| album | 800x600 | entity-header#0 | w+16.00 | ok |
| album | 800x600 | entityTitle#0 | y+20.00 w+16.00 | ok |
| album | 800x600 | main-view#0 | w+16.00 | ok |
| album | 800x600 | tracklist-row#0 | w+16.00 | ok |
| album | 800x600 | tracklist-row#1 | w+16.00 | ok |
| album | 800x600 | tracklist-row#2 | w+16.00 | ok |
| album | 1440x900 | action-bar-row#0 | w+14.96 h-1.04 | ok |
| album | 1440x900 | entity-header#0 | w+16.00 | ok |
| album | 1440x900 | entityTitle#0 | x+4.28 y+3.98 w+10.70 | ok |
| album | 1440x900 | main-view#0 | w+16.00 | ok |
| album | 1440x900 | more-button#0 | x-1.87 h-1.04 | ok |
| album | 1440x900 | play-button#0 | w-1.04 h-1.04 | ok |
| album | 1440x900 | tracklist-row#0 | w+14.96 | ok |
| album | 1440x900 | tracklist-row#1 | w+14.96 | ok |
| album | 1440x900 | tracklist-row#2 | w+14.96 | ok |
| album | 1440x900 | tracklist-row#3 | w+14.96 | ok |
| album | 1440x900 | tracklist-row#4 | w+14.96 | ok |
| album | 1440x900 | tracklist-row#5 | w+14.96 | ok |
| album | 1920x1080 | action-bar-row#0 | y+12.00 w+16.00 | ok |
| album | 1920x1080 | entity-header#0 | w+16.00 h+12.00 | ok |
| album | 1920x1080 | entityTitle#0 | y+12.00 w+16.00 | ok |
| album | 1920x1080 | main-view#0 | w+16.00 | ok |
| album | 1920x1080 | more-button#0 | y+12.00 | ok |
| album | 1920x1080 | play-button#0 | y+12.00 | ok |
| album | 1920x1080 | tracklist-row#0 | y+12.00 w+16.00 | ok |
| album | 1920x1080 | tracklist-row#1 | y+12.00 w+16.00 | ok |
| album | 1920x1080 | tracklist-row#2 | y+12.00 w+16.00 | ok |
| album | 1920x1080 | tracklist-row#3 | y+12.00 w+16.00 | ok |
| album | 1920x1080 | tracklist-row#4 | y+12.00 w+16.00 | ok |
| album | 1920x1080 | tracklist-row#5 | y+12.00 w+16.00 | ok |
| album | 1920x1080 | tracklist-row#6 | y+12.00 w+16.00 | ok |
| album | 1920x1080 | tracklist-row#7 | y+12.00 w+16.00 | ok |
| artist | 800x600 | action-bar-row#0 | w+16.00 | ok |
| artist | 800x600 | entity-header#0 | w+16.00 | ok |
| artist | 800x600 | main-view#0 | w+16.00 | ok |
| artist | 800x600 | more-button#0 | x-1.66 | ok |
| artist | 800x600 | tracklist-row#0 | w+16.00 | ok |
| artist | 800x600 | tracklist-row#1 | w+16.00 | ok |
| artist | 1440x900 | action-bar-row#0 | w+14.96 h-1.04 | ok |
| artist | 1440x900 | entity-header#0 | w+16.00 | ok |
| artist | 1440x900 | main-view#0 | w+16.00 | ok |
| artist | 1440x900 | more-button#0 | x-2.58 h-1.04 | ok |
| artist | 1440x900 | play-button#0 | w-1.04 h-1.04 | ok |
| artist | 1440x900 | tracklist-row#0 | w+14.96 | ok |
| artist | 1440x900 | tracklist-row#1 | w+14.96 | ok |
| artist | 1440x900 | tracklist-row#2 | w+14.96 | ok |
| artist | 1440x900 | tracklist-row#3 | w+14.96 | ok |
| artist | 1440x900 | tracklist-row#4 | w+14.96 | ok |
| artist | 1920x1080 | action-bar-row#0 | w+16.00 | ok |
| artist | 1920x1080 | entity-header#0 | w+16.00 | ok |
| artist | 1920x1080 | main-view#0 | w+16.00 | ok |
| artist | 1920x1080 | more-button#0 | x-1.66 | ok |
| artist | 1920x1080 | tracklist-row#0 | w+722.00 | ok |
| artist | 1920x1080 | tracklist-row#1 | w+722.00 | ok |
| artist | 1920x1080 | tracklist-row#2 | w+722.00 | ok |
| artist | 1920x1080 | tracklist-row#3 | w+722.00 | ok |
| artist | 1920x1080 | tracklist-row#4 | w+722.00 | ok |
