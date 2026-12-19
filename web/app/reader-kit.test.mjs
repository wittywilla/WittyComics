// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The reader kit of this module (web/witty-reader.js), with a fake host at the other end of the bridge's port.
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { test } from 'node:test'
import { transformSync } from 'esbuild'
import { connect } from '../witty.js'
import { CHOICES_MAX, COMIC_FORMATS, choicesOf, readerHost } from '../witty-reader.js'

// WittyInk's kit is TypeScript in node_modules, which node won't strip: compile its host adapter (no imports) for the test.
const kitHost = readFileSync(new URL('../../node_modules/@wittywilla/wittyink/kit/host.ts', import.meta.url), 'utf8')
const { adaptHost } = await import(`data:text/javascript;base64,${Buffer.from(transformSync(kitHost, { loader: 'ts', format: 'esm' }).code).toString('base64')}`)

/** A bridge connected to a fake host, which answers with `answer(method, params)` and keeps what it was asked. */
async function bridge(params, answer) {
  const asked = []
  const frame = {}
  const listeners = []
  globalThis.parent = frame
  globalThis.addEventListener = (type, f) => listeners.push(f)
  globalThis.removeEventListener = () => {}
  const { port1, port2 } = new MessageChannel()
  port2.onmessage = ({ data: m }) => {
    asked.push({ method: m.method, params: m.params })
    const done = (x) => port2.postMessage({ jsonrpc: '2.0', id: m.id, ...x })
    if (m.method === 'hello') return done({ result: { api: '7.0', module: 'wittycomics', view: 'read', person: { name: 'Sam', admin: false }, device: 'phone', theme: { mode: 'dark', tokens: {} }, locale: 'en', ...(params && { params }) } })
    Promise.resolve()
      .then(() => answer(m.method, m.params ?? {}))
      .then((result) => done({ result }), (e) => done({ error: { code: -32000, message: e.message, data: e.problem } }))
  }
  const connecting = connect({ timeout: 1000 })
  for (const f of listeners) f({ source: frame, data: { witty: 7 }, ports: [port1] })
  const witty = await connecting
  return { witty, asked, close: () => (port1.close(), port2.close()) }
}

const book = { title: 'A made-up comic' }
const opened = (format = 'cbz', more = {}) => ({ item: '12', format, key: 'k12', start: 3, book, ...more })
const ann = (id, more = {}) => ({ id, kind: 'highlight', chapter: 0, pos: 0, quote: '', prefix: '', suffix: '', color: '', note: '', created: 1, ...more })

/** The module's side of the calls: what `call` is given, answered like the routes would. */
function routes(extra = {}) {
  const calls = []
  const answer = (method, p) => {
    if (method === 'reader.info') return { pages: 5 }
    if (method === 'reader.page') return { url: `http://host/api/reader/page-${p.n}` }
    if (method === 'settings.get') return { values: { layout: 'double' } }
    if (method === 'settings.save') return { values: p.values }
    if (method === 'call') {
      calls.push({ operation: p.operation, path: p.path, body: p.body })
      if (extra[p.operation]) return extra[p.operation](p)
      if (p.operation === 'getReaderSettings') return { values: {} }
      if (p.operation === 'listAnnotations') return { annotations: [ann(1)] }
      if (p.operation === 'addAnnotation') return { annotation: ann(2, p.body) }
      return {}
    }
    return {}
  }
  return { answer, calls }
}

