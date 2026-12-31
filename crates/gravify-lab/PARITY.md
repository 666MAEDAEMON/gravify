# Comparing a frozen reference

Run in the workspace on the lab computer. The lab draws the real interface in memory at 100% scale. It opens no window, signs in to no account and sends no player commands.

```powershell
$build = 'C:\Projects\gravify-ref\tools\cargo-q.ps1'
pwsh -File $build run -p gravify-lab -- --parity home/paired --size 1440x900
pwsh -File $build run -p gravify-lab -- --parity playlist/paired --offline
pwsh -File $build run -p gravify-lab -- --parity all
pwsh -File $build run -p gravify-lab -- --parity-summary
pwsh -File $build test -p gravify-lab
```

Omit the size to run 1440×900, 1920×1080 and 800×600. `all` runs every paired case in [cases.txt](src/parity/cases.txt). Only add reviewed, content-free labels to that file. The summary reads saved metrics for the current UTC day or `--date YYYY-MM-DD` and writes [docs/parity.md](../../docs/parity.md). Dashes identify unmeasured references. A build without a requested page reports a failure. Use the build containing the page under review.

## Offline review

To inspect one result after building, run `.\target\debug\gravify-lab.exe --parity menus/song --review --size 1440x900`. The review switch forces offline mode. Under `%LOCALAPPDATA%\GravifyLab`, compare `reference/menus/song-1440x900.png` with `parity/review/menus/song-1440x900/native.png`. The same folder holds `heat.png`, `elements.tsv`, `unmatched.txt` and `review.json`. Raw text from the render never goes to the report. The lab matches the text in memory before saving counts.

The extra `.page.json` input links a frozen answer by manifest sequence and body hash. The runner resets replay cursors for each case and uses normal snapshot lookup for requests without matching links. It restores the saved scroll via history. Show, episode, book, section and charts captures supply only visible parts of the model. Trigger positions for context menus are unknown, so the runner uses the recorded root origin as the opening point and lets the native component lay out its rows and child menus. Library popups and player tooltips use native pointer events. All effects other than reading recorded data and local pictures are discarded. This checks the rendered state. It cannot establish live permissions, timing or the original click position.

### What completes a capture

A private script decodes the recorded bridge answers with the readers of the local client copy, once for a snapshot, and writes `inputs/<day>.json`: the account, saved states, songs with lyrics, playlist owners, descriptions and capabilities, cover addresses and extracted colors. `inputs/settings.json` holds the preferences read from the recorded Settings page and is edited by hand. Both stay private.

* **Pictures** come from the snapshot by address, otherwise from the same picture recorded in another size that is at least as large. A picture that was not recorded in any size is excluded on both sides: the box where the native page wanted it and the box where the reference shows it.
* **Text the capture does not carry** (descriptions of shows, episodes and books) is a filler of the same number of lines. Its box is excluded.
* **Header colors** come from the element behind a header picture, otherwise from the first line of the header, because the recording names an extracted color for few covers. The gradient below that line is still compared. An episode takes the color of its show.
* **Capabilities and states** of menus, the save buttons, shuffle and lyrics follow what the capture itself shows, then the recorded answers. A state neither names stays unknown.
* **Home** keeps the height of the promotion slot free, so everything below it can be compared. The slot itself is excluded.
* **Dates** such as "1 day ago" become a point in time before the moment of the capture.
* **Paired captures** came without their page file. The lab takes it from another state of the same page: `artist/default` and `playlist/wide-artwork`. The pointer rested on a row of the library in the 1920×1080 ones, which only the picture shows.
* **Header colors below a menu or a dialog** are read beside the menu, and through the 30 % a dialog lets through.
* **Pictures** reach the graphics card a few per frame and then fade in. After the last request a case runs for 14 more frames of 0.1 s.
* Rows of the recommendations under an own playlist are not counted as rows of the playlist. The compact library grid takes its items from the expanded library of the same size.

## Inputs

All paths below are relative to `%LOCALAPPDATA%\GravifyLab`. Keep these files private. The three files for one capture share the stem `reference/<page>/<state>-<width>x<height>`.

* `.png` is the official window at scale 1.
* `.json` holds the recorded DOM boxes. Each entry in `elements` has a testId or shell id, role, rect (x, y, w, h), computed style (fontSize in px, color in RGB) and optional text. Only selected labels need their text recorded.
* `.player.json` carries the snapshot date, route, left and right widths, panel (`peek`, `queue` or `playing`), paused current item, position in milliseconds, volume, shuffle, repeat, upcoming queue, library, optional playlist and masks. [fixture.rs](src/parity/fixture.rs) defines the schema. Each mask is [left, top, width, height] in reference pixels. Obtain all three files at the same viewport and state. Never export a complete player or session object.

Home, album and artist use the same recorded Pathfinder responses that supplied the paired official views. The lab selects the recorded locale and flags for the operation, entity, offset and facet. The runtime fetches through Replay only. The library and playlist use projections of the rows present in the official view because the desktop app obtained them via the native bridge. This measures the visible rows. It does not exercise bridge decoding, pagination, hidden metadata or edits. The player fixture models paused music and a context queue. Playback permissions are approximated. Older captures lack this pairing information and stay unmeasured.

