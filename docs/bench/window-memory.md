# Memory of a rust-glass window on Windows

[Updated tray results and adapter comparison](window-restore.md) cover full Windows device
teardown. The sleep measurements below describe the earlier retained-device path.

29 December 2026. Windows x64, Ryzen 7 7800X3D, GeForce RTX 3090, driver 32.0.16.2147,
wgpu 30.0.2. The build before plus the instrumented test, compared with this change.
Release, no incremental compilation, 16 codegen units, no LTO, same cached dependencies.
Each sample is a new unit-test process with a real winit window and a vsynced swap chain
on a separate, never activated CreateDesktopW desktop. No user input, audio, account, engine,
runtime or AccessKit event loop. The test samples after draining the queue.
The tiny scene contains two labels and a button. Window size is 1296 × 839 physical pixels.

## Empty window

Medians across five runs, alternating APIs. All memory columns are MiB. Private is process
private bytes. WS and private WS count resident pages. GPU is the sum of WDDM GPU Process
Memory Total Committed for this PID, including nonlocal allocations. It can overlap CPU
accounting. The last three columns time the subsequent scroll in milliseconds.

| RTX 3090 | Change | Private | WS | Private WS | GPU | p50 | p95 | p99 |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| DX12 | Original | 180.3 | 111.2 | 60.0 | 122.8 | 0.562 | 0.826 | 1.116 |
| DX12 | Small atlases and 1–4 MiB blocks, original heap | 162.8 | 111.0 | 59.6 | 103.3 | 0.620 | 1.263 | 2.079 |
| DX12 | New default | 133.3 | 110.9 | 59.8 | 73.6 | 0.562 | 0.685 | 0.872 |
| DX12 | New with 4–16 MiB blocks | 135.8 | 111.0 | 59.8 | 77.1 | 0.622 | 1.336 | 1.968 |
| DX12 | New with MemoryUsage | 129.9 | 111.0 | 59.9 | 73.1 | 0.577 | 0.932 | 1.946 |
| DX12 | New with latency 2 | 131.0 | 111.1 | 59.9 | 78.1 | 0.612 | 0.870 | 1.258 |
| Vulkan | Original | 211.6 | 153.0 | 91.5 | 128.3 | 0.389 | 0.628 | 1.210 |
| Vulkan | New default | 191.9 | 153.2 | 91.7 | 108.8 | 0.424 | 1.368 | 2.895 |
| Vulkan | New with 4–16 MiB blocks | 195.6 | 153.1 | 91.6 | 112.3 | 0.400 | 0.707 | 1.359 |
| Vulkan | New with MemoryUsage | 189.8 | 153.2 | 91.7 | 108.3 | 0.383 | 0.823 | 1.249 |
| Vulkan | New with latency 2 | 192.5 | 153.2 | 91.7 | 113.2 | 0.441 | 1.197 | 2.431 |

To separate atlas size from allocation policy, an earlier sweep used the original textures,
one million DX12 descriptors and the same scene. The final row per API changes only the
atlas sizes relative to the 1–4 MiB row. Private WS was added for the later sweep.

| RTX 3090 | Allocator and atlases | Private | WS | GPU | Reserved |
|---|---|---:|---:|---:|---:|
| DX12 | 4–16 MiB | 177.8 | 110.9 | 122.8 | 36.0 |
| DX12 | MemoryUsage | 175.9 | 110.7 | 118.8 | 32.0 |
| DX12 | 1–4 MiB | 166.8 | 110.6 | 111.3 | 24.5 |
| DX12 | 1–4 MiB, smaller atlases | 162.8 | 111.0 | 103.3 | 16.5 |
| Vulkan | 4–16 MiB | 211.7 | 153.3 | 128.3 | 36.0 |
| Vulkan | MemoryUsage | 207.8 | 153.2 | 124.3 | 32.0 |
| Vulkan | 1–4 MiB | 197.5 | 152.5 | 116.8 | 24.5 |
| Vulkan | 1–4 MiB, smaller atlases | 192.1 | 153.2 | 108.8 | 16.5 |

## Where it goes

New default, cumulative readings. Used and reserved come from the device allocator report
and exclude swap-chain images and driver-managed memory. The process thread count includes
the test harness, measurement thread and winit. Thread ownership was not traced.

