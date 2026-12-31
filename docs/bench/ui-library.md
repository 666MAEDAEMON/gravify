# UI Library Benchmark Raw Data

## Machine & Environment

- **Date:** 2026-12-29
- **OS:** Microsoft Windows 11 Pro (`10.0.26200`, Build `26200`)
- **CPU:** AMD Ryzen 7 7800X3D 8-Core Processor (8C / 16T)
- **System RAM:** 31.1 GiB
- **GPU (benchmarked):** NVIDIA GeForce RTX 3090 (24 GiB VRAM, NVIDIA driver `621.47` / WDDM `32.0.16.2147`)
- **Secondary iGPU (avoided):** AMD Radeon(TM) Graphics (integrated)
- **Toolchain:** `rustc 1.98.0 (88d9e12ae 2026-08-18)`, `cargo 1.98.0`, `[profile.release] lto = "thin", codegen-units = 1`, `CARGO_INCREMENTAL=0`

## Scene & Measurement Methodology

- **Render path:** **Offscreen GPU render target** (`2560x1440` physical pixels, scale `1.0`, RGBA8/BGRA8 texture) with zero visible or focused windows created on the desktop and zero audio output.
  - **Difference vs. presented window:** Offscreen rendering excludes DXGI Flip/DirectComposition swapchain presentation and display vsync wait. Swapchain backbuffers (2-3 buffers at `2560x1440x4`) add ~28-42 MiB of VRAM in a live window; vsync pacing caps frame interval to monitor refresh (`4.17 ms` at 240 Hz).
- **Scene (identical across candidates):**
  - `2560x1440` dark canvas (`#000000`)
  - Left rounded clipped sidebar panel (`280x1424`, radius `8 px`, `#121212`) with heading + 12 playlist rows
  - Right rounded clipped main panel (`2256x1424`, radius `8 px`, `#121212`)
  - `220 px` vertical gradient header (`#5038A0` -> `#121212`) with `64 px` translucent top bar (`rust-glass` additionally applies a live `12 px` GPU Gaussian backdrop blur pass; `iced` has no backdrop blur shader)
  - **5,000-row virtualized track list** (`56 px` row height, ~22 visible rows per frame), each row showing index, a `40x40` RGBA cover texture (cycled from a 128-cover pool), two text styles (`15 px` Bold title + `13 px` Regular artist/album subtitle), duration, and a moving hover highlight (`rgba(255,255,255,0.10)`, radius `4 px`)
  - Floating open context menu (`224x252`, radius `4 px`, `#282828`, `16 px` soft drop shadow, 7 items, item 2 hovered)
- **Fonts:** Loaded at runtime from `%LOCALAPPDATA%\GravifyLab\decomp\xpui\fonts\SpotifyMixUI-Regular.woff2` and `SpotifyMixUI-Bold.woff2`, decoded in memory with `wuff 0.2` (resolved family: `"Spotify Mix UI"`). Never embedded or committed.
- **Per-run protocol:** Fresh process per repetition -> measure cold start (process entry to first completed GPU frame) -> 10 warmup scroll frames -> 300 measured scroll frames advancing `48 px/frame` and moving hover highlight -> settle -> query process **Private Bytes** (`K32GetProcessMemoryInfo::PrivateUsage`), **Private Working Set** (`K32QueryWorkingSet`, counting non-shared 4 KiB pages), and per-process RTX 3090 local **VRAM** (`IDXGIAdapter3::QueryVideoMemoryInfo`, `DXGI_MEMORY_SEGMENT_GROUP_LOCAL`) -> 2.0 s idle sleep measuring CPU via `GetProcessTimes`.
- **Host load & interleaving:** The host machine ran concurrent workloads from my other projects (`97-100%` CPU, `15-99%` GPU across the test window). To prevent drift bias, all runnable candidates (`rust-glass` DX12, `rust-glass` Vulkan, `iced` Vulkan) were run **interleaved** across **13 full rounds** (39 total runs, 11,700 measured scrolling frames). Every run records pre/post CPU and GPU utilization.

