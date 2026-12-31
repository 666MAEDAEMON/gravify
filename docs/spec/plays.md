# Plays: Recents, listening activity, private session

How Spotify learns what was heard, what gravify sends of it, and what is not confirmed. Client 1.3.14.3042.

**State of the evidence.** The layout of the messages is read from the protobuf descriptors inside `Spotify.dll`. No
request in this file has been seen on its way from the official client, and none was sent by gravify to the real service
yet. So everything about *when* the official client sends and *which value* it puts into a field is `unconfirmed`,
unless a row says otherwise. Section 5 says how to confirm gravify's side with one song.

Words used below:

- **descriptor**: name, number and type of the field are in a descriptor in `Spotify.dll`.
- **list**: the value is one of a list of allowed values in `Spotify.dll` or in a module.
- **Rustify**: only known from the behaviour of Rustify (`baf7bda`), which sends the same three requests.

## 1. What is sent

After a song or an episode was heard on this computer and left, three requests go out one after the other. All go to
`https://spclient.wg.spotify.com` with the login of the user.

| Order | Request | For | Evidence |
| --- | --- | --- | --- |
| 1 | `POST /gabo-receiver-service/v3/events/`, protobuf | Statistics, recommendations, listening history | Address in `Spotify.dll` next to `/Event-sender/`; module `20051` is the web version of the same service |
| 2 | `POST /herodotus/spotify.resumption.v1.ResumePointRevisionService/CreateResumePointRevision`, protobuf | The list `spotify:list:play-history:v1`, which should be what Recents shows | Service, message and list name in `Spotify.dll`. `unconfirmed` that Recents reads it and that a play is written this way |
| 3 | `PUT /presence2/publish/user/{username}`, protobuf | The listening activity that friends see | Address in `Spotify.dll` next to `PresenceScrobbler: A track was played` and `publish-activity` |

While a song plays, only Connect is told (`PUT /connect-state/v1/devices/{id}`, section 4 and [devices.md](./devices.md)).
`unconfirmed`: whether the server also makes listening activity from the Connect state.

### 1.1 Events

One request holds two events, `RawCoreStreamSegment` and `RawCoreStream`.

**Envelope** (`gabito.proto`, descriptor): `2` name, `3` fragments (`1` name, `2` data), `4` `sequence_id`, `5`
`sequence_number`.

- **Numbers.** Each name of an event has a counter of its own that starts with 1: `event_counters.proto` keeps a map from
  the name to counters, and `nextSequenceNumber` in module `20051` counts per name. Both events of a play therefore have
  the same number. An event that is sent again keeps its number (module `20051` puts the same object back into the queue).
  `unconfirmed`: that the server drops the second one.
- **`sequence_id`** is the SHA-1 of the installation id, `_` and the user name. Rustify; `unconfirmed`. The web version uses
  16 random bytes.
- **Answer** (`PublishEventsResponse`, descriptor and `20051`): a list of events that were not taken, each with its index,
  whether it may be sent again, and a number for the reason. A status of 200 alone does not mean success. Only the event
  that was not taken goes out again, as in `20051`. The header `backoff: true` asks for a rest.

**Fragments with the context** (layouts: descriptors)

| Fragment | Value gravify sends | Evidence for the value |
| --- | --- | --- |
| `context_client_id` | The client id that the login belongs to | True for our login. Form: 16 bytes, Rustify |
| `context_installation_id` | 16 random bytes, made once | `installation_data.proto` keeps one |
| `context_application_desktop` | `1` version `1.3.14.3042`, the one all our requests name; `3` 16 random bytes per start | Meaning of `session_id` `unconfirmed` |
| `context_device_desktop` | `1` `windows`, `macos` or `linux`; `4` our Connect device id | `unconfirmed`. Maker, model and version of the system are left out |
| `context_monotonic_clock` | `1` a number that grows with every start, `2` milliseconds since the start | `installation_data.proto` keeps `monotonic_clock_id`. When the official client raises it is `unconfirmed` |
| `context_sdk` | `1` `0.9.4-rl-essopt-…-batch100`, `2` `cpp` | The version, `cpp` and every piece between the numbers are in `Spotify.dll`. The whole text with its numbers is from Rustify, `unconfirmed` |
| `context_time` | The time at which the song was left, also after a pause | The web version (`20051`) takes the time at which the event is made |

