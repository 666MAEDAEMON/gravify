# Windows tray restoration and GPU choice

These numbers are from before Direct3D 11. The way back takes about 0.2 seconds since, see [the renderer](renderer.md).

29 December 2026. AMD Ryzen 7 7800X3D, NVIDIA RTX 3090 (32.0.16.2147),
AMD Radeon Graphics (32.0.21044.64), wgpu 30.0.2, release. Keep DX12 on the display GPU.
Full tray teardown saves about 63 MiB of private memory in the small case. **The first
complete frame took more than 250 ms on both backends.** Keep fast taskbar restoration
by default. Long-minimize teardown is opt-in.

## Releasing the device

Median of five fresh processes per row, alternating backends. Memory in MiB. WS is working
set. GPU is WDDM Total Committed across the process's adapters. First show draws two labels
and a button. Then the list scrolls for 360 frames, the window minimizes, the renderer drops
its scene, and the window hides. The test invokes release directly and samples again 250 ms
after dropping the renderer, surface, queue, device, adapter and instance. It keeps the same
HWND, application context and mapped fonts. Restore draws the labels and button again.

| Size | GPU and API | Stage | Private | WS | Private WS | GPU | Threads |
|---|---|---|---:|---:|---:|---:|---:|
| 1296 × 839 | 3090 DX12 | Labels | 154.6 | 117.2 | 64.8 | 94.44 | 22 |
| 1296 × 839 | 3090 DX12 | List | 162.5 | 125.6 | 73.2 | 99.46 | 22 |
| 1296 × 839 | 3090 DX12 | Minimized | 162.5 | 125.7 | 73.2 | 94.95 | 22 |
| 1296 × 839 | 3090 DX12 | Tray | 99.3 | 76.7 | 50.1 | 0.02 | 11 |
| 1296 × 839 | 3090 DX12 | Restored | 171.9 | 129.6 | 77.0 | 93.19 | 22 |
| 1296 × 839 | 3090 Vulkan | Labels | 193.9 | 156.2 | 93.6 | 109.28 | 33 |
| 1296 × 839 | 3090 Vulkan | List | 210.5 | 169.6 | 106.9 | 117.54 | 33 |
| 1296 × 839 | 3090 Vulkan | Minimized | 210.5 | 169.6 | 106.9 | 113.04 | 33 |
| 1296 × 839 | 3090 Vulkan | Tray | 148.6 | 123.8 | 82.2 | 0.08 | 14 |
| 1296 × 839 | 3090 Vulkan | Restored | 214.0 | 176.9 | 113.8 | 108.90 | 33 |
| 2560 × 1440 | 3090 DX12 | Labels | 169.5 | 117.5 | 65.1 | 131.20 | 22 |
| 2560 × 1440 | 3090 DX12 | List | 206.3 | 151.1 | 98.7 | 140.21 | 22 |
| 2560 × 1440 | 3090 DX12 | Minimized | 206.3 | 151.2 | 98.7 | 120.08 | 22 |
| 2560 × 1440 | 3090 DX12 | Tray | 142.5 | 100.8 | 74.2 | 0.02 | 11 |
| 2560 × 1440 | 3090 DX12 | Restored | 216.8 | 145.2 | 92.7 | 129.94 | 22 |
| 2560 × 1440 | Radeon DX12 | Labels | 181.6 | 153.9 | 68.3 | 210.91 | 25 |
| 2560 × 1440 | Radeon DX12 | List | 227.4 | 195.4 | 109.7 | 221.24 | 26 |
| 2560 × 1440 | Radeon DX12 | Minimized | 227.4 | 195.4 | 109.7 | 199.15 | 26 |
| 2560 × 1440 | Radeon DX12 | Tray | 148.1 | 88.5 | 61.7 | 0.02 | 12 |
| 2560 × 1440 | Radeon DX12 | Restored | 189.4 | 168.2 | 82.3 | 207.62 | 26 |