test('every format of the module is a comic, and any other book is refused', async () => {
  assert.deepEqual(COMIC_FORMATS, ['cbz', 'cbr', 'cb7', 'cbt', 'djvu'])
  for (const f of COMIC_FORMATS) {
    const r = routes()
    const { witty, close } = await bridge(opened(f), r.answer)
    const host = await readerHost(witty)
    assert.deepEqual([host.format, host.comic.pages, host.start, host.key], [f, 5, 3, 'k12'])
    close()
  }
  const { witty, close } = await bridge(opened('epub'), routes().answer)
  await assert.rejects(readerHost(witty), /doesn't read epub/)
  close()
  const none = await bridge(undefined, routes().answer)
  await assert.rejects(readerHost(none.witty), /not opened for a book/)
  none.close()
})

test('page addresses are kept for 8 minutes, asked for once at a time, and asked for again after', async () => {
  const r = routes()
  const { witty, asked, close } = await bridge(opened(), r.answer)
  let t = 1000
  const host = await readerHost(witty, { now: () => t })
  const [a, b] = await Promise.all([host.comic.pageUrl(2), host.comic.pageUrl(2)])
  assert.equal(a, 'http://host/api/reader/page-2')
  assert.equal(b, a)
  assert.equal(asked.filter((m) => m.method === 'reader.page').length, 1)
  t += 7 * 60_000
  await host.comic.pageUrl(2)
  assert.equal(asked.filter((m) => m.method === 'reader.page').length, 1)
  t += 2 * 60_000
  await host.comic.pageUrl(2)
  assert.equal(asked.filter((m) => m.method === 'reader.page').length, 2)
  close()
})

test('annotations are the module\'s own routes, with the item in the path and the kit\'s bodies', async () => {
  const r = routes()
  const { witty, close } = await bridge(opened(), r.answer)
  const host = await adaptHost(witty, await readerHost(witty))
  assert.deepEqual((await host.annotations.list()).map((a) => a.id), [1])
  const made = await host.annotations.add({ id: 99, created: 5, chapter: 4, quote: 'q' })
  assert.deepEqual([made.kind, made.chapter], ['bookmark', 4])
  await host.annotations.update(made, { id: 1, kind: 'ink', created: 1, note: 'n' })
  await host.annotations.remove(made)
  const sent = r.calls.filter((c) => c.operation !== 'getReaderSettings')
  assert.deepEqual(sent, [
    { operation: 'listAnnotations', path: { item: '12' }, body: undefined },
    { operation: 'addAnnotation', path: { item: '12' }, body: { chapter: 4, quote: 'q', kind: 'bookmark' } },
    { operation: 'updateAnnotation', path: { item: '12', id: 2 }, body: { note: 'n' } },
    { operation: 'removeAnnotation', path: { item: '12', id: 2 }, body: undefined },
  ])
  assert.equal(host.define, undefined, 'a comic has no dictionary')
  close()
})

test('the person\'s settings are settings.json\'s, and the reader settings are the module\'s', async () => {
  const r = routes({ getReaderSettings: () => ({ values: { pressure: false, books: {} } }) })
  const { witty, asked, close } = await bridge(opened(), r.answer)
  const host = await readerHost(witty)
  assert.deepEqual(host.personSettings, { layout: 'double' })
  const kit = await adaptHost(witty, host)
  assert.deepEqual(kit.settings.get(), { pressure: false, books: {} })
  kit.settings.save({ pressure: true })
  await new Promise((ok) => setTimeout(ok, 20))
  const put = r.calls.find((c) => c.operation === 'putReaderSettings')
  assert.deepEqual(put.body, { values: { pressure: true, books: {} } })
  assert.ok(asked.some((m) => m.method === 'settings.get'))
  close()
})

test('a comic that can\'t be opened still gives a host, with the reason', async () => {
  const r = routes()
  const { witty, close } = await bridge(opened('djvu'), (m, p) => {
    if (m === 'reader.info') throw Object.assign(new Error('needs djvu'), { problem: { code: 'needsdjvu', status: 422, fix: 'Install DjVuLibre.' } })
    return r.answer(m, p)
  })
  const host = await readerHost(witty)
  assert.equal(host.comic.pages, 0)
  assert.deepEqual([host.failure.code, host.failure.status, host.failure.fix], ['needsdjvu', 422, 'Install DjVuLibre.'])
  close()
})

test('what a person chose for a comic is kept in the reader settings, the newest 150, and always in 16 KB', () => {
  let doc = { other: 1, books: { old: { mode: 'strip', at: 1 } } }
  const saves = []
  const settings = { get: () => doc, save: (v) => { doc = { ...doc, ...v }; saves.push(v) } }
  let t = 0
  const c = choicesOf(settings, () => ++t)
  assert.deepEqual(c.get('old'), { mode: 'strip' })
  assert.equal(c.get('none'), undefined)
  c.save('a', { mode: 'double', dir: 'rtl', fit: 'height' })
  assert.deepEqual(c.get('a'), { mode: 'double', dir: 'rtl', fit: 'height' })
  assert.equal(doc.other, 1, 'the rest of the settings stays')
  for (let i = 0; i < CHOICES_MAX + 40; i++) c.save(`book-${i}`, { mode: 'single', dir: 'ltr', fit: 'width' })
  assert.equal(Object.keys(doc.books).length, CHOICES_MAX)
  assert.ok(doc.books[`book-${CHOICES_MAX + 39}`] && !doc.books.old && !doc.books['book-0'], 'the newest are kept, the oldest let go')
  assert.ok(new TextEncoder().encode(JSON.stringify({ values: doc })).length <= 16 * 1024)
  // Settings that are already large: the oldest go until it fits, never the one just saved.
  doc = { pad: 'x'.repeat(15_800) }
  for (let i = 0; i < 10; i++) c.save(`b${i}`, { mode: 'single', dir: 'ltr', fit: 'width' })
  assert.ok(c.get('b9'))
  assert.ok(new TextEncoder().encode(JSON.stringify({ values: doc })).length <= 16 * 1024)
  // Bad stored values are ignored.
  doc = { books: 5 }
  assert.equal(c.get('x'), undefined)
  doc = { books: { x: 'no' } }
  assert.equal(c.get('x'), undefined)
})
