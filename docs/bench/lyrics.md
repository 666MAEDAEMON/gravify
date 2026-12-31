# Our lyrics, 30 December 2026

Same computer and build flags as [desktop.md](desktop.md). `gravify-lab --lyrics-frames` plays four
seconds of invented lyrics at 2560 × 1440, a line every two seconds, in steps of 1/240 s. The bench draws a frame at
every step. The app draws 30 a second while only the light moves, and none while the song is paused and nothing moves.

"Own" is the interface and the encoding, which is what this code decides. "Whole" adds the wait for the graphics card.
Other builds ran on the computer the whole time, and other programs kept the graphics card between 10 and 98 % busy.
Each cell has the quietest run, with the card 10 % busy when it began, and in brackets the lowest and the highest of all
runs: 12, and 17 for the last two rows. In ms. One frame at 240 Hz is 4.17 ms.

| Case | Own, median | Own, p95 | Whole, median | Whole, p95 |
| --- | --- | --- | --- | --- |
| Classic, the page before | 0.63 (0.59–0.72) | 0.81 (0.72–1.85) | 0.77 (0.77–1.93) | 1.21 (1.21–4.71) |
| Ours, light stands still | 1.01 (1.00–1.18) | 1.24 (1.21–2.82) | 1.26 (1.21–2.64) | 2.00 (1.78–5.11) |
| Ours, only the cover and the light | 0.85 (0.85–1.10) | 0.99 (0.99–3.33) | 1.52 (1.52–3.94) | 3.47 (3.32–9.19) |
| Ours, light moves | 1.01 (1.01–1.40) | 1.31 (1.27–3.64) | 1.72 (1.72–3.74) | 3.84 (3.11–10.64) |
| Ours, words light up | 1.01 (1.01–1.14) | 1.29 (1.22–3.12) | 1.73 (1.73–4.85) | 3.65 (3.65–9.09) |
| Opening and closing | 1.50 (1.39–1.78) | 2.16 (1.95–4.19) | 2.64 (2.27–5.86) | 6.23 (4.01–12.39) |

For comparison one run of `gravify-lab --frames` under load:

| Case | Own, median | Own, p95 | Whole, median | Whole, p95 |
| --- | --- | --- | --- | --- |
| Home | 1.16 | 1.59 | 2.38 | 4.90 |
| Playlist | 1.36 | 1.98 | 1.98 | 4.40 |

The new place costs about 0.4 ms more of its own than Classic and a little less than Home. In the quietest run 95 % of
its frames stay below one frame at 240 Hz. Under load most runs do not, those of Home and Classic neither. While it
opens or closes the page below is drawn too: there the median is below the limit and p95 is not, except in one run.
The run with a card that was nearly idle is at the end.

Five more runs the same day, without builds, with the card 47 to 68 % busy from other programs in the
three runs where it was read. Lowest and highest run, in ms:

| Case | Own, median | Own, p99 | Whole, median | Whole over 4.17 ms |
| --- | --- | --- | --- | --- |
| Classic, the page before | 0.45–0.59 | 0.64–0.93 | 0.56–0.91 | 0–5 % |
| Ours, light stands still | 0.72–1.07 | 1.19–1.42 | 0.87–1.77 | 0–1.5 % |
| Ours, only the cover and the light | 0.63–0.95 | 0.92–1.31 | 1.27–3.81 | 0–46 % |
| Ours, light moves | 0.76–1.11 | 1.25–2.17 | 1.43–2.77 | 0–14 % |
| Ours, words light up | 0.74–1.11 | 1.12–1.51 | 1.40–3.17 | 0–11 % |
| Opening and closing | 1.22–1.35 | 2.07–2.42 | 1.72–2.82 | 0.2–19 % |

One run with the card nearly idle (8 to 17 % busy around it), in ms:

| Case | Own, median | Own, p99 | Whole, median | Whole, p95 | Whole over 4.17 ms |
| --- | --- | --- | --- | --- | --- |
| Classic, the page before | 0.44 | 0.63 | 0.56 | 0.93 | 0 |
| Ours, light stands still | 0.71 | 1.04 | 0.84 | 1.30 | 0 |
| Ours, only the cover and the light | 0.66 | 1.07 | 1.32 | 2.04 | 0 |
| Ours, light moves | 0.77 | 1.30 | 1.45 | 2.17 | 0 |
| Ours, words light up | 1.07 | 1.36 | 1.74 | 3.17 | 0.1 % |
| Opening and closing | 1.30 | 2.20 | 1.97 | 3.61 | 3.9 % |

The first light had three layers, and encoding a frame took 1.04 ms at the median. With two it takes 0.87.

## Memory

Private memory of the bench at its peak, two runs each: Classic 208 and 212 MiB, ours with a still light 216 and 216,
with a moving light 218 and 220, with words 218 and 221. The new place takes about 10 MiB more.
