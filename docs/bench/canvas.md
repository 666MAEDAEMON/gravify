# Canvas decoding on Windows

29 December 2026. gravify decodes with D3D11 and falls back to software.
Since 30 December it does so on the device of the window and copies nothing to memory, see
[the renderer](renderer.md#the-canvas). The numbers here are from before.

The whole app decided this, not the isolated test below. Release build, 1600 × 900, silent, the same
cached song with its real 720 × 1280 clip in the panel, 30 seconds from second 20 to 50:

| Reader | Processor, one core | Private MiB | Working set MB |
| --- | ---: | ---: | ---: |
| D3D11 | 12% | 273 to 280 | 195 to 202 |
| Software | 38% | 231 to 234 | 218 to 225 |

Without a clip the same app needs about 160 MiB private while it plays. Other builds kept the
computer busy, so the processor numbers are for comparing the two rows only.

The isolated test uses a small generated clip (360 × 640). There both readers need the same time,
which does not hold for real clips.

## Results

Medians of three runs. The private memory columns show the increase over each process's own
baseline, in MiB. Thread counts include the entire process before playback, while playing and
ten seconds after hiding. GPU columns are per-process DXGI local and nonlocal usage in MiB.

| Reader | Frames/s | One CPU | Playing | Hidden 10 s | Threads | GPU playing | GPU hidden |
| --- | ---: | ---: | ---: | ---: | --- | --- | --- |
| D3D11 manager | 30.14 | 5.69% | 86.54 | 8.46 | 9 / 29 / 12 | 14.75 / 18.57 | 0 / 0 |
| Software | 30.12 | 5.69% | 16.71 | 2.21 | 9 / 25 / 11 | 0 / 0 | 0 / 0 |

Raw process private bytes. The last playing sample equaled the highest sample in each run.

| Run | Reader | Baseline | Playing | Hidden 10 s | One CPU | Frames/s |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| 1 | D3D11 | 4591616 | 95178752 | 13459456 | 5.69% | 30.13 |
| 1 | Software | 4960256 | 22482944 | 6320128 | 5.69% | 30.16 |
| 2 | D3D11 | 4743168 | 96993280 | 12513280 | 5.69% | 30.14 |
| 2 | Software | 4751360 | 22396928 | 7426048 | 5.10% | 30.12 |
| 3 | D3D11 | 4812800 | 95551488 | 14589952 | 2.75% | 30.17 |
| 3 | Software | 4812800 | 22274048 | 7131136 | 6.08% | 30.12 |

## Method

The test generates a silent one-second 360 × 640 H.264 clip at 30 fps with Media Foundation's sink
writer. Each path runs in a fresh process against the same file in the picture cache. This keeps
the encoder and the other decoder's initialization out of the samples. Each process starts the
replay runtime and primes the cache before taking the baseline. The measured work includes waking
the consumer, scaling to 270 × 480 and preparing RGBA pixels as for the panel. It excludes texture
upload and drawing. No window, audio, session or remote media is used.

After 30 warm-up frames the test measures 240 frames. CPU is process user plus kernel time divided
by elapsed wall time. Private bytes are sampled at each delivered frame. The test then calls
`want(None)` and keeps the player and runtime alive for ten seconds. The Canvas thread exits after
dropping the reader, stream and device references, calling `MFShutdown` and uninitializing COM.
The test checks that the worker and its pending frame are gone. Some process threads and allocations
remain above baseline. These counters cannot identify their owners.

The software decoder reported one worker via `ICodecAPI` in all three runs. Both paths read one
sample at a time and keep one output slot. Media Foundation owns its internal reference surfaces.
Low latency is enabled only with D3D11. In software it dropped frame 30 at the end of this clip.
The timing regression checks every timestamp across four loops.

Build with the project wrapper and run the resulting test binary at normal priority. Repeat the last
command three times. The wrapper lowers its children's priority, which skewed earlier timing runs.

```powershell
$env:CARGO_INCREMENTAL = '0'
pwsh -NoProfile -File C:\Projects\gravify-ref\tools\cargo-q.ps1 test -p gravify-video --features ui --config profile.dev.package.gravify-video.opt-level=2 --no-run
$test = Get-ChildItem target/debug/deps/gravify_video-*.exe | Sort-Object LastWriteTime -Descending | Select-Object -First 1
& $test.FullName --ignored --exact tests::canvas_memory --nocapture
```
