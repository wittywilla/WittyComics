// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// WittyComics' view and documents, checked without a browser (scripts/browser.mjs drives one):
//  - witty.json's view is the one the build makes, in the folder it names, and the folder holds a page that
//    runs under a view's strict content rules: one module script, one stylesheet, no inline script or style,
//    and nothing loaded from outside;
//  - the formats the reader claims, the endings the scan claims and the formats the Rust code reads are one list;
//  - every route the view calls is one api.json documents, and the host's four are the host's;
//  - settings.json has what prefs.ts reads, with the same choices and defaults;
//  - screens.json shows something with nothing to show and to everyone, and uses only the catalogue's icons.
import { existsSync, mkdtempSync, readFileSync, readdirSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { buildViews, views } from './build.mjs'
import { DIRS, FITS, MODES, DEF } from '../web/app/prefs.ts'

const root = resolve(fileURLToPath(new URL('..', import.meta.url)))
const json = (f) => JSON.parse(readFileSync(join(root, f), 'utf8'))
const text = (f) => readFileSync(join(root, f), 'utf8')
const manifest = json('witty.json')
const screens = json('screens.json')
const api = json('api.json')

test('witty.json declares the view the build makes, and the page holds nothing a view may not load', async () => {
  assert.deepEqual(Object.keys(manifest.views).sort(), Object.keys(views).sort())
  const out = mkdtempSync(join(tmpdir(), 'wittycomics-'))
  try {
    await buildViews(out)
    for (const [name, v] of Object.entries(manifest.views)) {
      assert.equal(v.root, `web/dist/${name}`, `${name}'s root is where the build writes it`)
      assert.equal(v.title, views[name].title)
      assert.equal(v.fallback, false, 'a reader draws nothing on a TV that has no web views')
      assert.equal(v.images, undefined, 'the reader loads its pictures from the host only')
      assert.deepEqual(readdirSync(join(out, name)).sort(), ['app.css', 'app.js', 'index.html'])
      const html = readFileSync(join(out, name, 'index.html'), 'utf8')
      assert.deepEqual([...html.matchAll(/<script\b[^>]*>/g)].map((m) => m[0]), ['<script type="module" src="./app.js">'], `${name}: one module script`)
      assert.ok(!/<script[^>]*>\s*[^<\s]/.test(html), `${name}: no inline script`)
      assert.ok(!/<style|\sstyle=|\son\w+=/i.test(html), `${name}: no inline style or handler`)
      assert.ok(!/(?:src|href)=["']?(?:https?:)?\/\//.test(html), `${name}: nothing from outside`)
      const css = readFileSync(join(out, name, 'app.css'), 'utf8')
      assert.ok(!/url\(\s*["']?(?:https?:)?\/\//.test(css), `${name}: the stylesheet loads nothing from outside`)
      assert.ok(!/@import/.test(css), `${name}: the stylesheet is one file`)
      // The reader's own code and WittyInk's kit are in the script, and the shared tokens are what colours follow.
      const js = readFileSync(join(out, name, 'app.js'), 'utf8')
      assert.ok(js.length > 20_000 && js.length < 600_000, `the script is ${js.length} bytes`)
      assert.ok(css.includes('var(--surface'), 'the colours follow the shared tokens')
    }
  } finally {
    rmSync(out, { recursive: true, force: true })
  }
})

test('the reader claims, the scan claims and the code reads the same formats', () => {
  const rust = text('crates/witty-comic/src/formats.rs')
  const formats = /FORMATS: \[&str; \d+\] = \[([^\]]*)\]/.exec(rust)[1].match(/"(\w+)"/g).map((s) => s.slice(1, -1))
  const exts = /EXTENSIONS: \[&str; \d+\] = \[([^\]]*)\]/.exec(rust)[1].match(/"(\.[\w.]+)"/g).map((s) => s.slice(1, -1))
  const reader = manifest.extends.readers
  assert.equal(reader.length, 1)
  assert.deepEqual([...reader[0].formats].sort(), [...formats].sort())
  assert.equal(reader[0].view, 'read')
  // A manifest names only the last ending, so the host sends every .001 and the module takes the comics among them.
  const sent = [...new Set(exts.map((e) => e.slice(e.lastIndexOf('.'))))]
  assert.deepEqual([...manifest.extends.scan.extensions].sort(), sent.sort())
  assert.deepEqual(manifest.extends.scan.libraryKinds, ['books'])
  assert.ok(manifest.extends.scan.identify && manifest.extends.scan.describe)
  const kit = text('web/app/own.js')
  assert.deepEqual(JSON.parse(/COMIC_FORMATS = (\[[^\]]*\])/.exec(kit)[1].replaceAll("'", '"')).sort(), [...formats].sort())
  // The one program it starts is its own.
  assert.deepEqual(manifest.permissions.find((p) => p.capability === 'programs').programs, ['main'])
})

test('every route the view calls is one api.json documents, and the host\'s four are the host\'s', () => {
  const documented = new Map()
  for (const [path, item] of Object.entries(api.paths)) for (const op of Object.values(item)) documented.set(op.operationId, { path, op })
  const used = new Set()
  for (const f of [...readdirSync(join(root, 'web/app')).filter((n) => /\.tsx?$/.test(n)).map((n) => `web/app/${n}`)]) {
    for (const m of text(f).matchAll(/\bcall\(\s*'(\w+)'/g)) used.add(m[1])
  }
  // The kit's own operation ids (WittyInk kit/host.ts `OP`) are the module's, except the dictionary a comic hasn't.
  const kit = readFileSync(join(root, 'node_modules/@wittywilla/wittyink/kit/host.ts'), 'utf8')
  for (const m of /export const OP = \{([^}]*)\}/.exec(kit)[1].matchAll(/(\w+): '(\w+)'/g)) if (m[2] !== 'define') used.add(m[2])
  assert.deepEqual([...used].sort(), ['addAnnotation', 'addNotesFile', 'getPlace', 'getReaderSettings', 'listAnnotations', 'putPlace', 'putReaderSettings', 'removeAnnotation', 'saveNotesFile', 'updateAnnotation'])
  for (const id of used) assert.equal(documented.get(id)?.op['x-witty-auth'], 'user', `${id} is called by the person`)
  for (const id of ['readerInfo', 'readerPage', 'readerChapter', 'readerSearch']) assert.equal(documented.get(id).op['x-witty-auth'], 'host', id)
  // Every operation has the problem answers it can give, and the Problem schema is the module's one shape.
  for (const [id, { op }] of documented) assert.ok(op.responses['500'] || id.startsWith('reader'), `${id} says what a failure is`)
  assert.deepEqual(Object.keys(api.components.schemas.Problem.properties).sort(), ['code', 'detail', 'error', 'status', 'title'])
})

test('settings.json has the choices prefs.ts reads, for each person, with the same defaults', () => {
  const s = json('settings.json').properties
  assert.deepEqual(Object.keys(s).sort(), ['direction', 'fit', 'layout'])
  assert.deepEqual(s.layout.oneOf.map((c) => c.const), [...MODES])
  assert.deepEqual(s.direction.oneOf.map((c) => c.const), [...DIRS])
  assert.deepEqual(s.fit.oneOf.map((c) => c.const), [...FITS])
  assert.deepEqual([s.layout.default, s.direction.default, s.fit.default], [DEF.mode, DEF.dir, DEF.fit])
  for (const [k, v] of Object.entries(s)) {
    assert.equal(v['x-witty-scope'], 'person', `${k} is each person's own`)
    assert.ok(manifest.settingsPages.some((p) => p.id === v['x-witty-page']), `${k} is on a page the manifest declares`)
    assert.ok(v.title && v.description, `${k} has words`)
  }
})

test('screens.json shows something to everyone, with nothing to show, and uses the catalogue\'s icons', () => {
  assert.equal(screens.module, manifest.id)
  assert.deepEqual(manifest.ui.documents, ['screens.json'])
  assert.equal(screens.views, undefined, 'a module\'s views are in witty.json')
  assert.deepEqual(screens.pages.map((p) => p.id), ['wittycomics', 'wittycomics-book', 'wittycomics-series', 'wittycomics-author', 'wittycomics-format', 'wittycomics-genre', 'wittycomics-admin'])
  const admin = screens.pages.find((p) => p.id === 'wittycomics-admin')
  assert.equal(admin.kind, 'custom')
  assert.ok(admin.sections.some((x) => x.component === 'Text' && !x.when), 'text for everyone, with no library and for non-administrators')
  assert.ok(admin.sections.some((x) => x.component === 'Button' && !x.when), 'something a remote can select, always there')
  // The names in the SDK's schemas/sdui/9/catalogue/icons.json (at the pinned revision).
  const icons = ["album", "artist", "audiobook", "book", "calendar", "chart", "check", "clock", "close", "collection", "comic", "devices", "disc", "download", "expand", "filter", "fire", "folder", "game", "globe", "grid", "guide", "heart", "history", "home", "info", "kids", "library", "list", "live", "mic", "more", "movie", "music", "photo", "play", "plug", "plus", "podcast", "radio", "record", "search", "settings", "share", "show", "shuffle", "sort", "sparkles", "star", "tv", "user", "users", "video", "warning"]
  const named = new Set()
  const walk = (list) => { for (const x of list ?? []) { if (x.props?.icon) named.add(x.props.icon); walk(x.children) } }
  for (const p of screens.pages) { if (p.icon) named.add(p.icon); walk(p.sections) }
  for (const n of screens.navigation) named.add(n.icon)
  for (const n of named) assert.ok(icons.includes(n), `${n} is an icon of the catalogue`)
  assert.equal(screens.settings, undefined, 'settings come from settings.json')
})

test('every setting reads as plain words and every choice has a name', () => {
  for (const [key, p] of Object.entries(json('settings.json').properties)) {
    assert.equal(p.enum, undefined, `${key}: choices are oneOf, each with a title`)
    for (const c of p.oneOf ?? []) assert.ok(c.title?.trim(), `${key}: ${c.const} has a title`)
    assert.doesNotMatch(p.description ?? '', /choices:|\(Group|Key[A-Z]/, key)
  }
})

test('every size and colour the page asks for has a value', () => {
  // As the page is built, with the kit it shares; the look's own come from the bridge, the last two from the components.
  const css = [...['web/app/comics.css', 'web/app/failed.css'].map((f) => readFileSync(join(root, f), 'utf8')), ...['reader.css', 'kit.css'].map((f) => join(root, 'node_modules/@wittywilla/wittyink/kit', f)).filter(existsSync).map((f) => readFileSync(f, 'utf8'))].join('\n')
  const defined = new Set([...css.matchAll(/(--[a-z0-9-]+)\s*:/g)].map((m) => m[1]))
  for (const name of ['--surface', '--surface-raised', '--text', '--text-muted', '--accent', '--on-accent', '--border', '--field', '--danger', '--focus', '--radius', '--control-radius', '--font', '--heading-font', '--dot', '--depth']) defined.add(name)
  for (const [, name] of css.matchAll(/var\((--[a-z0-9-]+)/g)) assert.ok(defined.has(name), `${name} is used and never given a value`)
})
