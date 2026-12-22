// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
import assert from 'node:assert/strict'
import { test } from 'node:test'
import { WIDE, groupOf, guessRatio, keepsPicture, moveGroups, readAhead, spreads } from './layout.ts'

const A = (o) => new Map(Object.entries(o).map(([k, v]) => [Number(k), v]))

test('the cover is alone and the rest go in twos', () => {
  assert.deepEqual(spreads(6, A({})), [[0], [1, 2], [3, 4], [5]])
  assert.deepEqual(spreads(1, A({})), [[0]])
  assert.deepEqual(spreads(0, A({})), [])
  assert.deepEqual(spreads(2, A({})), [[0], [1]])
})

test('a page that is wider than tall is a spread of its own and leaves no gap', () => {
  const wide = A({ 3: 1.5 })
  assert.deepEqual(spreads(8, wide), [[0], [1, 2], [3], [4, 5], [6, 7]])
  // The pair before it is not broken to fill: a lone page stands alone.
  assert.deepEqual(spreads(5, A({ 2: 1.4 })), [[0], [1], [2], [3, 4]])
  assert.deepEqual(spreads(4, A({ 0: 1.6 })), [[0], [1, 2], [3]])
  // A page just under the limit is an ordinary one.
  assert.deepEqual(spreads(4, A({ 1: WIDE })), [[0], [1, 2], [3]])
})

test('groups are found, moved by and clamped', () => {
  const g = spreads(8, A({ 3: 1.5 }))
  assert.equal(groupOf(g, 0), 0)
  assert.equal(groupOf(g, 2), 1)
  assert.equal(groupOf(g, 3), 2)
  assert.equal(groupOf(g, 7), 4)
  assert.equal(moveGroups(g, 2, 1), 3)
  assert.equal(moveGroups(g, 3, -1), 1)
  assert.equal(moveGroups(g, 0, -1), 0)
  assert.equal(moveGroups(g, 7, 5), 6)
  assert.equal(moveGroups([], 0, 1), 0)
})

test('what is fetched ahead is the next groups and the one before', () => {
  const g = spreads(20, A({}))
  assert.deepEqual(readAhead(g, 0), [1, 2, 3, 4])
  const r = readAhead(g, 9)
  assert.deepEqual(r, [11, 12, 13, 14, 7, 8])
  assert.deepEqual(readAhead(g, 19), [17, 18])
})

test('the strip keeps pictures only near the page in view, and guesses the shape of one not seen', () => {
  assert.ok(keepsPicture(12, 0) && !keepsPicture(13, 0) && keepsPicture(0, 12) && !keepsPicture(0, 13))
  assert.equal(guessRatio(A({})), 0.7)
  assert.equal(guessRatio(A({ 0: 0.5, 1: 0.6, 2: 0.9 })), 0.6)
})
