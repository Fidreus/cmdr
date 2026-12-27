/**
 * Each button's command, what's remembered before it goes out, and what a refusal says. The IPC
 * bindings are the mocked edge, so a refusal travels from the wire to the toast as it does live.
 */
import { beforeEach, describe, expect, it, vi, type Mock } from 'vitest'
import type { RemoteEdit, RemoteEditConflictAnswer, RemoteEditStop } from '#lib/ipc/bindings.js'
import type { ExplorerAPI } from '../../routes/(main)/explorer-api'
import type { EditWish } from './edit-news'

type Command = (...args: unknown[]) => Promise<unknown>

const { ipc, openCompareWindow, reveal, focusHome, warn } = vi.hoisted(() => ({
  ipc: {
    uploadRemoteEditNow: vi.fn<Command>(),
    setRemoteEditAutoUpload: vi.fn<Command>(),
    resolveRemoteEditConflict: vi.fn<Command>(),
    saveRemoteEditAsCopy: vi.fn<Command>(),
    compareRemoteEdit: vi.fn<Command>(),
    preparePutBack: vi.fn<Command>(),
    stopRemoteEdit: vi.fn<Command>(),
    showRemoteEditOrphan: vi.fn<Command>(),
    trashRemoteEditOrphan: vi.fn<Command>(),
  },
  openCompareWindow: vi.fn(),
  reveal: vi.fn(),
  focusHome: vi.fn(),
  warn: vi.fn(),
}))

vi.mock('#lib/ipc/bindings.js', () => ({ commands: ipc, events: {} }))
vi.mock('#lib/tauri-commands/index.js', () => vi.importActual('#lib/tauri-commands/remote-edit.js'))
vi.mock('#lib/file-compare/open-compare.js', () => ({ openCompareWindow }))
vi.mock('#lib/file-explorer/navigation/navigate-and-select.js', () => ({ revealPathInBestPane: reveal }))
vi.mock('#lib/ui/focus-restore.js', () => ({ focusHome }))
vi.mock('#lib/stores/volume-store.svelte.js', () => ({ getVolumes: () => [] }))
vi.mock('#lib/logging/logger.js', () => ({
  getAppLogger: () => ({ debug: vi.fn(), info: vi.fn(), warn, error: vi.fn() }),
}))

import { _setLocaleForTests } from '#lib/intl/locale.js'
import { clearAllToasts, getToasts } from '#lib/ui/toast/index.js'
import { editFixture } from './edit-fixtures'
import {
  answerConflict,
  compareVersions,
  runEditAction,
  setAutoUpload,
  setRemoteEditExplorer,
  showOrphan,
  stopEditing,
  trashOrphan,
  uploadNow,
} from './remote-edit-actions'
import {
  adoptEdits,
  editMemory,
  openRemoteEditList,
  remoteEditState,
  resetRemoteEdits,
} from './remote-edit-state.svelte'

const OK = { status: 'ok', data: null }
const refusal = (type: 'sessionOver' | 'filesStayed') => ({ status: 'error', error: { type } })
const said = () => getToasts().map((toast) => toast.content)
const wishNow = (): EditWish | undefined => editMemory.wishes.get('s1')?.wish

const EDIT = editFixture({ sessionId: 's1' })
const UNSENT = editFixture({
  sessionId: 's1',
  hasUnsent: true,
  status: { type: 'unsent', saves: 1, reason: 'manual' },
})
const conflictAbout = (about: 'edit' | 'putBack'): RemoteEdit =>
  editFixture({
    sessionId: 's1',
    hasUnsent: true,
    status: { type: 'conflict', conflict: 7, server: { size: 1, modifiedAt: 1 }, about },
  })

/** Answers `command` with success, and tells which wish was already there when it went out. */
function wishSeenBy(command: Mock<Command>): () => EditWish | undefined {
  let seen: EditWish | undefined
  command.mockImplementation(() => {
    seen = wishNow()
    return Promise.resolve(OK)
  })
  return () => seen
}

beforeEach(() => {
  _setLocaleForTests('en-US')
  vi.clearAllMocks()
  for (const command of Object.values(ipc)) command.mockReset().mockResolvedValue(OK)
  resetRemoteEdits()
  clearAllToasts()
  setRemoteEditExplorer(() => undefined)
  adoptEdits([EDIT], [])
  openRemoteEditList()
})

