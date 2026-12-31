# Cards, episode rows and the pages of episodes and books: measured geometry

How large things are in the official client `1.3.14.3042`. Read from the element boxes and pictures of the isolated
client at 800x600, 1440x900 and 1920x1080 on 29 December 2026, not from its style sheets, except where a module is named. What
was not seen is marked `unconfirmed`. Points and pixels are the same here.

## Cards

- A card has 12 of padding. Below the cover: 8, the title in lines of 22 (two at most), a gap of 4, the second text in
  lines of 20 (two at most), 12 of padding. Without a second text the gap of 4 stays. Episode cards have a gap of 6.
- A row of a grid is as high as its tallest card. Pages with sections add 24 between rows. The grids of followed
  people and of the search categories add nothing.
- The words below a playlist end 12 before the right edge of its cover. Albums, artists, shows, episodes, books and
  genres use the whole width. Seen on 82 cards with a title of two lines. Playlists on Home had no such title:
  `unconfirmed` there.
- Second text: a playlist in search always names its maker ("By ..."), elsewhere its description if it has one. An
  album in search has year and artist. Genres have none. A person has "Profile". A book names all its authors.
- Explicit: a box of 16 with the letter E, in the tinted surface color. The dot between date and length takes 16.
  Episode cards on Home (shelf cards with or without a release date, and feed big cards) display the `E` badge before
  the subtitle/date line when `contentRating.label`, `contentRatingsV2.labels`, or
  `consumptionExperienceTrait.contentRatings` marks the episode explicit (`includeEpisodeContentRatingsV2: true` on
  `home` and `homeSection`, modules `67431`, `61637`).
- A carousel that goes on behind an edge fades over 120 there. Home shelves fade to 0.3, the carousels of search and
  the rows of filters to nothing. The left edge is `unconfirmed`, only the right one was in the pictures.

## Episode row

Used by the show page, the search for podcasts and episodes, and the feed. The list in search is 732 wide at most and
begins at the left margin (`xpui-routes-search.css`, captures `search/podcasts-and-episodes`). How wide the feed is and
where it begins is `unconfirmed`. Distances from the top of the row:

- A line of 1 at the top. Cover at 17, 12 from the left, 99 high, 176 wide for a video and 99 for sound.
- Words 24 right of the cover: title (16) at 17, name of the show (14) at 43, two lines of description at 79, date
  and length at 131. The buttons have their center at 183: save on the left, a white play button of 32 on the right.
- The row is 224 high, 226 with a progress bar.
- A blue dot of 8 stands before the title when the episode came out less than 7 days ago and at most 5 minutes were
  played.
- The date is "Today", the weekday within this week, otherwise "Dec 24". That a week starts on Monday is `unconfirmed`.
- Not started: date and length bold and white, "36 min 43 sec", from an hour on "1 hr 26 min". Started: "1 hr 34 min
  left" in the subdued color and a bar of 85x4.
- The layout below 600 points of width was not seen: `unconfirmed`.

## Headers of shows, episodes and books

- A title that needs more than one line is broken so that its lines are about equally long.
- An episode with a 16:9 picture shows it behind the header instead of the color (`xpui-routes-episode.js`, prop
  `backgroundImages`, from the wide cover of the visual identity). It covers the width of the page and two fifths of
  the height of the window, drawn a tenth larger and shrinking to its size while the page scrolls, 15 % from the top,
  under a shade that goes from nothing to 60 % black. The header cuts it off. That it moves away with the header is
  `unconfirmed`.
- Row of buttons: 768 points and wider, icons of 32 with the padding of the page (16 to 24) between them. Below that
  icons of 24 with 16.
- Line above the buttons: "Video" with its badge, date and length, separated by dots that take 13. With a progress bar
  the line is 2 higher.

## Description

- Shows and episodes show 4 lines, books 7. The last line ends early, after a whole word (the official client also cuts inside of one), and "... Show more" stands on a
  line of its own below, bold and white. How far the last line reaches is `unconfirmed`, it differed from page to page.
- The text of an episode is 672 wide at most, those of shows and books use the column. After the button 24, before
  "See all episodes" 44.

## Books

- The big button of a book that is not included is green with a lock, those of its chapters white with a lock.
- A chapter is 108 high: a line at the top, title (16) at 10, length at 40, buttons at 68.
- Rating: number in bold, outlined star, count in brackets at half opacity, in one chip 32 high. A dot follows it.

## Covers of collections

- Liked Songs and Your Episodes have a picture each that belongs to no account (`xpui-snapshot.js` names the addresses
  under `your-episodes/`). Other collections have none of these two.
- Your Episodes: a ground from `#006450` at the top to `#005e4b` at the bottom, a filled bookmark in `#1ed760` in the middle,
  a third of the cover wide. Measured in the library at 48 points.
