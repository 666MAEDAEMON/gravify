# Independence from Rustify

The target is zero borrowed lines. The interface has never contained any; `gravify-engine` is the only crate in the workspace that imports `borrowed/rustify-*`.

Line counts below were measured directly from the files. "Start" is Rustify `baf7bda` as it was taken over, "29 December" the state before the first large removal, "Now" this tree. Counts in the summary table cover `src/**/*.rs`, with integration tests under `tests/` noted alongside.

## Crate summary

| Crate | From | Start (`src/*.rs`) | 29 December (`src/*.rs` / all `*.rs`) | Now (`src/*.rs` / all `*.rs`) | Removed vs 29 December (`src/*.rs`) | Status |
| --- | --- | ---: | ---: | ---: | ---: | --- |
| `rustify-core` | Rustify `baf7bda` | 21711 | 22014 / 22158 | 5589 / 5589 | -16425 | trimmed to playback transport, with the download of files from our `gravify-audio`, quality/format access, in-memory proxy, cache, loudness, and untouched `playplay` (`2190` lines); used only by `gravify-engine` and `rustify-player` |
| `rustify-player` | Rustify `baf7bda` | 5562 | 5746 / 5746 | 3359 / 3359 | -2387 | trimmed to current-track playback, next-track prefetch/crossfade, EQ/mono/normalize/output/pace; used only by `gravify-engine` |
| `rustify-audio` | Rustify `baf7bda` | 7638 | 8508 / 8610 | 6238 / 6966 | -2270 | trimmed to Ogg/FLAC decode, 6-band EQ/mono/limiter, crossfade and the transitions of a mixed playlist, resampling, loudness meter, and output selection, with key, tempo and the speed of speech from our `gravify-pitch`; used by `gravify-engine`, `rustify-player`, `rustify-core` |
| `rustify-proto` | Rustify `baf7bda` | 355 | 355 / 355 | 0 / 0 | -355 | deleted; replaced by `gravify-api` |
| **Total** | | **35266** | **36623 / 36869** | **15186 / 15914** | **-21437** | **58.5% of `src/*.rs` removed vs 29 December (56.9% vs Start)** |

Removing unreachable modules also dropped `ring` and `serde` from `rustify-core`, `serde` and `serde_json` from `rustify-player`, extra decoders from `rustify-audio`, and 4 packages from `Cargo.lock` (`claxon`, `lewton`, `ogg`, `rustify-proto`).

## Remaining modules

### `borrowed/rustify-core`

| File | Start | 29 December | Now | Still used by | Why it is still here | Replaced by (owner) |
| --- | ---: | ---: | ---: | --- | --- | --- |
| `src/playplay/*` (`block.rs`, `cipher.rs`, `mod.rs`, `nested.rs`, `pcode.rs`, `tables.rs`) | 2190 | 2190 | 2190 | `rustify-core::spclient` | Unchanged byte-for-byte (`614fb42701f81d7232ef29a6499a3e076fb69bbd`). Derives PlayPlay audio keys and decrypts streams. | See *Playback keys* below. |
| `src/spclient.rs` | 2140 | 2355 | 1748 | `gravify-engine::{borrowed, loader}`, `rustify-player` | Extended-metadata audio file lookup, `AudioQuality` selection, track relinking/alternatives, client token, format-access cache, 429 `license_rest`, and PlayPlay license call. | `gravify-api::loading`, `gravify-audio::download` and `gravify-engine::{loader, formats}` (done for `OwnDeck`); the license call and the decryption remain, see *What is left for `OwnDeck`*. |
| `src/client.rs` | 301 | 544 | 410 | `rustify-core::spclient`, `rustify-player` | Authenticated spclient HTTP calls with 401/429 handling through `proxy::client_builder`. Files come through `gravify-audio::download`. | `gravify-api::loading` and `gravify-audio::download` (done for `OwnDeck`). |
| `src/proxy.rs` | 344 | 359 | 361 | `gravify-engine::borrowed`, `rustify-core::client` | In-memory-only proxy settings (`choose`, `current`, `client_builder`) so credentials never touch a second file. | `gravify-api::proxy` once `rustify-core` is retired. |
| `src/cache.rs` | 485 | 488 | 333 | `gravify-engine`, `rustify-core::spclient`, `rustify-player` | Quality-tagged on-disk LRU cache of decrypted audio files (`AudioCache`). | `gravify-audio::songs` (done for `OwnDeck`), which reads and writes the same folder. |
| `src/loudness.rs` | 242 | 242 | 221 | `gravify-engine::borrowed`, `rustify-core::spclient`, `rustify-player::level` | Parses track/album loudness from extended metadata, computes gain for `VolumeLevel`, caches `loudness.tsv`. | `gravify-api::files` + `gravify-audio::levels` (done for `OwnDeck`). |
| `src/proto.rs` | 122 | 122 | 122 | `rustify-core::{spclient, loudness}` | Minimal protobuf wire encoder/decoder for `spclient.rs` and `loudness.rs`. | `gravify-api::wire` (`gravify-api`). |
| `src/auth.rs` | 823 | 431 | 94 | `gravify-engine`, `rustify-core::client`, `rustify-player` | Thin `TokenSource`/`AuthSession` bridge passing access tokens from `gravify-api::SessionManager` into `rustify-core` without touching refresh rotation. | Deleted when `rustify-core` and `rustify-player` are retired (`gravify-engine`). |
| `src/error.rs` | 49 | 76 | 72 | `rustify-core`, `rustify-player`, `gravify-engine::source` | Error type for `rustify-core` and `rustify-player`. | `gravify-api::ApiError` and `gravify-audio` errors. |
| `src/lib.rs` | 40 | 43 | 20 | `gravify-engine`, `rustify-player` | Crate root and re-exports. | Deleted with `rustify-core`. |
| `src/catalog.rs` | 5110 | 5110 | 18 | `gravify-engine`, `rustify-player` | Minimal `Track { uri, label, duration_ms, playable }` struct passed to `rustify-player`. | `gravify-model` + `gravify-audio::Request` (`gravify-engine`). |

