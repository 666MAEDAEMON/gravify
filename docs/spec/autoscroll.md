# Middle-click scrolling

The reference is Chromium, which the official client is built on. The values were read from Chromium's published
source on 2026-12-29 (`autoscroll_controller.cc`, `fixed_velocity_curve.cc`, `render_widget_host_impl.cc`).
The Home viewport was tested below. Other targets remain unconfirmed unless noted.

- A middle press on something that can scroll starts it. A press on a link, button or other control does not.
- On Home, a horizontal shelf and its vertical parent can both be targets. In the tested diagonals the shelf moved alone once horizontal travel exceeded the dead zone. See the measurements below.
- Within 15 px of the origin an axis stands still. Beyond that its speed is `0.04 * distance ^ 2.2` pixels per second,
  with the distance measured from the origin, not from the edge of the dead zone. The speed formula applies to the moving axis.
- Releasing the middle button before the pointer left the dead zone locks the mode on. Releasing it later ends it.
- While locked, the next press of any button ends it, and that press does nothing else.
- Escape ended the live test. Wheel input did not cancel the locked mode in the tests below. Focus loss and target removal remain unconfirmed.
- The cursor shows the direction of travel, limited to the axes that have a target. In the dead zone it shows the
  origin symbol for one or both axes. The origin marker stays where the press was.

## Windows desktop 1.3.14.3042, Home viewport

A posted WM_MBUTTONDOWN on the off-screen browser window delivered mousedown but also activated the window. The operator stopped that attempt and minimized it. Avoid posting this message during background work. Subsequent measurements used CDP Input.dispatchMouseEvent for the middle press, movement and release. Posted WM_MOUSEMOVE alone did not reach the page in the off-screen setup. Physical pointer behavior remains unconfirmed.

### Activation and release

Press on blank space in the main scrolling viewport. Releasing at 15 px from the origin still latched the mode. Moving to 60 px after release then scrolled 203 px in about 0.62 s. Releasing at 16 px or 30 px ended the mode. This distinguishes the **15 px release boundary** from the smallest steady speed visible in the samples.

With the button held, stopping displacement at a fixed offset gave an approximately constant velocity. Release stopped the movement. In latched mode either Escape or the next left or middle press stopped it. The page received the terminating mouseup but no matching mousedown. A wheel event alone did **not** stop the latched movement. After a posted notch at a 60 px offset the viewport still moved 105 px over about 0.32 s late in the observation window. A separate CDP wheel test also continued at roughly 327 px/s.

### Vertical speed

The operator fitted scrollTop against animation-frame time over the steady portion of each hold, excluding the initial 110 ms and final 30 ms. Positive offsets point down. These are CSS pixels at scale 1.

| Offset (px) | Observed px/s | Formula px/s outside dead zone |
| ---: | ---: | ---: |
| −60 | −326.6 | −326.6 |
| −30 | −70.2 | −71.1 |
| −19 | −25.8 | −26.0 |
| 0 to 15 | 0 | 0 |
| 16 to 18 | no sustained movement | 17.8 to 23.1 |
| 19 | 25.7 | 26.0 |
| 20 | 29.2 | 29.1 |
| 30 | 71.0 | 71.1 |
| 45 | 173.5 | 173.4 |
| 60 | 326.6 | 326.6 |
| 90 | 792.9 to 796.8 | 796.9 |

Use the full signed displacement outside the dead zone. Subtracting 15 before applying the power would give a substantially slower result. The 16–18 px observations were at about 240 frames/s. The reason for the low-speed cutoff remains unconfirmed.

### Marker

An 80 × 80 CDP capture centered on the origin was pixel-identical before and after latching, including after moving 15 px. A separate PrintWindow capture of a 71 × 71 region around the same origin also showed zero changed pixels while latched. No separate visible lab popup appeared. This capture does not include the hardware cursor. The marker shape, color, size and persistence require a physical pointer check.

### Nested shelf

In a second session on Home, each gesture began on blank space in a horizontal shelf. The scrollable page started at 294 px. CDP delivered the middle press and one diagonal move. The operator held the new position for about 870 ms and released. Both targets had room to move.

| Offset X, Y (px) | Shelf movement (px) | Page movement (px) |
| --- | ---: | ---: |
| 0, 60 | 0 | 284 |
| 14, 60 | 0 | 284 |
| 30, 60 | 62 | 0 |
| 60, 60 | 284 | 0 |

A smaller horizontal offset could take precedence over a larger vertical offset. Do not apply both velocities simultaneously to this shelf and its parent. Other combinations of nested scroll containers remain unconfirmed.
