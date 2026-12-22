// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The Scroll layout with a keyboard or a TV remote: how far each key moves the strip.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { stripMove } from './stripKeys.ts'

test('down and up move by a little, page keys and space by most of a screen', () => {
  assert.equal(stripMove('ArrowDown', 800), 120)
  assert.equal(stripMove('ArrowUp', 800), -120)
  assert.equal(stripMove('PageDown', 800), 680)
  assert.equal(stripMove(' ', 800), 680)
  assert.equal(stripMove('PageUp', 800), -680)
})

test('a remote\'s channel keys turn a screen too, Home and End go to the ends', () => {
  assert.equal(stripMove('ChannelDown', 1000), 850)
  assert.equal(stripMove('ChannelUp', 1000), -850)
  assert.equal(stripMove('Home', 800), -Infinity)
  assert.equal(stripMove('End', 800), Infinity)
})

test('left, right and other keys are not the strip\'s', () => {
  for (const k of ['ArrowLeft', 'ArrowRight', 'Enter', 'a']) assert.equal(stripMove(k, 800), null)
})
