// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The Scroll layout (a vertical strip) with a keyboard or a TV remote: down and up move a little,
// page keys, space and a remote's channel keys most of a screen, Home and End to the ends. The
// strip is its own scrolling box, so the browser's own keys never reached it.

const PAGE = 0.85 // of the screen's height: a line of the last screen stays in view

export function stripMove(key: string, viewH: number): number | null {
  switch (key) {
    case 'ArrowDown': return 120
    case 'ArrowUp': return -120
    case 'PageDown': case ' ': case 'ChannelDown': return Math.round(viewH * PAGE)
    case 'PageUp': case 'ChannelUp': return -Math.round(viewH * PAGE)
    case 'Home': return -Infinity
    case 'End': return Infinity
    default: return null
  }
}
