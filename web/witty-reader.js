// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// The base reader host of WittyComics: the SDK's sdk/ts/reader.js (module API 7), cut down to a comic and made to
// read every format this module claims (cbz, cbr, cb7, cbt, djvu), not only cbz. WittyInk's kit then adds
// annotations, settings and the rest from this module's routes:
//
//   const host = await adaptHost(witty, await readerHost(witty))
//
// What differs from the SDK's: no annotations, settings, epub, pdf or dictionary (the kit has them from the routes);
// `personSettings` is new (the person's settings.json values: layout, direction, fit); a comic that can't be opened
// (DjVu without its tools, a damaged file) still gives a host, with `failure`, so the reader says why.
// `choicesOf` keeps what a person chose for each comic inside the reader settings the kit keeps.

/** @typedef {import('./witty.js').Witty} Witty */

/** The formats of this module: the view is opened for these, and `host.comic` is there for each. */
export const COMIC_FORMATS = ['cbz', 'cbr', 'cb7', 'cbt', 'djvu']
/** How long the kit keeps an address: less than the 10 minutes it lasts. */
const KEEP = 8 * 60 * 1000
/** How many comics' own choices are kept. Each is about 90 bytes written out. */
export const CHOICES_MAX = 150
const SETTINGS_MAX = 16 * 1024

/**
 * What a person chose for each comic: the `books` of the reader settings. `get(key)` answers at once; `save(key, prefs)` keeps
 * one comic's and drops the least recently saved when there are more than CHOICES_MAX or the document would be more than 16 KB.
 * @param {{ get(): Record<string, unknown>, save(values: Record<string, unknown>): void }} settings the kit's reader settings
 * @param {() => number} now
 */
export function choicesOf(settings, now = Date.now) {
  const stored = () => {
    const b = settings.get().books
    return b && typeof b === 'object' && !Array.isArray(b) ? /** @type {Record<string, any>} */ (b) : {}
  }
  return {
    get: (/** @type {string} */ key) => {
      const c = stored()[key]
      if (!c || typeof c !== 'object') return undefined
      const { at, ...prefs } = c
      return prefs
    },
    /** @param {string} key @param {Record<string, unknown>} prefs */
    save(key, prefs) {
      const books = new Map(Object.entries(stored()))
      books.delete(key)
      books.set(key, { ...prefs, at: now() })
      const rest = settings.get()
      const doc = () => ({ values: { ...rest, books: Object.fromEntries(books) } })
      const oldest = () => [...books].filter(([k]) => k !== key).sort((a, b) => Number(a[1].at ?? 0) - Number(b[1].at ?? 0))
      while (books.size > CHOICES_MAX || new TextEncoder().encode(JSON.stringify(doc())).length > SETTINGS_MAX) {
        const o = oldest()[0]
        if (!o) break
        books.delete(o[0])
      }
      settings.save({ books: Object.fromEntries(books) })
    },
  }
}

/**
 * Builds the base reader host of the book this view was opened for. It fails when the view wasn't opened for a book
 * (`witty.params` has no `item`) or for a format this module doesn't read.
 * @param {Witty} witty what `connect()` answered
 * @param {{ now?: () => number }} [env] for tests
 */
export async function readerHost(witty, { now = Date.now } = {}) {
  const p = witty.params
  if (!p || typeof p.item !== 'string' || typeof p.format !== 'string' || !p.book) {
    throw Object.assign(new Error('This view was not opened for a book: the host gives a reader its item, format and book'), { name: 'WittyError' })
  }
  if (!COMIC_FORMATS.includes(p.format)) {
    throw Object.assign(new Error(`WittyComics doesn't read ${p.format} books`), { name: 'WittyError' })
  }
  const r = witty.reader
  const quiet = (/** @type {Promise<unknown>} */ call) => call.then(() => {}, () => {})

  /** Page addresses, each kept until it is about to run out, and asked for once at a time. */
  const have = new Map()
  const pageUrl = (/** @type {number} */ n) => {
    const h = have.get(n)
    if (h && now() - h.at < KEEP) return h.url
    const url = r.page(n).then((a) => a.url)
    have.set(n, { at: now(), url })
    url.catch(() => have.get(n)?.url === url && have.delete(n))
    return url
  }

  /** @type {Record<string, unknown>} */
  let personSettings = {}
  try {
    personSettings = (await witty.settings.get()).values ?? {}
  } catch {
    // Nothing is saved, or the host can't say: the reader starts with its own defaults.
  }

  let pages = 0
  let failure
  try {
    pages = (await r.info()).pages ?? 0
  } catch (e) {
    failure = e
  }
  return {
    key: p.key,
    book: p.book,
    format: p.format,
    ...(p.reading !== undefined && { reading: p.reading }),
    start: p.start ?? 0,
    saveProgress: (/** @type {number} */ position, /** @type {number} */ total) => void quiet(r.progress(position, total)),
    toast: (/** @type {string} */ message) => void quiet(witty.notify(message)),
    close: () => void quiet(witty.close()),
    report: (/** @type {'error' | 'warn'} */ level, /** @type {string} */ message, /** @type {{ stack?: string, page?: string }} */ detail) => void quiet(r.report(level, message, detail)),
    comic: { pages, pageUrl },
    personSettings,
    ...(failure && { failure: { message: failure.message, code: failure.problem?.code, status: failure.problem?.status, fix: failure.problem?.fix } }),
  }
}
