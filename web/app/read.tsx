// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The reader view (views.read in witty.json): the host opens it for a comic, and it draws the comic.
import '@wittywilla/wittyink/kit.css'
import { HostContext, adaptHost } from '@wittywilla/wittyink'
import { createRoot } from 'react-dom/client'
import { connect } from '../witty.js'
import { readerHost } from '../witty-reader.js'
import ComicReader from './ComicReader'
import { choicesOf, personSettings } from './own.js'

const root = createRoot(document.getElementById('root')!)
try {
  const witty = await connect()
  const host = await adaptHost(witty as never, (await readerHost(witty)) as never)
  Object.assign(host, { choices: choicesOf(host.settings), personSettings: await personSettings(witty) })
  document.title = host.book.title
  root.render(
    <HostContext.Provider value={host}>
      <ComicReader />
    </HostContext.Provider>,
  )
} catch (e) {
  // Not opened by a host for a book, or the host is gone: say so in words, never a blank page.
  root.render(
    <div className="reader center" role="alert">
      <div className="comic-missing whole">
        <b>This comic can't be opened here</b>
        <span>{e instanceof Error ? e.message : 'The reader could not start.'}</span>
      </div>
    </div>,
  )
}
