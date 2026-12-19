# The Rust port

WittyComics was a TypeScript web bundle (module API 6) and the server's Go code that took comics apart. It is now two Rust crates and a view on module API 7: `witty.json` (manifest), `api.json` (routes), `settings.json` (each person's choices), `screens.json` (SDUI 9) and `web/` (the reader view). This file says what became what, which tests prove which behaviour, and what the SDK and host could not do.

- `crates/witty-comic` takes comics apart (ZIP in place, RAR, 7-Zip and TAR in a child process, DjVu through DjVuLibre). Its own list of what came from the Go code is `crates/witty-comic/PORT.md`.
- `crates/wittycomics` is the module: the routes the host reads a comic with, the scan (identify, describe, poster), what each person keeps, and the program that starts them (`main.rs`, which is also the child that reads hostile archives).
- `web/` is the reader view: `app/ComicReader.tsx` (the 0.9 reader on WittyInk v0.5.0), `witty.js` (the SDK's bridge, a copy of `sdk/ts/bridge.js`) and `witty-reader.js` (the reader kit, see below).

## Files

`module.json`, `integration.json`, `sdui.json`, `sdui/kit`, `register.ts`, `index.ts`, the Vite build and the Go kit workflows are gone. `package.json` holds the build (esbuild) and the tests; `scripts/build.mjs` writes `web/dist/read/` (one page, one script, one stylesheet, no inline code: a view runs under strict content rules).

## Names: Go and TypeScript to Rust

| 0.9 | Rust |
|---|---|
| `ComicReader.tsx` `load`, `save`, `key` (`localStorage` `wms.reader.<key>`) | `web/app/prefs.ts` `initialPrefs`; kept with the module by `web/witty-reader.js` `choicesOf` (route `putReaderSettings`) |
| `ComicReader.tsx` `src(n)` and `new Image().src` | `usePageUrl`, `Slot`, `Sheetpage`: `await host.comic.pageUrl(n)`, read-ahead of three |
| `ComicReader.tsx` missing page, no-pages message | the same placeholder; `prefs.ts` `failureText` says why a comic can't be opened (`needsdjvu`, `damaged`, `encrypted`) |
| `stripKeys.ts` | `web/app/stripKeys.ts` (unchanged) |
| `comics.css` | `web/app/comics.css`, colours from the shared view tokens (`--surface`, `--text`, `--accent`...) |
| `register.ts`, `integration.json` `web.readers` | `witty.json` `extends.readers` (`cbz cbr cb7 cbt djvu`, view `read`) |
| `sdui.json` settings rows | `settings.json` (`layout`, `direction`, `fit`, `x-witty-scope: person`) |
| `sdui.json` theme scope `wittycomics` | gone: themes restyle readers through the shared view tokens |
| `module.json` | `witty.json` |
| server `handleBook`, `handleComicPage` | `routes.rs` `do_info`, `do_page` (routes `readerInfo`, `readerPage`) over `comics.rs` `Comics::info`, `Comics::page` |
| server search and chapter of a comic | `readerChapter`, `readerSearch`: 409 `WM4016` "Not for this kind of book" |
| `ComicPageList`, `ComicPageFile` (ZIP in place) | `witty_comic::ZipComic` over `ranges.rs` `Remote`, a `RandomAccess` of the host's `readItemFile` with `Range` (at most 4 MiB a call) |
| `ComicPageList` for RAR, 7-Zip, TAR | `comics.rs` `Comics::spooled` (the file is copied into `<data>/cache/spool/<key>/` in 4 MiB reads), then `UnpackedComic` with `Runner::Child { exe: current_exe() }`; `main.rs` checks `worker::is_worker` first |
| the cache key (path, size, modification time) | `comics.rs` `Comics::open`: item id, each file's index, size and name, and a SHA-1 of the first and last 64 KiB (an item file has no modification time) |
| DjVu tool lookup (`exec.LookPath`) | the host's tools: `ranges.rs` `Hosting::tools` (`listTools`, `tool:ddjvu`, `tool:djvused`); one `Djvu` per process (`Comics::djvu`), looked again after a minute while missing |
| scan: ComicInfo.xml, `reading`, content rating | `comicinfo.rs` `parse`, `reading`, `content_rating`, `fields`; `scan.rs` `describe` |
| scan: name parsing (series, issue, volume) | the host's own reading of the name stands (`scan.rs` `identify` gives no title; LIB-092) |
| scan: comic cover | `comics.rs` `Comics::cover` (the page ComicInfo.xml calls the cover, else the first), `scan.rs` `poster` (host call `putItemPicture`, kind `poster`; 409 from an administrator's picture is left alone) |
| the server's person data for a book (progress, annotations) | progress stays the host's (`witty.reader.progress`); annotations and settings are `store.rs` `Db` (rusqlite, `<data>/db/comics.db`), routes `listAnnotations`, `addAnnotation`, `updateAnnotation`, `removeAnnotation`, `getReaderSettings`, `putReaderSettings` |
| account deletion | `state.rs` `State::heard` on `user.deleted` (and `library.item.removed` for a removed item) |
| backup, restore, uninstall | `state.rs` `State::{flush, quiesce, restore, uninstall}`, wired in `main.rs` |
| DjVu tools missing | `main.rs` `djvu_check` (`extends.checks` id `djvu`: the administrator's diagnostics say it and what to install), plus the settings page's note and `screens.json` |

## The reader kit and WittyInk

The view bundles WittyInk's kit at build time (`@wittywilla/wittyink`, git commit `8b5da944cd25ac7c0ba7ad0c0820423a804d4a1e`, no tag yet) and builds its host with `adaptHost(witty, await readerHost(witty))`. `web/witty-reader.js` is the SDK's `sdk/ts/reader.js` cut down to a comic and made to read every format the module claims (not only `cbz`); the kit supplies annotations, settings and the rest from this module's routes, by the operation ids it names (`listAnnotations`, `addAnnotation`, `updateAnnotation`, `removeAnnotation`, `getReaderSettings`, `putReaderSettings`; there is no `define`, a comic has no dictionary, so `getReaderSettings` never says `define: true`). Bodies are the kit's: the annotation itself, the fields to change, `{ values }`.

- `personSettings` (new) is the person's `settings.json` values (layout, direction, fit) for a comic never opened; `choicesOf` keeps what a person chose for each comic as `books` inside the reader settings (at most 150 comics, the least recently saved go first, always within 16 KB).
- A comic that can't be opened (DjVu without its tools, a damaged file) still gives a host, with `failure`, so the reader says why.
- The `reader.ink` feature (`features.use`, optional): `getReaderSettings` merges WittyInk's study-tool choices in with `witty_ink::fetch`, `putReaderSettings` keeps the reader's own and sends the study tools' on with `witty_ink::store` (a value WittyInk refuses is the person's 400). Without WittyInk they are dropped. Crate `witty-ink`, rev `8b5da944cd25ac7c0ba7ad0c0820423a804d4a1e`. Tests: `routes.rs` `reader_settings_are_a_persons_own_at_most_16_kb_and_the_study_tools_go_to_wittyink`.

## The reader, made better than before

`web/app/layout.ts` (tested in `layout.test.mjs`) decides which pages are shown together: the cover alone, a page wider than tall (1.15) alone, the others in twos; the shape of both pages of a spread is known before it is shown (the gate waits at most 1.5 s). The next three pages and the one before are fetched and decoded one after the other (`Image.decode`), which also teaches the layout their shapes. The strip holds each page's place with its own shape (else the middle of those seen), paints only what is near (`content-visibility`), and keeps a picture only within 12 pages of the one in view. A page strip of small pictures (21 around the page, in reading direction) is toggled by a button in the footer. Up goes to the bar, left and right move between buttons, down returns to the page; focus rings follow the shared accent colour, wider in TV mode; the page number is announced (`role=status`). Colours, spacing and radii are the shared view tokens, so the reader looks the same on every platform. `scripts/browser.mjs` drives all of it.

## Tests

| What | Where |
|---|---|
| A ZIP comic is read in place with few reads, none above 4 MiB, nothing copied | `crates/wittycomics/tests/comics.rs` `a_zip_comic_is_read_in_place_with_few_reads` |
| Pages that aren't there, items nobody may see, damaged comics | `pages_that_arent_there_and_items_nobody_may_see_are_not_found`, `a_comic_that_is_no_archive_is_damaged_not_a_crash` |
| JPEG XL and TIFF pages are read and served as JPEG (alpha on white, 16-bit and grey, sRGB, orientation, a 25 megapixel and 400 MB limit); HEIC stays listed and says `picture` | `witty-comic` `tests/convert.rs`, `pages_a_browser_cant_show_are_converted_or_say_so` |
| TAR, RAR, 7-Zip: copied once, read from the cache, parts of a split RAR kept together | `a_tar_comic_is_copied_into_the_cache_once_and_read_from_there`, `comics_that_come_in_parts_are_copied_whole`, `rar_and_7z_comics_are_listed_and_what_isnt_an_archive_is_damaged` |
| The module's own program as the child | `crates/wittycomics/tests/child.rs` `a_tar_comic_is_taken_apart_by_the_modules_own_program` |
| DjVu without the tools says `needsdjvu`; with the host's tools it draws; with real DjVuLibre | `a_djvu_book_without_the_tools_is_there_but_says_it_needs_them`, `a_djvu_book_is_drawn_by_the_hosts_tools`, `real_djvulibre_draws_a_page_through_the_module` |
| The poster, the one ComicInfo.xml names, the limits, once per file, the administrator's picture stays | `the_cover_is_the_first_page_or_the_one_comicinfo_names`, `a_comic_gets_its_poster_once_and_an_admins_picture_stays` |
| Identify claims comics only; describe gives ComicInfo.xml's fields, `manga` folders, and survives a broken comic | `scan.rs` unit tests, `a_scan_is_told_what_comicinfo_says` |
| ComicInfo.xml parsing, content ratings, limits | `comicinfo.rs` unit tests |
| Routes: info, page, 404 for items nobody may see, `WM4016` for chapters and searches, problem+json, the router and `api.json` are one list | `crates/wittycomics/tests/routes.rs` |
| Annotations per person and comic, refusals, the 20000 cap, settings (16 KB), account and item removal, backup and restore | `routes.rs` `annotations_*`, `a_person_may_keep_20000...`, `reader_settings_*`, `what_an_account_kept_goes_with_it...`, `the_database_lives_in_the_data_folder...` |
| The reader's choices, kit, strip keys | `web/app/prefs.test.mjs`, `web/app/reader-kit.test.mjs`, `web/app/stripKeys.test.mjs` |
| The manifest, view, formats, settings and screens agree | `scripts/test-web.mjs` |
| The view in a browser against a made-up host | `scripts/browser.mjs` (`npm run browser`) |

## The SDK at `ac2013e`

`crates/wittycomics/Cargo.toml` pins `witty` by `rev = "ac2013ed3f3ed406ed2718d278d5e81e1fc5fdd3"`.

`witty test` on the PC (Linux, the low-end profile): __WITTYTEST__

## Parity rows

`docs/plans/parity/wittycomics.md` has every row with its status and test.

## Gaps

What the SDK and the host could not do, and what was done instead.

- **`book: true` on `extends.readers` is not in the manifest schema at `ac2013e`** (`additionalProperties: false`). It is left out of `witty.json`, so the host does not yet call `readerInfo`, `readerPage`, `readerChapter` and `readerSearch`, which are written, documented in `api.json` (`x-witty-auth: host`) and tested. Put `"book": true` back in the entry when the SDK has it (TODO in `witty.json`'s `statusNote`).
- **The module's own program in `programs`.** The package's binary is `bin/<os>-<arch>/main`, which a manifest entry can't name without the platform; `bin/main` is declared, and the host must match it to the binary it started. Needs a name such as `self` in the schema.
- **No cache folder.** The host gives a module its data folder only, and a backup takes `db/` and `files/` of it, so the spooled and unpacked comics go to `<data>/cache`, which a backup leaves out. A host cache folder (with its own size limit and a place in the uninstall) would be better.
- **A comic's modification time.** `ItemFile` has `size` but no time, so the cache key is the size and a SHA-1 of the first and last 64 KiB of the file, which also costs two small reads.
- **Describe has no path.** The scan's `describe` is given the item, not the file's path, so it reads the comic through `readItemFile` as the module, not `readScanFile` (which needs the library and path from `identify` and ten minutes).
- **HEIC pages are listed but not read.** `libheif-rs` needs libheif and, for HEVC, libde265 as shared libraries: its `embedded-libheif` feature builds libheif statically but, as its own README says, not its decoders. A bundled build needs a C++ toolchain per platform (musl for the Linux package), `cmake` and libde265 built static (vcpkg `libheif[hevc]` on Windows); the PC has no `cmake` and no `sudo`, and `cargo clippy --all-features` would then need all of it. Without it no HEIC code is linked, so there is nothing to ship half-working. JPEG XL (`jxl-oxide`, with `moxcms` for colour) and TIFF (`image`) are pure Rust and done. TODO: a build lane with a C++ toolchain, then `Picture::Heic` in `convert.rs`.
- **Posters** are made small: a page is decoded (JPEG, PNG, GIF, WebP, BMP, TIFF, JPEG XL), fitted to 600 by 900 with Lanczos and put as JPEG; a page that can't be decoded here (AVIF) is put as it is when it is 2 MB or less. Comics that aren't ZIPs get ComicInfo.xml and a poster only up to 512 MiB, because the file has to be copied to be read. A picture put by `putItemPicture` changes the item and the host says so again: the module remembers which file a poster came from (`posters` table) so it doesn't go round.
- **Memory.** Idle the process is about 3 MB. It declares 512 MB because a converted page is decoded whole (a 25 megapixel limit, a 400 MB allocation limit in the decoders); the release profile is `opt-level = 3`.
- **No condition for a tool's presence in the catalogue.** `screens.json` can't show "DjVuLibre is missing" only when it is; the administrator's diagnostics (`extends.checks`) say it, and the settings page and the admin page always carry the sentence about what DjVu needs.
- **Setting labels.** `settings.json` has plain `enum`s; the SDK has no labels for them, so the values `single`, `double`, `strip` are shown as they are.
- **A child's memory on Windows.** `witty_comic::worker` limits a Linux child's address space; on Windows it runs in a job object that ends with it, at a lower priority, but cannot cap its memory: `win32job` 2.1.0's `ExtendedLimitInfo` field is `pub(crate)`, and only the working set can be limited without `unsafe` (the crate forbids it). Named gap.
- **Events wake the module for every item added anywhere.** `library.item.added` and `.changed` are not filtered by library kind, so the process starts for a song too and goes away again at once (`kind` is checked before any call). A filter on the subscription would keep it asleep.
- **`witty.copy` and `witty.open`** are not in the SDK revision yet; the kit answers false for Copy and Open until then.
- **WittyInk has no tag yet**, so the kit is pinned by commit (`8b5da94`).
- **`features.use` per process.** WittyInk's own manifest lists `features.provide` under its process permissions; this manifest lists `features.use` only under `permissions` (see `witty check --strict` at the head).
