// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The made-up host scripts/browser.mjs uses: serves a page that holds the reader view in a sandboxed frame and
// answers the view bridge, serves the built view under the content rules a host gives a view, and gives a
// comic of pictures it draws itself (no file of anyone's is used). Four comics: `wide` (as `ok`, but its fourth page is a spread already), `ok` (six pages), `bad` (its
// last page is a kind the browser can't show, as a JPEG XL page would be) and `djvu` (needs DjVuLibre).
import { readFileSync, existsSync } from 'node:fs'
import { join, extname } from 'node:path'
import { deflateSync } from 'node:zlib'

const crc = (() => {
  const t = new Uint32Array(256).map((_, n) => { let c = n; for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1; return c >>> 0 })
  return (b) => { let c = 0xffffffff; for (const x of b) c = t[(c ^ x) & 255] ^ (c >>> 8); return (c ^ 0xffffffff) >>> 0 }
})()
const chunk = (type, data) => {
  const b = Buffer.alloc(12 + data.length)
  b.writeUInt32BE(data.length, 0)
  b.write(type, 4, 'latin1')
  data.copy(b, 8)
  b.writeUInt32BE(crc(b.subarray(4, 8 + data.length)), 8 + data.length)
  return b
}
/** A small PNG of two colours, drawn here. */
export function png(w, h, [r, g, b], [r2, g2, b2]) {
  const raw = Buffer.alloc((w * 3 + 1) * h)
  for (let y = 0; y < h; y++) {
    raw[y * (w * 3 + 1)] = 0
    for (let x = 0; x < w; x++) {
      const o = y * (w * 3 + 1) + 1 + x * 3
      const t = (x + y) % 40 < 20
      raw[o] = t ? r : r2; raw[o + 1] = t ? g : g2; raw[o + 2] = t ? b : b2
    }
  }
  const head = Buffer.alloc(13)
  head.writeUInt32BE(w, 0); head.writeUInt32BE(h, 4); head[8] = 8; head[9] = 2
  return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk('IHDR', head), chunk('IDAT', deflateSync(raw)), chunk('IEND', Buffer.alloc(0))])
}


export const PAGES = 6
const TYPES = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css' }

const HOST_PAGE = `<!doctype html><meta charset="utf-8"><title>host</title>
<style>html,body,iframe{margin:0;width:100%;height:100%;border:0}</style>
<iframe id="v" sandbox="allow-scripts"></iframe>
<script src="/host.js"></script>`

const HOST_JS = `
const q = new URLSearchParams(location.search)
const comic = q.get('comic') || 'ok'
const frame = document.getElementById('v')
window.__log = []
const tokens = { surface: '#101216', surfaceRaised: '#181b21', text: '#eceef2', textMuted: '#a6acb8', accent: '#9c85ff', onAccent: '#111111', border: '#2a2f3a', field: '#1f232c', danger: '#ff6b7a', focus: '#c0b2ff', radius: 8, font: 'system-ui, sans-serif' }
const params = { item: comic, format: comic === 'djvu' ? 'djvu' : 'cbz', key: 'key-' + comic, start: Number(q.get('start') || 0), reading: q.get('reading') || undefined, book: { title: 'A made-up comic' } }
const problem = (status, code, message, extra = {}) => ({ code: -32000, message, data: { status, code, ...extra } })
const answers = {
  hello: () => ({ api: '7', module: 'wittycomics', view: 'read', params, person: { id: 1, name: 'Alex', admin: false }, device: 'web', platform: 'web', theme: { mode: 'dark', tokens }, locale: 'en' }),
  'reader.info': () => {
    if (comic === 'djvu') throw problem(422, 'needsdjvu', 'This DjVu book needs DjVuLibre.', { fix: 'Install DjVuLibre on the server.' })
    return { pages: ${PAGES} }
  },
  'reader.page': (p) => (window.__log.push(['page', p.n]), { url: location.origin + '/api/reader/page-' + comic + '-' + p.n + '.png?ticket=t' }),
  'reader.progress': (p) => { window.__log.push(['progress', p.position, p.total]); return {} },
  'reader.report': (p) => { window.__log.push(['report', p.level, p.message, p.detail]); return {} },
  'settings.get': async () => (await (await fetch('/api/person-settings')).json()),
  'settings.save': async (p) => { window.__log.push(['settings.save', p.values]); return await (await fetch('/api/person-settings', { method: 'POST', body: JSON.stringify(p.values) })).json() },
  call: async (p) => {
    window.__log.push(['call', p.operation, p.path, p.body])
    const r = await fetch('/api/call', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify(p) })
    const j = await r.json()
    if (!r.ok) throw problem(r.status, 'failed', j.message || 'failed')
    return j
  },
  notify: (p) => { window.__log.push(['notify', p]); return {} },
  close: () => { window.__log.push(['close']); return {} },
  resize: () => ({}),
}
frame.addEventListener('load', () => {
  const { port1, port2 } = new MessageChannel()
  port1.onmessage = async ({ data: m }) => {
    if (!m.method || m.id === undefined) return
    try { port1.postMessage({ jsonrpc: '2.0', id: m.id, result: await answers[m.method](m.params) }) }
    catch (e) { port1.postMessage({ jsonrpc: '2.0', id: m.id, error: e && e.message !== undefined ? e : { code: -32000, message: String(e) } }) }
  }
  frame.contentWindow.postMessage({ witty: 7 }, '*', [port2])
})
frame.src = '/view/read/index.html'
`

