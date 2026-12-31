# Recents page

`/recents`, read from module `99963` and the stylesheet `xpui-routes-recents.css` of client version 1.3.14.3042. The
measures come from a capture at 800x600. The captures at 1440x900 and 1920x1080 show the page while it loads.

## Data

- Pages of 100 entries, kept fresh for 15 minutes and dropped after 5 minutes without use. The next page loads when the
  end of the list comes into view.
- An entry was played, saved or shared. Several plays from one album or playlist on a day are one entry with the played
  songs or episodes below it.
- Entries stand under the day. The heading is a relative date for the last days and a numeric date before that.
- The chips "Music" and "Podcasts" reload the list. "Audiobooks" exists in the code and was not offered on the account.

## Rows

| Part | Measure |
| --- | --- |
| Column | the column of What's New, at most 800 px |
| Title | 48 px below the top bar |
| Heading of a day | 45 px, and 24 px more above every day but the first |
| Row | 72 px, reaches 8 px to the left of the column |
| Cover of an entry with songs below it | 64 px, arrow 24 px from the right edge |
| Cover of any other entry | 48 px, inset 4 px more, dots 20 px from the right edge |
| Title and second line | regular 16 px in white, 14 px subdued, 24 px apart |

- The second line lists parts between dots, such as the number of songs, the kind and the creator. Artists and
  creators are links. A saved entry begins the line with a green check.
- Under the pointer the row becomes lighter and play appears over the cover.
- The arrow opens what was played below the entry in 400 ms. Its name is "Expand {title}" or "Collapse {title}".
- A click on the row opens its page. An entry that has only the number of its songs as a title opens and closes instead.
- While the first page loads, the title stands above the loading dots, without chips.

### Several covers

Read from `99963`, `70527` and their style sheet, `unconfirmed` in the running client.

- An entry without a name shows the cover of what is below it when that is one thing, and the first three covers behind
  one another when there are more. It has no play button.
- An entry that was saved or shared, not played, and has something below it shows the same with its own cover in front, at
  the lower left corner, 40 % as large and without a shadow. Where there are fewer than three covers, blank ones fill up.
- The covers stand in the box of 64 px, seen from 400 px away and from a point half a box to the right of it. The second
  is 55 px and the third 120 px further away, so they become smaller and move to the right. The first is 85 % of the box,
  with only two covers 90 %, starts at the left edge and is centered. With the own cover in front it is 77 %, starts at
  the top and 10 % of itself further to the right. Each has a shadow of 6 px at 25 %.

Unconfirmed in the running client: the rows below an opened entry, and the numeric headings.

## gravify without the history service

If the service fails, the same rows show the "Recently played" shelf of Home, or else what was played since the start.
There are no chips and no days then.
