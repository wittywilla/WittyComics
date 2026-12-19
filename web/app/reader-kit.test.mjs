// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The reader kit of this module (web/witty-reader.js), with a fake host at the other end of the bridge's port.
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { connect } from '../witty.js'
import { CHOICES_MAX, COMIC_FORMATS, choicesOf, readerHost } from '../witty-reader.js'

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
      if (p.operation === 'addAnnotation') return { annotation: ann(2, p.body.annotation) }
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

test('annotations are the module\'s own routes, with the item in the path', async () => {
  const r = routes()
  const { witty, close } = await bridge(opened(), r.answer)
  const host = await readerHost(witty)
  assert.deepEqual((await host.annotations.list()).map((a) => a.id), [1])
  const made = await host.annotations.add({ id: 99, created: 5, chapter: 4, quote: 'q' })
  assert.deepEqual([made.kind, made.chapter], ['bookmark', 4])
  await host.annotations.update(made, { id: 1, kind: 'ink', created: 1, note: 'n' })
  await host.annotations.remove(made)
  const sent = r.calls.filter((c) => c.operation !== 'getReaderSettings')
  assert.deepEqual(sent, [
    { operation: 'listAnnotations', path: { item: '12' }, body: undefined },
    { operation: 'addAnnotation', path: { item: '12' }, body: { annotation: { chapter: 4, quote: 'q', kind: 'bookmark' } } },
    { operation: 'updateAnnotation', path: { item: '12', id: 2 }, body: { patch: { note: 'n' } } },
    { operation: 'deleteAnnotation', path: { item: '12', id: 2 }, body: undefined },
  ])
  close()
})

test('the person\'s settings are settings.json\'s, saved as they change', async () => {
  const r = routes()
  const { witty, asked, close } = await bridge(opened(), r.answer)
  const host = await readerHost(witty)
  assert.deepEqual(host.settings.get('wittycomics'), { layout: 'double' })
  host.settings.save('wittycomics', { fit: 'width' })
  assert.deepEqual(host.settings.get('wittycomics'), { layout: 'double', fit: 'width' })
  await new Promise((ok) => setTimeout(ok, 20))
  assert.deepEqual(asked.find((m) => m.method === 'settings.save').params, { values: { fit: 'width' } })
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

test('what a person chose for a comic is kept with the module, the newest 150, and always in 16 KB', async () => {
  const puts = []
  let t = 0
  const c = choicesOf({ other: 1, books: { old: { mode: 'strip', at: 1 } } }, async (v) => puts.push(v), () => ++t)
  assert.deepEqual(c.get('old'), { mode: 'strip' })
  assert.equal(c.get('none'), undefined)
  await c.save('a', { mode: 'double', dir: 'rtl', fit: 'height' })
  assert.deepEqual(c.get('a'), { mode: 'double', dir: 'rtl', fit: 'height' })
  assert.equal(puts.at(-1).other, 1, 'the rest of the document stays')
  for (let i = 0; i < CHOICES_MAX + 40; i++) await c.save(`book-${i}`, { mode: 'single', dir: 'ltr', fit: 'width' })
  const last = puts.at(-1)
  assert.equal(Object.keys(last.books).length, CHOICES_MAX)
  assert.ok(last.books[`book-${CHOICES_MAX + 39}`] && !last.books.old && !last.books['book-0'], 'the newest are kept, the oldest let go')
  assert.ok(new TextEncoder().encode(JSON.stringify(last)).length <= 16 * 1024)
  // A document that is already large: the oldest go until it fits, never the one just saved.
  const big = choicesOf({ pad: 'x'.repeat(15_800) }, async (v) => puts.push(v), () => ++t)
  for (let i = 0; i < 10; i++) await big.save(`b${i}`, { mode: 'single', dir: 'ltr', fit: 'width' })
  assert.ok(big.get('b9'))
  assert.ok(new TextEncoder().encode(JSON.stringify(puts.at(-1))).length <= 16 * 1024)
  // A put that fails doesn't break the next save.
  const bad = choicesOf({}, async () => { throw new Error('no') }, () => ++t)
  await bad.save('x', {})
  assert.deepEqual(bad.get('x'), {})
})
