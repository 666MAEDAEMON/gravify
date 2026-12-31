# Local files on the other devices of the user

How songs that lie on this PC reach the phone: the new way (import into the account) and the old way (over the home network).
Client 1.3.14.3042, read on 31 December 2026. No code of gravify exists for either yet.

**State of the evidence.** The recordings of 29 and 30 December 2026 hold not one request to the service of the new way, and
gravify sent none. So every request below is **module only**: what the client would send is read from its code, what the
server answers is known only as far as the client reads it. Marks used:

- **module**: read from the decompiled module with that number.
- **recorded**: in the recording of 29 December 2026.
- **public**: on a public page of Spotify, section 9.
- **dll**: only a text inside `Spotify.dll`. It shows that something is built in, not that it runs or how.
- `unconfirmed`: not known. Not to be filled with a guess.

## 1. In short

| | New way: import | Old way: home network |
| --- | --- | --- |
| What happens | The file is uploaded to the user's Spotify account and becomes a private episode in the list "Local Files" | Phone and PC find each other in the network, the phone fetches the file from the PC |
| Reaches | Every device of the account, also with the PC off (public) | The phone, while both are at home |
| State | Public beta since 17 December 2026, for some accounts | Still inside `Spotify.dll`, no longer on the help page. Whether it still works is `unconfirmed` |
| Known well enough to build | Yes for the requests, no for the answers of the server | No |
| gravify | Can be built, off until the account has it | Not built, section 8 |

Spotify calls the new way "Importing local files" in public and "Library User Customization" inside.

## 2. Who may use it

### 2.1 The switches

Four switches of the remote configuration decide what the client offers. All are in the scope `desktop-ui`, and their default
is `false` (module `52016`).

| Switch | What it opens | Read in |
| --- | --- | --- |
| `enableLibraryUserCustomizationFilePage` | The new "Local Files" page, the texts of section 6, the menus of imported songs. Importing, deleting and sharing need it as well | `47698`, `18163` |
| `enableLibraryUserCustomizationCreation` | Importing: entry in the Create menu, button on the page, entry in the menu of a local song | `14827` |
| `enableLibraryUserCustomizationModifications` | Deleting, only on the "Local Files" page | `41444` |
| `enableLibraryUserCustomizationDistribution` | Sharing with others | `14919`, `79863` |

Importing needs the first two switches **and** the value `apply-child-content-restrictions` of the product state, which must
be known and must not be `1` (module `14827`). That is the account of a child.

The values come from `POST /remote-config-resolver/v3/configuration` on spclient, JSON both ways (module `18163`, recorded).
The answer has `configuration.assignedValues`, a list of `propertyId.scope`, `propertyId.name` and `boolValue.value`. In the
three recorded answers of 29 December 2026 the server names all four switches and sets each to **`false`**. This is a
decision of the server for that account at that time, not a missing value. Which properties are asked for is in a
`propertySetId` that the client computes from its own list. How it does that is not read, so gravify cannot send this request
yet: `unconfirmed`.

### 2.2 What the public page says

18 or older, Free and Premium, "select markets", switched on step by step. Whoever does not find "Import to Library" is told
to update and to look again later. The markets are not named. On 31 December 2026 the page existed on the help site for the
United States, Canada, Brazil and Germany, and was missing for the United Kingdom and India. That is a hint, not a list.

### 2.3 Is there a request for access?

No. The page id `library-user-customization/access` is in the table of ids (module `5493`), as is `/disclosure`. No module of
this build uses either one. There is no request that asks for access or answers whether an account has it. What `/quota` or
`/episodes` say to an account without the switches is `unconfirmed`. The client has no case of its own for a 403.

**Rule for gravify:** the switches are the answer of the server. While one of the first two is `false` or unknown, gravify
offers no import and sends nothing to the service. It never tries the upload to find out, and has no hidden way to turn it
on.

## 3. The requests

Base: `https://spclient.wg.spotify.com/library-user-customization/api/v1`. All with the login of the user and without a
`market` (module `95730`).

