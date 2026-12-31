# UI Library Decision: `vendor/rust-glass`

## Decision

gravify uses **`vendor/rust-glass`** (Direct3D 11 on Windows, wgpu elsewhere, see [the comparison](bench/renderer.md), + `cosmic-text` + `winit` + `AccessKit`, immediate mode, vendored in-tree) for `crates/gravify-ui`, `crates/gravify-app`, and `crates/gravify-lab`.

## Benchmark Summary (2560x1440, RTX 3090, 5,000-Row Track List, Offscreen)

13 interleaved release rounds on `NVIDIA GeForce RTX 3090` (details and raw logs in `docs/bench/ui-library.md`). Budget for 240 Hz is **4.167 ms/frame**.

| Metric (median across 13 interleaved runs) | `rust-glass` (Vulkan) | `rust-glass` (DX12) | `iced 0.14.0` (Vulkan) | `gpui 0.3.0` |
| --- | --- | --- | --- | --- |
| Scroll CPU p50 / p95 / p99 (ms) | **0.96 / 2.33 / 3.56** (min p99 `1.02`) | **1.14 / 2.11 / 3.58** (min p99 `1.17`) | 1.38 / 3.19 / 4.80 (min p99 `3.16`) | Build failed (stable 1.98) |
| GPU frame time p50 / p95 (ms) | **0.20 / 0.20** | 0.31 / 0.32 | N/A | N/A |
| Cold start to 1st frame (ms) | **392** | 1,346 | 957 | N/A |
| Idle CPU / Idle draws nothing | **0.00% / Yes** | **0.00% / Yes** | 0.00% / Yes | Yes (DWM WM_PAINT) |
| RAM Private Working Set / Private Bytes (MiB) | **56.1** / 154.6 | 131.3 / 300.4 | 65.6 / **135.4** | N/A |
| RTX 3090 Local VRAM (MiB) | 75.8 (w/ blur targets) | 121.9 (w/ blur targets) | **44.9** (no blur) | N/A |
| Release binary size (MiB) | **9.52** | **9.52** | 9.88 | N/A (638 crates) |

- **`rust-glass`** stays under the 4.167 ms 240 Hz budget even at p99 under 100% host CPU load (and sits at ~0.85-1.17 ms CPU + 0.20-0.31 ms GPU under light contention) while running a live Gaussian backdrop blur pass.
- **`iced 0.14.0`** exceeded 4.167 ms at p99 (`4.80 ms`) even without blur, lacks AccessKit, backdrop blur, letter spacing, variable-height virtual lists, and tray GPU sleep.
- **`gpui 0.3.0`** failed to compile on stable Rust 1.98 (`error[E0658]: use of unstable library feature 'drop_guard'`, `#144426`), pulls 638 crates, has no Windows D3D11 headless renderer (`gpui_platform::current_headless_renderer()` returns `Ok(None)` on Windows), and lacks letter spacing, element backdrop blur, and >2-stop gradients.
- **Ruled out by reading (not built):** **egui** (no HarfBuzz/RTL/variable fonts, CPU triangle tessellation, no blur/multi-stop gradient shaders), **Slint** (`.slint` DSL clashes with plain-struct model rendering; GPLv3/commercial licensing), **Floem** (immature Windows chrome/IME/AccessKit/blur), **Xilem/Vello/Blitz** (pre-alpha, missing IME/AccessKit/custom frame), **WebView2/CEF/Tauri** (Chromium memory footprint).

## Spotify Parity Matrix & Weak Points

