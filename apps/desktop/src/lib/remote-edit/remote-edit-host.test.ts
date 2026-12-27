/** The window's side end to end with the backend mocked: lists in, toasts, dialogs, and commands out. */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type {
  PutBackCheck,
  PutBackOutcome,
  RemoteEdit,
  RemoteEditListRequested,
  RemoteEditNotice,
  RemoteEditOpenEnded,
  RemoteEdits,
} from '#lib/ipc/bindings.js'
import { editFixture } from './edit-fixtures'

type Send<T> = (payload: T) => void
const b = vi.hoisted(() => ({
  changed: null as unknown,
  ended: null as unknown,
  notice: null as unknown,
  requested: null as unknown,
  list: vi.fn(),
  // eslint-disable-next-line cmdr/no-confusable-callback-params -- mirrors the real `stopRemoteEdit(sessionId, how)`
  stopRemoteEdit: vi.fn<(id: string, how: string) => Promise<void>>(() => Promise.resolve()),
  // eslint-disable-next-line cmdr/no-confusable-callback-params -- mirrors the real `resolveRemoteEditConflict`
  resolve: vi.fn<(id: string, conflict: number, answer: string) => Promise<void>>(() => Promise.resolve()),
  accept: vi.fn<(id: string, place: number) => Promise<void>>(() => Promise.resolve()),
  prepare: vi.fn(),
  confirm: vi.fn(),
  notify: vi.fn(),
  editorOpened: vi.fn(),
  editorRefused: vi.fn(),
  copyRefused: vi.fn(),
}))

vi.mock('#lib/tauri-commands/index.js', () => {
  const listen = (slot: 'changed' | 'ended' | 'notice' | 'requested') => (handler: unknown) => {
    b[slot] = handler
    return Promise.resolve(() => {
      b[slot] = null
    })
  }
  return {
    onRemoteEditsChanged: listen('changed'),
    onRemoteEditOpenEnded: listen('ended'),
    onRemoteEditNotice: listen('notice'),
    onRemoteEditListRequested: listen('requested'),
    listRemoteEdits: b.list,
    stopRemoteEdit: b.stopRemoteEdit,
    resolveRemoteEditConflict: b.resolve,
    acceptRemoteEditPlace: b.accept,
    preparePutBack: b.prepare,
    confirmPutBack: b.confirm,
    OpenPathFailure: class extends Error {},
  }
})
vi.mock('#lib/notifications/send-macos-notification.js', () => ({ sendMacosNotification: b.notify }))
vi.mock('#lib/text-editor/open-file-in-editor.js', () => ({
  reportEditorOpened: b.editorOpened,
  explainEditorRefusal: b.editorRefused,
}))
vi.mock('#lib/file-explorer/pane/opening/default-app-open.js', () => ({ explainCopyRefusal: b.copyRefused }))
vi.mock('#lib/file-explorer/navigation/navigate-and-select.js', () => ({ revealPathInBestPane: vi.fn() }))
vi.mock('#lib/file-compare/open-compare.js', () => ({ openCompareWindow: vi.fn() }))
vi.mock('#lib/settings/index.js', () => ({ getSetting: () => true }))
vi.mock('#lib/stores/volume-store.svelte.js', () => ({ getVolumes: () => [] }))

import { clearAllToasts, getToasts } from '#lib/ui/toast/index.js'
import { OPENING_TOAST_AFTER_MS, showRemoteEditList, startRemoteEdits, stopRemoteEdits } from './remote-edit-host'
import { answerConflict, runEditAction } from './remote-edit-actions'
import { askPutBack, closePutBack, confirmPutBackNow } from './put-back.svelte'
import { PutBackFailure } from './failures'
import { editMemory, remoteEditState } from './remote-edit-state.svelte'

const send = (sessions: RemoteEdit[], orphans: RemoteEdits['orphans'] = []): void => {
  ;(b.changed as Send<RemoteEdits>)({ sessions, orphans })
}
const said = (): string[] =>
  getToasts().map((toast) =>
    typeof toast.content === 'string' ? toast.content : ((toast.props?.message as string | undefined) ?? toast.id),
  )
