/** Every state, refusal, and reason has words and the right buttons; the most urgent file wins the corner. */
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { _setLocaleForTests } from '#lib/intl/locale.js'
import { withPlatform } from '#lib/platform/test-platform.js'
import type { RemoteEditNoticeKind, RemoteEditStatus } from '#lib/ipc/bindings.js'
import type { MessageKey } from '#lib/intl/keys.gen.js'
import catalog from '#lib/intl/messages/en/remoteEdit.json'
import { editFixture, editFixtures } from './edit-fixtures'
import { placeKey } from './place-words'
import {
  chipWords,
  editActions,
  editChip,
  editStateWords,
  folderWords,
  notificationWords,
  notOpenedWords,
  putBackMayWorkLater,
  putBackRefusalWords,
  refusalWords,
  unsureWords,
} from './edit-words'

vi.mock('#lib/stores/volume-store.svelte.js', () => ({ getVolumes: () => [] }))

const NOW = new Date(2026, 11, 26, 15, 0).getTime()

beforeEach(() => {
  _setLocaleForTests('en-US')
  return withPlatform('macos')
})

function wordsOf(sessionId: string, serverName: string | null = 'demo-server') {
  const edit = editFixtures(NOW).find((one) => one.sessionId === sessionId)
  if (edit === undefined) throw new Error(`no fixture ${sessionId}`)
  return editStateWords(edit, { serverName, nowMs: NOW })
}

describe('a file’s state in words', () => {
  it.each([
    ['opening-unknown', 'plain', 'Downloading…'],
    ['clean', 'plain', 'Open, no changes yet'],
    ['settling', 'plain', 'Saved, uploading in a moment'],
    ['manual', 'attention', '3 saves not uploaded yet'],
    ['kept', 'attention', 'Not uploaded yet, kept from last time'],
    ['later', 'attention', 'Not uploaded yet, kept for later'],
    ['waiting', 'attention', 'Waiting for “demo-server”. Your edit is safe on this Mac.'],
    [
      'unrecognized',
      'attention',
      '“demo-server” looks different now, so your save is waiting. It may still be starting up, or be another server. Your edit is safe on this Mac.',
    ],
    ['conflict', 'attention', 'Changed on the server. Nothing was overwritten. Your edit is safe on this Mac.'],
    ['conflict-put-back', 'attention', 'Changed on the server, so the original didn’t go back.'],
    ['refused-gone', 'attention', 'This file isn’t on the server anymore. Your edit is safe on this Mac.'],
    [
      'refused-accessWouldChange',
      'attention',
      'Saving here would change who can open this file. Your edit is safe on this Mac.',
    ],
    ['refused-copyMissing', 'attention', 'The copy you were editing isn’t on this Mac anymore.'],
    ['reloading', 'plain', 'Updating your copy…'],
    ['ending', 'plain', 'Stopping…'],
  ])('%s', (sessionId, tone, text) => {
    expect(wordsOf(sessionId)).toMatchObject({ tone, text })
  })

  it('shows progress only while something moves, and none it doesn’t know', () => {
    expect(wordsOf('opening').progress).toBeCloseTo(61 / 214)
    expect(wordsOf('opening').text).toMatch(/^Downloading .+ of .+/)
    expect(wordsOf('opening-unknown').progress).toBeNull()
    expect(wordsOf('uploading').progress).toBeCloseTo(96 / 214)
    expect(wordsOf('saved').progress).toBeUndefined()
    const unknown = editFixture({ sessionId: 'a', status: { type: 'uploading', done: 0, total: 0 } })
    expect(editStateWords(unknown, { serverName: null, nowMs: NOW })).toMatchObject({
      text: 'Uploading to the server…',
      progress: null,
    })
  })

  it('names the time today and the date before that', () => {
    expect(wordsOf('saved').text).toMatch(/^On the server since .*2:59/)
    expect(wordsOf('saved-owner').text).toContain('2026')
  })

  it('speaks of “the server” while its name isn’t known', () => {
    expect(wordsOf('waiting', null).text).toBe('Waiting for the server. Your edit is safe on this Mac.')
  })

  it('never says “error” or “failed”, in any state', () => {
    for (const edit of editFixtures(NOW)) {
      const { text } = editStateWords(edit, { serverName: null, nowMs: NOW })
      expect(text, edit.sessionId).not.toBe('')
      expect(text, edit.sessionId).not.toMatch(/error|failed/i)
    }
  })

  it('promises the edit is safe only where there is one', () => {
    expect(refusalWords('noRoom', { hasUnsent: false, place: 'server' })).toBe('The server is out of space.')
    expect(refusalWords('noRoom', { hasUnsent: true, place: 'server' })).toContain('safe')
  })
})

