import { describe, it, expect, vi, beforeEach } from 'vitest'
import type { RenameValidityResult } from '#lib/tauri-commands/index.js'
import type { MayBeDeletedItems } from '#lib/ipc/bindings.js'
import type { RenameTarget } from './rename-state.svelte'

const { moveToTrashSpy, refreshListingSpy, performRenameSpy, addToastSpy, raiseMayBeDeletedSpy, getVolumesSpy } =
  vi.hoisted(() => ({
    moveToTrashSpy:
      vi.fn<
        (
          path: string,
          askedAbout: string | null,
          initiator: RenameTarget['initiator'],
        ) => Promise<MayBeDeletedItems | null>
      >(),
    refreshListingSpy: vi.fn(),
    performRenameSpy: vi.fn<() => Promise<unknown>>(),
    addToastSpy: vi.fn(),
    raiseMayBeDeletedSpy: vi.fn(),
    getVolumesSpy: vi.fn(() => [{ id: 'root', supportsTrash: true }]),
  }))

vi.mock('#lib/tauri-commands/index.js', () => ({
  moveToTrash: moveToTrashSpy,
  refreshListing: refreshListingSpy,
  // The rename editor announces itself as a dialog when a session opens.
  notifyDialogOpened: vi.fn(() => Promise.resolve()),
  notifyDialogClosed: vi.fn(() => Promise.resolve()),
}))
vi.mock('#lib/file-operations/mutation-error.js', () => ({
  asMutationError: (e: unknown) => (typeof e === 'object' && e !== null && 'type' in e ? e : null),
}))
vi.mock('#lib/file-operations/mutation-error-messages.js', () => ({
  mutationErrorNamesNextStep: () => false,
  renderMutationError: (failure: { type: string }, noun: string) => `${failure.type} (${noun})`,
}))
vi.mock('#lib/file-operations/delete/may-be-deleted-toast.js', () => ({ raiseMayBeDeletedToast: raiseMayBeDeletedSpy }))
vi.mock('#lib/ui/toast/index.js', () => ({ addToastForPane: addToastSpy }))
vi.mock('#lib/intl/messages.svelte.js', () => ({ tString: (k: string) => k }))
vi.mock('#lib/stores/volume-store.svelte.js', () => ({ getVolumes: getVolumesSpy }))
vi.mock('./rename-operations', () => ({ performRename: performRenameSpy }))

import { createRenameDialogAnswers } from './rename-dialog-answers.svelte'
import { createRenameState } from './rename-state.svelte'

const TARGET: RenameTarget = {
  path: '/dir/notes.txt',
  originalName: 'notes.txt',
  parentPath: '/dir',
  isDirectory: false,
  nameKind: 'file',
  initiator: 'user',
}

const CONFLICT: RenameValidityResult = {
  valid: true,
  error: null,
  hasConflict: true,
  isCaseOnlyRename: false,
  conflict: { name: 'taken.txt', size: 4, modified: 1_700_000_000, isDirectory: false, seen: 'the-asked-file' },
  byMove: null,
}

function setup() {
  const rename = createRenameState()
  rename.activate(TARGET)
  const deps = {
    rename,
    paneId: 'left' as const,
    getListingId: () => 'listing-1',
    getCurrentPath: () => '/dir',
    getVolumeId: () => 'root',
    saveSkippingExtensionCheck: vi.fn(),
    land: vi.fn(),
    closeAndRefocus: vi.fn(),
  }
  return { rename, deps, answers: createRenameDialogAnswers(deps) }
}

/** Opens the conflict question for `taken.txt`, the name the person typed. */
function askTaken(answers: ReturnType<typeof setup>['answers']) {
  answers.askConflict({ type: 'conflict', validity: CONFLICT }, 'taken.txt')
}

beforeEach(() => {
  vi.clearAllMocks()
})