const settle = async (): Promise<void> => {
  for (let i = 0; i < 6; i++) await Promise.resolve()
}

const SAVED = editFixture({ sessionId: 's1', canPutBack: true, status: { type: 'saved', at: 1_000 } })
const UNSENT = editFixture({
  sessionId: 's1',
  hasUnsent: true,
  status: { type: 'unsent', saves: 1, reason: 'manual' },
})

beforeEach(async () => {
  vi.useFakeTimers()
  vi.clearAllMocks()
  clearAllToasts()
  b.list.mockResolvedValue({ sessions: [], orphans: [] })
  await startRemoteEdits(() => undefined)
})

afterEach(() => {
  stopRemoteEdits()
  closePutBack()
  vi.useRealTimers()
})

describe('starting', () => {
  it('keeps a change that beat the first read', async () => {
    stopRemoteEdits()
    let answer: (edits: RemoteEdits) => void = () => {}
    b.list.mockReturnValue(new Promise<RemoteEdits>((resolve) => (answer = resolve)))
    const starting = startRemoteEdits(() => undefined)
    await settle()
    send([SAVED])
    answer({ sessions: [], orphans: [] })
    await starting
    expect(remoteEditState.sessions).toHaveLength(1)
  })

  it('stops listening when it’s torn down', () => {
    stopRemoteEdits()
    expect(b.changed).toBeNull()
    expect(remoteEditState.sessions).toEqual([])
  })
})

describe('opening', () => {
  const opening = editFixture({ sessionId: 's1', listed: false, status: { type: 'opening', done: 1, total: 9 } })
  const openingToasts = (): string[] =>
    getToasts()
      .filter((t) => t.id.startsWith('remote-edit-opening'))
      .map((t) => t.id)
  const ended = (outcome: RemoteEditOpenEnded['outcome']): void => {
    const { volumeId, path, fileName } = SAVED
    ;(b.ended as Send<RemoteEditOpenEnded>)({ volumeId, path, fileName, place: 'server', outcome })
  }
  const report = { outcome: 'opened', openedInName: null, otherEditorsInstalled: null } as const

  it('shares one toast between many downloads, until the last one is here', () => {
    const many = ['a', 'b', 'c', 'd'].map((sessionId) => ({ ...opening, sessionId }))
    send(many.slice(0, 3))
    vi.advanceTimersByTime(OPENING_TOAST_AFTER_MS)
    expect(openingToasts()).toHaveLength(3)
    send(many)
    vi.advanceTimersByTime(OPENING_TOAST_AFTER_MS)
    expect(openingToasts()).toEqual(['remote-edit-opening-many'])
    send(many.slice(0, 1))
    expect(openingToasts()).toEqual(['remote-edit-opening-many'])
    send([])
    expect(openingToasts()).toEqual([])
  })

  it('shows a toast only for a download that lasts, and takes it down', () => {
    send([opening])
    vi.advanceTimersByTime(OPENING_TOAST_AFTER_MS - 1)
    expect(openingToasts()).toEqual([])
    vi.advanceTimersByTime(1)
    expect(openingToasts()).toHaveLength(1)
    send([])
    expect(openingToasts()).toEqual([])
  })

  it('says nothing for a quick one', () => {
    send([opening])
    send([])
    vi.advanceTimersByTime(1_000)
    expect(getToasts()).toEqual([])
  })

  it('explains itself after F4 once per session, and reports the editor each time', () => {
    send([editFixture({ sessionId: 's1' })])
    ended({ type: 'openedInEditor', report })
    expect(said()).toEqual(['Editing site.conf from “demo-server”. Each save goes back to the server.'])
    clearAllToasts()
    ended({ type: 'openedInEditor', report })
    expect(said()).toEqual([])
    expect(b.editorOpened).toHaveBeenCalledTimes(2)
  })

  it('takes the explanation down once the file needs an answer', () => {
    send([editFixture({ sessionId: 's1' })])
    ended({ type: 'openedInEditor', report })
    send([editFixture({ sessionId: 's1', status: { type: 'waiting' } })])
    expect(said()).toHaveLength(1)
    send([editFixture({ sessionId: 's1', status: { type: 'refused', why: 'noPermission' } })])
    expect(said()).toEqual([])
  })

  it('says a file by hand waits', () => {
    send([editFixture({ sessionId: 's1', autoUpload: false })])
    ended({ type: 'openedInEditor', report })
    expect(said()[0]).toContain('Your saves wait until you upload them')
  })

  it('leaves an app that came up unsaid, and words every refusal', () => {
    ended({ type: 'opened' })
    expect(said()).toEqual([])
    ended({ type: 'notOpened', why: { type: 'gone' } })
    expect(said()).toEqual(['site.conf isn’t on the server anymore.'])
    ended({ type: 'notOpened', why: { type: 'editor', error: { type: 'timedOut' } } })
    expect(b.editorRefused).toHaveBeenCalledWith(SAVED.path, { type: 'timedOut' }, { volumeId: 'sftp-test' })
    ended({ type: 'notOpened', why: { type: 'app', error: { type: 'timedOut' } } })
    expect(b.copyRefused).toHaveBeenCalledOnce()
  })
})

