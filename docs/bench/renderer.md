# Direct3D 11 instead of wgpu on Windows

30 December 2026. AMD Ryzen 7 7800X3D, NVIDIA RTX 3090, Windows 11. `vendor/rust-glass` draws through one small
interface, `gpu::Backend`. `gpu/d3d11.rs` fills it on Windows, `gpu/web.rs` (wgpu 30.0.2) on Linux and macOS, and on
Windows when Direct3D 11 cannot be opened. `RUST_GLASS_BACKEND=wgpu` asks for the old way, so that one program can be
measured with both.

Other builds kept the processor 60 to 90 % busy during all of this. Both ways ran in turn, and the one that went first
changed with each run.

## The whole app

Release build with the feature `silent`, without link time optimisation, 1600 × 900, left of every screen. **Signed out:
this is the page to log in**, with a gradient, a logo and three texts. The build is from 30 December 2026. Only how
measurements of the glass are read back has changed since.
[renderer.ps1](renderer.ps1), five fresh processes each, in turn, measured after 8 seconds. Medians, and in brackets
the lowest and the highest.

| | wgpu, DX12 | Direct3D 11 | |
|---|---:|---:|---:|
| Private memory, MiB | 138.1 (134.8 to 197.7) | **69.1** (68.4 to 69.7) | −69.0 |
| Working set, MiB | 113.0 (112.4 to 175.3) | **60.3** (60.0 to 60.6) | −52.7 |
| Committed on the graphics card, MiB | 79.6 (78.2 to 79.6) | **32.5** (32.5 to 32.6) | −47.1 |
| Window shown, ms after the start of the process | 1134 (1050 to 2750) | **376** (359 to 493) | −758 |
| Processor until then and 8 seconds, s | 1.03 (0.98 to 2.25) | **0.39** (0.34 to 0.41) | |
| Threads | 25 | 39 | |

The 197.7 with wgpu is the first start of a new program file. Other first starts had 208 and 192 MiB, and with Direct3D
11 73 and 71. The likely reason is that the driver translates the shaders then and keeps its translator loaded.

Hidden for a minute, shown again, then the miniplayer for six seconds, one run each at the same time:

| Private MiB | Before | Hidden, device released | Shown again | With the miniplayer |
|---|---:|---:|---:|---:|
| wgpu, DX12 | 192 | 76 | 140 | 142 |
| Direct3D 11 | 71 | **12** | 70 | 70 |

The pictures of the window at the start, after it came back and after the miniplayer, and the one of the miniplayer,
are the same byte for byte in both.

Not measured: the app with a signed in account. The account was in use, and the app has no switch for recorded answers.
What a page with covers costs is in the next section and in the lab benchmark.

## The window alone

Medians of five fresh processes each, dev build with `opt-level = 2`. `docs/bench/window-memory.ps1`, on a desktop of
its own. MiB. WS is the working set, GPU what the process committed on the graphics card. The window is empty, shows
two labels and a button, scrolls a list for 360 frames, rests, and hides to the tray. The large window has 64 covers
in its list.

| 1296 × 839 | Stage | Private | WS | Private WS | GPU | Threads |
|---|---|---:|---:|---:|---:|---:|
| wgpu, DX12 | Empty | 131.7 | 102.5 | 59.4 | 73.6 | 22 |
| | Labels | 145.5 | 109.0 | 64.8 | 84.9 | 22 |
| | List | 153.7 | 117.7 | 73.4 | 89.9 | 22 |
| | At rest | 153.7 | 117.7 | 73.4 | 85.4 | 22 |
| | Tray | 91.1 | 76.4 | 50.0 | 0 | 11 |
| Direct3D 11 | Empty | 64.3 | 50.3 | 14.7 | 26.7 | 36 |
| | Labels | 76.1 | 52.1 | 15.5 | 36.7 | 36 |
| | List | 77.4 | 54.9 | 17.3 | 34.7 | 38 |
| | At rest | **68.0** | 54.4 | 16.2 | 27.9 | 37 |
| | Tray | **31.5** | 31.5 | 7.1 | 0 | 11 |

| 2560 × 1440 | Private: labels | list | at rest | tray | WS, list | GPU, list |
|---|---:|---:|---:|---:|---:|---:|
| wgpu, DX12 | 162.3 | 199.7 | 199.7 | 132.7 | 143.8 | 130.6 |
| Direct3D 11 | 90.7 | 95.4 | 69.9 | 32.5 | 57.7 | 71.0 |

The same small window on the graphics unit in the processor, AMD Radeon Graphics, three runs each. The screen hangs on
the other card. **Here it is 50 MiB less at rest and not 60**, and the tray keeps 56 MiB:

| AMD Radeon, 1296 × 839 | Private: labels | list | at rest | tray | WS, list | GPU, list | Processor p50 / p95 / p99, ms |
|---|---:|---:|---:|---:|---:|---:|---:|
| wgpu, DX12 | 145.2 | 158.7 | 158.7 | 84.6 | 138.4 | 98.7 | 0.425 / 0.584 / 0.739 |
| Direct3D 11 | 119.8 | 120.2 | 109.0 | 56.3 | 82.4 | 80.7 | 0.151 / 0.205 / 0.240 |

The threads belong to the driver of the graphics card. `D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS`
leaves 19 of 36, and saves 2 MiB of private memory while the list scrolls. At rest it needs 6 MiB more, and a frame
takes 0.22 ms of the processor instead of 0.13. It stays off.

### Frames

Milliseconds, scrolling with 240 Hz. Processor is the time that the window's thread needs for one frame, picture is the
time from one to the next, graphics is the time on the card.

