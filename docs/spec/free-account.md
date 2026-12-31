# A free account

What somebody without Premium meets in gravify, from signing in on. gravify was built and tested with a Premium account.
What is said about free ones comes from code, and from **one tester with a free account** who used 0.9.0 on Windows 10 and
sent a recording and a picture of the settings. What nobody saw is marked `unconfirmed`.

gravify does not block, mute, skip or hide advertisements and refuses nothing by itself: **every order goes to the player
or to the other device**, whatever the account is, and a failure is told in the same words.

## How gravify knows

| Point | Read from | State |
| --- | --- | --- |
| The official client takes an account for a free one when the value `catalogue` of the product state, in lower case, is `free` | snapshot bundle, `snapshot-script-3.js`, the selectors of the session | read, a free account was not seen |
| The answer about the account has a field `product`. gravify only writes it into its log | the recorded answer says `premium` | `unconfirmed`: what it says for a free account |

## What happens

| Step | What it meets | State |
| --- | --- | --- |
| Signing in | The same page of Spotify, the same rights | works for the tester |
| A song of Spotify on this PC | It plays | works for the tester |
| How good it sounds | 320 kbit/s is refused with `403`, and the reader takes 160 kbit/s. The settings offer "Very high" all the same | the order of the formats is tested; `unconfirmed` that every free account is refused |
| Home, Search, library, pages, playlists, friends, concerts | The same requests. None of them has a condition about the account here | `unconfirmed` that the server answers all of them |
| Lyrics | The same request. Where Spotify has none or refuses, there is what [lyrics.md](lyrics.md) says for songs without | `unconfirmed`, also whether the monthly limit of the official client applies |
| Themes, extensions, settings, numbers | On this PC only | tested without any account data |
| Files of this PC, with Key & tempo | They need neither a license nor a session | tested with a made-up free account only up to the order for the player |
| Another device | The list is the same. A device that may not be used says so itself, as `premium_required` or another reason, see [devices.md](devices.md) §7 | `unconfirmed` which orders a phone takes from a free account |
| Starting a Jam | Follows the tier in the product state, see [jam.md](jam.md) §1 | read |

No page, button or message asks to buy anything, apart from the two places the official client has: a device that says
`premium_required`, and joining a Jam from elsewhere.

0.9.0 said "Music from Spotify plays on this PC only with Premium" when a song failed, and in the devices panel. That was
a guess, and it was wrong.

## Advertisements

A track with `is_advertisement` = `true` is one ([devices.md](devices.md); the field was read, not seen in a recorded
answer).

- The player says "Advertisement", or the title and the sponsor when there are some, and has the two buttons for an
  opinion in place of shuffle and repeat. What the device does not allow, such as seeking or skipping, is off.
- The panel of the song opens by itself, as in the official client. It says that it is an advertisement and on which device
  it plays.
- The extensions leave it alone: no loop, no mark, no skip rule and no count.

Tests: `crates/gravify-lab/tests/free_account.rs`, and `an_advertisement_is_shown_as_one_and_not_looked_up` in
`crates/gravify-engine/src/connect/cluster.rs`. `gravify-lab --free` draws every page with a made-up free account.