The remaining process allocations include runtime, driver and allocator state. Dropping all
library handles does not force Windows to unload those modules or trim the process heap.
The earlier [retained-device test](window-memory.md) had 86.2 MiB GPU committed in the
small DX12 case after hiding. The full release left about 20 KiB.

## Time from show request to first complete frame

Cumulative milliseconds. Device includes instance and adapter creation. Ready adds surface
configuration, shader compilation and renderer resources. Show includes drawing, present,
a GPU completion wait and a nonactivating show. In an app, asynchronous image loads can add
time. The test checks HWND visibility before reveal. It cannot measure physical scanout.

| Size | GPU and API | Device | Ready | Show | Individual show times |
|---|---|---:|---:|---:|---|
| 1296 × 839 | 3090 DX12 | 452 | 1095 | 1134 | 1024, 1589, 1089, 1134, 1160 |
| 1296 × 839 | 3090 Vulkan | 114 | 463 | 474 | 474, 440, 535, 443, 570 |
| 2560 × 1440 | 3090 DX12 | 461 | 1108 | 1152 | 1246, 1115, 1152, 1102, 1179 |
| 2560 × 1440 | Radeon DX12 | 2941 | 3785 | 3805 | 4241, 3805, 7271, 1507, 1663 |

On DX12, device creation alone exceeded the target. Vulkan rebuilt faster but retained
more private memory. These runs were under concurrent build load. The host waits until
`App::loading` clears and a frame has been presented. The separate host test waits for
the real tray timer and delays an image by one update to verify that the HWND stays hidden.

## Repeated restoration

A second sweep used the stock dependency and five fresh processes per API. Each process
repeated the hide, full release, 250 ms pause and rebuild five times at 1296 × 839. Only the
first hide followed scrolling. Later hides followed the small scene. Medians by cycle follow.

| RTX 3090 | Cycle | Tray private MiB | WS MiB | Private WS MiB | GPU KiB | Shown private MiB | Show ms |
|---|---:|---:|---:|---:|---:|---:|---:|
| DX12 | 1 | 99.4 | 76.9 | 50.2 | 20 | 179.0 | 1109 |
| DX12 | 2 | 118.1 | 85.2 | 58.5 | 20 | 179.4 | 1181 |
| DX12 | 3 | 119.1 | 92.8 | 66.1 | 20 | 178.1 | 1193 |
| DX12 | 4 | 120.1 | 94.6 | 67.8 | 20 | 180.3 | 1101 |
| DX12 | 5 | 121.3 | 95.2 | 68.4 | 20 | 184.7 | 1152 |
| Vulkan | 1 | 143.9 | 121.2 | 79.6 | 84 | 211.5 | 420 |
| Vulkan | 2 | 144.2 | 123.9 | 82.2 | 84 | 212.1 | 408 |
| Vulkan | 3 | 148.0 | 125.6 | 83.9 | 84 | 213.7 | 419 |
| Vulkan | 4 | 151.3 | 130.2 | 88.4 | 84 | 212.4 | 412 |
| Vulkan | 5 | 150.7 | 131.8 | 90.0 | 84 | 217.0 | 452 |

GPU commitment stayed level between cycles. Process private bytes in the tray grew by
21.9 MiB on DX12 and 6.8 MiB on Vulkan from the first cycle to the fifth.
A separate single-process DX12 stress run returned to 20 KiB of GPU commitment every
time across 20 cycles. Tray private memory ranged from 101.0 to 137.6 MiB and ended at
122.3 MiB. The measurements do not identify which process allocations were retained.
They cannot rule out a longer-term increase.

## Cross-adapter presentation

The desktop output reported RTX 3090, 2560 × 1440, 240,000 mHz. GPU preference alternated
between high and low. Both ran a real AutoVsync swap chain on a separate CreateDesktopW
desktop. No input, desktop switch, sound or live account. Scrolling uses two text styles,
5,000 virtual rows, 64 reusable synthetic 40 px covers and local fonts. After 60 warm-up
frames, 300 frames per process were measured. CPU includes layout, uploads, poll, encode
and submit. Wall adds acquisition and presentation. GPU timestamp queries sample completed
renders and exclude presentation. Rows are medians of per-run percentiles, in milliseconds.

