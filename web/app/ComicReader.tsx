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

import { useCallback, useEffect, useRef, useState } from 'react'
import { Field, IconBack, IconNext, IconPrev, IconSettings, Range, Sheet, useHost } from '@wittywilla/wittyink'
import './comics.css'
import { failureText, initialPrefs, type Failure, type Prefs } from './prefs'
import { stripMove } from './stripKeys'

// Comics and manga page by page: one page, a two-page spread or a vertical
// strip; left-to-right or right-to-left; fit to height or width.

// The reader host of this module (web/witty-reader.js): WittyInk's, with what a comic needs.
type Choices = { get(key: string): unknown; save(key: string, prefs: Prefs): Promise<unknown> }
type ComicHost = ReturnType<typeof useHost> & {
  comic: { pages: number; pageUrl(n: number): Promise<string> }
  choices?: Choices
  personSettings?: Record<string, unknown>
  failure?: Failure
}

const onTv = () => document.documentElement.classList.contains('tv-mode')
const smooth = (): ScrollBehavior => (matchMedia('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth')

/** A page's address, when the host has made it: it answers once, and again when asked to try again. */
function usePageUrl(host: ComicHost, n: number, tries: number, eager = true): string | null {
  const [url, setUrl] = useState<string | null>(null)
  useEffect(() => {
    let live = true
    setUrl(null)
    if (eager) host.comic.pageUrl(n).then((u) => live && setUrl(u), () => live && setUrl(''))
    return () => { live = false }
  }, [host, n, tries, eager])
  return url
}

/** One page of the strip: it asks for its address when it is near the screen, and says so when it can't be shown. */
function Slot({ host, n, tries, near, alt, onBroken }: { host: ComicHost; n: number; tries: number; near: boolean; alt: string; onBroken: (n: number) => void }) {
  const box = useRef<HTMLDivElement>(null)
  const [seen, setSeen] = useState(near)
  useEffect(() => {
    const el = box.current
    if (seen || !el || typeof IntersectionObserver === 'undefined') { setSeen(true); return }
    const o = new IntersectionObserver((e) => { if (e.some((x) => x.isIntersecting)) { setSeen(true); o.disconnect() } }, { rootMargin: '1500px 0px' })
    o.observe(el)
    return () => o.disconnect()
  }, [seen])
  const url = usePageUrl(host, n, tries, seen)
  useEffect(() => { if (url === '') onBroken(n) }, [url, n, onBroken])
  return (
    <div ref={box} className="comic-slot">
      {url ? <img src={url} alt={alt} onLoad={(e) => e.currentTarget.parentElement?.classList.add('ready')} onError={() => onBroken(n)} /> : null}
    </div>
  )
}

/** One page of a single page or spread. */
function Sheetpage({ host, n, tries, alt, onBroken }: { host: ComicHost; n: number; tries: number; alt: string; onBroken: (n: number) => void }) {
  const url = usePageUrl(host, n, tries)
  useEffect(() => { if (url === '') onBroken(n) }, [url, n, onBroken])
  return url ? <img src={url} alt={alt} draggable={false} onLoad={(e) => e.currentTarget.classList.add('ready')} onError={(e) => { e.currentTarget.classList.add('ready'); onBroken(n) }} /> : null
}

export default function ComicReader() {
  const host = useHost() as ComicHost
  const pages = host.comic?.pages || 0
  const close = host.close
  const [p, setP] = useState<Prefs>(() => initialPrefs(host.choices?.get(host.key), host.reading || '', host.personSettings))
  const [page, setPage] = useState(Math.min(Math.floor(host.start), Math.max(0, pages - 1)))
  const [bar, setBar] = useState(true)
  const [settings, setSettings] = useState(false)
  const barTimer = useRef<any>(null)
  const poke = useCallback(() => { setBar(true); clearTimeout(barTimer.current); barTimer.current = setTimeout(() => setBar(false), 3000) }, [])
  useEffect(() => { poke(); return () => clearTimeout(barTimer.current) }, [poke])
  // Spreads: the cover alone, then 1-2, 3-4... A page reached any other way (the slider, End, a
  // place kept from single pages) opens the spread it belongs to, so every spread stays paired.
  const first = p.mode === 'double' && page > 0 && page % 2 === 0 ? page - 1 : page
  const step = p.mode === 'double' && first > 0 ? 2 : 1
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
      <span>The server couldn't read this page, or it is a picture of a kind that can't be shown here.</span>
      <button type="button" className="btn sm" onClick={retry}>Try again</button>
    </div>
  )
  const setPrefs = (v: Partial<Prefs>) => { const n = { ...p, ...v }; setP(n); void host.choices?.save(host.key, n) }
  const go = useCallback((d: number) => setPage((x) => Math.max(0, Math.min(pages - 1, (d !== 1 && d !== -1 && x > 0 && x % 2 === 0 ? x - 1 : x) + d))), [pages])
  const saved = useRef(-1)
  const save = (n: number) => { if (n !== saved.current) { saved.current = n; host.saveProgress(n, pages) } }
  useEffect(() => { if (p.mode !== 'strip') save(page) }, [page, p.mode]) // eslint-disable-line react-hooks/exhaustive-deps
  // Read ahead: the next three pages are asked for, and drawn into an image nobody sees, so they are in the cache when turned to.
  useEffect(() => { for (let i = 1; i <= 3; i++) if (page + i < pages) host.comic.pageUrl(page + i).then((u) => { new Image().src = u }, () => {}) }, [page]) // eslint-disable-line react-hooks/exhaustive-deps
  // Keys: arrows follow the reading direction; space and PageDown go on.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const fwd = p.dir === 'rtl' ? 'ArrowLeft' : 'ArrowRight', back = p.dir === 'rtl' ? 'ArrowRight' : 'ArrowLeft'
      if (['Escape', 'GoBack', 'BrowserBack', 'Back', 'XF86Back'].includes(e.key)) { e.preventDefault(); if (settings) setSettings(false); else close() }
      else if (settings) return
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
      else if (e.key === fwd || e.key === ' ' || e.key === 'PageDown' || e.key === 'ChannelDown') { e.preventDefault(); go(step) }
      else if (e.key === back || e.key === 'PageUp' || e.key === 'ChannelUp') { e.preventDefault(); go(-step) }
      else if (e.key === 'Home') setPage(0)
      else if (e.key === 'End') setPage(pages - 1)
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [p, step, go, close, pages, settings])
  // Tap zones: the outer thirds turn the page, the middle shows the bar.
  const tap = (e: React.MouseEvent) => {
    const x = e.clientX / window.innerWidth
    if (x > 0.33 && x < 0.67) { setBar((b) => !b); return }
    go((x >= 0.67 !== (p.dir === 'rtl') ? 1 : -1) * step)
  }
  // Swipes on touch screens.
  const touch = useRef<number | null>(null)
  const strip = useRef<HTMLDivElement | null>(null)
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
      if (i >= 0) { save(i); setPage(i) }
    })
  }
  // The strip takes the keys and the remote's arrows as soon as it shows.
  useEffect(() => { if (p.mode === 'strip') { strip.current?.children[page]?.scrollIntoView(); strip.current?.focus({ preventScroll: true }) } }, [p.mode]) // eslint-disable-line react-hooks/exhaustive-deps
  const why = failureText(host.failure)
  if (pages <= 0) {
    return (
      <div className="reader comic">
        <div className="comic-missing whole" role="alert">
          <b>{why.title}</b>
          <span>{why.body}</span>
          <button type="button" className="btn" onClick={close} autoFocus>Close</button>
        </div>
      </div>
    )
  }
  const shown = p.mode === 'double' && first > 0 ? [first, first + 1].filter((n) => n < pages) : [page]
  if (p.dir === 'rtl') shown.reverse()
  return (
    <div className={'reader comic fit-' + p.fit} onMouseMove={poke}>
      {p.mode === 'strip' ? (
        <div className="comic-strip" ref={strip} tabIndex={0} aria-label={`${host.book.title}, ${pages} pages`} onScroll={onStripScroll} onClick={() => setBar((b) => !b)}>
          {Array.from({ length: pages }, (_, n) => (failed.has(n) ? missing(n)
            : <Slot key={`${n}-${tries}`} host={host} n={n} tries={tries} near={Math.abs(n - page) < 3} alt={`Page ${n + 1}`} onBroken={broken} />))}
        </div>
      ) : (
        <div className="comic-stage" onClick={tap} onTouchStart={(e) => { touch.current = e.touches[0].clientX }}
          onTouchEnd={(e) => {
            if (touch.current === null) return
            const dx = e.changedTouches[0].clientX - touch.current
            touch.current = null
            if (Math.abs(dx) > 50) go((dx < 0 !== (p.dir === 'rtl') ? 1 : -1) * step)
          }}>
          {shown.map((n) => (failed.has(n) ? missing(n)
            : <Sheetpage key={`${n}-${tries}`} host={host} n={n} tries={tries} alt={`Page ${n + 1} of ${pages}`} onBroken={broken} />))}
        </div>
      )}
      <div className={'reader-bar' + (bar || settings ? '' : ' hidden')} onClick={(e) => e.stopPropagation()}>
        <button className="ibtn" onClick={close} aria-label="Close the book" title={onTv() ? 'Close' : 'Close (Esc)'}><IconBack /></button>
        <div className="rd-titles"><b>{host.book.title}</b><span>{p.mode === 'strip' ? `${pages} pages` : `Page ${page + 1} of ${pages}`}</span></div>
        <button className={'ibtn' + (settings ? ' on' : '')} onClick={() => setSettings(!settings)} aria-label="Reading settings" title="Reading settings"><IconSettings /></button>
      </div>
      {p.mode !== 'strip' && (
        <div className={'reader-foot' + (bar || settings ? '' : ' hidden')} onClick={(e) => e.stopPropagation()}>
          <button className="ibtn" onClick={() => go(p.dir === 'rtl' ? step : -step)} aria-label={p.dir === 'rtl' ? 'Next page' : 'Previous page'}><IconPrev /></button>
          <Range min={0} max={Math.max(0, pages - 1)} value={page} label="Page" valueText={`Page ${page + 1} of ${pages}`} dir={p.dir} onChange={setPage} />
          <button className="ibtn" onClick={() => go(p.dir === 'rtl' ? -step : step)} aria-label={p.dir === 'rtl' ? 'Previous page' : 'Next page'}><IconNext /></button>
          <div className="rd-foot-info"><b>{shown.length > 1 ? `${Math.min(...shown) + 1}–${Math.max(...shown) + 1}` : page + 1}</b><span>of {pages}</span></div>
        </div>
      )}
      {settings && (
        <Sheet title="Reading" onClose={() => setSettings(false)}>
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
