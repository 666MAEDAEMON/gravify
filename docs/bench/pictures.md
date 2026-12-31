# Pictures: how long the eye waits

30 December 2026, before and after. AMD Ryzen 7 7800X3D, NVIDIA RTX 3090, window of 1800 × 1125 pixels,
120 frames a second. The real runtime, interface and renderer, without a window, and a server on the same PC that
answers after 35 ms (64 px), 55 ms (300 px) and 75 ms (640 px). Nothing goes to Spotify, so the times do not say how
fast its servers are.

`CARGO_PROFILE_DEV_OPT_LEVEL=2 cargo test -p gravify-lab --test pictures_bench -- --ignored --nocapture`, about a minute.
Before and after ran in turns, five times each, and the table has the medians. Before drew with wgpu, after draws with
Direct3D 11. Other builds kept the PC at 90 % load, which shows in the longest frames of both: they go up to 180 ms in
single runs. Whether uploads stay below 4.1 ms on a quiet PC is not shown here.

| Scale | What | Sharp at once | Wait p50 / p95 / longest, ms | Worst frame, ms | Requests |
|---|---|---:|---:|---:|---:|
| 1.25 | home, cold | 0 of 28 → 0 of 28 | 149 / 221 / 230 → 123 / 184 / 184 | 54.4 → 14.9 | 40 → 44 |
| 1.25 | home, cold, scrolled | 46 of 46 → 46 of 46 | 0 / 0 / 0 → 0 / 0 / 0 | 3.9 → 4.3 | 6 → 233 |
| 1.25 | library, cold | 0 of 28 → 0 of 28 | 125 / 194 / 196 → 124 / 185 / 186 | 11.4 → 12.3 | 40 → 44 |
| 1.25 | library, cold, scrolled | 28 of 102 → 94 of 100 | 44 / 53 / 61 → 0 / 9 / 51 | 4.7 → 9.2 | 74 → 177 |
| 1.25 | list of 2000, cold | 0 of 18 → 0 of 18 | 63 / 97 / 97 → 62 / 99 / 99 | 22.7 → 20.9 | 18 → 32 |
| 1.25 | list of 2000, cold, scrolled | 18 of 147 → 144 of 144 | 44 / 53 / 61 → 0 / 0 / 0 | 4.4 → 15.4 | 129 → 265 |
| 1.25 | home, warm | 0 of 28 → 0 of 28 | 31 / 83 / 92 → 33 / 84 / 92 | 11.7 → 13.9 | 0 → 0 |
| 1.25 | home, warm, scrolled | 46 of 46 → 46 of 46 | 0 / 0 / 0 → 0 / 0 / 0 | 3.3 → 6.0 | 0 → 82 |
| 1.25 | library, warm | 0 of 28 → 0 of 28 | 30 / 82 / 90 → 33 / 85 / 92 | 11.6 → 12.8 | 0 → 0 |
| 1.25 | library, warm, scrolled | 28 of 101 → 97 of 102 | 9 / 11 / 19 → 0 / 0 / 10 | 18.7 → 4.8 | 0 → 45 |
| 1.25 | list of 2000, warm | 0 of 18 → 0 of 18 | 12 / 22 / 22 → 12 / 23 / 23 | 12.8 → 12.8 | 0 → 0 |
| 1.25 | list of 2000, warm, scrolled | 18 of 145 → 147 of 147 | 9 / 11 / 20 → 0 / 0 / 0 | 5.6 → 3.8 | 0 → 58 |
| 1.5 | home, cold | 0 of 17 → 0 of 17 | 92 / 197 / 197 → 92 / 159 / 159 | 12.2 → 11.1 | 27 → 32 |
| 1.5 | home, cold, scrolled | 37 of 37 → 35 of 37 | 0 / 0 / 0 → 0 / 8 / 17 | 4.0 → 4.3 | 10 → 126 |
| 1.5 | library, cold | 0 of 17 → 0 of 17 | 92 / 203 / 203 → 88 / 168 / 168 | 10.5 → 10.5 | 27 → 32 |
| 1.5 | library, cold, scrolled | 17 of 92 → 83 of 90 | 69 / 78 / 80 → 0 / 16 / 76 | 4.1 → 4.9 | 75 → 168 |
| 1.5 | list of 2000, cold | 0 of 13 → 0 of 13 | 71 / 98 / 98 → 70 / 98 / 98 | 11.4 → 11.8 | 13 → 29 |
| 1.5 | list of 2000, cold, scrolled | 13 of 140 → 139 of 139 | 50 / 54 / 82 → 0 / 0 / 0 | 4.2 → 17.4 | 127 → 239 |
| 1.5 | home, warm | 0 of 17 → 0 of 17 | 21 / 90 / 90 → 21 / 90 / 90 | 10.7 → 11.1 | 0 → 0 |
| 1.5 | home, warm, scrolled | 35 of 37 → 35 of 37 | 0 / 70 / 77 → 0 / 8 / 18 | 6.8 → 5.5 | 0 → 46 |
| 1.5 | library, warm | 0 of 17 → 0 of 17 | 21 / 93 / 93 → 22 / 97 / 97 | 10.3 → 10.7 | 0 → 0 |
| 1.5 | library, warm, scrolled | 17 of 92 → 84 of 92 | 9 / 12 / 69 → 0 / 7 / 10 | 6.2 → 6.5 | 0 → 40 |
| 1.5 | list of 2000, warm | 0 of 13 → 0 of 13 | 19 / 28 / 28 → 11 / 20 / 20 | 10.4 → 12.2 | 0 → 0 |
| 1.5 | list of 2000, warm, scrolled | 13 of 140 → 142 of 142 | 9 / 12 / 19 → 0 / 0 / 0 | 9.3 → 8.0 | 0 → 50 |
| 1.25 | home, at rest | 0 of 28 → 0 of 28 | 114 / 177 / 191 → 117 / 186 / 186 | 9.5 → 10.8 | 40 → 110 |
| 1.25 | 50 pages, 60 ms each | 10 of 19 → 10 of 68 | 0 / 71 / 72 → 8 / 49 / 76 | 9.9 → 10.6 | 28 → 275 |
| 1.25 | 20 pages, 500 ms each | 10 of 170 → 10 of 170 | 52 / 71 / 80 → 52 / 78 / 85 | 30.1 → 34.0 | 160 → 500 |

