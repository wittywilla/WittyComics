// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Opens WittyComics' reader view in a headless Chrome the way a host does, and uses it as a person would: the
// pages show, the arrows and the slider turn them in the reading direction, the progress is told to the host, a
// page that can't be shown says so, the layouts change and are kept for the comic, a comic that needs DjVuLibre
// says so, and no request is blocked by the view's content rules and no error is on the page. It needs Node 22 or
// later, Chrome and a built module (npm run build), and nothing from npm:
//
//   node scripts/browser.mjs [screenshots-folder]
//
// The host is made up (scripts/browser-host.mjs): a page that puts the view in a sandboxed frame under the content
// rules the SDK gives a reader view (no origin, scripts of its own files only, pictures of this server's
// /api/reader/ only), answers the view bridge, and serves comics of pictures it draws itself. The Rust tests
// prove the module's routes. Chrome gets a new profile that is thrown away, and makes no sound (--mute-audio).
import assert from 'node:assert/strict'
import { spawn } from 'node:child_process'
import { existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { createInterface } from 'node:readline'
import { createServer } from 'node:http'
import { fixtures } from './browser-host.mjs'

const [shots] = process.argv.slice(2)
const module = resolve(dirname(fileURLToPath(import.meta.url)), '..')
const chrome = [
  process.env.CHROME,
  '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
  'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe',
  '/usr/bin/google-chrome',
  '/usr/bin/chromium',
].find((f) => f && existsSync(f))
assert(chrome, 'Chrome is missing. Set CHROME to its program.')

const profile = mkdtempSync(join(tmpdir(), 'witty-studio-'))
const running = []
const start = (file, args) => {
  const p = spawn(file, args, { stdio: ['ignore', 'pipe', 'pipe'] })
  running.push(p)
  return p
}
/** The first line of a stream that matches. The rest is read too, so the program never waits. */
const line = (stream, re) =>
  new Promise((ok, no) => {
    const late = setTimeout(() => no(new Error(`nothing said ${re}`)), 180_000)
    createInterface({ input: stream }).on('line', (l) => {
      const m = re.exec(l)
      if (m) {
        clearTimeout(late)
        ok(m[1])
      }
    })
  })


let server
try {
  server = createServer(fixtures(module)).listen(0, '127.0.0.1')
  await new Promise((ok) => server.on('listening', ok))
  const page = `http://127.0.0.1:${server.address().port}/`
  const browser = start(chrome, ['--headless=new', '--mute-audio', '--no-first-run', '--remote-debugging-port=0', `--user-data-dir=${profile}`, '--window-size=1280,900', 'about:blank'])
  const ws = new WebSocket(await line(browser.stderr, /(ws:\S+)/))
  await new Promise((ok, no) => {
    ws.onopen = ok
    ws.onerror = no
  })

  let last = 0
  const waiting = new Map()
  const bad = []
  const frames = new Map()
  const send = (method, params = {}, sessionId) =>
    new Promise((ok, no) => {
      const id = ++last
      waiting.set(id, (m) => (m.error ? no(new Error(`${method}: ${m.error.message}`)) : ok(m.result)))
      ws.send(JSON.stringify({ id, method, params, sessionId }))
    })
  const ready = (s) =>
    Promise.all([
      send('Runtime.enable', {}, s),
      send('Log.enable', {}, s),
      send('Target.setAutoAttach', { autoAttach: true, waitForDebuggerOnStart: false, flatten: true }, s),
    ])
  ws.onmessage = ({ data }) => {
    const m = JSON.parse(data)
    if (m.id) {
      waiting.get(m.id)(m)
      return
    }
    const p = m.params
    if (m.method === 'Runtime.exceptionThrown') bad.push(p.exceptionDetails.exception?.description ?? p.exceptionDetails.text)
    if (m.method === 'Log.entryAdded' && p.entry.level === 'error') bad.push(`${p.entry.text} ${p.entry.url ?? ''}`)
    if (m.method === 'Runtime.executionContextCreated') frames.set(p.context.auxData.frameId, { session: m.sessionId, context: p.context.id })
    if (m.method === 'Target.attachedToTarget') ready(p.sessionId).catch(() => {}) // it may be gone already
  }
  const { targetInfos } = await send('Target.getTargets')
  const { sessionId } = await send('Target.attachToTarget', { targetId: targetInfos.find((t) => t.type === 'page').targetId, flatten: true })
  await ready(sessionId)

  const run = async (expression, at = { session: sessionId }) => {
    const r = await send('Runtime.evaluate', { expression, contextId: at.context, awaitPromise: true, returnByValue: true }, at.session)
    if (r.exceptionDetails) throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text)
    return r.result.value
  }
  const seen = async () => { let out = ''; for (const [id, at] of frames) out += `[${id === top ? 'page' : 'frame'}] ${(await run('document.body.innerText', at).catch(() => '?')).slice(0, 400)}\n`; return out }
  let top = ''
  const until = async (what, f, ms = 15_000) => {
    const end = Date.now() + ms
    for (;;) {
      const v = await f().catch(() => null)
      if (v) return v
      if (Date.now() > end) throw new Error(`it never came: ${what}\n${bad.join('\n')}\n${await seen().catch(() => '')}`)
      await new Promise((r) => setTimeout(r, 100))
    }
  }
  const shot = async (name) => {
    if (!shots) return
    const { data } = await send('Page.captureScreenshot', {}, sessionId)
    writeFileSync(join(shots, `${name}.png`), Buffer.from(data, 'base64'))
  }

  if (shots) mkdirSync(shots, { recursive: true })
  const frameOf = async () => {
    for (const [id, at] of frames) if (id !== top && (await run('location.protocol', at).catch(() => '')) === 'http:' && (await run('!!document.getElementById("root")', at).catch(() => false))) return at
    return null
  }
  const open = async (view) => {
    await send('Page.navigate', { url: `${page}${view}` }, sessionId)
    top = (await send('Page.getFrameTree', {}, sessionId)).frameTree.frame.id
    return until(`the view ${view} is there`, async () => {
      const at = await frameOf()
      return at && (await run('document.getElementById("root").children.length > 0', at)) ? at : null
    })
  }
  const loaded = (at, sel) => run(`[...document.querySelectorAll(${JSON.stringify(sel)})].some((i) => i.complete && i.naturalWidth > 0)`, at)
  const hostLog = () => run('JSON.stringify(window.__log)')
  const logged = async (re) => re.test(await hostLog())
  const key = (view, k) => run(`window.dispatchEvent(new KeyboardEvent('keydown', { key: ${JSON.stringify(k)}, bubbles: true }))`, view)
  const text = (view) => run('document.body.innerText', view)
  const click = (view, sel) => run(`document.querySelector(${JSON.stringify(sel)}).click()`, view)
  const clickText = (view, sel, label) => run(`[...document.querySelectorAll(${JSON.stringify(sel)})].find((b) => b.textContent.trim() === ${JSON.stringify(label)}).click()`, view)

  // A comic of six pages: the first shows, the view is a frame with no origin that reaches nothing itself, and its page
  // is only what the CSP allows.
  let view = await open('?comic=ok')
  await until('the first page shows', () => loaded(view, '.comic-stage img.ready'))
  assert.equal(await run('origin', view), 'null', 'a view has no origin')
  assert.equal(await run("fetch('/api/call', { method: 'POST' }).then(() => 'let in', () => 'refused')", view), 'refused', 'a view reaches nothing itself')
  bad.length = 0 // refused on purpose
  assert.equal(await run("document.querySelectorAll('style, script:not([src])').length", view), 0, 'no inline script or style is in the page')
  assert.match(await text(view), /Page 1 of 6/)
  assert.match(await run('document.querySelector(".comic-stage img").alt', view), /Page 1 of 6/, 'a page has words for a screen reader')
  assert.equal(await run('getComputedStyle(document.body).backgroundColor', view), 'rgb(16, 18, 22)', 'the colours are the host\'s: --surface')
  await shot('page')
  // The next three pages are asked for ahead (and the one after the three is not).
  await until('the next three pages are asked for ahead', () => logged(/\["page",1\].*\["page",2\].*\["page",3\]/))
  assert.ok(!(await logged(/\["page",4\]/)), 'only three ahead')
  // The bars hide after a few seconds and the tap in the middle brings them back.
  await until('the bars hide', () => run("!!document.querySelector('.reader-bar.hidden')", view), 8000)
  await run("document.querySelector('.comic-stage').dispatchEvent(new MouseEvent('click', { bubbles: true, clientX: window.innerWidth / 2, clientY: 100 }))", view)
  await until('the bars come back', () => run("!document.querySelector('.reader-bar.hidden')", view))

  // Arrows turn the page and the host is told where the person is; the next pages are asked for before they are turned to.
  await key(view, 'ArrowRight')
  await until('page 2 shows', async () => /Page 2 of 6/.test(await text(view)))
  await until('the host is told the place', () => logged(/\["progress",1,6\]/))
  await key(view, 'ArrowLeft')
  await until('page 1 again', async () => /Page 1 of 6/.test(await text(view)))
  await key(view, 'End')
  await until('the last page', async () => /Page 6 of 6/.test(await text(view)))
  await key(view, 'Home')
  await until('the first page', async () => /Page 1 of 6/.test(await text(view)))
  // Tapping the right side turns the page; the slider has all six.
  await run("document.querySelector('.comic-stage').dispatchEvent(new MouseEvent('click', { bubbles: true, clientX: window.innerWidth - 10, clientY: 100 }))", view)
  await until('a tap on the right turns the page', async () => /Page 2 of 6/.test(await text(view)))
  assert.equal(await run("document.querySelector('input[type=range]').max", view), '5')
  // A swipe to the left turns the page forward in a left to right comic, and Space and Page Up turn it too.
  const swipe = (from, to) => run(`(() => { const t = document.querySelector('.comic-stage'); const touch = (x) => new Touch({ identifier: 1, target: t, clientX: x, clientY: 200 }); t.dispatchEvent(new TouchEvent('touchstart', { bubbles: true, touches: [touch(${from})], changedTouches: [touch(${from})] })); t.dispatchEvent(new TouchEvent('touchend', { bubbles: true, touches: [], changedTouches: [touch(${to})] })) })()`, view)
  await swipe(600, 400)
  await until('a swipe to the left turns the page forward', async () => /Page 3 of 6/.test(await text(view)))
  await swipe(400, 600)
  await until('a swipe to the right turns it back', async () => /Page 2 of 6/.test(await text(view)))
  await key(view, ' ')
  await until('space goes on', async () => /Page 3 of 6/.test(await text(view)))
  await key(view, 'PageUp')
  await until('Page Up goes back', async () => /Page 2 of 6/.test(await text(view)))

  // Reading settings: a spread, and what is chosen is kept for this comic with the module.
  await click(view, '[aria-label="Reading settings"]')
  await until('the sheet opens', () => run("!!document.querySelector('.seg')", view))
  await clickText(view, '.seg button', 'Spread')
  await until('the choice is kept for the comic', () => logged(/"putReaderSettings".*"books":\{"key-ok":\{"mode":"double","dir":"ltr","fit":"height"/))
  await key(view, 'Escape')
  await until('the sheet closes', () => run("!document.querySelector('.seg')", view))
  await until('two pages show', async () => (await run("document.querySelectorAll('.comic-stage img').length", view)) === 2)
  // The cover is alone, then the pairs.
  await key(view, 'Home')
  await until('the cover is alone', async () => (await run("document.querySelectorAll('.comic-stage img').length", view)) === 1)
  await key(view, 'ArrowRight')
  await until('then a pair', async () => (await run("document.querySelectorAll('.comic-stage img').length", view)) === 2)
  await shot('spread')
  // Fit width: the page is as wide as the screen (the choice is kept like the others).
  await click(view, '[aria-label="Reading settings"]')
  assert.match(await text(view), /Tap the sides of the page or swipe to turn pages/, 'the settings say how to turn pages')
  await clickText(view, '.seg button', 'Fit width')
  await until('the page fits the width', () => run("!!document.querySelector('.reader.fit-width')", view))
  await clickText(view, '.seg button', 'Fit height')
  await until('the page fits the height again', () => run("!!document.querySelector('.reader.fit-height')", view))
  await key(view, 'Escape')
  // Direction right to left: the arrows turn the other way, the spread is mirrored.
  await click(view, '[aria-label="Reading settings"]')
  await clickText(view, '.seg button', 'Right to left (manga)')
  await key(view, 'Escape')
  await key(view, 'Home')
  assert.equal(await run("document.querySelector('.reader-foot .ibtn').getAttribute('aria-label')", view), 'Next page', 'the left button goes on in a right to left comic')
  await key(view, 'ArrowLeft')
  await until('the left arrow goes on in a right to left comic', async () => !/Page 1 of 6/.test(await text(view)))
  // Escape closes the comic (the host is asked to close the view).
  await run('window.__log.length = 0')
  await key(view, 'Escape')
  await until('Escape asks the host to close the view', () => logged(/\["close"\]/))
  await run('window.__log.length = 0')
  // The strip: every page, in order, and the page in the middle of the screen is the place.
  await click(view, '[aria-label="Reading settings"]')
  await clickText(view, '.seg button', 'Scroll')
  await key(view, 'Escape')
  await until('the strip shows six pages', async () => (await run("document.querySelectorAll('.comic-strip .comic-slot').length", view)) === 6)
  await until('the strip draws its pages', () => loaded(view, '.comic-strip img'))
  await run("document.querySelector('.comic-strip').scrollTop = document.querySelector('.comic-strip').scrollHeight", view)
  await new Promise((r) => setTimeout(r, 300))
  await until('the last page of the strip is reached and told', () => logged(/\["progress",5,6\]/)).catch(async (e) => {
    const m = await run("(() => { const s = document.querySelector('.comic-strip'); return JSON.stringify({ top: s.scrollTop, height: s.scrollHeight, client: s.clientHeight, slots: [...s.children].map((c) => Math.round(c.getBoundingClientRect().height)), win: [innerWidth, innerHeight] }) })()", view)
    throw new Error(`${e.message}\n${m}\n${await hostLog()}`)
  })
  await shot('strip')

  // The same comic opened again opens as it was left: the module's settings come back, and the strip is the layout.
  view = await open('?comic=ok&start=2')
  await until('the comic opens as it was left', () => run("!!document.querySelector('.comic-strip')", view))
  assert.equal(await run("document.querySelectorAll('.comic-strip .comic-slot').length", view), 6)
  // Another comic, never opened: the person's own settings (page, left to right) and what it says about itself: manga is right to left.
  view = await open('?comic=bad&reading=rtl')
  await until('a comic never opened opens as it says', () => loaded(view, '.comic-stage img.ready'))
  await click(view, '[aria-label="Reading settings"]')
  await until('the sheet opens', () => run("!!document.querySelector('.seg')", view))
  assert.equal(await run("[...document.querySelectorAll('.seg button.active')].map((b) => b.textContent).join('|')", view), 'Page|Right to left (manga)|Fit height', 'single page, right to left')
  await key(view, 'Escape')
  // A page that can't be shown says so, in words, and the host's log hears of it once.
  await key(view, 'End')
  await until('the page that can\'t be shown says so', async () => /Page 6 can't be shown/.test(await text(view)))
  await until('the host hears of it', () => logged(/\["report","warn","a comic page could not be shown",\{"page":"6"\}\]/))
  assert.match(await text(view), /Try again/)
  await shot('missing')
  bad.length = 0 // the picture's refusal is a failed request, on purpose

  // A comic with a page that is a spread already, read as spreads: it stands alone, and the pairs move around it.
  await run("fetch('/api/person-settings', { method: 'POST', body: JSON.stringify({ layout: 'double' }) }).then((r) => r.status)")
  view = await open('?comic=wide')
  const images = () => run("document.querySelectorAll('.comic-stage img').length", view)
  await until('the cover of a spread comic is alone', async () => (await images()) === 1 && /Page 1 of 6/.test(await text(view)))
  await key(view, 'ArrowRight')
  await until('then a pair', async () => (await images()) === 2 && /Page 2 of 6/.test(await text(view)))
  await key(view, 'ArrowRight')
  await until('the wide page is alone', async () => (await images()) === 1 && /Page 4 of 6/.test(await text(view)))
  assert.ok(await run("(() => { const i = document.querySelector('.comic-stage img'); return i.naturalWidth > i.naturalHeight })()", view), 'it is the wide one')
  await key(view, 'ArrowRight')
  await until('the pair after it', async () => (await images()) === 2 && /Page 5 of 6/.test(await text(view)))
  await shot('wide')
  // The page strip: small pictures of the pages around, to go to.
  await clickText(view, '.reader-foot button', 'Pages')
  await until('the page strip shows', async () => (await run("document.querySelectorAll('.comic-thumbs .thumb').length", view)) === 6)
  assert.equal(await run("document.querySelector('.comic-thumbs .thumb[aria-current=page]').getAttribute('aria-label')", view), 'Go to page 5')
  await click(view, '.comic-thumbs .thumb[aria-label="Go to page 2"]')
  await until('a small picture goes to its page', async () => /Page 2 of 6/.test(await text(view)))
  await shot('strip-pages')
  // Keys and a remote: up goes to the bar, left and right move between its buttons, down goes back to the page.
  // A view may only move focus after a real key or click (the host's frame says so), so these are real ones: a click on the
  // page, then keys sent as a person's keyboard sends them.
  const realKey = async (k, vk) => {
    for (const type of ['keyDown', 'keyUp']) await send('Input.dispatchKeyEvent', { type, key: k, code: k, windowsVirtualKeyCode: vk }, sessionId)
  }
  const size = JSON.parse(await run('JSON.stringify([innerWidth, innerHeight])', view))
  for (const type of ['mousePressed', 'mouseReleased']) await send('Input.dispatchMouseEvent', { type, x: size[0] / 2, y: size[1] / 2, button: 'left', clickCount: 1 }, sessionId)
  await realKey('ArrowUp', 38)
  await until('up goes to the bar', () => run("!!document.activeElement.closest('.reader-bar')", view))
  await realKey('ArrowRight', 39)
  await until('right goes to the next button', () => run("document.activeElement.getAttribute('aria-label') === 'Reading settings'", view))
  await realKey('ArrowDown', 40)
  await until('down goes back to the page', () => run("document.activeElement.classList.contains('reader')", view))
  assert.match(await text(view), /Page 2 of 6/, 'moving about the bar turned no page')

  // A DjVu book without the tools: the reader says what is needed, and can close.
  view = await open('?comic=djvu')
  await until('the reader says what DjVu needs', async () => /DjVuLibre/.test(await text(view)))
  assert.ok(/Close/.test(await text(view)))
  await click(view, '.comic-missing button')
  await until('Close asks the host to close the view', () => logged(/\["close"\]/))
  await shot('djvu')
  assert.deepEqual(bad.filter((m) => !/focus-without-user-activation|Failed to load resource/.test(m)), [], 'the view loads without an error or a blocked request')
  console.log('WittyComics reader works')
} finally {
  server?.close()
  for (const p of running) p.kill('SIGINT')
  await Promise.all(running.map((p) => p.exitCode ?? p.signalCode ?? new Promise((r) => p.on('exit', r))))
  rmSync(profile, { recursive: true, force: true, maxRetries: 5 })
}