| | | Processor p50 | p95 | p99 | Picture p50 | p95 | p99 | Graphics p50 | p99 |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 1296 × 839 | wgpu | 0.565 | 0.692 | 0.781 | 4.165 | 4.370 | 4.654 | 0.087 | 0.106 |
| | Direct3D 11 | **0.131** | **0.174** | **0.208** | 4.166 | 4.236 | 4.434 | 0.070 | 0.085 |
| 2560 × 1440 | wgpu | 0.610 | 0.734 | 0.853 | 4.165 | 4.388 | 8.261 | 0.119 | 0.129 |
| | Direct3D 11 | **0.173** | **0.234** | **0.253** | 4.165 | 4.234 | 4.282 | 0.108 | 0.118 |

The whole interface without a window, 2560 × 1440, `gravify-lab`'s `benchmark_fixtures` with made up content, two runs
each in turn. Milliseconds of the processor for one frame to turn what the interface wants into calls of the graphics
library, p50 / p95 / p99 of the better run. The interface itself takes the same in both, 0.8 to 1.2 ms.

| | wgpu | Direct3D 11 |
|---|---|---|
| Home, scrolling | 0.881 / 1.068 / 1.730 | **0.621 / 0.754 / 1.016** |
| Library, scrolling | 0.876 / 1.095 / 1.380 | **0.626 / 0.752 / 0.835** |
| Playlist of 10,000, scrolling | 0.930 / 1.133 / 1.283 | **0.661 / 0.800 / 1.104** |
| Menu open | 0.902 / 1.060 / 1.382 | **0.686 / 0.847 / 1.040** |
| Going to another page | 0.526 / 0.606 / 0.709 | **0.322 / 0.423 / 0.461** |

### First picture and coming back from the tray

First picture of a fresh process, from the start of the test to the end of its first frame, five each: wgpu 942 ms
(907 to 1000), Direct3D 11 **324 ms** (285 to 361).

Hidden and shown again three times, medians of five processes. This continues [window-restore.md](window-restore.md),
where the way back took more than a second and everything the driver kept stayed in the tray.

| | Way back, ms | Private in the tray | Private when shown | GPU in the tray |
|---|---|---|---|---:|
| wgpu | 1217, 977, 938 | 91.0, 98.1, 98.2 | 157.7, 159.9, 161.7 | 0 |
| Direct3D 11 | **201, 229, 241** | **30.8, 46.9, 45.7** | 82.4, 82.8, 83.1 | 0 |

One of the fifteen ways back with Direct3D 11 took 1762 ms.

Because the way back is short, the device now goes 10 seconds after hiding with Direct3D 11. With wgpu it stays 60.

## The same pictures

`both_cards_draw_the_same` in `rust-glass` draws shapes, text, covers with mipmaps, glass and frames that only change
in part, with and without a transparent window, at scale 1 and 1.5. None of the 320,000 values of a frame differs in
any of the 24 frames on the RTX 3090. On the AMD Radeon up to 97 values of a frame are one or two steps off.

`crates/gravify-lab/tests/cards.rs` compares twelve pages, a scrolled list, a menu, the queue and the panel of the song
at scale 1, 1.25 and 2. None of the 60 million values differs. It fails when a value is more than two steps of 255 off,
or more than one in a thousand by more than one. Five pages and the miniplayer are also the same byte for byte as with
a build from before the change. The whole app signed out gives the same bytes too, see above.

The first version of this differed on the AMD Radeon between a window that is drawn in part and one that is drawn in full.
The brightness behind the glass came back a frame later at times, because the driver said that it was still drawing after
it had reported to be done. `what_lies_still_below_a_page_looks_the_same_when_it_is_kept` failed in all six
runs there and passes in all five since.

## The Canvas

The decoder opened a Direct3D 11 device of its own, copied each frame to memory and wgpu copied it back. Now it works
on the device of the window and the frame stays on the card. When that fails it does it the old way. `canvas_window` in
`gravify-video`, generated clip of 360 × 640 at 30 frames per second, 1600 × 900, three runs each in turn, medians:

| | Private before | Private with the clip | One processor core |
|---|---:|---:|---:|
| wgpu, device of its own | 127 | 216 | 24 % |
| Direct3D 11, device of its own | 72 | 128 | 24 % |
| Direct3D 11, shared device | 72 | **108** | **7 %** |

Runs of the last row were 1.8, 6.7 and 13.0 %. Real clips are larger, 720 × 1280, and were not measured.

Hidden while the clip plays, 2 seconds after the device was released, two runs each: 59 and 82 MiB private with a device
of its own, **18 and 19** with the shared one, and nothing on the graphics card in both.

## What wgpu costs in the program

`cargo build --release -p gravify-app --no-default-features` leaves it out of the Windows build entirely. Both without
link time optimisation:

| | Program | Packed with xz |
|---|---:|---:|
| With wgpu | 81.0 MB | 28.7 MB |
| Without | **70.8 MB** | **26.4 MB** |

The app without it draws the same picture and needs the same memory (70.6 MiB private, median of five).

wgpu opens nothing as long as Direct3D 11 works: `D3D12Core.dll` is in none of the processes. It helps only
where Direct3D 11 cannot be opened but Direct3D 12 or Vulkan can. Direct3D 12 asks for the same feature level 11.0, so
that leaves broken drivers. When there is neither, or no wgpu, the processor draws. So it can be left out. It stays in
for now, until the new renderer has been on more than one machine.

## What is left

With the device released the whole app needs 12 MiB signed out. The other 57 of the 69 MiB come and go with the device.
A bare program that opens a Direct3D 11 device and shows an empty window has 61, so most of it is probably the driver's.
Threads, heaps, fonts and caches of the app itself are in the 12, where there is little left to gain. Asking the driver
for fewer threads saves nothing at rest, see above.