The font loader reads the same sorted Spotify Mix WOFF2 files as the app's folder loader. It uses `GRAVIFY_FONTS` or `decomp/xpui/fonts`. Missing fonts fail the measurement. Artwork comes from Replay first, then `parity-covers`. With no local copy the lab requests only allowlisted public HTTPS image paths, without credentials, query strings or redirects. A 403 or 429 disables subsequent downloads in the run. Use `--offline` for local files only. Missing images retain the UI placeholder and are counted.

## Reading a result

Look in `parity/<UTC day>/<page>/<state>-<width>x<height>/`. A new measurement replaces that case's output on the same day.

* `side.png` has the official reference on the left and gravify on the right.
* `heat.png` shows differences in orange and exclusions in blue. The comparison leaves out the avatar, any transient promotion slot, every box with a picture that was not recorded or that gravify could not load, and the text of shows, episodes and audiobooks that the lab fills with a placeholder. A channel difference up to 8 is ignored. The limit rises to 40 at partially blended edges with both darker and lighter unmasked neighbors. No alignment or rescaling is applied.
* `elements.tsv` lists signed native minus reference deltas in pixels, largest absolute geometry error first. The four columns are x, y, width and height. A row is off if any absolute delta exceeds one. A text flag of 1 means different, font delta is in px and the RGB column is the maximum absolute channel difference. A dash means the measurement is unavailable. Only instrumented text marks carry styles.
* `unmatched.txt` records unequal counts separately. Repeated marks pair in visual order. Different content order or clipping can break correspondence, especially on shelves. Verify the first divergent row in the side image before changing a layout constant.
* `metrics.json` contains counts only. The pixel percentage divides changed pixels by the unmasked area. It includes incomplete UI and absent metadata, but no unavailable artwork. It is not a score for geometry alone.

## Measurements on 2026-12-29

The [summary](../../docs/parity.md) covers the combined music pages, library and panels build of 29 December 2026. That build reads the captured `jam_banner` boolean into the local queue UI and treats unimplemented recommendations and account actions as unavailable. No invitation or account command is issued. An earlier baseline has the original Home and playlist implementations. Its 1440×900 results are under `baseline` in the same private output folder. This distinction matters when comparing builds.

All offsets below are native minus official. The 1440×900 reference has a 420 px library and a collapsed right panel except in the queue case. The library capture and Home capture show the same state.

| Area | Observed difference | Checks for the UI author |
|---|---|---|
| Shell | Main is 16 px too wide whenever the right panel is collapsed. At 800×600 the volume slider is 12.2 px too wide and starts 8.2 px too far left. | Compare the 24 px allowance in `shell::Areas::of` with the 40 px reservation in the panel state. With queue open the panel bounds match. |
| Home | First visible shelf covers start at y 76 versus 616, x 460 versus 476, with side 171.5 versus 154. | The first row of generic cards occupies the space used by other modules in the reference. Check section types, chips and shortcuts before changing shelf margins. The transient slot is masked for pixels but still occupies space in the reference. Shelf positions compare slots, not item identities. |
| Playlist | The header is 270 px tall versus 360. The title starts 242 px farther right and the first row starts at 488 versus 578. The rows start 54 px too early at 800×600 and 96 px too early at 1920×1080. | This reference has a wide artwork header. The implementation uses a square cover beside the title. Check header variant selection. The projection lacks the full header metadata. |
| Album | At 1440×900 the first track starts within 0.1 px vertically and is 15 px wider. At 1920×1080 the header grows 12 px too tall and all rows shift down by 12. At 800×600 the title starts 20 px too low. | Check the height clamp and title placement in the shared header after correcting main width. |
| Artist | At 1920×1080 the five track rows are 1402 versus 680 px wide. At 1440×900 they are 15 px wider and 1 px lower. | The wide reference has a second column starting at x 1166. Check the side-content data and the column-count condition in the artist overview. The measurements cannot distinguish missing supplemental data from a layout decision. |
| Library | All 10 matched rows and the panel bounds match at 1440×900. The library alone differs on 1.91% of pixels. | Inspect the cover column and filter controls first. Their local differences are 3.53% and 3.24%. |
| Queue | All 7 matched rows and the panel bounds match at 1440×900. The panel alone differs on 10.04% of pixels. | Upcoming artwork URLs were absent from the fixture. The 64 px artwork column differs on 49.90% of pixels. Without the invitation banner the following rows start 164 px too early at 280 px width and 144 px too early at 420 px width. |

At 1440×900 the two player clocks and title have matching text and RGB. The native title size is 2 px smaller than the computed size of the reference link. Check the text child before changing that style. The regions above were measured on the heat map within the corresponding reference boxes. Counts for the entire window include other panes.

For an independent run, set `GRAVIFY_PARITY_RUN` to an ASCII name containing
only letters, digits or hyphens. The lab puts the results in a subdirectory
of that name under the day's private parity folder so another checkout's
measurements stay intact. Use `--offline` to limit artwork to the local cache.
