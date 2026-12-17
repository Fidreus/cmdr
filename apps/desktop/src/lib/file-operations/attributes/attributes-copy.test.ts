/**
 * The dialog's "nothing here can change" sentence for each answer: controls when anything can
 * change, the filesystem's reason, all links, unreadable items, and each way the read gave nothing.
 */

import { afterAll, beforeAll, describe, expect, it } from 'vitest'
import { _setLocaleForTests } from '#lib/intl/locale.js'
import { tString } from '#lib/intl/messages.svelte.js'
import type { AttributesOverview, AttributesSummary, AttributesUnavailable } from '#lib/ipc/bindings.js'
import { messageOfAnswer } from './attributes-copy'

beforeAll(() => {
  _setLocaleForTests('en-US')
})
afterAll(() => {
  _setLocaleForTests(null)
})

function read(fields: Partial<AttributesSummary>) {
  const attributes = { unavailable: null, files: 0, folders: 0, links: 0, unreadable: 0, ...fields }
  return { kind: 'read' as const, overview: { attributes } as AttributesOverview }
}

describe('messageOfAnswer', () => {
  it('says nothing when a file or folder can change', () => {
    expect(messageOfAnswer(read({ files: 1 }))).toBeNull()
    expect(messageOfAnswer(read({ folders: 2, links: 3, unreadable: 1 }))).toBeNull()
  })

  it.each<AttributesUnavailable>([
    'noPermissionsOnThisFilesystem',
    'throughOsMount',
    'readOnlyVolume',
    'unknownFilesystem',
    'notSupportedHere',
  ])('words the filesystem reason %s, ahead of any count', (reason) => {
    const message = messageOfAnswer(read({ unavailable: reason, files: 3 }))
    expect(message).toBe(tString(`fileOperations.attributes.unavailable.${reason}`))
    expect(message).not.toMatch(/fileOperations/)
  })

  it('says a read-only drive is read-only', () => {
    expect(messageOfAnswer(read({ unavailable: 'readOnlyVolume' }))).toBe(
      'This drive is read-only, so nothing here can change.',
    )
  })

  it('says links never change when every item is a link', () => {
    expect(messageOfAnswer(read({ links: 4 }))).toBe(
      'These are all links, and Cmdr never changes a link or what it points to.',
    )
  })

  it('counts the unreadable items, singular and plural, even beside links', () => {
    expect(messageOfAnswer(read({ unreadable: 1 }))).toBe('Cmdr couldn’t read 1 item, so it stays as it is.')
    expect(messageOfAnswer(read({ unreadable: 1200, links: 2 }))).toBe(
      'Cmdr couldn’t read 1,200 items, so they stay as they are.',
    )
  })

  it('words each read failure, with cancelled and internal as the generic one', () => {
    const failed = (
      failure: { type: 'timedOut' | 'volumeGone' | 'cancelled' } | { type: 'internal'; detail: string },
    ) => messageOfAnswer({ kind: 'failed', failure })
    expect(failed({ type: 'timedOut' })).toBe(tString('fileOperations.attributes.failed.timedOut'))
    expect(failed({ type: 'volumeGone' })).toBe(tString('fileOperations.attributes.failed.volumeGone'))
    const generic = tString('fileOperations.attributes.failed.internal')
    expect(failed({ type: 'internal', detail: 'task panicked' })).toBe(generic)
    expect(failed({ type: 'cancelled' })).toBe(generic)
    // The runtime's own words never reach a person.
    expect(generic).not.toMatch(/panicked/)
  })

  it('words rows that never settled and a press with nothing to act on', () => {
    expect(messageOfAnswer({ kind: 'unsettled' })).toBe(tString('fileOperations.attributes.failed.unsettled'))
    expect(messageOfAnswer({ kind: 'nothing' })).toBe(tString('fileOperations.attributes.failed.nothing'))
    expect(messageOfAnswer({ kind: 'unsettled' })).not.toBe(messageOfAnswer({ kind: 'nothing' }))
  })
})