| Request | Sent | Read from the answer |
| --- | --- | --- |
| `GET /copies` | `Accept-Language`, `If-None-Match` when a tag is known | 200: JSON of texts, section 6, and `ETag`. 304: keep the old ones |
| `GET /quota` | nothing | `quota_duration_ms`, `remaining_duration_ms`: numbers or texts of digits. A missing rest counts as 0. Total of 0, rest below 0 or above the total: no quota known |
| `POST /images` | The picture itself, `Content-Type` of the picture, `Accept: application/x-protobuf` | Protobuf, field `1` text: the token of the picture |
| `POST /episodes` | JSON, below | `episode_uri`, `cus_object_id`, `status`, `multipart_upload_urls`: list of `signed_url`, `part_number` |
| `PUT {signed_url}` | One part of the file, `Content-Type: application/octet-stream` for a chosen file. A plain request to the given address, no login in it | 200 to 299 is success |
| `GET /episodes/{id}/readiness` | nothing | `episode_uri`, `readiness`, `failure_reason` |

**Body of `POST /episodes`** (module `85082`):

| Field | Value |
| --- | --- |
| `title` | Title of the tag, else the name of the file without its ending. At most 200 characters, never empty |
| `summary` | Description by the user, at most 4000 characters, may be empty |
| `isExplicit` | Switch in the dialog, off at first |
| `language` | Always `en` |
| `mediaType` | `1`, audio. `2` would be video, which this client never sends |
| `chunkCount` | Size of the file divided by 5 242 880 bytes, rounded up |
| `imageToken` | Token of `POST /images`, or empty |
| `durationMs` | Length in milliseconds, **as text** |

Artist and album are **not** in the body. The client shows them from the address of the local song (module `95362`).

**Readiness** is a number or its name: 0 `READINESS_UNSPECIFIED`, 1 `READY`, 2 `NOT_READY`, 3 `FAILED`, 4 `PUBLISHED`.
`PUBLISHED` is enough to be in the list, `READY` means that the work on the server is done and is needed for sharing.
**Failure reason**: 0 `FAILURE_REASON_UNSPECIFIED`, 1 `..._TRANSCODE_ERROR`, 2 `..._CONTENT_REMOVAL`, 3 `..._TIMEOUT`, 4
`..._UPLOAD_FAILED` (module `41779`).

There is no request that says "the upload is complete", and none that continues a broken upload.

## 4. The order

### 4.1 The target

Imports go into one playlist, `spotify:playlist:37i9dQZEVXhds8kU6ckEgw`. The address is the same for everybody, the content
belongs to the user (modules `91545`, `63717`; dll), as with "Your Episodes". The list is changed with signals, not with the
usual changes of a playlist (module `85082`). Each signal carries a protobuf message:

| Signal | Fields | When |
| --- | --- | --- |
| `add-temp-library-user-customization-item` | `1` episode, `2` local address | Right after the episode was made |
| `swap-temp-library-user-customization-item` | `1` old episode, `2` new episode, `3` local address | A second attempt made a new episode |
| `delete-temp-library-user-customization-item` | `1` episode | Cancelled |
| `delete-library-user-customization-item` | `1` episode | Deleted. The result is asked for by an id of its own; 404 counts as deleted |

The client hands signals to its core over the bridge. Signals of mixed playlists go out as
`POST /playlist/v2/playlist/{id}/signals` ([playlist-mixing.md](./playlist-mixing.md), 3.2). That these signals use the same
request, which base revision they need, and how the id and the result of the deletion are written there is `unconfirmed`.

### 4.2 One file

1. The file is chosen and its tags are read. Nothing is sent.
2. Cover: the picture chosen by the user, else the one inside the file, goes to `/images`. Without one this is left out.
3. `POST /episodes`. From here on there is something on the server that has to be taken back on a cancel.
4. `add-temp-...`. The song appears in "Local Files" as a temporary row. If only this fails, the upload goes on.
5. The parts of 5 MiB (the last one shorter), in the order of `part_number`, **one after the other**. Progress is bytes sent
   of the size of the file.
6. The next file starts. Files are uploaded one at a time.
7. When no file is waiting any more: ask `/readiness` for each until it is `PUBLISHED` or `READY`.
8. Read the list again until the episode is in it. Then the import is done.
9. If it was only `PUBLISHED`: go on asking slowly until `READY`, for the sharing. The song can already be used.

What the client reads from disk is checked while it uploads: a file whose size changes in between ends the import.

### 4.3 How often it asks

| | Files chosen in the dialog | Upper limit |
| --- | --- | --- |
| Readiness, step 7 | every 10 s | 20 min |
| List, step 8 | every 10 s, after 60 s every 30 s, each request at most 30 s | 20 min |
| Readiness, step 9 | after 30 s, then every 30 s, after 5 min every 5 min | 3 h |
| Readiness for a share button | 10 s, from the fourth on doubling up to 5 min | 40 times |

A failed question is ignored and asked again at the next turn. gravify never asks more often than this.

### 4.4 The rows of the list