const REOPEN =
  'If the file is open in your app, reopen it there before you save. The app may still show the old version.'

describe('stopping', () => {
  it('stops at once when the server has everything, and offers the original', () => {
    send([SAVED])
    runEditAction('stop', SAVED)
    expect(b.stopRemoteEdit).toHaveBeenCalledExactlyOnceWith('s1', 'uploadFirst')
    send([])
    expect(said()).toEqual(['Stopped editing site.conf.'])
    expect(getToasts()[0].props?.actions).toHaveLength(1)
  })

  it('asks when the server lacks a save, and takes the question down with the file', () => {
    send([UNSENT])
    runEditAction('stop', UNSENT)
    expect(b.stopRemoteEdit).not.toHaveBeenCalled()
    expect(remoteEditState.dialog).toEqual({ kind: 'stop', sessionId: 's1' })
    send([])
    expect(remoteEditState.dialog).toBeNull()
  })
})

describe('a conflict', () => {
  const conflict = (id: number): RemoteEdit =>
    editFixture({
      sessionId: 's1',
      hasUnsent: true,
      status: { type: 'conflict', conflict: id, server: { size: 1, modifiedAt: 1 }, about: 'edit' },
    })

  it('answers the version the person was shown', async () => {
    const shown = conflict(1)
    send([shown])
    send([conflict(2)])
    await answerConflict(shown, 1, 'replaceServers')
    expect(b.resolve).toHaveBeenCalledExactlyOnceWith('s1', 1, 'replaceServers')
  })

  it('says to reopen the file once the server’s version is here', () => {
    send([SAVED])
    editMemory.wishes = new Map([['s1', { wish: { type: 'useServers' }, moved: false, savedAt: 1_000 }]])
    send([{ ...SAVED, status: { type: 'clean' } }])
    expect(said()[0]).toMatch(new RegExp(`^You have the server’s version of site.conf now. .* ${REOPEN}$`))
  })

  it('closes its dialog once the conflict is over', () => {
    send([conflict(1)])
    runEditAction('resolve', conflict(1))
    expect(remoteEditState.dialog?.kind).toBe('conflict')
    send([SAVED])
    expect(remoteEditState.dialog).toBeNull()
  })
})

describe('a server that looks different', () => {
  const unrecognized = (place: number) => editFixture({ sessionId: 's1', status: { type: 'unrecognized', place } })

  it('is taken by a person’s word about what their row showed, not about what came since', () => {
    const shown = unrecognized(1)
    send([shown])
    send([unrecognized(2)])
    runEditAction('acceptPlace', shown)
    expect(b.accept).toHaveBeenCalledExactlyOnceWith('s1', 1)
  })
})

