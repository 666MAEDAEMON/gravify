# Player: order, repeat, shuffle, what follows

How `crates/gravify-engine` decides what plays. In the official client this lives in the native core, which was not
decompiled for this. The table says where each rule comes from. `unconfirmed` rows are our choice until they have been
seen in the running client.

| Rule | Source | State |
| --- | --- | --- |
| A manual song survives starting a different context | Queue panel and PlayerAPI.getQueue, §2 of queue.md | confirmed from album to collection. The same manual item remained above the new context |
| Three queue providers are queue, context and autoplay | provider in 18163 and 66713, PlayerAPI.getQueue | all three observed as current |
| Previous restarts near three seconds. Earlier it selects the preceding track | Now Playing Bar §4.2, control-button-skip-back | previous track at 3000 and 3001 ms, restart at 3100 ms. Exact native cutoff unconfirmed |
| Previous near the start of a manual song returns to the preceding context track | Queue and control-button-skip-back | confirmed at 383 ms. The remaining manual song stayed queued and the interrupted one was not reinserted |
| Repeat one survives natural completion. Explicit Next advances and switches repeat **off** | control-button-repeat and control-button-skip-forward | confirmed on an album. Repeat state changed from 2 to 0, aria-checked from mixed to false |
| *Next* on the last song without anything behind it does nothing | `canSkipNext` in `18163` | code: read |
| Repeat all suppresses the autoplay tail | PlayerAPI.getQueue on the last album track | confirmed. Switching to repeat all removed 50 recommendations. Switching it off restored them |
| Shuffle keeps the current track and mixes the rest | Now Playing Bar shuffle and PlayerAPI.getQueue | confirmed. The same track remained current and the context queue grew from 5 to 12 on a 13-track album |
| Turning shuffle off restores context order | Now Playing Bar shuffle and PlayerAPI.getQueue | confirmed. The original next track and five-item context tail returned |
| *Fewer repeats* is the default for shuffle, *Standard* the other choice | `settings.md` 2.10, values `FRESH` and default | confirmed names, the method is ours: the best of 12 random orders |
| Recommendations can already be queued with six album tracks remaining | PlayerAPI.getQueue and Queue panel §2 | confirmed. Request timing and gaplessness unconfirmed |
| When everything has been played the context waits paused at its first song | | unconfirmed |
| Songs that fail are skipped, five failures in a row stop playback | | unconfirmed |
| Dropping an album on the queue adds its tracks | Queue §3, synthetic HTML5 drag | confirmed for append on Now playing and insertion between two manual songs |
| Names and covers for rows come from `decorateContextTracks` and `decorateContextEpisodesOrChapters` | `18163` | code: read |

## Windows 1.3.14.3042 playback checks, 2026-12-29

The operator compared current and next items in memory using the isolated client’s PlayerAPI. No item identifiers were retained. Previous was pressed after paused seeks. The displayed position can differ from the native playback clock, so these samples do not establish a millisecond boundary.

With repeat one active, resuming 1400 ms before the end returned to the same song at zero with repeat still set to one. Explicit Next then selected the expected successor and disabled repeat. The first recommendation was already at index six of nextUp after repeat was disabled. A separate sample had five context songs before the recommendations. A larger collection showed 80 context entries and no recommendations in the returned slice.

On the last album track, Queue showed *Next up* with 50 autoplay entries. Resuming 1450 ms before the end advanced naturally to the predicted first recommendation and left 49. The panel still read *Next up*. Now Playing View showed *Based on*. No text matching “similar” or “autoplay” appeared in that Queue sample. The native request time and any audio gap were outside this measurement.

## Requests

- `GET context-resolve/v1/<uri>`, JSON: `metadata.context_description`, `pages[].tracks[]` with `uri` and `uid`,
  `page_url` and `next_page_url` as `hm://` addresses that map to the same host.
- `POST context-resolve/v1/autoplay`, protobuf body: field 1 the context, field 2 repeated, the songs played last.
  Answer as above.
- The two decorating queries take `uris` (and `includeEpisodeContentRatingsV2` for episodes) and answer with
  `data.tracks[]` or `data.episodes[]`. Items that are gone have the type `NotFound` or `RestrictedContent` and are
  skipped. `GenericError` means that Spotify could not describe the item this time. Our own choice: it is asked for again
  after 5, 10, 20 up to 160 seconds, and then only when the connection comes back.

## The two decks

The engine tells a *deck* what to play and what comes after it, and nothing else. The deck is the only part that knows
the borrowed player. It plays on without a gap by itself and reports the start of each song, and the queue follows. So
the borrowed queue, its shuffle and its search for similar songs are not used.