## Candidate Build Status & Binary Sizes

| Candidate | Version / Path | Adapter Used | Release `.exe` Size | Build Status |
| --- | --- | --- | --- | --- |
| `rust-glass` | `vendor/rust-glass` (`0.4.0`, wgpu `30`) | `NVIDIA GeForce RTX 3090 (Dx12)` and `(Vulkan)` | `9.52 MiB` (`9,981,560 B`) | Built & measured (13 rounds each) |
| `iced` | `0.14.0` (`iced_wgpu`, wgpu `27`) | `NVIDIA GeForce RTX 3090 (Vulkan)` | `9.88 MiB` (`10,362,330 B`) | Built & measured (13 rounds) |
| `gpui` | `0.3.0` + `gpui_platform 0.3.0` + `gpui_renderer_wgpu 0.3.0` | N/A | N/A | **Failed to compile on stable Rust 1.98.0** |

### GPUI Exact Build Failure

Toolchain installed on host: `stable-x86_64-pc-windows-gnu` (`1.98.0`), `stable-x86_64-pc-windows-msvc`, `1.98.1-x86_64-pc-windows-msvc` (no nightly). Dependency graph resolved **638 crates** (vs. 369 for `rust-glass` and 320 for `iced`). Compilation failed inside `gpui 0.3.0`:

```text
error[E0658]: use of unstable library feature `drop_guard`
 --> gpui-0.3.0\src\app.rs:9:17
  |
9 |     mem::{self, DropGuard},
  |                 ^^^^^^^^^
  = note: see issue #144426 <https://github.com/rust-lang/rust/issues/144426> for more information

error[E0658]: use of unstable library feature `drop_guard`
    --> gpui-0.3.0\src\app.rs:3923:12
3923 |     guard: DropGuard<(Lease<T>, &'a mut App), fn((Lease<T>, &'a mut App))>,
error[E0658]: use of unstable library feature `drop_guard`
    --> gpui-0.3.0\src\app.rs:3931:20
3931 |             guard: DropGuard::new((lease, app), |(lease, app)| {
error: could not compile `gpui` (lib) due to 4 previous errors
```

Additionally, inspecting `gpui_platform-0.3.0\src\gpui_platform.rs:109-128` confirmed `current_headless_renderer()` returns `Ok(None)` on Windows (`gpui_renderer_d3d11` does not implement `PlatformHeadlessRenderer`; only `gpui_renderer_wgpu` and macOS Metal do).

### Initial `rust-glass` Adapter Discovery (Pre-Fix)

Before patching `vendor/rust-glass/src/gpu/mod.rs` to honor `WGPU_POWER_PREF=high`, `Headless::new` passed `low_power: true` and selected the integrated AMD GPU:

```text
adapter="AMD Radeon(TM) Graphics (Dx12)" font="Spotify Mix UI" cold_start_ms=9221.190
cpu_p50=1.244 cpu_p95=1.996 cpu_p99=3.298 cpu_worst=17.264 total_p50=9.417 gpu_p50=7.562
ram_private_mib=297.68 vram_adapter="NVIDIA GeForce RTX 3090" vram_mib=0.00
```

All benchmark rounds below explicitly forced the RTX 3090 (`WGPU_POWER_PREF=high`).

## Summary Across 13 Interleaved Rounds (RTX 3090, 2560x1440)

Medians across the 13 interleaved runs (with `[min .. max]` across runs showing least-contended vs. peak-contention behavior):