/** The request handler of the made-up host. What a person keeps lives in this process, across page loads. */
export function fixtures(module) {
  const pics = new Map()
  const state = { settings: { values: {} }, person: { layout: 'single', direction: 'ltr', fit: 'height' } }
  return (req, res) => {
    const url = new URL(req.url, 'http://x')
    const send = (code, type, body, extra = {}) => { res.writeHead(code, { 'content-type': type, 'cache-control': 'no-store', ...extra }); res.end(body) }
    const json = (o, code = 200) => send(code, 'application/json', JSON.stringify(o))
    if (url.pathname === '/favicon.ico') return send(204, 'text/plain', '')
    if (url.pathname === '/') return send(200, 'text/html', HOST_PAGE)
    if (url.pathname === '/host.js') return send(200, 'text/javascript', HOST_JS.replace('${PAGES}', String(PAGES)))
    if (url.pathname.startsWith('/view/')) {
      const [, , name, ...rest] = url.pathname.split('/')
      const file = join(module, 'web/dist', name, rest.join('/') || 'index.html')
      if (!existsSync(file)) return send(404, 'text/plain', 'no')
      const origin = `http://${req.headers.host}`
      // What a host gives a reader view: its own files and the reader's page addresses of this server only.
      const csp = `default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' ${origin}/api/reader/ data: blob:; connect-src ${origin}/api/reader/; base-uri 'none'; form-action 'none'`
      return send(200, TYPES[extname(file)] || 'application/octet-stream', readFileSync(file), { 'content-security-policy': csp, 'access-control-allow-origin': '*' })
    }
    const page = /^\/api\/reader\/page-(\w+)-(\d+)\.png$/.exec(url.pathname)
    if (page) {
      const [, comic, n] = [0, page[1], Number(page[2])]
      // The last page of the `bad` comic is a kind a browser can't show: the module says picture (422).
      if (comic === 'bad' && n === PAGES - 1) return send(422, 'application/problem+json', JSON.stringify({ code: 'picture', status: 422, title: 'picture' }))
      const key = `${comic}-${n}`
      if (!pics.has(key)) pics.set(key, comic === 'wide' && n === 3 ? png(400, 240, [200, 120, 60], [20, 40, 80]) : png(n % 2 ? 200 : 240, 320, [60 + n * 25, 90, 200 - n * 20], [20, 40, 80]))
      return send(200, 'image/png', pics.get(key))
    }
    if (url.pathname === '/api/person-settings') {
      if (req.method === 'POST') {
        let b = ''
        req.on('data', (c) => (b += c))
        req.on('end', () => { Object.assign(state.person, JSON.parse(b)); json({ values: state.person }) })
        return
      }
      return json({ values: state.person })
    }
    if (url.pathname === '/api/call') {
      let b = ''
      req.on('data', (c) => (b += c))
      req.on('end', () => {
        const { operation, body } = JSON.parse(b)
        if (operation === 'getReaderSettings') return json(state.settings)
        if (operation === 'putReaderSettings') { state.settings = { values: body.values }; return json(state.settings) }
        if (operation === 'listAnnotations') return json({ annotations: [] })
        return json({ message: `no route ${operation}` }, 404)
      })
      return
    }
    send(404, 'text/plain', 'no')
  }
}
