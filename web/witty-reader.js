// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// The reader kit for WittyComics: what WittyInk's ReaderHost is, built from the view bridge (witty.js). It is
// the SDK's sdk/ts/reader.js (module API 7) with these changes:
//
//  - a comic is every format this module claims (cbz, cbr, cb7, cbt, djvu), not only cbz;
//  - annotations and the reader settings are this module's own routes (api.json: listAnnotations,
//    addAnnotation, updateAnnotation, deleteAnnotation, getReaderSettings, putReaderSettings), called with
//    `witty.call`, since the host keeps neither for a module that has its own;
//  - `settings.get('wittycomics')` answers the person's settings.json values (layout, direction, fit),
//    `settings.save` keeps them with `witty.settings.save`;
//  - `choices` is new: what a person chose for one comic (layout, direction, fit), kept with the module,
//    for at most CHOICES_MAX comics (the oldest are let go), within the 16 KB a settings document may be;
//  - there is no epub, pdf or dictionary: comics have none.
//
// Use:  const host = await readerHost(await connect())

/** @typedef {import('./witty.js').Witty} Witty */

/** The formats of this module: the view is opened for these, and `host.comic` is there for each. */
export const COMIC_FORMATS = ['cbz', 'cbr', 'cb7', 'cbt', 'djvu']
/** How long the kit keeps an address: less than the 10 minutes it lasts. */
const KEEP = 8 * 60 * 1000
/** How many comics' own choices are kept. Each is about 90 bytes written out. */
export const CHOICES_MAX = 150
const SETTINGS_MAX = 16 * 1024

/**
 * What a person chose for each comic, as one document that goes with the person's reader settings.
 * `get(key)` answers at once; `save(key, prefs)` keeps one comic's, in order, and drops the least recently
 * saved when there are more than CHOICES_MAX or the document would be more than 16 KB.
 * @param {Record<string, unknown>} values what getReaderSettings answered
 * @param {(values: Record<string, unknown>) => Promise<unknown>} put
 * @param {() => number} now
 */
export function choicesOf(values, put, now = Date.now) {
  const raw = values.books && typeof values.books === 'object' && !Array.isArray(values.books) ? values.books : {}
  /** @type {Map<string, Record<string, unknown>>} */
  const books = new Map(Object.entries(raw).map(([k, v]) => [k, v]))
  let saving = Promise.resolve()
  return {
    get: (/** @type {string} */ key) => {
      const c = books.get(key)
      if (!c) return undefined
      const { at, ...prefs } = c
      return prefs
    },
    /** @param {string} key @param {Record<string, unknown>} prefs */
    save(key, prefs) {
      books.delete(key)
      books.set(key, { ...prefs, at: now() })
      // The least recently saved first.
      const order = () => [...books].sort((a, b) => Number(a[1].at ?? 0) - Number(b[1].at ?? 0))
      const doc = () => ({ ...values, books: Object.fromEntries(books) })
      for (const [k] of order()) {
        if (books.size <= CHOICES_MAX && new TextEncoder().encode(JSON.stringify(doc())).length <= SETTINGS_MAX) break
        if (k !== key) books.delete(k)
      }
      const all = doc()
      saving = saving.then(() => put(all)).then(() => {}, () => {})
      return saving
    },
  }
}

/**
 * Builds the reader host of the book this view was opened for. It fails when the view wasn't opened for a book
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
  const item = p.item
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
  let settings = {}
  try {
    settings = (await witty.settings.get()).values ?? {}
  } catch {
    // Nothing is saved, or the host can't say: the reader starts with its own defaults.
  }
  /** @type {Record<string, unknown>} */
  let reader = {}
  try {
    reader = (await witty.call('getReaderSettings')).values ?? {}
  } catch {
    // The same.
  }

  /** The host's reader log line. */
  const report = (/** @type {'error' | 'warn'} */ level, /** @type {string} */ message, /** @type {{ stack?: string, page?: string }} */ detail) => void quiet(r.report(level, message, detail))
  let pages = 0
  let failure
  try {
    pages = (await r.info()).pages ?? 0
  } catch (e) {
    // A comic that can't be opened (DjVu without its tools, a damaged file): the reader says so.
    failure = e
  }
  return {
    key: p.key,
    book: p.book,
    format: p.format,
    ...(p.reading !== undefined && { reading: p.reading }),
    start: p.start ?? 0,
    saveProgress: (/** @type {number} */ position, /** @type {number} */ total) => void quiet(r.progress(position, total)),
    annotations: {
      list: async () => (await witty.call('listAnnotations', { path: { item } })).annotations,
      add: async (/** @type {any} */ a) => {
        // The module makes the id and the time.
        const { id, created, ...fields } = a
        return (await witty.call('addAnnotation', { path: { item }, body: { annotation: { ...fields, kind: fields.kind ?? 'bookmark' } } })).annotation
      },
      update: async (/** @type {any} */ a, /** @type {any} */ patch) => {
        const { id, kind, created, ...fields } = patch
        await witty.call('updateAnnotation', { path: { item, id: a.id }, body: { patch: fields } })
      },
      remove: async (/** @type {any} */ a) => {
        await witty.call('deleteAnnotation', { path: { item, id: a.id } })
      },
    },
    toast: (/** @type {string} */ message) => void quiet(witty.notify(message)),
    close: () => void quiet(witty.close()),
    report,
    comic: { pages, pageUrl },
    ...(failure && { failure: { message: failure.message, code: failure.problem?.code, status: failure.problem?.status, fix: failure.problem?.fix } }),
    settings: {
      get: () => ({ ...settings }),
      save: (/** @type {string} */ _module, /** @type {Record<string, unknown>} */ changes) => {
        settings = { ...settings, ...changes }
        void witty.settings.save(changes).then(() => {}, () => report('warn', 'the reader settings could not be saved'))
      },
    },
    choices: choicesOf(reader, (all) => witty.call('putReaderSettings', { body: { values: all } }), now),
  }
}