Deleted from `rustify-core`: `actions.rs` (851), `canvas.rs` (49), `discord.rs` (988), `dj.rs` (494), `downloads.rs` (848), `feed.rs` (233), `friends.rs` (592), `local_files.rs` (941), `login.rs` + `login/{dpapi,keychain}.rs` (1197), `lyrics.rs` (753), `lyrics_timing.rs` (236), `mix.rs` (636), `moods.rs` (137), `pathfinder.rs` (322), `podcast.rs` (621), `readings/` (564 + binary dictionaries), `time_zone.rs` (77), `user_data.rs` (515), `tests/uninitialized_config.rs` (123), `tests/conflicting_identity.rs` (21). Device ID persistence uses `gravify_engine::connect::publish::device_id` as the single source; liked songs in `playback_probe` moved to `gravify-api::SpotifyClient::liked_songs`.

### `borrowed/rustify-player`

| File | Start | 29 December | Now | Still used by | Why it is still here | Replaced by (owner) |
| --- | ---: | ---: | ---: | --- | --- | --- |
| `src/lib.rs` | 4425 | 4599 | 2778 | `gravify-engine::borrowed` | Background playback worker behind `BorrowedDeck` (play/pause/seek/load-paused/volume/pace/EQ/normalize/output/crossfade blend/relink/error-skip/load-timeout). Queue, shuffle, repeat, and autoplay already live in `gravify-engine`. | `gravify-audio::player` + `gravify-engine::own::OwnDeck`. |
| `src/loader.rs` | 375 | 384 | 409 | `rustify-player` | Tokio download/prefetch coordinator joining urgent loads with background prefetches. | `gravify-audio::stream` + `gravify-audio::player`. |
| `src/slow.rs` | 0 | 0 | 79 | `rustify-player` | Ours. Decides when the next songs are fetched one quality lower, and when one higher again. | `gravify-engine::service`, which has the same rule. |
| `src/level.rs` | 108 | 108 | 93 | `rustify-player` | Selects track/album normalization gain and measures uncached files from disk via `StreamDecoder::cached`. | Loudness normalization in `gravify-audio`. |

Deleted from `rustify-player`: `ab_repeat.rs` (163), `paces.rs` (68), `preview.rs` (365), `transpose.rs` (59), plus unreachable queue/shuffle/repeat/autoplay/mix-editor/clip/lyrics/Connect code inside `src/lib.rs`.

### `borrowed/rustify-audio`

