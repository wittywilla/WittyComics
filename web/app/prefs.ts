// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What a comic opens with: its own choices first, then the person's settings (settings.json) for a comic
// never opened here, then what the comic says about itself (`reading`).

export type Prefs = { mode: 'single' | 'double' | 'strip'; dir: 'ltr' | 'rtl'; fit: 'height' | 'width' }
export const DEF: Prefs = { mode: 'single', dir: 'ltr', fit: 'height' }
export const MODES = ['single', 'double', 'strip'] as const
export const DIRS = ['ltr', 'rtl'] as const
export const FITS = ['height', 'width'] as const

/** One of the allowed choices, or the fallback. */
export function pick<T extends string>(v: unknown, allowed: readonly T[], fallback: T): T {
  return typeof v === 'string' && (allowed as readonly string[]).includes(v) ? (v as T) : fallback
}

/**
 * @param own what the person chose for this comic, if they did (anything: it came from storage)
 * @param reading what the comic says: `ltr`, `rtl` or `webtoon`, or nothing
 * @param settings the person's settings.json values: layout, direction, fit
 */
export function initialPrefs(own: unknown, reading: string, settings?: Record<string, unknown>): Prefs {
  if (own && typeof own === 'object') {
    const o = own as Record<string, unknown>
    return { mode: pick(o.mode, MODES, DEF.mode), dir: pick(o.dir, DIRS, DEF.dir), fit: pick(o.fit, FITS, DEF.fit) }
  }
  const says: Prefs = { ...DEF, dir: reading === 'rtl' ? 'rtl' : 'ltr', mode: reading === 'webtoon' ? 'strip' : 'single' }
  if (!settings) return says
  return {
    mode: reading === 'webtoon' ? 'strip' : pick(settings.layout, MODES, says.mode),
    dir: reading === 'rtl' || reading === 'ltr' ? says.dir : pick(settings.direction, DIRS, says.dir),
    fit: pick(settings.fit, FITS, says.fit),
  }
}

export type Failure = { message: string; code?: string; status?: number; fix?: string }

/** The words for a comic that can't be opened: a title and what to do. */
export function failureText(f: Failure | undefined, format = ''): { title: string; body: string } {
  switch (f?.code) {
    case 'needsdjvu':
      return { title: 'This DjVu book needs DjVuLibre on the server', body: f.fix || 'Ask the server\'s administrator to install DjVuLibre. The book is still in the library and can be downloaded.' }
    case 'WM4015':
    case 'WM4019':
      return { title: 'No reader for this format', body: `WittyComics has no reader for ${format ? `${format.toUpperCase()} files` : 'this kind of file'}. Another reader module may open it; an administrator adds modules in Settings.` }
    case 'encrypted':
      return { title: 'This comic can\'t be opened', body: 'It is locked with a password.' }
    case 'damaged':
      return { title: 'This comic can\'t be opened', body: 'The file may be damaged.' }
    case 'empty':
      break
    default:
      if (!f) break
      return { title: 'This comic can\'t be opened right now', body: f.status === 404 ? 'It was removed from the library, or this profile may not open it.' : 'The server couldn\'t take it apart. Try again in a moment.' }
  }
  return { title: 'This comic has no pages that can be shown', body: 'The file may be damaged, or hold no pictures the server can read.' }
}
