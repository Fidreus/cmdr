/**
 * The error notice as rendered: the sentence the person reads, then the raw detail in a quieter
 * line below it.
 *
 * A store failure's detail is Cmdr's own (SQLite's words, in English), so it carries the app's
 * "Technical details" label: without it, a line like "database is locked" reads as a second,
 * scarier sentence. A provider's detail is the provider's own wording of what to fix, and stays
 * unlabeled.
 */

import { describe, it, expect, afterEach } from 'vitest'
import { mount, unmount } from 'svelte'
import AskCmdrMessage from './AskCmdrMessage.svelte'
import type { RailMessage } from './ask-cmdr-messages'

let host: HTMLElement | null = null
let component: Record<string, unknown> | null = null

function render(message: RailMessage): HTMLElement {
  host = document.createElement('div')
  document.body.appendChild(host)
  component = mount(AskCmdrMessage, { target: host, props: { message, revealPath: () => Promise.resolve() } })
  return host
}

function detailLines(target: HTMLElement): string[] {
  return [...target.querySelectorAll('.error-detail')].map((line) => line.textContent.trim())
}

afterEach(() => {
  if (component) void unmount(component)
  host?.remove()
  host = null
  component = null
})

describe('an error notice’s detail line', () => {
  it('labels a store failure’s detail as technical details, in the same quiet style', () => {
    const target = render({ kind: 'error', errorKind: 'store', detail: 'database is locked' })

    expect(detailLines(target)).toEqual(['Technical details', 'database is locked'])
  })

  it('leaves a provider’s own wording unlabeled', () => {
    const target = render({ kind: 'error', errorKind: 'provider', detail: 'HTTP 404: This model is unavailable.' })

    expect(detailLines(target)).toEqual(['HTTP 404: This model is unavailable.'])
  })

  it('shows no label when a store failure carries no detail', () => {
    const target = render({ kind: 'error', errorKind: 'store' })

    expect(detailLines(target)).toEqual([])
  })
})
