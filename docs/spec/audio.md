# Audio Engine Specification

What the official client does with the files of a song and with the sound settings, and what `gravify-audio` does.

**Evidence.** Client 1.3.14.3042. `JS n` is a module of the desktop interface, read in the lab copy. `native` means protobuf
descriptors, request paths and preference names stored in `Spotify.dll`; they show that something exists and what it is called, not
how it behaves. **Everything below is read, nothing was confirmed in the running client**, unless a line says otherwise.
Requests were never sent by us.

## 1. Files of an item

| What | Source |
| --- | --- |
| Recorded answers of `metadata/4/track` carry `restriction`, `alternative` and `audio_formats` (original ids only), but no list of files | recorded snapshot, three answers |
| `POST /extended-metadata/v0/extended-metadata`, body `BatchedEntityRequest`; kinds `AUDIO_FILES` = 5, `TRACK_V4` = 10, `EPISODE_V4` = 12 | native, `extended_metadata.proto`, `extension_kind.proto` |
| `AUDIO_FILES`: files (1), loudness and true peak of the song (2) and of the album (3), id of the recording (4) | native, `audio_files_extension.proto` |
| `Track`: restrictions 11, files 12, alternatives 13. `Episode`: files 12, restrictions 75, plain address 83 | native, `metadata.proto` |
| Format numbers 0, 1, 2 = Ogg Vorbis 96, 160, 320; 3 to 7 MP3; 8 and 9 AAC 24 and 48; 16 FLAC; 18 to 20 xHE-AAC; 22 FLAC 24 bit | native, `metadata.proto` |

**Ours** (`gravify-api/src/files.rs`): one request for up to many items with both kinds. An item without files gives way to its first
alternative that has some. Ours sends no country, as the value the client puts there is unknown. Unconfirmed: whether the answer
already depends on the country of the account.

## 2. Addresses

`GET /storage-resolve/v2/files/audio/interactive/{format}/{file}` with `version`, `product`, `platform` and `alt=json`. The answer
has several `cdnurl` and a `ttl`. An address is given up 120 s before its `ttl` ends. After a 403 new ones are asked for. 429, 5xx
and broken connections are tried again. Source: JS 63377, which belongs to the web player inside the interface. The native player
names the same path (native); its parameters are unconfirmed.

**Ours** (`gravify-audio/src/stream.rs`):

- Pieces of 128 KiB, three ahead of the listener, then the rest in requests of four pieces with 0.4 s between them, as long as there
  is a cache on the disk. Without one only what is needed soon is loaded.
- A jump cancels calm loading and loads the new place first.
- When an address fails, the next one is used; when all were tried, or one is refused, new ones are asked for. Six failures in a row, or
  fresh addresses that are refused as well, end the attempt. Waiting doubles from 0.5 s to 10 s; `Retry-After` is respected up to 60 s.
- Files on the disk stay exactly as they were received, so what came encrypted stays encrypted. Keys are never written. Each
  piece has a checksum. A file gets its name only when it is complete. The one that was not used for the longest time goes first.

## 3. Keys

A file is encrypted with AES or not at all (native, `media_manifest.proto`: `NONE`, `AES`). We read AES-128 in counter mode, as the task
said; the mode is unconfirmed.

`gravify-audio` can read a file when somebody gives it a key, and an invented key in the tests shows that it does. **No key ever comes
from our code.**

`gravify-engine/src/own.rs` plays what is on a `Shelf`, a trait that gives the bytes of an item. There are three:

- **Files on this PC** (`local.rs`), for `spotify:local:{artist}:{album}:{title}:{seconds}`. The parts are encoded as in a web form
  (spaces are `+`). The folders of the settings are read when such a song is wanted for the first time, and again when one is not
  found, at most every 30 s. They are compared as in the lists, see "Your Episodes and Local Files" in `api-requests.md`. A file without a
  title goes by its file name. The names of its settings are in `settings.md` 2.7. Kinds: mp3, m4a, mp4, aac,
  flac, ogg, wav.
- **Hosted episodes**, those whose metadata carry a plain address.
- **Songs of the service and its own episodes** (`service.rs`, `loader.rs`). Our own requests, download and cache, section 3.1 and
  3.2. Only the license and the decryption are those of the borrowed code. We get the bytes as they arrive.

Everything else fails at once with "this engine cannot play it".

**What the service is asked for.** At most what the borrowed player asks for, checked by `tests/service_requests.rs`:

- A song has one load, whoever wants it: the one that plays, the next one, a repeat. It is known before the first request leaves, and
  it stays the same when the quality changes meanwhile. What is on the disk is not asked for.
- A song that somebody chose and left stops loading. One that was fetched ahead goes on into the cache.
- In a pause nothing is asked for, so a song that is only shown after the start costs nothing until somebody presses play.
- The next song is fetched once for each song, when the current one is complete and was heard for 1.5 s, unless it is longer than ten
  minutes. If it changes after that, the new one waits until 12 s before the end, or 20 s before a crossfade. Without gapless and
  without a crossfade it waits until its turn comes, like a song of more than ten minutes. After a song that failed nothing is fetched ahead.
- A next song that failed is tried once more when its turn comes, and not before.
- While the service wants a rest (429), nothing is asked. After it the song is tried once.
- A kept file that neither player can open is deleted and fetched again, once. One that only ours cannot play stays, and the song
  fails.

### 3.1 The requests for one song

Written down from the borrowed loader on 2026-12-30, so that ours asks for the same. `tests/loaders.rs` compares both at the socket.
Ours asks for less in two cases, is more careful in two others, and asks once more after a failure that passes. They are listed at the end of this section.
Every request of the first table carries the access token. When the answer is 401 the token is replaced once, and if there is a new
one the request is sent once more.