describe('putting the original back', () => {
  const check = (over: Partial<PutBackCheck> = {}): PutBackCheck => ({
    checkId: 'c1',
    fileName: 'site.conf',
    place: 'server',
    changed: null,
    hasUnsent: false,
    ...over,
  })
  const target = { type: 'operation', operationId: 'op-1' } as const

  it('asks with what the look found, then says it’s done and lets the log re-read', async () => {
    const done = vi.fn()
    b.prepare.mockResolvedValue(check())
    b.confirm.mockResolvedValue({ type: 'done' } satisfies PutBackOutcome)
    askPutBack(target, { done })
    expect(remoteEditState.putBack?.phase.type).toBe('checking')
    await settle()
    expect(remoteEditState.putBack?.phase).toEqual({ type: 'asking', check: check() })
    await confirmPutBackNow(check())
    expect(b.confirm).toHaveBeenCalledExactlyOnceWith('c1')
    expect(remoteEditState.putBack).toBeNull()
    expect(done).toHaveBeenCalledOnce()
    expect(said()).toEqual(['The original site.conf is back on the server.'])
  })

  it('says to reopen the file in the app while it’s still being edited', () => {
    send([SAVED])
    editMemory.wishes = new Map([['s1', { wish: { type: 'putBack' }, moved: false, savedAt: 1_000 }]])
    send([{ ...SAVED, status: { type: 'saved', at: 2_000 } }])
    expect(said()).toContain(`The original site.conf is back on the server. ${REOPEN}`)
  })

  it('asks again, with the new version, when the file changed meanwhile', async () => {
    const again = check({ checkId: 'c2', changed: { size: 5, modifiedAt: 6 } })
    b.prepare.mockResolvedValue(check())
    b.confirm.mockResolvedValue({ type: 'changedAgain', check: again } satisfies PutBackOutcome)
    askPutBack(target)
    await settle()
    await confirmPutBackNow(check())
    expect(remoteEditState.putBack?.phase).toEqual({ type: 'asking', check: again })
  })

  it('says why when it can’t', async () => {
    b.prepare.mockRejectedValue(new PutBackFailure({ type: 'originalGone' }))
    askPutBack(target)
    await settle()
    expect(remoteEditState.putBack?.phase).toEqual({ type: 'refused', why: { type: 'originalGone' } })
  })

  it('ignores a look the person closed', async () => {
    b.prepare.mockResolvedValue(check())
    askPutBack(target)
    closePutBack()
    await settle()
    expect(remoteEditState.putBack).toBeNull()
  })

  it('drops the wait for its end when the yes was refused', async () => {
    send([SAVED])
    b.prepare.mockResolvedValue(check())
    b.confirm.mockRejectedValue(new PutBackFailure({ type: 'serverAway' }))
    askPutBack({ type: 'session', sessionId: 's1' })
    await settle()
    await confirmPutBackNow(check())
    expect(editMemory.wishes.size).toBe(0)
    expect(remoteEditState.putBack?.phase.type).toBe('refused')
  })
})

describe('the list', () => {
  it('opens on the file a notice was about, and closes when nothing is left', () => {
    send([SAVED])
    ;(b.requested as Send<RemoteEditListRequested>)({ sessionId: 's1' })
    expect(remoteEditState).toMatchObject({ listOpen: true, listFocus: 's1' })
    send([])
    expect(remoteEditState.listOpen).toBe(false)
  })

  it('answers the command with nothing to show', () => {
    showRemoteEditList()
    expect(remoteEditState.listOpen).toBe(false)
    expect(said()).toEqual(['You’re not editing any files from servers, phones, or zips right now.'])
  })
})

it('sends each notice as a system notification', () => {
  ;(b.notice as Send<RemoteEditNotice>)({
    sessionId: 's1',
    fileName: 'site.conf',
    place: 'server',
    notice: { type: 'conflict' },
  })
  expect(b.notify).toHaveBeenCalledExactlyOnceWith({
    title: 'site.conf changed on the server',
    body: 'Your edit is safe, and nothing was overwritten. Choose what to do in Cmdr.',
  })
})

it('shows leftovers one at a time, until none is left', () => {
  const orphan = (id: string) => ({ orphanId: id, fileName: `${id}.conf`, fileCount: 1 })
  send([], [orphan('a'), orphan('b')])
  expect(said()).toHaveLength(1)
  expect(said()[0]).toContain('a.conf')
  send([], [orphan('b')])
  expect(said()[0]).toContain('b.conf')
  send([], [])
  expect(said()).toEqual([])
})
