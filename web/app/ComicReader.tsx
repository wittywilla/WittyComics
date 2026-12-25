// SPDX-License-Identifier: AGPL-3.0-or-later
//
// WittyComics - Comics and manga: pages, spreads, vertical strips, either reading direction.
// Copyright (C) 2026 WittyWilla and contributors
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU Affero General Public License as published
// by the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the
// GNU Affero General Public License for more details.
//
// You should have received a copy of the GNU Affero General Public License
// along with this program. If not, see <https://www.gnu.org/licenses/>.

import { memo, useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { Field, IconBack, IconBookmark, IconNext, IconNotes, IconPrev, IconSettings, NotesFiles, Range, remoteKey, Sheet, useAnnotations, useHost } from '@wittywilla/wittyink'
import './comics.css'
import { Bookmarks } from './Bookmarks'
import type { Finishing } from './place'
import { initialPrefs, type Prefs } from './prefs'
import { onRemote } from './remote'
import { groupOf, guessRatio, keepsPicture, moveGroups, readAhead, spreads, type Aspects } from './layout'
import { stripMove } from './stripKeys'

// Comics and manga page by page: one page, a two-page spread or a vertical
// strip; left-to-right or right-to-left; fit to height or width.

// The reader host of this module: the SDK's and WittyInk's, with what a comic needs (own.js).
type Choices = { get(key: string): unknown; save(key: string, prefs: Prefs): Promise<unknown> }
type ComicHost = ReturnType<typeof useHost> & Finishing & {
  comic: { pages: number; pageUrl(n: number): string | Promise<string> }
  choices?: Choices
  personSettings?: Record<string, unknown>
}

const onTv = () => document.documentElement.classList.contains('tv-mode')
const smooth = (): ScrollBehavior => (matchMedia('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth')

/** A page's address, when the host has made it: it answers once, and again when asked to try again. */
function usePageUrl(host: ComicHost, n: number, tries: number, eager = true): string | null {
  const [url, setUrl] = useState<string | null>(null)
  useEffect(() => {
    let live = true
    setUrl(null)
    if (eager) Promise.resolve(host.comic.pageUrl(n)).then((u) => live && setUrl(u), () => live && setUrl(''))
    return () => { live = false }
  }, [host, n, tries, eager])
  return url
}

/** What the reader has learned of the pages' shapes (width over height), and a way to learn it before a page is shown. */
function useAspects(host: ComicHost) {
  const map = useRef(new Map<number, number>())
  const [version, setVersion] = useState(0)
  const note = useCallback((n: number, img: HTMLImageElement) => {
    if (!img.naturalWidth || !img.naturalHeight) return
    const a = img.naturalWidth / img.naturalHeight
    if (map.current.get(n) !== a) { map.current.set(n, a); setVersion((v) => v + 1) }
  }, [])
  /** Fetches and decodes a page so it is ready when turned to, and notes its shape. Failures are shown when the page is wanted. */
  const measure = useCallback(async (n: number) => {
    if (map.current.has(n)) return
    try {
      const im = new Image()
      im.src = await host.comic.pageUrl(n)
      await im.decode()
      note(n, im)
    } catch { /* the page says so itself when it is shown */ }
  }, [host, note])
  return { map: map.current as Aspects, version, note, measure }
}

type SlotProps = { host: ComicHost; n: number; tries: number; near: boolean; far: boolean; ratio: number; alt: string; onBroken: (n: number) => void; onShape: (n: number, img: HTMLImageElement) => void }

/** One page of the strip. It holds its place by its shape (so the pages below don't jump), asks for its picture when it is near the screen, and lets go of it when it is far. */
const Slot = memo(function Slot({ host, n, tries, near, far, ratio, alt, onBroken, onShape }: SlotProps) {
  const box = useRef<HTMLDivElement>(null)
  const [seen, setSeen] = useState(near)
  useEffect(() => {
    const el = box.current
    if (seen || !el || typeof IntersectionObserver === 'undefined') { setSeen(true); return }
    const o = new IntersectionObserver((e) => { if (e.some((x) => x.isIntersecting)) { setSeen(true); o.disconnect() } }, { rootMargin: '1500px 0px' })
    o.observe(el)
    return () => o.disconnect()
  }, [seen])
  const url = usePageUrl(host, n, tries, seen && !far)
  useEffect(() => { if (url === '') onBroken(n) }, [url, n, onBroken])
  return (
    <div ref={box} className={'comic-slot' + (url ? ' has' : '')} style={{ aspectRatio: String(ratio) }}>
      {url ? <img src={url} alt={alt} decoding="async" onLoad={(e) => { e.currentTarget.parentElement?.classList.add('ready'); onShape(n, e.currentTarget) }} onError={() => onBroken(n)} /> : null}
    </div>
  )
})

/** The pages around the one shown, as small pictures to go to. */
function Filmstrip({ host, page, pages, rtl, tries, onPick }: { host: ComicHost; page: number; pages: number; rtl: boolean; tries: number; onPick: (n: number) => void }) {
  const items: number[] = []
  for (let n = Math.max(0, page - 10); n <= Math.min(pages - 1, page + 10); n++) items.push(n)
  if (rtl) items.reverse()
  const here = useRef<HTMLButtonElement>(null)
  useEffect(() => { here.current?.scrollIntoView({ inline: 'center', block: 'nearest', behavior: smooth() }) }, [page])
  return (
    <div className="comic-thumbs" role="group" aria-label="Pages" onKeyDown={moveFocus}>
      {items.map((n) => <Thumb key={n} host={host} n={n} tries={tries} on={n === page} onPick={onPick} innerRef={n === page ? here : undefined} />)}
    </div>
  )
}

function Thumb({ host, n, tries, on, onPick, innerRef }: { host: ComicHost; n: number; tries: number; on: boolean; onPick: (n: number) => void; innerRef?: React.Ref<HTMLButtonElement> }) {
  const url = usePageUrl(host, n, tries)
  return (
    <button ref={innerRef} type="button" className={'thumb' + (on ? ' on' : '')} aria-label={`Go to page ${n + 1}`} aria-current={on ? 'page' : undefined} onClick={() => onPick(n)}>
      {url ? <img src={url} alt="" loading="lazy" decoding="async" draggable={false} /> : null}
      <span>{n + 1}</span>
    </button>
  )
}

/** Left and right move between the buttons of a bar, as a remote's arrows do. */
function moveFocus(e: React.KeyboardEvent<HTMLElement>) {
  if ((e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') || !(e.target instanceof HTMLButtonElement)) return
  const all = Array.from(e.currentTarget.querySelectorAll<HTMLButtonElement>('button:not([disabled])'))
  const i = all.indexOf(e.target)
  const to = all[i + (e.key === 'ArrowRight' ? 1 : -1)]
  if (to) { e.preventDefault(); e.stopPropagation(); to.focus() }
}

/** One page of a single page or spread. */
function Sheetpage({ host, n, tries, alt, onBroken, onShape }: { host: ComicHost; n: number; tries: number; alt: string; onBroken: (n: number) => void; onShape: (n: number, img: HTMLImageElement) => void }) {
  const url = usePageUrl(host, n, tries)
  useEffect(() => { if (url === '') onBroken(n) }, [url, n, onBroken])
  return url ? <img src={url} alt={alt} draggable={false} onLoad={(e) => { e.currentTarget.classList.add('ready'); onShape(n, e.currentTarget) }} onError={(e) => { e.currentTarget.classList.add('ready'); onBroken(n) }} /> : null
}

export default function ComicReader() {
  const host = useHost() as ComicHost
  const pages = host.comic?.pages || 0
  const close = host.close
  const [p, setP] = useState<Prefs>(() => initialPrefs(host.choices?.get(host.key), host.reading || '', host.personSettings))
  const [page, setPage] = useState(Math.min(Math.floor(host.start), Math.max(0, pages - 1)))
  const [bar, setBar] = useState(true)
  const [panel, setPanel] = useState<null | 'settings' | 'marks'>(null)
  const settings = panel === 'settings'
  const A = useAnnotations()
  const marks = A.anns.filter((a) => a.kind === 'bookmark')
  const barTimer = useRef<any>(null)
  const poke = useCallback(() => { setBar(true); clearTimeout(barTimer.current); barTimer.current = setTimeout(() => setBar(false), 3000) }, [])
  useEffect(() => { poke(); return () => clearTimeout(barTimer.current) }, [poke])
  // Spreads: the cover alone, a page wider than tall alone, the others in twos. A page reached any other way (the
  // slider, End, a place kept from single pages) opens the spread it belongs to.
  const aspects = useAspects(host)
  const groups = useMemo(() => (p.mode === 'double' ? spreads(pages, aspects.map) : Array.from({ length: pages }, (_, n) => [n])), [p.mode, pages, aspects.version]) // eslint-disable-line react-hooks/exhaustive-deps
  const groupsNow = useRef(groups)
  groupsNow.current = groups
  const shownNow = groups[groupOf(groups, page)] ?? [page]
  const first = shownNow[0]
  // Before a spread is shown the shape of both its pages is known, so a wide page never starts as half of a pair.
  const [settled, setSettled] = useState(-1)
  useEffect(() => {
    if (p.mode !== 'double') return
    let live = true
    const gate = Promise.race([Promise.all([aspects.measure(page), aspects.measure(page + 1)]), new Promise((r) => setTimeout(r, 1500))])
    void gate.then(() => live && setSettled(page))
    return () => { live = false }
  }, [page, p.mode, aspects.measure]) // eslint-disable-line react-hooks/exhaustive-deps
  const root = useRef<HTMLDivElement>(null)
  useEffect(() => { root.current?.focus({ preventScroll: true }) }, [])
  const [thumbs, setThumbs] = useState(false)
  // A page that can't be shown goes to the host's log, once per page.
  const reported = useRef(new Set<number>())
  const [failed, setFailed] = useState<ReadonlySet<number>>(new Set())
  const [tries, setTries] = useState(0)
  const broken = useCallback((n: number) => {
    setFailed((f) => (f.has(n) ? f : new Set(f).add(n)))
    if (!reported.current.has(n)) { reported.current.add(n); host.report?.('warn', 'a comic page could not be shown', { page: String(n + 1) }) }
  }, [host])
  const retry = (e: React.MouseEvent) => { e.stopPropagation(); setFailed(new Set()); setTries((t) => t + 1) }
  const missing = (n: number) => (
    <div key={`missing-${n}`} className="comic-missing" role="img" aria-label={`Page ${n + 1} can't be shown`}>
      <b>Page {n + 1} can't be shown</b>
      <span>This page couldn't be read, or it is a picture of a kind that can't be shown here.</span>
      <button type="button" className="btn sm" onClick={retry}>Try again</button>
    </div>
  )
  const setPrefs = (v: Partial<Prefs>) => { const n = { ...p, ...v }; setP(n); void host.choices?.save(host.key, n) }
  const go = useCallback((d: number) => setPage((x) => moveGroups(groupsNow.current, x, d)), [])
  const saved = useRef(-1)
  const save = (n: number) => { if (n !== saved.current) { saved.current = n; host.saveProgress(n, pages) } }
  const last = shownNow[shownNow.length - 1] >= pages - 1
  useEffect(() => { if (p.mode !== 'strip') { save(first); host.finished?.(last) } }, [first, last, p.mode]) // eslint-disable-line react-hooks/exhaustive-deps
  // A bookmark is of the page on show; in a spread, of either.
  const here = p.mode === 'strip' ? [page] : shownNow
  const marked = marks.filter((a) => here.includes(a.chapter))
  const toggleMark = useRef(() => {})
  toggleMark.current = () => {
    if (marked.length) { for (const a of marked) void A.remove(a); host.toast('Bookmark removed') }
    else void A.add({ kind: 'bookmark', chapter: here[0], pos: here[0], quote: '', color: '' }).then((a) => a && host.toast('Bookmarked'))
  }
  const strip = useRef<HTMLDivElement | null>(null)
  // Read ahead: the next pages and the one before are fetched and decoded one after the other, so they are ready when
  // turned to (and their shapes are known for the spreads).
  useEffect(() => {
    if (p.mode === 'strip') return
    let live = true
    void (async () => { for (const n of readAhead(groupsNow.current, page)) { if (!live) return; await aspects.measure(n) } })()
    return () => { live = false }
  }, [page, p.mode, aspects.measure]) // eslint-disable-line react-hooks/exhaustive-deps
  // Keys: arrows follow the reading direction; space and PageDown go on.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const t = e.target as HTMLElement | null
      const inControl = !!t?.closest?.('.reader-bar, .reader-foot, .comic-thumbs, [role="dialog"], input, select, textarea')
      const fwd = p.dir === 'rtl' ? 'ArrowLeft' : 'ArrowRight', back = p.dir === 'rtl' ? 'ArrowRight' : 'ArrowLeft'
      if (['Escape', 'GoBack', 'BrowserBack', 'Back', 'XF86Back'].includes(e.key)) { e.preventDefault(); if (panel) setPanel(null); else close() }
      else if (panel || e.ctrlKey || e.metaKey || e.altKey) return
      else if (document.documentElement.classList.contains('tv-mode') && !t?.closest?.('.comic-thumbs')
        && remoteKey(e, poke, () => (p.mode === 'strip' ? strip.current : root.current)?.focus({ preventScroll: true }), p.mode === 'strip')) e.preventDefault()
      else if (e.key === 'b') { e.preventDefault(); toggleMark.current() }
      else if (inControl) {
        // In the bars the arrows move between the buttons; down goes back to the page.
        if (e.key === 'ArrowDown' && !(t instanceof HTMLInputElement) && !t?.closest('.comic-thumbs')) { e.preventDefault(); (p.mode === 'strip' ? strip.current : root.current)?.focus({ preventScroll: true }) }
        return
      }
      else if (e.key === 'ArrowUp' && p.mode !== 'strip') { e.preventDefault(); setBar(true); setTimeout(() => document.querySelector<HTMLElement>('.reader-bar button')?.focus(), 0) }
      else if (p.mode === 'strip') {
        const by = stripMove(e.key, window.innerHeight), el = strip.current
        if (by === null || !el) return
        e.preventDefault()
        // From where a smooth scroll still on its way is heading: a new one replaces it, so
        // presses in quick succession (a held remote button) would otherwise lose distance.
        // End: to the last page itself, as the pages above it may still be loading and growing.
        if (by === Infinity) { el.lastElementChild?.scrollIntoView({ block: 'end', behavior: smooth() }); aim.current = { top: 0, at: 0 }; return }
        const from = Date.now() - aim.current.at < 500 ? aim.current.top : el.scrollTop
        const top = Math.max(0, Math.min(el.scrollHeight - el.clientHeight, by === -Infinity ? 0 : from + by))
        aim.current = { top, at: Date.now() }
        el.scrollTo({ top, behavior: smooth() })
      }
      else if (e.key === fwd || e.key === ' ' || e.key === 'PageDown' || e.key === 'ChannelDown') { e.preventDefault(); go(1) }
      else if (e.key === back || e.key === 'PageUp' || e.key === 'ChannelUp') { e.preventDefault(); go(-1) }
      else if (e.key === 'Home') setPage(0)
      else if (e.key === 'End') setPage(groupsNow.current[groupsNow.current.length - 1]?.[0] ?? 0)
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [p, go, close, pages, panel])
  // A remote's next is the next page in either reading direction; at either end it is left to the app.
  useEffect(() => onRemote((turn) => {
    if (turn === 'stop') { close(); return true }
    const d = turn === 'next' ? 1 : -1
    if (p.mode === 'strip') {
      const el = strip.current
      if (!el || (d > 0 ? el.scrollTop + el.clientHeight >= el.scrollHeight - 4 : el.scrollTop <= 0)) return false
      el.scrollBy({ top: d * el.clientHeight * 0.9, behavior: smooth() })
      return true
    }
    const at = groupOf(groupsNow.current, page) + d
    if (at < 0 || at >= groupsNow.current.length) return false
    go(d)
    return true
  }), [p.mode, page, go, close])
  // Tap zones: the outer thirds turn the page, the middle shows the bar.
  const tap = (e: React.MouseEvent) => {
    const x = e.clientX / window.innerWidth
    if (x > 0.33 && x < 0.67) { setBar((b) => !b); return }
    go(x >= 0.67 !== (p.dir === 'rtl') ? 1 : -1)
  }
  // Swipes on touch screens.
  const touch = useRef<number | null>(null)
  const aim = useRef({ top: 0, at: 0 }) // where the last key sent the strip, and when
  // At most once a frame: a scroll sends dozens of events a second, and each look at where the
  // pages are makes the browser lay the strip out, which a slow device feels on a long comic.
  const frame = useRef(0)
  useEffect(() => () => cancelAnimationFrame(frame.current), [])
  const onStripScroll = () => {
    if (frame.current) return
    frame.current = requestAnimationFrame(() => {
      frame.current = 0
      const pagesEls = Array.from(strip.current?.children || [])
      const i = pagesEls.findIndex((el) => el.getBoundingClientRect().bottom > window.innerHeight / 2)
      const el = strip.current
      if (i >= 0) { save(i); setPage(i) }
      if (el) host.finished?.(el.scrollTop + el.clientHeight >= el.scrollHeight - 4)
    })
  }
  // The strip takes the keys and the remote's arrows as soon as it shows.
  useEffect(() => { if (p.mode === 'strip') { strip.current?.children[page]?.scrollIntoView(); strip.current?.focus({ preventScroll: true }) } }, [p.mode]) // eslint-disable-line react-hooks/exhaustive-deps
  const shown = [...shownNow]
  if (p.dir === 'rtl') shown.reverse()
  const guess = guessRatio(aspects.map)
  const waiting = p.mode === 'double' && settled !== page
  return (
    <div className={'reader comic fit-' + p.fit} ref={root} tabIndex={-1} onMouseMove={poke}>
      <div className="sr-only" role="status" aria-live="polite">{p.mode === 'strip' ? '' : `Page ${first + 1} of ${pages}`}</div>
      {p.mode === 'strip' ? (
        <div className="comic-strip" ref={strip} tabIndex={0} aria-label={`${host.book.title}, ${pages} pages`} onScroll={onStripScroll} onClick={() => setBar((b) => !b)}>
          {Array.from({ length: pages }, (_, n) => (failed.has(n) ? missing(n)
            : <Slot key={`${n}-${tries}`} host={host} n={n} tries={tries} near={Math.abs(n - page) < 3} far={!keepsPicture(n, page)} ratio={aspects.map.get(n) ?? guess} alt={`Page ${n + 1}`} onBroken={broken} onShape={aspects.note} />))}
        </div>
      ) : (
        <div className="comic-stage" onClick={tap} onTouchStart={(e) => { touch.current = e.touches[0].clientX }}
          onTouchEnd={(e) => {
            if (touch.current === null) return
            const dx = e.changedTouches[0].clientX - touch.current
            touch.current = null
            if (Math.abs(dx) > 50) go(dx < 0 !== (p.dir === 'rtl') ? 1 : -1)
          }}>
          {!waiting && shown.map((n) => (failed.has(n) ? missing(n)
            : <Sheetpage key={`${n}-${tries}`} host={host} n={n} tries={tries} alt={`Page ${n + 1} of ${pages}`} onBroken={broken} onShape={aspects.note} />))}
        </div>
      )}
      <div className={'reader-bar' + (bar || panel ? '' : ' hidden')} onClick={(e) => e.stopPropagation()} onKeyDown={moveFocus}>
        <button className="ibtn" onClick={close} aria-label="Close the book" title={onTv() ? 'Close' : 'Close (Esc)'}><IconBack /></button>
        <div className="rd-titles"><b>{host.book.title}</b><span>{p.mode === 'strip' ? `${pages} pages` : `Page ${first + 1} of ${pages}`}</span></div>
        <button className={'ibtn' + (marked.length ? ' on' : '')} onClick={() => toggleMark.current()} aria-pressed={marked.length > 0} aria-label="Bookmark this page" title="Bookmark (b)"><IconBookmark on={marked.length > 0} /></button>
        <button className={'ibtn' + (panel === 'marks' ? ' on' : '')} onClick={() => setPanel(panel === 'marks' ? null : 'marks')} aria-label="Bookmarks and notes" title="Bookmarks and notes"><IconNotes /></button>
        <button className={'ibtn' + (settings ? ' on' : '')} onClick={() => setPanel(settings ? null : 'settings')} aria-label="Reading settings" title="Reading settings"><IconSettings /></button>
      </div>
      {p.mode !== 'strip' && (
        <div className={'reader-foot' + (bar || panel ? '' : ' hidden')} onClick={(e) => e.stopPropagation()} onKeyDown={moveFocus}>
          <button className="ibtn" onClick={() => go(p.dir === 'rtl' ? 1 : -1)} aria-label={p.dir === 'rtl' ? 'Next page' : 'Previous page'}><IconPrev /></button>
          <Range min={0} max={Math.max(0, pages - 1)} value={first} label="Page" valueText={`Page ${first + 1} of ${pages}`} dir={p.dir} onChange={setPage} />
          <button className="ibtn" onClick={() => go(p.dir === 'rtl' ? -1 : 1)} aria-label={p.dir === 'rtl' ? 'Previous page' : 'Next page'}><IconNext /></button>
          <div className="rd-foot-info"><b>{shown.length > 1 ? `${Math.min(...shown) + 1}–${Math.max(...shown) + 1}` : first + 1}</b><span>of {pages}</span>
            <button type="button" className={'btn sm' + (thumbs ? ' on' : '')} aria-pressed={thumbs} onClick={() => setThumbs((t) => !t)}>Pages</button>
          </div>
        </div>
      )}
      {p.mode !== 'strip' && thumbs && (bar || panel) && (
        <div className="comic-thumbs-bar" onClick={(e) => e.stopPropagation()}>
          <Filmstrip host={host} page={first} pages={pages} rtl={p.dir === 'rtl'} tries={tries} onPick={(n) => { setPage(n); root.current?.focus({ preventScroll: true }) }} />
        </div>
      )}
      {marked.length > 0 && <div className="rd-ribbon" aria-label="This page is bookmarked" />}
      {panel === 'marks' && (
        <Sheet title="Bookmarks" onClose={() => setPanel(null)}>
          <Bookmarks anns={marks} remove={(a) => void A.remove(a)} note={(a, note) => void A.update(a, { note })}
            open={(n) => { setPanel(null); setPage(n); if (p.mode === 'strip') strip.current?.children[n]?.scrollIntoView(); else root.current?.focus({ preventScroll: true }) }} />
          <NotesFiles it={host.book} anns={marks} labels={{}} heading={(n) => `Page ${n + 1}`} reload={A.reload} />
        </Sheet>
      )}
      {settings && (
        <Sheet title="Reading" onClose={() => setPanel(null)}>
          <div className="ep-display">
            <Field label="Layout">
              <div className="seg">{([['single', 'Page'], ['double', 'Spread'], ['strip', 'Scroll']] as const).map(([v, l]) => <button key={v} className={p.mode === v ? 'active' : ''} aria-pressed={p.mode === v} onClick={() => setPrefs({ mode: v })}>{l}</button>)}</div>
            </Field>
            <Field label="Reading direction">
              <div className="seg">{([['ltr', 'Left to right'], ['rtl', 'Right to left (manga)']] as const).map(([v, l]) => <button key={v} className={p.dir === v ? 'active' : ''} aria-pressed={p.dir === v} onClick={() => setPrefs({ dir: v })}>{l}</button>)}</div>
            </Field>
            {p.mode !== 'strip' && (
              <Field label="Fit">
                <div className="seg">{([['height', 'Fit height'], ['width', 'Fit width']] as const).map(([v, l]) => <button key={v} className={p.fit === v ? 'active' : ''} aria-pressed={p.fit === v} onClick={() => setPrefs({ fit: v })}>{l}</button>)}</div>
              </Field>
            )}
            <p className="muted small">{onTv()
              ? 'The arrows turn pages, following the reading direction. Back closes the book.'
              : 'Tap the sides of the page or swipe to turn pages; tap the middle to show or hide the bars. Arrow keys follow the reading direction.'}</p>
          </div>
        </Sheet>
      )}
    </div>
  )
}
