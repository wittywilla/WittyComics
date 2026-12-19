# witty-comic: what was ported from the Go server

The Go source is `internal/library/comics.go`, `internal/archive/*`, the comic parts of
`internal/library/books.go`, `internal/server/api_books.go` and the comic and DjVu entries of
`internal/mediatypes`. Names below are Go function (file) → Rust item.

## Functions

| Go | Rust |
|---|---|
| `comicIsZip`, `archive.sniff` (comics.go, archive.go) | `sniff`, `sniff_source`, `Kind` (kind.rs) |
| `nameFormat`, `matchSuffix`, `BaseName`, `IsLaterVolume` | `name_kind`, `base_name`, `is_later_volume` |
| `pageNames`, `comicPageExt`, `ComicPages` (books.go) | `page_names`, `zip_page_names`, `comic_page_ext` (names.rs) |
| `comicPageWeb` | `is_web_page` |
| `naturalLess` | `natural_less` |
| `comicLists` map (mtime-keyed, 64 entries) | `ListCache` |
| `ComicPageList` (ZIP in place) | `ZipComic::open` / `pages` (zipcomic.rs) |
| `handleComicPage` ZIP branch | `ZipComic::read_page` |
| `ComicPageList` (other archives) | `UnpackedComic::open` (unpacked.rs) → `Runner::list` |
| `ComicPageFile`, `comicDir` | `UnpackedComic::page_file`, `comic_dir` |
| `handleComicPage` default branch | `UnpackedComic::page`, `unpacked_page_bytes` |
| `trimCache` | `trim_cache` (cache.rs) |
| `archive.List`, `listFile`, `lister` | `list_path`, `Lister` (archive.rs) |
| `archive.Unpack`, `unpackFile`, `unpacker` | `unpack_path`, `Unpacker` |
| `cleanName`, `clutter` | `clean_name`, `clutter` |
| `Error` and its codes | `Error` (error.rs): `encrypted unsafe toobig toomany damaged method nospace unavailable` as before, plus `timeout cancelled nopage pagetoobig picture needsdjvu` |
| `runWorker`, `workerCommand`, `Lister` process | `worker::run`, `worker::list_in_child`, `worker::unpack_in_child`, `Runner::Child` |
| `hostsandbox.Apply`, `confine` | `worker::confine` (Linux: no-new-privs, address-space limit of `WORKER_MEMORY_MB`; Windows: job object, kill on close, below-normal priority) |
| `djvuTool`, `HasDjVu` | `djvu::ToolLookup` (one minute cache, `LOOK_AGAIN`) |
| `djvuPages`, `DjvuPageList` | `djvu::pages_from_header`, `Djvu::pages`, `Djvu::page_names` |
| `DjvuPageFile`, `bookDrawTurn` | `Djvu::page_file` (turns: `DRAWS_AT_ONCE`) |
| `mediatypes` magic numbers | `sniff` (archives, DjVu), `sniff_picture` (JPEG, PNG, GIF, WebP, AVIF, BMP) |

All numbers are named constants with docs in `lib.rs` and `djvu.rs` (`MAX_ENTRIES`, `MAX_UNPACKED`,
`MAX_RATIO`, `RATIO_FLOOR`, `MAX_DICTIONARY`, `MAX_COMIC_PAGES`, `MAX_UNPACK_PAGE`, `READ_AHEAD`,
`MAX_COMIC_CACHE`, `UNPACK_TIMEOUT`, `LIST_TIMEOUT`, `FULL_LIST_TIMEOUT`, `WORKER_MEMORY_MB`,
`SCAN_BUDGET`, `DRAWS_AT_ONCE`, `COUNT_TIMEOUT`, `DRAW_TIMEOUT`, `DRAW_SIZE`). New: `MAX_PAGE_ANSWER`
(16 MiB, the cap on what a page answer holds).

## Tests