| RTX 3090 | Last operation | Private | WS | Private WS | GPU | Used | Reserved | Threads |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| DX12 | Test process | 2.5 | 10.9 | 1.7 | 0.0 | 0.0 | 0.0 | 7 |
| DX12 | System font database | 2.6 | 12.0 | 1.8 | 0.0 | 0.0 | 0.0 | 7 |
| DX12 | Hidden HWND | 3.1 | 16.7 | 2.3 | 0.0 | 0.0 | 0.0 | 10 |
| DX12 | Instance and surface handle | 4.0 | 19.5 | 2.6 | 0.0 | 0.0 | 0.0 | 10 |
| DX12 | Adapter selection | 74.7 | 60.7 | 23.3 | 19.1 | 0.0 | 0.0 | 19 |
| DX12 | Device and queue | 107.6 | 85.6 | 46.7 | 54.2 | 0.6 | 8.0 | 20 |
| DX12 | Configure swap chain | 108.0 | 86.9 | 47.3 | 63.1 | 0.6 | 8.0 | 20 |
| DX12 | Shader modules, layouts and pipelines | 120.1 | 101.3 | 51.8 | 63.1 | 0.6 | 8.0 | 20 |
| DX12 | Buffers, atlases and bindings | 124.6 | 106.2 | 56.3 | 67.1 | 2.1 | 12.0 | 20 |
| DX12 | First empty present | 133.3 | 110.9 | 59.8 | 73.6 | 6.7 | 16.5 | 22 |
| DX12 | Labels and button | 157.6 | 117.3 | 65.0 | 94.4 | 8.7 | 16.5 | 22 |
| DX12 | Scrolling list | 164.5 | 124.5 | 72.1 | 99.5 | 8.7 | 16.5 | 22 |
| DX12 | Minimize and rest | 164.5 | 124.5 | 72.1 | 95.0 | 2.1 | 12.0 | 22 |
| DX12 | Hide and sleep | 162.9 | 123.5 | 70.9 | 86.2 | 0.6 | 12.0 | 22 |
| DX12 | Drop device and surface | 101.2 | 77.0 | 50.3 | 0.0 | 0.0 | 0.0 | 11 |
| Vulkan | Test process | 2.5 | 10.9 | 1.7 | 0.0 | 0.0 | 0.0 | 7 |
| Vulkan | System font database | 2.7 | 12.0 | 1.9 | 0.0 | 0.0 | 0.0 | 7 |
| Vulkan | Hidden HWND | 3.1 | 16.7 | 2.3 | 0.0 | 0.0 | 0.0 | 10 |
| Vulkan | Instance and surface handle | 36.4 | 59.1 | 21.9 | 0.9 | 0.0 | 0.0 | 14 |
| Vulkan | Adapter selection | 40.4 | 65.7 | 24.4 | 0.9 | 0.0 | 0.0 | 14 |
| Vulkan | Device and queue | 75.0 | 86.7 | 43.1 | 30.1 | 0.5 | 8.0 | 20 |
| Vulkan | Configure swap chain | 160.1 | 137.3 | 80.1 | 90.2 | 0.5 | 8.0 | 31 |
| Vulkan | Shader modules, layouts and pipelines | 174.4 | 144.0 | 84.0 | 96.2 | 0.5 | 8.0 | 31 |
| Vulkan | Buffers, atlases and bindings | 180.5 | 148.6 | 88.3 | 102.2 | 1.1 | 12.0 | 31 |
| Vulkan | First empty present | 191.9 | 153.2 | 91.7 | 108.8 | 5.5 | 16.5 | 33 |
| Vulkan | Labels and button | 193.7 | 156.0 | 93.5 | 109.3 | 7.3 | 16.5 | 33 |
| Vulkan | Scrolling list | 209.6 | 168.0 | 105.4 | 117.5 | 7.3 | 16.5 | 33 |
| Vulkan | Minimize and rest | 209.6 | 168.0 | 105.4 | 113.0 | 1.1 | 12.0 | 33 |
| Vulkan | Hide and sleep | 207.9 | 167.7 | 104.9 | 95.5 | 0.5 | 12.0 | 33 |
| Vulkan | Drop device and surface | 147.4 | 123.0 | 81.4 | 0.1 | 0.0 | 0.0 | 14 |

Keep DX12 first. It has the smaller committed footprint on this adapter.
MemoryUsage saved another 0.5 MiB GPU in the empty DX12 case. The 1–4 MiB manual range
had the lower DX12 scroll p99 and bounds the size of blocks for larger pages.
Vulkan had the opposite timing result. Heavy concurrent CPU load makes small differences
in timing inconclusive. The 60 MiB
private target is missed. Adapter selection alone reaches 74.7 MiB.
The original release probe with labels was 203.8 MiB, compared with
157.6 MiB now. The reported 380–416 MB signed-out debug app has different
build flags and includes other subsystems. These measurements cannot attribute its remainder.
The test deliberately keeps the hardware renderer and compiles the pipelines at startup.
Driver work can also occur on first draw. Pipeline deltas are not just compiler allocations.

* The DX12 HAL sizes the view heap from max_non_sampler_bindings. Reducing the requested
  limit from 1,000,000 to 32,768 saves about 29.6 MiB committed. This is a finite budget for
  all live and in-flight descriptors, including picture bindings. Unbounded image caches
  can exhaust it. The smaller manual block range controls suballocation, not total allocation.
* Latency one asks for two images. The DX12 HAL requests latency plus one buffers, Vulkan
  requests that minimum subject to surface limits. The driver's actual Vulkan image count
  was not exposed by the probe. Latency two costs another 4.4 MiB on DX12.
