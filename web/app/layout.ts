// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// Which pages are shown together. The cover is alone; a page that is wider than it is tall is a
// spread already and is alone; the others go in twos, so a two-page spread is never two halves of
// different scenes, and a wide page never leaves a gap beside it. A page whose shape isn't known yet
// counts as an ordinary one.

/** How much wider than tall a page is when it is taken for a spread of its own. */
export const WIDE = 1.15

/** Pages by number: width over height, for the ones that have been seen. */
export type Aspects = ReadonlyMap<number, number>

export const isWide = (aspects: Aspects, n: number) => (aspects.get(n) ?? 0) > WIDE

/** Every group of pages, in reading order (page numbers from 0, each group at most two). */
export function spreads(pages: number, aspects: Aspects): number[][] {
  const out: number[][] = []
  let i = 0
  while (i < pages) {
    if (i === 0 || isWide(aspects, i) || i + 1 >= pages || isWide(aspects, i + 1)) out.push([i++])
    else { out.push([i, i + 1]); i += 2 }
  }
  return out
}

/** The index of the group page `n` is in. */
export function groupOf(groups: number[][], n: number): number {
  let lo = 0, hi = groups.length - 1
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1
    if (groups[mid][0] <= n) lo = mid; else hi = mid - 1
  }
  return lo
}

/** The first page of the group `by` groups from the one `n` is in (clamped to the comic). */
export function moveGroups(groups: number[][], n: number, by: number): number {
  const i = Math.max(0, Math.min(groups.length - 1, groupOf(groups, n) + by))
  return groups[i]?.[0] ?? 0
}

/** The pages worth fetching before they are wanted, from the one shown: the next few, and the one before. */
export function readAhead(groups: number[][], n: number, count = 3): number[] {
  const i = groupOf(groups, n)
  const out: number[] = []
  for (let g = i + 1; g < groups.length && out.length < count + 1; g++) out.push(...groups[g])
  if (i > 0) out.push(...groups[i - 1])
  return out
}

/** The pages that keep their picture in the strip: those near the one in view. The others keep only their place. */
export function keepsPicture(n: number, page: number, reach = 12): boolean {
  return Math.abs(n - page) <= reach
}

/** How tall a page of the strip is, as a ratio, before it has been seen: the middle of those that have. */
export function guessRatio(aspects: Aspects, fallback = 0.7): number {
  const v = [...aspects.values()].filter((a) => a > 0).sort((a, b) => a - b)
  return v.length ? v[v.length >> 1] : fallback
}
