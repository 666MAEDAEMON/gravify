# gravify desktop, 29 December 2026

Ryzen 7 7800X3D, GeForce RTX 3090, Windows, DX12. Release builds through
`cargo-q.ps1` with `CARGO_PROFILE_RELEASE_LTO=false` and
`CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16`. CPU times are elapsed times on the
calling thread unless explicitly given as process CPU. Memory units are MiB.

## Whole application

After switching to streaming Canvas textures and row-based
cover resizing, before adjusting the cover upload budget. The lab launcher
placed the 1600 × 900 app offscreen, silent and without activation. One live
run, one play and one Next command. The profile, pictures, input and raw app
output stay outside the checkout. There was no focus change. The ordinary
silent signed-out build reported 188 and 197 MiB private at 4 and 9 seconds.
The instrumentation build reported 186 at both points. Different processes
have different graphics baselines. These are observations, not an A/B saving.

`gravify-app --features memory` enables silent mode, counts live allocation
requests to Rust's system allocator, and prints aggregate checkpoints for
`look` in a lab script. High is the Rust high-water mark since the previous
checkpoint. Private and peak come from Windows process counters. Script time
starts when setup installs the script, later than the launcher's clock.

| Live phase | Private | Peak private | Rust live | Rust high | Covers, base level |
|---|---:|---:|---:|---:|---:|
| Before window | 5.22 | 5.80 | 0.10 | 0.10 | 0 |
| Window and renderer ready | 122.72 | 122.72 | 0.49 | 0.60 | 0 |
| Font files registered | 122.34 | 127.37 | 0.50 | 5.60 | 0 |
| Home, 6 s | 154.20 | 155.82 | 2.93 | 4.67 | 1.55 |
| Playing, 16 s | 293.01 | 389.50 | 28.21 | 124.39 | 3.96 |
| Playing, 22 s | 270.52 | 389.50 | 6.46 | 29.13 | 3.96 |
| Next at 25 s, sample at 26 s | 326.03 | 389.50 | 19.84 | 23.61 | 4.09 |
| 27 s | 392.65 | 392.65 | 88.75 | 89.67 | 4.09 |
| 29 s | 371.43 | 408.93 | 102.50 | 102.57 | 4.09 |
| 31 s | 343.17 | 408.93 | 80.76 | 102.50 | 4.09 |
| 38 s | 307.16 | 408.93 | 41.58 | 96.93 | 4.09 |
| Closing | 286.48 | 408.93 | 18.89 | 41.58 | 4.09 |

- **Window and driver.** The increase to renderer setup was 117.5 MiB live
  and 162.4 MiB signed out. It includes winit, accessibility, the driver and
  device initialization. [The isolated breakdown](window-memory.md) measured
  70.7 MiB for adapter selection and another 32.9 for device creation. Process
  private commit, working set and GPU allocations overlap. Do not add them.
- **GPU.** The scene was 5.66 MiB, the R8 glyph atlas 0.25, the unused sprite
  binding four bytes. Images including mipmaps and video grew from 2.06 on
  Home to 6.49 while playing and 6.67 after Next. Device allocator usage rose
  from 12.31 to 20.06, with 26.25 reserved at the end. This excludes the
  swapchain and driver-managed resources. A request for Canvas was active
  during playback. Its actual decoder backend was not traced.
- **Fonts.** The mapped files totaled 3.49 MiB. Live Rust allocations grew
  by about 10 KiB after registration, with a transient 5.60 MiB Rust peak
  during unpacking. Mapping size does not imply private commit.
- **Pictures.** The runtime caches files on disk, with an index and in-flight
  requests in memory. This run left 1.21 MiB of encoded pictures and clips
  on disk. No decoded bytes were waiting in the UI at any checkpoint.
  Sharing the original encoded vector removes one full input copy. Horizontal
  filter output is now held in a ring of the rows a vertical filter can reach.
  For 640 to 300 RGB this bounds scratch at 15 × 300 × 3 floats (53 KiB),
  down from 640 × 300 × 3 (2.20 MiB) per worker, with two decode slots.
- **State and audio.** Releasing the page store at shutdown freed 271,711
  requested bytes. Shared state still owned elsewhere is excluded. Dropping
  the engine immediately released 6,945 more, which does not count detached
  workers or earlier transients. The decoded audio ring holds two seconds,
  about 0.67 MiB for stereo 44.1 kHz float samples per ring. The song cache
  held 48.36 MiB on disk. Neither disk size is a RAM measurement.
- **Unresolved peak.** Live Rust bytes rose by 96 MiB between the 22 and
  29 second checkpoints, with only a 0.18 MiB change in image textures.
  The spike coincides with track loading. These counters cannot distinguish
  audio download and prefetch buffers from other Rust allocations or isolate
  the native decoder. Allocation stacks on a controlled replay would answer
  that question. The single live trace does not establish a reduction of
  the original 266 MiB peak.

Run with the approved `lab-app.ps1` launcher only. Pass the absolute release
executable via `-Exe`, a fresh `-Name`, a local script via `-Script` and
`-At @(10,22,28,34,40,47)`. For the baseline pass `-SignedOut`. Do not
publish script arguments, profiles, pictures or application logs.
