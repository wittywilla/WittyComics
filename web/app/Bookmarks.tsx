// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The person's bookmarks in a comic, each with what they wrote about the page: go to one, write on it,
// remove it, or save them all as a file.
import { useRef, useState } from 'react'
import { IconClose, type Ann } from '@wittywilla/wittyink'

/** The most a note may say, as the module keeps it. */
const NOTE_MAX = 2000

type Props = { anns: Ann[]; open: (page: number) => void; note: (a: Ann, text: string) => void; remove: (a: Ann) => void }

export function Bookmarks({ anns, open, note, remove }: Props) {
  if (!anns.length) {
    return (
      <div className="rd-empty">
        <b>No bookmarks yet</b>
        <p>Bookmark a page to find it again, and write a note about it here.</p>
      </div>
    )
  }
  return (
    <ul className="comic-marks">
      {anns.map((a) => (
        <li key={a.id}>
          <button type="button" className="btn sm" onClick={() => open(a.chapter)}>Page {a.chapter + 1}</button>
          <Note a={a} save={(text) => note(a, text)} />
          <button type="button" className="ibtn sm" aria-label={`Remove the bookmark on page ${a.chapter + 1}`} title="Remove" onClick={() => remove(a)}><IconClose size={16} /></button>
        </li>
      ))}
    </ul>
  )
}

/** What the person wrote: kept when they leave the field or press Enter. */
function Note({ a, save }: { a: Ann; save: (text: string) => void }) {
  const [text, setText] = useState(a.note)
  const kept = useRef(a.note)
  const keep = () => { const t = text.trim(); if (t !== kept.current) { kept.current = t; save(t) } }
  return (
    <input className="input" value={text} maxLength={NOTE_MAX} placeholder="Add a note" aria-label={`Note on page ${a.chapter + 1}`}
      onChange={(e) => setText(e.target.value)} onBlur={keep} onKeyDown={(e) => { if (e.key === 'Enter') keep() }} />
  )
}