* Glyphs start at 512² R8 (0.25 MiB) instead of 2048² (4 MiB), growing to 4096².
  The RGBA color atlas starts at one pixel and becomes 1024² (4 MiB) on first use.
  Pictures start with two one-pixel placeholders. No cover sheet is preallocated.
  The padded scene is 1312 × 864 with four bytes per pixel.
* Geometry uses instanced storage buffers, no vertex buffer. Initial capacities are
  2,048 shapes (224 KiB), 128 glass objects (28 KiB), 256 glass shapes (12 KiB)
  and 64 masks (4 KiB). There is no library
  upload ring. Queue writes use wgpu staging. The three 4 KiB readbacks are for probes.
  Drained snapshots do not capture transient upload peaks.
* Rest after 20 seconds minimized drops window-size targets. Tray sleep after four seconds
  drops the renderer and shrinks the chain to 1 × 1 while retaining the device for overlays.
  From the scrolled state DX12 returns 4.5 MiB GPU on rest and 13.3 MiB GPU in total
  on sleep. Private bytes fall by about 1.7 MiB on sleep. The final row is diagnostic teardown.
  The test invokes the release operations directly without waiting for deadlines.
  Apps that issued image IDs without opting into background callbacks keep the images
  on hide. An open player keeps the shared renderer alive.

## Custom fonts and scrolling

Five local SFNT files (1,613,632 bytes in total) decoded outside the checkout.
Registration is sampled before adapter creation. A map can still contribute to resident
memory once pages are touched. Use TextEngine::add_font_file at setup with a stable TTF
or OTF on Windows. Compressed web fonts must be decoded to an application cache first.
The app's Vec-based registration still retains decoded bytes. No proprietary files are included.

| RTX 3090 | Registration | Private | WS | Private WS | GPU |
|---|---|---:|---:|---:|---:|
| DX12 | Vec | 4.2 | 13.5 | 3.4 | 0.0 |
| DX12 | Mapped | 2.6 | 12.0 | 1.8 | 0.0 |
| Vulkan | Vec | 4.2 | 13.5 | 3.4 | 0.0 |
| Vulkan | Mapped | 2.6 | 12.0 | 1.8 | 0.0 |

The scroll probe lays out visible rows from 5,000 entries, two text styles per row.
It warms up for 60 frames then times 300. CPU includes UI, uploads, recording and submit.
Acquisition, present and sampling are outside the interval. The 1440p variant also uses
the mapped fonts and 64 reusable synthetic 40 px covers. This measures CPU cost, without
proving refresh rate or input latency on the interactive desktop. CPU is total processor
utilization. GPU is the busiest engine on the adapter during the scroll, summed across
processes. The machine was busy. The table keeps all runs, including disturbed tails.

| RTX 3090 | Scene | p50 | p95 | p99 | Individual p99 (ms) | CPU % | GPU % |
|---|---|---:|---:|---:|---|---:|---:|
| DX12 | Original 1296 × 839 | 0.562 | 0.826 | 1.116 | 1.06, 1.03, 1.19, 1.82, 1.12 | 93 | 52 |
| DX12 | New 1296 × 839 | 0.562 | 0.685 | 0.872 | 0.68, 0.87, 1.71, 0.78, 2.07 | 92 | 55 |
| DX12 | New 2560 × 1440 with covers | 0.606 | 0.741 | 0.810 | 0.76, 0.81, 1.93, 0.85, 0.70 | 92 | 50 |
| Vulkan | Original 1296 × 839 | 0.389 | 0.628 | 1.210 | 0.97, 1.21, 1.27, 1.72, 0.99 | 93 | 30 |
| Vulkan | New 1296 × 839 | 0.424 | 1.368 | 2.895 | 3.08, 1.32, 3.18, 2.89, 2.37 | 94 | 29 |
| Vulkan | New 2560 × 1440 with covers | 0.490 | 0.819 | 1.919 | 0.60, 2.55, 1.92, 0.75, 2.10 | 88 | 34 |

## Reproduce

Build the release library test executable through the project build queue, then pass the
printed executable path to the sampler in PowerShell 7. Each output CSV must be new.
The default hint name manual selects the production settings. wide restores the old DX12
descriptor count, large restores the old block range, usage selects MemoryUsage and triple
raises frame latency to two. Large as a switch changes the scene independently.

~~~powershell
pwsh -NoProfile -File C:\Projects\gravify-ref\tools\cargo-q.ps1 test --release --manifest-path vendor/rust-glass/Cargo.toml --lib --no-run
./docs/bench/window-memory.ps1 -Exe $exe -Csv "$env:TEMP/glass-window.csv"
./docs/bench/window-memory.ps1 -Exe $exe -Csv "$env:TEMP/glass-fonts.csv" -FontDir $fontDir -Hints manual,copied
./docs/bench/window-memory.ps1 -Exe $exe -Csv "$env:TEMP/glass-list.csv" -FontDir $fontDir -Hints manual -Large
~~~
