# The line, the handle and the light of the theme gravify

30 December 2026, before and after the change. 2560x1440, NVIDIA RTX 3090, times in ms. "Own" is the interface and the encoding,
"whole" adds the wait for the graphics card. Each cell has the lowest and the highest of the runs, old and new in turns.
Other builds ran on the PC at the same time and kept the processor busy, so the times over 4.17 ms (240 Hz) say as much
about them as about us.

## The theme gravify while a song plays

`gravify-lab --look-frames`, three runs each. Before is the same benchmark on the old code.

| | Own, median | Own, p99 | Whole, median | Whole over 4.17 ms | Graphics card, median |
| --- | --- | --- | --- | --- | --- |
| Home, a song plays | 0.83 to 1.17 → 1.02 to 1.49 | 1.27 to 2.32 → 1.45 to 3.64 | 1.12 to 1.53 → 1.38 to 2.44 | 0.1 to 1.7 → 0.2 to 6.7 % | 0.03 → 0.03 |
| The same at the wheel | 0.98 to 1.23 → 1.27 to 1.42 | 1.36 to 3.41 → 1.58 to 2.92 | 1.68 to 2.44 → 1.84 to 2.37 | 2.1 to 15.2 → 1.0 to 4.4 % | 0.41 → 0.33 |
| Another song every second | 1.11 to 1.19 → 1.33 to 1.46 | 1.31 to 2.84 → 1.79 to 2.86 | 1.34 to 1.67 → 2.12 to 2.19 | 0.1 to 4.4 → 6.7 to 8.7 % | 0.03 → 0.50 |
| The large view | 0.79 to 0.81 → 0.87 to 0.91 | 0.96 to 2.13 → 1.09 to 3.67 | 0.95 to 1.41 → 1.05 to 1.33 | 0 to 1.9 → 0 to 1.7 % | 0.03 → 0.03 |

The line, the eye and the light cost up to 0.3 ms of our own time per frame. While the light changes, for 700 ms after
another song begins, the whole window is drawn anew. That is the 0.5 ms of the graphics card. The light is a texture of
160x100, there is none of the size of the window.

## Fewer and smaller steps of the light

The same benchmark, five runs each in turns, after both parts of the look came together. Lowest, middle and highest of
the runs. The Grave that nods, the trail and the light are all on the page: the playing list is a shortcut on Home and a
row of the library. "Merged" draws the light in every frame, "steps" 60 times per second, and "steps, lower part" also
leaves out the upper 55 % of the window, where the ground has one color.

| | | Own, median | Whole, median | Whole over 4.17 ms | Graphics card, median | Graphics card, mean |
| --- | --- | --- | --- | --- | --- | --- |
| Home, a song plays | merged | 1.24, 1.28, 1.29 | 1.41, 1.47, 1.57 | 0, 0.1, 2.0 % | 0.03 | 0.03 |
| | steps | 0.95, 1.31, 1.34 | 1.29, 1.54, 1.73 | 0, 0.3, 3.4 % | 0.03 | 0.03 |
| | steps, lower part | 1.18, 1.30, 1.31 | 1.34, 1.50, 1.92 | 0, 0.2, 0.5 % | 0.03 | 0.03 |
| The same at the wheel | merged | 1.30, 1.34, 1.38 | 1.80, 1.89, 3.02 | 0.2, 4.0, 11.7 % | 0.34 | 0.30 |
| | steps | 1.28, 1.31, 1.40 | 1.81, 1.85, 2.12 | 0.2, 1.0, 2.5 % | 0.34 | 0.30 |
| | steps, lower part | 1.27, 1.30, 1.33 | 1.83, 1.90, 2.09 | 0, 2.2, 3.8 % | 0.40 | 0.37 |
| Another song every second | merged | 1.37, 1.41, 1.52 | 2.02, 2.19, 2.61 | 1.0, 11.1, 12.8 % | 0.50 | 0.36 |
| | steps | 1.35, 1.40, 1.48 | 1.62, 1.74, 1.91 | 0.1, 2.8, 3.4 % | 0.03 | 0.15 |
| | steps, lower part | 1.29, 1.33, 1.38 | 1.51, 1.57, 1.66 | 0.1, 0.4, 1.3 % | 0.04 | 0.11 |
| The large view | merged | 0.86, 0.87, 0.88 | 1.00, 1.04, 1.18 | 0, 0.2, 0.5 % | 0.03 | 0.03 |
| | steps | 0.86, 0.88, 0.90 | 1.05, 1.08, 1.17 | 0, 0, 0.4 % | 0.03 | 0.03 |
| | steps, lower part | 0.88, 0.89, 0.91 | 1.07, 1.14, 1.42 | 0, 0, 0.1 % | 0.03 | 0.03 |

