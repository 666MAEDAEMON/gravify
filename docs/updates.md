# Updates

gravify looks for a newer version by itself, loads it in the background and uses it from the next start on. The code is
in `crates/gravify-setup` (finding, checking, exchanging), `crates/gravify-app/src/updates.rs` (when that happens) and
`crates/gravify-release` (signing).

## Channels

| | Stable | Nightly |
| --- | --- | --- |
| Tag on GitHub | `v0.2.0` | always `nightly`, a pre-release that is replaced |
| Version | `0.2.0` | `0.2.0-nightly.202612301845`, the minute of the build in UTC |
| Where the version is read | in the tag | in the title, `gravify 0.2.0-nightly.202612301845` |

A build follows the channel that it comes from until another one is chosen in Settings > gravify. Within a channel only
a newer version counts. After a change of the channel its version counts even when it is older, because that is what the
change is for.

A nightly build is older than the release with the same number. So after a release the version in `Cargo.toml` goes up
at once, or the next nightly builds would count as older than that release.

## What happens when

- **Start.** One small file is read. Only when it names another version than the running one, the settings and the files
  of the update are read as well. A program that is ready is put in place before anything else is opened. A version that
  is known but not loaded is waited for once, in the small update window. Escape or the cross opens this version instead.
  The window also gives up by itself: no connection within 4 seconds, silence for 6, or more than 25 seconds to go after
  the first 5.
- **While the window is being made.** The first question goes out at the same time. If the answer names a new version
  before the first picture, gravify starts again with the update window. After the first picture it never does: whoever
  listens already is not interrupted.
- **Running.** A look every hour, within five minutes after the computer was asleep, and after failures in 1, 5 and 20
  minutes. A download in the background takes at most 3 MB per second, on Windows with low priority. Then the title bar
  and the profile menu offer "Restart to update". The song and its position, what comes next, the page and the window
  come back. Without that click the version is used at the next start.
- **No network, a limit of GitHub, no such release.** Nothing is shown except a line in the settings. While the
  repository is private, GitHub answers 404, which means "nothing newer".
- **The switch for updates is off.** gravify does not ask GitHub by itself. "Check now" in the settings still does.

`GRAVIFY_BUILD_VERSION` gives a build its version. Without it that is the version in `Cargo.toml`. Debug builds, and
builds that lie in a folder of cargo, do not look for updates.

## Checks

- Only HTTPS, only `api.github.com`, `github.com` and `*.githubusercontent.com`, also after a redirect.
- The size and SHA-256 that GitHub names for the file.
- A file that arrived whole and is still not ours is not loaded a second time by itself.
- An Ed25519 signature over the line for this system in `feed.json`. The line names the version, the system, the file, where
  in it the program is, and the size and SHA-256 of both. It is checked before the file is loaded. The public key is in
  `crates/gravify-setup/src/release_key.rs`.
- The program is checked again before it is put in place, and once more in its place, directly before the start. On
  Windows nobody can write to it between that check and the start.
- What was kept of the last answer is looked at like a new one when it is read again. "Restart to update" never takes an
  older version than the one that was offered.

There are no files only for updates. gravify takes the program out of what people load as well: `gravify-portable.zip` on
Windows, and the `.tar.gz` or the `.AppImage` on Linux. Beside them a release only has the small `feed.json`.

## Exchange

The program that runs is renamed to `.old`, the new one takes its name and is started. When its first picture is there
it makes the file `up`, and the old one ends. When it ends with an error, or nothing is there after 45 seconds, the old
one gets its name back and opens. That version is then not offered again by itself. "Check now" tries it once more.

| | Replaces itself |
| --- | --- |
| Windows x86-64, installed or portable | yes |
| Linux x86-64, `install.sh` or a folder that can be written | yes |
| Linux x86-64, AppImage | yes, the whole image |
| Linux, folder that cannot be written | no, "Get the update" opens the page |
| macOS | no, "Get the update" opens the page. A copy that is not signed by Apple would be stopped after the exchange |
| Built for another processor, such as ARM | no, "Get the update" opens the page. There are no files for it |

The settings say which of the two it is. Where gravify replaces itself, the switch is called "Update automatically". Where it
only looks, it is called "Check for updates automatically", with a line that says that you download the new version
yourself. A copy that does not look at all shows its version and no switch.

## Making a release

Once, on the computer that makes the releases:

```text
cargo run --release -p gravify-release -- key
```

This makes `%USERPROFILE%\gravify-release-keys` (`~/gravify-release-keys` on other systems, or the folder in
`GRAVIFY_RELEASE_KEYS`) and writes the public half into the sources. A key that is there is never replaced. **Keep a copy of that folder.** Without it no copy of gravify out there can be updated again. The key
never goes into the repository, to GitHub or into a log.

Then, for each release, with the commit pushed:

```text
pwsh -File tools\publish.ps1 stable
pwsh -File tools\publish.ps1 stable -System windows
pwsh -File tools\publish.ps1 nightly
```

GitHub builds for the three systems (`.github/workflows/release.yml`) and starts what it built: the build fails when the
program ends by itself or its window is empty (`tools/start-check.py`). The pictures are kept as `started-<system>`.
To repeat only one system by hand, start the workflow with `system` set to `windows`, `linux` or `macos`. The
script loads the files, signs them, and writes `feed.json` and `NOTES.md` into `target\dist\<version>`. The changes
in `NOTES.md` come from `docs\releases\<version>.md` if there is one, otherwise from the titles of the commits. The script
publishes nothing. At the end it says which commands do that. While a nightly release is exchanged there is none for some
seconds, which counts as "nothing newer".

`THIRD_PARTY.md` names every package in the program and has the words of its license. After a change of `Cargo.lock`, of
a font or of `NOTICE.md`, make it again with `cargo run -p gravify-release -- licenses` and commit it. The release
scripts check it before they build, and CI does too: they fail when it is old, when `licenses/rust.txt` is for another
Rust or `licenses/appimage.txt` for another AppImage runtime, when a package has no license text, or when a license does
not go together with GPL-3.0-or-later. Texts that a package leaves out are kept in `crates/gravify-release/licenses`,
also those of the Rust standard library and of the AppImage runtime, which belong to the versions in `release.yml` and
`tools/release-linux.sh`. The file is in the program, lies beside the installed and the portable copy, and is in the
archive for Linux, the AppImage and the disk image.

## Trying it

Builds with the feature `silent` take updates only from `GRAVIFY_UPDATE_FEED`, an address on this computer, signed with
`GRAVIFY_UPDATE_KEY`. `gravify-lab --update-window out.png` draws the update window.
