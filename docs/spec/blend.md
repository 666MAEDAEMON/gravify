# Invitation to a Blend

`/blend/invitation`, read from `xpui-routes-blend.js` (modules `8297`, `55922`, `47151`, `41524`, `70394`), its
stylesheet and module `61034` (portraits) of client version 1.3.14.3042. Running client: `unconfirmed`, there is no capture of
the page.

- In the middle of the page: two portraits, "Invite friends", "Pick a friend to create a Blend with—a playlist that
  shows how your music taste matches up." and the white button "Invite".
- The page is as high as the window without 144 px, or without 48 px in a window lower than 800 px. It scrolls then.
- The first portrait is the own one. The second place is a gray gradient with a plus, begins at 0.965 of the diameter,
  and leaves a gap around the first one.
- At the bottom, on `#181818`, a note says who sees what and that at most 10 people can be invited. It is centered from
  1280 px of window width on, and starts at the left below that.

| Width of the page | Portrait | Title | Subtitle | Note |
| --- | --- | --- | --- | --- |
| from 1688 px | 270 px | `headlineMedium` | `bodyMediumBold` | `bodySmall` |
| from 1048 px | 164 px | `titleMedium` | `bodyMedium` | `bodySmall` |
| from 792 px | 164 px | `titleMedium` | `bodySmall` | `marginal` |
| below | 128 px | `titleSmall` | `bodySmall` | `marginal` |

"Invite" asks the server for a link (`POST /v1/generate` of the Blend service), copies "{name} has invited you to join a
Blend on Spotify.  Join on the Spotify mobile app. {link}" and says "Link copied to clipboard". If that fails, a notice
says so.

**gravify** has neither the entry in the menu "Create" nor this page: the request for the link is in no recording, so its
answer is unknown.

The page of a received invitation, `/blend/taste-match/:invitationId`, needs `GET /v3/view-invitation/:id` and
`PUT /v2/join/:id`. gravify does not have them either.