| File | Start | 29 December | Now | Still used by | Why it is still here | Replaced by (owner) |
| --- | ---: | ---: | ---: | --- | --- | --- |
| `src/playback.rs` | 2661 | 3215 | 3187 | `rustify-player`, `gravify-engine` (`outputs`, `usual_output`, `set_silent_output`) | `cpal` device listing/selection/output, silent lab clock, crossfade handover (`Mix`), a song that starts at the speed of another one and glides back, splice smoothing, and sample ring. | `gravify-audio::{output, wasapi, device, ring, player}`. |
| `src/local.rs` | 1177 | 1177 | 480 | `rustify-player`, `rustify-audio::playback` | Symphonia decoder for the songs of the service (Ogg Vorbis, FLAC) and for files on this PC (also MP3 and AAC in MP4). | `gravify-audio::{decode, ogg, mp3, mp4}`. |
| `src/eq.rs` | 948 | 1129 | 520 | `rustify-audio::{playback, loudness}`, `rustify-player`, `gravify-engine::borrowed` | 6-band peaking equalizer, mono summing, peak limiter, and `Biquad`/`State`, shared with the ITU-R BS.1770 meter and the filters of a transition. | `gravify-audio` equalizer (already implemented; switch in a follow-up, not this merge). |
| `src/growing.rs` | 357 | 357 | 438 | `rustify-core::spclient`, `rustify-player`, `rustify-audio::local` | Growable file/memory reader for decoding while downloading (`GrowingAudio`). | `gravify-audio::stream`. |
| `src/mix.rs` | 919 | 919 | 817 | `rustify-audio::playback`, `rustify-player`, `gravify-engine::{borrowed, mix}` | `Blend` and what plays it, frame by frame: see *Playlist mixing* below. | `gravify-audio::transition` and `gravify-engine::own_mix`, written from `docs/spec/audio.md`, section 11. |
| `src/loudness.rs` | 126 | 126 | 124 | `rustify-player::level` | ITU-R BS.1770 loudness meter (sharing `Biquad`/`State` from `eq.rs`). | `gravify-audio` level/loudness (already implemented; switch in a follow-up, not this merge). |
| `src/ogg.rs` | 222 | 222 | 117 | `rustify-audio::local` | Skips leading Spotify Ogg metadata pages and trims trailing padding. | `gravify-audio::ogg`. |
| `src/resample.rs` | 0 | 68 | 104 | `rustify-audio::playback` | 160-tap windowed-sinc fixed-rate resampler. | `gravify-audio::resample`, but not as it is: its shorter filter takes 2.9 dB away at 20 kHz between 44.1 and 48 kHz, this one nothing (`cargo run --release -p rustify-audio --features lab --example wh_converter quality`). |
| `src/pulse.rs` | 238 | 245 | 242 | `rustify-audio::playback` | Output through the PulseAudio protocol on Linux, which PipeWire serves too: list of devices, choice, default device that moves, name of the program and the song in the mixer. | `gravify-audio::pulse`. |
| `src/alone.rs` | 0 | 0 | 122 | `rustify-audio::playback` | Ours. Exclusive use of a device on Windows, through `gravify-audio`'s ring and WASAPI output. Not compiled with `lab`. | Deleted with `rustify-audio`. |
| `src/lib.rs` | 40 | 100 | 26 | `gravify-engine`, `rustify-core`, `rustify-player` | Crate root and re-exports. | Deleted with `rustify-audio`. |
| `tests/silent_clock.rs` | 0 | 64 | 73 | `cargo test -p rustify-audio --features lab` | 5-second silent output real-time drift check. | `gravify-audio` silent output tests. |

Deleted from `rustify-audio`: `flac.rs` (26), `pitch.rs` (549), `spectrum.rs` (138), `speech.rs` (118), `text.rs` (119), `tests/uninitialized_identity.rs` (38), plus unused `AudioIdentity`, `EqEffect` DSP effects, 12-band pro EQ, and `PlayerInner::Full`.

#### Playlist mixing

`gravify-engine::mix` turns the transition that the service sends into a `Blend`, and the borrowed output plays it. For
that these parts stay, all of them used by a transition the service can send:

- `mix.rs`: ten volume shapes, eight ways to change the bass over, ten filter sweeps, the hand-drawn curves of all
  three, echo, reverb, the repeated phrase of the outgoing song (`Phrase`), and `Tempo`, which lets the incoming song
  keep to the beat of the outgoing one and then glide back to its own speed.
- `eq.rs`: the low-pass and the high-pass filter, 30 lines.
- `playback.rs`: reading a song at a speed that changes, and playing the phrase.

It was not written anew, because it is about 600 lines that run inside the borrowed output, frame by frame. A second
version in `gravify-engine` would need the same places in that output, and goes away with it. The one to write is in
`gravify-audio`, for its own output, and it is there now: `gravify-audio::transition` with all ten volume styles, the
equalizer and filter styles, curves drawn by hand, echo, reverb, noise, phrases and tempo. It was written from
`docs/spec/audio.md`, section 11, without a look at `mix.rs`; where the two sound different is written down there.

What only the editor of Rustify needed is gone: changing a transition while it is heard, trying one out, the lists for
its menus, `EqBlend::Rise`, a tempo or a key chosen for a song, and `pitch.rs`. (Key and tempo came back as an extension
of ours: `docs/spec/key-and-tempo.md`. The borrowed player only asks for the setting of each song.) Before the merge 2970 combinations of
shapes, curves and effects were rendered with the old and the new `mix.rs`, and all samples were the same.

### `borrowed/rustify-proto`

Deleted completely (355 lines: `endpoints.rs`, `graphql.rs`, `lib.rs`, `web_graphql.rs`). All GraphQL and spclient endpoints live in `gravify-api`.

