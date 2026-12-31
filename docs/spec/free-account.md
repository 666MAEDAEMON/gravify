# A free account

What somebody without Premium meets in gravify, from signing in on. There was no such account to look at. Everything here
was read from code or comes from recorded answers of a Premium account, and what nobody saw is marked `unconfirmed`.

gravify does not block, mute, skip or hide advertisements, lifts no limit of an account and has no other way to a song. It
also refuses nothing by itself: **every order goes to the player or to the other device**, whatever the account is. Only
the words afterwards depend on it.

## How gravify knows

| Point | Read from | State |
| --- | --- | --- |
| The official client takes an account for a free one when the value `catalogue` of the product state, in lower case, is `free` | snapshot bundle, `snapshot-script-3.js`, the selectors of the session | read, a free account was not seen |
| gravify takes `product` from the answer about the account, which every page has already asked for. `free` and `open` are free, in any case of letters | our choice; the recorded answer says `premium` | `unconfirmed`: that this field says `free` or `open` |
| Without the field, or with another word in it, the account is treated like Premium | our choice | tested |

Nothing more is asked for it.

## What happens

| Step | What it meets | State |
| --- | --- | --- |
| Signing in | The same page of Spotify, the same rights | `unconfirmed` for a free account |
| Home, Search, library, pages, playlists, friends, concerts | The same requests. None of them has a condition about the account here | `unconfirmed` that the server answers all of them |
| Lyrics | The same request. Where Spotify has none or refuses, there is what [lyrics.md](lyrics.md) says for songs without | `unconfirmed`, also whether the monthly limit of the official client applies |
| Themes, extensions, settings, numbers | On this PC only | tested without any account data |
| Files of this PC, with Key & tempo | They need neither a license nor a session | code; tested with a made-up free account only up to the order for the player |
| A song of Spotify on this PC | The order goes out. The license is expected to be refused (`403`), and playing fails | `unconfirmed` what exactly the server refuses |
| Another device | The list is the same. A device that may not be used says so itself, as `premium_required` or another reason, see [devices.md](devices.md) §7 | `unconfirmed` which orders a phone takes from a free account |
| Starting a Jam | Follows the tier in the product state, see [jam.md](jam.md) §1 | read |

## What gravify says

- When playing here fails, the account is free, the PC is online and it was a song of Spotify: "Music from Spotify plays on
  this PC only with Premium. You can choose another device of yours instead." with **Show devices**. That is said once
  after signing in. Later failures only say the first sentence.
- A file, a podcast and an order for another device fail for other reasons and keep "Can't play the current song."
- The devices panel has three sentences above the list: the same, that files on this PC play without it, and that the
  devices below can be controlled as far as Spotify allows.
- No page, button or message asks to buy anything, apart from the two places the official client has: a device that says
  `premium_required`, and joining a Jam from elsewhere.

## Advertisements

They only play on the other device, because gravify plays no song of Spotify for such an account. A track with
`is_advertisement` = `true` is one ([devices.md](devices.md); the field was read, not seen in a recorded answer).

- The player says "Advertisement", or the title and the sponsor when there are some, and has the two buttons for an
  opinion in place of shuffle and repeat. What the device does not allow, such as seeking or skipping, is off.
- The panel of the song opens by itself, as in the official client. It says that it is an advertisement and on which device
  it plays.
- The extensions leave it alone: no loop, no mark, no skip rule and no count.

Tests: `crates/gravify-state/src/free.rs`, `crates/gravify-lab/tests/free_account.rs`, and
`an_advertisement_is_shown_as_one_and_not_looked_up` in `crates/gravify-engine/src/connect/cluster.rs`.
`gravify-lab --free` draws every page with a made-up free account.