describe('the server folder', () => {
  it('drops the scheme, account, and port, which the server’s name stands for', () => {
    expect(folderWords('sftp://test_user_1@testnas.local:22/srv/demo-site/site.conf')).toBe('/srv/demo-site')
    expect(folderWords('sftp://test_user_1@testnas.local:22/site.conf')).toBe('/')
  })
})

describe('the actions a row offers', () => {
  const actionsOf = (sessionId: string, canPutBack = true): string[] => {
    const edit = editFixtures(NOW).find((one) => one.sessionId === sessionId)
    return edit === undefined ? [] : editActions({ ...edit, canPutBack })
  }

  it.each([
    ['opening', ['cancelOpening']],
    ['clean', ['putBack', 'show', 'stop']],
    ['settling', ['putBack', 'show', 'stop']],
    ['uploading', ['show', 'stop']],
    ['saved', ['putBack', 'show', 'stop']],
    ['manual', ['uploadNow', 'putBack', 'show', 'stop']],
    ['waiting', ['uploadNow', 'putBack', 'show', 'stop']],
    ['device-waiting', ['uploadNow', 'putBack', 'show', 'stop']],
    ['zip-waiting', ['uploadNow', 'putBack', 'show', 'stop']],
    ['unrecognized', ['acceptPlace', 'putBack', 'show', 'stop']],
    ['conflict', ['resolve', 'show', 'stop']],
    ['refused-noPermission', ['tryAgain', 'putBack', 'show', 'stop']],
    ['refused-gone', ['saveAsNew', 'putBack', 'show', 'stop']],
    ['refused-accessWouldChange', ['saveAsNew', 'tryAgain', 'putBack', 'show', 'stop']],
    ['zip-refused-accessWouldChange', ['tryAgain', 'putBack', 'show', 'stop']],
    ['refused-copyMissing', ['putBack', 'show', 'stop']],
    ['reloading', ['show']],
    ['ending', ['show']],
  ])('%s', (sessionId, actions) => {
    expect(actionsOf(sessionId)).toEqual(actions)
  })

  it('offers no undo where there’s nothing to undo', () => {
    expect(actionsOf('saved', false)).toEqual(['show', 'stop'])
  })
})

describe('the corner item', () => {
  const withStatus = (type: string) =>
    editFixtures(NOW).filter((edit) => edit.status.type === type && edit.place === 'server')

  it('is gone when nothing is listed', () => {
    expect(editChip([])).toBeNull()
  })

  it('lets the most urgent file win: conflict, unsent, waiting, uploading, then editing', () => {
    const order: [RemoteEditStatus['type'], string][] = [
      ['clean', 'editing'],
      ['uploading', 'uploading'],
      ['waiting', 'waiting'],
      ['unsent', 'unsent'],
      ['conflict', 'conflict'],
    ]
    const listed = []
    for (const [type, kind] of order) {
      listed.unshift(...withStatus(type))
      expect(editChip(listed)?.kind).toBe(kind)
      expect(editChip([...listed].reverse())?.kind).toBe(kind)
    }
  })

  it('counts a refusal as edits that aren’t uploaded, and a server that looks different', () => {
    expect(editChip(withStatus('unrecognized'))).toEqual({ kind: 'unsent', attention: true })
    expect(editChip(withStatus('refused'))).toEqual({ kind: 'unsent', attention: true })
  })

  it('says how many only while all is well', () => {
    expect(chipWords('editing', 1)).toBe('Editing 1 file')
    expect(chipWords('editing', 2)).toBe('Editing 2 files')
    expect(chipWords('conflict', 2)).toBe('Changed elsewhere')
  })

  it('names no place, since it can speak of several at once', () => {
    for (const kind of ['editing', 'uploading', 'unsent', 'waiting', 'conflict'] as const) {
      expect(chipWords(kind, 2)).not.toMatch(/server|upload|device|zip/i)
    }
  })
})

