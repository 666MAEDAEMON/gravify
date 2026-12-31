# Concerts

How the official client shows live events: one concert, the feed on `/concerts`, the window for the place and all
concerts of an artist.

Evidence: modules named in each section, their CSS, and the answers recorded on 30 December 2026 with
`live_check -- wanted`. **Running client: `unconfirmed` for the look of all four.** No picture of the official pages
exists yet. [What a picture has to settle](#what-a-picture-has-to-settle) lists the open points.

Flags read in the running client: `enableEntityHeaderNew` is off, so the older header applies. Not known:
`enableConcertsNotInterested`, `enableConcertsReportIssue`, `enableConcertDistanceRadius`,
`enableDynamicLiveEventsFeed`, `enableConcertCampaignCard`. All default to off in the code.

## Dates

Module `14392`. Times are those at the venue: the first 16 characters of the date count, the offset is ignored. Only
the question whether an event is over compares the whole date with now.

| Use | Form |
| --- | --- |
| Badge | Apr 23 |
| Line of a concert | Fri, Apr 23 • 8:00 PM |
| Row in a group | Fri 8:00 PM |
| Range on one day | Fri, Apr 23 |
| Range in one month | Apr 3–5 |
| Range over two months | Apr 30–May 2 |
| Range on the button for dates | Apr 3 - Apr 5 |

## One concert

`/concert/:id`, chunk `xpui-routes-concert` (module `76924`), request `concert` with `uri` and `authenticated: true`.
A concert that cannot be loaded shows "We couldn't find the concert you're looking for."

**Header** (`31583`, `42819`, `54811`): 40 % of the window with the wide picture of the first artist behind it, darkened
to black at 60 % towards the bottom. Without a picture the usual height, on the color. In it, from top to bottom: the day
on a black tile at 60 % (radius 8, 16 px at the sides, `titleSmall`), 24 px, the name of the event in the size every
header uses, and the genres as the usual chips on one line that scrolls (`31750`, `23311`, `11911`). They are sorted by
weight, the lowest first, and lead to `/concerts/genre/<id>-<name>`. The color is the `higherContrast` ground of the wide picture of the first artist. The bar
at the top gets the name of the event and no play button.

**Below the header** (32 px at the sides, 32 px above and 20 px below the block):

1. Place, `titleSmall`: venue, city, region and country, joined by commas, without empty parts and without "unknown".
   Leads to the page of the venue, without a venue to `maps.google.com` with the place and its coordinates. If the place
   has a source to name, its title follows as a small subdued link.
2. Day and time, `bodySmall`, subdued. Then "{0}+ saves", if there is a number.
3. Buttons, 38 px above and below, 24 px apart: Save (32 px, outline of 1 px in white, with a plus in front; saved: green
   ground, black text, a tick in front), Copy link, More options.
4. Setlist, if there is one: `titleSmall`, 16 px, a card of at most 200 px.
5. Offers, unless the event is over.

**Save** (`87580` area of the chunk): tooltip "Want to save an event for later? Tap here.". Requests `addConcertToLibrary`
and `removeConcertFromLibrary` with `concertUri`. Messages: "Saved to Your Library. We'll remind you about this event.",
"Removed from Your Library.", "Something went wrong. Please try again.". The button is not there when the event is over.

**Offers**: "Tickets available on" (`titleSmall`) if one of them leads to a ticket page, not all are sold out and the
event is not cancelled. 24 px below it rows in lines, 16 px apart. A row is 80 px high, at least 420 px wide, `#282828`,
radius 4:

- a picture of the provider of 80 px on `#a7a7a7`, or a black ticket;
- after 16 px one line with the state: "Cancelled" and "Sold out" subdued, "Few left", "On sale", "Presale" in bold
  14 px, "On sale soon" with the date below in green. An offer that leads to a page of the event has no state;
- "from {0}" with the price in green, then the provider, subdued;
- a small green button with the icon for links at the end, 16 px from the edge: "View event" for a page of the event, or
  when sold out, cancelled or the presale is over; "Buy tickets" when Spotify sells them; otherwise "Find tickets".
  The whole row opens the address of the offer in the browser.

**An event that is over**: "Event ended" (`titleSmall`) and the link "Check out more upcoming events for more
recommendations" to `/concerts`, 24 px below the buttons, 8 px apart. Otherwise two lines (`marginal`, subdued), 20 px
below the offers: "Spotify earns commissions from ticket sales on our platform." and "All times are local to the venue
timezone."

**Line-up** (`10641`), 48 px below: one shelf for each artist. "Lineup" stands over the first only, "See all" leads to the
artist. The first card is twice as wide as the others (360 px, 272 px high, radius 8) and has the picture of the artist
under a gradient to black at 70 % with the name in `titleMedium` at the lower left, 16 px from the edges, on at most two
lines. Playlists with the format `artistsets` follow, then the popular releases. Cards are 180 px wide. Below the shelf:
"Next concert near {0}:" with day and city of the next concert that is not this one, and "On tour:" with "View all
upcoming concerts ({0})", which leads to all concerts of the artist.

**Venue** (32 px above, at most 600 px wide): "Venue" (`titleSmall`), 24 px, then a card (`#1f1f1f`, under the pointer
`#2a2a2a`, radius 8, 12 px at the sides and 16 px above and below) with the pin of a map, the name in bold and underlined
and the address. It leads to the page of the venue. Without a page it is a plain row. Then, 16 px apart: the icon for
information with "Doors at {0} • Show at {0}" and the age restriction; a ticket with "See more events in {0}", which leads
to `/concerts/location/<geonameId>-<name>` of the area.

**Similar events** (`73390`, `38173`, 40 px above): one line of cards with "See all" to `/concerts`. The first card is
"Browse more concerts" with a picture from `concerts.spotifycdn.com`.

**Card of a concert** (`38173`): 280 px high, 12 px inside, radius 8, `#1f1f1f` under the pointer. A square picture
(radius 8) with the day on a black tile of 48 px at 60 % (radius 4), 8 px from its corner: month in `bodySmall` over the
day in bold. 8 px below the name in `bodyMedium` on at most two lines, then one subdued line in `bodySmall`.

**Menu** (`20434`): Pin (only where the caller knows that it can be pinned; the page does not, Your Library does: "Pin
event", "Unpin event"), Share with "Copy link to Concert", "Not interested in this event", "Not interested in this artist", "Flag an
issue". The two lines with "Not interested" need `enableConcertsNotInterested` and are missing when the event is over.
They send `concertNotInterestedSet` with either `concertUri` or `artistUri`, the other one is `null`. Messages for 7
seconds with "Undo" (`concertNotInterestedUndo`): "You won't see recommendations for this event", "You won't see
recommendations for this artist"; refused, also when it was the undo: "There was an issue saving your preferences". An undo that works says nothing. Then
the concert is loaded again.

## Live events

`/concerts`, module `32532`. Requests `concertLocationDetails`, `concertConcepts` and `concertFeed`, which is kept for 60
seconds. gravify asks for a feed again after 5 minutes, and shows the old one meanwhile.

**Addresses** (`83160`): `/concerts/location/<geonameId>-<name>/genre/<concept>-<name>` with the parameters `startDate`,
`endDate`, `radius` and `genres`. Everything in a name that is not a letter, digit or underscore becomes a dash.

**Header**: small, "Live Events" on `#7358ff`. The bar at the top gets the same text.

**Filters**, 32 px below the header, 8 px apart, 24 px above the feed, on more lines if they do not fit:

1. A round button with a cross and an outline, once a place, a day or a genre is chosen. It goes back to `/concerts`.
2. The place: outline with a pin, green once another place or distance than the usual is chosen. A distance other than 100
   km is added as "+{0}km". Opens Change location.
3. The days: a calendar and "Select dates", outline, green with the range once chosen. From a width of 1024 px "This
   weekend" and "Next weekend" follow as chips, 4 px apart, green when they are the chosen range. A click on a chosen one
   takes it back. A weekend is Friday to Sunday; the current one does not start before today. On a Sunday
   it is that day where weeks start on Monday, otherwise the one that comes.
4. "All genres" without an icon, outline, green with the name of the first and "+{0}" for the others once chosen.

**Feed**: sections with a title, 16 to 24 px apart. Titles by key: "Recommended for you", "Popular concerts", "Discover
concerts near you", "Venues we think you'll like", "Recently viewed"; any other key is the title itself. The description
stands above the title, small and subdued. Fewer than five events stand in a grid, more in a shelf with "See all" if the
section has an address (`spotify:concert-gallery:`). Cards are 180 px wide. The second line of a card is venue and city.
Several concerts of one artist are one card with "{range} • {0} events" and no day on the picture. It opens a window with
them.

**Card of a venue** (`20543`, `28177`): its picture, or a building of 48 px, then who plays there, small and subdued on
two lines, "{0} and more" if there are others. It leads to the page of the venue. gravify has no such page and opens the
name of the venue on a map, like the header of a concert without one.

**Window of a group**: 800 px and at most 80 % of the window, `#181818`, radius 5, 16 px inside and 40 px at the end. A
cross on a black circle at the upper right. Artist (picture of 48 px, name in bold, "{0} concerts near {1}"), then rows with
8 px inside, white at 10 % under the pointer: a tile with the day (white at 10 %, month in `marginalBold`), the name in
bold, weekday and time, venue and city in equal columns. A row opens the concert.

**All events**: a section `AllEvents` has `sections` with `key` and `concerts`, and a `paginationKey` for the next page. A
key that is a day gives the title "Apr 23", `all-events` "All events", `venues` the title of the venues; any other key is
the title itself. "Load more" (outline, 16 px above) asks for the next page, whose first day can go on with the last one.
**`unconfirmed`**: the feed was recorded without a filter only, and that answer had no such section. The names of the
fields are those the module reads, and gravify is tested with answers made up from them.

**Nothing found**: "We couldn't find concerts in your location." and "We couldn't find concerts in {0}.", on the page for
pages with nothing on them ([Dialogs](dialogs-and-feedback.md)). The official client says the same when the request
failed. gravify says that something went wrong and offers to load it again.

gravify draws the header and the filters at once. The button with the place says "Your Location" until the place is known. The official client draws all of it together.

**Days**: a window 540 px high with 24 px inside. "What dates are you looking for?" in bold, the two weekends as chips of 48
px, a line, two months next to each other (cells of 40 px, weeks from Sunday, in Turkish from Monday, weekday in 14 px `#a7a7a7`, today with a
white ring, chosen days on `#009948` with round ends, `#363636` under the pointer), "Clear" (only text) and "Done" at the
lower right. Today to one year from now can be chosen, other days are at 25 %. The first click is the beginning, the
second one the other end. After that a click on the beginning takes both back, one on the end begins there, one before the
beginning moves the beginning and any other the end. "Done" with one day chooses that day.

**Genres**: a window of 480 px on `#121212`, 16 px inside, which scrolls when it is higher than the window. "Genres" in bold
over a line. "Your top genres" (weight above 0, the highest first) with "Clear", then "All genres", both as chips on
several lines, "Show events" at the end. The genre chosen first goes into the path, all of them into `genres` if there are
several.

## Change location

Module `43618`. Requests `userLocation`, `searchConcertLocations` with `query`, `saveLocation` with `geonameId` as text,
`deleteLocation`, `concertCount`. All of it is read from the module and its CSS; running client: `unconfirmed`.

The window: `#121212`, 32 px inside, 480 px wide and 540 px high inside, a cross 8 px from the upper right corner and,
except in the first part, an arrow ("Go back") at the left, 8 px lower. The title in bold in the middle, 16 px, the field
"Search locations" with the focus, 32 px, a line across the whole width (`#535353` at 30 %), 32 px. The field is 48 px
high with a magnifier of 24 px and a line of 1 px (`#7c7c7c`, white under the pointer, stronger with the focus).

- **From Live Events** the window begins with the distance. The place there leads to "Location", and a choice there back
  to the distance.
- **"Location"** without text: the place of the account in green with a pin and "Preferred location" below it, on
  `#1f1f1f` (radius 4, 12 px and 16 px inside), with "Clear" (not if the place was only guessed) and "Change"; 8 px below
  "Your preferred location is used to recommend live events near you."; then "Recent searches".
- **"Preferred location"**, from an artist or after "Change", without text: "Use current location", then "Recent
  searches".
- **Recent searches** are rows of 38 px, white at 5 % under the pointer, each with a cross that removes it. They stay on
  this computer.
- **With text**: the full names of the places found, 38 px each. The arrow keys and Tab move through them. None: "We could
  not find the location you're looking for."
- **A choice from Live Events** opens the feed of that place. It does not change the account.
- **A choice of the preferred place** asks first, in a window of 480 px on `#1f1f1f` (radius 8): "Sure you want to update
  your preferred location to {0}?", a pin of 48 px in two circles, "This will update your recommendations for live
  events." and "Confirm", which cannot be pressed twice. Refused: "Couldn't update your location, please try again.";
  clearing refused: "Couldn't clear your location, please try again.", both in the color for warnings. There is no
  message at the bottom of the program, and nothing changes before the answer is there. Afterwards the window closes.
  From Live Events the feed of the new place opens with 100 km, days and genres stay.
- **Distance** (needs `enableConcertDistanceRadius`): "Browse events by location" with the place in green, "Set radius",
  "Only show events within a certain distance", a slider with the steps 1, 5, 10, 25, 50, 100, 200, 500 and 1000 km (100
  at first) with the value above its handle, and "Show {0} events" with the number from `concertCount` ("500+" from 500).
  While the number is loaded the button has three dots.

gravify differs in these points: it looks for a place once nothing was typed for 0.15 s, and counts once the handle is
let go, both to ask less often. "Clear" is always there, because whether a place was guessed comes from a request that is
not recorded.

## All concerts of an artist

`/artist/:id/concerts`, module `85637` with rows from `33927`. Requests `ArtistConcertsPageLocation`, then
`ArtistConcerts` with `artistUri`, `geoHash` and `includeNearby: true`. Running client: `unconfirmed`.

- Header with the wide picture of the artist, or its color if there is none, "All events" above the name and no other
  line. The bar at the top reads "{0} Tour Dates".
- 32 px at the sides. 20 px below the header the place of the account with a pin, which opens Change location, then a
  button with "Copy link to Concert", then 32 px.
- "Near {0}" and "Other locations", 24 px. The second does not repeat what is in the first. An empty list near the place
  reads "No upcoming events near this location."; an empty second list "No upcoming events." with "Browse all events",
  both in the middle. Without any list: "No upcoming events." and "The artist has no upcoming events." with the same
  button.
- A row: 8 px inside, radius 4, white at 10 % under the pointer. Month over day (48 px), an empty square of 48 px, city
  over the name of the event (two parts), the days of a festival (one part, never filled in here) and weekday with time
  (one part), both of the last subdued. The city takes one line. The event and the time wrap, and the row grows with
  them.
- At the end a block of at most 400 px on `#7358ff`, darker towards the top (radius 4, 8 px and 12 px inside): "Find more
  concerts near you" in bold, "Find nearby concerts", and a picture of 80 px turned by 25 degrees in the lower corner. Its address is fixed
  in the module.

gravify draws the header at once and shows the place the page of the artist knows until the answer is there. The official
client shows a loading page until both answers are there.

An earlier note in [artist](artist.md) had "Concerts near {0}", "Other concerts" and "{0} tour dates". None of the three is
among the texts of the client read here, so they are those of an older one.

## Not built

- "See all" of a section of the feed: it leads to `spotify:concert-gallery:`, whose page was not read.
- The large cards of `recently-announced-for-you`, the sign for a beta and `ConcertPromo`: in no recorded answer.
- "Use current location" (`concertLocationsByLatLon`) and "Set your location" (`inferredUserLocation`): not recorded.
- Codes for a presale, Reserved, campaign cards: no recording, and nothing that this account can see.
- "Flag an issue": the flag is off by default and what it sends was not read.
- The page of a venue (`/venue/:id`): not part of this work. The name of a venue leads there in the official client.

## What a picture has to settle

Everything above is measured from CSS and modules, not from pixels. One picture of each of these pages at 1440x900 and one at
800x600 would settle the points below.

**One concert**

1. Header: the size of the name (24 px in the CSS) and whether it lines up with the content, which has 32 px at the sides.
2. Colors of the lines of an offer: white or green for the price and the state, "(fees inc.)" for tickets from Spotify, and
   the text of "On sale soon" with its time zone.
3. The first card of the line-up: where picture and text stand in the wide card.
4. The card of the setlist at the narrow width.
5. Venue: whether this account gets the plain row built here, and when the line about who supplied the event is there.
6. Similar events: height of the card "Browse more events" (272 px) next to the cards (280 px).
7. Whether "Not interested in this event" and "Flag an issue" are in the menu.

**Live events**

8. Header: height and the shade of `#7358ff`.
9. Filters: sizes, gaps, the look of the place with and without a pin, and whether the distance is offered at all.
10. Names and order of the sections, and which of them are carousels.
11. The card of several concerts and the card of a venue with and without a picture.
12. The windows with days, genres and several concerts.

**Change location**

13. Field with and without the focus, the place of the account with its two buttons, the rows found and the recent ones.
14. The slider: track, dots, handle and the value above it, and the button while it counts.
15. The question before the place is saved, with its two circles.

**All concerts of an artist**

16. Header: "All events" (16 px here) and the name with and without a wide picture.
17. Rows with real concerts: whether a long name and the time really wrap, and whether the square between day and city
    really stays empty.
18. The titles "Near {0}" and "Other locations", an empty list, and the block at the end with its turned picture.