- **Temporary**: the row is the local song (`spotify:local:...`) with the attribute `episode_uri`. Under the title stands the
  progress, then "processing".
- **Done**: the row is the episode (`spotify:episode:...`) with the attribute `local_file_uri`. The page leaves the song of
  the PC with that address out of its part "this device only", so that it is there once (module `8012`). When the server
  changes the row is `unconfirmed`.
- Imported music is an episode with the content type music. Its menu is that of a song, without "played" (modules `21802`,
  `6867`).

### 4.5 The entry in an ordinary playlist

- A local song in an ordinary playlist stays as it is: no module changes the row to the episode. Such a row does **not** make
  the song playable on the phone as far as the client shows. Whether the server or the phone connects the two is
  `unconfirmed`.
- The imported episode can be put into any playlist like another episode. Others see it only if it was shared with them
  (public); the client says so in a notice after adding it (module `97471`, texts `add_to_playlist_private_item_...`).
- The job can also put the local song into playlists before the upload. Nothing in this build uses that (module `85082`).

## 5. Limits

| Limit | Value | Where from |
| --- | --- | --- |
| Hours | Free 10, Premium 100. "May change" | public. The client takes the number only from `/quota` |
| Files at once | 10 in the dialog, the same file only once | module `85561` |
| Title, description | 200 and 4000 characters | module `85561` |
| Cover inside the file | JPEG or PNG, at most 10 MiB, else none | module `85561` |
| Cover chosen by the user | At most 10 MB and 10 000 × 10 000 pixels | module `85561` |
| Endings | `.mp3`, `.m4a`, `.aac`, `.adts`, `.wav`, `.aif`, `.aiff`, `.flac` stand next to the file chooser in the dll. That they are its filter is likely, not proven | dll |
| Protected files | Refused by the file chooser | module `43325` |
| What the server takes | Formats, size of a file, length of a file, number of files: `unconfirmed`. The public page says nothing | |

**Hours.** The dialog adds up the lengths of the chosen files. More than what is left, or nothing left, switches the import
button off with a warning. An unknown quota does not switch it off: then only the server decides. The page shows used and
total in whole hours, the total at least 1. The quota is read again each time the list changes (modules `71831`, `8012`).
Whether deleting gives the hours back is `unconfirmed`. Files that stay on the PC do not count (public).

## 6. What the user is told

The client has **no text of its own**. `GET /copies` brings all of them in the language of the account, 96 kinds with one and
more where needed. If one is missing, the whole answer is thrown away and nothing of the feature shows. The texts are kept on
the PC with their `ETag`; after a failure the next try waits 2 s, doubling up to 30 s (modules `14482`, `18163`, `71613`).
They were never fetched, so **the wording is `unconfirmed`**. gravify writes its own texts and does not need this request.

Before the first import a dialog comes once. It has a title and a message (`import_disclosure_message`), two points,
"private" (`import_disclosure_private_subtitle`) and "share" (`import_disclosure_share_subtitle`), the button to go on, and
below it a small print with at least one link to a page of spotify.com (`import_disclosure_footer`). Closing it goes on to
the import as well, but then it comes again the next time (module `85561`). Next to the import button stands one more line
(`content_banner_disclaimer`).

What Spotify says in public, in our words:

- Imported files are private at first. They are not in search, recommendations or charts and earn nothing.
- Only audio the user has the rights to. No advertising, no sensitive data. The Terms of Use and the Platform Rules apply.
- Files may be reviewed, and Spotify may remove content without telling before.
- The Terms: the user keeps what is theirs, but gives Spotify a worldwide licence for it that cannot be taken back, and
  answers for what they upload.
- Music can be shared with up to 10 people, and access can be taken away again. gravify leaves sharing out.

## 7. Cancelling, deleting, errors

**Cancel** (module `85082`): stop the part that is being sent, wait until the running step has ended, then `delete-temp-...`
for every episode that was made for this file. If the row was started on another device, only the signal is sent.

**Delete**: asks first, then `delete-library-user-customization-item`, for several at most 5 at a time. After it the client
reads the list again and takes the song out of what is playing next. If an import of the same song still runs, it waits for
the step in progress and deletes all episodes made for it. The file on the PC is not touched. When the server removes the
uploaded file is `unconfirmed`.

**Errors**:

| What happened | Kind | Try again offered |
| --- | --- | --- |
| No connection, or a wait of 4.3 ran out | connection | Yes. After a wait that ran out it only goes on asking, without a new upload |
| 429 with `reason` `quota`, or `message` "Duration quota exceeded" | hours used up | No |
| 429 with `reason` `capacity` | service full | No |
| 429 with `reason` `rate_limit` or anything else | too many requests | No |
| `FAILED`, transcode error | format not usable | No |
| `FAILED`, content removal | against the rules, text with a link | No |
| `FAILED`, any other reason | processing failed | No |
| Any other status, also 401, 403 and a failed part | general | Yes, if it happened before step 7 |

- Apart from the questions of 4.3 no request is repeated by itself, also not after a 429. `Retry-After` is not read. The next
  file in the row is still tried.
- "Try again" starts at the beginning: new episode, all parts again, `swap-temp-...` in place of `add-temp-...`.
- A failed import of a file chosen in the dialog is remembered only until the client is closed. The code can also keep failures
  over a restart, but only for files that did not come through the file chooser of the client.

## 8. The old way

**What Spotify says today.** The help page "Local files" no longer has any step for getting songs from the PC to the phone
over the network. For iPhone and Android it describes only files that lie on the phone itself ("Local audio files" in the
settings of the phone), brought there by cable, cloud or browser. The announcement of the new way says that files added
earlier go on playing on the device they were added to.

**What the client still has.** Nothing in the interface: no module names it. `Spotify.dll` still holds the code (dll):

- a part "Local File Sync" with the switch `enable_local_sync` and the setting `local_sync.enabled`;
- finding each other by a UDP broadcast, and a connection with the calls `getDesktopList`, `findLocalTracks`, `requestFile`,
  `pushSyncState`, `syncStateChanged`. The PC gives the files out;
- a secret from `lfs-secret-provider/v1/secret`, saved on disk, and a connection that exchanges something at the start and
  checks an HMAC. That the secret is the key of that check is likely, not proven.

Whether it is switched on, for which versions of the phone app, and whether the phone still asks is `unconfirmed`.

**Can the PC's part be built? No.** Three reasons:

1. The names are known, the format is not: port, first message, start of the connection and the messages with the files stand
   only in machine code. Building it means guessing, or taking a private protocol apart.
2. The connection is protected with a secret that Spotify hands to its own programs. Fetching it and answering in place of
   the official client is key handling, which gravify leaves alone.
3. The other end is the Spotify app on the phone, which Spotify can change or switch off at any time, and the public page has
   already dropped it.

What is allowed and works according to the public page: copying the files onto the phone and switching on "Local audio files"
there.

## 9. Public pages

Read on 31 December 2026 without a login:

- [Importing local files](https://support.spotify.com/us/article/importing-local-files/)
- [Local files](https://support.spotify.com/us/article/local-files/)
- [Announcement of 17 December 2026](https://newsroom.spotify.com/2026-12-17/local-files-import-your-audio/)
- [Terms of Use](https://www.spotify.com/us/legal/end-user-agreement/), "User Content"

## 10. What gravify would do

- Off, and not shown as something the user could turn on, until both switches of 2.1 are known to be `true` and the account
  is not that of a child. Reading the switches comes first, because everything hangs on it.
- Own texts, shown before the first import and agreed to with a button. Closing the dialog is a no, other than in the
  official client. They say that the file is uploaded to the user's Spotify account, may be reviewed, and that they need the
  right to do so.
- `POST /images`, `POST /episodes`, the parts and the signals go out **once**. gravify's transport repeats after a 429 by
  itself, which has to be off here (`once`): a repeated `POST /episodes` could make a second episode.
- After a 429 the whole row stops, not only the file. This is stricter than the official client.
- The parts go to the given address without login, client token or other headers of ours, and the address is never written
  into a log.
- Read the file in parts of 5 MiB, never as a whole.
- An unknown quota switches the import off.
- An episode that was made is remembered on disk until it is done or taken back, so that a crash leaves nothing behind.

## 11. To confirm, only with consent

| # | What | How | Writes |
| --- | --- | --- | --- |
| 1 | Are the switches on now? | Start the isolated official client and read the four values | No |
| 2 | Quota, and the answer to an account without the switches | One `GET /quota` | No |
| 3 | The wording | One `GET /copies`, only for comparison | No |
| 4 | The whole way with one own recording of a few seconds: request of the signals, statuses, time until `PUBLISHED`, rows of the list, what the phone shows | One import in the official client, recorded | Yes |
| 5 | Deleting: the request, the hours | Delete the same recording there | Yes |
| 6 | The same with gravify | One import, one cancel, one deletion | Yes |

2 to 6 only after 1 says `true`.