describe('a row’s buttons', () => {
  it.each(['uploadNow', 'tryAgain'] as const)('%s uploads, and leaves the list up', (action) => {
    runEditAction(action, EDIT)
    expect(ipc.uploadRemoteEditNow).toHaveBeenCalledExactlyOnceWith('s1')
    expect(remoteEditState.listOpen).toBe(true)
  })

  it('saves as a new file, remembering that before the command goes out', () => {
    const seen = wishSeenBy(ipc.saveRemoteEditAsCopy)
    runEditAction('saveAsNew', EDIT)
    expect(ipc.saveRemoteEditAsCopy).toHaveBeenCalledExactlyOnceWith('s1')
    expect(seen()).toEqual({ type: 'saveNew', fileName: 'site.conf' })
  })

  it('cancels a download without a word about it afterwards', () => {
    runEditAction('cancelOpening', EDIT)
    expect(ipc.stopRemoteEdit).toHaveBeenCalledExactlyOnceWith('s1', 'trashEdit')
    expect(wishNow()).toBeUndefined()
  })

  it('opens the conflict’s question in the list’s place', () => {
    runEditAction('resolve', conflictAbout('edit'))
    expect(remoteEditState).toMatchObject({ listOpen: false, dialog: { kind: 'conflict', sessionId: 's1' } })
    expect(ipc.resolveRemoteEditConflict).not.toHaveBeenCalled()
  })

  it('asks before it puts the original back', () => {
    ipc.preparePutBack.mockReturnValue(new Promise(() => {}))
    runEditAction('putBack', EDIT)
    expect(remoteEditState.listOpen).toBe(false)
    expect(remoteEditState.putBack).toMatchObject({ fileName: 'site.conf', phase: { type: 'checking' } })
    expect(ipc.preparePutBack).toHaveBeenCalledExactlyOnceWith({ type: 'session', sessionId: 's1' })
  })

  it('shows the file in a pane, and hands the keyboard back to it', async () => {
    const explorer = {} as ExplorerAPI
    setRemoteEditExplorer(() => explorer)
    runEditAction('show', EDIT)
    expect(remoteEditState.listOpen).toBe(false)
    expect(reveal).toHaveBeenCalledExactlyOnceWith(explorer, { path: EDIT.path, kind: 'file' })
    await vi.waitFor(() => {
      expect(focusHome).toHaveBeenCalledOnce()
    })
  })

  it('stops at once with nothing unsent, and the list stays up', () => {
    runEditAction('stop', EDIT)
    expect(ipc.stopRemoteEdit).toHaveBeenCalledExactlyOnceWith('s1', 'uploadFirst')
    expect(remoteEditState).toMatchObject({ listOpen: true, dialog: null })
  })

  it('asks before it stops with something unsent', () => {
    runEditAction('stop', UNSENT)
    expect(ipc.stopRemoteEdit).not.toHaveBeenCalled()
    expect(remoteEditState).toMatchObject({ listOpen: false, dialog: { kind: 'stop', sessionId: 's1' } })
  })
})