describe('the extension question', () => {
  it('opens with both extensions and asks until answered', () => {
    const { answers } = setup()
    expect(answers.isAsking).toBe(false)
    answers.askExtension({ type: 'extension-ask', oldExtension: 'txt', newExtension: 'md' }, TARGET)
    expect(answers.extensionDialogState).toEqual({ oldExtension: 'txt', newExtension: 'md', isDirectory: false })
    expect(answers.isAsking).toBe(true)
  })

  it('"Keep" puts the old extension back on what the person typed and hands focus back to the editor', () => {
    const { answers, rename } = setup()
    rename.setCurrentName('report.md')
    answers.askExtension({ type: 'extension-ask', oldExtension: 'txt', newExtension: 'md' }, TARGET)
    const focusBefore = rename.focusTrigger
    answers.keepOldExtension()
    expect(rename.currentName).toBe('report.txt')
    expect(rename.focusTrigger).not.toBe(focusBefore)
    expect(answers.extensionDialogState).toBeNull()
  })

  it('"Use" saves again past the question', () => {
    const { answers, deps } = setup()
    answers.askExtension({ type: 'extension-ask', oldExtension: 'txt', newExtension: 'md' }, TARGET)
    answers.useNewExtension()
    expect(deps.saveSkippingExtensionCheck).toHaveBeenCalledOnce()
    expect(answers.extensionDialogState).toBeNull()
  })
})

