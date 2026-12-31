# Desktop miniplayer layout

Read alongside [Window and native host, §6](window-and-native.md#6-mini-player-document-picture-in-picture).
Evidence from the Document PiP components in modules 92997 and 58870, the desktop
styles in xpui-pip-mini-player.css and pip-mini-player-snapshot.css, and the
English PiP strings. **Unconfirmed in the running client.** The operator has
no reference captures for this window yet.

* At a height of 171 px and up, media occupies the upper part of the window.
  Artwork fits inside the frame, has an 8 px radius and stops growing at 640 px.
  The context strip takes 64 px. On pointer entry the controls appear over the
  media with 6 px side insets. The idle view has a 2 px progress strip. The
  style timings are 125 ms on entry and 300 ms on exit. The untinted background
  uses a gray top gradient, longer in the two compact layouts. The idle edge
  indicator is passive. Scrubbing belongs to the controls.
* At 499 px and up the Queue setting can show upcoming items below the
  context. The media then uses the smaller of 260 px and the width less 6 px.
* At 133–170 px, artwork and context share a row above 52 px of controls.
  The content has 8 px padding and gaps of 12 px across and 8 px down.
* At 132 px and below, the strip has a minimum 32 px cover, 40 px text
  area, 5 px adjustable divider and 80 px controls area. Width affects
  which 32 px controls fit. The spacing tightens below 320 px.
* The desktop drag region is 26 px tall with window controls on the right.
  Settings below it use up to 350 px with 16 px padding and 12 px gaps.
  They include background color and queue switches. Video has a quality
  indication. The Connect bar takes 16 px.

Compare the idle, hover, scrub, volume and settings states at 300×300 and
425×300, then resize across each height boundary. Verify control order,
background tint, font metrics, empty and ad copy, queue defaults, caption
placement and remote bar against operator captures. The lyrics switch is a
gravify feature requested for this window. Its presence here is unconfirmed
in the desktop client. The official one has a row for the quality of the
video. gravify offers no choice of quality, so it has no such row.

With the keys, opening the settings moves the focus to their first control,
and Escape or the close button brings it back to the button that opened them.