describe('answering a conflict', () => {
  it.each<[RemoteEditConflictAnswer, 'edit' | 'putBack', EditWish | undefined]>([
    ['saveMineAsCopy', 'edit', { type: 'saveCopy', fileName: 'site.conf' }],
    ['useServers', 'edit', { type: 'useServers' }],
    // The row says it's saved, so there's no toast to wait for.
    ['replaceServers', 'edit', undefined],
    ['replaceServers', 'putBack', { type: 'putBack' }],
    ['dropPutBack', 'putBack', undefined],
  ])('%s about %s closes the question and remembers its end first', async (answer, about, wish) => {
    const seen = wishSeenBy(ipc.resolveRemoteEditConflict)
    remoteEditState.dialog = { kind: 'conflict', sessionId: 's1' }
    await answerConflict(conflictAbout(about), 7, answer)
    expect(remoteEditState.dialog).toBeNull()
    expect(ipc.resolveRemoteEditConflict).toHaveBeenCalledExactlyOnceWith('s1', 7, answer)
    expect(seen()).toEqual(wish)
  })

  it('compares the person’s version with the server’s, in that order', async () => {
    const mine = { path: '/mine' }
    const server = { path: '/server' }
    ipc.compareRemoteEdit.mockResolvedValue({ status: 'ok', data: { mine, server } })
    await compareVersions({ sessionId: 's1', place: 'zip' })
    expect(openCompareWindow).toHaveBeenCalledExactlyOnceWith(
      { ...mine, version: 'mine' },
      { ...server, version: 'zip' },
    )
  })

  it('answers “Upload now” while the server is away, whose row won’t change', () => {
    runEditAction('uploadNow', editFixture({ sessionId: 's1', status: { type: 'waiting' }, hasUnsent: true }))
    expect(ipc.uploadRemoteEditNow).toHaveBeenCalledExactlyOnceWith('s1')
    expect(said()).toEqual(['Trying “demo-server” again. Your edit uploads as soon as it answers.'])
  })

  it('opens no compare window when the editing is over', async () => {
    ipc.compareRemoteEdit.mockResolvedValue(refusal('sessionOver'))
    await compareVersions({ sessionId: 's1', place: 'server' })
    expect(openCompareWindow).not.toHaveBeenCalled()
    expect(said()).toEqual(['Cmdr isn’t editing that file anymore.'])
  })
})

describe('stopping', () => {
  it.each<[string, RemoteEdit, RemoteEditStop, { trashed: boolean; offersPutBack: boolean }]>([
    ['nothing was ever saved', EDIT, 'uploadFirst', { trashed: false, offersPutBack: false }],
    ['an earlier save landed', { ...EDIT, canPutBack: true }, 'uploadFirst', { trashed: false, offersPutBack: true }],
    ['the first save goes up on the way out', UNSENT, 'uploadFirst', { trashed: false, offersPutBack: true }],
    [
      'it goes up, but the original was too big to keep',
      { ...UNSENT, original: 'tooBig' },
      'uploadFirst',
      { trashed: false, offersPutBack: false },
    ],
    ['the only save goes to the Trash', UNSENT, 'trashEdit', { trashed: true, offersPutBack: false }],
  ])('offers the original only where there’s one to put back: %s', async (_, edit, how, wish) => {
    const seen = wishSeenBy(ipc.stopRemoteEdit)
    await stopEditing(edit, how)
    expect(ipc.stopRemoteEdit).toHaveBeenCalledExactlyOnceWith('s1', how)
    expect(seen()).toEqual({ type: 'stop', ...wish })
  })
})

describe('a command that didn’t work', () => {
  it('says why, and stops waiting for an end that won’t come', async () => {
    ipc.stopRemoteEdit.mockResolvedValue(refusal('filesStayed'))
    await stopEditing(UNSENT, 'trashEdit')
    expect(said()).toEqual(['The files are still where they were. Try again, or move them yourself.'])
    expect(wishNow()).toBeUndefined()
  })

  it('goes to the log when it got no answer at all', async () => {
    ipc.uploadRemoteEditNow.mockRejectedValue(new Error('no answer'))
    await uploadNow('s1')
    expect(said()).toEqual([])
    expect(warn).toHaveBeenCalledOnce()
  })
})

it('switches one file’s automatic uploads', async () => {
  await setAutoUpload('s1', false)
  expect(ipc.setRemoteEditAutoUpload).toHaveBeenCalledExactlyOnceWith('s1', false)
})

describe('a leftover from an earlier run', () => {
  it('is shown, or moved to the Trash', async () => {
    await showOrphan('o1')
    expect(ipc.showRemoteEditOrphan).toHaveBeenCalledExactlyOnceWith('o1')
    expect(ipc.trashRemoteEditOrphan).not.toHaveBeenCalled()
    await trashOrphan('o1')
    expect(ipc.trashRemoteEditOrphan).toHaveBeenCalledExactlyOnceWith('o1')
  })

  it('says so when the Trash said no', async () => {
    ipc.trashRemoteEditOrphan.mockResolvedValue(refusal('filesStayed'))
    await trashOrphan('o1')
    expect(said()).toEqual(['The files are still where they were. Try again, or move them yourself.'])
  })
})