describe('why something didn’t happen', () => {
  it('gives each unopened file its own reason', () => {
    const reasons = [
      { type: 'tooLarge', size: 3_000_000_000, limit: 2_147_483_648 },
      { type: 'noLocalRoom' },
      { type: 'gone' },
      { type: 'notAFile' },
      { type: 'noPermission' },
      { type: 'serverAway' },
      { type: 'unreadable' },
      { type: 'passwordProtected' },
    ] as const
    for (const place of ['server', 'device', 'zip'] as const) {
      const said = reasons.map((why) => notOpenedWords(why, { fileName: 'site.conf', place }))
      expect(new Set(said).size).toBe(reasons.length)
      for (const text of said) expect(text).toContain('site.conf')
    }
  })

  it('gives each refused put-back its own reason, and a second try only where one can help', () => {
    const types = [
      'noSuchEdit',
      'alreadyUndone',
      'originalGone',
      'fileGone',
      'serverAway',
      'refused',
      'checkOver',
    ] as const
    expect(new Set(types.map((type) => putBackRefusalWords({ type }))).size).toBe(types.length)
    expect(types.filter((type) => putBackMayWorkLater({ type }))).toEqual(['serverAway', 'refused', 'checkOver'])
  })

  it('words each notice', () => {
    const about = (notice: RemoteEditNoticeKind) => ({ fileName: 'site.conf', place: 'server' as const, notice })
    expect(notificationWords(about({ type: 'switchedToManual' })).title).toContain('site.conf')
    expect(notificationWords(about({ type: 'conflict' })).title).toBe('site.conf changed on the server')
    expect(notificationWords(about({ type: 'unrecognized' })).title).toBe('site.conf is waiting to be saved')
    const bodies = (['server', 'device', 'zip'] as const).map(
      (place) => notificationWords({ ...about({ type: 'unrecognized' }), place }).body,
    )
    expect(bodies).toEqual([
      expect.stringMatching(/^The server looks different now\./),
      expect.stringMatching(/^The device looks different now,/),
      expect.stringMatching(/^The place the zip is in looks different now\./),
    ])
    expect(notificationWords(about({ type: 'emptied' })).title).toBe('site.conf is empty now')
    expect(notificationWords(about({ type: 'refused', why: 'noRoom' })).body).toContain('out of space')
  })
})

/** A phone is no server, and nothing uploads to one. */
describe('a file on a device', () => {
  const onDevice = editFixtures(NOW).filter((edit) => edit.place === 'device')

  it('never speaks of a server or an upload, in any state', () => {
    expect(onDevice.length).toBeGreaterThan(10)
    for (const edit of onDevice) {
      const { text } = editStateWords(edit, { serverName: edit.serverName, nowMs: NOW })
      expect(text, edit.sessionId).not.toMatch(/server|upload|download/i)
    }
  })

  it.each([
    ['device-settling', 'Saved, going to the device in a moment'],
    ['device-manual', '3 saves not on the device yet'],
    ['device-waiting', 'Waiting for the device. Your edit is safe on this Mac.'],
    ['device-refused-noRoom', 'The device is out of space. Your edit is safe on this Mac.'],
    ['device-refused-noLocalRoom', 'This Mac is too full to get your save ready. Your edit is safe on this Mac.'],
  ])('%s', (sessionId, text) => {
    expect(wordsOf(sessionId, null).text).toBe(text)
  })
})