**Fields of the two events** (numbers: descriptors)

| Segment | Stream | Field | Value | Evidence for the value |
| --- | --- | --- | --- | --- |
| 1 | 1 | `playback_id` | The id that Connect tells for this play | `unconfirmed` that both are the same id |
| 22 | 53 | `stream_id` | 16 random bytes | `unconfirmed` |
| 64 | 59 | `player_session_id` | The `session_id` of the Connect state | `unconfirmed` |
| 15 | 24 | `content_uri` | Song or episode | Name of the field |
| 25 | 23 | `play_context` | Album, playlist …, or the song itself without one | Name of the field |
| 19 | 28 | `provider` | `context`, `queue`, `autoplay` | The words of the Connect state |
| 5, 6 | 10, 12 | `reason_start`, `reason_end` | See below | list |
| 2, 3 | | `start_position`, `end_position` | Where it was first and last heard | Name of the field |
| 4, 33 | 14 | `ms_played`, `…accumulated` | Time in which it was heard | Name of the field |
| 34 | 15 | `ms_played_nominal…` | The same times the speed | `unconfirmed` |
| 54 | 57 | `ms_played_post_seek…` | Time since the last jump, all of it without one | `unconfirmed` |
| 7 | | `playback_speed` | At the start | Name of the field |
| 8, 9, 73 | 13, 56 | Start and end | Clock of this computer | Name of the field |
| 16, 17 | | `…monotonic_timestamp` | Milliseconds since the start of the program | Name of the field |
| 13 | 5 | `media_type` | `audio` | list |
| 29, 30 | | `is_audio_on`, `is_video_on` | Yes, no | True here |
| 10, 11, 12, 18 | | `is_seek`, `is_pause`, `sequence_id`, `is_last` | No, no, 0, yes | See "one segment" below |
| 70, 71, 72 | 21, 54, 55 | Shuffle, repeat one, repeat | As they were last | Name of the field |
| 36 | 27 | `incognito_mode` | No. During a private session nothing is sent at all | Name of the field |
| | 20 | `live` | No | True here |

**Known differences from the official client**

- *One segment.* The fields say that the official client ends a segment at each pause and jump. gravify sends one for the
  whole play, so with a jump `end_position - start_position` is not `ms_played`.
- *Threshold.* The official client probably reports short plays too, and leaves the decision to the server. gravify only
  reports what is long enough (section 2).
- *Private session.* The official client marks its events with `incognito_mode` (`api-requests.md`). gravify sends none.
- *Left out*, because gravify does not know the value or it would describe the inside of the official player: `audio_format`,
  `core_version`, `core_bundle`, `playback_stack`, `orchestration_stack`, `clip_playback_id`, `is_assumed_premium`,
  `streaming_rule`, `video_surface`, the output and controlling device, `streaming_device_connect_id`, `source_start`,
  `source_end`, `feature_identifier`, `referrer`, `list_uri`, `content_is_downloaded`, `client_offline_at_stream_start`,
  `social_listening`, `last_consumption_sequence_id` and the `…_internal` times. The messages are proto2, so the service can
  see that they are missing. Rustify sends many of them as fixed values, `list-player` for example, which is not in the list
  of `orchestration_stack`. If Spotify does not take or does not count the events, these are the first to look at.

**Reasons.** The words are in `Spotify.dll` and in the switch over `PLAY_REASON_…` (`18163`). Which one the official client
uses for which act is `unconfirmed`. gravify: `clickrow` for a song that was chosen, `playbtn` for a whole list, `fwdbtn`
and `backbtn`, `trackdone`, `trackerror`, `remote` for a handover, `appload` for the song of the last session, `endplay`
when something else was started or the program closed.

### 1.2 The list behind Recents

`resumption_platform.proto` (descriptor): `2` list `spotify:list:play-history:v1`, `4` a revision with `2` a resume point
whose `6` is the song, and `3` its time. `unconfirmed`: which fields of the resume point the official client fills (there are
others for a list and a position), and whether it writes at the start or at the end of a play. It asks a check named
`resume_point_storage_enabled_check` first; what that depends on is `unconfirmed`. The names in Rustify match.

### 1.3 Listening activity

