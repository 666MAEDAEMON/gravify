# Provisional Baselines: gravify vs. Rustify vs. Official Spotify (2560×1440)

> **Status: PROVISIONAL.** All runs below were taken while the host PC was heavily loaded by
> concurrent builds (`17–46` active compiler/linker processes, `79–94%` median host CPU,
> `18–65%` busiest GPU engine). Memory, GPU memory, thread, and handle figures reflect steady
> allocations, while startup latency, CPU time, and frame times must be re-measured on a quiet
> PC before treating them as final. Stage E (three-hour gravify soak) has not been run yet.

## Machine & Builds

- **Date:** 2026-12-29
- **OS:** Microsoft Windows 11 Pro (`10.0.26200`, Build `26200`)
- **CPU:** AMD Ryzen 7 7800X3D (8C / 16T), `31.1 GiB` RAM
- **GPUs:** NVIDIA GeForce RTX 3090 (driver `32.0.16.2147`, selected via `WGPU_POWER_PREF=high` for gravify/Rustify); AMD Radeon(TM) Graphics (driver `32.0.21044.64`)
- **Window size:** `2560 × 1440` physical pixels (Per-Monitor V2 DPI aware)
- **Frame timing source:** `RUST_GLASS_TRACE` per-frame log for gravify and Rustify (`ui_ms`, `encode_ms`, `gpu_ms`, `interval_ms`); none for Official Spotify. PresentMon-style ETW was skipped because the session is not elevated.
- **gravify build:** Copied `C:\Projects\gravify\target\release\gravify.exe` (`62,425,088` B, `sha256:7f5a41c4db32`, mtime `2026-12-29 08:50:02`, silent release build, audio output forced silent via `rustify-audio::set_silent_output`, isolated under `GRAVIFY_LAB` with `GRAVIFY_LAB_SESSION`).
- **Rustify build:** Isolated source copy in `C:\Projects\gravify-ref\build\rustify-bench` (`Rustify.exe` `0.2.2`, `47,555,584` B, `sha256:6937ad41b1ba`, mtime `2026-12-29 13:41:11`, built with Rustify's own `[profile.release]` `lto = "thin"`, `codegen-units = 1` via `cargo-q.ps1`). Patched in the bench copy to force `Output::Silent` unconditionally, disable `Dbrts::load_default()` and all token refresh / `session.json` writes (verified unchanged by SHA-256 after all 27 runs), use a separate mutex (`Local\Rustify.Bench.v1`), disable Connect/Discord/SMTC/hotkeys/tray/autostart/updater, open non-activating (`with_active(false)`, `SW_SHOWNOACTIVATE`, `HWND_BOTTOM`), pre-seed Spotify skin, and support `RUSTIFY_BENCH_SCRIPT`.
- **Official Spotify build:** Isolated official client `1.3.14.3042` (`Spotify.exe`, `4,148,608` B, `sha256:cb2b01905424`, mtime `2026-12-17 14:07:47`), started and stopped exclusively through `C:\Projects\gravify-ref\tools\lab-official.ps1` (which launches with `--mu=gravifylab --remote-debugging-port=9333 --minimized` and repairs registry entries). Note: `--remote-debugging-port=9333` was active because `lab-official.ps1` always passes it. Only processes whose executable path starts with `%LOCALAPPDATA%\GravifyLab\official\1.3.14.3042\` rooted at `--mu=gravifylab` were sampled or controlled; my own Spotify and Rustify and `prefs` were never touched or printed.

## Focus & Silence Safety

- **Zero focus steals (`WS_EX_NOACTIVATE` + `GRAVIFY_LAB_ASIDE=1`):**
  - Earlier runs before adding `WS_EX_NOACTIVATE` had transient mid-run focus promotion (`5/24` gravify, `2/27` Rustify) when the user's foreground window changed on the desktop.
  - After updating [`docs/bench/measure.ps1`](measure.ps1) to stamp `WS_EX_NOACTIVATE` (`0x08000000`) via `SetWindowLongPtrW(GWL_EXSTYLE)` across every window in the measured process tree (every `50 ms` during startup and every `1 s` thereafter) and pass `GRAVIFY_LAB_ASIDE=1` for gravify:
    - gravify verification (`start`, `resize`, 2 runs each): **`0 / 100`** samples took focus (`100 / 100` visible samples had `no_activate = 1`).
    - Official Spotify Stage C (all `21` runs across 7 scenarios): **`0 / 1,160`** samples took focus (`843 / 843` visible samples had `no_activate = 1`).
- **Silence:**
  - gravify & Rustify: silent audio output compiled in; zero audio devices opened.
  - Official Spotify: **no playback was ever started, resumed, or triggered**, and no `/track/` pages were opened. Local silence was checked continuously via `C:\Projects\gravify-ref\tools\LabMute.cs` (strictly scoped to `%LOCALAPPDATA%\GravifyLab\official\1.3.14.3042\`) and read-only CDP `<audio>/<video>` checks (`0` local WASAPI audio sessions and `0` active local media elements across all 21 runs). No UI playback or volume controls were clicked. `play` is **not measured, silence cannot be proven**.

## Methodology

Every run is launched by [`docs/bench/measure.ps1`](measure.ps1) as a fresh process (or fresh `lab-official.ps1 start` / `stop` cycle for Official) sampled once per second across the **whole process tree**:

- **Procs:** peak live process count in the tree (`1` for gravify/Rustify, `7–8` for Official Spotify).
- **Private / WS / Priv WS:** sum across the whole process tree (`PrivateMemorySize64`, `WorkingSet64`, `Process\Working Set - Private`, MiB).
- **GPU Comm / Ded / Shr:** sum of `GPU Process Memory` (`Total Committed`, `Dedicated Usage`, `Shared Usage`) across all PIDs in the tree (MiB). Note that WDDM committed GPU memory can overlap process Private Bytes accounting.
- **CPU active:** cumulative `TotalProcessorTime` delta across the scenario's active window (and average % of one logical CPU core).
- **Threads / Handles:** end-of-scenario median of the final 10 seconds across the process tree.
- **Aggregates:** median of 3 runs per scenario (`start`, `idle` 60s provisional, `play` 60s provisional, `page` 5 public non-track routes 10s apart, `resize` 7 non-activating sizes, `menu` 6 open/close cycles, `scroll` 20 scripted steps on Rustify, `minimized` 45s provisional, `tray` 45s provisional).

## gravify again on 30 December 2026

gravify with its Direct3D 11 renderer, a silent build of `85,188,096` B (`sha256:f24dbe952dee`), same PC, same
window, same script, three runs each. No music was played. The PC was busy again (36 to 83 % processor load, up to 23
compiler processes), so times stay provisional. No run took the focus. Rustify and Spotify were not measured again: their
rows below are from 29 December.

| Scenario | Priv end / peak (MiB) | WS end (MiB) | Priv WS (MiB) | GPU Comm end / peak (MiB) | CPU active s (%) | Thr | Hnd | UI+Enc p50 / p95 / p99 (ms) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `start` | 120.5 / 121.4 | 90.0 | 34.4 | 84.0 / 84.0 | 0.97 (6.92%) | 55 | 878 | 0.70 / 1.20 / 1.55 |
| `idle` | 119.7 / 121.2 | 85.9 | 33.3 | 83.8 / 83.8 | 0.08 (0.13%) | 42 | 795 | 1.10 / 1.28 / 1.33 |
| `page` | 134.7 / 148.7 | 97.5 | 39.8 | 92.6 / 94.8 | 1.98 (3.67%) | 55 | 884 | 0.92 / 1.36 / 1.71 |
| `menu` | 122.2 / 126.7 | 88.8 | 33.0 | 84.2 / 87.4 | 0.11 (0.45%) | 49 | 826 | 0.99 / 1.32 / 1.44 |
| `minimized` | 100.2 / 120.0 | 82.6 | 30.0 | 66.6 / 84.1 | 0.03 (0.05%) | 36 | 778 | - |
| `tray` | 19.6 / 118.3 | 4.5 | 2.2 | 0.02 / 83.8 | 0.03 (0.05%) | 14 | 623 | - |

- First visible window after `1.06 s`, settled Home after `4.1 s`.
- Against the gravify of 29 December: 71 MiB less private memory on Home, 136 MiB less in the tray, 56 MiB less on the card.
- Five page changes cost more processor time than before (`1.98 s` against `1.22 s`, Rustify `1.56 s`), and there are more
  threads (`42` against `26`). The opening animation of a page draws more frames (784 against 639). How much of the
  difference it explains was not measured.
- Not measured with this build: `play`, `resize`, `scroll` and a long run.

## Side-by-Side Medians (3 Runs Each, Provisional, `2560×1440`)

### Memory, GPU, Process Tree, Threads, Handles, and CPU

| Scenario | App | Procs | Priv end / peak (MiB) | WS end (MiB) | Priv WS (MiB) | GPU Comm end / peak (MiB) | GPU Ded / Shr (MiB) | CPU active s (%) | Thr | Hnd |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `start` | gravify | 1 | **190.8** / 192.6 | **150.5** | **85.7** | 140.1 / 140.1 | 98.4 / 41.7 | **1.30 (9.26%)** | **37** | **802** |
| `start` | Rustify | 1 | 288.5 / 317.0 | 166.6 | 99.7 | 219.8 / 219.8 | 173.0 / 46.7 | 1.64 (11.72%) | 42 | 879 |
| `start` | Official | 7 | 839.2 / 846.2 | 1,091.9 | 684.9 | **18.9** / 18.9 | 14.7 / 2.5 | 15.42 (85.68%) | 227 | 4,767 |
| `idle` | gravify | 1 | **190.3** / 191.0 | **145.7** | **81.2** | 140.1 / 140.1 | 98.4 / 41.7 | **0.13 (0.21%)** | **26** | **747** |
| `idle` | Rustify | 1 | 276.2 / 277.0 | 158.9 | 92.0 | 210.8 / 210.8 | 173.0 / 37.7 | 0.33 (0.55%) | 28 | 807 |
| `idle` | Official | 7 | 686.6 / 852.6 | 941.7 | 530.3 | **18.6** / 18.6 | 14.7 / 2.3 | 13.55 (22.58%) | 216 | 4,686 |
| `play` | gravify | 1 | **209.8** / 278.5 | **171.0** | **92.4** | **144.1** / 144.1 | 102.4 / 41.7 | 5.50 (9.17%) | **28** | **783** |
| `play` | Rustify | 1 | 280.2 / 357.1 | 173.7 | 93.5 | 210.8 / 210.8 | 173.0 / 37.7 | **3.63 (6.04%)** | 31 | 824 |
| `play` | Official | - | *not measured, silence cannot be proven* | - | - | - | - | - | - | - |
| `page` | gravify | 1 | **207.2** / 207.9 | **149.9** | **83.1** | 154.7 / 154.6 | 112.9 / 41.7 | **1.22 (2.26%)** | **28** | **756** |
| `page` | Rustify | 1 | 335.4 / 359.5 | 166.8 | 99.4 | 259.8 / 259.8 | 221.0 / 38.7 | 1.56 (2.89%) | 40 | 864 |
| `page` | Official | 7 | 670.0 / 841.9 | 926.7 | 516.8 | **18.7** / 18.7 | 14.7 / 2.4 | 8.25 (15.28%) | 213 | 4,710 |
| `resize` | gravify | 1 | **196.1** / 201.5 | **152.3** | **86.6** | 144.1 / 144.1 | 102.4 / 41.7 | **0.19 (0.58%)** | 33 | **764** |
| `resize` | Rustify | 1 | 280.1 / 296.8 | 158.0 | 91.1 | 210.8 / 210.8 | 173.0 / 37.7 | 0.27 (0.83%) | **32** | 812 |
| `resize` | Official* | 7 | 814.6 / 927.6 | 1,087.5 | 640.4 | **111.7** / 132.6 | 64.4 / 44.7 | 8.66 (27.05%) | 260 | 6,108 |
| `menu` | gravify | 1 | **190.5** / 190.9 | **144.9** | **80.3** | **140.1** / 140.1 | 98.4 / 41.7 | **0.06 (0.26%)** | **32** | **753** |
| `menu` | Rustify | 1 | 281.5 / 282.1 | 164.5 | 97.5 | 219.8 / 219.8 | 173.0 / 46.7 | 0.91 (3.77%) | 34 | 817 |
| `menu` | Official* | 7 | 985.4 / 988.9 | 1,233.9 | 784.3 | 169.6 / 169.7 | 73.8 / 87.0 | 13.08 (46.71%) | 271 | 6,151 |
| `scroll` | gravify | - | *`scroll` verb added; pending build* | - | - | - | - | - | - | - |
| `scroll` | Rustify | 1 | 318.4 / 322.5 | 164.0 | 96.8 | 243.8 / 243.8 | 205.0 / 38.7 | 3.70 (16.83%) | 34 | 824 |
| `minimized` | gravify | 1 | **171.2** / 190.9 | **141.1** | **76.6** | **91.3** / 140.1 | 53.5 / 37.7 | **0.03 (0.07%)** | **29** | **750** |
| `minimized` | Rustify | 1 | 274.8 / 278.2 | 157.3 | 90.4 | 180.9 / 210.8 | 143.1 / 37.7 | 0.08 (0.17%) | 31 | 805 |
| `minimized` | Official* | 7 | 822.7 / 934.3 | 1,083.4 | 641.1 | 114.7 / 156.8 | 64.4 / 80.0 | 2.59 (5.76%) | 256 | 6,079 |
| `tray` | gravify | 1 | **155.6** / 190.6 | 135.8 | 71.2 | **79.3** / 140.1 | 41.5 / 37.7 | **0.05 (0.10%)** | **29** | **747** |
| `tray` | Rustify | 1 | 202.5 / 282.7 | **6.0** | **3.0** | 108.9 / 210.8 | 71.1 / 37.7 | 0.06 (0.14%) | 31 | 810 |
| `tray` | Official* | 7 | 783.2 / 921.1 | 1,047.0 | 605.0 | 88.0 / 110.0 | 23.0 / 55.8 | 9.81 (21.80%) | 252 | 6,022 |

\*Note on `Official*` (`menu`, `resize`, `minimized`, `tray`): during those four scenarios I was listening on another Connect device, so the official client also rendered the Now Playing bar / right-hand Now Playing panel (with zero local audio — `0` WASAPI sessions under the isolated directory). That explains the higher GPU memory (`88–170 MiB` vs `18.6–18.9 MiB`), threads (`252–271` vs `213–227`), handles (`6,022–6,151` vs `4,686–4,767`), and ~`120–150 MiB` extra Private bytes relative to `idle`/`page` when Connect was idle.

### Frame Timings & Startup (Provisional — Host CPU 79–94% Busy)

| Scenario | App | Frames (active) | UI p50 / p99 (ms) | Encode p50 / p99 (ms) | UI+Enc p50 / p95 / p99 (ms) | GPU p50 / p99 (ms) | Host CPU / GPU % |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `start` | gravify | 575 | 0.21 / 0.97 | 0.87 / 2.63 | 1.07 / 1.76 / 3.31 | 0.06 / 0.28 | 91.3% / 32.6% |
| `start` | Rustify | 386 | 0.78 / 5.11 | 0.54 / 2.88 | 1.32 / 2.42 / 6.53 | 0.06 / 0.25 | 93.4% / 24.4% |
| `idle` | gravify | 61 | 0.36 / 1.07 | 0.93 / 2.20 | 1.27 / 1.92 / 2.54 | 0.06 / 0.06 | 91.4% / 24.3% |
| `idle` | Rustify | 150 | 0.81 / 4.87 | 0.46 / 1.82 | 1.28 / 2.38 / 5.77 | 0.06 / 0.06 | 90.5% / 33.3% |
| `play` | gravify | 836 | 0.68 / 2.97 | 1.30 / 7.61 | 2.01 / 4.09 / 10.54 | 0.06 / 0.20 | 92.8% / 25.7% |
| `play` | Rustify | 739 | 0.85 / 2.63 | 1.16 / 4.75 | 2.09 / 4.37 / 6.38 | 0.06 / 0.54 | 90.3% / 36.9% |
| `page` | gravify | 639 | 0.30 / 2.03 | 0.97 / 3.87 | 1.32 / 2.63 / 5.32 | 0.06 / 0.35 | 91.9% / 26.3% |
| `page` | Rustify | 667 | 0.69 / 5.29 | 0.82 / 3.73 | 1.47 / 3.15 / 7.73 | 0.10 / 0.60 | 90.7% / 28.9% |
| `resize` | gravify | 137 | 0.33 / 1.18 | 0.91 / 2.38 | 1.28 / 2.11 / 3.18 | 0.06 / 0.28 | 91.6% / 26.0% |
| `resize` | Rustify | 140 | 0.76 / 2.05 | 0.45 / 2.11 | 1.23 / 2.08 / 2.87 | 0.10 / 0.30 | 91.2% / 64.8% |
| `menu` | gravify | 11 | 0.62 / 0.81 | 1.29 / 1.39 | 1.85 / 2.32 / 2.45 | 0.06 / 0.55 | 90.6% / 19.5% |
| `menu` | Rustify | 608 | 0.80 / 3.47 | 1.00 / 5.00 | 1.75 / 4.05 / 6.71 | 0.06 / 0.12 | 91.7% / 43.6% |
| `scroll` | Rustify | 2074 | 1.07 / 4.12 | 0.55 / 4.90 | 1.93 / 4.24 / 7.18 | 0.06 / 0.12 | 90.8% / 40.9% |
| `minimized` | gravify | 1 | 0.42 / 0.42 | 1.03 / 1.03 | 1.45 / 1.45 / 1.45 | 0.06 / 0.06 | 92.0% / 25.8% |
| `minimized` | Rustify | 1 | 0.93 / 0.94 | 0.73 / 0.88 | 1.66 / 1.80 / 1.81 | 0.06 / 0.06 | 90.6% / 24.8% |
| `tray` | gravify | 1 | 0.53 / 0.53 | 0.53 / 0.53 | 1.05 / 1.05 / 1.05 | 0.06 / 0.06 | 91.4% / 25.7% |
| `tray` | Rustify | 0 | - | - | - | - | 90.3% / 20.5% |

Startup markers (`start` median of 3 runs, provisional):
- **gravify:** first visible window `2.10 s`, first rendered frame `1.32 s`, settled Home (`first_usable_s`) `3.78 s`.
- **Rustify:** first visible window `2.14 s`, first rendered frame `1.34 s`, settled Home (`first_usable_s`) `8.60 s` (noisy due to Rustify's unconditional `400 ms` repaint timer).
- **Official Spotify:** CDP `xpui.app.spotify.com` target ready at `8.38 s` (`start`), `6.31–8.25 s` across all runs (started minimized by `lab-official.ps1`, revealed non-activating once CDP is ready).

## Findings

1. **gravify uses `3.2–5.2×` less Private memory and `6.2–8.5×` less Working Set than the official Spotify desktop client.**
   - Idle on Home: gravify `190.3 MiB` Private / `145.7 MiB` WS (`81.2 MiB` Priv WS, `26` threads, `747` handles, `0.21%` CPU) vs. Official `686.6 MiB` Private / `941.7 MiB` WS (`530.3 MiB` Priv WS, `216` threads, `4,686` handles, `22.58%` CPU, `7` processes).
   - Hidden to tray: gravify `155.6 MiB` Private / `79.3 MiB` GPU / `0.10%` CPU vs. Official `783.2 MiB` Private / `88.0 MiB` GPU / `21.80%` CPU (`1,047.0 MiB` WS, `252` threads, `6,022` handles).
2. **gravify beats Rustify across every scenario on Private bytes (`-25%` to `-38%`) and GPU memory (`-27%` to `-40%`).**
   - Idle on Home: gravify `190.3` / `140.1 MiB` vs. Rustify `276.2` / `210.8 MiB` (`-85.9 MiB` Private, `-70.6 MiB` GPU).
   - Five page changes: gravify `207.2` / `154.7 MiB` vs. Rustify `335.4` / `259.8 MiB` (`-128.1 MiB` Private, `-105.1 MiB` GPU).
   - Note that the tested gravify binary did not yet have the working-set trim on tray hide (`Host.trim`), so its resident WS in tray was `135.8 MiB` vs. Rustify's `6.0 MiB`; newer builds already include working-set trim and should be re-measured once built.
3. **gravify has lower UI frame cost and far lower idle/menu CPU than both competitors.**
   - Median `ui_ms` is `0.21–0.68 ms` vs. `0.69–1.07 ms` in Rustify.
   - Idle CPU: `0.21%` (gravify) vs. `0.55%` (Rustify) vs. `22.58%` (Official).
   - Menu CPU: `0.26%` / `11` frames (gravify) vs. `3.77%` / `608` frames (Rustify) vs. `46.71%` (Official).
4. **Playback CPU (`gravify 5.50 s` vs. `Rustify 3.63 s` over `60 s`):**
   - Needs re-measurement on a quiet PC with the upcoming playback-memory build.

## Quiet-PC Final Run (One Command Per Target)

```powershell
# gravify (full D suite, median of 3 runs)
pwsh -NoProfile -File docs/bench/measure.ps1 -Target gravify `
  -Exe "$env:LOCALAPPDATA\GravifyLab\bench-root\bin\gravify.exe" `
  -Scenarios suite -Runs 3 -CatalogFile "$env:LOCALAPPDATA\GravifyLab\bench-root\catalog.json"

# Rustify (refresh + copy session first; keep each individual run under 40 min -> BrowseSec 1800)
pwsh -NoProfile -File C:\Projects\gravify-ref\tools\session-refresh.ps1
Copy-Item -Force "$env:LOCALAPPDATA\GravifyLab\session-root\rustify\session.json" "$env:LOCALAPPDATA\GravifyLab\bench-root\session-copy\session.json"
pwsh -NoProfile -File docs/bench/measure.ps1 -Target rustify `
  -Exe "C:\Projects\gravify-ref\build\rustify-bench\target\release\Rustify.exe" `
  -Scenarios start,idle,play,page,resize,menu,scroll,minimized,tray -Runs 3 `
  -CatalogFile "$env:LOCALAPPDATA\GravifyLab\bench-root\catalog.json"

# Official Spotify (isolated client only; play intentionally excluded)
pwsh -NoProfile -File docs/bench/measure.ps1 -Target official `
  -Scenarios start,idle,page,menu,resize,minimized,tray -Runs 3
```

## Not Checked Yet

- **Quiet-PC frame times and full D durations:** `idle` (`5 min`), `play` (`5 min`), `minimized`/`tray` (`5 min`), and `browse` (`60 min`, `30 pages`) were shortened or deferred while the host had 17–46 concurrent build processes.
- **Official `play`:** not measured, silence cannot be proven.
- **Live 2000+ track playlist `scroll` on gravify:** the `scroll` verb (`<t> scroll <delta_px>`) is now implemented behind `feature = "silent"` in `crates/gravify-app/src/script.rs`, ready to run once the next silent release build is delivered; Rustify's provisional `scroll` used Spotify's 50-track public *Today's Top Hits* playlist.
- **Stage E (three-hour gravify soak test):** not started yet; waiting for the updated playback-memory build and slot.
