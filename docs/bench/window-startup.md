# Windows startup and tray preparation

29 December 2026. Release build on a Ryzen 7 7800X3D and RTX 3090, DX12 on the
2560 × 1440 240 Hz output. Each process creates a 1296 × 839 window on an isolated
non-input desktop, shows two labels and a button without activation, hides it, releases
the whole device and shows the same scene again. No account or playback engine.
Five fresh processes per variant, interleaved. All times are medians in milliseconds.
The startup timer begins on the test thread before creating Context and the HWND.
Restore begins after the teardown delay. Both include submission, waiting for completion
and showing the HWND. Neither measures first scanout or application data loading.

| Phase | WGSL start | WGSL restore | DXBC start | DXBC restore | Parallel DXBC start | Parallel DXBC restore |
|---|---:|---:|---:|---:|---:|---:|
| instance | 22.858 | 2.728 | 13.822 | 2.853 | 15.354 | 2.519 |
| adapter | 569.508 | 434.699 | 515.413 | 487.236 | 486.408 | 438.953 |
| device | 36.609 | 32.014 | 33.860 | 33.885 | 31.783 | 32.666 |
| swap | 3.838 | 2.506 | 3.800 | 2.492 | 3.838 | 2.730 |
| module shape | 3.680 | 3.429 | 0.073 | 0.030 | 0.068 | 0.036 |
| module glass | 3.163 | 3.229 | 0.098 | 0.067 | 0.098 | 0.093 |
| module blur | 0.280 | 0.286 | 0.009 | 0.006 | 0.009 | 0.011 |
| module stats | 0.254 | 0.279 | 0.002 | 0.003 | 0.003 | 0.003 |
| shape | 122.232 | 117.764 | 1.911 | 1.804 | 3.545 | 3.726 |
| clear | 1.509 | 1.424 | 0.037 | 0.036 | 0.030 | 0.033 |
| glass | 228.961 | 232.930 | 1.793 | 1.603 | 4.053 | 3.717 |
| glass half | 204.197 | 214.316 | 1.632 | 1.483 | 1.728 | 1.577 |
| blur | 12.672 | 13.558 | 0.747 | 0.725 | 1.550 | 1.373 |
| bed | 5.543 | 5.909 | 0.367 | 0.371 | 0.484 | 0.405 |
| present | 8.031 | 7.404 | 0.399 | 0.366 | 0.409 | 0.397 |
| stats | 12.312 | 11.618 | 0.425 | 0.432 | 0.468 | 0.429 |
| atlases buffers | 1.790 | 1.534 | 1.534 | 1.271 | 1.623 | 1.508 |
| frame | 18.547 | 20.854 | 17.363 | 16.285 | 17.017 | 16.726 |
| total | 1294.169 | 1182.263 | 622.361 | 551.450 | 669.450 | 502.776 |

A subsequent five-process check after adding the RGBA video mip pipeline measured
678.5 ms at startup and 584.3 ms on unprepared restore at 94% CPU load.
The extra pipeline used 0.029 ms and 0.027 ms respectively.
The two parallel workers build the shape and glass pipelines while the calling thread
builds the filters. Timers overlap. First-use pipeline compilation on the NVIDIA driver
can still be expensive. These are fresh processes with the existing driver cache.
Median machine CPU load was 93%, 92% and 93%, respectively. This was not an idle run.

The native Windows build validates WGSL with Naga, emits HLSL and compiles one Shader Model
5.1 container per entry point with the Windows compiler. The pinned wgpu-hal 30.0.2 DX12
backend accepts the container through its single-entry binary passthrough slot. Its
pipeline cache descriptor supplies no cached PSO. Update the register mapping and retest
pixel equivalence before changing the HAL or bind layouts. RUST_GLASS_WGSL=1 selects the
runtime path. Other backends and cross builds without a Windows host keep WGSL.
The glyph atlas already fills on demand. The combined atlas and buffer creation time is
small relative to opening the adapter. Neither the public adapter lookup by name nor
power preference skips DXGI enumeration. No HAL patch is used.

For reproduction use the release test executable from [the memory benchmark](window-memory.md).
Set WGPU_BACKEND=dx12, WGPU_POWER_PREF=high, GLASS_PROFILE=1 and GLASS_RESUME=1 and run
`window_memory --ignored --nocapture --test-threads=1`. Leave GLASS_SAMPLE unset.
Use GLASS_SERIAL=1 for the first two variants, with RUST_GLASS_WGSL=1 only for the first.
Unset both variables for parallel DXBC. The first PART group describes startup, the
second restore. RESUME reports cumulative device, renderer and show times.