| DX12 adapter | CPU p50 | CPU p95 | CPU p99 | GPU p50 | GPU p99 | Wall p50 | Wall p95 | Wall p99 | CPU load | GPU load |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 3090 | 0.842 | 1.612 | 2.489 | 0.120 | 0.135 | 4.182 | 5.223 | 8.656 | 92% | 46% |
| Radeon | 0.782 | 0.982 | 1.057 | 2.211 | 2.496 | 8.340 | 8.544 | 8.663 | 92% | 20% |

Load comes from Windows counters for total CPU and the busiest engine on a GPU associated
with the process. The Radeon paced at roughly 120 frames/s on this output. The 3090 was
near 240 at the median and missed that interval at the tail. Neither result establishes
foreground presentation behavior or performance on an idle machine.

## What adapter enumeration costs

The DX12 backend in wgpu-hal 30.0.2 enumerates DXGI adapters and calls its private
`Adapter::expose` on each. That call creates a D3D12 device to query capabilities, before
wgpu selects one. Power preference alone does not bypass these probes. A local diagnostic
build filtered the eligible DXGI handles immediately before expose. All comparisons in this
section used that same build, with filters disabled for the controls.

| Selected | Adapters exposed | After instance | After selection | Empty window | List | Restore ms |
|---|---|---:|---:|---:|---:|---:|
| 3090 | All | 4.0 | 74.8 | 140.9 | 206.3 | 1152 |
| 3090 | Hardware | 4.1 | 74.6 | 140.8 | 206.1 | 1099 |
| 3090 | NVIDIA only | 4.1 | 72.8 | 140.7 | 207.1 | 1043 |
| Radeon | All | 4.0 | 50.1 | 167.0 | 227.4 | 3805 |
| Radeon | AMD only | 4.0 | 26.7 | 164.7 | 227.4 | 1092 |

Values through List are private MiB. NVIDIA-only selection saved 2.0 MiB out of 74.8 MiB
at the median, with overlapping run ranges. At the empty frame the difference was 0.2 MiB.
AMD-only selection saved 23.4 MiB at selection but had no measurable advantage once scrolling.
The public wgpu DX12 API offers no pre-exposure filter. The vendor-ID filter would bypass
normal fallback and is specific to this diagnostic machine. It is kept out of production.

## Reproduction

Use the release test executable described in [the window benchmark](window-memory.md).
Use fresh CSV files and a directory containing only the five local decoded TTF files.
For the scope comparison only, copy wgpu-hal 30.0.2 to a temporary workspace, apply
[the diagnostic patch](adapter-scope.patch) there, point that workspace's
`[patch.crates-io]` at the copy and build the release tests again. The stock dependency
ignores the third component of a backend entry. Never edit the Cargo registry cache.

~~~powershell
$probe = './docs/bench/window-memory.ps1'
& $probe -Exe $exe -Csv "$env:TEMP/restore.csv" -Resume -Hints manual -FontDir $fontDir
& $probe -Exe $exe -Csv "$env:TEMP/cycles.csv" -Resume -Cycles 5 -Hints manual -FontDir $fontDir
& $probe -Exe $experiment -Csv "$env:TEMP/adapters.csv" -Resume -Large -Hints manual -FontDir $fontDir -Backends dx12,dx12-low,dx12-high-nvidia,dx12-low-amd,dx12-high-hardware
& $exe --ignored --test-threads=1 isolated_native_frame
$env:GLASS_TEST_MINIMIZE = '1'
try { & $exe --ignored --test-threads=1 isolated_native_frame }
finally { Remove-Item Env:GLASS_TEST_MINIMIZE }
~~~