Both stay. While songs change, the whole time is 0.6 ms lower and the graphics card has less than a third of the work.
The price is 0.06 ms of the graphics card at the wheel on Home. The processor was at 45 to 100 % through other builds.

A paused window draws no frame, and one without the focus draws the player bar only, once a second. Before that was repaired
it was 3 to 4 times per second with a song of three minutes and a line of 600 points, not 8 to 9 as was written here
(`a_window_that_nobody_uses_draws_nothing_for_the_look`). A hidden or minimized window is not part of this benchmark.

## Grave moves

The same benchmark, before and after, thirteen runs each in turns, none left out. The two new rows
press play or pause every 240 frames: "pressed" is the 90 frames after it, "between" the rest until the next press.
Lowest and middle of the runs. The last column is the middle of the thirteen differences between neighboring runs.

| | Own, median, lowest | Own, median, middle | Whole, median, middle | Graphics card, median | Own, by pairs |
| --- | --- | --- | --- | --- | --- |
| Home, a song plays | 0.99 → 1.05 | 1.38 → 1.33 | 1.91 → 1.81 | 0.03 → 0.03 | -0.03 |
| The same at the wheel | 0.99 → 1.22 | 1.36 → 1.45 | 2.55 → 2.80 | 0.39 → 0.39 | +0.04 |
| Another song every second | 1.00 → 1.03 | 1.37 → 1.46 | 2.06 → 2.12 | 0.03 → 0.04 | 0.00 |
| Pressed | 0.96 → 1.00 | 1.34 → 1.40 | 1.77 → 1.82 | 0.04 → 0.04 | +0.04 |
| Between | 0.92 → 0.96 | 1.27 → 1.33 | 1.66 → 1.75 | 0.03 → 0.03 | +0.05 |
| The large view | 0.65 → 0.67 | 0.89 → 0.95 | 1.23 → 1.63 | 0.03 → 0.03 | +0.02 |

He may cost up to 0.05 ms per frame. The runs of one build differ by more than that, and in 5 to 7 of the 13 pairs the new
one was faster. "Between", where he stands still, differs as much as "pressed", so the movement itself does not stand out.
The 1.63 of the large view comes from the disturbed runs: there the new one was faster in 7 of 13 pairs, by 0.02 ms in the
middle.
Other builds had the processor at 51 to 100 %, and in some runs every frame took more than 4.17 ms, before and after. The
frames over that limit therefore say nothing here. A run on a quiet PC is still to be done.

The benchmark draws every frame, asked for or not. How many the window asks for, at 60 per second, is in two tests
(`the_window_rests_after_he_moved`, `a_blink_costs_its_own_frames_and_none_between`). After pause it is 31 frames on a
page with the small Grave, the last after 1.2 s, and 19 in the large view, the last after 0.3 s. Then the window rests. A
blink is 13 frames, and the seconds around it have the 2 to 3 of the time and the handle.

## The line of the whole song and the large Grave

The same benchmark, before and after, nine runs each in turns, none left out. Release builds without
link time optimization, both alike. The middle of the runs. The last column is the middle of the nine differences between
neighboring runs.

