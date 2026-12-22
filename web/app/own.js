// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// What WittyComics adds to the reader host of the SDK (web/witty-reader.js) and WittyInk's kit: the person's
// settings.json values, and what they chose for each comic, kept inside the reader settings the kit keeps.

/** The formats of this module: the view is opened for these. */
export const COMIC_FORMATS = ['cbz', 'cbr', 'cb7', 'cbt', 'djvu']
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
 * The person's settings.json values (layout, direction, fit).
 * @param {{ settings: { get(): Promise<{ values?: Record<string, unknown> }> } }} witty
 * @returns {Promise<Record<string, unknown>>}
 */
export async function personSettings(witty) {
  try {
    return (await witty.settings.get()).values ?? {}
  } catch {
    // Nothing is saved, or the host can't say: the reader starts with its own defaults.
    return {}
  }
}