## What stands in the way of removing the rest

Both `BorrowedDeck` (the default) and `OwnDeck` (`GRAVIFY_ENGINE=own` at start) are compiled into the normal build.
`OwnDeck` plays files on this PC, openly hosted episodes, and through `gravify_engine::service` songs of the service and its own
episodes. What it asks the service for, the download, the folder of songs, the loudness and the choice of a format are our
own code (`gravify_engine::loader`, `docs/spec/audio.md`, sections 3.1 and 3.2). `tests/loaders.rs` compares it with the borrowed loader.
Where the two players differ is in section 10 there.

### To do before `OwnDeck` becomes the default

- **Linux: a sound server that hangs can block the window at the start.** `start_player` runs on the thread of the window,
  and our output waits there for the answers of PulseAudio until its time is up. The borrowed player reads the list of
  devices on a thread of its own. Read in the code, not seen in the running program. Planned for after 0.9.0.

### What is left for `OwnDeck`

Exactly this of `borrowed/` still runs when a song of the service plays with our player:

| What | Used by | Why |
| --- | --- | --- |
| `rustify-core/src/playplay/*` | `spclient::open_file` | Keys and decryption. Unchanged |
| `rustify-core/src/spclient.rs`: `open_file`, `playplay_license`, `license_rate_limited`, `license_rest`, `decrypt_into`, `Chunk`, `Chunks`, `SpClient::with_device_id`, and what these use: `shared_license_cooldown`, `engine_error`, `DEFAULT_LICENSE_COOLDOWN`, `DECRYPT_AT_ONCE`, `PLAYPLAY_APP_VERSION`, `PLAYPLAY_USER_AGENT`, `SPCLIENT_BASE` | `loader::BorrowedLicense` | The license call, its pause after a 429, and what feeds the decryption. `open_file` only passes on |
| `rustify-core/src/{client,auth,error,proxy,proto}.rs`, those parts that the license request goes through | the same | It is sent with the borrowed HTTP client, access token and proxy |
| `rustify-audio/src/growing.rs` | `loader`, `service::BorrowedGrowing` | The decryption writes into a `GrowingAudio` |
| `rustify-audio/src/local.rs`: `StreamDecoder::cached`, with `ogg.rs` | `service` | Before a kept file is deleted as damaged, the borrowed player has to fail on it as well, because it uses the same folder |

Not used by it any more: `rustify-core/src/{cache,loudness,catalog}.rs`, and in `spclient.rs` and `client.rs` metadata, other
releases, client token, storage address, download, format access and quality.

### On the day the borrowed deck goes

- All of `borrowed/rustify-player`, and `gravify-engine/src/{borrowed,mix}.rs` except `borrowed::use_proxy`.
- All of `borrowed/rustify-audio` except `growing.rs`. The check with `StreamDecoder::cached` in `service.rs` goes too: a file that ours
  cannot play is damaged then.
- `rustify-core/src/{cache,loudness,catalog}.rs`, and what the table above does not name in `spclient.rs` and `client.rs`.
- `tests/borrowed_backend`, `tests/both_decks.rs`, `tests/mixed_decks.rs` and the comparing half of `tests/loaders.rs`.

What stays after that is the table without its last row.

No function of the player is missing any more for `BorrowedDeck` (`rustify-player` and `rustify-audio`) to go: the transitions
of a mixed playlist were the last one. What has to happen first:

1. **Live device and live service verification**: `OwnDeck` with `Service` has been verified on the silent clock against made-up
   Ogg, FLAC, MP3, and WAV files with a fake loader, and its loader against a made-up service, not yet against live endpoints or a physical sound device. The same
   holds for its transitions, which nobody has listened to yet. Many of them sound different from the ones people know from
   the borrowed player.
2. **What still uses the two crates besides `BorrowedDeck`**: the table above, and `outputs.rs` and `lib.rs`, which ask
   `rustify-audio` for the devices of the borrowed player, and `mix.rs`, which makes its `Blend`. These go away with it.
3. **Playback keys (`borrowed/rustify-core/src/playplay` and license/decryption in `spclient.rs`)**: even after `rustify-player`
   and `rustify-audio` are retired, playing encrypted Spotify streams still depends on the untouched license and key path in
   `rustify-core`.

## Playback keys

`borrowed/rustify-core/src/playplay` stays unchanged and isolated for now. Its data is CC BY-NC-SA 4.0.

librespot 0.8.0 was considered as a replacement on 2026-12-29 and is not one at the moment: its audio key request
is refused for a growing number of accounts, and Spotify has said that the device type it relies on is being phased
out ([librespot #1649](https://github.com/librespot-org/librespot/issues/1649)). On our account it still worked that day.

## Notes on measurements

- Release binary size and clean release build time before vs after were not measured on this branch.