What the song is, its client token, its address and its license are asked for a second time after 0.3 s when there was no connection
or it broke, and after a 408, 500, 502, 503 or 504. A second failure is the last word. Any other answer is taken as it is, and so is a
client token that did not come within its 30 s. A 401, 403 or 429 counts as that also when the connection broke behind it. The file itself goes on by its own rules, see point 4.

| Request | Headers besides the token | Body |
| --- | --- | --- |
| Client token: `POST https://clienttoken.spotify.com/v1/clienttoken`. At the start of the program, then at most every six hours | `Content-Type` and `Accept`: `application/x-protobuf` | version, client id and device id, as in `transport/live.rs` |
| Metadata: `POST /extended-metadata/v0/extended-metadata`, one item and one kind for each request | `Content-Type` and `Accept`: `application/protobuf`, `App-Platform: Win32` | field 2: item (1), query (2) with the kind (1). Kind 5 for the files, 10 for a song |
| Another release: `GET /track-playback/v1/media/{uri}?manifestFileFormat=file_ids_mp3` | `Accept: application/json`, `App-Platform: Win32`, `Spotify-App-Version` | |
| Address of a file: `GET /storage-resolve/…` of section 2 | the same | |
| The file: `GET` of a `cdnurl`, without the token | `Range: bytes={place}-`, `Accept-Encoding: identity` | |

The order:

1. *Another release* and *files* at the same time. When the first names another song, both are looked up with kind 10, at the same time.
   If it is the same recording, that one plays, its files are asked for, and what was known is kept until the program ends.
   Otherwise the files that came are used.
2. A song needs a file, the client token and the license. The files are tried in the order of the chosen quality. When a file of
   that format was allowed before, its address and its beginning are fetched while the license is still asked for, otherwise after it.
3. License 429: a rest, for all songs, also those that are on their way and have no license yet. The number of seconds comes from the
   answer, otherwise it is 60. Another quality or another sign-in does not end it. 401: first a new access token inside the borrowed request, then a new client token, each once,
   and the same file again. 403: the next file. When all of them
   were refused, a new access token and all of them once more. When they are refused again: the other releases of section 1, field 13,
   those that are the same recording, each with its own files.
4. A download that breaks goes on from the byte where it stopped, with the next address. After the last address three more tries
   follow, 0.3 s apart. An answer that starts at another byte counts as a failure, and so does one that ends before the length that it or
   an earlier answer names. A server that knows no parts may start from the beginning again, and what is known already is left out. After 429 nothing is
   tried any more when no other connection is waited for. A new address is not asked for, also not when one has expired: then the song fails.
   - **Silence** (`gravify-audio/src/line.rs`, both players). A connection can be dead without an end: after sleep, another network, or
     a router that forgot it. When somebody has waited 3 s for a byte, the rest is asked for once more, from the next address and over a
     new connection of another client, because all requests of one client to a server may share a connection (HTTP/2). The silent one is
     not given up: whoever brings the next byte first stays, so a slow line or a server that thinks for long is
     not cut. What the other one had sent by then is lost: 11 KiB of 430 in a test with four stops of 5 s. Further
     tries come 6 s apart, and whoever was asked before is still waited for. A client that was heard where another was silent is used
     from then on.
   - **A line that pauses and lives.** Each time the silent connection goes on by itself after somebody else was asked, the next silence
     may last twice as long: 3, 6, then 12 s. That holds for the rest of the file. A hundred pauses of 3.5 s cost 2 further requests;
     pauses beyond 12 s cost one for each 12 s of silence.
   - **No network** in the middle of a song: 0.3 s between tries, then twice as long each time up to 5 s.
   - As many refusals as there are addresses and three more end the asking in that silence, and the connection that was only silent may
     still bring the rest. If it does, the refusals count as one failure from then on.
   - A 429 for a further request does not end the song while somebody is still waited for. Nobody is asked before its time is over: that
     of the answer, at least 1 s, otherwise 60 s. A date is not read, and then nothing more is asked for this file.
   - After 90 s of waiting the file is given up. The time, the failures and the refusals are counted anew after 512 KB of new bytes, not
     once for each file, and the time also when a connection that was silent goes on by itself. Time in which nobody takes the bytes does
     not count. In a pause both players go on loading, so that is rare.
5. Only the license makes all songs rest. A 429 for the files, the client token, an address or a file ends its own song, and the next one
   is asked for at once. If it comes for *another release* in step 1, the song plays as it is.
6. The client token has to come within 30 s, because all songs wait for it. The file has the limits of point 4. No other request has a
   time limit of its own. Whoever plays the song leaves when nothing comes, and that ends the request. A song that is fetched ahead goes on until somebody has chosen it and
   left.

**Where ours differs from the borrowed loader:**

- It looks whether the license rests before every license request. The borrowed one does so once for each release, so a song that is on its way
  still asks during a rest that another one has just been given.
- The search for other releases ends with a 429. The borrowed one goes on with the next release.
- The 30 s for the client token. The borrowed one waits without an end.
- A file that ends too early although the server named its length is not kept as a whole one.
- The second try after a failure that passes. The borrowed one begins the song anew instead, once, if nothing of it came and the failure
  took less than 10 s (`rustify-player/src/loader.rs`), so it also repeats what had worked. It does not do so when any answer to its
  loader since the song was begun was a 403 or a 429, also one that nobody was told of, as for the release that plays.

**Which release plays.** Each entry of `media` has an item, or is one, with a kind (`track_type`) and an address
(`metadata.uri`, or else the key of the entry). An empty item makes the whole answer worthless. Videos do not count, nor does what another
entry names as its `video_version_uri`. If the wanted song is there as `AUDIO`, it plays. Otherwise the first `AUDIO`, and without one the
wanted song or else the first entry without a kind.