## Retained memory

Five more interleaved runs per path, with five mapped fonts and a real swap chain.
These use the scrolling scene in the window benchmark. The probe releases the device,
waits 250 ms, calls HeapSetInformation with HeapOptimizeResources on the default process
heap, then drops the entire Context as a diagnostic. The shipping app keeps the Context.
Private, working set, private working set, default heap busy bytes, default heap region
commit, committed MEM_PRIVATE regions (VirtualQuery) and GPU commitment are in MiB.
These columns overlap.

| API | Last step | Private | WS | Private WS | Busy | Heap regions | MEM_PRIVATE | GPU | Threads |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| WGSL | fonts | 2.66 | 12.00 | 1.85 | 0.27 | 0.37 | 0.85 | 0.00 | 7 |
| WGSL | custom | 2.66 | 12.07 | 1.86 | 0.27 | 0.38 | 0.86 | 0.00 | 7 |
| WGSL | window | 3.14 | 16.82 | 2.28 | 0.41 | 0.53 | 1.12 | 0.00 | 10 |
| WGSL | instance | 4.04 | 19.64 | 2.54 | 0.50 | 0.63 | 1.23 | 0.00 | 10 |
| WGSL | adapter | 74.83 | 60.72 | 23.29 | 2.60 | 6.82 | 37.87 | 19.09 | 19 |
| WGSL | device | 107.71 | 85.63 | 46.70 | 2.69 | 6.82 | 70.68 | 54.18 | 20 |
| WGSL | pipelines | 119.71 | 102.27 | 52.53 | 4.09 | 18.73 | 81.23 | 63.07 | 20 |
| WGSL | tiny | 156.98 | 118.00 | 65.55 | 4.64 | 18.73 | 119.74 | 94.44 | 22 |
| WGSL | scroll | 165.30 | 126.48 | 73.97 | 5.52 | 18.73 | 128.07 | 99.46 | 22 |
| WGSL | sleep | 164.09 | 125.68 | 73.07 | 4.21 | 18.70 | 126.86 | 86.20 | 22 |
| WGSL | released | 101.60 | 77.58 | 50.89 | 0.78 | 17.17 | 94.65 | 0.02 | 11 |
| WGSL | before_compact | 101.60 | 77.20 | 50.51 | 0.78 | 17.17 | 94.65 | 0.02 | 11 |
| WGSL | compact | 98.55 | 76.08 | 49.38 | 0.78 | 16.56 | 91.61 | 0.02 | 11 |
| WGSL | without_context | 98.71 | 75.67 | 49.25 | 0.68 | 16.56 | 91.76 | 0.02 | 11 |
| WGSL | final_compact | 98.16 | 75.46 | 49.04 | 0.68 | 16.56 | 91.21 | 0.02 | 11 |
| DXBC | fonts | 2.66 | 12.01 | 1.86 | 0.27 | 0.37 | 0.85 | 0.00 | 7 |
| DXBC | custom | 2.66 | 12.07 | 1.86 | 0.27 | 0.38 | 0.86 | 0.00 | 7 |
| DXBC | window | 3.16 | 16.83 | 2.29 | 0.41 | 0.52 | 1.12 | 0.00 | 10 |
| DXBC | instance | 4.06 | 19.65 | 2.55 | 0.49 | 0.63 | 1.24 | 0.00 | 10 |
| DXBC | adapter | 74.48 | 60.74 | 23.31 | 2.61 | 6.77 | 37.54 | 19.09 | 19 |
| DXBC | device | 107.37 | 85.62 | 46.69 | 2.70 | 6.77 | 70.36 | 54.18 | 20 |
| DXBC | pipelines | 116.43 | 91.07 | 50.58 | 3.69 | 6.77 | 79.01 | 63.07 | 20 |
| DXBC | tiny | 143.38 | 106.93 | 63.71 | 4.24 | 6.77 | 106.20 | 84.80 | 22 |
| DXBC | scroll | 151.61 | 115.61 | 72.32 | 5.11 | 6.79 | 114.41 | 89.81 | 22 |
| DXBC | sleep | 150.54 | 115.02 | 71.65 | 4.23 | 6.79 | 113.35 | 76.55 | 22 |
| DXBC | released | 89.48 | 74.86 | 49.53 | 0.75 | 6.79 | 82.57 | 0.02 | 11 |
| DXBC | before_compact | 89.48 | 74.86 | 49.53 | 0.75 | 6.79 | 82.57 | 0.02 | 11 |
| DXBC | compact | 88.00 | 74.35 | 49.00 | 0.75 | 6.79 | 81.09 | 0.02 | 11 |
| DXBC | without_context | 88.12 | 73.82 | 48.75 | 0.65 | 6.79 | 81.22 | 0.02 | 11 |
| DXBC | final_compact | 87.67 | 73.74 | 48.67 | 0.65 | 6.79 | 80.77 | 0.02 | 11 |