| Go test | Rust test |
|---|---|
| `TestListsEveryFormat` | `archive::lists_every_format` |
| `TestSmallFilesTakeLittleMemory` | `archive::small_files_take_little_memory` (see below) |
| `TestLinksAreNeverListed` | `archive::links_are_never_listed` |
| `TestPasswordProtectedArchivesAreSaidToBe` | `archive::password_protected_archives_are_said_to_be` |
| `TestNamesThatClimbOutAreRefused` | `archive::names_that_climb_out_are_refused` |
| `TestWritingCantLeaveTheFolder` | `archive::writing_cant_leave_the_folder` |
| `TestTooManyEntries` | `archive::too_many_entries` |
| `TestAbsurdSizes` | `archive::absurd_sizes` and unit test `absurd_ratio` (archive.rs) |
| `TestLyingArchivesStopAtTheLimit` | `archive::lying_archives_stop_at_the_limit` |
| `TestAnArchiveThatKillsTheWorkerOnlyKillsTheWorker` | `child::an_archive_that_kills_the_worker_only_kills_the_worker` |
| `TestListerWorksThroughManyAndSurvivesRubbish` | `child::the_worker_survives_rubbish_and_works_through_many` |
| `TestScanBudgetStopsAtAGlance` | `archive::scan_budget_stops_at_a_glance` |
| `TestBaseName` | `archive::base_name` |
| `TestWorkerAnswersOnlyWithCodes` | unit test `worker_answers_only_with_codes` (archive.rs) |
| `TestEveryCompressionUnpacks` | `child::every_compression_unpacks` |
| `TestCancelledUnpackStops` | `child::cancelled_unpack_stops` |
| `FuzzCleanName`, `FuzzListFile` | `archive::fuzz_clean_name`, `archive::fuzz_list_file` (seeded loops, not `cargo fuzz`) |
| `TestDjvuDrawsAFewAtATime` | `djvu::djvu_draws_a_few_at_a_time` |
| `TestDjvuPageCountIsAskedOnce` | `djvu::djvu_page_count_is_asked_once` |
| `TestDjvuToolIsLookedForOnce` | `djvu::djvu_tool_is_looked_for_once` |
| `TestNaturalOrder` | `comic::natural_order` |
| `TestALargeComicStillOpens` | `comic::a_large_comic_still_opens` |

New tests: ZIP read in place with few reads and with short reads, page content types, the page
answer cap, unpacking from every fixture (RAR, solid RAR, split RAR, 7z solid and not, tar.bz2),
cache trimming, spooling, killing a child that is slow or cancelled, DjVu encode, and one test
that draws a real page with `cjb2`/`ddjvu` and skips with a message when they aren't on `PATH`.

## Not ported, and why

- **Comic name parsing** (`parseComicName`, `TestParseComicName`): done by the server's Rust scan.
- **`TestDiscoverBooksGroupsFormats`, `BookEPUB`, `maxConvertedCache`, PDF metadata, ComicInfo.xml
  and EPUB code**: books and EPUB conversion, not comic reading.
- **`BenchmarkHasDjVu`**: no benchmark harness yet.
- **`TestSmallFilesTakeLittleMemory`'s allocation measurement**: counting allocations needs a
  global allocator with `unsafe`, which the crate forbids. The test checks that small files of
  every compression read back whole; the decoders are given the limits above and the child has
  its own address-space limit.
- **Converting pages a browser can't show** (JPEG XL, TIFF, HEIC): Go asked FFmpeg for a JPEG.
  Such pages are still listed (page numbers stay the same as before) but `read_page` answers
  `Error::Picture` (code `picture`) for them. Decoding them would need a picture decoder and
  encoder in the module; none was added.
- **DjVu to JPEG through TIFF**: Go asked `ddjvu` for TIFF and FFmpeg for the JPEG. Here `ddjvu`
  prints PNM (`-format=pnm`, which it always supports) and `jpeg-encoder` (pure Rust) makes the
  JPEG at quality 90, at the size `ddjvu` was asked for (`2000x2800`, so no resize is needed).
- **ZIP methods other than stored and deflate** (Go also registered bzip2 and zstd for ZIP):
  `Error::Method`. Comics don't use them; the `zip` crate is built with deflate only.
- **Passworded content on Windows/macOS job limits**: the Windows worker has no memory cap
  (`win32job` has no process-memory limit); it is killed with its job and runs at lower priority.
  macOS has no address-space limit either (`RLIMIT_AS` is Linux here).
- **Go's progress lines from the worker**: not used by the comic path.
- **The global lists and the global unpack lock**: the page-list cache is `ListCache`, owned by
  the caller; the one-at-a-time unpack lock is a `static Mutex` in unpacked.rs.
- **`os.Root`**: Go wrote through a root handle. Here `Out` names are refused unless they are
  plain relative paths (`Unsafe` otherwise) and files are made with `create_new`.

## Improvements over Go

- Unpacked files are written as `name.part`, synced, then renamed, so a killed unpack can't leave a
  half file that looks whole.
- The cache folder key is whatever the caller passes (`key`) rather than a path, size and
  modification time read from the disk, because the module doesn't have the book as a local file.