**The same recording**: the same ISRC, or an artist in common and the same title. Titles are compared without what follows the first
` - `, ` (` or ` [`. If those additions differ, the lengths may be 10 s apart, unless one title says that it is a video. Case does not matter.

**Order of the formats.** What was refused goes last for one hour.

| Quality | Format numbers |
| --- | --- |
| Automatic, very high | 2, 1, 0 |
| Lossless | 22, 16, 2, 1, 0 |
| High | 1, 0, 2 |
| Normal, low | 0, 1, 2 |

One step smaller: lossless, very high, high, normal. Automatic steps down to high. Low goes up to normal, where the number of the format is the same.

### 3.2 The folder of songs

Both players use it, and each has to understand what the other left (`tests/loaders.rs`, both directions).

- `{song}.{quality}.ogg` is the decrypted file, also when it is FLAC. `{song}` is the id of a song, or the whole address of
  something else; what is not an ASCII letter, a digit, `-` or `_` becomes `_`. `{quality}` is what was asked for, not what came: `auto`,
  `low`, `normal`, `high`, `very_high`, `lossless`. A file of less than 64 bytes does not count.
- `{song}.{quality}.fmt`: the number of the format as text. Missing or unreadable means 1.
- `{song}.{quality}.{process}-{number}.tmp` while it arrives, and `….fmt.tmp` for a moment. A list below that is
  written anew as a whole has a name with `.tmp` at its end until it is complete. The `.fmt` gets its name first, then the
  song. A song that did not arrive whole is removed. One that was left behind goes after an hour without a change.
- A song is looked for under the chosen quality, and while the connection is slow also under the smaller one.
- When it is opened for playing, its time of change is set to now. After each new song, and when the limit changes, those with the
  oldest time go until the `.ogg` files fit, each with its `.fmt`. Nothing else is ever counted or removed.
- `loudness.tsv`: address, loudness and peak of the song, then of the album if it is known, separated by tabs, two decimals. The last line
  of a song counts, lines that make no sense are passed over. A new line is added only when something changed. Above 20,000 lines the
  newest 10,000 stay. Loudness has to lie from -60 to 10 LUFS and the peak from -60 to 20 dB. A song without a number of its own gets that
  of the album.
- `format-access-{16 hex digits}.json`: `granted`, a list of format numbers, and `refused`, pairs of a number and the Unix second until
  which it holds, at most an hour. The digits are the 64 bit FNV-1a hash of the account name in small letters. Unreadable means nothing is known.
- Without a place on the disk the song plays from memory, and the last three, or 12 MiB, stay there. A disk that is full in the
  middle of a song ends that song with an error.

## 4. Decoding

Names of endings in the native player: `.mp3 .m4a .aac .adts .wav .aif .aiff .flac`, and in another list `.mp4 .m4p .m4r .m4v .3gp .3g2
.mov` (native, purpose of the lists unconfirmed).

**Ours**: Symphonia for the codecs. The way to the exact frame is our own for Ogg (`ogg.rs`) and MP3 (`mp3.rs`), and the start and end of
an MP4 file come from its edit list or its gapless note (`mp4.rs`).

Measured on 2026-12-29 with songs of 240 s made with ffmpeg (tones and pink noise), release build, Ryzen 7 7800X3D, one thread, best
of five runs, from memory. Other builds kept the PC at full load meanwhile, so an idle PC should do no worse.

| File | Ours, with Symphonia 0.5.5 | Alternative | Share of the PC while playing | A jump |
| --- | --- | --- | --- | --- |
| Vorbis 320 | 213 ms, 1125 times as fast as playing | lewton 0.10: 522 ms | 0.0056 % | 1 ms |
| Vorbis 160 | 174 ms, 1381 times | lewton: 405 ms | 0.0045 % | 1 ms |
| Vorbis 96 | 156 ms, 1535 times | lewton: 407 ms | 0.0041 % | 1 ms |
| MP3 320 | 226 ms, 1064 times | minimp3 0.5 (C): 213 ms | 0.0059 % | up to 1 ms |
| AAC 256 | 144 ms, 1667 times | none compared | 0.0037 % | 0.07 ms |
| FLAC | 113 ms, 2117 times | claxon 0.4: 123 ms | 0.0030 % | up to 0.2 ms |

Symphonia is more than twice as fast for Vorbis and level with the others, in one crate without C. `cargo run --release -p gravify-audio
--example measure decode <files>` repeats our column.

Limits: AAC with spectral band replication (HE-AAC, probably formats 8 and 9) comes out at half the bandwidth, xHE-AAC not at all. The
length of an MP3 with a changing bit rate and no index is an estimate until it was read. Protected files (`.m4p`) fail.

## 5. Playing

- One thread decodes and mixes into a ring of 65,536 frames. The next song is opened when 30 s or less are left to decode, one of the
  service as section 3 says.
- **A song that is still arriving from its beginning** starts with 64 KiB. A jump beyond what is there waits for the bytes, without
  blocking a thread, and what was read already is not read again. After the sound ran out it goes on with 192 KiB more, so that a
  slow connection gives few long waits. A download that breaks off is an error, not the end of the song.
- **A song that does not come** is an error 10 s after the last byte while it has not begun, and after 30 s without sound and without a
  new byte when its start was heard. The borrowed player does the same. Until then the loader looks for another connection.
- **Gapless** (`audio.gapless_v2`, native): the first frame of the next song follows the last frame of the song before; songs with the
  same rate also share the filter that changes the rate. When it is off there are 0.2 s of silence in between. That is ours: what the
  official client does then is unconfirmed.
- If the next song changes or somebody jumps while it is already in the ring, those frames are taken back, up to 0.1 s
  before they are heard. After that the end of the old song is cut.
