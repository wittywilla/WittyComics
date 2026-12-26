# Changelog

What changed in WittyComics, newest first. What changed before it had a repository of its own is in the
[WittyMediaServer changelog](https://github.com/wittywilla/WittyMediaServer/blob/master/CHANGELOG.md).

## 0.6.0-alpha

### What's new

- **Setting up is in one place**: libraries are added and scanned in the server's Settings, Libraries, and the extra Comics reader page is gone. With no library, Comics says what it is for and how to start. The pages of a series, a writer, a format and a genre show their name again.
- **The strip of pages opens above the page bar**, not cut off under the title, and its button sits beside the page count.
- The reader takes the look's button corner, and light or dark with it.
- What the comic reader says on its black page can be read in the light look too.
- A first page that can’t be read gives no cover instead of a broken picture.
- **Settings read as plain words:** every choice has a name, and explanations are full sentences.
- A plain first page gives way to the first of the next few with a drawing; a picture lying beside a comic stays its cover.
- Comics already in the library get their covers when the module is updated.
- **The shelf opens on Series.**
- **The whole first page is the cover**, whatever its shape, and small preview pictures in an archive are not pages.
- **Covers come after a later scan too:** each book left without one is offered one when a scan of its library finishes.
- **A cover that can't be made is said in the server's log**, once for each file, with the reason.
- **With no books library the shelf says so**, and an administrator has a button to add one.
- **Made for WittyMediaServer 0.10.** Module API 7, a Rust module process and a reader view. The 0.9 files (`module.json`, `integration.json`, `sdui.json`, the SDUI kit, `register.ts`) are gone: `witty.json`, `api.json`, `settings.json` and `screens.json` take their place.
- **The module takes comics apart itself** (`crates/witty-comic`, `crates/wittycomics`): a CBZ is read where it lies, with ranged reads of the server's file; RAR, 7-Zip and TAR comics are copied into the module's cache and read by a child process of the module's own program; DjVu pages are drawn by the server's DjVuLibre tools, a few at a time.
- **The scan** claims comic files, reads ComicInfo.xml (series, number, volume, year, writer, summary, age rating, manga) and sets a comic's poster from its first page or the page ComicInfo.xml calls the cover.
- **What each person keeps** (annotations and the choices made for each comic) is in the module's own database, per person; an account that is deleted takes it along.
- **JPEG XL, TIFF, HEIC and JPEG 2000 pages are read** (pure Rust, converted to JPEG for the view) and **posters are small pictures** fitted to 600 by 900.
- **A better reader.** Spreads spot wide pages (a page wider than tall stands alone, the pairs move around it); the next pages and the one before are fetched and decoded ahead; the Scroll layout holds each page's place by its shape (no jumps) and lets go of far pages' pictures (small memory on a long webtoon); a page strip of small pictures to go to; up, left, right and down move about the bars with a keyboard or a remote, with focus rings that follow the shared colors, and the page is announced to a screen reader.
- **A DjVu book without DjVuLibre says what it needs** in the reader, and in the module's diagnostics.
- **Comics has a shelf of its own**, drawn by the app on every device: continue reading, then every comic with its cover and how far you are, by series, writer, genre and format, sorted, searched and filtered by read, reading and unread. A comic's page has its details, what comes next in the series, your notes with a file of them to save, and Mark as read and Mark as unread. A profile that may not see a comic in its library doesn't see it here, and one kept from reading sees nothing.
- **The scan says more.** Series, volume, number and year are read from the file's name when ComicInfo.xml has none.
- **The reader says plainly what is wrong**: a comic that can't be opened, or a format it has no reader for, shows the reason with Try again and Close.
- **Bookmarks and notes in a comic**: a button and the B key mark a page, a panel lists the marks, and they can be saved as a file.

### Changed and fixed

- A comic's own choices (layout, direction, fit) are kept with the module, not in the browser, so they follow the person to every device.

## 0.5.0

### What's new

- **Made for WittyMediaServer 0.9.** Module API 6, built with WittyModule 0.6.0, for servers 0.9.0-alpha to 0.9.x. Servers 0.8.x keep the 0.4.x line.

### Changed and fixed

- **The Scroll layout works with a keyboard and a TV remote** (#19): Down and Up move a little, Page Down, Page Up, space and a remote's Channel buttons most of a screen, Home and End to the ends. The strip takes the keys as soon as it shows, and presses in quick succession add up instead of cutting each other short.
- **A page the server can't read says so,** with Try again, instead of a blank screen and a turning circle (#19). A comic with no pages at all says so, with Close.
- **Channel up and down turn pages** in the Page and Spread layouts too.
- **The arrows don't turn pages behind the Reading settings,** so a remote can move through the settings.
- **In TV mode** the close button's tooltip doesn't name the Esc key.
- **Scrolling a long strip does less work:** where the reader is is worked out at most once a frame, not on every scroll event.

### Developer notes

- `stripKeys.ts` (`stripMove`) maps a key to how far the strip moves; tested in `stripKeys.test.mjs`, now part of `npm test` (with `--experimental-strip-types` for Node 22).
> @wittywilla/wittycomics@0.4.3 test
> node sdui/kit/write-sdui.mjs --check sdui.json && node --experimental-strip-types --test scripts/test-web.mjs stripKeys.test.mjs

write-sdui: sdui.json is fine for wittycomics
✔ integration.json is this module of API 5 (1.4ms)
✔ register() hands over a reader for each format integration.json claims (101.6096ms)
✔ down and up move by a little, page keys and space by most of a screen (6.1502ms)
✔ a remote's channel keys turn a screen too, Home and End go to the ends (2.6027ms)
✔ left, right and other keys are not the strip's (0.3292ms)
ℹ tests 5
ℹ suites 0
ℹ pass 5
ℹ fail 0
ℹ cancelled 0
ℹ skipped 0
ℹ todo 0
ℹ duration_ms 575.6276 (with  for Node 22).

## 0.4.3

- **Back on any TV remote closes the comic.** Some remotes' Back button did nothing in the reader; now every remote's Back works, as Esc does on a keyboard. Back no longer also leaves the page before it, as it could with some remotes.
- **Spreads stay paired.** Moving to a page with the slider, End or a place kept from single pages no longer shifts every spread by one, and going back no longer skips a page.
- **A page on its way shows a turning circle** instead of a blank screen while the server unpacks the comic.
- **On a television,** the reading settings explain the remote's arrows and Back, not taps and swipes.

## Developer notes for 0.4.3

- Back keys (`preventDefault`, so the browser does not go back as well): `Escape`, `GoBack`, `BrowserBack`, `Back` and `XF86Back`, as WittyPlay and the server's player take them.
- Spreads are 0, 1-2, 3-4...: `first` (the spread's first page) drives `shown` and `step`, and `go` moves from a spread's first page.
- The waiting circle is CSS only (`.comic-stage:not(:has(img.ready))::before`), slower with reduced motion.

## 0.4.2

- The README's pictures are retaken from WittyMediaServer 0.8.0-alpha.

## 0.4.1

- The first release on module API 5. The tag v0.4.0 was made before these build changes and was never published.

- Built on WittyModule 0.5.4 and module API 5: its workflows and SDUI kit are WittyModule 0.5.4's.
- **WittyComics 0.4.0: module API 5.** `integration.json` claims the `cbz` format with the readers hook (`web.readers`), and the bundle exports `register(host)`, which hands the app the reader for it (`{ readers: { cbz: … } }`). The app finds a reader by what the modules in use claim, loading WittyInk first; it no longer keeps a map of formats to readers of its own. The default export stays, for apps that embed the reader (WittyReader).
- Built with WittyModule's one builder (`kit/web/build-bundle.mjs`, Vite 8); this repository's own copy of the builder is gone. `npm test` checks that `register` hands over exactly the formats `integration.json` claims.
- **Settings in every app's Settings, under Modules** (`sdui.json`, each profile's own): the layout, direction and fit a comic opens with the first time. Each comic still keeps what you choose while reading it, and manga and strips open as they say. The reading surface itself stays in the reader.
- A page image that can't be shown is now reported to the host's log (`host.report`), once per page.
- **Module API 4**, for WittyMediaServer 0.8.0-alpha and later: the module carries its own server-driven UI in `sdui.json`, which `wittymodule pack` puts in every archive.
- Carries `sdui.json` with its theme scope, so an administrator can give the comics reader colours of its own. Its pages come with WittyInk, which every reader shares.
- **WittyComics 0.3.0:** Fits WittyMediaServer 0.8.x.

- Module API 3 and WittyMediaServer 0.6.0-alpha: this is how a server gets it now, with no copy compiled in.
- WittyComics is now a project of its own, developed and released from this repository.