`State` with `track_finished_playing`: song, context and `context_index`. The names, and `referrer_uri`, which gravify leaves
out, are in `Spotify.dll`. There is no descriptor for this message: the numbers `6`, and `1`, `2`, `5` inside, are from
Rustify, `unconfirmed`. There is no time in it, so it says "just now" whenever it arrives.

## 2. When gravify tells of a play

- Only what our own player played. While another device plays nothing is counted. A song that is handed over counts with the
  part that was heard here.
- Only songs and episodes. Files of this computer, chapters and everything else are left out. If a song belongs to a list of
  files, it is told without the list. `unconfirmed` what the official client does with files.
- It was heard for 30 seconds, or for half of its length and at least a second. (ours; `unconfirmed` for the server)
- Once, when it is left: by the next song, a handover, the end of the list, or the end of the program. Each round of a
  repeated song is a play.
- The time counts only while it can be heard, and only as far as both the clock and the position went. A pause, loading,
  a jump or a computer that slept adds nothing. The time since the last look (one second as a rule, two at most) is taken
  from the clock.
- The time of its end is when it was last heard, not when a paused song was left.
- A restart for an update goes on in the middle of the song. If the song counted before it, the rest is not another play. If it
  did not, only the rest counts. (ours) Closing the program and going on later makes two plays, if both parts are long enough.
- **Private session.** Nothing is sent. Turned on during a song, all of that song is forgotten, also what was heard before.
  Turned off during a song, the rest counts for itself, from there on and with a new playback id. Plays from before that
  still wait for the network wait until the session is over.
- **Listening activity off.** The third request is left out, the other two go on. It needs `share-listening-activity`
  and `publish-activity`, both said by the account since the start; the kept settings are not enough.

## 3. When the network or Spotify does not want

| Answer | Events | List behind Recents | Listening activity |
| --- | --- | --- | --- |
| No network, no login | Wait | Wait | Dropped after 60 s |
| 429 | Wait at least 30 s or what `Retry-After` says | The same | One attempt |
| Timeout, connection lost, 408, 5xx | Again with the same number, five times at most | Dropped, because it may have arrived | One attempt |
| 200 with an event that was not taken | That one again if Spotify says that it may be, five times at most | | |
| 403 and any other 4xx | Dropped. After 403 a rest of 30 s | Dropped, the same rest | One attempt |

Nothing is tried again by a timer. The next play, a new connection to the dealer or the end of a private session starts the
next attempt. 32 plays wait at most, in memory: closing the program loses them. The official client keeps its events on the
disk (`persistent-data.dat`). A play can get lost this way, and that is preferred to one that is told twice. The transport
below repeats only after 401 (with a new token) and 429.

At the end of the program the last play and the goodbye to Connect go out side by side and have one second.

All of this runs on the thread of the engine and in tasks of the network, not on the thread of the sound and not in a frame.

## 4. Connect

- `device_info.is_private_session` is right from the first `PUT` on. The change goes out with `PRIVATE_SESSION_CHANGED`, and a
  change of the song in the same moment does not take its place. Confirmed live before: Spotify gives the flag back.
- `session_id` changes with the context and when this device takes over. `playback_id` changes with every start of a song,
  also of a repeated one, and when a private session ends during a song. The last is `unconfirmed` for the official client.
- New in the player state: `logical_playback_identifier` (the same as `playback_id`), `index`, `position`, `album_uri` and
  `artist_uri` of the track, `media.type` and `track_player` in its metadata, and the song itself as the context where there
  is none. The names are in `Spotify.dll`. That Spotify still accepts the state with them is `unconfirmed`.
- `play_origin` says `gravify`, as before.

**What was wrong before.** A private session without an end, or one whose time was over, was ended for the interface at the
start of the program, but the player was started with the kept settings and stayed private until something else was saved.

## 5. How to confirm it with one song

The numbers are in `%LOCALAPPDATA%\gravify\songs\engine\play_events.json`, under `counts`. The file also holds the random id
of the installation, which does not belong in a report, and nothing about what was heard. It is written when the player
starts and after every attempt to send.

A portable copy tells of its plays as well; its file is `data\cache\songs\engine\play_events.json` beside the program. Only a
lab run (`GRAVIFY_LAB`) keeps away from Connect, and then no play is told and there is no such file. `GRAVIFY_LAB_CONNECT`
turns both on; the file is then below `cache\songs\engine` of the folder of the lab.

