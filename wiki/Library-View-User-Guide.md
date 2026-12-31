# Library View

The library view is an optional in-app browser for your Immich server's assets, albums, and Explore categories. It replaces the default settings window as the main window when enabled.

---

## Enabling the Library View

The library view is on by default for new installs. On first run Mimick opens Settings with the **Get Started** steps; once **Save and Connect** succeeds, the library window opens in its place. Settings stay one click away under **Settings** in the main menu.

If you turned it off, or upgraded from a version where it was off:

1. Turn on **Settings → App → Library View**. It saves right away.
2. Close the window and open Mimick again. The tray menu's library entry appears after a restart.

## Reverse-proxy headers

If your Immich server sits behind a proxy that requires service-token headers, add them in **Settings → Server → Custom Proxy Headers**. Each header can apply to the WAN URL, LAN URL, or both. Values are stored in the system keyring; if it is unavailable, Mimick warns before using a user-readable `0600` fallback file.

|                                               Photos (Light)                                               |                                                Photos (Phone)                                                |
| :--------------------------------------------------------------------------------------------------------: | :----------------------------------------------------------------------------------------------------------: |
| ![Photos light](https://raw.githubusercontent.com/nicx17/mimick/main/docs/screenshots/photos-timeline.png) | ![Photos on a phone](https://raw.githubusercontent.com/nicx17/mimick/main/docs/screenshots/photos-phone.png) |

---

## Layout

The window uses a sidebar + content split.

**Sidebar** (toggle with **F9** or the sidebar button in the header), with **Search** at the top and then three groups:

- **Search** — opens the search form above the grid
- **Library**
  - **Photos** — opens the timeline grid
  - **Explore** — People, Places, Things
  - **Map** — every photo with a location (see [Map](#map))
  - **People** — everyone Immich has recognized (see [People](#people))
  - **Favorites** — assets you've marked as favorites (see [Favorites](#favorites))
  - **Archive** — archived assets, hidden from Photos (see [Archive](#archive))
  - **Trash** — assets in the Immich trash, which you can restore or delete permanently (see [Trash](#trash))
- **Albums & Sharing**
  - **Albums** — album landing page (see [Editing Albums](#editing-albums))
  - **Shared Albums** — albums shared with you and by you (see [Shared Albums](#shared-albums))
  - **Shared Links** — every public link you've created (see [Shared Links](#shared-links))
  - **Sharing** — partner sharing (see [Partner Sharing](#partner-sharing))
- **Browse**
  - **Tags** — your tag tree (see [Tags page](#tags-page))
  - **Folders** — server photos by their original folder (see [Folders](#folders))
- the arrow on **Albums** expands your three most recently updated albums
- **All Albums** lists every album for quick navigation; click its heading to collapse it
- Bottom footer contains the connection row (clicking it opens the **Server Statistics** dialog) and the server row (clicking it opens **About**: Immich and component versions, source/build links, and the server's version history)

**View header:** every photo view opens with a header that scrolls away with the photos. It shows the view's title and, where Immich has them, details and actions:

- **Albums**: item count, date range, who it's shared with or by, description, Share, Download album, and Create share link buttons, a **⋯** menu with **Rename…**, **Edit Description…**, and **Options…** (your own albums) or **Leave Album…** (albums shared with you), and the linked-folder row with **Link folder** / **Sync**
- **People**: face, name, photo count, age and birthday, a heart to favorite them, and the person's **⋯** menu (Rename, Set Birthday, Hide, Merge People)
- **Tags**: color, photo count, parent tags, and the tag's **⋯** menu
- **Places**, map areas, **Folders**, **Favorites**, **Archive**, and searches: the item count where Immich can count it; folders also show their full path
- **Trash**: the retention note with **Restore All** and **Empty Trash**

**Back and Forward:** the header's back button, **Alt+Left**, the mouse back button, or a quick swipe right on a touch screen returns to the previous view, including pages such as Albums, People, Explore, and each level inside Tags and Folders. **Alt+Right** or the mouse forward button goes forward again. In the lightbox, the mouse back button closes it. A swipe from the very left edge still opens the sidebar.

**Top bar title:** shows the current view's name (an album, a person, a tag, Favorites, and so on).

**Mobile:** on narrow windows (under 600 px) a bar at the bottom switches between **Photos**, **Explore**, **Map**, **Albums**, and **People**. It hides while you're selecting photos. Switching tabs doesn't add Back steps: Back from any tab returns to Photos. A search button in the header opens Search.

**Turned-off features:** when the library opens (and on refresh) it reads Immich's server features and your account's **Features** settings, and hides what's turned off:

| Turned off                                    | Hidden in Mimick                                                   |
| :-------------------------------------------- | :----------------------------------------------------------------- |
| Trash (server)                                | **Trash**; deleting then warns that it's permanent                 |
| Face recognition (server) or People (account) | **People**, the bottom-bar People button, Explore's people row, and the lightbox's People section |
| Smart search (server)                         | the **Smart Search** mode and Explore's Things                     |
| OCR (server)                                  | the **OCR** search mode and the OCR filter                         |
| Reverse geocoding (server)                    | Explore's Places                                                   |
| Map (server)                                  | **Map** and the lightbox's mini map                                |
| Search (server)                               | **Search**                                                         |
| Tags (account)                                | **Tags**, the lightbox's Tags section, and the Tag search filter   |
| Folders / Shared Links (account)              | **Folders** / **Shared Links**                                     |
| Ratings (account)                             | the lightbox's Rating section and the Rating search filter         |

If Mimick can't read these settings (for example, an API key without `userPreference.read`), everything stays visible.

**Controls row** (one row above the content, at every window width, shown only when it has something in it):

- sort selector (**Newest / Filename / File Type**, or the album sorts on the Albums page), where there's something to sort
- **Play Slideshow**, on photo views other than the Trash and the Utilities
- **Upload** button (invokes the manual multi-file picker), on Photos and on albums you can add to. Its arrow has **Paste from Clipboard** (**Ctrl+V** anywhere outside a text field), which uploads to the same place: files copied in a file manager go through the upload queue, and an image copied in another app, such as a screenshot, is uploaded as a PNG. A photo you copied in Mimick is added to the open album as it is, not uploaded again.
- **Copy**: **Ctrl+C** in the viewer copies the photo on screen as a picture, for pasting into other apps (or its recognized text while that's showing). With photos selected, **Ctrl+C** copies them as a file manager does: as references, so copying thousands costs nothing. Paste them into another album with **Ctrl+V** to add them there. Pasting into Files or another app gives the photos that are on this computer; Mimick says when some are only in Immich, and **Download** saves those. A selection of one photo copies its picture; a video copies as a reference.

The main menu starts with the style switch for the whole app: **Follow System**, **Light**, and **Dark**, and under them a swatch for each palette of the style showing (**Default**, **Warm White**, **Lavender**, or **Mint** when light; **Default**, **Black**, **Midnight**, or **Mocha** when dark, where **Black** is pure black for OLED screens). Settings → **Appearance** has the same choices as **Style**, **Light Theme**, and **Dark Theme**. The menu ends with **Keyboard Shortcuts** and **About Mimick**. About Mimick shows what's new in this version, links to the website, source, documentation, and support questions, and, under **Troubleshooting**, debug info to paste into a bug report.

|                                             Main Menu                                             |                                             Sort Options                                             |
| :-----------------------------------------------------------------------------------------------: | :--------------------------------------------------------------------------------------------------: |
| ![Main menu](https://raw.githubusercontent.com/nicx17/mimick/main/docs/screenshots/main-menu.png) | ![Sort options](https://raw.githubusercontent.com/nicx17/mimick/main/docs/screenshots/sort-menu.png) |

---

## Browsing Assets

### Grid and Pagination

Assets load in pages of 50. Scroll to the bottom of the grid to load the next page. The footer label shows the current count.

Right-click an asset, or long-press it on a touch screen, for its context menu. Everywhere this guide says right-click, a long-press works too.

With the keyboard, click a photo or press **Tab** until the grid is focused, then move between photos with the arrow keys (**Home** and **End** jump to the first and last loaded photo). A ring marks the current photo. **Enter** opens it, **Space** selects or deselects it, and **Shift+F10** or the **Menu** key opens its context menu.

Thumbnails are loaded asynchronously. A placeholder is shown while the thumbnail downloads. Decoded thumbnails are cached in RAM, up to **Memory Limit (MB)** in Settings → Storage (2 GB by default, never more than half your RAM), and freed when you close the library window.

### Sorting

Use the sort dropdown to order the current view by:

- **Newest** — most recently created first
- **Oldest** — earliest first; albums set to oldest first in **Album Options** open this way
- **Filename** — alphabetical
- **File Type** — grouped by MIME type
- **Sync State** — local-only assets first, then synced

Sort applies to the current source and page.

### Photos Timeline

When **Photos** (Remote) is sorted by **Newest**, it shows your whole library as a timeline, the same way Immich's web app does:

- Photos are grouped under date headings, by day (`Mon, Oct 26`; the year is added for other years) or by month, or with no headings — see **Date Headings** under [Library Settings](#library-settings).
- The full height of the library is known straight away, so the scrollbar never grows or jumps. Months that haven't loaded yet show as grey blocks.
- Only what you scroll to is loaded: while you fling or scrub, tiles stay as placeholders, and the photos where you stop load first.
- **Scrubber** (right edge): years and a dot per month, spaced by how many photos each month has. Hover to see the month under the pointer; click or drag to jump there.
- **Phone-width windows**: instead of the scrubber, a small handle appears on the right edge while you scroll. Drag it to move through the library quickly; the month shows beside it.

Albums, people, tags, **Favorites**, **Archive**, and **Trash** load the same way, sorted **Newest** or **Oldest**: date headings, a scrollbar that knows the full height from the start, and months that load as you reach them. They use the regular scrollbar instead of the scrubber. **Missing Location**, places opened from Explore, and a map cluster's photos also know their full height, without date headings, and load page by page as you scroll or drag to them.

Sorting by **Filename** or **File Type**, searches, and the Local and Unified sources use the regular grid without headings or scrubber.

### Memories

When **Memories** is on in your Immich account settings (Account Settings → Features), Photos shows a row of cards above the timeline: "1 year ago", "3 years ago", and, on Immich v3.3 and newer, birthdays such as "Ana's birthday". Immich builds them each night from photos taken on this day. Swipe or scroll the row sideways to see more.

- Click or tap a card to open its photos as a fullscreen [slideshow](#slideshow) that moves at the pace set under **Memories** in Immich. Leaving the slideshow (**Esc**) leaves you on the memory's photos.
- Opening a memory marks it seen in Immich; seen cards have a lighter caption.
- **Remove from Memory** in a photo's right-click menu takes it out of the memory.
- Requires `memory.read`; marking seen needs `memory.update`, and removing photos `memoryAsset.delete`.

### Stacks

Immich can group photos into a stack, such as a burst or a RAW+JPEG pair. In Photos, a stack shows as one tile, its cover, with a stack icon and the number of photos in the top-right corner.

- Open the cover in the lightbox and a strip of the stack's photos appears under the photo, between it and the buttons. Click or tap one to look at it; the cover is first. The strip scrolls sideways when the stack doesn't fit, and it hides while editing and in fullscreen.
- Right-click or long-press a thumbnail (or select it and press **Shift+F10** or the **Menu** key) for **Set as Stack Cover** and **Remove from Stack** on that photo, and **Unstack**. The strip's **⋮** button opens the same menu for the photo you're looking at. The grid regroups when you close the lightbox.
- To make a stack, select two or more of your photos and choose **Stack** in the selection bar; the first selected photo becomes the cover. A stacked tile's right-click menu has **Unstack**.
- **Keep This, Trash Others** in the stack menu moves every other photo in the stack to the trash and unstacks the one you keep (**Delete Others** when the Immich trash is off). A kept photo that wasn't the cover takes the cover's place in the grid.
- **Upload and Create Stack…** in your own photo's menu uploads the files you pick and stacks them under that photo. On a stacked photo it's **Upload and Add to Stack…**: the new files join the stack and its cover stays the cover.
- Stacks only collapse in Photos (and a partner's photos); albums, searches, and other views show every photo, as in Immich.
- Requires `stack.read`; changing stacks needs `stack.create`, `stack.update`, and `stack.delete`.

---

## Sources

The source dropdown controls which assets the grid shows.

| Source      | What it shows                                               |
| :---------- | :---------------------------------------------------------- |
| **Remote**  | Assets fetched from the Immich server                       |
| **Local**   | Files in your configured watch folders, enumerated directly |
| **Unified** | Remote assets merged with local sync state                  |

Switching sources clears any active search and reloads from page 1.

**Local source notes:**

- Local enumeration walks your watch folders using the same extension filter as the sync engine.
- No checksum is computed during enumeration, so Local mode does not indicate whether a file has been uploaded — use Unified for that.
- Files matched via the sync index show their album assignment and sync state.

---

## Searching

Open **Search** from the library sidebar. Its search form stays above the results while you browse; enter a query and press **Search** or Enter to run it.

### Search Modes (Remote only)

Use the mode dropdown below the search entry, next to **Search**:

| Mode             | What it searches                                | Server requirement        |
| :--------------- | :---------------------------------------------- | :------------------------ |
| **Filename**     | Filename and EXIF metadata fields               | None                      |
| **Smart Search** | CLIP-based semantic/natural-language similarity | Immich ML service running |
| **OCR**          | Text extracted from images                      | Immich ML service running |

- Smart Search and OCR both require the Immich machine-learning service to be enabled and healthy on your server. Queries against a server without ML will return empty results or an error.
- Filename mode works without ML and is the fastest option.
- Clearing the search entry returns to the previous non-search source.

### Filters

Press **Filters** under the search entry to open the filters panel: it docks on the right of the results on wide windows and slides in over them on phones (swipe it away or press the close button). The panel has the text; people, tags, and albums; type and flags; date; camera; and location groups, with **Reset** (clears the filters, keeping your search text) and **Search** at the bottom; on phones **Search** also closes the panel so you see the results. The **Filters** button shows how many filters are set, for example **Filters · 3**. The **Clear** button next to **Filters** clears the search text and the filters.

<div align="center">
  <img src="https://raw.githubusercontent.com/nicx17/mimick/main/docs/screenshots/search-ocr-results.png" width="80%" alt="OCR search example" />
</div>

|                                                     Advanced Filters                                                     |                                                      Advanced Filters (More Options)                                                       |
| :----------------------------------------------------------------------------------------------------------------------: | :----------------------------------------------------------------------------------------------------------------------------------------: |
| ![Filters](https://raw.githubusercontent.com/nicx17/mimick/main/docs/screenshots/search-filters.png) | ![Filters more](https://raw.githubusercontent.com/nicx17/mimick/main/docs/screenshots/search-filters-camera-location-phone.png) |

- **People**, **Tags**, and **Albums** each open a list with a filter box; tick as many as you like (people show their faces). A photo has to have everything you pick: every person in it, every tag, and in every album. **Clear** in the list unticks them all.
- **Camera** (make, model, lens) and **Location** (country, state, city) list the values that exist in your library; typing while a list is open finds one. Picking a make lists only its models and lenses, and picking a country lists only its states and cities, as in Immich.
- These lists load from the server each time you open Search. People need `person.read`, tags `tag.read`, and albums `album.read`; without a permission that list stays empty.

### Search by Tag

- The **Tags** filter limits results to assets carrying the tags you tick.
- Clicking a tag in the lightbox details pane runs the same search directly (see [Tags in the Details Pane](#tags-in-the-details-pane)).
- Requires the `tag.read` API key permission; without it the list stays at **Any**.

**Local and Unified search** always uses filename matching regardless of the mode selector. The mode selector is hidden when Local or Unified is active.

---

## Explore

Select **Explore** in the sidebar to open the Explore view.

<div align="center">
  <img src="https://raw.githubusercontent.com/nicx17/mimick/main/docs/screenshots/explore-page.png" width="80%" alt="Explore page" />
</div>

Three sections are populated from the Immich server:

- **People** — a horizontal row of recognised person tiles with their name and a representative thumbnail. Requires face recognition to be enabled on the server.
- **Places** — city/location tiles for assets with geolocation EXIF data.
- **Things** — tag tiles for object-recognition labels (animals, vehicles, etc.). Requires ML object tagging on the server.

Clicking a tile filters the grid to assets belonging to that person, place, or tag. The view will persist your active filter selection even if you navigate away and return.

Use the **Refresh** button in the header to reload the Explore data. Sections that return no results from the server are hidden automatically.

**Calendar** at the bottom is a card with a square for each day of the past year, darker the more photos you took that day (the key under it runs from **Less** to **More**), with month names above, the days of the week beside, and the year's photo count at the top; switch to **Uploaded** to see when they reached Immich instead. The squares grow to fill wide windows. Tap or click a day (or focus the calendar and use the arrow keys: Left and Right move a week, Up and Down a day) to see its date and photo count, then **Show Photos** (or **Enter**) opens them. The arrows above it step a year back or forward. On narrow windows it scrolls sideways and starts at today. Requires `user.read`.

**Face Visibility:** By default, unnamed faces are shown and hidden faces are excluded. Toggle **Show unnamed** and **Show hidden** independently from the **⋯** (Filter people) menu on the People row.

---

## Map

Select **Map** in the sidebar to see every photo and video with a location.

- Photos close together are grouped into a rounded photo card showing a preview thumbnail and a count badge; zoom in and the clusters split apart. A single photo shows as a rounded thumbnail card. Hover a marker to see where it is, or right-click / long-press / press the **Menu** key on a cluster for **Show Photos** and **Zoom to Area**.
- Click a cluster or photo card to list those photos beside the map, titled after the most common place among them (below the map on narrow windows). The sidebar hides to make room and comes back when you close the list; drag the divider to resize. The lightbox, selection, and bulk actions work in the list as in any grid. The **Zoom to Area** button in the list's header fits the map camera onto those photos, the grid button next to it hides the map so the photos fill the window (and switches back; **Open Map Places in a Full Grid** in Settings → Library makes that the way places open), and **×** or **Back** returns to the map alone. Every cluster holding any of the open photos stays highlighted even as you zoom in and out.
- The first visit zooms to fit all your photos. The map remembers where you were until you refresh. You can't zoom out past the point where the world fills the map's height.
- By default the map shows your own photos that aren't archived, like Immich's web map. **Map Settings** (the funnel button) can show **Only Favorites**, **Include Archived**, **Include Partners** (photos partners share with you), and **Include Shared Albums**, and limit the map to the **Past 24 Hours**, **7 Days**, **30 Days**, **Year**, or **3 Years**, or a **Custom Range** with **From** and **Until** days (either can be left as **Any Day**). Changes apply when you close it and are remembered; the button is tinted while the settings differ from the defaults.
- **Show on Map** in an album's menu (the **⋯** in its header) shows only that album's photos. A chip with the album's name sits in the bottom-left corner; press it to see all your photos again. Map Settings don't apply to an album's map.

**Search places** (top left): type a country, city, neighbourhood, street, address, or landmark. Results appear as you type (a spinner shows while Photon answers, which can take a second or two; places you already searched come back at once), with places near where the map is looking ranked first; click one, or press **Enter** for the first, and the map flies there, zoomed to fit the place, with a red pin on it. **Ctrl+F** jumps to the field from anywhere on the Map page, and after you pick a place the arrow keys move the map. **Esc** or the clear button empties the field and removes the pin. The search works the same with every map style.

Searches go to [Photon](https://photon.komoot.io), a free place search built on OpenStreetMap data and run by komoot. Mimick sends the text you type, the map's centre and zoom (to rank nearby places first), and your language; nothing about your photos. It waits until you stop typing, sends one search at a time, and remembers recent answers. If Photon can't be reached or asks Mimick to slow down, the results come from your Immich server instead and say so; those only know cities and towns.

**Buttons over the map** (top right):

| Button              | What it does                                                                           |
| :------------------ | :------------------------------------------------------------------------------------- |
| **+** / **−**       | Zoom in and out (scrolling, pinching, and double-clicking work too)                    |
| Rotate left / right | Turn the map 45°; two-finger rotation works on touchpads and touch screens             |
| Compass             | Appears while the map is turned; click it to point north again                         |
| Photos              | **Show photos in this area** lists every photo currently on screen                     |
| Location            | **Show my location** asks the desktop's location service for your position (see below) |
| Funnel              | **Map settings**: which photos the map shows (see above)                               |
| Layers              | The map style                                                                          |

When the map is short (for example on a phone, with photos listed below it), the zoom and rotate buttons are hidden; pinch, scroll, and two-finger rotation still work, and the compass still appears while the map is turned.

**Map styles:** **Immich** uses the style set on your server (**Administration → Settings → Map**), the same as Immich's web app. Under **Vector Themes**, **Liberty**, **Bright**, and **Fiord** use free [OpenFreeMap](https://openfreemap.org) vector tiles, **Colorful**, **Natural**, **Muted**, **Gray**, and **Toner** are the free VersaTiles palettes, and **Classic & Lookalikes** holds VersaTiles' other themes (Positrino, Protocol, Protostar, Protozoa, Fnord, Classic, Googol, Freedom, Macbob, Mactaylor, and Bingo). Under **Satellite & Terrain**, **Satellite** shows aerial and satellite imagery from VersaTiles with place names on top, while **Hybrid** adds roads, borders, and street and water labels over the same imagery (sharp down to street level in about 35 European countries and to town level elsewhere; zooming in past that enlarges the closest imagery rather than going blank). **OpenStreetMap** is the standard OpenStreetMap map, **CyclOSM** highlights trails, elevation contours, viewpoints, and cycling/hiking routes, **OpenTopoMap** is a topographic map with contour lines and hill shading (down to zoom 17), and **Humanitarian** is the Humanitarian OpenStreetMap Team's style. Under **Appearance**, **Follow System** switches maps between light and dark with the system style, and **Light** or **Dark** keeps them one way. Immich and the styles that come in both versions (Colorful, Natural, Muted, Gray, Toner, Positrino, Protocol, and Protostar) follow it; the others always keep their own look. Your choices apply to every map in Mimick and are remembered. If a style can't be loaded, the map shows OpenStreetMap instead.

**Your location:** the first time, your desktop asks whether Mimick may see your location. Location services must be turned on (in GNOME, **Settings → Privacy → Location**). Mimick asks for your position only when you press the button, and only to show it on the map.

**Markers:** your location is a blue dot with a soft halo, a searched place is a red pin, and photos are round thumbnails or count bubbles. In the details pane's mini map and the Set Location dialog, a photo's location is a round badge with a photo icon. Rest the mouse pointer on a marker to see what it marks (GTK doesn't show this hover text on touchscreens).

### Setting a Location

**Set Location…** (the pen on the **Coordinates** row in the lightbox details pane, the right-click menu, or the selection bar's location button for many photos at once) opens a dialog with three ways to choose a spot:

- **Search places** — type a place, street, or address; results come from Photon, the same search as on the [Map](#map) page, with your Immich server as the fallback. Click one (or press **Enter**) to fly and move the pin there.
- **Click the map** — drops the pin where you click (panning drags do not move the pin). Use the layers button in the map's top-right corner to toggle **Hybrid** satellite imagery while placing a pin.
- **Latitude, Longitude** — type or paste coordinates such as `38.7223, -9.1393`. The paste button reads them from the clipboard. To copy the location of another photo, use the copy button next to its **Coordinates** in the details pane, then paste it here.

Under the coordinates, **Place** names the spot as Immich's place data knows it, such as "Lisbon, Lisbon, Portugal" (it needs `map.search`). When editing photos that already have coordinates, **Remove Location** clears their GPS position on Immich.

**Save** sends the location to Immich for every chosen photo. Immich fills in the city and country shortly after, once it has looked the place up.

### Geotagging from a GPX or GeoJSON Track

If you recorded a walk, trip, or drive with a GPS logger or phone app while shooting on a camera without GPS, Mimick can match photo timestamps against the track:

1. Select photos in any view and choose **Geotag from Track…** from the selection bar's **⋯** (**More actions**) menu, or open **Utilities → Missing Location** and click **Import Track** in the header (which acts on your selection if any, or all loaded photos in the list).
2. Choose a **GPX** (`.gpx`) or **GeoJSON** (`.geojson` / `.json`) file containing timestamped track points.
3. Review the **live map preview** (showing the recorded track line and matched photo pins, with a corner button to toggle **Hybrid** satellite view) and adjust alignment if needed:
    * **Time Zone & Clock Offset**: Keep **Use photo timestamp as-is (UTC)** when your photos already carry accurate UTC instants, or pick a **Camera Time Zone** to re-interpret naive camera wall-clock times, plus **Clock Offset** (`± hours / minutes / seconds`) if the camera clock had drifted.
    * **Matching Rules**: Configure **Max Interpolation Gap** (largest time gap bridged linearly between two GPS fixes), **Track Endpoint Tolerance** (snapping photos taken slightly before or after the track), and **Skip Already Geotagged Photos**.
4. Click any row under **Preview Matches** to focus that photo's interpolated spot on the map, untick individual photos you want to exclude, and press **Apply** to update their locations on Immich.

---

## Selection Mode

Click the checkbox icon in the header bar (or use **Esc** to exit) to toggle selection mode.

<div align="center">
  <img src="https://raw.githubusercontent.com/nicx17/mimick/main/docs/screenshots/selection-mode.png" width="80%" alt="Multi-select with checkboxes" />
</div>

In selection mode:

- each grid cell shows a checkbox
- clicking a cell toggles its selection state
- a bulk action bar appears at the bottom showing the selection count

**Bulk actions available:**

- **Favorite** — favorites every selected photo you own; when they all are already, the filled heart unfavorites them instead
- **Add to album** — opens the album picker (see [Managing Albums](#managing-albums))
- **Remove from album** — inside an album you own or edit, takes the selected photos out of it (see [Managing Albums](#managing-albums))
- **Stack** — with two or more of your photos selected, groups them into a stack under the first one (see [Stacks](#stacks))
- **Download** — saves selected remote assets to the configured download folder (local-only assets are skipped)
- **Change date** — sets or shifts the capture date and time zone of every selected photo you own (see [Changing Dates](#changing-dates))
- **Set location** — gives every selected photo you own the same location; photos other people own (from partners or shared albums) are left unchanged (see [Setting a Location](#setting-a-location))
- **Move to trash** — moves selected remote assets to the Immich trash after a confirmation dialog. They can be restored from the [Trash](#trash) view or the Immich web UI. Local copies in your watch folders are kept, and local-only assets are skipped (the dialog says how many).
- **Clear** — deselects all items without taking action

The **⋯** (More actions) menu holds **Geotag from Track…** (matches selected photos to a GPX or GeoJSON track; see [Geotagging from a GPX or GeoJSON Track](#geotagging-from-a-gpx-or-geojson-track)), **Export for Sharing…**, **Edit Description…**, which gives every selected photo you own the same description, **Edit Tags…**, which tags or untags every selected photo you own (on Immich v4.0.0+, tags already on the selection are pre-checked with All/Some/None states and applied in bulk; older v3 servers show Add and Remove buttons per tag), **Set Rating…**, which sets or clears the star rating across selected owned photos, **Link as Live Photo**, and **Refresh Faces**, **Refresh Metadata**, **Refresh Thumbnails**, and **Refresh Video**, which ask Immich to redo that work on them (needs `job.create`).

**Ctrl+A** selects every photo in the view, not only the ones scrolled to so far: Photos loads its remaining months, and albums, search, and other views their remaining pages, then selects them all.

Pressing **Delete** while the grid has focus does the same as **Move to trash** for the current selection.

On phone-width windows, Add to album, Download, and Move to trash stay as buttons; Favorite, Share, Archive, Set location, Change date, Stack, and Remove from album move into the **⋯** menu too.

In the [Trash](#trash) view the bar shows **Restore** and **Delete Permanently** instead of Download and Move to trash.

Selection mode exits automatically when all items are deselected. **Esc**, or **Back** (the header button, a swipe on phones, **Alt+Left**, or the mouse back button), clears the selection and leaves selection mode without leaving the view; press Back again to go back. Going to another view leaves selection mode too.

---

## Lightbox and Asset Details

Click any asset in the grid to open it in the lightbox.

|                                                      Lightbox (Details On)                                                      |                                                      Lightbox (Details Off)                                                       |
| :-----------------------------------------------------------------------------------------------------------------------------: | :-------------------------------------------------------------------------------------------------------------------------------: |
| ![Lightbox details on](https://raw.githubusercontent.com/nicx17/mimick/main/docs/screenshots/lightbox-details-on.png) | ![Lightbox details off](https://raw.githubusercontent.com/nicx17/mimick/main/docs/screenshots/lightbox-details-off.png) |

- The lightbox shows a preview image. If **Open Originals in Lightbox** is on in Settings → Library, it loads the original file instead of a server-generated proxy.
- Local files and originals are shown at your screen's resolution; zooming in past it loads the full resolution in the background, with a spinner while it decodes.
- Double-click or double-tap the picture to zoom in 2× at that spot; do it again while zoomed in to zoom back out. Pinch, **Ctrl**+scroll, and **Ctrl+plus**/**Ctrl+minus** zoom too.
- The zoom percentage between the zoom buttons counts the photo's real pixels: at 100% each pixel of the photo fills one pixel of your screen, so a large photo fitted to the window can read 17%. Zoom goes up to 2000% of the real pixels (or 10× the fitted size for small photos). Click the percentage, middle-click, or press **Ctrl+0** to fit the photo again. While zoomed in, dragging with the mouse pans the photo; drag it out to another app at the fitted size.
- **Moving between photos**: swipe on a touch screen or with two fingers on a touchpad and the photo follows, then springs to the next or previous one (or back, if you let go early). **Left**/**Right** and the header buttons use the same motion, and pressing them quickly glides through several photos. The photos on either side are loaded ahead of time. While zoomed in, dragging pans instead.
- **Edited photos**: Photos edited in Immich or with [Edit Photo…](#editing-photos) (cropped, rotated, or flipped) show the edited version. Download and drag-out still give the original file.
- **360° photos**: photos Immich knows are 360° panoramas open in a 360° view. Drag (or swipe) to look around, scroll or pinch to zoom, and use **Up**/**Down** to tilt, **Shift+Left**/**Shift+Right** to turn, and **+**/**−** to zoom; plain **Left**/**Right** still go to the previous or next photo. The **360°** button in the top-left corner, or **P**, switches between the 360° view and the flat photo. The view uses the full-size photo when there is one, so it stays sharp when you zoom in.
- **Live photos**: live and motion photos show a **Live** button in the top-left corner of the photo. Click or tap it (or press **Space**) to play the short clip over the photo on a loop; click again to stop. Grid tiles of live photos have a small live icon. The clip uses the video volume setting.
- **RAW Previews**: By default, RAW files display using their fast embedded previews. The extractor first scans the file for the largest embedded JPEG (catching the full-resolution preview on cameras that store both a tiny thumb and a full-res one — e.g. Sony ARW); if the file contains no JPEG at all (Samsung DNG, OnePlus DNG, and other phone DNGs that store their preview as uncompressed TIFF strips), it falls back to libraw's bitmap thumbnail with container orientation applied. You can toggle **Full RAW Decoding** in settings to perform a full sensor demosaic instead. It develops the sensor data in Display P3 and takes its look from the picture the grid shows: Immich's preview, or the camera's preview in the file for photos only on this computer. The photo then looks like its thumbnail, with the RAW's full detail; a file with neither gets a gentle default curve. The viewer develops at half size while that still fills the screen, which is three to four times faster, and the full sensor once you zoom in.
- **Colour**: photos are shown in the colours their colour profile describes. iPhone photos and Immich's previews of wide-gamut photos and RAW files are in Display P3, and cameras can save in Adobe RGB; Mimick shows those correctly on any screen, and on a wide-gamut screen (many laptops and OLED panels) the colours beyond sRGB appear too. Grid thumbnails of photos on this computer are kept in sRGB.
- **Videos**: Clicking a video opens it in the lightbox with its thumbnail as a poster and a centered play badge. Click the badge (or press **Space**) to play it in the app. Local and synced videos play from disk; server videos stream from Immich, which serves its transcoded copy when one exists. Decoding uses the GPU (VA-API) when the codec is supported.
  - The control bar has play/pause, stop, back/forward 10 seconds, a seek bar with elapsed and total time, loop, playback speed (0.25×–2×), volume and mute, and fullscreen. Playing or pausing flashes a badge in the middle of the video, and **Up** and **Down** change the volume, showing the new level the same way. An audio and subtitle menu appears when the file has more than one audio track or any subtitles; subtitles start off.
  - The controls fade out after 3 seconds of playback without mouse movement; move the pointer or tap the video to bring them back. Double-click (or double-tap) the video or press **F11** for fullscreen.
  - On narrow windows (phones) the ±10 s buttons are hidden to fit the bar (**J** / **L** still work), and swiping on a playing video moves to the previous or next asset.
  - **Open with…** in the action bar opens the video in another app you pick (remote videos download to the cache first).
  - Volume and mute are remembered between sessions. Zoom, resolution toggle, and download controls are hidden for videos.
- EXIF metadata is fetched (including for local files) and displayed alongside the asset. The details pane lists, from the top: the filename with **Edit Info…** and **Add to Album…**, then **Description**, **Rating**, and **People**, then **Details** (date taken, dimensions, size), **Camera**, **Location**, **Appears In** (albums), and **Tags**, the same order as Immich, and in shared albums with comments and likes on, **Activity** (see [Album Activity](#album-activity)). Sections with nothing to show are left out. Under the filename, the summary shows the file type, where the file is (on Immich, local, or both), and when it was created; **Created** is left out when **Details** shows the date the photo was taken. On your photos without a description, **Description** shows **Add a description**, which opens **Edit Info…**.
- **Fullscreen** (in the **⋯** menu, or **F11**) shows the asset edge to edge on black. Move the pointer or tap to bring the header back (it hides again after 3 seconds); press **Esc** or **F11**, or pick **Leave Fullscreen** in the **⋯** menu, to leave. Left/Right and swipes still change assets.
- **Download** saves the original file to the configured download folder.
- **Move to trash** (trash button or **Delete**) moves the asset to the Immich trash after a confirmation, then shows the next asset. If it was the last one the lightbox steps back; if nothing is left it closes. Local copies are kept.
- **Edit Info…** in the details pane (also in the right-click menu) edits the description, the date taken, the time zone, and the favorite flag (heart toggle). For the date, click the calendar button: pick a day, set the hour, minute, and second, then **Set Date**. The date shows in the photo's own time zone, and the searchable **Time zone** row changes it; the date is saved as shown, in the zone you pick. Only changed fields are sent to Immich. If you change the date, the grid reloads when you close the lightbox, since the asset moves in the timeline.
- **Location**: photos with GPS coordinates show a small map under **Coordinates**, with the spot marked by a round photo badge; click it to open the [Map](#map) there. The copy button next to the coordinates copies them for pasting elsewhere, and the pen button sets or changes the location (see [Setting a Location](#setting-a-location)); on your photos without a location, **Coordinates** reads **Not set** and keeps the pen. As in Immich, **Edit Info…** and the pen only appear on photos you own.
- The **⋯** (More) button in the header, a swipe up on the photo (touch screens), or **F10** opens a panel from the bottom of the window with each action as an icon. On phones the icons wrap into rows, so every action shows at once. Swipe it down, or press **Esc** or **F10** again, to close it. Right-clicking or long-pressing the picture, or pressing **Shift+F10** or the **Menu** key, opens the same actions as a menu next to the photo, like the grid's: Copy, Download, Open In, **Slideshow**, **Fullscreen**, **View Similar Photos**, **View in Timeline**, **Edit Info…**, **Set Location…**, **Edit Photo…**, **Tag People…**, and **Move to Trash** (each where it applies).
- **View Similar Photos** runs smart search with the photo as the query and shows the closest matches first. It's offered when smart search is on in Immich. Requires `asset.read`.
- **View in Timeline** (outside Photos, on your own photos that aren't archived) opens Photos at the photo's month and rings it, so you can see what else you took around then.
- **Refresh Faces**, **Refresh Metadata**, and **Refresh Thumbnails** (and **Refresh Video** for videos) in the menu of your own photos ask Immich to redo that work, as in Immich's viewer menu. It runs in the background on the server; a new thumbnail shows the next time the photo loads. Requires `job.create`.
- **Set as Profile Picture** in the menu of your own photos makes the photo's preview your Immich profile picture (see [Account](#account)).
- **Add to Share Link…** puts the photo in a link you made earlier for some photos (see [Shared Links](#shared-links)).
- **Recognized text**: when Immich found text in a photo (OCR), a text button appears in the action bar. Click it (or press **T**) to outline each piece of text and show a **Copy All Text** button over the photo.
  - With a mouse, the pointer becomes a text cursor over a box. Click a box to select its whole line, or drag across text to select just the characters you sweep over, across lines in reading order. Double-click selects a word, Shift-click extends the selection to that spot, and Ctrl-click adds or removes a whole box. Hover a box to read it. **Ctrl+A** selects all.
  - On a touch screen, tap a box to add or remove it; dragging and pinching still move and zoom the photo.
  - Once something is selected the button reads **Copy Selected Text**. The button (or **Ctrl+C**) copies the selection, or all text when nothing is selected, one box per line in reading order.

### Tags in the Details Pane

Server assets show a **Tags** section in the details pane:

- Each tag is a rounded pill showing the tag's color (set in Immich; the accent color otherwise), its parent path dimmed and its own name in bold (e.g. Trips/**2024**). Click the pill to see every asset with that tag (the lightbox closes and the search form opens with the Tag filter set). Click **×** to remove it from the asset. Assets without tags show "No tags yet".
- **+** opens a picker of existing tags; typing narrows the list. If no tag matches what you typed, choose **Create “…”** (or press Enter) to create it. Nested tags such as `Trips/2024` work, and Immich creates any missing parents.
- Requires `tag.read`; adding and removing also need `tag.asset`, and creating new tags needs `tag.create`.

### Rating in the Details Pane

When **Ratings** is turned on in your Immich account settings (Account Settings → Features; Immich turns it off by default), server assets show a **Rating** section above the tags:

- Click a star to rate the photo or video from 1 to 5; hovering previews the rating. **Clear** removes it.
- The rating is saved right away. If Immich can't save it, the stars go back to the previous rating and an error explains why.
- As in Immich, only your own photos can be rated. Photos shared with you show their rating without letting you change it, and no section when they have none.
- Requires `asset.update`.

### Appears In

Photos on the server show an **Appears In** section listing every album they're in, with its cover and item count. Click an album to close the lightbox and open it. See [Managing Albums](#managing-albums).

### People in the Details Pane

Your own photos show a **People** section below the rating with everyone Immich recognized in them: their face and name ("Unnamed" when they have none), and, when a birth date is set in Immich, their age when the photo was taken ("Age 3 months", "Age 1 year, 2 months", "Age 34"). Click someone to close the lightbox and see all their photos. People you've hidden in Immich are left out, and the section only appears when face recognition is on (see the table above). Requires `person.read`.

Point at someone and their face is outlined on the photo, with their name under it; keyboard focus on someone does the same. Pointing at a face on the photo works the other way round: it outlines the face, names it, and rings that person here.

Right-click or long-press someone, or press **Shift+F10** or the **Menu** key, for their menu, which outlines their face while it's open: **Change Person…** picks who it really is, and **Remove from Photo** deletes their face from this photo (requires `face.delete`).

The pen button in the section's header opens [Tag People](#tagging-faces).

**Download folder:**

- On the first download, a folder picker opens and the chosen path is saved to `download_target_path` in `config.json`.
- Subsequent downloads go to the same folder without prompting.
- If the target folder is missing at download time, the picker opens again.
- Filename collisions are resolved by appending a numeric suffix (e.g. `photo (1).jpg`).

---

## Slideshow

Play a slideshow with **Play Slideshow** in the controls row of Photos, an album, a search, or any other photo view, with **Slideshow** in a photo's right-click menu (it starts from that photo), or with **S** in the lightbox.

- It plays fullscreen. A thin line along the top shows when the next photo comes.
- The controls at the bottom (previous, pause, next, settings, end) hide after 3 seconds; move the pointer or tap the photo to bring them back.
- **Settings**: seconds per photo (2–60), the transition (**Crossfade**, **Slide**, or **None**), **Shuffle**, and **Repeat** (start over after the last photo). They're remembered for next time.
- **Space** pauses and resumes, **Left**/**Right** step back or forward (the next photo then gets its full time), and **Esc** or **S** ends the slideshow, as does leaving fullscreen. In Photos, it keeps loading the next month as it goes.

## Editing Photos

**Edit Photo…** in the right-click menu of your own photos edits them right on the photo in the lightbox, starting on the **Crop** tab; from the grid, the photo opens there first. On windows wider than 600 px, the edit button under the photo, next to the text button, opens it too.

- **Cancel**, the **⋯** menu, and **Save** replace the header. A panel under the photo holds one tool at a time, picked from the tabs at its bottom, so nothing covers the photo and it keeps most of a phone's screen. Editing from fullscreen leaves fullscreen first, and on phones the details pane closes.
- **Crop** shows the whole photo with the crop box over it; the other tabs show the result. Drag the corners or edges of the box, or drag inside it to move it. The row of crop shapes, each with a small picture of its shape, keeps it **Free**, the photo's **Original** shape, **Square**, 5:4, 4:3, 7:5, 3:2, 16:10, 16:9, 2:1, 21:9, or 3:1, turned to match the box (portrait or landscape); on a phone the row scrolls sideways. **Rotate Left**, **Rotate Right**, **Mirror** (left to right), and **Flip** (upside down) sit at the start of that row. Under it, the **Straighten** wheel turns the photo up to 45° either way, enlarged just enough to leave no empty corners: drag the wheel left or right and its ruler rolls past the blue mark in the middle, a degree for every few millimetres, in tenths of a degree. A scroll wheel or the arrow keys turn it a tenth at a time, and **Shift** with the arrows a whole degree.
- **Adjust** has a chip for each slider: **Exposure**, **Brightness**, **Contrast**, **Highlights**, **Shadows**, **Saturation**, **Warmth**, **Tint**, **Vignette**, and **Sharpen**. Pick one to move it on the slider underneath; chips of sliders you've moved keep an accent line. The button at the end of a slider puts it back.
- **Filters** shows a small picture of the photo with each filter: **Vivid**, **Warm**, **Cool**, **Dramatic**, **Fade**, **Vintage**, **Mono**, **Noir**, and **Sepia**. **Strength** sets how much of the picked filter shows; the Adjust sliders apply on top.
- **Redact** hides what you drag over, such as faces or number plates. Pick how: **Pixelate** (coarse blocks), **Blur**, **Frosted** (a blur with grain over it, which leaves nothing smooth to sharpen back), or **Bar**, a solid bar in the colour of the button beside it (black at first). The way you pick and the bar's colour are remembered for the next edit. A box you draw stays picked: drag inside it to move it, drag its corners or edges to resize it, or pick another way to hide it. Tap another box to pick it, or empty space to let go. **Remove** (or **Delete**) takes the picked box away, and **Clear All** every box.
- **Hide Faces** hides every face tagged in the photo at once, and **Hide Text** every piece of text Immich recognized, both in the way picked. They show on photos with no crop, turn, or flip stored in Immich, where the boxes Immich found line up.
- In the **⋯** menu, **Reset All** clears every edit in the editor, and on photos already edited, **Revert to Original…** removes every edit in Immich after asking.
- **Save** (or **Enter**) sends crops, turns, and flips to Immich, which keeps them without changing the original file and renders the result in the background; the photo and its grid tile update once Immich has finished. **Cancel** or **Esc** leaves without saving. While editing, the arrow keys don't move to another photo, and the previous and next buttons are hidden, so an unsaved edit isn't lost by accident.
- Immich can't keep straightening, adjustments, filters, or redactions on the photo itself, so with any of those Save makes a copy, and the header's subtitle says so. Mimick then draws every edit from the full-size original, in any format it can open (JPEG, HEIC, AVIF, RAW, JPEG XL, PNG, WebP, and the rest), and uploads it as a new photo named like the original with `_edited`: a JPEG, or a PNG when the photo has see-through parts. The copy keeps the original's own metadata: its whole EXIF block, maker notes included, its XMP, and its colour profile, turned upright and set to the copy's size. On top of that go the capture time and time zone, place, caption, and rating as Immich has them now, so changes made in Immich carry over too, and the favorite. The copy joins the original's albums; the original is never changed. The grid shows the copy once you close the lightbox.
- **Keep Original Details** in the **⋯** menu, on by default and remembered, chooses this. Turned off, the copy is a new photo of its own: no metadata from the original, dated when you save it, and in no albums; only the colour profile stays, so its colours still look right.
- **Stack with Original** in the **⋯** menu, off by default and remembered, makes the copy the cover of a stack with the original under it. The header says which Save will do.
- Metadata comes from JPEG, HEIC, HEIF, AVIF, PNG, WebP, TIFF, DNG and the other TIFF-based RAW formats, Fujifilm RAF, Canon CR3 (without Canon's maker note), and JPEG XL files that carry it in boxes. Maker notes and XMP too big for a JPEG's 64 KB segments are left out. Formats without metadata Mimick reads, such as GIF and BMP, get the details Immich has.
- Requires `asset.edit.get`, `asset.edit.create`, and, to revert, `asset.edit.delete`. Copies also need `asset.download`, `asset.upload`, `stack.create`, `album.read`, and `albumAsset.create`.

## Tagging Faces

**Tag People…** (in your photos' right-click menu, or the pen in the details pane's **People** section) turns on face mode in the lightbox itself: a box appears around each face on the photo, and a bar at the top says "Drag around a face to tag it" next to **Done**. The boxes pan and zoom with the photo. On narrow windows, where the details pane covers the photo, it closes the pane. It needs face recognition on in Immich.

- Click or tap a face box for its menu, headed with the person's name (point at a box to see the name under it too): **Change Person…** (or **Choose Person…** for a face without one) picks who it is from a list you can search; **Use as Cover Photo** makes this face that person's picture on the People page; **Remove Face** deletes a wrong face.
- To tag someone who isn't in the list yet, type their name in the search and press **Enter**, or choose **Create Person…** under the list, type the name, and choose **Tag Face**.
- To add a face Immich missed, drag a box around it on the photo (with a finger too), and the person list opens right there.
- **Done**, **Esc**, or moving to another photo leaves face mode. The **People** section updates after each change. Dragging the photo out to another app is off while face mode is on.
- Requires `face.read`; changing faces needs `face.create`, `face.update`, and `face.delete`, new people `person.create`, and cover photos `person.update`.

## Duplicates

When duplicate detection is on in Immich, **Duplicates** under **Utilities** in the sidebar shows the photos Immich found more than once, one group at a time, with the arrows at the top moving between groups.

- On wider windows the group's photos stand side by side, whole and as large as the window allows, so they're easy to compare; on phones they're in two columns.
- Each photo shows its file name, resolution (with megapixels), size (the group's largest file is marked), and date. Immich's suggestion (else the largest file) starts as **Keep**; the rest start as **Trash**. Click or tap a photo to switch it.
- **Trash N Photos** keeps the photos marked Keep and moves the others to the trash; Immich copies their albums, tags, and favorite onto what you keep. When trash is turned off on the server it reads **Delete N Photos** and asks first.
- **Not Duplicates** keeps every photo and stops showing the group.
- Requires `duplicate.read`; resolving and dismissing need `duplicate.delete`.

## Large Files, Missing Location, and Unusual Dates

All three are under **Utilities** in the sidebar and keep to their one job, as in Immich: there's no slideshow, and the selection bar leaves out the everyday actions.

- **Large Files** lists your biggest photos and videos, largest first, with each file's size on its tile and the total in the header. The menus at the top list only **Photos** or **Videos**, and only files over a size (10 MB up to 1 GB). Selecting files shows how much space they take; the selection bar has **Download** and **Delete**.
- **Missing Location** lists the photos and videos with no place, newest first. **Dates** limits it to photos taken between two days (either day can be left open). **Add Location** at the top sets the place of the selected photos (with none selected, it starts selecting); the selection bar has its own **Add Location**. Set Location then suggests places under **Taken Nearby**: where your other photos from within 12 hours of the selected ones were taken, such as phone photos beside a camera's. Photos you place leave the list. Only photos you own can be placed. Requires `asset.update`.
- **Unusual Dates** lists photos dated after today (**Future**) or before 1990, usually from a camera whose clock was never set. **Change Date** at the top, or in the selection bar, sets or shifts the dates of the selected photos, and fixed photos leave the list. Photos with no date at all can't be found this way: Immich's search has no filter for them. Requires `asset.update`.

## Favorites

- The heart button in the lightbox action bar (or **F**) marks the current asset as a favorite; it fills in at once and saves to Immich in the background. If Immich refuses (for example, a key without `asset.update`), the heart reverts and an error is shown.
- The right-click menu has **Add to Favorites** / **Remove from Favorites**, and **Edit Info…** has a heart toggle.
- Favorited thumbnails show a small white heart in the bottom-right corner.
- The **Favorites** sidebar entry lists every favorite. Removing a favorite there drops it from the list (the lightbox moves on to the next asset).

---

## Changing Dates

Select photos and choose **Change date** in the selection bar (in **⋯** on phones). Only photos you own change; the dialog says when some of the selection belongs to someone else.

- **Set** gives every selected photo the same date, time, and **Time zone**. The zone list is searchable (type part of a city, e.g. "lisb") and starts at your computer's time zone; the line below shows the exact time that will be saved.
- **Shift** moves each photo by days, hours, and minutes (negative numbers move them earlier), keeping the time between them. Pick a **Time zone** to also move them into that zone, or leave **Keep current zone**. Shifting by zero with a new zone only corrects the zone.

The timeline reloads afterwards so the photos appear in their new place. Requires `asset.update`.

---

## Archive

- Archiving hides an asset from the **Photos** timeline without deleting it.
- Archive from the right-click menu, the lightbox's archive button (or **A**), or the selection bar.
- The **Archive** sidebar entry lists archived assets; **Unarchive** there puts them back in Photos.

---

## Trash

The **Trash** sidebar entry lists everything in the Immich trash in the normal grid.

- **Restore All** and **Empty Trash** sit in the Trash header. Emptying asks for confirmation and can't be undone.
- Select assets to **Restore** them or **Delete Permanently** from the selection bar. **Delete** with a selection also deletes permanently, after confirmation.
- Right-click an asset (in the grid or the lightbox) for **Restore** and **Delete Permanently**.
- Immich deletes trashed assets for good after its retention period (30 days by default, configurable on the server).
- Deleting only affects the server; local copies in your watch folders are kept.
- Requires the `asset.delete` API key permission.

---

## Albums

Select **Albums** in the sidebar to open the album landing page.

<div align="center">
  <img src="https://raw.githubusercontent.com/nicx17/mimick/main/docs/screenshots/albums-page.png" width="80%" alt="Album page" />
</div>

Three sections are shown:

- **Recent** — recently accessed albums
- **Your albums** — albums you own
- **Shared with you** — albums shared by other users

Under the page's title, a line counts the albums you own, how many are shared (by you or with you), and how many of yours aren't shared. It needs `album.statistics`.

Click an album tile to open it in the grid view. The album is also added to the sidebar list for quick re-access.

**Add to Album…** (in the photo menu, the details pane, or the selection bar) lists your albums and the ones you can add to. Tap an album to add right away, or tick several with their check boxes and press **Add to … Albums** at the bottom to add to all of them at once; once one is ticked, tapping another album ticks it too.

Right-click or long-press any album tile, or focus it and press **Shift+F10** or the **Menu** key, for its context menu. Your own albums offer **Share…**, **Create Share Link…**, **Rename…**, **Edit Description…**, **Download**, and **Delete Album…**; albums shared with you offer **Download** and **Leave Album…**.

|                                               Selected Album (Dark)                                               |                                                         Album View (Sidebar Off)                                                          |
| :---------------------------------------------------------------------------------------------------------------: | :---------------------------------------------------------------------------------------------------------------------------------------: |
| ![Album dark](https://raw.githubusercontent.com/nicx17/mimick/main/docs/screenshots/album-view-dark.png) | ![Album sidebar off](https://raw.githubusercontent.com/nicx17/mimick/main/docs/screenshots/album-view-dark-sidebar-hidden.png) |

### Creating an Album

Click **Create album** (top right of the Albums page). Enter a name and confirm. The new album appears in the **Your albums** section immediately.

To assign a new or existing album to a watch folder for automatic upload, press **Upload Target** on the folder's row in **Settings → Watch Folders**.

### Manual Upload

You can upload files directly to the library or to a specific album using the **Upload** button in the header bar. This opens a multi-file picker and enqueues the selections for upload without requiring a watch folder.

---

## Editing Albums

- Rename an album or edit its description from the album's header (**⋯** menu) or by right-clicking its tile on the Albums page. Only your own albums can be edited.
- Renaming keeps linked watch folders linked: Mimick updates the folder's album name in your settings.

---

## Managing Albums

- **Add to album**: select photos and press the **+** button in the selection bar, right-click a photo, or press **Add to Album…** in the lightbox details pane. The picker lists your albums and albums shared with you where you're an editor, most recently changed first. Type to filter; when nothing matches, the first row creates an album with the name you typed (press **Enter** to pick the first row). A message says how many were added (and how many were already there), with **Open** to jump to the album. Requires `albumAsset.create` (and `album.create` for new albums).
- **Remove from album**: inside an album you own or edit, right-click a photo or use the selection bar. Photos stay in your library; the message offers **Undo**. Editors can remove only their own photos, and the message says how many were left. Requires `albumAsset.delete`.
- **Set as album cover**: right-click a photo inside one of your albums. Requires `album.update`.
- **Delete album**: in your album's **⋯** menu or its tile's right-click menu, **Delete Album…** deletes it from Immich; its photos stay in your library. The confirmation says when it's also removed for people it's shared with and when its shared links stop working. Because Mimick re-creates a missing album by name, folders that would bring it back are handled too:
  - Watch folders that sync with the album (including folders linked with **Link folder…**) are listed, and you choose **Keep backing them up to your library** (they keep uploading, without an album, and two-way sync and deletion mirroring turn off) or **Stop watching these folders**.
  - Subfolders of a watch folder set to **Default (Folder Name)** whose photos made this album get their own library-only watch folder entry, so the rest of the parent folder still makes albums from its folders.
  - Deleting waits while uploads are running, and while the Settings window is open (saving it would undo the folder changes). Requires `album.delete`.
- **Leave album**: for an album someone shared with you, use **Leave Album…** in its header's **⋯** menu or right-click its tile on the Albums or Shared Albums page. Requires `albumUser.delete`.
- **Album options**: in your album's **⋯** menu, **Options…** sets the **Display order** (newest or oldest first, which Mimick and Immich use when the album opens) and turns **Comments and likes** on or off (see [Album Activity](#album-activity)). Changes save immediately. Requires `album.update`.
- **Download album**: the download button in the album's header, or **Download** on its tile, saves the whole album as `Album name.zip` in your download folder. Immich splits large albums (4 GiB by default, set in Immich's user settings), which download as `Album name (part 1 of 3).zip` and so on. Requires `asset.download`.
- **Appears in**: the lightbox details pane lists the albums a photo is in; click one to open it. Requires `album.read`.

### Album Activity

Shared albums with **Comments and likes** turned on (in **Album Options**) have likes and comments, the same ones the Immich apps show:

- **In the album**: the comment button in the album's header shows how many likes and comments the album and its photos have. Click it to see them all, oldest first; likes and comments on a photo show its thumbnail. The heart likes or unlikes the album, and the box at the bottom posts a comment (press Enter or click send).
- **In the lightbox**: a photo opened from the album shows an **Activity** section at the bottom of the details pane with that photo's likes and comments, a heart to like it, and a comment box.
- You can delete your own likes and comments with the trash button; the album's owner can delete anyone's.
- Requires `activity.read` to see them and `activity.statistics` for the header count; liking and commenting need `activity.create`, and deleting `activity.delete`.

---

## Album Sync (Bidirectional)

When viewing an album, its header shows the linked local watch folder (if any) and two action buttons.

| Button          | Action                                                            |
| :-------------- | :---------------------------------------------------------------- |
| **Link folder** | Opens a picker to associate a local watch folder with this album  |
| **Sync**        | Runs a bidirectional sync between the linked folder and the album |

Once a folder is linked, a **Remote / Local / Unified** switch appears beside the album's **⋯** menu: **Remote** shows the album in Immich, **Local** the files in the linked folder, and **Unified** both, marking which are synced. A location pin button in the linked-folder row also lets you pick or inspect that folder's **Upload Location** directly from the album header.

<div align="center">
  <img src="https://raw.githubusercontent.com/nicx17/mimick/main/docs/screenshots/album-sync-dialog.png" width="80%" alt="Album sync dialog" />
</div>

**Sync steps:**

1. Mimick computes SHA-1 checksums for local files in the linked folder.
2. A dialog lists the differences; tick the directions to apply: upload to the album, download to the folder, or move extra items to the trash on either side.
3. Name collisions during download are resolved with a numeric suffix.

Album sync is on-demand — it runs only when you press **Sync**. For automatic syncing, set the folder's **Sync Method** to **Full Sync** (see [Sync Behavior](Sync-Behavior#sync-methods)). It respects the same file extension filters as the main sync engine.

---

## People

- The **People** sidebar entry shows every recognized face. Type in the search box to filter by name; the sort menu orders by **Favorites** or **Name**, and the eye button also shows people you've hidden (dimmed). Typing two or more letters also asks Immich, so people past the first 500 it lists are found too.
- The checkbox button enters selection mode so you can **Hide** or **Unhide** multiple people at once (`person.update`).
- Click a face to see that person's photos.
- The **⋯** button on each face has:
  - **Rename…** (or **Add Name…**)
  - **Add to Favorites** / **Remove from Favorites**: favorites get a heart on their face and are listed first.
  - **Set Birthday…**: pick a date, or **Remove** it.
  - **Hide** / **Unhide**: hidden people don't appear in People or Explore.
  - **Merge People…**: tick the people who are really this person; their faces move to them. This can't be undone.

---

## Tags page

- The **Tags** sidebar entry lists your top-level tags. Click a tag to see its photos; the **›** button opens the tags inside it, and the path at the top takes you back up.
- **New Tag** creates a tag at the current level.
- Each tag has **Rename**, **Change Color** (a preset or a custom color), and **Delete** buttons.
- Renaming tags needs a newer Immich than v3.0.0; older servers show an error instead.

---

## Folders

- The **Folders** sidebar entry shows the folders your photos came from on the server. It opens at the first level that has more than one folder; the path at the top takes you back up.
- A folder with subfolders expands in place to show them, and its **›** button opens it. A folder without subfolders opens its photos directly; **Photos in …** shows the photos in a folder itself.
- Right-click, long-press, or press Shift+F10 on a folder for **Copy Path**. The copy button in the toolbar copies the open folder's path.
- **Enter a path** (the pencil button, or **Ctrl+L**) swaps the path at the top for an entry: type or paste a folder's path, pick one of the suggested folders, or press **Tab** to complete as far as they agree, then **Enter**. **Esc** puts the path back.

---

## Shared Albums

- The **Shared Albums** sidebar entry shows **Shared by you** (your albums that have other members) and **Shared with you**. Click an album to open it.
- Right-click one of your own albums (here or on the Albums page) and choose **Share…**:
  - **Shared with** lists everyone in the album. Change a person's role with the **Viewer / Editor** dropdown, or remove them with the trash button. The owner is shown but can't be changed.
  - **Add people** lists users on the server who aren't in the album yet; type to filter by name or email, then **Add** (they join as Viewer).
- Every change is saved to Immich immediately. Requires `albumUser.create`, `albumUser.update`, `albumUser.delete`, and `user.read` (without `user.read`, the Add people list stays empty).

---

## Shared Links

- Create a public link that anyone with the URL can open in a browser:
  - **An album:** right-click its tile on the Albums or Shared Albums page and choose **Create Share Link…**.
  - **A selection:** select assets, then click the share button in the selection bar and choose **New Link…**.
  - **One asset:** right-click it and choose **Create Share Link…**.
- The dialog sets a **Description**, when the link **Expires** (Never, 1 hour, 1 day, 7 days, 30 days), an optional **Password**, and whether visitors can download originals, upload into the album (album links only), and see metadata. **Create** copies the URL to the clipboard.
- The **Shared Links** sidebar entry lists every link with its cover photo, its expiry (red once expired), the album name (or "Individual share" for selected photos), its description, and what visitors may do (Upload, Download, Exif, Password). Click a link to edit it in the same dialog (leave the password empty to keep it). Each row also has **Copy link**, which shows a checkmark once the URL is on the clipboard, **Show QR code**, which shows the link as a code to scan with a phone, with the URL under it and **Copy Link**, and a **⋯** menu (also opened by right-clicking or long-pressing the link, or with **Shift+F10** or the **Menu** key):
  - **QR Code**, the same as the QR code button.
  - **Photos…** (links made for some photos, not albums) shows the link's photos; tap photos to select them and press **Remove … Photos** to take them out of the link.
  - **Edit…** opens the link's settings, and **Delete…** deletes it after asking.
- To add photos to a link you made before, choose **Add to Share Link…** in a photo's menu, or select photos and choose **Add to Existing Link…** from the selection bar's share button, then pick the link. Album links always show the whole album, so only links made for some photos are listed.
- The URL uses the server's **External domain** (Immich Administration → Settings → Server) when set, and otherwise the address Mimick is connected through. Requires `sharedLink.read`, `sharedLink.create`, `sharedLink.update`, and `sharedLink.delete`.

---

## Account

**Account** in the main menu has four pages; on narrow windows their switcher is at the bottom.

- **Profile** shows your picture, name, and email. **Change Picture…** picks a JPEG, PNG, or WebP file, then lets you crop it: drag the photo in the round frame and zoom with the slider, a pinch, the scroll wheel, or **+** and **−**; **Set** uploads it. **Remove Picture** goes back to your initials. To use one of your photos, choose **Set as Profile Picture** in its menu. Needs `user.read` and `userProfileImage.read`, `.update`, and `.delete`.
- **Preferences** edits your Immich account toggles (**Memories** and its duration, **Ratings**, **Tags**, **Folders**, **Shared Links**, **People**, and **Include Embedded Videos** for album zip downloads) and refreshes sidebar visibility immediately. Needs `userPreference.read` and `userPreference.update`.
- **Devices** lists the browsers and apps signed in to your account, with when each was last used; the sign-out button signs one out. Mimick signs in with an API key, so it isn't in the list. Needs `session.read` and `session.delete`.
- **API Keys** shows the key Mimick uses under **This App** and your other keys under **Other Keys**, each with when it was made and how many permissions it has. Delete keys you no longer use (asks first). On Immich 3.2 or newer, **Rotate…** gives Mimick's key a new secret: Mimick starts using it at once and saves it in your keyring, and anything else using the same key stops working until you give it the new secret. If the keyring can't be written, Mimick shows the new secret so you can paste it in Settings. Make new keys in Immich's web app. Needs `apiKey.read` and `apiKey.delete`, and `apiKey.rotate` for Rotate.

## Notifications

Immich keeps a notifications inbox for album invites, failed backups, and messages from your server's admin. When some are unread, a bell with their count appears in the header; **Notifications** in the main menu opens the inbox at any time. Unread ones are bold. Tap a notification to mark it read (an album invite also opens the album), or dismiss it with its **×**; **Mark All Read** clears the bell. Mimick checks for new ones every two minutes while a library window is open and shows each new one as a desktop notification, unless **Notifications** is off in Settings. Needs `notification.read`, `notification.update`, and `notification.delete`.

---

## Partner Sharing

- The **Sharing** sidebar entry lists the partners you share your library with, and the people who share theirs with you.
- **+** opens **Add Partner**: search for someone and press **Add**. Partners can see all your photos and videos. Listing people needs the `user.read` permission.
- The trash button next to a partner stops sharing with them.
- Click someone under **Sharing With You** to browse their photos as a timeline.
- The switch next to someone under **Sharing With You** also shows their photos in your **Photos** timeline.

---

## Offline Mode and Offline Albums

Mimick can browse cached views when your Immich server is unreachable or when you turn on **Offline Mode** in the main menu.

- **Automatic and manual offline mode**: When the server cannot be reached, Mimick switches to offline mode automatically and shows an offline banner with a **Retry** button. Turning on **Offline Mode** in the main menu forces offline browsing until you turn it off or click **Go Online**.
- **What works offline**: Previously visited **Albums**, **Photos**, **Favorites**, **Archive**, and Lightbox EXIF/details load from the on-disk cache. **Search**, online-only pages (such as **People**, **Explore**, **Shared Links**, **Workflows**, and **Server Management**), and server-mutating actions (upload, delete, edit, album changes) are disabled while offline.
- **Make Available Offline (per album)**: Choose **Make Available Offline** from an album's header (**⋯** menu) or its right-click menu on **Albums** / **Shared Albums** (works for both owned and shared albums). Mimick downloads grid thumbnails at your selected **Thumbnail Quality** setting along with full-quality lightbox media and asset details in the background, and marks the album with an offline badge. Choose **Remove Offline Copy** to remove it.
- **Storage and cacheless mode**: Offline album copies live in Mimick's cache storage but are kept separate from normal **Clear Cache** and LRU cache trimming; remove all offline album copies at once from **Settings → Storage → Offline Albums → Clear**. If **Cache Files on Disk** is turned off (cacheless mode), offline album pinning and offline disk reads are disabled (any previously saved offline copies can still be cleared from **Settings → Storage**).

---

## Library Settings

These options are in the **Library**, **Grid Appearance**, **RAW Files**, and **Storage** sections of Settings, which appear when the library view is on.

| Setting                     | Default | Effect                                                                                                                                 |
| :-------------------------- | :------ | :------------------------------------------------------------------------------------------------------------------------------------- |
| **Open Originals in Lightbox** | Off  | When on, the lightbox loads the original file instead of the ~1440px server-generated preview. Uses more bandwidth.                    |
| **Thumbnail Quality**       | Thumbnail | **Automatic**, **Thumbnail**, **Preview**, or **Full Size** for grid tiles. Sharper thumbnails use more memory. Applies to an open library window right away. |
| **Fit Thumbnails to Tiles** | On      | Decodes **Preview** and **Full Size** grid thumbnails at their tile's on-screen size instead of 1440 or 2560 px, using far less memory. Has no effect with **Thumbnail**. Applies right away. |
| **Date Headings**           | By Day  | Dates between photos in Photos, albums, and the other timelines: **By Day**, **By Month**, or **Off**. Changes apply to an open library window right away. |
| **Border Width**            | 0       | Gap between photos, in pixels. With a border, its colour fills the whole grid, behind the date headings too. Applies right away.        |
| **Border Color**            | White   | Colour of the grid border. Date headings switch between dark and light text to stay readable.                                          |
| **Full RAW Decoding**       | Off     | Decode high-resolution sensor data instead of using fast embedded camera previews (slower).                                            |
| **Keep Decoded RAW Files**  | Off     | Store demosaiced RAW images on disk so re-opens are instant. Only applicable when Full RAW Decoding is enabled.                        |
| **Cache Files on Disk**     | On      | Keep thumbnails, previews, videos, and offline metadata on disk. Turning this off enables cacheless mode and disables offline browsing and album pinning. |
| **Cache Limit (MB)**        | 2000    | Disk space for thumbnails, previews, and videos, trimmed when Mimick starts. The row shows how much is in use; **Clear Cache** frees it now (without removing offline albums). |
| **Offline Albums**          | —       | Shows how many albums and how much cache storage are saved for offline viewing; **Clear** removes all offline album copies without touching the general cache. |
| **Memory Limit (MB)**       | 512     | RAM for decoded thumbnails and lightbox pictures, never more than half your RAM. Applies right away. |
| **Download Folder**         | Ask each time | Without one, each download asks for a folder and offers to keep it as the default (**Always**) or use it **Just Once**. **Change…** picks one here. |

See [Performance Tuning](Performance-Tuning) for guidance on choosing values for these settings.

---

## Keyboard Shortcuts

| Key                           | Action                                                                                                        |
| :---------------------------- | :------------------------------------------------------------------------------------------------------------ |
| **Ctrl+?**                    | Show keyboard shortcuts (also **Keyboard Shortcuts** in the main menu)                                        |
| **Ctrl+,**                    | Open Settings (also **Settings** in the main menu)                                                            |
| **F9**                        | Toggle sidebar                                                                                                |
| **Ctrl+K**                    | Open Search                                                                                                   |
| **Ctrl+1** … **Ctrl+9**       | Go to Photos, Explore, Map, People, Favorites, Archive, Trash, Albums, Sharing                                |
| **Ctrl+A**                    | Select every photo in the view, loading the rest first                                                        |
| **Esc**                       | Exit selection mode                                                                                           |
| Arrow keys / **Home** / **End**| Move between photos in the grid (after clicking a photo or tabbing to the grid)                               |
| **Enter** / **Space**         | Open / select or deselect the current photo in the grid                                                       |
| **Shift+F10** / **Menu**      | Open the context menu (current photo in the grid, lightbox, focused album tile)                               |
| **D** / **M** / **Y**         | Next day / month / year in Photos (newest first); with **Shift**, the previous one                            |
| **Ctrl+F**                    | Search places (Map page and map beside photos)                                                                |
| Arrow keys                    | Move the map (after clicking it or picking a searched place)                                                  |
| **+** / **−**                 | Zoom the map in / out                                                                                         |
| **[** / **]**                 | Turn the map left / right                                                                                     |
| **N**                         | Point the map north                                                                                           |
| **Ctrl+L**                    | Show my location on the map                                                                                   |
| **Delete**                    | Move the selection (grid) or the current asset (lightbox) to the trash; in the Trash view, delete permanently |
| **F**                         | Toggle favorite for the current asset (lightbox)                                                              |
| **A**                         | Archive or unarchive the current asset (lightbox)                                                             |
| **1**–**5** / **0**           | Rate the current asset with 1 to 5 stars / clear the rating (lightbox, your photos)                           |
| **E**                         | Edit Info… for the current asset (lightbox, your photos)                                                      |
| **Shift+D**                   | Download the current asset (lightbox)                                                                         |
| **S**                         | Start or end a slideshow (lightbox)                                                                           |
| **Space**                     | Play or stop a live photo (lightbox); pause or resume a slideshow                                             |
| **T**                         | Show or hide recognized text (lightbox, when Immich found text)                                               |
| **P**                         | Switch between the 360° view and the flat photo (lightbox, 360° photos)                                       |
| **Up** / **Down**             | Tilt the 360° view (lightbox)                                                                                 |
| **Shift+Left** / **Shift+Right** | Turn the 360° view (lightbox)                                                                              |
| **+** / **−**                 | Zoom the 360° view (lightbox)                                                                                 |
| **Ctrl+A**                    | Select all recognized text (lightbox, while shown)                                                            |
| **Ctrl+C**                    | Copy the selected recognized text, or all of it when nothing is selected (lightbox)                           |
| **Space**                     | Play or pause the current video (lightbox)                                                                    |
| **J** / **L**                 | Skip back / forward 10 seconds (lightbox video)                                                               |
| **,** / **.**                 | Step one frame back / forward (lightbox video)                                                                |
| **M**                         | Mute or unmute (lightbox video)                                                                               |
| **Up** / **Down**             | Volume up / down (lightbox video)                                                                             |
| **Ctrl+L**                    | Enter a folder path (Folders page)                                                                            |
| **F10**                       | Show or hide all actions for the photo, in a bottom panel (lightbox)                                          |
| **F11**                       | Toggle fullscreen (lightbox); **Esc** also exits                                                              |
| **Alt+Left** / mouse back     | Go back to the previous view (mouse back also closes the lightbox)                                            |
| **Alt+Right** / mouse forward | Go forward again after going back                                                                             |