In the paired sweep, DXBC reduced private memory immediately after teardown from
101.60 to 89.48 MiB. Process heap optimization brought this to 88.00 MiB. Removing
the whole Context in a diagnostic run freed about 0.10 MiB of busy heap, with almost
no change to private bytes. The default heap was too small to explain the remaining
memory. Waiting for asynchronous cleanup mattered much more.

Five more DXBC processes paused after heap optimization. Median private memory was
88.1 MiB after one second, 88.0 MiB after five seconds and **9.6 MiB after ten seconds**.
All five reached 9.4–10.0 MiB. The Context, mapped fonts, window and 12 threads were
still alive. D3D12Core.dll and nvwgf2umx.dll were present with a device and already
absent at the first teardown checkpoint in all five runs. Windows released the
references normally. Forcing FreeLibrary on other owners' handles would be unsafe.
The delayed decrease is consistent with graphics cleanup. These counters cannot
name the allocator or assign private bytes to specific threads.

Use `window-memory.ps1 -Exe $exe -Csv $csv -FontDir $fontDir -Hints manual -Backends dx12 -Heaps -SettleSeconds 1,5,10`
without GLASS_PROFILE or GLASS_RESUME for the delayed samples. Use a fresh CSV per sweep.

The default retirement delay is now 60 seconds with wgpu, and 10 with Direct3D 11 (see [renderer.md](renderer.md)). Opening the tray menu prevents
retirement and starts a worker. In the isolated host test, closing the menu and
showing the prepared window took a median 23.75 ms, including a deliberately delayed
image (23.43, 25.31, 23.75, 25.00 and 23.74 ms). Set GLASS_TEST_MENU=1 for
the ignored isolated_native_frame test to exercise this. The test waits 550 ms
after preparation with the menu open and uses a 250 ms retirement delay. Hover must precede the click by enough time
to rebuild the device. A cold click still misses 250 ms. The host signals menu
state and hover using Context::set_tray_menu_open and Context::prepare_window.

## Final scrolling check

After the rounded panel and streaming changes, the 2560 × 1440 cover-list probe
on the RTX 3090 DX12 swap chain produced these times in ms. Use the same separate
desktop isolation as the [restore benchmark](window-restore.md), without ever
activating the test desktop. Run with `-Resume -Large -Hints manual -Backends dx12`
and the five mapped fonts. CPU times include encode. Wall times include acquisition
and presentation.

| Run | CPU % | GPU % | CPU p50 | CPU p95 | CPU p99 | Wall p50 | Wall p99 | Restore |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 1 | 94.1 | 48.6 | 0.630 | 0.868 | 1.328 | 4.166 | 4.827 | 546 |
| 2 | 91.7 | 31.4 | 0.603 | 0.735 | 0.794 | 4.167 | 4.501 | 481 |
| 3 | 96.7 | 30.8 | 0.691 | 0.881 | 0.986 | 4.162 | 4.442 | 495 |
| 4 | 96.5 | 38.0 | 0.844 | 1.487 | 2.239 | 4.156 | 6.998 | 3601 |
| 5 | 93.0 | 28.8 | 0.757 | 0.980 | 1.059 | 4.163 | 4.591 | 527 |
| Extra run after the long restore | 93.2 | 23.2 | 0.535 | 0.756 | 1.002 | 4.160 | 30.676 | 551 |

The first five runs have median CPU p99 of 1.059 ms. The worst restore spent
about 3 s between device creation and renderer readiness. The extra run had a
presentation tail. These measurements cannot establish sustained 240 Hz.

The ignored `canvas_upload_and_rounded_clipping` test compares a sharp and
blurred copy of a synthetic video frame before and after an update. It also
checks that a same-size update reuses the GPU texture, a resize replaces its
storage and removal drops the binding. The Canvas, inline text and scrolling
RGBA snapshots were byte-identical between DXBC and runtime WGSL on DX12.