- If the next song is not there in time, the old one ends, the next one counts as started and as loading, and begins whole.
- **Fades**: 30 ms on pause, resume and jump. The start of a song has none. The official length is unconfirmed.
- **Volume**: 50 dB from one end of the slider to the other, silence at zero, over a ramp of 50 ms. That is the curve of the
  borrowed player; the official one is unconfirmed.
- **Position**: on Linux and macOS the frame that comes out of the speakers, by the latency that the system reports. It never
  goes back: after a pause or a change of device it stands still until the first new frame is heard. At the start of a song or
  after a jump it stands at that place meanwhile. On Windows it is the frame that the device took last, up to 40 ms early. The
  next song counts as started when the output takes its first frame, which is earlier than it is heard by the latency.
- A song that fails while it is paused is passed over only when somebody presses play.

Measured on 2026-12-30 with `measure play 30 <file>` and `measure effects 30 <file>` (Loud, mono, equalizer and a crossfade of 12 s
switched on): a server in the same process, a cache on the disk, the silent output, no resampling. Heap of the whole process above
what it was before, which includes the HTTP client and the little server, but not the stacks of threads and nothing of WASAPI, which
was not running.

| | Vorbis 320 | with effects | FLAC | with effects |
| --- | --- | --- | --- | --- |
| Heap while playing | 2337 KiB | 2338 KiB | 1185 KiB | 1185 KiB |
| Most heap with one song | 3152 KiB | 3153 KiB | 2000 KiB | 2001 KiB |
| Most heap with the next song open too | 4050 KiB | 4050 KiB | 1527 KiB | 1546 KiB |
| Processor while playing, share of a core | 0.26 % | 0.42 % | 0.26 % | 0.21 % |
| Decoding thread wakes up in 30 s | 40 times | 40 times | 40 times | 40 times |
| Paused, 5 s | 0 times, no processor time | the same | the same | the same |

Windows counts processor time in steps of 15.6 ms, which is 0.05 % of a core here, so the processor numbers are rough. The five
seconds with the next song open end about when a crossfade of 12 s begins. All of it stays under the goal of 5 MB.

Measured on 2026-12-30 with `measure transition <parts> <file>`: one song in memory goes over into itself for 10 s. Heap of the
player and its decoders without the file, which is 120 s of made-up tones and noise in both tables. "Everything" is all curves, both filters, reverb, noise, a repeated phrase and a tempo of
1.04 at once, which no recipe has. The output is a thread that takes 10 ms every 10 ms.

| Vorbis 320 | Heap before, next song open | With both songs | At most | 7 s after it | Processor with both songs |
| --- | --- | --- | --- | --- | --- |
| Plain fade | 2749 KiB | 2689 KiB | 3514 KiB | 1518 KiB | 1.0 % of a core |
| and a repeated phrase | 2749 KiB | 2691 KiB | 3514 KiB | 1518 KiB | 1.2 % |
| and another tempo | 2749 KiB | 3326 KiB | 4081 KiB | 1507 KiB | 1.0 % |
| and reverb | 2749 KiB | 3400 KiB | 4155 KiB | 1518 KiB | 0.6 % |
| Everything | 2749 KiB | 4038 KiB | **4794 KiB** | 1507 KiB | 2.3 % |

With FLAC it is 751 KiB before, 805 KiB with a plain fade, 1369 KiB with another tempo, 1515 KiB with reverb, 2106 KiB at most with
everything, and 710 to 719 KiB after it. Before and after the overlap the processor needs 0 to 0.9 % of a core (2.6 % once, while a song
glided), which is as much as these short measurements can tell apart. Everything at once stays under the goal of 5 MB.

The output needs about 3 µs for 10 ms in the median before, during and after a transition: it copies what the decoding thread has made.
The longest of about 20 000 blocks in nine runs took 19 µs of the time of its thread (`QueryThreadCycleTime`), with everything and
without, and 0.1 ms by the clock. An earlier measurement by the clock alone had single blocks of 1.5 and 6.6 ms. They did not come again,
so they were most likely the wait for a busy PC; the time of the thread was not measured then.

## 6. Settings

A change is heard 0.1 s later. The sound that is not heard yet is taken back, made again with the new settings and blended in over 20
ms; the song does not start again and no frame is lost. That this happens at once is what `settings.md` 2.6 lets one expect; the
delay of the official client is unconfirmed.