| | Own, median | Own, p99 | Whole, median | Whole over 4.17 ms | Graphics card, median | Own, by pairs |
| --- | --- | --- | --- | --- | --- | --- |
| Home, a song plays | 0.99 → 1.00 | 1.44 → 1.55 | 1.14 → 1.25 | 0.4 → 0 % | 0.03 → 0.03 | +0.05 |
| The same at the wheel | 1.29 → 1.35 | 1.89 → 1.85 | 1.85 → 1.91 | 5.0 → 5.4 % | 0.39 → 0.39 | +0.05 |
| Another song every second | 1.32 → 1.33 | 1.99 → 1.93 | 1.59 → 1.56 | 1.9 → 1.9 % | 0.04 → 0.04 | +0.01 |
| Pressed | 1.31 → 1.32 | 1.82 → 1.85 | 1.53 → 1.55 | 0.9 → 1.7 % | 0.04 → 0.05 | +0.01 |
| Between | 1.23 → 1.27 | 1.76 → 1.86 | 1.43 → 1.48 | 0.7 → 1.3 % | 0.03 → 0.04 | +0.03 |
| The large view | 0.89 → 0.90 | 1.23 → 1.28 | 1.05 → 1.08 | 0.1 → 0.1 % | 0.03 → 0.04 | +0.01 |

Up to 0.05 ms per frame. Other builds ran at the same time. The song of the benchmark has no loudness, so the large Grave
keeps his slow rhythm there. What he costs is above all the frames he asks for: about 42 in a second on a screen of 60 Hz
while a song plays here and the window has the focus, where 4 were enough before, and none more without the focus
(`the_dancer_asks_for_no_more_than_he_needs`).

## The theme Original

`gravify-lab --frames`, three runs each in turns, none left out. Nothing of the above is on there.

| | Own, median | Whole, median | Whole over 4.17 ms | Graphics card, median |
| --- | --- | --- | --- | --- |
| Home at the wheel | 0.89 to 1.20 → 1.21 to 1.29 | 1.42 to 1.88 → 1.76 to 2.12 | 1.0 to 11.0 → 0.2 to 9.2 % | 0.34 to 0.35 → 0.35 to 0.39 |
| Library at the wheel | 1.16 to 1.17 → 1.18 to 1.19 | 1.50 to 1.65 → 1.46 to 1.64 | 1.9 to 10.6 → 0.2 to 0.6 % | 0.06 → 0.05 to 0.06 |
| Playlist at the wheel | 1.34 to 1.48 → 1.37 to 1.44 | 1.81 to 2.01 → 1.79 to 2.24 | 1.0 to 16.0 → 0.2 to 9.6 % | 0.23 → 0.22 to 0.25 |
| The pointer over rows | 1.26 to 1.29 → 1.25 to 1.31 | 1.53 to 1.62 → 1.51 to 1.58 | 0.4 to 5.6 → 0 to 1.2 % | 0.10 to 0.11 → 0.10 to 0.11 |
| A page opens from a card | 1.62 to 1.81 → 1.68 to 1.75 | 2.65 to 3.05 → 2.73 to 3.06 | 10.1 to 23.6 → 11.4 to 25.2 % | 0.81 to 0.82 → 0.82 to 0.83 |
| A page opens from a row | 1.57 to 1.68 → 1.61 to 1.67 | 2.64 to 2.75 → 2.71 to 2.76 | 7.4 to 21.7 → 1.8 to 19.5 % | 0.85 to 0.86 → 0.86 to 0.95 |
| Pages that change every 12 ms | 2.03 to 2.24 → 2.11 to 2.22 | 2.98 to 3.31 → 3.05 to 3.54 | 11.7 to 19.2 → 18.3 to 31.7 % | 0.83 to 0.84 → 0.84 |

The medians of old and new overlap, but for our own time at the wheel on Home and in the library: there the middle one
of the three runs is 0.06 and 0.01 ms higher. The processor was at 86 to 100 % when five of the six runs began, so the
frames over 4.17 ms do not settle anything. The highest share of the last row, 31.7 %, comes from the first new run, and
the other two have 18.3 and 20.8 %. An earlier set of runs, disturbed even more, had 3.1 to 3.6 → 4.0 to 4.4 ms in that
row, which these runs did not repeat. A run on a quiet PC is still to be done.

After both parts of the look were in, the build without them and the whole look ran six times each in turns. The graphics
card needs the same in every row. The middle of our own time is 1.10 → 1.14 ms on Home at the wheel, 1.15 → 1.15 in the
library, 1.34 → 1.35 in a playlist, 1.27 → 1.28 over rows, 1.77 → 1.70 for a page from a card, 1.64 → 1.61 for one from a
row, and 2.15 → 2.08 while pages change every 12 ms. The runs of old and new overlap in every row.
