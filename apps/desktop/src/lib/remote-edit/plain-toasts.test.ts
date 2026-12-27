/** The one-sentence toasts: each refusal says its own reason, and where the file is picks the words. */
import { beforeEach, describe, expect, it } from 'vitest'
import type { PutBackRefusal } from '#lib/ipc/bindings.js'
import { _setLocaleForTests } from '#lib/intl/locale.js'
import { clearAllToasts, getToasts } from '#lib/ui/toast/index.js'
import { NEXT_STEP_TOAST_MS } from '#lib/ui/toast/toast-store.svelte'
import { sayActionRefused, sayPutBackDone, sayPutBackRefused } from './plain-toasts'

const said = () => getToasts().map(({ content, level }) => ({ content, level }))

beforeEach(() => {
  _setLocaleForTests('en-US')
  clearAllToasts()
})

it.each([
  ['server', 'The original site.conf is back on the server.'],
  ['device', 'The original site.conf is back on the device.'],
  ['zip', 'The original site.conf is back in the zip.'],
] as const)('says where the original is back: %s', (place, content) => {
  sayPutBackDone({ fileName: 'site.conf', place })
  expect(said()).toEqual([{ content, level: 'success' }])
})

it.each<[PutBackRefusal['type'], string]>([
  ['noSuchEdit', 'This edit isn’t in Cmdr’s records anymore.'],
  ['alreadyUndone', 'The original is back already, or on its way.'],
  ['originalGone', 'Cmdr no longer has the version from before your edits, so there’s nothing to put back.'],
  ['fileGone', 'The file isn’t there anymore, so there’s nothing to put the original over.'],
  ['serverAway', 'Cmdr can’t reach the place this file is in right now. Connect to it, then try again.'],
  ['refused', 'The file stayed as it is. Give it another try in a moment.'],
  ['checkOver', 'Too much time passed since Cmdr looked at the file. Try again, and it’ll take a fresh look.'],
])('says the original didn’t go back, and why: %s', (type, why) => {
  sayPutBackRefused({ type })
  expect(said()).toEqual([{ content: `The original didn’t go back. ${why}`, level: 'warn' }])
})

it('keeps a refusal that names a next step up for longer, until the original is back', () => {
  sayPutBackRefused({ type: 'refused' })
  expect(getToasts()[0].timeoutMs).toBeLessThan(NEXT_STEP_TOAST_MS)
  sayPutBackRefused({ type: 'serverAway' })
  expect(getToasts().map(({ timeoutMs }) => timeoutMs)).toEqual([NEXT_STEP_TOAST_MS])
  sayPutBackDone({ fileName: 'site.conf', place: 'server' })
  expect(said()).toEqual([{ content: 'The original site.conf is back on the server.', level: 'success' }])
})

describe('a refused action', () => {
  it('is only news when the file’s editing is over, and a warning when files stayed behind', () => {
    sayActionRefused({ type: 'sessionOver' })
    sayActionRefused({ type: 'filesStayed' })
    expect(said()).toHaveLength(2)
    expect(said()).toEqual(
      expect.arrayContaining([
        { content: 'Cmdr isn’t editing that file anymore.', level: 'info' },
        { content: 'The files are still where they were. Try again, or move them yourself.', level: 'warn' },
      ]),
    )
  })

  it('says the same thing once, however often it’s pressed', () => {
    sayActionRefused({ type: 'filesStayed' })
    sayActionRefused({ type: 'filesStayed' })
    expect(said()).toHaveLength(1)
  })
})
