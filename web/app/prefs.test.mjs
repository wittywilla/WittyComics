// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// What a comic opens with, and the words for one that can't be opened.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { initialPrefs, failureText, pick } from './prefs.ts'

test('a comic\'s own choices come first, and bad values fall back one by one', () => {
  assert.deepEqual(initialPrefs({ mode: 'strip', dir: 'rtl', fit: 'width' }, 'ltr', { layout: 'double' }), { mode: 'strip', dir: 'rtl', fit: 'width' })
  assert.deepEqual(initialPrefs({ mode: 'sideways', dir: 'rtl' }, '', undefined), { mode: 'single', dir: 'rtl', fit: 'height' })
})

test('a comic never opened takes the person\'s settings, but what it says about itself wins for direction and webtoons', () => {
  const s = { layout: 'double', direction: 'rtl', fit: 'width' }
  assert.deepEqual(initialPrefs(undefined, '', s), { mode: 'double', dir: 'rtl', fit: 'width' })
  assert.deepEqual(initialPrefs(undefined, 'ltr', s), { mode: 'double', dir: 'ltr', fit: 'width' })
  assert.deepEqual(initialPrefs(undefined, 'rtl', { direction: 'ltr' }), { mode: 'single', dir: 'rtl', fit: 'height' })
  assert.equal(initialPrefs(undefined, 'webtoon', s).mode, 'strip')
  assert.deepEqual(initialPrefs(undefined, 'rtl', undefined), { mode: 'single', dir: 'rtl', fit: 'height' })
  assert.deepEqual(initialPrefs(undefined, '', { layout: 5, direction: null }), { mode: 'single', dir: 'ltr', fit: 'height' })
})

test('pick takes only what is allowed', () => {
  assert.equal(pick('a', ['a', 'b'], 'b'), 'a')
  assert.equal(pick('c', ['a', 'b'], 'b'), 'b')
  assert.equal(pick(undefined, ['a'], 'a'), 'a')
})

test('a comic that can\'t be opened says why, and DjVu says what to install', () => {
  assert.match(failureText({ message: 'x', code: 'needsdjvu' }).title, /DjVuLibre/)
  assert.equal(failureText({ message: 'x', code: 'needsdjvu', fix: 'Install it.' }).body, 'Install it.')
  assert.match(failureText({ message: 'x', code: 'encrypted' }).body, /password/)
  assert.match(failureText({ message: 'x', code: 'damaged' }).title, /can't be opened/)
  assert.match(failureText({ message: 'x', status: 503 }).body, /Try again/)
  assert.match(failureText(undefined).title, /no pages/)
})