| Metric | `rust-glass` (DX12, RTX 3090) | `rust-glass` (Vulkan, RTX 3090) | `iced 0.14` (Vulkan, RTX 3090) |
| --- | --- | --- | --- |
| Adapter | `NVIDIA GeForce RTX 3090 (Dx12)` | `NVIDIA GeForce RTX 3090 (Vulkan)` | `NVIDIA GeForce RTX 3090 (Vulkan)` |
| Backdrop blur active | Yes (`12 px` Gaussian pass) | Yes (`12 px` Gaussian pass) | No (not supported) |
| Cold start to 1st frame (ms) | `1,346.0` `[1,206.7 .. 1,993.1]` | **`392.0`** `[367.4 .. 458.6]` | `957.1` `[709.9 .. 5,952.1]` |
| Scroll CPU p50 (ms) | `1.135` `[0.974 .. 1.409]` | **`0.956`** `[0.845 .. 1.205]` | `1.383` `[1.299 .. 1.699]` |
| Scroll CPU p95 (ms) | **`2.113`** `[1.098 .. 3.679]` | `2.332` `[0.957 .. 4.479]` | `3.192` `[2.077 .. 5.198]` |
| Scroll CPU p99 (ms) | `3.583` `[1.171 .. 10.063]` | **`3.559`** `[1.017 .. 9.606]` | `4.799` `[3.158 .. 8.667]` |
| Scroll CPU worst (ms) | **`5.800`** `[1.363 .. 39.930]` | `5.907` `[1.075 .. 61.866]` | `6.818` `[3.725 .. 24.334]` |
| GPU frame time p50 / p95 (ms) | `0.308 / 0.317` | **`0.197 / 0.198`** | N/A (no timestamp query) |
| Idle CPU (2 s window) | `0.0000%` (max `0.77%`) | **`0.0000%`** (max `0.00%`) | `0.0000%` (max `1.53%`) |
| Idle window draws nothing? | **Yes** (`ControlFlow::Wait` + dirty diff) | **Yes** (`ControlFlow::Wait` + dirty diff) | **Yes** (`ControlFlow::Wait`) |
| RAM Private Working Set (MiB) | `131.26` | **`56.05`** | `65.59` |
| RAM Private Bytes (MiB) | `300.43` | `154.59` | **`135.42`** |
| RTX 3090 Local VRAM (MiB) | `121.93` | `75.80` | **`44.86`** |
| Release binary size (MiB) | **`9.52`** | **`9.52`** | `9.88` |

Note on low-contention smoke run (prior to peak host CPU contention, `rust-glass` DX12 RTX 3090): `cpu_p50=0.987 ms`, `cpu_p95=1.335 ms`, `cpu_p99=1.780 ms`, `cpu_worst=2.166 ms`, `total_worst=3.651 ms`, `gpu_p50=0.294 ms`.

## Raw Interleaved Run Log (13 Rounds, 39 Runs)

