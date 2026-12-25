// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors
// The reader view (views.read in witty.json): the host opens it for a comic, and it draws the comic.
import '@wittywilla/wittyink/kit.css'
import { HostContext, adaptHost } from '@wittywilla/wittyink'
import { createRoot } from 'react-dom/client'
import { connect } from '../witty.js'
import { readerHost } from '../witty-reader.js'
import ComicReader from './ComicReader'
import { Failed } from './failed'
import { choicesOf, personSettings } from './own.js'
import { keepPlace } from './place'
import { failureText, type Failure } from './prefs'
import { listen } from './remote'

const root = createRoot(document.getElementById('root')!)
let witty: Awaited<ReturnType<typeof connect>> | undefined

/** Opens the comic, or says why it can't be and lets the person try again: never a blank page. */
async function open() {
  let format = ''
  try {
    if (!witty) {
      witty = await connect()
      listen(witty as never)
      document.documentElement.classList.toggle('tv-mode', witty.hello.device === 'tv')
    }
    format = String(witty.params?.format ?? '')
    const { call } = witty
    const base = await keepPlace((op, args) => call(op, args), String(witty.params?.item ?? ''), await readerHost(witty))
    const host = await adaptHost(witty as never, base as never)
    if (host.failure || !host.comic?.pages) throw Object.assign(new Error('no pages'), { problem: host.failure ?? { code: 'empty', message: '' } })
    Object.assign(host, { choices: choicesOf(host.settings), personSettings: await personSettings(witty) })
    document.title = host.book.title
    root.render(<HostContext.Provider value={host}><ComicReader /></HostContext.Provider>)
  } catch (e) {
    const problem = (e as { problem?: Failure }).problem ?? { message: e instanceof Error ? e.message : '' }
    const w = witty
    // A format without a reader stays without one: there is nothing to try again.
    const never = problem.code === 'WM4015' || problem.code === 'WM4019'
    root.render(<Failed {...failureText(problem, format)} retry={never ? undefined : () => { root.render(<div className="spinner" role="status" aria-label="Opening the comic" />); void open() }} close={w && (() => void w.close())} />)
  }
}
void open()