1. Private session off, listening activity on and visible to all followers. Read `counts` in the file.
2. Play one song that is not among the last entries of Recents for more than 30 seconds, then skip to the next.
3. After a few seconds read `counts` again. Expected: `plays`, `events_ok`, `history_ok` and `presence_ok` are each 1 higher,
   `too_short` may be higher as well, by the songs that were left early. Everything else is as before.
4. Recents in an official client shows the song or its list. A friend's client shows the listening activity.
5. Turn the private session on, play another song for more than 30 seconds, skip. Expected: no count changes, nothing new in
   Recents, no activity. Turn it off again.

| What is seen | What it means |
| --- | --- |
| `events_rejected` rises, `reject_reason` is set | Spotify did not take the event. Look at the fields that are left out |
| `refused` rises, `refused_status` is set | One of the three requests is refused. The one whose `…_ok` stays the same |
| `presence_ok` stays, the rest rises | The account does not share, or its settings were not read |
| `plays` stays | It was not counted as heard, or the private session is on |
| All counts right, nothing in Recents or at the friend | The request is taken but is not the one that matters, or a field is missing |

With `GRAVIFY_PLAYS_LOG=1` and the error output sent to a file, each step is there too: `[plays] heard 41200 ms, 0 to 41200,
clickrow to fwdbtn`, then `events: ok`, `history: ok`, `presence: ok`, then `waiting 0, private false, share true` with the
counts. The times say how long and where, not what.

## 6. Private session and listening activity in the interface

Evidence: `58870` (`s2`, `s3`, `ua`, `uA`, `uv`), `37644` (lock icon), `xpui-snapshot.css` (`.VS0Yv6GL4RsUtFIaggYx`,
`.sY0sfRjsuvwnvcwnVHWf`, `.iQRzAeL6K0MpIsyB_8BJ`), `i18n/en.json`, `63757`, `18163`, `78509`, `api-requests.md`.

- **Toggles**:
  - Profile menu (`Kind::User`): `"Private session"` checkbox (`user.private-session`).
  - Application File menu (`Kind::File`): `"Private Session"` checkbox.
  - Settings page (`Listening visibility` section): `"Private session"` switch (`id="desktop.settings.privateSession"`).
- **Shell indicator** (`58870`, `37644`, `xpui-snapshot.css`):
  - Rendered in the global nav bar right cluster alongside the offline status indicator whenever Private Session is on.
  - `data-testid="private-session-indicator"`, `32 × 32 px` circular pill (`#2e77d0`, `.sY0sfRjsuvwnvcwnVHWf`), `16 px`
    white lock icon (`37644`), tooltip `"Private session"` (`private-session.badge`).
  - Clicking toggles a popover showing `"Private session"` (gravify also offers a quick `"Turn off"` button inside the
    popover).
- **Time limit** (`api-requests.md`, `Spotify.dll` `incognito_mode_timeout`):
  - Lasts `incognito_mode_timeout` seconds from product state (typically `21600` = 6 hours) and survives restarts until
    expiry; if the product state does not supply a positive timeout, it lasts until the program closes.
  - Ends by itself both while the window is open (`App::next_change` / `finish`) and while hidden in the tray
    (`Host::minimized_update`, looked at every 5 seconds), and Connect and the plays hear of it.
- **Listening activity settings** (`63757`, `18163`, `78509`, `settingsapi.proto`, `nebula.proto`):
  - Read via `GET /nebula/v1/configuration/attributes` (`share-listening-activity`, `publish-activity`,
    `public-toplist`, `incognito_mode_timeout`).
  - Written via `PUT /clientsettings/api/v1/` (`UpdateSettingRequest { 1: key, 2: SettingValue { 4: string_value } }`):
    - `"Listening activity"` toggle writes `share-listening-activity` = `"true"` or `"false"`.
    - `"Who can view your activity"` dropdown writes `publish-activity` = `"1"` (All followers) or `"0"` (People you
      choose), followed by `share-listening-activity` = `"true"`.
    - `"Recently played artists"` toggle writes `public-toplist` = `"1"` or `"0"`.
  - While Private Session is active, all three controls are disabled in Settings and the two switches render visually
    unchecked without altering their server values.
  - If a server write fails, `App` rolls back the local setting and emits `Effect::SaveSettings` so `Host` and `Engine`
    stay synchronized.