```text
BIN candidate=rust-glass bytes=9981560 mib=9.52
BIN candidate=iced bytes=10362330 mib=9.88

RUN round=1  tag=rust-glass-dx12   cpu=100/100% gpu=60/99% | adapter="NVIDIA GeForce RTX 3090 (Dx12)"   cold_start_ms=1993.139 cpu_p50=1.264 cpu_p95=3.679 cpu_p99=8.198  cpu_worst=10.263 total_p50=5.006 total_p95=11.366 total_p99=17.089 total_worst=24.689  gpu_p50=0.295 gpu_p95=0.300 idle_cpu_pct=0.0000 ram_private_mib=297.19 ram_pws_mib=131.12 vram_mib=121.93
RUN round=1  tag=rust-glass-vulkan cpu=100/100% gpu=50/69% | adapter="NVIDIA GeForce RTX 3090 (Vulkan)" cold_start_ms=458.621  cpu_p50=1.205 cpu_p95=3.556 cpu_p99=5.567  cpu_worst=6.424  total_p50=2.784 total_p95=7.422  total_p99=11.504 total_worst=13.193  gpu_p50=0.197 gpu_p95=0.198 idle_cpu_pct=0.0000 ram_private_mib=154.39 ram_pws_mib=56.13  vram_mib=75.80
RUN round=1  tag=iced-vulkan       cpu=100/99%  gpu=53/72% | adapter="NVIDIA GeForce RTX 3090 (Vulkan)" cold_start_ms=718.681  cpu_p50=1.365 cpu_p95=2.643 cpu_p99=4.017  cpu_worst=6.769  total_p50=1.958 total_p95=4.389  total_p99=6.625  total_worst=10.154  idle_cpu_pct=0.0000 ram_private_mib=136.73 ram_pws_mib=65.61  vram_mib=44.86

RUN round=2  tag=rust-glass-dx12   cpu=99/100%  gpu=59/59% | adapter="NVIDIA GeForce RTX 3090 (Dx12)"   cold_start_ms=1220.181 cpu_p50=1.409 cpu_p95=2.960 cpu_p99=6.534  cpu_worst=17.825 total_p50=3.010 total_p95=9.676  total_p99=24.044 total_worst=29.851  gpu_p50=0.294 gpu_p95=0.306 idle_cpu_pct=0.0000 ram_private_mib=298.90 ram_pws_mib=131.11 vram_mib=121.93
RUN round=2  tag=rust-glass-vulkan cpu=100/100% gpu=65/79% | adapter="NVIDIA GeForce RTX 3090 (Vulkan)" cold_start_ms=367.431  cpu_p50=0.993 cpu_p95=2.438 cpu_p99=4.138  cpu_worst=4.899  total_p50=2.210 total_p95=8.299  total_p99=11.617 total_worst=21.597  gpu_p50=0.197 gpu_p95=0.198 idle_cpu_pct=0.0000 ram_private_mib=154.03 ram_pws_mib=56.04  vram_mib=75.80
RUN round=2  tag=iced-vulkan       cpu=100/100% gpu=83/79% | adapter="NVIDIA GeForce RTX 3090 (Vulkan)" cold_start_ms=1614.973 cpu_p50=1.383 cpu_p95=2.304 cpu_p99=3.158  cpu_worst=5.591  total_p50=2.548 total_p95=6.013  total_p99=8.683  total_worst=13.209  idle_cpu_pct=0.0000 ram_private_mib=135.36 ram_pws_mib=65.40  vram_mib=44.86

RUN round=3  tag=rust-glass-dx12   cpu=100/100% gpu=47/74% | adapter="NVIDIA GeForce RTX 3090 (Dx12)"   cold_start_ms=1345.964 cpu_p50=1.142 cpu_p95=1.898 cpu_p99=2.737  cpu_worst=5.042  total_p50=3.639 total_p95=6.361  total_p99=6.962  total_worst=8.035   gpu_p50=0.310 gpu_p95=0.317 idle_cpu_pct=0.7736 ram_private_mib=300.43 ram_pws_mib=131.21 vram_mib=121.93
RUN round=3  tag=rust-glass-vulkan cpu=100/100% gpu=74/85% | adapter="NVIDIA GeForce RTX 3090 (Vulkan)" cold_start_ms=404.248  cpu_p50=1.026 cpu_p95=2.406 cpu_p99=3.559  cpu_worst=11.132 total_p50=3.739 total_p95=7.916  total_p99=14.143 total_worst=17.604  gpu_p50=0.197 gpu_p95=0.198 idle_cpu_pct=0.0000 ram_private_mib=154.30 ram_pws_mib=55.92  vram_mib=75.80
RUN round=3  tag=iced-vulkan       cpu=100/100% gpu=81/56% | adapter="NVIDIA GeForce RTX 3090 (Vulkan)" cold_start_ms=709.861  cpu_p50=1.334 cpu_p95=2.716 cpu_p99=4.823  cpu_worst=6.818  total_p50=2.121 total_p95=7.002  total_p99=9.793  total_worst=18.095  idle_cpu_pct=0.0000 ram_private_mib=135.07 ram_pws_mib=65.41  vram_mib=44.86

RUN round=4  tag=rust-glass-dx12   cpu=100/100% gpu=71/74% | adapter="NVIDIA GeForce RTX 3090 (Dx12)"   cold_start_ms=1234.073 cpu_p50=0.974 cpu_p95=1.428 cpu_p99=2.449  cpu_worst=3.057  total_p50=1.529 total_p95=2.421  total_p99=3.387  total_worst=4.512   gpu_p50=0.294 gpu_p95=0.295 idle_cpu_pct=0.0000 ram_private_mib=302.15 ram_pws_mib=131.71 vram_mib=121.93
RUN round=4  tag=rust-glass-vulkan cpu=100/100% gpu=69/77% | adapter="NVIDIA GeForce RTX 3090 (Vulkan)" cold_start_ms=376.956  cpu_p50=0.845 cpu_p95=0.957 cpu_p99=1.017  cpu_worst=1.075  total_p50=2.790 total_p95=7.136  total_p99=7.765  total_worst=7.995   gpu_p50=0.197 gpu_p95=0.198 idle_cpu_pct=0.0000 ram_private_mib=154.57 ram_pws_mib=56.14  vram_mib=75.80
RUN round=4  tag=iced-vulkan       cpu=100/99%  gpu=86/88% | adapter="NVIDIA GeForce RTX 3090 (Vulkan)" cold_start_ms=1435.055 cpu_p50=1.473 cpu_p95=4.285 cpu_p99=8.041  cpu_worst=24.334 total_p50=2.584 total_p95=6.903  total_p99=14.238 total_worst=26.021  idle_cpu_pct=0.0000 ram_private_mib=134.70 ram_pws_mib=65.59  vram_mib=44.86

RUN round=5  tag=rust-glass-dx12   cpu=100/99%  gpu=73/96% | adapter="NVIDIA GeForce RTX 3090 (Dx12)"   cold_start_ms=1479.432 cpu_p50=1.178 cpu_p95=2.933 cpu_p99=4.732  cpu_worst=8.863  total_p50=4.160 total_p95=8.415  total_p99=10.130 total_worst=12.927  gpu_p50=0.311 gpu_p95=0.322 idle_cpu_pct=0.0000 ram_private_mib=301.67 ram_pws_mib=131.27 vram_mib=121.93
RUN round=5  tag=rust-glass-vulkan cpu=85/100%  gpu=90/91% | adapter="NVIDIA GeForce RTX 3090 (Vulkan)" cold_start_ms=431.270  cpu_p50=1.150 cpu_p95=3.538 cpu_p99=7.993  cpu_worst=30.200 total_p50=3.730 total_p95=9.023  total_p99=12.420 total_worst=39.147  gpu_p50=0.197 gpu_p95=0.198 idle_cpu_pct=0.0000 ram_private_mib=154.64 ram_pws_mib=56.08  vram_mib=75.80
RUN round=5  tag=iced-vulkan       cpu=100/100% gpu=84/37% | adapter="NVIDIA GeForce RTX 3090 (Vulkan)" cold_start_ms=957.128  cpu_p50=1.699 cpu_p95=5.198 cpu_p99=8.667  cpu_worst=12.369 total_p50=2.877 total_p95=8.053  total_p99=15.615 total_worst=22.982  idle_cpu_pct=1.5299 ram_private_mib=135.42 ram_pws_mib=65.68  vram_mib=44.86

RUN round=6  tag=rust-glass-dx12   cpu=100/100% gpu=35/33% | adapter="NVIDIA GeForce RTX 3090 (Dx12)"   cold_start_ms=1398.453 cpu_p50=0.998 cpu_p95=1.719 cpu_p99=2.714  cpu_worst=3.950  total_p50=1.746 total_p95=3.727  total_p99=6.172  total_worst=11.203  gpu_p50=0.336 gpu_p95=0.354 idle_cpu_pct=0.0000 ram_private_mib=304.37 ram_pws_mib=132.16 vram_mib=121.93
RUN round=6  tag=rust-glass-vulkan cpu=97/100%  gpu=15/49% | adapter="NVIDIA GeForce RTX 3090 (Vulkan)" cold_start_ms=395.152  cpu_p50=0.956 cpu_p95=2.332 cpu_p99=9.606  cpu_worst=61.866 total_p50=1.942 total_p95=13.188 total_p99=37.927 total_worst=147.675 gpu_p50=0.220 gpu_p95=0.221 idle_cpu_pct=0.0000 ram_private_mib=155.48 ram_pws_mib=55.99  vram_mib=75.80
RUN round=6  tag=iced-vulkan       cpu=100/100% gpu=17/56% | adapter="NVIDIA GeForce RTX 3090 (Vulkan)" cold_start_ms=1635.461 cpu_p50=1.682 cpu_p95=5.015 cpu_p99=8.426  cpu_worst=21.222 total_p50=3.057 total_p95=15.742 total_p99=42.743 total_worst=52.490  idle_cpu_pct=0.7659 ram_private_mib=135.61 ram_pws_mib=65.67  vram_mib=44.86

RUN round=7  tag=rust-glass-dx12   cpu=100/100% gpu=37/92% | adapter="NVIDIA GeForce RTX 3090 (Dx12)"   cold_start_ms=1456.016 cpu_p50=1.039 cpu_p95=1.663 cpu_p99=2.983  cpu_worst=3.492  total_p50=1.896 total_p95=4.238  total_p99=5.928  total_worst=9.390   gpu_p50=0.303 gpu_p95=0.317 idle_cpu_pct=0.0000 ram_private_mib=298.35 ram_pws_mib=131.22 vram_mib=121.93
RUN round=7  tag=rust-glass-vulkan cpu=97/100%  gpu=99/84% | adapter="NVIDIA GeForce RTX 3090 (Vulkan)" cold_start_ms=382.090  cpu_p50=1.132 cpu_p95=4.479 cpu_p99=7.779  cpu_worst=20.650 total_p50=4.816 total_p95=16.460 total_p99=26.131 total_worst=39.528  gpu_p50=0.197 gpu_p95=0.198 idle_cpu_pct=0.0000 ram_private_mib=154.42 ram_pws_mib=55.97  vram_mib=75.80
RUN round=7  tag=iced-vulkan       cpu=100/100% gpu=75/99% | adapter="NVIDIA GeForce RTX 3090 (Vulkan)" cold_start_ms=806.182  cpu_p50=1.373 cpu_p95=3.600 cpu_p99=5.980  cpu_worst=12.594 total_p50=2.561 total_p95=6.953  total_p99=10.572 total_worst=14.389  idle_cpu_pct=0.0000 ram_private_mib=136.09 ram_pws_mib=65.62  vram_mib=44.86

RUN round=8  tag=rust-glass-dx12   cpu=100/100% gpu=99/99% | adapter="NVIDIA GeForce RTX 3090 (Dx12)"   cold_start_ms=1238.631 cpu_p50=1.094 cpu_p95=2.113 cpu_p99=3.583  cpu_worst=8.074  total_p50=2.871 total_p95=5.080  total_p99=7.524  total_worst=10.058  gpu_p50=0.301 gpu_p95=0.308 idle_cpu_pct=0.0000 ram_private_mib=302.57 ram_pws_mib=132.02 vram_mib=121.93
RUN round=8  tag=rust-glass-vulkan cpu=100/100% gpu=86/61% | adapter="NVIDIA GeForce RTX 3090 (Vulkan)" cold_start_ms=379.750  cpu_p50=0.879 cpu_p95=1.448 cpu_p99=2.070  cpu_worst=3.299  total_p50=2.523 total_p95=4.090  total_p99=5.596  total_worst=9.466   gpu_p50=0.197 gpu_p95=0.198 idle_cpu_pct=0.0000 ram_private_mib=154.26 ram_pws_mib=55.76  vram_mib=75.80
RUN round=8  tag=iced-vulkan       cpu=100/100% gpu=62/71% | adapter="NVIDIA GeForce RTX 3090 (Vulkan)" cold_start_ms=2295.051 cpu_p50=1.375 cpu_p95=2.542 cpu_p99=4.348  cpu_worst=4.852  total_p50=2.436 total_p95=4.918  total_p99=8.464  total_worst=18.713  idle_cpu_pct=0.0000 ram_private_mib=135.75 ram_pws_mib=65.54  vram_mib=44.86

RUN round=9  tag=rust-glass-dx12   cpu=100/100% gpu=98/94% | adapter="NVIDIA GeForce RTX 3090 (Dx12)"   cold_start_ms=1428.792 cpu_p50=1.036 cpu_p95=1.386 cpu_p99=2.183  cpu_worst=3.115  total_p50=2.756 total_p95=5.630  total_p99=6.931  total_worst=7.940   gpu_p50=0.316 gpu_p95=0.330 idle_cpu_pct=0.0000 ram_private_mib=298.53 ram_pws_mib=131.26 vram_mib=121.93
RUN round=9  tag=rust-glass-vulkan cpu=100/99%  gpu=45/99% | adapter="NVIDIA GeForce RTX 3090 (Vulkan)" cold_start_ms=372.377  cpu_p50=0.968 cpu_p95=3.080 cpu_p99=6.479  cpu_worst=13.703 total_p50=3.008 total_p95=10.768 total_p99=18.639 total_worst=23.271  gpu_p50=0.198 gpu_p95=0.199 idle_cpu_pct=0.0000 ram_private_mib=154.59 ram_pws_mib=56.05  vram_mib=75.80
RUN round=9  tag=iced-vulkan       cpu=100/100% gpu=99/84% | adapter="NVIDIA GeForce RTX 3090 (Vulkan)" cold_start_ms=1585.361 cpu_p50=1.443 cpu_p95=3.192 cpu_p99=4.406  cpu_worst=9.442  total_p50=2.696 total_p95=7.708  total_p99=16.135 total_worst=21.642  idle_cpu_pct=0.0000 ram_private_mib=135.36 ram_pws_mib=65.59  vram_mib=44.86

RUN round=10 tag=rust-glass-dx12   cpu=100/100% gpu=97/40% | adapter="NVIDIA GeForce RTX 3090 (Dx12)"   cold_start_ms=1323.924 cpu_p50=1.135 cpu_p95=2.336 cpu_p99=3.754  cpu_worst=15.129 total_p50=3.131 total_p95=7.590  total_p99=12.471 total_worst=25.070  gpu_p50=0.308 gpu_p95=0.312 idle_cpu_pct=0.0000 ram_private_mib=298.00 ram_pws_mib=131.09 vram_mib=121.93
RUN round=10 tag=rust-glass-vulkan cpu=100/100% gpu=44/44% | adapter="NVIDIA GeForce RTX 3090 (Vulkan)" cold_start_ms=392.033  cpu_p50=0.862 cpu_p95=1.055 cpu_p99=1.560  cpu_worst=2.435  total_p50=1.440 total_p95=2.737  total_p99=3.385  total_worst=3.800   gpu_p50=0.197 gpu_p95=0.198 idle_cpu_pct=0.0000 ram_private_mib=154.87 ram_pws_mib=56.27  vram_mib=75.80
RUN round=10 tag=iced-vulkan       cpu=100/100% gpu=54/52% | adapter="NVIDIA GeForce RTX 3090 (Vulkan)" cold_start_ms=746.558  cpu_p50=1.361 cpu_p95=2.518 cpu_p99=3.832  cpu_worst=5.542  total_p50=1.708 total_p95=4.215  total_p99=6.051  total_worst=9.135   idle_cpu_pct=0.0000 ram_private_mib=135.54 ram_pws_mib=65.59  vram_mib=44.86

RUN round=11 tag=rust-glass-dx12   cpu=97/100%  gpu=47/34% | adapter="NVIDIA GeForce RTX 3090 (Dx12)"   cold_start_ms=1323.967 cpu_p50=1.389 cpu_p95=3.080 cpu_p99=10.063 cpu_worst=39.930 total_p50=4.803 total_p95=27.248 total_p99=49.174 total_worst=62.784  gpu_p50=0.308 gpu_p95=0.319 idle_cpu_pct=0.0000 ram_private_mib=300.52 ram_pws_mib=131.75 vram_mib=121.93
RUN round=11 tag=rust-glass-vulkan cpu=100/100% gpu=54/94% | adapter="NVIDIA GeForce RTX 3090 (Vulkan)" cold_start_ms=399.393  cpu_p50=0.918 cpu_p95=2.043 cpu_p99=2.671  cpu_worst=4.401  total_p50=2.652 total_p95=5.856  total_p99=13.118 total_worst=22.312  gpu_p50=0.198 gpu_p95=0.199 idle_cpu_pct=0.0000 ram_private_mib=154.59 ram_pws_mib=56.12  vram_mib=75.80
RUN round=11 tag=iced-vulkan       cpu=100/99%  gpu=94/92% | adapter="NVIDIA GeForce RTX 3090 (Vulkan)" cold_start_ms=870.426  cpu_p50=1.664 cpu_p95=3.534 cpu_p99=5.930  cpu_worst=7.969  total_p50=2.500 total_p95=5.736  total_p99=12.116 total_worst=15.843  idle_cpu_pct=0.0000 ram_private_mib=135.34 ram_pws_mib=65.53  vram_mib=44.86

RUN round=12 tag=rust-glass-dx12   cpu=99/100%  gpu=92/44% | adapter="NVIDIA GeForce RTX 3090 (Dx12)"   cold_start_ms=1349.847 cpu_p50=1.218 cpu_p95=2.779 cpu_p99=4.175  cpu_worst=5.800  total_p50=2.519 total_p95=4.854  total_p99=6.616  total_worst=9.655   gpu_p50=0.302 gpu_p95=0.315 idle_cpu_pct=0.0000 ram_private_mib=304.45 ram_pws_mib=132.03 vram_mib=121.93
RUN round=12 tag=rust-glass-vulkan cpu=100/100% gpu=49/50% | adapter="NVIDIA GeForce RTX 3090 (Vulkan)" cold_start_ms=408.819  cpu_p50=0.932 cpu_p95=2.126 cpu_p99=3.295  cpu_worst=5.907  total_p50=1.950 total_p95=4.035  total_p99=6.542  total_worst=27.856  gpu_p50=0.197 gpu_p95=0.199 idle_cpu_pct=0.0000 ram_private_mib=154.88 ram_pws_mib=55.93  vram_mib=75.80
RUN round=12 tag=iced-vulkan       cpu=100/100% gpu=43/43% | adapter="NVIDIA GeForce RTX 3090 (Vulkan)" cold_start_ms=5952.118 cpu_p50=1.472 cpu_p95=3.359 cpu_p99=4.799  cpu_worst=6.379  total_p50=2.112 total_p95=5.109  total_p99=7.522  total_worst=12.302  idle_cpu_pct=0.0000 ram_private_mib=135.58 ram_pws_mib=66.00  vram_mib=44.86

RUN round=13 tag=rust-glass-dx12   cpu=100/100% gpu=51/55% | adapter="NVIDIA GeForce RTX 3090 (Dx12)"   cold_start_ms=1206.693 cpu_p50=1.000 cpu_p95=1.098 cpu_p99=1.171  cpu_worst=1.363  total_p50=1.775 total_p95=2.991  total_p99=3.395  total_worst=3.529   gpu_p50=0.313 gpu_p95=0.329 idle_cpu_pct=0.0000 ram_private_mib=296.24 ram_pws_mib=130.86 vram_mib=121.93
RUN round=13 tag=rust-glass-vulkan cpu=100/100% gpu=52/53% | adapter="NVIDIA GeForce RTX 3090 (Vulkan)" cold_start_ms=384.510  cpu_p50=0.877 cpu_p95=1.615 cpu_p99=2.474  cpu_worst=4.427  total_p50=1.870 total_p95=3.691  total_p99=6.359  total_worst=6.699   gpu_p50=0.198 gpu_p95=0.199 idle_cpu_pct=0.0000 ram_private_mib=154.71 ram_pws_mib=56.06  vram_mib=75.80
RUN round=13 tag=iced-vulkan       cpu=100/100% gpu=49/48% | adapter="NVIDIA GeForce RTX 3090 (Vulkan)" cold_start_ms=776.798  cpu_p50=1.299 cpu_p95=2.077 cpu_p99=3.388  cpu_worst=3.725  total_p50=1.722 total_p95=2.899  total_p99=4.006  total_worst=4.380   idle_cpu_pct=0.0000 ram_private_mib=134.87 ram_pws_mib=65.55  vram_mib=44.86
```