| Requirement | `rust-glass` | `iced 0.14.0` | `gpui 0.3.0` |
| --- | --- | --- | --- |
| Custom font file (WOFF2 via `wuff`), weights, letter spacing, line height, subpixel pos | `cosmic-text` + `add_font`; **needs** exposed `letter_spacing`, exact `line_height_px`, arbitrary numeric `wght` | `cosmic-text`; **missing** `letter_spacing` | DirectWrite; **missing** `letter_spacing` |
| Grayscale text AA (Chromium-like) | Yes (`swash` grayscale atlas) | Yes (`cryoglyph` grayscale) | Yes (DirectWrite grayscale mode) |
| Per-corner radii, soft shadows, multi-stop gradients, blur | Shadows + Gaussian blur + mip blur (`soft_image`) built in; **needs** per-corner radii & >2-stop gradients | Per-corner, shadows, 8-stop gradients; **missing** blur | Per-corner, shadows; **missing** >2-stop gradients & element blur |
| Variable-height virtual lists | Fixed-height `show_rows`; **needs** variable-height prefix-sum helper | **Missing** built-in virtual list | Yes (`list()` with `SumTree`) |
| Custom window frame + Windows Snap | `decorations(false)`; **needs** `WM_NCHITTEST` + `WS_THICKFRAME` | Same winit limitation | Built-in `WM_NCHITTEST` + Snap Layouts |
| Middle click & precise wheel deltas | **Drops** `MouseButton::Middle` in `app.rs` & smooths Win `PixelDelta` | Yes | Yes |
| IME & Accessibility (UIA) | Both built in (`AccessKit 0.25`, `Ime::Preedit/Commit`) | IME yes; **no AccessKit** | Both built in (`AccessKit 0.24`) |
| Multiple windows | Single window in `Host`; **needs** multi-window map | Yes (`daemon`) | Yes |
| Tray hiding freeing GPU memory | Built in (`App::sleep`/`awake` drops `Renderer`, 1x1 surface, clears atlas) | Must close/reopen window | Must close/reopen window |
| Scale factors 100%-200% | Built in (`pixels_per_point` + zoom) | Yes | Yes |

## What We Must Patch in `vendor/rust-glass` (and Cost)

1. **Middle mouse button events** (`Event::MiddleDown/Up`, `Input::middle_clicked`, `Response::middle_clicked`, `app.rs` forwarding) — **~40 LoC, done in this branch**.
2. **Headless RTX 3090 / adapter selection** (`Headless::new` hardcoded `low_power: true`, selecting AMD iGPU; honor `WGPU_POWER_PREF` and add high-performance headless option) — **~20 LoC, done in this branch**.
3. **Exact typography controls** (`TextStyle::letter_spacing`, `line_height_px`, arbitrary `u16` weight + variable `wght` axis in `text.rs`) — **~80 LoC (low)**.
4. **Per-corner radii** (`Corner::PerCorner([f32; 4])` in `material.rs`, `ShapeInst`, `common.wgsl`) — **~60 LoC (low)**.
5. **Multi-stop linear gradients** (up to 8 stops in `paint.rs` + `shape.wgsl`) — **~100 LoC (low)**.
6. **Windows precise wheel deltas** (preserve `PixelDelta` as `ScrollPrecise` on Windows and honor `SPI_GETWHEELSCROLLLINES`) — **~25 LoC (low)**.
7. **Variable-height virtual list** (prefix-sum / Fenwick height table over `ScrollArea`) — **~120 LoC in `gravify-ui` or `widgets/scroll.rs` (low)**.
8. **Custom window frame with Windows 11 Snap** (`WM_NCHITTEST` subclass keeping `WS_THICKFRAME` + `HTCAPTION`/`HTMAXBUTTON`) — **~200 LoC in `app.rs`/`gravify-app` (medium)**.
9. **Multiple windows** (`Host` refactor from `live: Option<Live>` to `HashMap<WindowId, Live>` sharing one `Gpu`) — **~300 LoC in `app.rs` (medium)**.
10. **Lazy glass capture / Vulkan-or-DX12 VRAM tuning** (allocate blur mip chain only when glass/blur commands exist; revisit default Windows backend given Vulkan's 56 MiB PWS / 76 MiB VRAM vs. DX12's 131 MiB PWS / 122 MiB VRAM) — **~100 LoC (low-medium)**.