"Cold" is an empty disk, "warm" a second start. The first rows of each count from the moment the page appears, so nothing
can be sharp at once there. Home scrolled had no waits at 1.25 before either: the gain is in the library and in long
lists. Of the 50 pages that were left after 60 ms, 49 pictures were still blurred or empty before and none are now.

| Private memory, MiB | Before | After |
|---|---:|---:|
| Home at rest | 195 | 203 |
| After 70 pages | 220 | 216 |

The lab keeps the graphics device when the window goes, so it says nothing about the memory in the tray. All decoded
pictures and their textures are given back there.

## What makes the difference

- **Asked for before it is seen.** One view and a quarter ahead in the direction of scrolling, more when it goes fast.
  At most 6 MiB of it is on the way at once, and the next is asked for when something has arrived. The next shelves
  come first, then the ends of shelves and the library.
- **On the disk before it is asked for.** The pictures of Home, of the library and of pages that were fetched in advance
  are downloaded once, four at a time, and only while nothing else waits. That is where most of the additional requests
  come from. A page that was opened asks only for what is close to the view, and one that was left for nothing more.
- **What is seen goes first.** What nobody sees yet gets at most two thirds of the places for downloads, and stands
  behind what is on the screen in every line: looking on the disk, downloading, decoding, going to the graphics card.
- **Small covers have textures of their own.** A shared texture for 64 of them was tried. It saved 5 to 9 MiB per 256
  covers with wgpu, but blurred their edges by half a pixel and did not fit at scale 1.5. A cover of 60 px takes 64 KiB
  on the card and is counted so. Above 24 MiB the oldest are dropped, but nothing that is on the screen or close to it.
- **Small stand-ins only for pictures above 320 px.** For cards they took the place of the sharp ones on the line and
  made these about 30 ms later.

## When a server stalls or cuts

31 December 2026. `cargo run --release -p gravify-runtime --example wh_stalled_pictures [normal|stall|cut|all|down|bad|back|
ahead|thin|gone]`, made-up servers on the same PC, covers of 300 px and 50 ms per answer unless the row says otherwise.

| What | Before | After |
|---|---:|---:|
| 12 covers stalled on one server, one cover from another | 19.8 s | 0.1 s |
| 5 of 28 downloads cut in the middle | 5 stay empty | all there after 1.3 s |
| The only server is silent for 5 s, 28 covers | 12 stay empty, the rest after 20.2 s | all there after 11.3 s |
| It closes every connection for 5 s, 28 covers | 28 stay empty | all there after 7.3 s |
| 14 covers of 640 px at 0.1 Mbit/s, 300 ms per answer | 14 stay empty | all there after 72 s |
| One cover, and the server closes every connection or is silent for 5 s | stays empty | there after 7.1 and 11.1 s |
| 40 covers stalled on each of two servers, one cover from a third | not within 25 s | 0.1 s |
| 200 covers from one server, 35 and 300 ms per answer | 0.70 and 5.48 s | 0.70 and 5.48 s |

- **Twelve places for each server and four more for others.** The place at the server is counted before a download starts,
  so nothing waits in line for a silent server and keeps the others out. When all sixteen are taken, a server with fewer
  than four still gets some, up to 24 in total: three servers can be silent, and a fourth still delivers.
- **Silence is measured for the server, not for one download.** On a thin line twelve covers take turns, and each of them
  hears nothing for longer than 10 s while the line is busy. One that hangs while later ones come to their end is given
  up after 30 s.
- **The pause belongs to the server.** After it was lost, one download at a time tries it, after 1, 2, 4 up to 64 s.
  Requests in six minutes to a server that is gone: 9 or 10 for a page of one cover, 10 or 11 for two, 20 or 21 for 28
  and for 200. After five minutes they end.
- **A try of a lost server does not count against the cover**, unless the server began to answer. Otherwise a page with
  one or two covers used up its three tries long before the server was back.
- **Who opens a page does not wait for the long pause.** What nobody had asked for at the last try may try the server
  after 1 to 4 s, also while another try hangs. One file that never comes therefore holds up a new page for 1 s
  at most when it is always cut and for 4 s when it is never answered, and not for 8 to 12 s. On a dead line each new page costs one or two requests, at most one every 4 s in the long run.
- **When the program notices that the connection is back**, downloads that hear nothing for 1 s leave the old one and go
  back into the line. Those that still get something go on.
- **After silence comes a new connection.** With HTTP/2 all covers of a server share one, and a second try on a dead one
  would wait for nothing again.
