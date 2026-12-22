# WittyComics

A reader for comics, manga and webtoons. You need it to read comics in WittyMediaServer.

It's a module of [WittyMediaServer](https://github.com/wittywilla/WittyMediaServer) ([wittymediaserver.com](https://wittymediaserver.com)), on module API 7: a Rust module process, and a reader view built on [WittyInk](https://github.com/wittywilla/WittyInk). The same reader also runs in the [WittyReader](https://github.com/wittywilla/WittyReader) app.

<!-- pictures -->

![A comic open in the reader](docs/images/reader-comic.webp)

<sub>[Pepper&Carrot](https://www.peppercarrot.com/), David Revoy, [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).</sub>

![A shelf of comics](docs/images/comics.webp)

<sub>A shelf of comics in WittyMediaServer. [Pepper&Carrot](https://www.peppercarrot.com/), David Revoy, [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/), and public-domain strips.</sub>

<!-- /pictures -->

## What it does

- **Page, Spread or Scroll:** one page, two side by side with the cover alone so pairs line up as printed, or one vertical strip for webtoons.
- **Either direction:** left to right, or right to left for manga. Arrows, taps, swipes and the slider all follow it.
- **Fit height or width:** a whole page on screen, or tall pages read top to bottom.
- **Easy to turn:** tap the outer thirds, swipe, or use the arrows, Space, Page Up, Page Down, Home and End. Tap the middle for the bars.
- **Smooth:** the next three pages are fetched ahead.
- **Remembered per book:** layout, direction and fit, and it reopens on the same page.

The settings are in one **Reading** panel behind the gear button.

It reads CBZ, CBR, CB7 and CBT comics, and DjVu books when the server has DjVuLibre. It also reads what a comic says about itself (ComicInfo.xml) for the library, and sets the comic's poster. No comics come with it.

How to use it is in **Help** inside WittyMediaServer: see Books, PDFs and comics.

## How to get it

An admin adds it from the module store inside WittyMediaServer: **Settings, Module store**, then **Browse**, then **Install** on WittyComics. This version needs WittyMediaServer 0.10.0-alpha (module API 7); `witty.json` says the range.

## What it needs

For DjVu books, the server needs DjVuLibre (its `ddjvu` and `djvused` programs). Without it, DjVu books are listed and can be downloaded, but don't open in the reader; the module's diagnostics say so. Everything else is in the module.

## Platforms

It's one browser bundle for every system the server runs on, and it runs on whichever device opens the server. It has been seen working in a desktop browser, against a test server on Linux. It also runs in the WittyReader app. Safari, real phones and real TVs have not been tried.

## Building and testing

Rust 1.96 and Node.js 22, as CI uses. The SDK's `witty` program checks and tests the module.

```bash
cargo test --workspace
npm install && npm run build && npm test
witty check --strict
witty test
```

`crates/witty-comic` takes comics apart (ZIP in place, RAR, 7-Zip and TAR in a child process, DjVu through DjVuLibre); `crates/wittycomics` is the module (routes, scan, poster, what each person keeps). The reader is `web/app`, built by `scripts/build.mjs` into `web/dist/read`. `npm run browser` drives it in a headless Chrome against a made-up host. What became what is in [docs/RUST-PORT.md](docs/RUST-PORT.md).

## How the app finds it

`witty.json` claims the formats `cbz`, `cbr`, `cb7`, `cbt` and `djvu` with the readers hook (`extends.readers`), and the scan's extensions and kinds with `extends.scan`. The app opens the `read` view for a comic of those formats.

## In every app: its server-driven UI

`settings.json` has each person's Comics settings (the layout, direction and fit a comic opens with the first time), and `screens.json` has the page administrators see. The library and book pages come with WittyInk, which every reader shares.

## Licence

GNU Affero General Public License v3.0 (or later): see [LICENSE](LICENSE) and [NOTICE](NOTICE). If you redistribute it or build on it, please keep the NOTICE attribution.

WittyComics is part of the WittyMediaServer project: [server repository](https://github.com/wittywilla/WittyMediaServer), [wittymediaserver.com](https://wittymediaserver.com).


<!-- module-kit -->
## Releasing

A version tag builds the bundle for the browser, signs the checksum list, and publishes a release that servers can install.

Versions move in small steps as work lands. `witty bump` raises it
everywhere it is written (add `-part minor` for a bigger step). A bump isn't a release: nothing is
tagged or published until you tag it. CI fails when code changed since the last tag and the version
didn't, because tags never move.

To release:

1. Check that `version` in `witty.json` is the one to publish, with the bump committed.
2. Tag that commit and push the tag: `git tag vX.Y.Z`, then `git push origin vX.Y.Z`. A tag with a
   suffix, such as `v1.2.0-beta`, is published as a prerelease.
3. Watch the *Actions* tab. The signing step uses the `WMS_SIGNING_KEY` secret of the `release` environment, and nothing is published without it.

To take a version back, run the *withdraw* workflow from the *Actions* tab. It adds the version to a signed list on the release tagged `withdrawals`, which servers read.

Licensed under AGPL-3.0-or-later: see [LICENSE](LICENSE) and [NOTICE](NOTICE).
<!-- /module-kit -->

## Legal

WittyComics is an independent open-source project. It isn't associated with, sponsored by or
endorsed by any publisher, rights holder, service or other media software project. No comics come
with it, and it doesn't check the ones you open: you're responsible for having the rights to them.
Any third-party names here only describe what it works with, and belong to their owners. It's
provided “as is”, with no warranty; see [LICENSE](LICENSE). Local law applies to how you use it.
This isn't legal advice.