| Setting | Official | Ours |
| --- | --- | --- |
| Crossfade | 0 to 12 s in steps of 1 s, `audio.crossfade_v2`, `audio.crossfade.time_v2` (`settings.md` 2.6, JS 63757, native) | Equal power. At most half of either song. The next song counts as started with its first frame. Not before or after episodes. Also inside albums. All of that is ours, unconfirmed |
| Automix | on or off, `audio.automix_mode`; the transitions come from the server as recipes (`spotify.automix.*`, native) | For mixed playlists, section 11. Nothing for other lists |
| Normalization | Quiet, Normal, Loud, `audio.loudness.environment` (native). Targets -19, -14 and -11 LUFS. Normal and Quiet raise a song only until its true peak is at -1 dB; Loud raises it further and uses a limiter at -1 dB with 5 ms attack and 100 ms decay. The page names no limit for that. Published by Spotify: [Loudness normalization](https://support.spotify.com/us/artists/article/loudness-normalization/) | The same. Loud raises a song by 12 dB at most; that number comes from the borrowed player. The limiter looks 5 ms ahead. The numbers of a song of the service come with its files. Loudness of a file on this PC is measured after ITU-R BS.1770-4 (sample peak instead of true peak, files up to 15 min). Hosted episodes come without a number and stay as they are |
| Album normalization | songs of an album keep their differences (same page) | When an album is played, its songs get the gain of the album, if the service told one |
| Equalizer | 60 Hz low shelf; 150, 400, 1000, 2400 Hz peaks; 15 kHz high shelf; -12 to +12 dB (JS 72609, `settings.md` 2.6) | The same, as filters of second order. The module names no quality; ours is 1, unconfirmed. The limiter guards against clipping |
| Mono | on or off (`settings.md`) | the mean of both sides on both sides |
| Speed | 0.5 to 3.5, for spoken items, `audio.episode.speed` (`settings.md` 2.10, native) | the same, without another pitch |
| Streaming quality, auto quality | `settings.md` 2.4 | For songs of the service, with the rule in section 9. Files on this PC and hosted episodes have no choice |

The limiter does nothing, to the last bit, while no song is raised and the equalizer is off.

Gains of the presets in dB, from the lowest band up (JS 72609):

| Preset | 60 | 150 | 400 | 1000 | 2400 | 15000 |
| --- | --- | --- | --- | --- | --- | --- |
| Flat | 0 | 0 | 0 | 0 | 0 | 0 |
| Acoustic | 4.9 | 3.95 | 2.15 | 1.75 | 3.5 | 2.15 |
| Bass Booster | 4.25 | 3.5 | 1.25 | 0 | 0 | 0 |
| Bass Reducer | -4.25 | -3.5 | -1.25 | 0 | 0 | 0 |
| Classical | 3.75 | 3 | -1.5 | -1.5 | 0 | 3.75 |
| Dance | 6.55 | 4.99 | 1.92 | 3.65 | 5.15 | 0 |
| Electronic | 3.8 | 1.2 | -2.15 | 2.25 | 0.85 | 4.8 |
| Hip-Hop | 4.25 | 1.5 | -1 | -1 | 1.5 | 3 |
| Jazz | 3 | 1.5 | -1.5 | -1.5 | 0 | 3.75 |
| Latin | 3 | 0 | -1.5 | -1.5 | -1.5 | 4.5 |
| Loudness | 4 | 0 | -2 | 0 | -1 | 1 |
| Lounge | -1.5 | -0.5 | 4 | 2.5 | 0 | 1 |
| Piano | 2 | 0 | 3 | 1.5 | 3.5 | 3.5 |
| Pop | -1 | 0 | 4 | 4 | 2 | -1.5 |
| R&B | 6.92 | 5.65 | -2.19 | -1.5 | 2.32 | 3.75 |
| Rock | 4 | 3 | -0.5 | -1 | 0.5 | 4.5 |
| Small Speakers | 4.25 | 3.5 | 1.25 | 0 | -1.25 | -4.25 |
| Spoken Word | -0.47 | 0 | 3.46 | 4.61 | 4.84 | 0 |
| Treble Booster | 0 | 0 | 0 | 1.25 | 2.5 | 5.5 |
| Treble Reducer | 0 | 0 | 0 | -1.25 | -2.5 | -5.5 |
| Vocal Booster | -3 | -3 | 3.75 | 3.75 | 3 | -1.5 |

"Deep" has eight values for six bands: 3.55, 1.75, 2.85, 2.5, 1.45, -2.15, -3.55, -4.6. What the client does with the last two is
unconfirmed; `gravify-state` uses the first six.

## 7. Output

| | Official | Ours (`device.rs`, `wasapi.rs`, `pulse.rs`, `coreaudio.rs`) |
| --- | --- | --- |
| Device | the default one or a chosen one, `settings.md` 2.5; those that are not plugged in are shown but cannot be chosen | **Windows**: WASAPI directly, because cpal cannot use a device exclusively. **Linux**: PulseAudio native protocol (`pulseaudio` 0.3, also served by PipeWire); an error at the start if no server runs. If the server goes away later it is looked for again after 2 s, then every 10 s at the latest. **macOS**: CoreAudio via `cpal` 0.18 with `objc2-core-audio` system property listeners for hotplug and default-device changes. Which needs less was **not measured**: that would open a device |
| Default device changes | - | the sound follows, unless a device is chosen |
| Chosen device is gone | a notice, `devices.md` | the default device goes on, and the chosen one again when it is back |
| Mixer label | - | **Linux**: the name gravify and "artist — song" or "show — episode". The volume of the stream there is not set by us. **macOS**: the system has no place for a title |
| Exclusive | "bit-perfect playback" (`settings.md`), falls back when Windows forbids it (native, "Failed to initialize exclusive mode as user has disabled exclusive mode access") | **Windows only**: 44.1 kHz first, in 32, 24 or 16 bits; then 48, 88.2 and 96 kHz with our own change of rate. Shared if nothing works. The device is given back during a pause |
| Maximum volume | the volume is set to 1.0 and locked (`devices.md`) | the same; the volume from before comes back when it is switched off, which is unconfirmed |
| Pause | - | after the fade of 30 ms silence follows until the last sound has been heard, also on a wireless device where the system reports the latency. Then the device stops and no thread wakes up, except on Linux while the server is gone |
| Latency | - | about 40 ms are kept ready on Windows. **Linux**: 40 ms are asked for, the server decides; it is asked for the latency every 150 ms. **macOS**: 46 ms, or two periods of the device if that is more, and what the device reports on top |

No device is opened before something plays. A build with the feature `silent` does not contain the code for devices.

**Not tested with a real device or sound server.** The decisions (which device, when to open, stop and give back), the formats,
channels, latency and titles are tested with devices that exist only in the test. `pulse.rs` talks to a made-up server in its
tests, which run on Linux only. The calls to WASAPI and CoreAudio are only compiled. To check them, one minute, with a quiet tone:

```
cargo run --release -p gravify-audio --example hear               # lists the devices, plays nothing
cargo run --release -p gravify-audio --example hear -- --aloud    # says what one should hear
cargo run --release -p gravify-audio --example hear -- --aloud 0  # device 0 (Windows also tries exclusive at the end)
```

## 8. Open

- **Our player with songs of the service was never tried with the service or a device.** It is used when the program starts with
  `GRAVIFY_ENGINE=own`; anything else, also an unknown value, starts the borrowed player.
- What a transition sounds like in the official client (section 11), automix outside of mixed playlists, loudness of hosted episodes.
- Confirming sections 1 and 2 with a live request, and what is marked as unconfirmed.

## 9. The borrowed player

The build that is given out plays with `borrowed/rustify-player`. It keeps the promises of the settings page like this:

- **Gapless**: the frame after the last one of a song is the first of the next. Switched off, the output runs empty before
  the next song starts. Songs of this PC take part. A crossfade or a transition of a mixed playlist goes before it.
- **Exclusive**: with a device that was chosen, `gravify-audio` opens it instead of cpal (`alone.rs`), with the rules of
  section 7. After five seconds without sound the device is given back. **Not tested with a device.**
- **Maximum volume**: the player stays at 1.0 while the device is used exclusively and the switch is on.
- **Quality**: Normal 96, High 160, Very high 320 kbit/s Ogg Vorbis. Automatic begins with 320.
- **Adjusting to the network** (ours, the rule of the official client is unconfirmed): a song that took more than 4 s to
  begin, did not come at all or ran dry while it was loading makes the next songs one step smaller. Five minutes without
  that make them one step larger again. The song that plays is never fetched twice.
- **Equalizer**: up to 12 dB in both directions. It ended at 6 dB before, which also cut the presets Dance and R&B.
- **Files of this PC**: MP3, AAC in MP4, Ogg Vorbis and FLAC, decoded by Symphonia. Their loudness is measured from the file.
  Raw AAC without a container was not tried.
- **Cache**: the limit of the settings page holds from the moment it is set. What was used longest ago goes first.

## 10. Where the two players differ

Both decode with the codecs of Symphonia, so comparing them says nothing about those. The reading of Ogg and MP3, the first and last
frame, the change of rate and the mixing are independent. With all effects off, five files gave the same number of frames, no
shift, and the same loudness to 0.01 dB (`tests/both_decks.rs`).

| | Ours | Borrowed |
| --- | --- | --- |
| Jump into what has not arrived | at once, then it waits for the bytes | possible when the file is complete |
| FLAC or MP3 with more than 100 broken packets in a row (from the code, not tried) | the song fails, a kept file stays | they are left out |
| Episode of the service whose metadata name no file | fails | asks once more for its files |
| Gapless off | 0.2 s of silence | the output runs empty |
| Album normalization | for a context that is an album | never: it is not told the context |
| Song on the disk without a known loudness | measured before it starts | starts as if it had -8 LUFS and is corrected while it plays |
| Crossfade | by the real length of the file | by the length that the metadata tell |
| Transitions of a mixed playlist | section 11 | the same kinds, but many of them sound different: the table at the end of section 11 |
| Speed of episodes | 0.5 to 3.5 | 0.5 to 3 |
| Output on Windows | WASAPI | cpal, WASAPI for exclusive use |

## 11. Transitions of a mixed playlist

What the service sends is in `playlist-mixing.md` 4.3: numbers, their names, places, lengths, tempos. The names in the editor
(section 7 there) say a little more, for instance that `SlowInFastOutAtEnd` is "Fade in cut out". **How any of it sounds in the
official client was not read anywhere and not heard. Everything below is ours, `unconfirmed`,** made from those names. Our player
does it (`gravify-audio::transition`, the meaning of the recipe in `gravify-engine::own_mix`).

"Old" and "new" are the two songs. A place from 0 to 1 is a place in the overlap: 0 at `startAMs` of the old and `startBMs` of the
new song, 1 after `durationMs`. Both starts are places in the songs and `durationMs` is a length of the old song, so in a faster song
the overlap is shorter and stays in its place. It ends at the latest where one of the songs does.

**Volume**, from 0 (silent) to 1 (as in the file), straight lines:

| Style (name in the editor) | Old | New |
| --- | --- | --- |
| `None`, `CrossShape` (Smooth crossfade), `Switcheroo` (no meaning known) | equal power, 1 to 0 | equal power, 0 to 1 |
| `Crossfade` | 1 to 0 | 0 to 1 |
| `FullOverlap` (Overlap) | 1 | 1 |
| `Cut` (Center cut) | 1, gone from 0.5 | 0, 1 from 0.5 |
| `SlowInSlowOut` (Fade in fade out) | 1 until 0.5, then to 0 | 0 to 1 until 0.5, then 1 |
| `SlowInFastOut` | 1, gone from 0.5 | 0 to 1 until 0.5, then 1 |
| `FastInSlowOut` | 1 until 0.5, then to 0 | 0, 1 from 0.5 |
| `SlowInFastOutAtEnd` (Fade in cut out) | 1, gone at the end | 0 to 1 |
| `FastInAtStartSlowOut` (Cut in fade out) | 1 to 0 | 1 |
| `SlowInSemiFastOutAtEnd` (Fade in fast out) | 1 until 0.75, then to 0 | 0 to 1 |

**Equalizer**: a band that is taken away is 48 dB quieter. For the bass half of that is left at 150 Hz and 3 dB at 400 Hz, for the high
tones half at 4 kHz and 3 dB at 1.5 kHz. The
middle is 48 dB quieter at 775 Hz, 13 dB at 300 Hz and 2 kHz, and still 1 dB at 70 Hz and 9 kHz.

| Style | What happens |
| --- | --- |
| `BassSwap`, `BassSwapAtStart`, `BassSwapAtEnd` | the new song has no bass until 0.5, 0 or 1, the old one none after that. At the start and at the end the change takes the first or the last eighth |
| `MidSwap`, `HiSwap`, `BassAndMidSwap` | the same at 0.5 with the other bands |
| `EqSwap` (3-band fade) | one after the other, each in a third: the high tones go over, the middle, the bass |
| `BassCrossfade` | the bass of the old song goes from 1 to 0 and that of the new one from 0 to 1 |
| `BassFadeIn`, `BassFadeOut` | only the new song, only the old song of that |
| `StartFadeOut` | the bass of the old song goes from 1 to 0 until 0.5 |
| `BassCuts` (Quick bass cut) | no bass in both in the middle third |
| `NoBass` (Long bass cut) | no bass in both; the new song gets it back after the end |

**Filters**, 24 dB per octave. A high pass goes from 20 Hz to 6 kHz, a low pass from 20 kHz to 200 Hz, evenly for the ear. "In" is the
new song, whose filter opens from 0 to 1. "Out" is the old one, whose filter closes. `HighPassFilterHalfOut` closes half of the way.
Combined names do both. The old values `Echo`, `EchoAtEnd` and `Reverb` of this list are the effects "Echo ½ out", the same from 0.5
on, and "Reverb out".

**Noise**: `NoiseOutEnd` lets white noise, 26 dB below full scale at most, rise from 0.5 to the end; `Riser` from 0; `ReverbRiser` with
the reverb of the old song.

**Effects**, always of the old song. They get what the equalizer and the filters leave of it, before its volume, more and more from 0
to 1. "Cut" ends with the overlap, "out" rings on over the new song.

| | |
| --- | --- |
| `Echo…` ½, ¾, 1 | comes again after that many beats of the old song (`bpmA`), half as loud, each further time 0.4 of the one before |
| `Delay…` ½, ¾ | the same, but only once |
| `Reverb…` | falls by 60 dB in 2.2 s, half as loud. `ReverbOutCentre`: nothing goes in after 0.5 |

**Looping**: the old song repeats its first 1, 2, 4, 8 or 16 beats of the overlap until the end. `HalvingEnd`: 4 beats, and whenever two
of them do not fit into what is left, half of that, down to half a beat. The end of a phrase goes over into its start within 5 ms.
A phrase that is as long as the overlap or longer does nothing.

Without `bpmA` echo and looping are left out.

**Presets** are made of the same parts: `BassSwap`, `EqSwap` and `BassSwapAtEnd` with equal power; `FilterFade…`, `LowPassFilterFade…` and
`BassSwap…Filter…` with the filters that they name; `BassSwapEcho` with echo ½ out; `SimpleCut` is `Cut`; `ReverbCut`, `EchoCut` and
`RiserCut` are `Cut` with that effect until 0.5. `Dissolve`, `Surge` and `Afterglow` say nothing: a plain fade at the places of the recipe.
A style that is given goes before that of the preset. What gravify itself chooses for a pair ("Auto") is `BassSwap` or
`BassSwapLowPassFilterOut` with drawn volumes, `Crossfade` as the style under them because both players then read the height as the
factor, and echo ½ out where the keys clash: `playlist-mixing.md` 9.1. The borrowed player takes away 16 dB of a bass, ours 48, so
of a bass that sounds without a pause a little is left there. Its bend moves the pitch too, ours does not.

**Curves drawn by hand** (what a height means is `unconfirmed`, for the volume with a hint in `playlist-mixing.md` 4.3.1) take the place of the curve of the style (how they are stored: `playlist-mixing.md` 4.3.1; that a drawn lane
replaces only its own lane was read in `33069`): `volumeOut` and `volumeIn` are the volume, `eqOut` and `eqIn` the bass. For `filterOut` and `filterIn` the height is where the filter stands between its lowest and highest tone, so 0 closes a low pass
and opens a high pass; without a filter of that side in the style they do nothing. The borrowed
player reads the height in the same direction. The two read a drawn bass curve differently: for ours 1.0 is the full bass, for the
borrowed one 0.5 is that already (`eq_swaps` in `borrowed/rustify-audio/src/mix.rs`), and what the official client means is
`unconfirmed`. Straight lines between the points, any number of them, and twelve short ones for a bent
piece. The borrowed player takes eight points; of a curve with more it gets those whose absence would change it most.

**Tempo.** If `isBeatmatched` is set, the new song is heard at `speedB / speedA` of the tempo of the old one while both play. Its pitch
stays. After that it goes back to its own tempo by 1 % per second, in steps of a quarter of a second. If it had to change by more than
10 %, also because of tempos that the listener chose, both keep their own. The old song keeps its tempo in any case.

**Edges.** A volume needs 10 ms from 0 to 1, a band 80 ms and a filter 40 ms, so no curve clicks. What a curve still keeps from the new song at
the end comes back within 0.5 s. While two songs are heard the limiter holds the sum at full scale.

**What happens when**

- The new song counts, and is shown at its place, from its first frame on. The old one is over then. Commands are for the new song.
- It is asked for once, when 20 s or less are left until the start of the overlap (30 s for files on this PC).
- If it is late, or somebody jumps into the overlap, it comes in at the place where it would be by then. With less than 0.25 s left, or
  after the overlap, the settings say how the songs follow.
- Other settings, another next song, or another transition during the overlap: as in section 6. What was decoded but not heard yet is
  made again with the same curves at the same places, also in the last second of an overlap and while an echo still rings. The speed of
  episodes changes nothing about it. A key or tempo of the listener applies to both songs; the overlap keeps its places in them. A jump in the new song ends the overlap,
  and it goes on alone at its own tempo. A jump in the old one is possible until the new one is heard.
- If the next overlap should start while the song before is still heard, or its echo, it starts 0.15 s after that has ended, and the new
  song comes in at the place where it would be by then. A song that still glides back to its own tempo then is left at its place all
  the same.
- `None` as chosen preset, or no length: one song follows the other without an overlap, whatever the settings say. A recipe with an
  unknown preset and no style, for other songs, or with places outside of them: as if there were none. Episodes take no part.

**Left out**, kept in the recipe: `fxOutCurveOverrides`, `fxInCurveOverrides`, `jogwheelStyleOverride`, `loopingOutBlocksOverride`, further
curves of equalizer and filter (middle and high band, resonance, noise colour), a speed of single songs (`itemSpeedA`, `itemSpeedB`).
If an overlap starts while the old song still glides, its beats drift from those of the new one by up to 1 % per second.

**Where the borrowed player does something else.** Both got the same recipes and the same tones of 80, 700 and 8000 Hz without a device,
ours as fast as the test asks and the borrowed one on its clock, which is why only that one may try up to three times, with an overlap of 4 s at 120 beats per minute, and the peak of every 50 ms was compared (`tests/mixed_decks.rs`; the tests
`what_both_do` and `what_both_do_with_time` print all of it). Our peak meter reads tones of 80 Hz too low there, because it measures
only the last few ms that the silent output took; the bass of our player was measured in the samples instead (`tests/own_mix.rs`).
What the borrowed one does is no proof of what the official client does, so ours follows the tables above in each case.

The same on both, to a tenth of the level and 0.1 s:

- held on to by tests: no style, `CrossShape`, `Crossfade`, `Cut`; the presets `BassSwap` at 700 and 8000 Hz, `BassSwapAtEnd` and
  `FilterFadeOut` at 8000 Hz; when an echo of ½, ¾ and 1 beat, a delay of ½ and a phrase of 1 and 4 beats are heard; the place of
  the new song at a tempo of 0.95 and 1.04, and that 1.2 is too far away;
- only looked at: the presets `SimpleFade`, `Dissolve`, `Surge`, `Afterglow`, the other `FilterFade…` at 8000 Hz, the delay of ¾, the
  phrases of 2 and 8 beats, and that the preset `None` has no overlap.

| | Ours | Borrowed |
| --- | --- | --- |
| `FullOverlap` | both full from the first to the last frame | the new song rises in the first third, the old one falls in the last third |
| `SlowInSlowOut` | one half each, the other song full meanwhile | both curves are S-shaped over the whole length, half as loud in the middle |
| `SlowInFastOut` | the old song is gone at 0.5, the new one full | the old song falls slowly to half at 0.75, then fast; the new one rises with the square |
| `FastInSlowOut` | cut in at 0.5, then the old one falls | equal power, as without a style |
| `SlowInFastOutAtEnd` | the old song is cut at the end | it falls in the last third; the new one is S-shaped |
| `FastInAtStartSlowOut` | the new song is full at once | it rises in the first third; the old one is S-shaped |
| `SlowInSemiFastOutAtEnd` | the old song is full until 0.75 | it falls from the start and is at a third in the middle; the new one rises with the square |
| `Switcheroo` | equal power | very steep: the old song is at a tenth in the middle, the new one too |
| Bass that is taken away | 48 dB quieter | 16 dB quieter |
| `BassSwapAtStart`, `BassSwapAtEnd` | in the first and last eighth | at a quarter and at three quarters |
| `BassCuts`, `NoBass` | the bass of both is gone in the middle third, or all the time | the bass changes over in the middle, at once or within 1 s |
| `EqSwap` | three bands, both songs | only the new song: high tones, middle at a third, bass at 0.7 |
| `MidSwap`, `HiSwap`, `BassAndMidSwap`, `BassCrossfade`, `BassFadeIn` | as named | nothing |
| `BassFadeOut` | only the old song | the new one gets its bass meanwhile |
| `StartFadeOut` | the bass of the old song falls until 0.5 | the bass changes over within the first second |
| Filter styles in general | evenly for the ear from 0 to 1 | the same direction, up to a fifth of the level away at one tone; 4 to 7 % of the new song come through in the first half second |
| `HighPassFilterHalfOut` | half of the way over the whole length | starts at 0.5 and closes until even 700 Hz is gone |
| `Echo`, `EchoAtEnd`, `Reverb`, `Riser`, `ReverbRiser` in the list of filters | their effects and the noise | nothing |
| Presets `BassSwapEcho`, `BassAndMidSwap`, `ReverbCut`, `EchoCut`, `RiserCut`, `ReverbRiserCut` | their parts | a plain fade |
| First echo of a sound in the middle of the overlap | a quarter as loud: more goes in towards the end | half as loud |
| Echo and reverb "out" | ring on over the new song | end with the overlap |
| Reverb of a tone of 0.03 s, until it is 48 dB quieter | 1.1 s | 0.4 s |
| Volume drawn by hand | as drawn | partly another line: half as loud all the way, as drawn, is full again for more than half of the overlap |
| Filter drawn by hand | as drawn | a high pass that is drawn half closed all the way is open again at 0.4 |
| Equalizer drawn by hand without a style | the bass | nothing |
| `HalvingEnd` with 4 s | 2 s, then 1 s, 0.5 s, 0.25 s | 2 s, then 1 s, 0.5 s |
| Back to its own tempo from 1.04 | within 4 s | later: 3 to 4.5 s after the overlap it is still 1.6 % too fast in the mean |
| Tempo that the player reports meanwhile | the one that is heard | 1 |

All of that was measured with this one length and tempo, so whether "a third" is a part or a time is not known.

Not compared between the two: a tempo or key that the listener chose together with a transition (ours is tested alone), `itemSpeedA` and `itemSpeedB`, and how any of it
sounds to an ear.