describe('what a save may have changed besides the content', () => {
  it('asks the person to check the file, or the zip it is in', () => {
    expect(unsureWords('server')).toContain('who can open this file')
    expect(unsureWords('zip')).toContain('who can open the zip')
  })
})

/** A zip on this computer has no server, and nothing uploads. */
describe('a file inside a zip', () => {
  const inZip = editFixtures(NOW).filter((edit) => edit.place === 'zip')

  it('never speaks of a server or an upload, in any state', () => {
    expect(inZip.length).toBeGreaterThan(10)
    for (const edit of inZip) {
      const { text } = editStateWords(edit, { serverName: edit.serverName, nowMs: NOW })
      expect(text, edit.sessionId).not.toMatch(/server|upload|download/i)
    }
  })

  it.each([
    ['zip-settling', 'Saved, going into the zip in a moment'],
    ['zip-manual', '3 saves not in the zip yet'],
    ['zip-waiting', 'Waiting until Cmdr can reach “demo-site.zip” again. Your edit is safe on this Mac.'],
    ['zip-conflict', 'Changed in the zip. Nothing was overwritten. Your edit is safe on this Mac.'],
    ['zip-refused-accessWouldChange', 'Saving here would change who can open the zip. Your edit is safe on this Mac.'],
    ['zip-refused-gone', 'This file isn’t in the zip anymore. Your edit is safe on this Mac.'],
    [
      'zip-refused-zipGone',
      'The zip isn’t where it was. Put it back there, then try again. Your edit is safe on this Mac.',
    ],
  ])('%s', (sessionId, text) => {
    expect(wordsOf(sessionId, 'demo-site.zip').text).toBe(text)
  })

  it('offers another try once the zip may be back', () => {
    const gone = inZip.find((edit) => edit.sessionId === 'zip-refused-zipGone')
    expect(gone && editActions(gone)).toEqual(['tryAgain', 'show', 'stop'])
  })
})

describe('placeKey', () => {
  const texts = Object.entries(catalog).filter((entry): entry is [string, string] => typeof entry[1] === 'string')
  const isPlaces = (key: string) => /^remoteEdit\.(device|zip)\./.test(key)
  const said = (text: string) => text.replaceAll(/\{(hasServer|server)\b/g, '')

  it('has a sentence for a device and one for a zip wherever the plain one speaks of a server or an upload', () => {
    // It names all three places.
    const readsRightForAll = new Set(['remoteEdit.toast.nothing'])
    for (const [key, text] of texts) {
      if (isPlaces(key) || readsRightForAll.has(key) || !/\bserver|upload|download/i.test(said(text))) continue
      expect(placeKey(key as MessageKey, 'device'), key).toMatch(/^remoteEdit\.device\./)
      expect(placeKey(key as MessageKey, 'zip'), key).toMatch(/^remoteEdit\.zip\./)
    }
  })

  it('never answers with a sentence about another place', () => {
    for (const [key, text] of texts.filter(([key]) => isPlaces(key))) {
      const other = key.startsWith('remoteEdit.zip.')
        ? /\bserver|upload|download|device/i
        : /\bserver|upload|download|\bzip/i
      expect(said(text), key).not.toMatch(other)
    }
  })

  it('uses every sentence the catalog has for a place', () => {
    const used = new Set(
      texts.flatMap(([key]) => [placeKey(key as MessageKey, 'device'), placeKey(key as MessageKey, 'zip')]),
    )
    expect(texts.map(([key]) => key).filter((key) => !used.has(key as MessageKey) && isPlaces(key))).toEqual([])
  })
})
