# Third-party code in this repository

gravify is not affiliated with or endorsed by Spotify.

gravify's own code is Copyright (c) 2026 LoreanXavier and licensed under the GNU General Public License, version 3 or
later (`LICENSE`). The code below keeps its own licenses.

| Path | Origin | License |
| --- | --- | --- |
| `borrowed/rustify-core`, `-player`, `-audio` | [Rustify](https://github.com/Davidonchik/rustify) at `baf7bda` | MIT, `borrowed/LICENSE-rustify` |
| `borrowed/rustify-core/src/playplay` | Same, with data from [SpotiRip-Lossless](https://github.com/mcbabel/SpotiRip-Lossless) | Data: CC BY-NC-SA 4.0, see `playplay/data/NOTICE.md` |
| `vendor/rust-glass` | [rust-glass](https://github.com/MasterKPG/rust-glass) 0.4.0 with Rustify's patches and many changes of gravify's own | MIT or Apache-2.0 |
| `assets/fonts` | [Figtree](https://github.com/erikdkennedy/figtree), Copyright 2022 The Figtree Project Authors, changed by `tools/fonts.py` | SIL Open Font License 1.1, `assets/fonts/OFL.txt` |
| `vendor/symphonia-codec-vorbis` | [Symphonia](https://github.com/pdeljanov/Symphonia) 0.5.5 with one change | MPL-2.0 |

## The Spotify icon

`assets/icon/spotify` has the Spotify logo, which can be chosen as the icon of the program instead of gravify's own. The
Spotify logo is a trademark of Spotify AB; gravify is not made by or connected to Spotify. No license named here covers
it. Its origin is in `assets/icon/spotify/SOURCE.md`.

## The PlayPlay module

`borrowed/rustify-core/src/playplay` contains data under CC BY-NC-SA 4.0, whose terms do not fit the GPL. Therefore:

> Additional permission under GNU GPL version 3 section 7
>
> If you modify this program, or any covered work, by linking or combining it with the PlayPlay module (or a modified
> version of that module), containing parts covered by the terms of the Creative Commons
> Attribution-NonCommercial-ShareAlike 4.0 International license, the licensors of this program grant you additional
> permission to convey the resulting work.

The permission covers gravify's own code. It changes nothing about the data: whoever passes on a copy that contains it has
to keep to its license, also to its condition against commercial use. Code of others under the GPL can only be added if
its authors give the same permission.

When a borrowed module is gone, its row goes too. Progress is in `docs/independence.md`.