describe('the conflict question', () => {
  it('snapshots whether the clobbered file has a Trash to go to when it opens', () => {
    const { answers } = setup()
    askTaken(answers)
    expect(answers.conflictDialogState).toEqual({ validity: CONFLICT, trimmedName: 'taken.txt', supportsTrash: true })

    getVolumesSpy.mockReturnValueOnce([{ id: 'root', supportsTrash: false }])
    askTaken(answers)
    expect(answers.conflictDialogState?.supportsTrash).toBe(false)
  })

  it('dismiss clears both questions', () => {
    const { answers } = setup()
    askTaken(answers)
    answers.askExtension({ type: 'extension-ask', oldExtension: 'txt', newExtension: 'md' }, TARGET)
    answers.dismiss()
    expect(answers.isAsking).toBe(false)
  })

  it('"Cancel" ends the session, and "Continue editing" hands focus back', () => {
    const { answers, deps, rename } = setup()
    askTaken(answers)
    answers.resolveConflict('cancel')
    expect(deps.closeAndRefocus).toHaveBeenCalledOnce()

    askTaken(answers)
    const focusBefore = rename.focusTrigger
    answers.resolveConflict('continue')
    expect(rename.focusTrigger).not.toBe(focusBefore)
    expect(deps.closeAndRefocus).toHaveBeenCalledOnce()
  })

  it('an answer with no question open ends the session without renaming', () => {
    const { answers, deps } = setup()
    answers.resolveConflict('overwrite-delete')
    expect(performRenameSpy).not.toHaveBeenCalled()
    expect(deps.closeAndRefocus).toHaveBeenCalledOnce()
  })

  it('"Replace" renames over the other file and lands through the flow', async () => {
    const { answers, deps, rename } = setup()
    const result = { type: 'success', newName: 'taken.txt' }
    performRenameSpy.mockResolvedValueOnce(result)
    askTaken(answers)
    answers.resolveConflict('overwrite-delete')
    expect(performRenameSpy).toHaveBeenCalledWith(TARGET, 'taken.txt', true, 'root', 'the-asked-file')
    await vi.waitFor(() => {
      expect(deps.land).toHaveBeenCalledWith(result, TARGET, 'taken.txt', rename.sessionId)
    })
  })

  it('"Move to Trash and replace" trashes the other file first, then renames onto the freed name', async () => {
    const { answers, deps } = setup()
    moveToTrashSpy.mockResolvedValueOnce(null)
    performRenameSpy.mockResolvedValueOnce({ type: 'success', newName: 'taken.txt' })
    askTaken(answers)
    answers.resolveConflict('overwrite-trash')
    await vi.waitFor(() => {
      expect(deps.land).toHaveBeenCalledOnce()
    })
    expect(moveToTrashSpy).toHaveBeenCalledWith('/dir/taken.txt', 'the-asked-file', 'user')
    expect(moveToTrashSpy.mock.invocationCallOrder[0]).toBeLessThan(performRenameSpy.mock.invocationCallOrder[0])
    // ❗ Never forced: the person answered about the file that's in the Trash now, not about one that came since.
    expect(performRenameSpy).toHaveBeenCalledExactlyOnceWith(TARGET, 'taken.txt', false, 'root')
  })

  it('says so when something new took the freed name', async () => {
    const taken = { type: 'error', message: 'already there', nameTaken: true }
    const news = {
      type: 'error',
      message: 'fileExplorer.rename.takenAgainPressEnter',
      namesNextStep: true,
      isNews: true,
    }
    const told = { type: 'error', message: 'fileExplorer.rename.takenAgain', namesNextStep: true }
    const { answers, deps, rename } = setup()

    moveToTrashSpy.mockResolvedValue(null)
    performRenameSpy.mockResolvedValueOnce(taken)
    askTaken(answers)
    answers.resolveConflict('overwrite-trash')
    await vi.waitFor(() => {
      expect(deps.land).toHaveBeenCalledWith(news, TARGET, 'taken.txt', rename.sessionId)
    })

    // A slow volume says it only once the rename settles, with the editor closed: no key to name.
    deps.land.mockClear()
    performRenameSpy.mockResolvedValueOnce({ type: 'still-renaming', settled: Promise.resolve(taken) })
    askTaken(answers)
    answers.resolveConflict('overwrite-trash')
    await vi.waitFor(() => {
      expect(deps.land).toHaveBeenCalledOnce()
    })
    const landed = deps.land.mock.calls[0][0] as { settled: Promise<unknown> }
    expect(await landed.settled).toEqual(told)
  })

  it('passes any other refusal after the Trash on as it is', async () => {
    const refusal = { type: 'error', message: 'read-only' }
    const { answers, deps, rename } = setup()
    moveToTrashSpy.mockResolvedValueOnce(null)
    performRenameSpy.mockResolvedValueOnce(refusal)
    askTaken(answers)
    answers.resolveConflict('overwrite-trash')
    await vi.waitFor(() => {
      expect(deps.land).toHaveBeenCalledWith(refusal, TARGET, 'taken.txt', rename.sessionId)
    })
  })

  it('says when Windows may have deleted the replaced file for good, and still renames', async () => {
    const { answers, deps } = setup()
    const gone = { itemCount: 1, paths: ['/dir/taken.txt'] }
    moveToTrashSpy.mockResolvedValueOnce(gone)
    performRenameSpy.mockResolvedValueOnce({ type: 'success', newName: 'taken.txt' })
    askTaken(answers)
    answers.resolveConflict('overwrite-trash')
    await vi.waitFor(() => {
      expect(deps.land).toHaveBeenCalledOnce()
    })
    expect(raiseMayBeDeletedSpy).toHaveBeenCalledExactlyOnceWith(gone)
  })

  it('a Trash that never confirmed warns that it may still land, tops the listing up, and ends the session', async () => {
    const { answers, deps } = setup()
    moveToTrashSpy.mockRejectedValueOnce({ type: 'timedOut' })
    askTaken(answers)
    answers.resolveConflict('overwrite-trash')
    await vi.waitFor(() => {
      expect(deps.closeAndRefocus).toHaveBeenCalledOnce()
    })
    expect(addToastSpy).toHaveBeenCalledWith('left', 'fileExplorer.pane.trashUnconfirmedToast', {
      level: 'warn',
      dismissal: 'persistent',
    })
    expect(refreshListingSpy).toHaveBeenCalledWith('listing-1', false)
    expect(performRenameSpy).not.toHaveBeenCalled()
  })

  it('a Trash that refused says why in the user’s words, renames nothing, and ends the session', async () => {
    const { answers, deps } = setup()
    moveToTrashSpy.mockRejectedValueOnce({ type: 'permissionDenied' })
    askTaken(answers)
    answers.resolveConflict('overwrite-trash')
    await vi.waitFor(() => {
      expect(deps.closeAndRefocus).toHaveBeenCalledOnce()
    })
    expect(addToastSpy).toHaveBeenCalledWith(
      'left',
      'permissionDenied (file)',
      expect.objectContaining({ level: 'error', timeoutMs: 4000 }),
    )
    expect(performRenameSpy).not.toHaveBeenCalled()
  })

  it('a refusal that arrives after the person moved on to another rename leaves that session alone', async () => {
    const { answers, deps, rename } = setup()
    let refuse!: (e: unknown) => void
    moveToTrashSpy.mockReturnValueOnce(
      new Promise((_, reject) => {
        refuse = reject
      }),
    )
    askTaken(answers)
    answers.resolveConflict('overwrite-trash')
    rename.activate({ ...TARGET, path: '/dir/other.txt', originalName: 'other.txt' })
    refuse(new Error('not a typed failure'))
    await vi.waitFor(() => {
      expect(addToastSpy).toHaveBeenCalledWith('left', 'unexpected (file)', { level: 'error', timeoutMs: 4000 })
    })
    expect(deps.closeAndRefocus).not.toHaveBeenCalled()
  })

  // Between the question and the answer another program can save a new file under the name.
  const anotherItem = { type: 'error', message: 'already there', anotherItem: true }
  it.each([
    ['overwrite-delete' as const, () => performRenameSpy.mockResolvedValueOnce(anotherItem)],
    ['overwrite-trash' as const, () => moveToTrashSpy.mockRejectedValueOnce({ type: 'replacesAnotherItem' })],
  ])('"%s" asks again when the name holds another file than the question showed', async (answer, refuse) => {
    const { answers, deps, rename } = setup()
    refuse()
    askTaken(answers)
    const focusBefore = rename.focusTrigger
    answers.resolveConflict(answer)
    await vi.waitFor(() => {
      expect(deps.saveSkippingExtensionCheck).toHaveBeenCalledOnce()
    })
    expect(rename.focusTrigger).not.toBe(focusBefore)
    expect(deps.land).not.toHaveBeenCalled()
    expect(deps.closeAndRefocus).not.toHaveBeenCalled()
    expect(addToastSpy).not.toHaveBeenCalled()
  })

  it('trashes the item the question showed, also where the folder spells its name another way', async () => {
    const { answers } = setup()
    moveToTrashSpy.mockResolvedValueOnce(null)
    performRenameSpy.mockResolvedValueOnce({ type: 'success', newName: 'caf\u00e9.txt' })
    // The person typed the composed "é", and the folder holds the decomposed one.
    const conflict = { name: 'cafe\u0301.txt', size: 4, modified: null, isDirectory: false, seen: 'the-asked-file' }
    answers.askConflict({ type: 'conflict', validity: { ...CONFLICT, conflict } }, 'caf\u00e9.txt')
    answers.resolveConflict('overwrite-trash')
    await vi.waitFor(() => {
      expect(performRenameSpy).toHaveBeenCalledExactlyOnceWith(TARGET, 'caf\u00e9.txt', false, 'root')
    })
    expect(moveToTrashSpy).toHaveBeenCalledWith('/dir/cafe\u0301.txt', 'the-asked-file', 'user')
  })

  it('goes on with the rename when the other file left by itself before the Trash got to it', async () => {
    const { answers, deps } = setup()
    moveToTrashSpy.mockRejectedValueOnce({ type: 'notFound', path: '/dir/taken.txt' })
    askTaken(answers)
    answers.resolveConflict('overwrite-trash')
    // The save looks at the name anew: free, it renames, and taken again, it asks.
    await vi.waitFor(() => {
      expect(deps.saveSkippingExtensionCheck).toHaveBeenCalledOnce()
    })
    expect(addToastSpy).not.toHaveBeenCalled()
    expect(deps.closeAndRefocus).not.toHaveBeenCalled()
  })

  it('says so, and asks nothing, when the person moved on to another rename before the other file showed', async () => {
    const { answers, deps, rename } = setup()
    let answer!: (result: unknown) => void
    performRenameSpy.mockReturnValueOnce(
      new Promise((resolve) => {
        answer = resolve
      }),
    )
    askTaken(answers)
    const asked = rename.sessionId
    answers.resolveConflict('overwrite-delete')
    rename.activate({ ...TARGET, path: '/dir/other.txt', originalName: 'other.txt' })
    answer(anotherItem)
    await vi.waitFor(() => {
      expect(deps.land).toHaveBeenCalledWith(anotherItem, TARGET, 'taken.txt', asked)
    })
    expect(deps.saveSkippingExtensionCheck).not.toHaveBeenCalled()
  })
})
