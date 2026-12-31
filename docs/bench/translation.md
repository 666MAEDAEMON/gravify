# Lyric translation on Windows

The full lyrics page uses Spotify’s matching alternative first. With no match, the default is on-device translation. Settings lets the listener choose a different service deliberately. The language starts at the Windows locale. A model download contains no lyric text. The optional services receive the unique lines and the language pair, without Spotify credentials or cookies. MyMemory may reuse submitted text publicly.

## Measurement

On 29 December 2026 the lab used an AMD Ryzen 7 7800X3D with the Windows GNU Rust toolchain. The development profile optimizes the inference crate at level 3. Each run loads one direction, checks an original sentence, then translates 50 lines on four below-normal-priority workers. Each line adds a different number to the sentence, preventing duplicate removal. This measures short lines with similar syntax. The timer starts with the model already loaded and includes starting and joining the four threads. Downloads, the result cache and UI painting are outside the timer.

Windows process counters report private bytes while the model is loaded, peak commit since the process started, and private bytes immediately after dropping it. Model weights and the per-batch workers are released on completion. For a pivot the first direction is released before loading the second. The runtime keeps an 8 MiB disk cache indexed by track, source, target, provider and the hash of the full sequence of lines. On Windows, DPAPI protects settings and cached lines.

One run with AVX2 on the shared lab machine gave the following values. Download sizes include vocabulary and shortlist. The slowest 50-line batch took 240.2 ms and the entire process peaked at 97.5 MiB, including temporary weight loading buffers. Immediately after release it used at most 3.3 MiB. Timings vary with other builds on the machine.

| Direction | Download MB | Load and first line ms | 50 warm lines ms | Loaded MiB | After drop MiB |
| --- | ---: | ---: | ---: | ---: | ---: |
| en → tr | 15.1 | 114.2 | 115.9 | 26.6 | 2.6 |
| tr → en | 15.2 | 57.1 | 101.4 | 28.1 | 3.2 |
| es → en | 26.2 | 97.3 | 218.8 | 42.8 | 2.6 |
| de → en | 25.4 | 90.1 | 240.2 | 43.4 | 3.0 |
| ja → en | 38.1 | 120.6 | 221.9 | 64.6 | 3.1 |
| ko → en | 37.2 | 125.6 | 170.9 | 63.9 | 3.2 |
| en → ja | 36.2 | 117.3 | 239.8 | 59.5 | 3.2 |

## Original quality probes

| Direction | Source | Greedy output |
| --- | --- | --- |
| English → Turkish | The little blue boat is waiting near the bridge. | Küçük mavi tekne köprünün yakınında bekliyor. |
| Turkish → English | Küçük kedi pencerenin önünde uyuyor. | The little cat is sleeping in front of the window. |
| Spanish → English | La tienda de mi barrio abre a las nueve. | My neighborhood store opens at nine. |
| German → English | Am Montag bringe ich das Fahrrad zur Schule. | On Monday I'll take the bike to school. |
| Japanese → English | 昨日、駅の近くで赤い傘を買いました。 | I bought a red umbrella near the station yesterday. |
| Korean → English | 내일 아침에 공원에서 만나요. | See you in the park tomorrow morning. |
| English → Japanese | We planted three trees in the garden. | 庭に三本の木を植えました。 |

The runtime test also downloaded and verified es → en and en → tr from Mozilla into a temporary directory. It returned “Mahalle dükkanım dokuzda açılıyor.” for the Spanish sentence above. Two copies shared a result, the musical marker remained untouched, and the second request succeeded from the cache after deleting both models. No lyric text was sent to a web service.

The Korean output omits the explicit subject, which is natural in this invitation. The German output renders bringing a bike as taking it. These are smoke tests of meaning, without a corpus score or a claim about poetry. Language detection uses script and common-word hints only when the service omits the language. Ambiguous short text can remain unidentified.

## Reproduction

Use PowerShell in the project root. The first ignored test populates the lab folder from the public model registry and verifies each file. The second runs locally. The third uses a temporary directory to exercise downloads, an English pivot, duplicate removal, deletion and a cache hit.

```powershell
$queue = 'C:\Projects\gravify-ref\tools\cargo-q.ps1'
$env:CARGO_INCREMENTAL = '0'
pwsh -NoProfile -File $queue test -p gravify-runtime --lib prepare_translation_benchmark -- --ignored
$env:GRAVIFY_BENCH = '1'
pwsh -NoProfile -File $queue test -p gravify-translate --lib tests::real -- --ignored --nocapture
pwsh -NoProfile -File $queue test -p gravify-runtime --lib verified_download_pivot_repeat_delete_then_cached -- --ignored --nocapture
```

## Format sources and limits

- [Mozilla Translations model catalog](https://storage.googleapis.com/moz-fx-translations-data--303e-prod-translations-data/db/models.json) and [Firefox Remote Settings](https://firefox.settings.services.mozilla.com/v1/buckets/main/collections/translations-models/records) supplied the 115 pinned directions in [models.txt](../../crates/gravify-translate/models.txt). For each pair, choose the smallest released tiny, base-memory or base model with an exact uncompressed weight hash match. Join the other files on language pair and version. Every asset has a name, uncompressed byte count, SHA-256 digest and relative gzip URL. New releases require a catalog refresh.
- [Marian binary serialization](https://github.com/marian-nmt/marian-dev/blob/master/src/common/binary.cpp), [transformer](https://github.com/marian-nmt/marian-dev/blob/master/src/models/transformer.h) and [SSRU cell](https://github.com/marian-nmt/marian-dev/blob/master/src/rnn/cells.h) informed the reader and network. Rust inference uses signed int8 matrix products, AVX2 selected at runtime or a scalar fallback, eight attention heads, post-normalization, ReLU, SSRU decoding and greedy selection.
- [Bergamot](https://github.com/browsermt/bergamot-translator) and [SentencePiece’s schema](https://github.com/google/sentencepiece/blob/master/src/sentencepiece_model.proto) describe the shortlist and vocabulary formats. The Rust tokenizer implements NFKC whitespace handling, unigram segmentation, BPE and byte fallback. Other normalization policies and architectures can require additional work. Only the measured directions above have been exercised individually.
- Optional provider contracts come from [MyMemory](https://mymemory.translated.net/doc/spec.php), [DeepL](https://developers.deepl.com/api-reference/translate) and [LibreTranslate](https://docs.libretranslate.com/api/operations/translate/). External service quotas and actual account behavior require separate checks.
